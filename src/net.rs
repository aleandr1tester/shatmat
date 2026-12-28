//! Сетевая игра: обнаружение игроков в локальной сети и зашифрованный обмен.
//!
//! Транспорт — TCP на порту 47771. Шифрование — Noise_XX_25519_ChaChaPoly_BLAKE2s:
//! в рукопожатии каждая сторона отправляет ровно одно приветствие (свой ID, код
//! правил и свободный текст), после чего весь трафик идёт зашифрованным.
//! Обнаружение — UDP-маяки на порт 47772: каждый экземпляр игры раз в секунду
//! объявляет себя, и все видят «игроков рядом». Ход передаётся компактным
//! пакетом; после каждого полухода стороны сверяют хеш позиции — расхождение
//! останавливает партию. Чат живёт только в памяти (60 секунд) и не пишется
//! в логи. Криптография — чистый Rust (curve25519-dalek, chacha20poly1305,
//! blake2), без C-библиотек и внешних серверов.
//!
//! Устройство потоков:
//! - поток обнаружения шлёт UDP-маяки и собирает чужие в общую карту;
//! - поток хоста слушает TCP-порт и принимает одного соперника;
//! - поток сеанса читает и пишет кадры, шлёт пинги и следит за тишиной;
//! - интерфейс общается с ними только через каналы: `Net::send` кладёт
//!   сообщение в очередь, `Net::poll` забирает события.
//!
//! После разрыва хост может прислать полное состояние партии (`Sync`),
//! и гость продолжит с того же места. Хеш позиции нужен, чтобы стороны
//! не разъехались незаметно: он считается одинаково и сверяется каждый ход.

use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;
use web_time::Instant;

use crate::game::{Kind, Square};
use snow::{Builder, HandshakeState, TransportState};

use crate::rulecode;

// Порты зафиксированы: игроки должны находить друг друга без настройки,
// поэтому номера не меняются между версиями. TCP — сам сеанс, UDP — маяки.
/// Порт прямого подключения (TCP).
pub const TCP_PORT: u16 = 47771;
/// Порт маяков обнаружения (UDP).
pub const UDP_PORT: u16 = 47772;
/// Сколько секунд живёт сообщение чата в памяти.
pub const CHAT_TTL_SECS: u64 = 60;
/// Максимум текста приветствия и сообщения чата.
pub const MAX_TEXT: usize = 300;
/// Максимум кадра в сети.
///
/// P1.1: в `Sync` теперь едет история ходов (до ~400 записей по 8 байт) и
/// ключи позиций (64 × 8), поэтому прежних 4096 байт перестало хватать
/// длинным партиям. Кадр по-прежнему ограничен u16-длиной (65535).
const MAX_FRAME: usize = 16384;
/// Таймаут одного чтения в сеансе.
const POLL_TIMEOUT: Duration = Duration::from_millis(50);
/// Таймаут рукопожатия.
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
/// Таймаут прямого подключения.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

const MAGIC: &[u8; 4] = b"SMHB";
const BEACON_EVERY: Duration = Duration::from_millis(900);
const PEER_TTL: Duration = Duration::from_secs(6);

const NOISE_PATTERN: &str = "Noise_XX_25519_ChaChaPoly_BLAKE2s";
/// Версия приветствия: 2 — правила едут 6 байтами (45 бит — те же, что в
/// 9-символьном коде). Других версий нет: совместимости со старыми
/// сборками не держим, а чужие версии честно отвергаются.
const GREETING_VERSION: u8 = 2;

/// Коды сообщений протокола. Значения стабильны: их видят обе стороны,
/// и смена числа сломала бы совместимость. Числа 0, 1 и 7 не используются
/// (0 — «нет сообщения», 1 — служебный кадр рукопожатия, 7 пропущен исторически).
const MSG_SEED: u8 = 2;
const MSG_MOVE: u8 = 3;
const MSG_HASH: u8 = 4;
const MSG_PAUSE: u8 = 5;
const MSG_CHAT: u8 = 6;
const MSG_BYE: u8 = 8;
const MSG_CHAIN_END: u8 = 9;
const MSG_PROMO_FREE: u8 = 10;
/// Полное состояние партии: продолжение после переподключения.
const MSG_SYNC: u8 = 11;
/// Проверка живости связи: обе стороны шлют каждые 5 секунд.
const MSG_PING: u8 = 12;
/// Какую фигуру игрок «взял в руку»: чтобы соперник видел выбор, но не ход.
const MSG_PICKED: u8 = 13;
/// Часы партии от хоста: гость подстраивает таймеры под хоста, а не живёт сам.
const MSG_CLOCK: u8 = 14;
/// Реванш (P1.1): предложение, согласие, отказ и старт новой партии.
const MSG_REMATCH: u8 = 15;
const MSG_REMATCH_ACCEPT: u8 = 16;
const MSG_REMATCH_DECLINE: u8 = 17;
const MSG_REMATCH_START: u8 = 18;
/// Сдача и ничья по согласию (P1.1).
const MSG_RESIGN: u8 = 19;
const MSG_DRAW_OFFER: u8 = 20;
const MSG_DRAW_ACCEPT: u8 = 21;
const MSG_DRAW_DECLINE: u8 = 22;

// ---------------------------------------------------------------------------
// Личность игрока
// ---------------------------------------------------------------------------

/// Имя компьютера: по нему отличаем копии игры на разных машинах.
fn machine_name() -> String {
    std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .unwrap_or_else(|_| "unknown".into())
}

/// Постоянная личность: приватный ключ Noise и короткий ID.
///
/// Открытый ключ отдельным полем не хранится: он нужен только в момент
/// чтения или создания файла, чтобы вывести ID, и после этого не читается.
#[derive(Clone)]
pub struct Identity {
    pub private: [u8; 32],
    /// 8 символов base32 из первых байт открытого ключа.
    pub id: String,
}

impl Identity {
    /// Загружает ключи из `net/keys.bin` рядом с игрой или создаёт их.
    /// ID выводится из ключа, поэтому отдельного файла ID не нужно.
    pub fn load_or_create(dir: &PathBuf) -> Identity {
        Self::load_or_create_for(dir, &machine_name())
    }

    /// То же, но с явным именем машины. Если папку игры скопировали на другой
    /// компьютер вместе с `net/keys.bin`, у обеих копий оказался бы один ID —
    /// и в поиске соперника они не увидели бы друг друга. Поэтому ключи,
    /// созданные на другой машине, заменяются новыми.
    fn load_or_create_for(dir: &PathBuf, machine: &str) -> Identity {
        let marker = dir.join("machine.txt");
        let marker_machine = std::fs::read_to_string(&marker).ok();
        let same_machine = marker_machine
            .as_deref()
            .map(|s| s.trim() == machine)
            .unwrap_or(false); // без метки не знаем, чьи это ключи — создаём новые
        if same_machine {
            if let Some(id) = Self::read_keys(dir) {
                let _ = std::fs::create_dir_all(dir);
                let _ = std::fs::write(&marker, machine);
                return id;
            }
        } else if let Some(old) = marker_machine {
            crate::logging::startup(&format!(
                "сеть: ключи созданы на другой машине ({}) — создаю новый ID",
                old.trim()
            ));
        } else if dir.join("keys.bin").exists() {
            crate::logging::startup("сеть: у ключей нет метки машины — создаю новый ID");
        }
        let id = Self::generate_keys(dir);
        let _ = std::fs::create_dir_all(dir);
        let _ = std::fs::write(&marker, machine);
        crate::logging::startup(&format!("сеть: мой ID {}", id.id_display()));
        id
    }

    /// Читает `keys.bin`: 64 байта, приватный ключ и открытый подряд.
    ///
    /// Длина проверяется строго: файл мог быть обрезан при копировании, и тогда
    /// лучше создать новый ID, чем падать на неверном размере.
    fn read_keys(dir: &PathBuf) -> Option<Identity> {
        let bytes = std::fs::read(dir.join("keys.bin")).ok()?;
        if bytes.len() != 64 {
            return None;
        }
        let mut private = [0u8; 32];
        let mut public = [0u8; 32];
        private.copy_from_slice(&bytes[..32]);
        public.copy_from_slice(&bytes[32..]);
        let id = id_from_public(&public)?;
        Some(Identity { private, id })
    }

