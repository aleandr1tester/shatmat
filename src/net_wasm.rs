//! Сетевой модуль wasm-версии: WebSocket до релея ShatMat.
//!
//! В браузере нет UDP/TCP-сокетов и Noise, поэтому транспорт другой:
//! `wss://<релей>/ws?room=КОД&id=ID` → Cloudflare Worker + Durable Object
//! «комната по коду» (см. `worker/`). Протокол прикладного уровня тот же,
//! что у десктопа: `OutMsg`/`NetEvent` кодируются теми же байтами
//! (`encode_out`/`decode_event`), только упакованы в JSON-текст:
//!   {"t":"hello","d":[...]} — приветствие (Greeting из net.rs);
//!   {"t":"msg","d":[...]}   — сообщение игры.
//!
//! API `Net` совпадает с `net.rs`, чтобы интерфейс не знал о разнице
//! транспортов. Роль (host/joiner) назначает релей по занятости мест;
//! повторный вход с тем же ID в течение 45 с садится на своё место.
//! `host()` создаёт комнату (код генерируется здесь), `connect(addr)`
//! игнорирует адрес и входит по коду из `set_room()` / последней комнаты.
//!
//! Связь с релеем: `?relay=ws://127.0.0.1:8787` в адресе страницы
//! переопределяет адрес релея (локальный `wrangler dev` для тестов).
//! Установка соединения может не с первого раза пройти через фильтры
//! сети (workers.dev), поэтому при обрыве до `welcome` — до 4 автоповторов.
#![allow(dead_code, unused_variables)]

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::net::{Ipv4Addr, SocketAddr};
use std::time::Duration;

use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use web_time::Instant;

use crate::game::{Kind, Square};
use crate::rulecode;

pub const TCP_PORT: u16 = 47771;
pub const UDP_PORT: u16 = 47772;
pub const CHAT_TTL_SECS: u64 = 60;
pub const MAX_TEXT: usize = 300;

/// Основной адрес релея — свой домен (Cloudflare Worker custom domain
/// `shatmat.ohyena.ru`, см. `worker/`).
pub const RELAY_URL: &str = "wss://shatmat.ohyena.ru";
/// Запасной адрес — `workers.dev`: используется, если свой домен недоступен
/// (зона ещё не активирована, домен лёг и т.п.). Запросы чередуются:
/// 1-я попытка — свой домен, 2-я — запасной, и так далее.
pub const RELAY_URL_FALLBACK: &str = "wss://shatmat-relay.ahiless88.workers.dev";

const MAX_FRAME: usize = 16384;
const GREETING_VERSION: u8 = 2;
const MAX_ATTEMPTS: u32 = 4;
const CONNECT_TIMEOUT_MS: u128 = 8000;

const MSG_SEED: u8 = 2;
const MSG_MOVE: u8 = 3;
const MSG_HASH: u8 = 4;
const MSG_PAUSE: u8 = 5;
const MSG_CHAT: u8 = 6;
const MSG_BYE: u8 = 8;
const MSG_CHAIN_END: u8 = 9;
const MSG_PROMO_FREE: u8 = 10;
const MSG_SYNC: u8 = 11;
const MSG_PING: u8 = 12;
const MSG_PICKED: u8 = 13;
const MSG_CLOCK: u8 = 14;
const MSG_REMATCH: u8 = 15;
const MSG_REMATCH_ACCEPT: u8 = 16;
const MSG_REMATCH_DECLINE: u8 = 17;
const MSG_REMATCH_START: u8 = 18;
const MSG_RESIGN: u8 = 19;
const MSG_DRAW_OFFER: u8 = 20;
const MSG_DRAW_ACCEPT: u8 = 21;
const MSG_DRAW_DECLINE: u8 = 22;

/// Алфавит ID/кодов — Crockford base32, как в `rulecode` (без I, L, O, U).
const ALPHABET: &[u8] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// Сведения об игроке рядом (в wasm список всегда пуст).
#[derive(Clone, Debug)]
pub struct PeerInfo {
    pub id: String,
    pub rules: Option<String>,
    pub addr: SocketAddr,
    pub last_seen: Instant,
}

/// Роль в сеансе.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Host,
    Joiner,
}

/// Сообщение интерфейса → сеть (то же, что в net.rs).
#[derive(Clone, Debug)]
pub enum OutMsg {
    Seed(u64),
    Move {
        from: Square,
        to: Square,
        captured: Option<Square>,
        promo: Option<Kind>,
    },
    Hash {
        ply: u32,
        hash: u64,
    },
    Pause(bool),
    Chat(String),
    Bye(String),
    ChainEnd,
    PromoFree { sq: Square, kind: Kind },
    Sync(Vec<u8>),
    Ping,
    Picked(Option<Square>),
    Clock {
        phase: u8,
        phase_left: u16,
        move_left: u16,
    },
    Rematch { swap: bool },
    RematchAccept { swap: bool },
    RematchDecline,
    RematchStart { seed: u64, host_black: bool },
    Resign,
    DrawOffer,
    DrawAccept,
    DrawDecline,
}