    /// Генерирует новую пару ключей и сохраняет её в `keys.bin`.
    ///
    /// ID выводится из открытого ключа, поэтому менять ключи и ID можно только
    /// вместе: иначе соперник увидит одно имя, а проверка ключа не сойдётся.
    fn generate_keys(dir: &PathBuf) -> Identity {
        let params: snow::params::NoiseParams =
            NOISE_PATTERN.parse().expect("известный шаблон Noise");
        let kp = Builder::new(params)
            .generate_keypair()
            .expect("генерация ключей");
        let mut private = [0u8; 32];
        let mut public = [0u8; 32];
        private.copy_from_slice(&kp.private);
        public.copy_from_slice(&kp.public);
        let mut bytes = Vec::with_capacity(64);
        bytes.extend_from_slice(&private);
        bytes.extend_from_slice(&public);
        let _ = std::fs::create_dir_all(dir);
        let _ = std::fs::write(dir.join("keys.bin"), bytes);
        let id = id_from_public(&public).expect("валидный ключ");
        Identity { private, id }
    }

    /// ID для показа: `XXXX-XXXX`.
    pub fn id_display(&self) -> String {
        display_id(&self.id)
    }
}

/// ID из открытого ключа: первые 5 байт в base32.
pub fn id_from_public(public: &[u8]) -> Option<String> {
    if public.len() < 5 {
        return None;
    }
    Some(rulecode::base32(&public[..5]))
}

/// `XXXXXXXX` → `XXXX-XXXX` для показа.
pub fn display_id(id: &str) -> String {
    if id.len() == 8 {
        format!("{}-{}", &id[..4], &id[4..])
    } else {
        id.to_string()
    }
}

/// Проверяет, что строка — допустимый ID.
pub fn valid_id(id: &str) -> bool {
    rulecode::decode_id(id).is_some()
}

// ---------------------------------------------------------------------------
// Обнаружение игроков в локальной сети
// ---------------------------------------------------------------------------

/// Игрок, замеченный в локальной сети.
///
/// `last_seen` обновляется на каждом маяке, а `list` отбрасывает записи
/// старше `PEER_TTL`: пропавший игрок исчезает из списка сам, без отдельного
/// сообщения «я ушёл».
#[derive(Clone, Debug)]
pub struct PeerInfo {
    pub id: String,
    /// Код правил, которые игрок выставил в настройках: показывается в списке
    /// «игроки рядом», чтобы видеть условия партии ещё до подключения.
    pub rules: Option<String>,
    pub addr: SocketAddr,
    pub last_seen: Instant,
}