/// Событие сети → интерфейс (то же, что в net.rs).
#[derive(Clone, Debug)]
pub enum NetEvent {
    Connected {
        role: Role,
        peer_id: String,
        rules: rulecode::Rules,
        text: String,
        peer_settings: u8,
    },
    Seed(u64),
    Move {
        from: Square,
        to: Square,
        captured: Option<Square>,
        promo: Option<Kind>,
    },
    Hash {
        hash: u64,
    },
    Pause(bool),
    Chat(String),
    Bye(String),
    ChainEnd,
    PromoFree { sq: Square, kind: Kind },
    Sync(Vec<u8>),
    Ping,
    Disconnected(String),
    Failed(String),
    Picked(Option<Square>),
    Clock {
        phase: u8,
        phase_left: u16,
        move_left: u16,
    },
    Rematch { swap: bool },
    RematchAccept { swap: bool },
    RematchDecline,
    RematchStart { seed: u64, host_black: bool },
    Resign,
    DrawOffer,
    DrawAccept,
    DrawDecline,
}

/// Сведения об активном сеансе.
#[derive(Clone, Debug)]
pub struct SessionInfo {
    pub peer_id: String,
    /// В сети по коду адреса нет: фиктивный адрес, интерфейс его не показывает.
    pub peer_addr: SocketAddr,
}

// ---------------------------------------------------------------------------
// Состояние соединения
// ---------------------------------------------------------------------------

struct State {
    ws: Option<web_sys::WebSocket>,
    /// Номер соединения: колбэки от старых сокетов игнорируются.
    seq: u32,
    events: VecDeque<NetEvent>,
    greeting: String,
    rules: Option<rulecode::Rules>,
    settings: u8,
    /// Текущая (или последняя) комната.
    room: String,
    /// Код, введённый игроком (или пришедший из ссылки).
    room_input: String,
    role: Option<Role>,
    session: Option<SessionInfo>,
    hosting: bool,
    /// Хотим ли соединение и кем: host() или connect().
    want: bool,
    want_host: bool,
    connecting: bool,
    connect_started: Option<Instant>,
    retry_at: Option<Instant>,
    attempts: u32,
    /// Закрываем сами — onclose не считается обрывом.
    closing: bool,
    my_id: String,
    relay: String,
    relay_fallback: Option<String>,
}

fn random_chars(n: usize) -> String {
    let mut s = String::with_capacity(n);
    for _ in 0..n {
        let i = (js_sys::Math::random() * ALPHABET.len() as f64) as usize;
        s.push(ALPHABET[i.min(ALPHABET.len() - 1)] as char);
    }
    s
}

fn location_search() -> String {
    web_sys::window()
        .and_then(|w| w.location().search().ok())
        .unwrap_or_default()
}

fn query_param(name: &str) -> Option<String> {
    let search = location_search();
    for pair in search.trim_start_matches('?').split('&') {
        let (k, v) = match pair.split_once('=') {
            Some(x) => x,
            None => continue,
        };
        if k == name {
            let decoded = js_sys::decode_uri_component(v)
                .ok()
                .and_then(|s| s.as_string())
                .unwrap_or_else(|| v.to_string());
            return Some(decoded);
        }
    }
    None
}

fn load_or_make_id() -> String {
    if let Some(ls) = web_sys::window().and_then(|w| w.local_storage().ok()).flatten() {
        if let Ok(Some(id)) = ls.get_item("shatmat.id") {
            let norm = id.trim().to_ascii_uppercase();
            if norm.len() == 8 && valid_id(&norm) {
                return norm;
            }
        }
        let id = random_chars(8);
        let _ = ls.set_item("shatmat.id", &id);
        return id;
    }
    random_chars(8)
}

impl State {
    fn new() -> Self {
        // ?relay=... (локальный wrangler dev) — единственный адрес, без запасного.
        let custom = query_param("relay")
            .filter(|s| s.starts_with("ws://") || s.starts_with("wss://"));
        let (relay, relay_fallback) = match custom {
            Some(r) => (r, None),
            None => (RELAY_URL.to_string(), Some(RELAY_URL_FALLBACK.to_string())),
        };
        State {
            ws: None,
            seq: 0,
            events: VecDeque::new(),
            greeting: String::new(),
            rules: None,
            settings: 0,
            room: String::new(),
            room_input: String::new(),
            role: None,
            session: None,
            hosting: false,
            want: false,
            want_host: false,
            connecting: false,
            connect_started: None,
            retry_at: None,
            attempts: 0,
            closing: false,
            my_id: load_or_make_id(),
            relay,
            relay_fallback,
        }
    }
}

thread_local! {
    static ST: RefCell<State> = RefCell::new(State::new());
    /// Живые JS-колбэки текущего сокета: без хранения их сборщик мусора уберёт.
    static KEEP: RefCell<Vec<JsValue>> = RefCell::new(Vec::new());
    /// Доступен ли релей (health-check): None — ещё не проверяли, Some(false) —
    /// нет связи с Cloudflare, онлайн-функции недоступны.
    static RELAY_OK: Cell<Option<bool>> = Cell::new(None);
    static PROBING: Cell<bool> = Cell::new(false);
    static LAST_PROBE: Cell<Option<Instant>> = Cell::new(None);
    /// Открыт ли WebSocket-сеанс (welcome получен) — тогда проблемы health-check
    /// не должны перетирать «релей доступен».
    static WS_UP: Cell<bool> = Cell::new(false);
}

/// Доступность релея: None — ещё не проверяли, Some(true/false) — есть/нет связи.
pub fn relay_ok() -> Option<bool> {
    RELAY_OK.with(|c| c.get())
}

fn relay_set(ok: bool) {
    RELAY_OK.with(|c| c.set(Some(ok)));
}

/// Запустить проверку доступности релея (health-check `GET /`).
/// Вызывается при старте web-версии и потом сама повторяется, пока релей
/// недоступен; результат показывается в лобби и окне сети спокойной строкой.
pub fn relay_probe_start() {
    relay_probe();
}

/// `wss://host` → `https://host` (для health-check через fetch).
fn relay_base_to_http(base: &str) -> String {
    let base = base.trim_end_matches('/');
    if let Some(rest) = base.strip_prefix("wss://") {
        format!("https://{rest}")
    } else if let Some(rest) = base.strip_prefix("ws://") {
        format!("http://{rest}")
    } else {
        base.to_string()
    }
}

/// Один health-check с таймаутом 4 с (иначе при недоступном домене ждать вечно).
async fn fetch_health(url: String) -> Option<bool> {
    let win = web_sys::window()?;
    let prom = win.fetch_with_str(&url);
    let timeout = js_sys::Promise::new(&mut |resolve, _reject| {
        let _ = win.set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, 4000);
    });
    let arr = js_sys::Array::of2(&prom, &timeout);
    let winner = wasm_bindgen_futures::JsFuture::from(js_sys::Promise::race(&arr))
        .await
        .ok()?;
    let resp: web_sys::Response = winner.dyn_into().ok()?;
    Some(resp.ok())
}

/// Доступен ли релей: проверяем основной адрес, при неудаче — запасной.
fn relay_probe() {
    if PROBING.with(|p| p.get()) {
        return;
    }
    let urls: Vec<String> = ST.with(|st| {
        let s = st.borrow();
        let mut out = vec![format!("{}/", relay_base_to_http(&s.relay))];
        if let Some(f) = &s.relay_fallback {
            out.push(format!("{}/", relay_base_to_http(f)));
        }
        out
    });
    PROBING.with(|p| p.set(true));
    LAST_PROBE.with(|c| c.set(Some(Instant::now())));
    wasm_bindgen_futures::spawn_local(async move {
        let mut reachable = false;
        for url in urls {
            if fetch_health(url).await == Some(true) {
                reachable = true;
                break;
            }
        }
        PROBING.with(|p| p.set(false));
        // Если сеанс уже открыт, неудача health-check не делает релей «недоступным».
        if reachable || !WS_UP.with(|u| u.get()) {
            relay_set(reachable);
        }
    });
}

/// Нормализует код комнаты: регистр, O→0, I/L→1, без дефисов/пробелов.
/// None — недопустимые символы или длина не 4–8.
pub fn normalize_room(raw: &str) -> Option<String> {
    let mut out = String::new();
    for ch in raw.chars() {
        let up = ch.to_ascii_uppercase();
        let up = match up {
            'O' => '0',
            'I' | 'L' => '1',
            c => c,
        };
        if up == '-' || up == ' ' || up == '+' {
            continue;
        }
        if !up.is_ascii_alphanumeric() {
            return None;
        }
        out.push(up);
    }
    if (4..=8).contains(&out.len()) && out.bytes().all(|b| ALPHABET.contains(&b)) {
        Some(out)
    } else {
        None
    }
}

/// Код комнаты из адреса страницы (`?room=CODE`), если он корректный.
pub fn query_room() -> Option<String> {
    query_param("room").and_then(|r| normalize_room(&r))
}

/// База релея из адреса страницы (`?relay=...`) — для локальных тестов.
pub fn query_relay() -> Option<String> {
    query_param("relay").filter(|s| s.starts_with("ws://") || s.starts_with("wss://"))
}

// ---------------------------------------------------------------------------
// Кодирование сообщений (байт-в-байт как в net.rs)
// ---------------------------------------------------------------------------

fn sq_byte(sq: Square) -> u8 {
    (sq.0 * 8 + sq.1) as u8
}

fn sq_from_byte(b: u8) -> Option<Square> {
    if b == 0xFF {
        return None;
    }
    let f = (b / 8) as usize;
    let r = (b % 8) as usize;
    if f < 8 && r < 8 {
        Some((f, r))
    } else {
        None
    }
}

fn kind_byte(kind: Kind) -> u8 {
    match kind {
        Kind::Queen => 1,
        Kind::Rook => 2,
        Kind::Bishop => 3,
        Kind::Knight => 4,
        _ => 0,
    }
}

fn kind_from_byte(b: u8) -> Option<Kind> {
    match b {
        1 => Some(Kind::Queen),
        2 => Some(Kind::Rook),
        3 => Some(Kind::Bishop),
        4 => Some(Kind::Knight),
        _ => None,
    }
}