/// Фоновое обнаружение: маяки раз в секунду, список обновляется сам.
///
/// Поток живёт до `stop`: флаг атомарный, поэтому остановка не требует
/// соединения, а `join` дожидается выхода, чтобы не оставить висящий сокет.
pub struct Discovery {
    peers: Arc<Mutex<HashMap<String, PeerInfo>>>,
    /// Код правил, который уходит в маяке. Меняется, когда игрок правит
    /// настройки партии, поэтому лежит под мьютексом и читается каждым маяком.
    beacon_rules: Arc<Mutex<String>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Discovery {
    /// Открывает сокет и запускает поток маяков.
    ///
    /// Сокет создаётся здесь, а не в потоке: если порт занят, вызывающий
    /// сразу узнает об этом и игра останется без обнаружения, но с рабочим
    /// прямым подключением по адресу.
    fn start(identity: &Identity) -> io::Result<Discovery> {
        let socket = open_discovery_socket()?;
        let peers = Arc::new(Mutex::new(HashMap::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let beacon_rules = Arc::new(Mutex::new(String::new()));
        let my_id = identity.id.clone();
        let tcp_port = TCP_PORT;
        let peers2 = peers.clone();
        let stop2 = stop.clone();
        let rules2 = beacon_rules.clone();
        let thread = thread::spawn(move || {
            discovery_loop(socket, my_id, rules2, tcp_port, peers2, stop2);
        });
        Ok(Discovery {
            peers,
            beacon_rules,
            stop,
            thread: Some(thread),
        })
    }

    /// Обновляет код правил, который уходит в маяке.
    pub fn set_rules(&self, code: &str) {
        let mut guard = self.beacon_rules.lock().unwrap();
        if guard.as_str() != code {
            *guard = code.to_string();
        }
    }

    /// Свежий список игроков рядом.
    ///
    /// Просроченные записи удаляются здесь же, при чтении: отдельный
    /// чистящий поток не нужен, а список всегда отражает «кто виден сейчас».
    /// Сортировка по ID даёт стабильный порядок, чтобы список не прыгал
    /// в интерфейсе.
    pub fn list(&self) -> Vec<PeerInfo> {
        let mut peers = self.peers.lock().unwrap();
        peers.retain(|_, p| p.last_seen.elapsed() < PEER_TTL);
        let mut out: Vec<PeerInfo> = peers.values().cloned().collect();
        out.sort_by(|a, b| a.id.cmp(&b.id));
        out
    }

    /// Останавливает поток обнаружения и дожидается его выхода.
    fn stop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// UDP-сокет на общем порту: SO_REUSEADDR позволяет нескольким копиям игры
/// на одной машине одновременно получать маяки.
fn open_discovery_socket() -> io::Result<UdpSocket> {
    // Ошибку видно в logs/startup.log: без сокета игроков рядом не найти.
    let sock = socket2::Socket::new(
        socket2::Domain::IPV4,
        socket2::Type::DGRAM,
        Some(socket2::Protocol::UDP),
    )?;
    let _ = sock.set_reuse_address(true);
    let _ = sock.set_broadcast(true);
    let _ = sock.set_nonblocking(true);
    let addr: std::net::SocketAddr = (Ipv4Addr::UNSPECIFIED, UDP_PORT).into();
    if let Err(err) = sock.bind(&addr.into()) {
        crate::logging::startup(&format!("сеть: UDP-порт {UDP_PORT} занят: {err}"));
        return Err(err);
    }
    Ok(UdpSocket::from(sock))
}

/// Свой IPv4 в локальной сети: узнаём подключением UDP-сокета к внешнему
/// адресу (пакеты не уходят). Нужен, чтобы назвать адрес для подключения.
pub fn local_ip() -> Option<Ipv4Addr> {
    let probe = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    probe.connect((Ipv4Addr::new(8, 8, 8, 8), 80)).ok()?;
    match probe.local_addr().ok()? {
        std::net::SocketAddr::V4(addr) => Some(*addr.ip()),
        _ => None,
    }
}

/// Куда рассылать маяки. Глобальный broadcast сами роутеры часто режут,
/// поэтому добавляем широковещательный адрес своей подсети: узнаём свой IP
/// подключением UDP-сокета к внешнему адресу (пакеты при этом не уходят).
fn broadcast_targets() -> Vec<Ipv4Addr> {
    let mut out = vec![Ipv4Addr::BROADCAST, Ipv4Addr::LOCALHOST];
    if let Ok(probe) = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)) {
        if probe.connect((Ipv4Addr::new(8, 8, 8, 8), 80)).is_ok() {
            if let Ok(std::net::SocketAddr::V4(local)) = probe.local_addr() {
                let o = local.ip().octets();
                let subnet24 = Ipv4Addr::new(o[0], o[1], o[2], 255);
                let subnet16 = Ipv4Addr::new(o[0], o[1], 255, 255);
                if !out.contains(&subnet24) {
                    out.push(subnet24);
                }
                if !out.contains(&subnet16) {
                    out.push(subnet16);
                }
            }
        }
    }
    out
}

/// Поток обнаружения: рассылает свои маяки и разбирает чужие.
///
/// Маяки идут чаще срока жизни (`BEACON_EVERY` против `PEER_TTL`), чтобы
/// потеря одного пакета не выкидывала игрока из списка. Периодически
/// (раз в секунду) список чистится от тех, кто молчит дольше `PEER_TTL`.
fn discovery_loop(
    socket: UdpSocket,
    my_id: String,
    my_rules: Arc<Mutex<String>>,
    tcp_port: u16,
    peers: Arc<Mutex<HashMap<String, PeerInfo>>>,
    stop: Arc<AtomicBool>,
) {
    let targets = broadcast_targets();
    crate::logging::startup(&format!(
        "сеть: маяки UDP {} → {}",
        UDP_PORT,
        targets
            .iter()
            .map(|a| a.to_string())
            .collect::<Vec<_>>()
            .join(", ")
    ));
    let my_ip = local_ip();
    let mut warned_clone = false;
    let mut last_beacon = Instant::now() - BEACON_EVERY;
    let mut last_prune = Instant::now();
    let mut buf = [0u8; 128];
    loop {
        if stop.load(Ordering::SeqCst) {
            return;
        }
        if last_beacon.elapsed() >= BEACON_EVERY {
            let rules = my_rules.lock().unwrap().clone();
            let beacon = encode_beacon(&my_id, &rules, tcp_port);
            for target in &targets {
                let _ = socket.send_to(&beacon, (*target, UDP_PORT));
            }
            last_beacon = Instant::now();
        }
        loop {
            match socket.recv_from(&mut buf) {
                Ok((n, src)) => {
                    if let Some((id, rules, port)) = parse_beacon(&buf[..n]) {
                        if id == my_id && !warned_clone {
                            // Тот же ID с чужого адреса — ключи скопированы
                            // с другой машины. Такой соперник не появится в
                            // списке, поэтому пишем подсказку в лог.
                            let own = my_ip.map(std::net::IpAddr::V4);
                            if own != Some(src.ip()) && !src.ip().is_loopback() {
                                warned_clone = true;
                                crate::logging::startup(&format!(
                                    "сеть: на адресе {src} тот же ID — ключи скопированы с другой машины"
                                ));
                            }
                        }
                        if id != my_id {
                            let addr = SocketAddr::new(src.ip(), port);
                            let fresh = {
                                let mut map = peers.lock().unwrap();
                                let fresh = !map.contains_key(&id);
                                map.insert(
                                    id.clone(),
                                    PeerInfo {
                                        id: id.clone(),
                                        rules,
                                        addr,
                                        last_seen: Instant::now(),
                                    },
                                );
                                fresh
                            };
                            if fresh {
                                crate::logging::startup(&format!(
                                    "сеть: найден игрок рядом {id} {addr}"
                                ));
                            }
                        }
                    }
                }
                Err(_) => break,
            }
        }
        if last_prune.elapsed() >= PEER_TTL {
            peers.lock().unwrap().retain(|_, p| p.last_seen.elapsed() < PEER_TTL);
            last_prune = Instant::now();
        }
        thread::sleep(Duration::from_millis(100));
    }
}

/// Маяк: магия, 8 символов ID, код правил, порт TCP в big-endian.
///
/// Код правил — всегда 9 символов `XXXX-XXXXX` (без разделителя). Маяк
/// занимает 23 байта.
///
/// Формат намеренно простой: маяк летит широковещательно, и каждая копия
/// игры должна отбросить чужой UDP-трафик по магии — поэтому первые четыре
/// байта всегда `SMHB`. Код правил в маяке нужен, чтобы список «игроки
/// рядом» сразу показывал условия партии, а код приглашения оставался
/// коротким — только ID.
fn encode_beacon(id: &str, rules: &str, tcp_port: u16) -> Vec<u8> {
    // Код правил в маяке — без разделителя, всегда 9 символов. Пока
    // настройки ещё не передали (сразу после старта) шлём нули: такой код
    // не разберётся, и сосед просто не увидит правил — это лучше паники в
    // фоновом потоке.
    let src: Vec<u8> = rules
        .bytes()
        .filter(|b| *b != b'-' && *b != b'+')
        .collect();
    let mut code = [b'0'; 9];
    for (slot, byte) in code.iter_mut().zip(src.iter()) {
        *slot = *byte;
    }
    let mut b = Vec::with_capacity(4 + 8 + 9 + 2);
    b.extend_from_slice(MAGIC);
    b.extend_from_slice(id.as_bytes());
    b.extend_from_slice(&code);
    b.extend_from_slice(&tcp_port.to_be_bytes());
    b
}

/// Разбирает маяк. Строгая длина (23 байта) и проверка ID отсекают
/// случайные пакеты: мусор в широковещательном порту — обычное дело, и он
/// не должен попадать в список игроков. Код правил показываем в привычном
/// виде с дефисом; нечитаемый код — «правил нет».
fn parse_beacon(bytes: &[u8]) -> Option<(String, Option<String>, u16)> {
    if bytes.len() != 23 || &bytes[..4] != MAGIC {
        return None;
    }
    let id = std::str::from_utf8(&bytes[4..12]).ok()?;
    if !valid_id(id) {
        return None;
    }
    let rules = std::str::from_utf8(&bytes[12..21]).ok()?;
    let rules = rulecode::decode(rules).map(|r| rulecode::encode(&r));
    let port = u16::from_be_bytes([bytes[21], bytes[22]]);
    Some((id.to_string(), rules, port))
}

// ---------------------------------------------------------------------------
// Протокол
// ---------------------------------------------------------------------------

/// Роль в партии. Цвет роли не задаёт: сторону выбирает хост (по умолчанию
/// он играет белыми; см. `net_side_for` в main.rs). Белые всегда ходят первыми.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Role {
    Host,
    Joiner,
}

/// Приветствие — единственное сообщение каждой стороны до начала партии.
#[derive(Clone, Debug)]
pub struct Greeting {
    pub id: String,
    pub rules: rulecode::Rules,
    pub text: String,
    /// Флаги настроек игрока (бит 0 — чат в окне паузы, бит 1 — хост играет
    /// чёрными, бит 2 — «превращение в бою завершает ход»). Гость наследует
    /// настройки хоста, чтобы у обоих было одинаковое поведение.
    pub settings: u8,
}

/// Собирает приветствие для рукопожатия.
///
/// Раскладка: версия (1 байт), ID (8), правила (6 байт — те же 45 бит,
/// что в коде), длина текста (2, little-endian), текст, флаги настроек (1).
/// Версия одна — 2; чужие версии отвергаются.
///
/// Правила едут байтами, а не текстовым кодом: канал уже шифруется и
/// аутентифицируется, так что CRC для обнаружения порчи не нужен, а версия
/// формата в байтах отсекает сборку с другой раскладкой. Текстовый код
/// с контрольной суммой остаётся для людей — в логах и в поле «код правил».
fn encode_greeting(g: &Greeting) -> Vec<u8> {
    let rules = rulecode::to_bytes(&g.rules);
    let mut b = Vec::with_capacity(18 + MAX_TEXT + 1);
    b.push(GREETING_VERSION);
    b.extend_from_slice(g.id.as_bytes());
    b.extend_from_slice(&rules);
    let text = truncate_utf8(&g.text, MAX_TEXT);
    b.extend_from_slice(&(text.len() as u16).to_le_bytes());
    b.extend_from_slice(text);
    // Флаги настроек — в хвосте: старые сборки их просто не читают.
    b.push(g.settings);
    b
}

/// Разбирает приветствие, проверяя каждый шаг: версию, ID, код правил,
/// границы текста. Любое несоответствие — ошибка соединения, а не паника:
/// приветствие приходит из сети и может быть чем угодно.
fn decode_greeting(bytes: &[u8]) -> io::Result<Greeting> {
    // Одна версия — 2: версия (1) + ID (8) + правила (6) + длина текста (2).
    if bytes.len() < 17 {
        return Err(bad("приветствие"));
    }
    if bytes[0] != GREETING_VERSION {
        return Err(bad("приветствие"));
    }
    let id = std::str::from_utf8(&bytes[1..9]).map_err(|_| bad("ID"))?;
    if !valid_id(id) {
        return Err(bad("ID"));
    }
    let head = 9 + 6;
    if bytes.len() < head + 2 {
        return Err(bad("приветствие"));
    }
    let rules = rulecode::from_bytes(&bytes[9..head]).ok_or_else(|| bad("правила"))?;
    let text_len = u16::from_le_bytes([bytes[head], bytes[head + 1]]) as usize;
    let rest = &bytes[head + 2..];
    if text_len > rest.len() {
        return Err(bad("приветствие"));
    }
    let text = std::str::from_utf8(&rest[..text_len]).map_err(|_| bad("текст"))?;
    let settings = rest.get(text_len).copied().unwrap_or(0);
    Ok(Greeting {
        id: id.to_string(),
        rules,
        text: text.to_string(),
        settings,
    })
}

/// Ошибка «неверное поле протокола» с человекочитаемым именем поля.
fn bad(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("неверный {what}"))
}

/// Обрезает строку до `max` байт, не разрывая UTF-8.
///
/// Простое `&s[..max]` паниковало бы на многобайтном символе. Поэтому конец
/// сдвигается назад, пока байт не станет началом символа (старшие биты
/// `10xxxxxx` — продолжение).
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