fn encode_out(msg: &OutMsg) -> Vec<u8> {
    match msg {
        OutMsg::Seed(seed) => {
            let mut b = vec![MSG_SEED];
            b.extend_from_slice(&seed.to_le_bytes());
            b
        }
        OutMsg::Move {
            from,
            to,
            captured,
            promo,
        } => vec![
            MSG_MOVE,
            sq_byte(*from),
            sq_byte(*to),
            captured.map(sq_byte).unwrap_or(0xFF),
            promo.map(kind_byte).unwrap_or(0),
        ],
        OutMsg::Hash { ply, hash } => {
            let mut b = vec![MSG_HASH];
            b.extend_from_slice(&ply.to_le_bytes());
            b.extend_from_slice(&hash.to_le_bytes());
            b
        }
        OutMsg::Pause(on) => vec![MSG_PAUSE, *on as u8],
        OutMsg::Picked(sq) => vec![MSG_PICKED, sq.map(sq_byte).unwrap_or(0xFF)],
        OutMsg::Clock {
            phase,
            phase_left,
            move_left,
        } => {
            let mut b = vec![MSG_CLOCK, *phase];
            b.extend_from_slice(&phase_left.to_le_bytes());
            b.extend_from_slice(&move_left.to_le_bytes());
            b
        }
        OutMsg::Chat(text) => text_msg(MSG_CHAT, text),
        OutMsg::Bye(reason) => text_msg(MSG_BYE, reason),
        OutMsg::ChainEnd => vec![MSG_CHAIN_END],
        OutMsg::PromoFree { sq, kind } => vec![MSG_PROMO_FREE, sq_byte(*sq), kind_byte(*kind)],
        OutMsg::Sync(data) => {
            let mut b = vec![MSG_SYNC];
            b.extend_from_slice(&(data.len() as u16).to_le_bytes());
            b.extend_from_slice(data);
            b
        }
        OutMsg::Ping => vec![MSG_PING],
        OutMsg::Rematch { swap } => vec![MSG_REMATCH, *swap as u8],
        OutMsg::RematchAccept { swap } => vec![MSG_REMATCH_ACCEPT, *swap as u8],
        OutMsg::RematchDecline => vec![MSG_REMATCH_DECLINE],
        OutMsg::RematchStart { seed, host_black } => {
            let mut b = vec![MSG_REMATCH_START];
            b.extend_from_slice(&seed.to_le_bytes());
            b.push(*host_black as u8);
            b
        }
        OutMsg::Resign => vec![MSG_RESIGN],
        OutMsg::DrawOffer => vec![MSG_DRAW_OFFER],
        OutMsg::DrawAccept => vec![MSG_DRAW_ACCEPT],
        OutMsg::DrawDecline => vec![MSG_DRAW_DECLINE],
    }
}

fn text_msg(kind: u8, text: &str) -> Vec<u8> {
    let bytes = truncate_utf8(text, MAX_TEXT);
    let mut b = Vec::with_capacity(3 + bytes.len());
    b.push(kind);
    b.extend_from_slice(&(bytes.len() as u16).to_le_bytes());
    b.extend_from_slice(bytes);
    b
}

fn decode_event(bytes: &[u8]) -> Option<NetEvent> {
    let (&t, rest) = bytes.split_first()?;
    match t {
        MSG_SEED => {
            let (seed, _) = rest.split_first_chunk::<8>()?;
            Some(NetEvent::Seed(u64::from_le_bytes(*seed)))
        }
        MSG_MOVE => {
            if rest.len() < 4 {
                return None;
            }
            let from = sq_from_byte(rest[0])?;
            let to = sq_from_byte(rest[1])?;
            let captured = sq_from_byte(rest[2]);
            let promo = kind_from_byte(rest[3]);
            Some(NetEvent::Move {
                from,
                to,
                captured,
                promo,
            })
        }
        MSG_HASH => {
            let (_ply, rest) = rest.split_first_chunk::<4>()?;
            let (hash, _) = rest.split_first_chunk::<8>()?;
            Some(NetEvent::Hash {
                hash: u64::from_le_bytes(*hash),
            })
        }
        MSG_PAUSE => {
            if rest.len() != 1 {
                return None;
            }
            Some(NetEvent::Pause(rest[0] != 0))
        }
        MSG_CHAT => parse_text(rest).map(NetEvent::Chat),
        MSG_PICKED => {
            let b = *rest.first()?;
            Some(NetEvent::Picked(sq_from_byte(b)))
        }
        MSG_CLOCK => {
            if rest.len() < 5 {
                return None;
            }
            let phase = rest[0];
            let phase_left = u16::from_le_bytes([rest[1], rest[2]]);
            let move_left = u16::from_le_bytes([rest[3], rest[4]]);
            Some(NetEvent::Clock {
                phase,
                phase_left,
                move_left,
            })
        }
        MSG_BYE => {
            let reason = parse_text(rest).unwrap_or_default();
            Some(NetEvent::Bye(if reason.is_empty() {
                "закрыт соперником".into()
            } else {
                reason
            }))
        }
        MSG_CHAIN_END => Some(NetEvent::ChainEnd),
        MSG_PROMO_FREE => {
            if rest.len() != 2 {
                return None;
            }
            let sq = sq_from_byte(rest[0])?;
            let kind = kind_from_byte(rest[1])?;
            Some(NetEvent::PromoFree { sq, kind })
        }
        MSG_SYNC => {
            let (len_b, rest) = rest.split_first_chunk::<2>()?;
            let len = u16::from_le_bytes(*len_b) as usize;
            if len > rest.len() || len > MAX_FRAME {
                return None;
            }
            Some(NetEvent::Sync(rest[..len].to_vec()))
        }
        MSG_PING => Some(NetEvent::Ping),
        MSG_REMATCH => {
            if rest.len() != 1 {
                return None;
            }
            Some(NetEvent::Rematch { swap: rest[0] != 0 })
        }
        MSG_REMATCH_ACCEPT => {
            if rest.len() != 1 {
                return None;
            }
            Some(NetEvent::RematchAccept { swap: rest[0] != 0 })
        }
        MSG_REMATCH_DECLINE => {
            if !rest.is_empty() {
                return None;
            }
            Some(NetEvent::RematchDecline)
        }
        MSG_REMATCH_START => {
            if rest.len() != 9 {
                return None;
            }
            let seed = u64::from_le_bytes(rest[..8].try_into().ok()?);
            Some(NetEvent::RematchStart {
                seed,
                host_black: rest[8] != 0,
            })
        }
        MSG_RESIGN => {
            if !rest.is_empty() {
                return None;
            }
            Some(NetEvent::Resign)
        }
        MSG_DRAW_OFFER => {
            if !rest.is_empty() {
                return None;
            }
            Some(NetEvent::DrawOffer)
        }
        MSG_DRAW_ACCEPT => {
            if !rest.is_empty() {
                return None;
            }
            Some(NetEvent::DrawAccept)
        }
        MSG_DRAW_DECLINE => {
            if !rest.is_empty() {
                return None;
            }
            Some(NetEvent::DrawDecline)
        }
        _ => None,
    }
}

fn parse_text(rest: &[u8]) -> Option<String> {
    let (len_b, text) = rest.split_first_chunk::<2>()?;
    let len = u16::from_le_bytes(*len_b) as usize;
    if len > text.len() {
        return None;
    }
    Some(String::from_utf8_lossy(&text[..len]).into_owned())
}

fn truncate_utf8(s: &str, max: usize) -> &[u8] {
    let bytes = s.as_bytes();
    if bytes.len() <= max {
        return bytes;
    }
    let mut end = max;
    while end > 0 && (bytes[end] & 0xC0) == 0x80 {
        end -= 1;
    }
    &bytes[..end]
}

// ---------------------------------------------------------------------------
// Приветствие
// ---------------------------------------------------------------------------

struct Greeting {
    id: String,
    rules: rulecode::Rules,
    text: String,
    settings: u8,
}

fn encode_greeting(g: &Greeting) -> Vec<u8> {
    let rules = rulecode::to_bytes(&g.rules);
    let mut b = Vec::with_capacity(18 + MAX_TEXT + 1);
    b.push(GREETING_VERSION);
    b.extend_from_slice(g.id.as_bytes());
    b.extend_from_slice(&rules);
    let text = truncate_utf8(&g.text, MAX_TEXT);
    b.extend_from_slice(&(text.len() as u16).to_le_bytes());
    b.extend_from_slice(text);
    b.push(g.settings);
    b
}

fn decode_greeting(bytes: &[u8]) -> Option<Greeting> {
    if bytes.len() < 17 || bytes[0] != GREETING_VERSION {
        return None;
    }
    let id = std::str::from_utf8(&bytes[1..9]).ok()?;
    if !valid_id(id) {
        return None;
    }
    let head = 9 + 6;
    if bytes.len() < head + 2 {
        return None;
    }
    let rules = rulecode::from_bytes(&bytes[9..head])?;
    let text_len = u16::from_le_bytes([bytes[head], bytes[head + 1]]) as usize;
    let rest = &bytes[head + 2..];
    if text_len > rest.len() {
        return None;
    }
    let text = std::str::from_utf8(&rest[..text_len]).ok()?;
    let settings = rest.get(text_len).copied().unwrap_or(0);
    Some(Greeting {
        id: id.to_string(),
        rules,
        text: text.to_string(),
        settings,
    })
}

// ---------------------------------------------------------------------------
// Хеш позиции (для сверки партий; совпадает с net.rs)
// ---------------------------------------------------------------------------

pub fn position_hash(g: &crate::game::Game) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for row in &g.board {
        for cell in row {
            match cell {
                Some(p) => {
                    mix(&mut h, 1);
                    mix(&mut h, p.side as u64);
                    mix(&mut h, p.kind as u64);
                    mix(&mut h, p.crowned as u64);
                    if p.bounded {
                        mix(&mut h, 0xB0);
                    }
                    if p.held {
                        mix(&mut h, 0xE1);
                    }
                }
                None => mix(&mut h, 0),
            }
        }
    }
    mix(&mut h, g.turn as u64);
    mix(&mut h, g.phase as u64);
    mix(&mut h, g.ply as u64);
    mix(&mut h, g.rng_state);
    mix(&mut h, g.go_stones[0]);
    mix(&mut h, g.go_stones[1]);
    mix(&mut h, g.go_pool[0] as u64);
    mix(&mut h, g.go_pool[1] as u64);
    if g.mine_mode != crate::game::MineMode::All {
        mix(&mut h, 0x42);
        mix(&mut h, g.mine_mode.as_u8() as u64);
    }
    h
}

fn mix(h: &mut u64, v: u64) {
    *h ^= v.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    *h = h.rotate_left(27);
    *h = h.wrapping_mul(0x2545_F491_4F6C_DD1D);
}

// ---------------------------------------------------------------------------
// Транспорт: WebSocket + JSON
// ---------------------------------------------------------------------------