/// Сообщение интерфейса → сеть.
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
    /// Завершить серию взятий без хода (когда взятие необязательно).
    ChainEnd,
    /// Свободное превращение после сумерек: игрок выбрал фигуру без хода.
    PromoFree { sq: Square, kind: Kind },
    /// Полное состояние партии: хост пересылает его гостю после реконнекта.
    Sync(Vec<u8>),
    /// Внутренний пинг: поддержание связи, в интерфейс не попадает.
    Ping,
    /// Выбранная (взятая в руку) фигура; None — ничего не выбрано.
    Picked(Option<Square>),
    /// Часы партии: хост присылает свои таймеры, гость по ним выравнивается.
    Clock {
        phase: u8,
        phase_left: u16,
        move_left: u16,
    },
    /// Реванш: предложение (любая сторона). `swap` — поменяться цветами.
    Rematch { swap: bool },
    /// Гость согласен на реванш; `swap` — смена цвета, на которую он согласен.
    RematchAccept { swap: bool },
    /// Отказ от реванша.
    RematchDecline,
    /// Хост начинает реванш: новый seed и кто играет белыми.
    RematchStart { seed: u64, host_black: bool },
    /// Сдача: победа присуждается сопернику.
    Resign,
    /// Предложение ничьей.
    DrawOffer,
    /// Согласие на ничью.
    DrawAccept,
    /// Отказ от ничьей.
    DrawDecline,
}

/// Событие сети → интерфейс.
#[derive(Clone, Debug)]
pub enum NetEvent {
    Connected {
        role: Role,
        peer_id: String,
        rules: rulecode::Rules,
        text: String,
        /// Флаги настроек соперника: гость наследует настройки хоста.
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
        /// Хеш позиции после хода. Номер полухода в событии не нужен:
        /// сверка идёт по хешу, а он и так однозначен для позиции.
        hash: u64,
    },
    Pause(bool),
    Chat(String),
    Bye(String),
    /// Завершить серию взятий без хода (когда взятие необязательно).
    ChainEnd,
    /// Свободное превращение после сумерек: игрок выбрал фигуру без хода.
    PromoFree { sq: Square, kind: Kind },
    /// Полное состояние партии: продолжение после переподключения.
    Sync(Vec<u8>),
    /// Внутренний пинг — признак живой связи; обрабатывается в session_loop.
    Ping,
    Disconnected(String),
    Failed(String),
    /// Соперник выбрал фигуру: видно, какой фигурой он собирается ходить.
    Picked(Option<Square>),
    /// Часы партии от хоста (в десятых долях секунды).
    Clock {
        phase: u8,
        phase_left: u16,
        move_left: u16,
    },
    /// Соперник предлагает реванш; `swap` — поменяться цветами.
    Rematch { swap: bool },
    /// Соперник согласен на реванш; `swap` — смена цвета, на которую он согласен.
    RematchAccept { swap: bool },
    /// Соперник отклонил реванш.
    RematchDecline,
    /// Хост начал реванш: новый seed и кто играет белыми.
    RematchStart { seed: u64, host_black: bool },
    /// Соперник сдался.
    Resign,
    /// Соперник предлагает ничью.
    DrawOffer,
    /// Соперник согласен на ничью.
    DrawAccept,
    /// Соперник отклонил ничью.
    DrawDecline,
}

/// Клетка в один байт: `f * 8 + r`.
///
/// Влезает в 6 бит (0..63), поэтому 0xFF остаётся свободным маркером
/// «клетки нет» — им кодируется отсутствие взятия или выбранной фигуры.
fn sq_byte(sq: Square) -> u8 {
    (sq.0 * 8 + sq.1) as u8
}

/// Обратное к `sq_byte`; 0xFF и значения за пределами доски — None.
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

/// Фигура превращения в один байт. Пешка превращается только в ферзя,
/// поэтому 0 означает «нет превращения», а ферзь — единицу.
fn kind_byte(kind: Kind) -> u8 {
    match kind {
        Kind::Queen => 1,
        Kind::Rook => 2,
        Kind::Bishop => 3,
        Kind::Knight => 4,
        _ => 0,
    }
}

/// Обратное к `kind_byte`. 0 и неизвестные значения — None: превращения нет.
fn kind_from_byte(b: u8) -> Option<Kind> {
    match b {
        1 => Some(Kind::Queen),
        2 => Some(Kind::Rook),
        3 => Some(Kind::Bishop),
        4 => Some(Kind::Knight),
        _ => None,
    }
}

/// Кодирует исходящее сообщение: первый байт — код типа, дальше поля.
///
/// Все числа little-endian, кроме порта в маяке: так проще и одинаково
/// на обеих сторонах, а порядок байтов задан явно, поэтому протокол
/// не зависит от архитектуры.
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

/// Текстовое сообщение: код, длина (2 байта), текст.
///
/// Длина ограничена `MAX_TEXT`, а не `u16`: приветствие и чат короткие,
/// и обрезать длинный текст лучше на отправителе, чем раздувать кадр.
fn text_msg(kind: u8, text: &str) -> Vec<u8> {
    let bytes = truncate_utf8(text, MAX_TEXT);
    let mut b = Vec::with_capacity(3 + bytes.len());
    b.push(kind);
    b.extend_from_slice(&(bytes.len() as u16).to_le_bytes());
    b.extend_from_slice(bytes);
    b
}

/// Разбирает входящее сообщение. None — неизвестный тип или битые поля.
///
/// Каждая ветка сама проверяет длину: сообщение пришло из сети, и доверять
/// его структуре нельзя. Неизвестный тип означает несовместимую версию —
/// соединение закрывается вызывающим кодом.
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
            // Номер полухода передаётся в кадре ради единообразия протокола,
            // но для сверки не нужен: позицию определяет хеш.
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

/// Читает текст с двухбайтным префиксом длины.
///
/// UTF-8 декодируется «мягко» (`from_utf8_lossy`): битый байт в чате
/// не должен рвать сеанс, достаточно заменить его символом-заменителем.
fn parse_text(rest: &[u8]) -> Option<String> {
    let (len_b, text) = rest.split_first_chunk::<2>()?;
    let len = u16::from_le_bytes(*len_b) as usize;
    if len > text.len() {
        return None;
    }
    Some(String::from_utf8_lossy(&text[..len]).into_owned())
}

/// Хеш позиции: доска, очередь хода, фаза, полуход и состояние генератора.
/// Обе стороны считают одинаково — расхождение означает разъехавшиеся партии.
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
                    // Флаги «Ловушек» (0.25.1): король без дамки и задержанная
                    // фигура. В дефолтном состоянии хеш прежний.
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
    // «Ловушки го»: камни и пул входят в позицию — иначе хеш не заметит
    // разницы между партиями с разными минами.
    mix(&mut h, g.go_stones[0]);
    mix(&mut h, g.go_stones[1]);
    mix(&mut h, g.go_pool[0] as u64);
    mix(&mut h, g.go_pool[1] as u64);
    // Режим мин входит в хеш только когда он не «для всех» — старые хеши
    // дефолтных позиций не меняются.
    if g.mine_mode != crate::game::MineMode::All {
        mix(&mut h, 0x42);
        mix(&mut h, g.mine_mode.as_u8() as u64);
    }
    h
}

/// Перемешивает значение в хеш: умножение на золотое сечение плюс поворот.
///
/// Конструкция в стиле FNV/xxHash: умножение разносит биты по всему слову,
/// поворот мешает их между байтами, поэтому изменение одной фигуры меняет
/// хеш целиком. Криптостойкость здесь не нужна — только чувствительность
/// к расхождениям.
fn mix(h: &mut u64, v: u64) {
    *h ^= v.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    *h = h.rotate_left(27);
    *h = h.wrapping_mul(0x2545_F491_4F6C_DD1D);
}

// ---------------------------------------------------------------------------
// Кадры и рукопожатие
// ---------------------------------------------------------------------------

/// Кадровый слой поверх TCP: длина (2 байта, big-endian) и тело.
///
/// TCP — поток байтов без границ сообщений, поэтому длина нужна явно.
/// Буфер копится между вызовами: неполный кадр остаётся до следующего
/// чтения, а неполные данные не теряются.
struct FrameReader {
    stream: TcpStream,
    buf: Vec<u8>,
}

impl FrameReader {
    fn new(stream: TcpStream) -> Self {
        FrameReader {
            stream,
            buf: Vec::new(),
        }
    }