fn send_raw(s: &State, json: &str) {
    if let Some(ws) = &s.ws {
        if ws.ready_state() == web_sys::WebSocket::OPEN {
            let _ = ws.send_with_str(json);
        }
    }
}

fn send_bytes(s: &State, kind: &str, bytes: &[u8]) {
    let mut body = String::with_capacity(bytes.len() * 4 + 24);
    body.push_str("{\"t\":\"");
    body.push_str(kind);
    body.push_str("\",\"d\":[");
    for (i, b) in bytes.iter().enumerate() {
        if i > 0 {
            body.push(',');
        }
        body.push_str(&b.to_string());
    }
    body.push_str("]}");
    send_raw(s, &body);
}

fn send_hello(s: &State) {
    let rules = s
        .rules
        .unwrap_or_else(|| rulecode::Rules::from_game(&crate::game::Game::new(60.0)));
    let g = Greeting {
        id: s.my_id.clone(),
        rules,
        text: s.greeting.clone(),
        settings: s.settings,
    };
    send_bytes(s, "hello", &encode_greeting(&g));
}

/// Снимает обработчики и закрывает сокет (если он есть).
fn drop_socket(s: &mut State) {
    if let Some(ws) = s.ws.take() {
        ws.set_onopen(None);
        ws.set_onmessage(None);
        ws.set_onclose(None);
        ws.set_onerror(None);
        let _ = ws.close();
    }
}

fn schedule_retry(s: &mut State) {
    s.attempts += 1;
    if s.want && s.attempts <= MAX_ATTEMPTS {
        let wait = 500 + 400 * s.attempts as u64;
        s.retry_at = Some(Instant::now() + Duration::from_millis(wait));
    } else {
        s.want = false;
        s.hosting = false;
        s.retry_at = None;
        WS_UP.with(|u| u.set(false));
        relay_set(false);
        s.events.push_back(NetEvent::Failed(
            crate::i18n::tr("Не удалось подключиться к серверу игры").to_string(),
        ));
    }
    s.connecting = false;
    s.connect_started = None;
}

fn handle_text(seq: u32, text: &str) {
    ST.with(|st| {
        let mut s = st.borrow_mut();
        if s.seq != seq {
            return;
        }
        let Ok(val) = js_sys::JSON::parse(text) else {
            return;
        };
        let t = js_sys::Reflect::get(&val, &JsValue::from_str("t"))
            .ok()
            .and_then(|v| v.as_string())
            .unwrap_or_default();
        let bytes_field = |name: &str| -> Option<Vec<u8>> {
            let arr = js_sys::Reflect::get(&val, &JsValue::from_str(name)).ok()?;
            let arr = arr.dyn_into::<js_sys::Array>().ok()?;
            let mut out = Vec::with_capacity(arr.length() as usize);
            for i in 0..arr.length() {
                out.push(arr.get(i).as_f64()? as u8);
            }
            Some(out)
        };
        match t.as_str() {
            "welcome" => {
                let role = js_sys::Reflect::get(&val, &JsValue::from_str("role"))
                    .ok()
                    .and_then(|v| v.as_string());
                let peer = js_sys::Reflect::get(&val, &JsValue::from_str("peer"))
                    .ok()
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                s.connecting = false;
                s.connect_started = None;
                s.attempts = 0;
                s.retry_at = None;
                s.closing = false;
                s.session = None;
                WS_UP.with(|u| u.set(true));
                relay_set(true);
                s.role = match role.as_deref() {
                    Some("host") => Some(Role::Host),
                    Some("joiner") => Some(Role::Joiner),
                    _ => None,
                };
                s.hosting = s.role == Some(Role::Host) && !peer;
            }
            "ready" => {
                // Оба на месте: шлём приветствие (и при обычном входе, и при
                // реконнекте — релей присылает ready обеим сторонам).
                send_hello(&s);
            }
            "hello" => {
                if let Some(d) = bytes_field("d") {
                    if let Some(g) = decode_greeting(&d) {
                        let role = s.role.unwrap_or(Role::Host);
                        s.session = Some(SessionInfo {
                            peer_id: g.id.clone(),
                            peer_addr: SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0)),
                        });
                        s.hosting = false;
                        s.want = true;
                        s.events.push_back(NetEvent::Connected {
                            role,
                            peer_id: g.id,
                            rules: g.rules,
                            text: g.text,
                            peer_settings: g.settings,
                        });
                    }
                }
            }
            "msg" => {
                if let Some(d) = bytes_field("d") {
                    if let Some(ev) = decode_event(&d) {
                        s.events.push_back(ev);
                    }
                }
            }
            "peer_left" => {
                // Соперник пропал (обрыв, не Bye). Интерфейс сам начнёт
                // восстановление: хост позовёт host(), гость — connect().
                s.session = None;
                s.hosting = false;
                s.want = false;
                s.retry_at = None;
                s.events.push_back(NetEvent::Disconnected(
                    crate::i18n::tr("соперник отключился").to_string(),
                ));
            }
            "full" => {
                // Релей ответил — связь с Cloudflare есть, просто комната занята.
                relay_set(true);
                s.want = false;
                s.hosting = false;
                s.connecting = false;
                s.connect_started = None;
                s.retry_at = None;
                s.closing = true;
                drop_socket(&mut s);
                s.events.push_back(NetEvent::Failed(
                    crate::i18n::tr("Комната занята — попросите новый код").to_string(),
                ));
            }
            _ => {}
        }
    });
}