    /// Пишет кадр: сначала длина, потом тело. `flush` обязателен —
    /// иначе кадр может застрять в буфере сокета до следующего сообщения.
    fn write_frame(&mut self, data: &[u8]) -> io::Result<()> {
        let len: u16 = data
            .len()
            .try_into()
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "кадр велик"))?;
        self.stream.write_all(&len.to_be_bytes())?;
        self.stream.write_all(data)?;
        self.stream.flush()
    }

    /// Читает один кадр. Ok(None) — данных пока нет; Err — разрыв или мусор.
    ///
    /// Сначала проверяется уже накопленный буфер: возможно, кадр пришёл
    /// целиком в прошлый раз. Только потом читается сокет. `MAX_FRAME`
    /// защищает от «кадра» с длиной 65535, за которым ничего не следует.
    fn read_frame(&mut self, timeout: Duration) -> io::Result<Option<Vec<u8>>> {
        self.stream.set_read_timeout(Some(timeout))?;
        loop {
            if self.buf.len() >= 2 {
                let len = u16::from_be_bytes([self.buf[0], self.buf[1]]) as usize;
                if len > MAX_FRAME {
                    return Err(io::Error::new(io::ErrorKind::InvalidData, "кадр велик"));
                }
                if self.buf.len() >= 2 + len {
                    let frame: Vec<u8> = self.buf[2..2 + len].to_vec();
                    self.buf.drain(..2 + len);
                    return Ok(Some(frame));
                }
            }
            let mut tmp = [0u8; 2048];
            match self.stream.read(&mut tmp) {
                Ok(0) => {
                    return Err(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        "соединение закрыто",
                    ))
                }
                Ok(n) => self.buf.extend_from_slice(&tmp[..n]),
                Err(e)
                    if e.kind() == io::ErrorKind::WouldBlock
                        || e.kind() == io::ErrorKind::TimedOut =>
                {
                    return Ok(None)
                }
                Err(e) => return Err(e),
            }
        }
    }
}

/// Оборачивает ошибку Noise в `io::Error`, чтобы не тянуть тип snow наружу.
fn noise_err(e: snow::Error) -> io::Error {
    io::Error::new(io::ErrorKind::Other, e.to_string())
}

/// Пишет одно рукопожатное сообщение с полезной нагрузкой.
///
/// Запас `+160` байт — под теги и служебные поля Noise; `write_message`
/// возвращает фактическую длину, по ней и пишется кадр.
fn hs_write(stream: &mut TcpStream, hs: &mut HandshakeState, payload: &[u8]) -> io::Result<()> {
    let mut buf = vec![0u8; payload.len() + 160];
    let n = hs.write_message(payload, &mut buf).map_err(noise_err)?;
    let len: u16 = n
        .try_into()
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "кадр велик"))?;
    stream.write_all(&len.to_be_bytes())?;
    stream.write_all(&buf[..n])?;
    stream.flush()
}

/// Читает одно рукопожатное сообщение и расшифровывает нагрузку.
///
/// Здесь `read_exact`, а не таймаут-цикл: рукопожатие либо укладывается
/// в `HANDSHAKE_TIMEOUT`, либо считается провалившимся.
fn hs_read(stream: &mut TcpStream, hs: &mut HandshakeState) -> io::Result<Vec<u8>> {
    let mut len_b = [0u8; 2];
    stream.read_exact(&mut len_b)?;
    let len = u16::from_be_bytes(len_b) as usize;
    if len > MAX_FRAME {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "кадр велик"));
    }
    let mut frame = vec![0u8; len];
    stream.read_exact(&mut frame)?;
    let mut out = vec![0u8; frame.len()];
    let n = hs.read_message(&frame, &mut out).map_err(noise_err)?;
    out.truncate(n);
    Ok(out)
}

/// Рукопожатие Noise_XX: обмен приветствиями и переход в транспортный режим.
///
/// Роли асимметричны: инициатор (гость) шлёт первое пустое сообщение, затем
/// получает приветствие хоста и отвечает своим; ответчик (хост) наоборот.
/// Приветствие — единственная полезная нагрузка в рукопожатии, дальше идёт
/// шифрованный транспорт. `into_transport_mode` фиксирует ключи сеанса.
fn handshake(
    stream: &mut TcpStream,
    identity: &Identity,
    role: Role,
    greeting: &Greeting,
) -> io::Result<(TransportState, Greeting)> {
    let _ = stream.set_nodelay(true);
    let _ = stream.set_read_timeout(Some(HANDSHAKE_TIMEOUT));
    let _ = stream.set_write_timeout(Some(HANDSHAKE_TIMEOUT));
    let params: snow::params::NoiseParams =
        NOISE_PATTERN.parse().expect("известный шаблон Noise");
    let builder = Builder::new(params)
        .local_private_key(&identity.private)
        .map_err(noise_err)?;
    let mut hs = match role {
        Role::Host => builder.build_responder(),
        Role::Joiner => builder.build_initiator(),
    }
    .map_err(noise_err)?;
    let my = encode_greeting(greeting);
    let their = match role {
        Role::Joiner => {
            hs_write(stream, &mut hs, b"")?;
            let msg = hs_read(stream, &mut hs)?;
            let their = decode_greeting(&msg)?;
            hs_write(stream, &mut hs, &my)?;
            their
        }
        Role::Host => {
            let _ = hs_read(stream, &mut hs)?;
            hs_write(stream, &mut hs, &my)?;
            let msg = hs_read(stream, &mut hs)?;
            decode_greeting(&msg)?
        }
    };
    let transport = hs.into_transport_mode().map_err(noise_err)?;
    Ok((transport, their))
}

/// Заявленный ID обязан совпадать с настоящим ключом соперника.
///
/// ID — это первые 5 байт открытого ключа в base32, поэтому подделать его,
/// не имея приватного ключа, нельзя. Проверка закрывает случай, когда
/// соперник прислал чужой ID в приветствии, но ключ при рукопожатии отдал
/// свой — без неё интерфейс показывал бы не того игрока.
fn verify_peer(noise: &TransportState, claimed_id: &str) -> Result<(), String> {
    let Some(remote) = noise.get_remote_static() else {
        return Err("соперник не передал ключ".into());
    };
    match id_from_public(remote) {
        Some(real) if real == claimed_id => Ok(()),
        Some(real) => Err(format!(
            "ID соперника не совпадает с его ключом: {} ≠ {}",
            display_id(claimed_id),
            display_id(&real)
        )),
        None => Err("некорректный ключ соперника".into()),
    }
}

// ---------------------------------------------------------------------------
// Сеанс
// ---------------------------------------------------------------------------

/// Сведения об активном сеансе.
#[derive(Clone, Debug)]
pub struct SessionInfo {
    pub peer_id: String,
    pub peer_addr: SocketAddr,
}

struct NetState {
    outbox: Option<Sender<OutMsg>>,
    stop: Option<Arc<AtomicBool>>,
    session: Option<SessionInfo>,
    greeting: String,
    rules: rulecode::Rules,
    /// Флаги настроек, которые уходят в приветствии.
    settings: u8,
}

impl Default for NetState {
    fn default() -> Self {
        NetState {
            outbox: None,
            stop: None,
            session: None,
            greeting: String::new(),
            rules: rulecode::Rules::from_game(&crate::game::Game::new(20.0)),
            settings: 0,
        }
    }
}

/// Сетевой контекст приложения: обнаружение, сеанс, события.
///
/// Владение потоками сосредоточено здесь: `host_thread` — ожидание
/// подключения, `Discovery` — маяки, а поток сеанса живёт отдельно
/// и управляется через `state.stop`. Все обращения к состоянию идут через
/// мьютекс, потому что потоки и интерфейс работают одновременно.
pub struct Net {
    pub identity: Identity,
    pub discovery: Option<Discovery>,
    events_tx: Sender<NetEvent>,
    events_rx: Receiver<NetEvent>,
    state: Arc<Mutex<NetState>>,
    host_stop: Arc<AtomicBool>,
    host_thread: Option<JoinHandle<()>>,
}

impl Net {
    /// Обновляет код правил в маяке (для списка «игроки рядом»).
    pub fn set_beacon_rules(&self, code: &str) {
        if let Some(d) = &self.discovery {
            d.set_rules(code);
        }
    }