fn handle_close(seq: u32) {
    ST.with(|st| {
        let mut s = st.borrow_mut();
        if s.seq != seq {
            return;
        }
        s.ws = None;
        WS_UP.with(|u| u.set(false));
        if s.closing {
            s.closing = false;
            return;
        }
        if s.connecting {
            // Не дошли до welcome: релей/сеть не ответили — автоповтор.
            schedule_retry(&mut s);
            return;
        }
        // Сеанс был, связь оборвалась.
        s.session = None;
        s.hosting = false;
        s.want = false;
        s.retry_at = None;
        s.role = None;
        s.events.push_back(NetEvent::Disconnected(
            crate::i18n::tr("связь потеряна").to_string(),
        ));
    });
}

fn start_connect(s: &mut State, host: bool) {
    if s.connecting || s.ws.is_some() || s.session.is_some() {
        return;
    }
    let room = if host {
        if s.room.is_empty() {
            s.room = random_chars(6);
        }
        s.room.clone()
    } else {
        let mut r = normalize_room(&s.room_input).unwrap_or_default();
        if r.is_empty() {
            r = s.room.clone();
        }
        r
    };
    if room.is_empty() || !valid_room(&room) {
        s.events.push_back(NetEvent::Failed(
            crate::i18n::tr("Неверный код комнаты").to_string(),
        ));
        s.want = false;
        s.connecting = false;
        return;
    }
    s.room = room.clone();
    s.want = true;
    s.want_host = host;
    s.connecting = true;
    s.connect_started = Some(Instant::now());
    s.retry_at = None;
    s.session = None;
    s.role = None;
    s.hosting = host;
    s.closing = false;
    s.seq = s.seq.wrapping_add(1);
    let seq = s.seq;
    // Первая попытка — свой домен; если не вышло, все автоповторы идут на
    // запасной workers.dev (пока домен не активен или лёг). После успешного
    // входа счётчик попыток сбрасывается, и следующее соединение снова
    // начинается со своего домена.
    let base = if s.attempts == 0 {
        s.relay.clone()
    } else {
        s.relay_fallback.clone().unwrap_or_else(|| s.relay.clone())
    };
    let url = format!(
        "{}/ws?room={}&id={}",
        base.trim_end_matches('/'),
        room,
        s.my_id
    );
    let Ok(ws) = web_sys::WebSocket::new(&url) else {
        schedule_retry(s);
        return;
    };
    let on_open = Closure::<dyn FnMut()>::new(move || {});
    let on_message = Closure::<dyn FnMut(web_sys::MessageEvent)>::new(move |ev: web_sys::MessageEvent| {
        if let Some(txt) = ev.data().as_string() {
            handle_text(seq, &txt);
        }
    });
    let on_close = Closure::<dyn FnMut(web_sys::CloseEvent)>::new(move |_ev: web_sys::CloseEvent| {
        handle_close(seq);
    });
    let on_error = Closure::<dyn FnMut(web_sys::Event)>::new(move |_ev: web_sys::Event| {});
    ws.set_onopen(Some(on_open.as_ref().unchecked_ref()));
    ws.set_onmessage(Some(on_message.as_ref().unchecked_ref()));
    ws.set_onclose(Some(on_close.as_ref().unchecked_ref()));
    ws.set_onerror(Some(on_error.as_ref().unchecked_ref()));
    KEEP.with(|k| {
        let mut k = k.borrow_mut();
        k.clear();
        k.push(on_open.into_js_value());
        k.push(on_message.into_js_value());
        k.push(on_close.into_js_value());
        k.push(on_error.into_js_value());
    });
    s.ws = Some(ws);
}

fn valid_room(room: &str) -> bool {
    (4..=8).contains(&room.len()) && room.bytes().all(|b| ALPHABET.contains(&b))
}

fn make_room() -> String {
    random_chars(6)
}

// ---------------------------------------------------------------------------
// Публичный API (как у net.rs)
// ---------------------------------------------------------------------------

/// Сетевой контекст wasm: WebSocket до релея.
pub struct Net {
    _private: (),
}

impl Net {
    pub fn new() -> Option<Net> {
        web_sys::window().map(|_| Net { _private: () })
    }

    pub fn set_beacon_rules(&self, _code: &str) {}

    pub fn my_id(&self) -> String {
        ST.with(|st| st.borrow().my_id.clone())
    }

    pub fn peers(&self) -> Vec<PeerInfo> {
        Vec::new()
    }

    pub fn set_greeting(&self, text: String) {
        ST.with(|st| st.borrow_mut().greeting = text);
    }

    pub fn set_rules(&self, rules: crate::rulecode::Rules) {
        ST.with(|st| st.borrow_mut().rules = Some(rules));
    }

    pub fn set_settings(&self, flags: u8) {
        ST.with(|st| st.borrow_mut().settings = flags);
    }

    /// Код комнаты, в которую входим (введённый или созданный).
    pub fn set_room(&self, code: &str) {
        ST.with(|st| st.borrow_mut().room_input = code.to_string());
    }

    /// Текущий/последний код комнаты (для показа в окне сети и ссылки).
    pub fn room_code(&self) -> String {
        ST.with(|st| {
            let s = st.borrow();
            if s.room.is_empty() {
                normalize_room(&s.room_input).unwrap_or_default()
            } else {
                s.room.clone()
            }
        })
    }

    /// Ссылка-приглашение: `https://…/web/?room=КОД`.
    pub fn room_link(&self) -> String {
        let code = self.room_code();
        if code.is_empty() {
            String::new()
        } else {
            format!("{}web/?room={}", crate::SITE_URL, code)
        }
    }

    pub fn session(&self) -> Option<SessionInfo> {
        ST.with(|st| st.borrow().session.clone())
    }

    /// Создать комнату (код генерируется) и ждать соперника.
    pub fn host(&mut self) {
        ST.with(|st| {
            let mut s = st.borrow_mut();
            start_connect(&mut s, true);
        });
    }

    /// Отменить ожидание соперника (комната отпускается).
    pub fn cancel_hosting(&mut self) {
        ST.with(|st| {
            let mut s = st.borrow_mut();
            if s.session.is_some() {
                return;
            }
            s.want = false;
            s.connecting = false;
            s.retry_at = None;
            s.hosting = false;
            s.closing = true;
            drop_socket(&mut s);
            s.room.clear();
            s.room_input.clear();
        });
    }

    pub fn hosting(&self) -> bool {
        ST.with(|st| st.borrow().hosting)
    }

    /// Войти в комнату по коду (`set_room`). Адрес игнорируется: в браузере
    /// соединение идёт через релей, а не напрямую.
    pub fn connect(&mut self, _addr: SocketAddr) {
        ST.with(|st| {
            let mut s = st.borrow_mut();
            start_connect(&mut s, false);
        });
    }

    pub fn send(&self, msg: OutMsg) {
        ST.with(|st| {
            let s = st.borrow();
            send_bytes(&s, "msg", &encode_out(&msg));
        });
    }

    /// События за кадр + отложенные автоповторы/таймаут соединения.
    pub fn poll(&self) -> Vec<NetEvent> {
        let out = ST.with(|st| {
            let mut s = st.borrow_mut();
            // Таймаут установки соединения (welcome не пришёл).
            if s.connecting {
                let expired = s
                    .connect_started
                    .map(|t| t.elapsed().as_millis() > CONNECT_TIMEOUT_MS)
                    .unwrap_or(false);
                if expired {
                    drop_socket(&mut s);
                    s.ws = None;
                    schedule_retry(&mut s);
                }
            }
            // Автоповтор после неудачной попытки.
            if s.want && !s.connecting && s.ws.is_none() {
                let due = s.retry_at.map(|t| Instant::now() >= t).unwrap_or(false);
                if due {
                    s.retry_at = None;
                    let host = s.want_host;
                    start_connect(&mut s, host);
                }
            }
            let mut out = Vec::new();
            while let Some(ev) = s.events.pop_front() {
                out.push(ev);
            }
            out
        });
        // Проверка доступности релея: при старте, а потом раз в ~12 с,
        // пока он недоступен (чтобы уведомление исчезло, когда связь вернётся).
        let need_probe = RELAY_OK.with(|c| match c.get() {
            None => true,
            Some(false) => LAST_PROBE.with(|t| {
                t.get()
                    .map(|x| x.elapsed().as_millis() > 12_000)
                    .unwrap_or(true)
            }),
            Some(true) => false,
        });
        if need_probe {
            relay_probe();
        }
        out
    }

    /// Закрыть сеанс: попрощаться (Bye) и разорвать сокет.
    pub fn close_session(&mut self, reason: &str) {
        ST.with(|st| {
            let mut s = st.borrow_mut();
            if s.ws.is_some() {
                send_bytes(&s, "msg", &encode_out(&OutMsg::Bye(reason.to_string())));
            }
            s.closing = true;
            WS_UP.with(|u| u.set(false));
            s.want = false;
            s.connecting = false;
            s.retry_at = None;
            s.hosting = false;
            s.session = None;
            s.role = None;
            s.room.clear();
            s.room_input.clear();
            let ws = s.ws.take();
            if let Some(ws) = ws {
                ws.set_onopen(None);
                ws.set_onmessage(None);
                ws.set_onclose(None);
                ws.set_onerror(None);
                let _ = ws.close_with_code_and_reason(1000, "bye");
            }
        });
    }

    /// Сеанс оборвался без прощания: освободить слот, комнату помнить.
    pub fn mark_dropped(&mut self) {
        ST.with(|st| {
            let mut s = st.borrow_mut();
            s.closing = true;
            WS_UP.with(|u| u.set(false));
            drop_socket(&mut s);
            s.session = None;
            s.hosting = false;
            s.want = false;
            s.connecting = false;
            s.retry_at = None;
            s.role = None;
        });
    }

    pub fn shutdown(&mut self) {
        self.close_session("закрыто");
    }
}

/// `XXXXXXXX` → `XXXX-XXXX` для показа.
pub fn display_id(id: &str) -> String {
    if id.len() == 8 {
        format!("{}-{}", &id[..4], &id[4..])
    } else {
        id.to_string()
    }
}

/// Проверяет, что строка — допустимый ID (как в net.rs).
pub fn valid_id(id: &str) -> bool {
    rulecode::decode_id(id).is_some()
}

/// Локальный IP в браузере не нужен и не определяется.
pub fn local_ip() -> Option<Ipv4Addr> {
    None
}