    /// Создаёт контекст. None — нет доступа к исполняемому файлу.
    pub fn new() -> Option<Net> {
        let dir = data_dir()?;
        let identity = Identity::load_or_create(&dir);
        let (tx, rx) = mpsc::channel();
        let discovery = Discovery::start(&identity).ok();
        Some(Net {
            identity,
            discovery,
            events_tx: tx,
            events_rx: rx,
            state: Arc::new(Mutex::new(NetState::default())),
            host_stop: Arc::new(AtomicBool::new(false)),
            host_thread: None,
        })
    }

    /// Мой ID для показа (`XXXX-XXXX`).
    pub fn my_id(&self) -> String {
        self.identity.id_display()
    }

    /// Игроки рядом.
    pub fn peers(&self) -> Vec<PeerInfo> {
        match &self.discovery {
            Some(d) => d.list(),
            None => Vec::new(),
        }
    }

    /// Текст приветствия, который увидит соперник при подключении.
    pub fn set_greeting(&self, text: String) {
        self.state.lock().unwrap().greeting = text;
    }

    /// Текущие правила партии — они уходят в приветствии.
    pub fn set_rules(&self, rules: rulecode::Rules) {
        self.state.lock().unwrap().rules = rules;
    }

    /// Флаги настроек для приветствия: гость их наследует от хоста.
    pub fn set_settings(&self, flags: u8) {
        self.state.lock().unwrap().settings = flags;
    }

    /// Сведения об активном сеансе, если он есть.
    pub fn session(&self) -> Option<SessionInfo> {
        self.state.lock().unwrap().session.clone()
    }

    /// Начать ждать подключения.
    ///
    /// Повторный вызов ничего не делает, пока сеанс уже есть или поток
    /// ожидания ещё работает. Поток принимает только одного соперника
    /// и завершается сам, как только сеанс установлен.
    ///
    /// P1.1: после обрыва (сеанса больше нет, а прежний поток уже завершён)
    /// `host()` снова запускает ожидание — иначе хост не мог принять
    /// вернувшегося соперника: старый `host_thread` оставался `Some`.
    pub fn host(&mut self) {
        if self.session().is_some() {
            return;
        }
        if self.host_thread.as_ref().map(|t| !t.is_finished()).unwrap_or(false) {
            return;
        }
        self.host_thread = None;
        self.host_stop = Arc::new(AtomicBool::new(false));
        let identity = self.identity.clone();
        let tx = self.events_tx.clone();
        let state = self.state.clone();
        let stop = self.host_stop.clone();
        crate::logging::startup(&format!(
            "сеть: жду подключения на порту {}",
            TCP_PORT
        ));
        self.host_thread = Some(thread::spawn(move || {
            host_loop(identity, tx, state, stop);
        }));
    }

    /// Отменить ожидание.
    pub fn cancel_hosting(&mut self) {
        self.host_stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.host_thread.take() {
            let _ = t.join();
        }
    }

    /// Идёт ли ожидание подключения.
    pub fn hosting(&self) -> bool {
        self.host_thread
            .as_ref()
            .map(|t| !t.is_finished())
            .unwrap_or(false)
    }

    /// Подключиться по адресу.
    ///
    /// Соединение и рукопожатие идут в отдельном потоке: интерфейс не должен
    /// замирать на таймаутах. Исходящее соединение отменяет ожидание —
    /// две роли одновременно невозможны.
    pub fn connect(&mut self, addr: SocketAddr) {
        if self.session().is_some() {
            return;
        }
        // исходящее соединение и ожидание не совмещаются
        self.cancel_hosting();
        let identity = self.identity.clone();
        let tx = self.events_tx.clone();
        let state = self.state.clone();
        let greeting = self.greeting();
        let (rules, settings) = {
            let st = self.state.lock().unwrap();
            (st.rules, st.settings)
        };
        crate::logging::startup(&format!("сеть: подключаюсь к {addr}"));
        thread::spawn(move || {
            let stream =
                match TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT) {
                    Ok(s) => s,
                    Err(e) => {
                        let msg = match e.kind() {
                            std::io::ErrorKind::ConnectionRefused => format!(
                                "соперник не ждёт подключения: пусть нажмёт «Ждать соперника» на своей стороне"
                            ),
                            std::io::ErrorKind::TimedOut => format!(
                                "нет ответа от {addr} за 5 с: проверьте, что игра запущена и порт не блокирует сеть"
                            ),
                            _ => format!("нет связи с {addr}: {e}"),
                        };
                        crate::logging::startup(&format!("сеть: {msg}"));
                        let _ = tx.send(NetEvent::Failed(msg));
                        return;
                    }
                };
            establish(
                stream,
                &identity,
                Role::Joiner,
                &greeting,
                rules,
                settings,
                tx,
                state,
            );
        });
    }

    /// Отправить сообщение сопернику.
    ///
    /// Сообщение уходит в очередь и кодируется уже в потоке сеанса: вызов
    /// не блокирует кадр, даже если сеть тормозит. Без сеанса сообщение
    /// просто теряется.
    pub fn send(&self, msg: OutMsg) {
        let outbox = self.state.lock().unwrap().outbox.clone();
        if let Some(tx) = outbox {
            let _ = tx.send(msg);
        }
    }

    /// События, накопившиеся за кадр.
    /// События, накопившиеся за кадр.
    ///
    /// Канал неблокирующий: забирается всё, что пришло, и сразу отдаётся
    /// интерфейсу. События не теряются, даже если кадр был длинным.
    pub fn poll(&self) -> Vec<NetEvent> {
        let mut out = Vec::new();
        while let Ok(ev) = self.events_rx.try_recv() {
            out.push(ev);
        }
        out
    }

    /// Закрыть сеанс: прощание и разрыв.
    ///
    /// Поток сеанса получает `Bye` и сам завершается, увидев его в очереди.
    /// `stop` выставляется дополнительно — на случай, если отправка
    /// не удалась.
    pub fn close_session(&mut self, reason: &str) {
        let (outbox, stop) = {
            let mut st = self.state.lock().unwrap();
            (st.outbox.take(), st.stop.take())
        };
        if let Some(tx) = &outbox {
            let _ = tx.send(OutMsg::Bye(reason.to_string()));
        }
        if let Some(stop) = stop {
            stop.store(true, Ordering::SeqCst);
        }
        self.state.lock().unwrap().session = None;
    }

    /// Сеанс оборвался без прощания: освободить слот без попытки попрощаться.
    pub fn mark_dropped(&mut self) {
        let mut st = self.state.lock().unwrap();
        st.outbox = None;
        st.stop = None;
        st.session = None;
    }

    fn greeting(&self) -> String {
        self.state.lock().unwrap().greeting.clone()
    }

    /// Остановить всё перед выходом.
    ///
    /// Пауза 220 мс после `Bye` — не магия: поток сеанса должен успеть
    /// закодировать и записать прощание, иначе соперник увидит не «вышел
    /// из игры», а обрыв связи и предложит восстановление.
    pub fn shutdown(&mut self) {
        self.close_session("закрыто");
        // Даём сеансу отправить «прощай»: иначе соперник увидит обрыв связи,
        // а не сообщение «соперник вышел из игры».
        thread::sleep(Duration::from_millis(220));
        self.cancel_hosting();
        if let Some(mut d) = self.discovery.take() {
            d.stop();
        }
    }
}

impl Drop for Net {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Каталог сетевых данных: рядом с исполняемым файлом, как и логи.
///
/// Игра носится на флешке, поэтому ключи и метка машины должны лежать
/// вместе с ней, а не в профиле пользователя.
fn data_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    Some(exe.parent()?.to_path_buf())
}

/// Завершает рукопожатие и запускает цикл сеанса.
///
/// Порядок: рукопожатие → проверка, что ID соперника соответствует его
/// ключу → запуск потока сеанса → публикация сеанса в общем состоянии →
/// событие `Connected` для интерфейса. Реконнект устроен так же, только
/// гость дополнительно получает `Sync` с полным состоянием партии.
fn establish(
    mut stream: TcpStream,
    identity: &Identity,
    role: Role,
    greeting_text: &str,
    rules: rulecode::Rules,
    settings: u8,
    tx: Sender<NetEvent>,
    state: Arc<Mutex<NetState>>,
) {
    let greeting = Greeting {
        id: identity.id.clone(),
        rules,
        text: greeting_text.to_string(),
        settings,
    };
    let (noise, their) = match handshake(&mut stream, identity, role, &greeting) {
        Ok(x) => x,
        Err(e) => {
            crate::logging::startup(&format!("сеть: рукопожатие не удалось: {e}"));
            let _ = tx.send(NetEvent::Failed(format!("рукопожатие не удалось: {}", e)));
            return;
        }
    };
    if let Err(msg) = verify_peer(&noise, &their.id) {
        let _ = tx.send(NetEvent::Failed(msg));
        return;
    }
    let peer_addr = stream
        .peer_addr()
        .unwrap_or_else(|_| SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0)));
    let (out_tx, out_rx) = mpsc::channel();
    let stop = Arc::new(AtomicBool::new(false));
    let tx2 = tx.clone();
    let stop2 = stop.clone();
    thread::spawn(move || session_loop(stream, noise, out_rx, tx2, stop2));
    {
        let mut st = state.lock().unwrap();
        st.outbox = Some(out_tx);
        st.stop = Some(stop);
        st.session = Some(SessionInfo {
            peer_id: their.id.clone(),
            peer_addr,
        });
    }
    crate::logging::startup(&format!(
        "сеть: сеанс установлен с {} ({peer_addr}, {role:?})",
        their.id
    ));
    let _ = tx.send(NetEvent::Connected {
        role,
        peer_id: their.id,
        rules: their.rules,
        text: their.text,
        peer_settings: their.settings,
    });
}

/// Ожидание подключения: слушает TCP-порт, пока не появится сеанс.
///
/// Слушатель неблокирующий, поэтому цикл проверяет флаг остановки и спит
/// по 80 мс — так `cancel_hosting` срабатывает быстро, без разрыва сокета.
/// Принятый сокет принудительно переводится в блокирующий режим: на Windows
/// от неблокирующего слушателя он наследует флаг, и рукопожатие упало бы
/// с `WSAEWOULDBLOCK`.
fn host_loop(
    identity: Identity,
    tx: Sender<NetEvent>,
    state: Arc<Mutex<NetState>>,
    stop: Arc<AtomicBool>,
) {
    let listener = match TcpListener::bind((Ipv4Addr::UNSPECIFIED, TCP_PORT)) {
        Ok(l) => l,
        Err(e) => {
            let _ = tx.send(NetEvent::Failed(format!(
                "не удалось открыть порт {}: {}",
                TCP_PORT, e
            )));
            return;
        }
    };
    let _ = listener.set_nonblocking(true);
    loop {
        if stop.load(Ordering::SeqCst) {
            return;
        }
        if state.lock().unwrap().session.is_some() {
            return;
        }
        match listener.accept() {
            Ok((stream, _)) => {
                // На Windows принятый от неблокирующего слушателя сокет тоже
                // неблокирующий: иначе рукопожатие падает с WSAEWOULDBLOCK.
                let _ = stream.set_nonblocking(false);
                let (greeting, rules, settings) = {
                    let st = state.lock().unwrap();
                    (st.greeting.clone(), st.rules, st.settings)
                };
                establish(
                    stream,
                    &identity,
                    Role::Host,
                    &greeting,
                    rules,
                    settings,
                    tx.clone(),
                    state.clone(),
                );
            }
            Err(ref e) if e.kind() == io::ErrorKind::WouldBlock => {}
            Err(e) => {
                let _ = tx.send(NetEvent::Failed(format!("приём подключения: {}", e)));
                return;
            }
        }
        thread::sleep(Duration::from_millis(80));
    }
}

/// Цикл сеанса: пинги, отправка очереди, приём и расшифровка кадров.
///
/// Три таймера держат связь живой:
/// - пинг раз в 5 секунд — обе стороны знают, что канал работает;
/// - тишина дольше 15 секунд — обрыв, и интерфейс предложит восстановление;
/// - `POLL_TIMEOUT` на чтение — чтобы цикл успевал проверять `stop`
///   и очередь исходящих, а не висел на блокирующем `read`.
///
/// `UnexpectedEof` трактуется отдельно: соперник закрыл игру добровольно,
/// это не обрыв и реконнект не нужен.
fn session_loop(
    stream: TcpStream,
    mut noise: TransportState,
    out_rx: Receiver<OutMsg>,
    tx: Sender<NetEvent>,
    stop: Arc<AtomicBool>,
) {
    let _ = stream.set_nodelay(true);
    let mut fr = FrameReader::new(stream);
    // Поддержание связи: пинг каждые 5 секунд; тишина дольше 15 секунд
    // означает обрыв — интерфейс запустит автоматическое восстановление.
    let mut last_ping = Instant::now();
    let mut last_recv = Instant::now();
    loop {
        if stop.load(Ordering::SeqCst) {
            return;
        }
        if last_ping.elapsed() > Duration::from_secs(5) {
            last_ping = Instant::now();
            let bytes = encode_out(&OutMsg::Ping);
            let mut buf = vec![0u8; bytes.len() + 18];
            let n = match noise.write_message(&bytes, &mut buf) {
                Ok(n) => n,
                Err(e) => {
                    let _ = tx.send(NetEvent::Disconnected(format!("шифрование: {}", e)));
                    return;
                }
            };
            if let Err(e) = fr.write_frame(&buf[..n]) {
                let _ = tx.send(NetEvent::Disconnected(format!("нет связи: {}", e)));
                return;
            }
        }
        let mut sent_bye = false;
        while let Ok(msg) = out_rx.try_recv() {
            let bytes = encode_out(&msg);
            let mut buf = vec![0u8; bytes.len() + 18];
            let n = match noise.write_message(&bytes, &mut buf) {
                Ok(n) => n,
                Err(e) => {
                    let _ = tx.send(NetEvent::Disconnected(format!("шифрование: {}", e)));
                    return;
                }
            };
            if let Err(e) = fr.write_frame(&buf[..n]) {
                let _ = tx.send(NetEvent::Disconnected(format!("нет связи: {}", e)));
                return;
            }
            if matches!(msg, OutMsg::Bye(_)) {
                sent_bye = true;
                break;
            }
        }
        if sent_bye {
            return;
        }
        match fr.read_frame(POLL_TIMEOUT) {
            Ok(Some(frame)) => {
                let mut payload = vec![0u8; frame.len()];
                let res = noise.read_message(&frame, &mut payload);
                match res {
                    Ok(n) => match decode_event(&payload[..n]) {
                        Some(NetEvent::Ping) => {
                            // любая полученная посылка — признак живой связи
                            last_recv = Instant::now();
                        }
                        Some(ev) => {
                            last_recv = Instant::now();
                            let _ = tx.send(ev);
                        }
                        None => {
                            let _ = tx.send(NetEvent::Disconnected(
                                "повреждённое сообщение".into(),
                            ));
                            return;
                        }
                    },
                    Err(e) => {
                        let _ = tx.send(NetEvent::Disconnected(format!("шифрование: {}", e)));
                        return;
                    }
                }
            }
            Ok(None) => {
                if last_recv.elapsed() > Duration::from_secs(15) {
                    let _ = tx.send(NetEvent::Disconnected("тишина в канале".into()));
                    return;
                }
            }
            Err(e) => {
                if e.kind() == io::ErrorKind::UnexpectedEof {
                    // Соперник закрыл игру: это не обрыв связи, реконнект не нужен.
                    let _ = tx.send(NetEvent::Bye("соперник закрыл игру".into()));
                } else {
                    let _ = tx.send(NetEvent::Disconnected(format!("нет связи: {}", e)));
                }
                return;
            }
        }
        thread::sleep(Duration::from_millis(10));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_rules() -> rulecode::Rules {
        let game = crate::game::Game::new(60.0);
        rulecode::Rules::from_game(&game)
    }

    #[test]
    fn greeting_roundtrip() {
        let rules = sample_rules();
        let g = Greeting {
            id: "ABCD1234".into(),
            rules,
            text: "привет".into(),
            settings: 0b01,
        };
        let bytes = encode_greeting(&g);
        let back = decode_greeting(&bytes).expect("приветствие читается");
        assert_eq!(back.id, g.id);
        assert_eq!(back.text, g.text);
        assert_eq!(back.rules, rules);
        assert_eq!(back.settings, 0b01, "флаги настроек доезжают до соперника");

        // 0.26.1: бит 3 — «Ловушки соперника: скрыты»; едет вместе с остальными.
        let hidden = Greeting {
            id: "ABCD1234".into(),
            rules,
            text: String::new(),
            settings: 0b1001,
        };
        let bytes = encode_greeting(&hidden);
        let back = decode_greeting(&bytes).expect("приветствие читается");
        assert_eq!(back.settings & 8, 8, "бит «ловушки соперника скрыты» доехал");
        assert_eq!(back.settings & 1, 1, "и соседний бит чата на месте");
    }

    #[test]
    fn beacon_roundtrip() {
        let rules = rulecode::encode(&sample_rules());
        assert_eq!(rules.len(), 10, "код XXXX-XXXXX");
        let bytes = encode_beacon("ABCD1234", &rules, TCP_PORT);
        assert_eq!(bytes.len(), 23, "маяк — 23 байта");
        let (id, parsed_rules, port) = parse_beacon(&bytes).expect("маяк читается");
        assert_eq!(id, "ABCD1234");
        assert_eq!(port, TCP_PORT);
        assert_eq!(parsed_rules.as_deref(), Some(rules.as_str()));
    }

    /// Пока правила не передали (пустой код), маяк всё равно 23 байта,
    /// а правил у соседа просто нет.
    #[test]
    fn beacon_without_rules_has_no_rules() {
        let bytes = encode_beacon("ABCD1234", "", TCP_PORT);
        assert_eq!(bytes.len(), 23);
        let (id, parsed_rules, port) = parse_beacon(&bytes).expect("маяк читается");
        assert_eq!(id, "ABCD1234");
        assert_eq!(port, TCP_PORT);
        assert_eq!(parsed_rules, None, "нулевой код не читается — правил нет");
    }

    /// Маяк мусорной длины не принимается: 21 байт — старый формат, его
    /// больше нет; 22 и 24 — мимо.
    #[test]
    fn beacon_rejects_bad_length() {
        let rules = rulecode::encode(&sample_rules());
        let good = encode_beacon("ABCD1234", &rules, TCP_PORT);
        assert_eq!(good.len(), 23);
        assert!(parse_beacon(&good[..good.len() - 1]).is_none(), "22 байта");
        assert!(parse_beacon(&[&good[..], &[0u8][..]].concat()).is_none(), "24 байта");
        assert!(parse_beacon(&good[..21]).is_none(), "21 байт — старый формат");
        assert!(parse_beacon(&good[..19]).is_none(), "19 байт");
    }

    /// Приветствие всегда версии 2 и с 6 байтами правил — с чипом и без.
    #[test]
    fn greeting_roundtrip_all_rules() {
        let mut rules = sample_rules();
        for chip in [true, false] {
            rules.damka_pawn_queen = chip;
            let g = Greeting {
                id: "ABCD1234".into(),
                rules,
                text: "привет".into(),
                settings: 0b10,
            };
            let bytes = encode_greeting(&g);
            assert_eq!(bytes[0], GREETING_VERSION, "версия 2");
            let back = decode_greeting(&bytes).expect("читается");
            assert_eq!(back.rules, rules);
            assert_eq!(back.rules.damka_pawn_queen, chip);
        }
    }

    /// Старое приветствие версии 1 (5 байт правил) и чужие версии
    /// приветствия не принимаются; испорченная версия формата правил — тоже.
    #[test]
    fn greeting_rejects_old_and_foreign() {
        let g = Greeting {
            id: "ABCD1234".into(),
            rules: sample_rules(),
            text: String::new(),
            settings: 0,
        };
        let bytes = encode_greeting(&g);
        // Старое приветствие v1: версия 1 и 5 байт правил.
        let mut old = vec![1u8];
        old.extend_from_slice(b"ABCD1234");
        old.extend_from_slice(&[0u8; 5]);
        old.extend_from_slice(&0u16.to_le_bytes());
        old.push(0);
        assert!(decode_greeting(&old).is_err(), "старое приветствие v1");
        // Чужая версия приветствия.
        let mut bad = bytes.clone();
        bad[0] = 3;
        assert!(decode_greeting(&bad).is_err(), "чужая версия приветствия");
        // Версия формата правил (бит 31 — младший бит версии в байте 12).
        let mut bad = bytes.clone();
        bad[12] &= 0x7F;
        assert!(decode_greeting(&bad).is_err(), "чужая версия формата правил");
    }

    /// Новые сообщения P1.1 (реванш, сдача, ничья) переживают кодирование
    /// и обратно разбираются в те же события; битые длины отвергаются.
    #[test]
    fn rematch_and_agreement_messages_roundtrip() {
        let bytes = encode_out(&OutMsg::Rematch { swap: true });
        assert_eq!(bytes[0], MSG_REMATCH);
        match decode_event(&bytes) {
            Some(NetEvent::Rematch { swap }) => assert!(swap),
            other => panic!("Rematch: {other:?}"),
        }
        match decode_event(&encode_out(&OutMsg::Rematch { swap: false })) {
            Some(NetEvent::Rematch { swap }) => assert!(!swap),
            other => panic!("Rematch(false): {other:?}"),
        }
        match decode_event(&encode_out(&OutMsg::RematchAccept { swap: true })) {
            Some(NetEvent::RematchAccept { swap }) => assert!(swap),
            other => panic!("RematchAccept: {other:?}"),
        }
        match decode_event(&encode_out(&OutMsg::RematchDecline)) {
            Some(NetEvent::RematchDecline) => {}
            other => panic!("RematchDecline: {other:?}"),
        }
        match decode_event(&encode_out(&OutMsg::RematchStart {
            seed: 0x0123_4567_89AB_CDEF,
            host_black: true,
        })) {
            Some(NetEvent::RematchStart { seed, host_black }) => {
                assert_eq!(seed, 0x0123_4567_89AB_CDEF);
                assert!(host_black);
            }
            other => panic!("RematchStart: {other:?}"),
        }
        assert!(matches!(
            decode_event(&encode_out(&OutMsg::Resign)),
            Some(NetEvent::Resign)
        ));
        assert!(matches!(
            decode_event(&encode_out(&OutMsg::DrawOffer)),
            Some(NetEvent::DrawOffer)
        ));
        assert!(matches!(
            decode_event(&encode_out(&OutMsg::DrawAccept)),
            Some(NetEvent::DrawAccept)
        ));
        assert!(matches!(
            decode_event(&encode_out(&OutMsg::DrawDecline)),
            Some(NetEvent::DrawDecline)
        ));
        // Битые длины не должны проходить: сообщение пришло из сети.
        assert!(decode_event(&[MSG_REMATCH]).is_none());
        assert!(decode_event(&[MSG_REMATCH, 0, 1]).is_none());
        assert!(decode_event(&[MSG_REMATCH_START, 1, 2, 3]).is_none());
        assert!(decode_event(&[MSG_RESIGN, 0]).is_none());
        assert!(decode_event(&[MSG_DRAW_OFFER, 0]).is_none());
    }

    #[test]
    #[ignore = "занимает TCP-порт 47771"]
    fn host_and_join_handshake() {
        let mut host = Net::new().expect("сеть для хоста");
        host.host();
        std::thread::sleep(Duration::from_millis(400));
        let mut joiner = Net::new().expect("сеть для гостя");
        joiner.connect(SocketAddr::from(([127, 0, 0, 1], TCP_PORT)));

        let deadline = Instant::now() + Duration::from_secs(8);
        let (mut host_ok, mut join_ok) = (false, false);
        while Instant::now() < deadline && !(host_ok && join_ok) {
            for ev in host.poll() {
                match ev {
                    NetEvent::Connected { .. } => host_ok = true,
                    NetEvent::Failed(msg) => panic!("хост: {msg}"),
                    _ => {}
                }
            }
            for ev in joiner.poll() {
                match ev {
                    NetEvent::Connected { .. } => join_ok = true,
                    NetEvent::Failed(msg) => panic!("гость: {msg}"),
                    _ => {}
                }
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        host.shutdown();
        joiner.shutdown();
        assert!(
            host_ok && join_ok,
            "сеанс не установился: хост={host_ok}, гость={join_ok}"
        );
    }

    #[test]
    fn cloned_keys_get_new_identity() {
        let dir = std::env::temp_dir().join(format!(
            "shatmat-net-test-{}-{}",
            std::process::id(),
            web_time::SystemTime::now()
                .duration_since(web_time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let a = Identity::load_or_create_for(&dir, "PC-A");
        let b = Identity::load_or_create_for(&dir, "PC-B");
        assert_ne!(a.id, b.id, "копия ключей на другой машине даёт новый ID");
        let c = Identity::load_or_create_for(&dir, "PC-B");
        assert_eq!(b.id, c.id, "повторный запуск на той же машине сохраняет ID");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
