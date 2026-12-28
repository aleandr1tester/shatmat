//! Headless-автотест сети (P1.1): `shatmat --net-selftest`.
//!
//! Поднимает в одном процессе настоящий хост и гостя (loopback, TCP 47771),
//! без окна, без OCR и без звука. Сценарии:
//! 1) подключение и рукопожатие;
//! 2) ходы и сверка хешей позиции (гибрид, сумерки);
//! 3) обрыв → реконнект → Sync: состояние, история, счётчики ничьих;
//! 4) реванш: новый seed, смена цвета (белые ходят первыми);
//! 5) «Ловушки» по сети: камни/мины и Sync посреди партии с ловушками.
//!
//! Код возврата 0 — все проверки прошли; 1 — сообщает, что именно упало.
//! Запускается из `tools/check_net.py` (и `check_all.py`).

use std::net::SocketAddr;
use std::time::Duration;
use web_time::Instant;

use crate::game::{Game, Kind, Move, Nature, Phase, Side};
use crate::net::{self, Net, NetEvent, OutMsg};

/// Таймаут ожидания события сети.
const WAIT: Duration = Duration::from_secs(8);
/// Сколько полуходов играем в первом сценарии.
const PLAIN_PLIES: usize = 16;
/// Сколько — после реконнекта и после реванша.
const AFTER_PLIES: usize = 8;
/// Предел полуходов в сценарии с «Ловушками».
const TRAPS_MAX_PLIES: usize = 260;

const SEED_A: u64 = 0x5EED_0000_0000_0001;
const SEED_B: u64 = 0x5EED_0000_0000_0002;
const SEED_C: u64 = 0x5EED_0000_0000_0003;

struct Peer {
    label: &'static str,
    net: Net,
    game: Game,
}

impl Peer {
    fn new(label: &'static str) -> Result<Peer, String> {
        let net = Net::new().ok_or_else(|| format!("{label}: сеть недоступна"))?;
        Ok(Peer {
            label,
            net,
            game: Game::new(60.0),
        })
    }
}

/// Свежая гибридная партия 6/4 — те же правила, что ставит игра по умолчанию.
fn fresh_game(seed: u64, traps: bool) -> Game {
    let mut g = Game::new_nature(60.0, Nature::Hybrid);
    g.set_twilight_by_moves(true);
    g.set_phase_len(Phase::Chess, 6);
    g.set_phase_len(Phase::Checkers, 4);
    g.set_move_time_limit(180.0);
    g.mandatory_capture = true;
    g.crown_non_pawns = true;
    g.king_escape = true;
    g.max_chain = true;
    g.promotion_choice = false;
    g.draw_plies = 20;
    g.hold_max = 2;
    g.go_traps = traps;
    g.seed_rng(seed);
    g.refresh_phase_timer();
    g
}

/// Докручивает сумерки/превращение — как это делает кадр игры.
fn settle(g: &mut Game) {
    let mut guard = 0;
    while !g.is_over() && guard < 600 {
        if g.pending_promotion.is_some() {
            g.choose_promotion(Kind::Queen);
        }
        if g.trans == 0.0 && !g.move_twilight_pending && g.pending_promotion.is_none() {
            break;
        }
        g.tick(0.1);
        guard += 1;
    }
}

/// Случайный, но детерминированный легальный ход (включая камни «Ловушек»).
fn pick_move(g: &Game, step: usize) -> Option<Move> {
    let moves = g.all_moves();
    if moves.is_empty() {
        return None;
    }
    let mut s = 0x9E37_79B9_7F4A_7C15u64.wrapping_mul(step as u64 + 1);
    s ^= s >> 29;
    s = s.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    s ^= s >> 32;
    Some(moves[(s as usize) % moves.len()])
}

/// Один ход по сети: отправитель применяет, шлёт Move+Hash, получатель
/// применяет тот же ход и сверяет хеш; затем оба докручивают сумерки.
fn do_move(mover: &mut Peer, other: &mut Peer, step: usize) -> Result<(), String> {
    let mv = pick_move(&mover.game, step)
        .ok_or_else(|| format!("{}: нет ходов на шаге {step}", mover.label))?;
    mover.game.apply(mv);
    let promo = if mover.game.pending_promotion.is_some() {
        mover.game.choose_promotion(Kind::Queen);
        Some(Kind::Queen)
    } else {
        None
    };
    // Как в игре: хеш считается сразу после хода (до анимации/тиков), поэтому
    // и здесь отправляем его до `settle`, а иначе разойдётся rng_state.
    let hash = net::position_hash(&mover.game);
    mover.net.send(OutMsg::Move {
        from: mv.from,
        to: mv.to,
        captured: mv.captured,
        promo,
    });
    mover.net.send(OutMsg::Hash {
        ply: mover.game.ply,
        hash,
    });
    settle(&mut mover.game);

    let deadline = Instant::now() + Duration::from_secs(4);
    let mut got_move = false;
    let mut got_hash = false;
    while Instant::now() < deadline && !(got_move && got_hash) {
        for ev in other.net.poll() {
            match ev {
                NetEvent::Move {
                    from,
                    to,
                    captured,
                    promo,
                } => {
                    if got_move {
                        return Err("повторный Move на один ход".into());
                    }
                    other.game.apply(Move { from, to, captured });
                    if let Some(k) = promo {
                        if other.game.pending_promotion.is_some() {
                            other.game.choose_promotion(k);
                        }
                    }
                    got_move = true;
                }
                NetEvent::Hash { hash: h } => {
                    let mine = net::position_hash(&other.game);
                    if mine != h {
                        return Err(format!(
                            "{}: хеш не совпал — у меня {mine:016X}, у отправителя {h:016X}",
                            other.label
                        ));
                    }
                    got_hash = true;
                }
                NetEvent::Disconnected(r) => {
                    return Err(format!("{}: обрыв связи — {r}", other.label))
                }
                NetEvent::Failed(m) => return Err(format!("{}: ошибка сети — {m}", other.label)),
                _ => {}
            }
        }
        let _ = mover.net.poll();
        std::thread::sleep(Duration::from_millis(3));
    }
    if !(got_move && got_hash) {
        return Err(format!(
            "{}: не получил {} от отправителя (move={got_move}, hash={got_hash})",
            other.label,
            if got_move { "хеш" } else { "ход" }
        ));
    }
    settle(&mut other.game);
    let a = net::position_hash(&mover.game);
    let b = net::position_hash(&other.game);
    if a != b {
        return Err(format!(
            "после хода позиции разошлись: {a:016X} / {b:016X}"
        ));
    }
    if mover.game.turn != other.game.turn || mover.game.ply != other.game.ply {
        return Err("очередь хода или счётчик полуходов разошлись".into());
    }
    Ok(())
}

/// Один ход той стороны, чья сейчас очередь (host_white — за кем белые).
fn play_one(host: &mut Peer, guest: &mut Peer, host_white: bool, step: usize) -> Result<(), String> {
    if host.game.turn != guest.game.turn {
        return Err(format!(
            "очередь хода разошлась: хост {:?}, гость {:?}",
            host.game.turn, guest.game.turn
        ));
    }
    if (host.game.turn == Side::White) == host_white {
        do_move(host, guest, step)
    } else {
        do_move(guest, host, step)
    }
}

fn play_plies(
    host: &mut Peer,
    guest: &mut Peer,
    host_white: bool,
    start_step: usize,
    count: usize,
) -> Result<usize, String> {
    for step in start_step..start_step + count {
        if host.game.is_over() {
            break;
        }
        play_one(host, guest, host_white, step)?;
    }
    Ok(start_step + count)
}

/// Ждёт Connected у обоих; остальные события (приветствие и т.п.) пропускает.
fn wait_connected(host: &mut Peer, guest: &mut Peer) -> Result<(), String> {
    let deadline = Instant::now() + WAIT;
    let (mut hc, mut gc) = (false, false);
    while Instant::now() < deadline && !(hc && gc) {
        for ev in host.net.poll() {
            match ev {
                NetEvent::Connected { .. } => hc = true,
                NetEvent::Failed(m) => return Err(format!("хост: {m}")),
                _ => {}
            }
        }
        for ev in guest.net.poll() {
            match ev {
                NetEvent::Connected { .. } => gc = true,
                NetEvent::Failed(m) => return Err(format!("гость: {m}")),
                _ => {}
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    if hc && gc {
        Ok(())
    } else {
        Err(format!(
            "соединение не установилось: хост={hc}, гость={gc}"
        ))
    }
}

/// Ждёт первое событие, подходящее под условие; прочие игнорирует.
fn wait_event<F: Fn(&NetEvent) -> bool>(
    peer: &mut Peer,
    what: &str,
    pred: F,
) -> Result<NetEvent, String> {
    let deadline = Instant::now() + WAIT;
    while Instant::now() < deadline {
        for ev in peer.net.poll() {
            if pred(&ev) {
                return Ok(ev);
            }
            if let NetEvent::Failed(m) = ev {
                return Err(format!("{}: ошибка сети — {m}", peer.label));
            }
            if let NetEvent::Disconnected(r) = ev {
                return Err(format!("{}: обрыв связи — {r}", peer.label));
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    Err(format!("{}: не дождались «{what}»", peer.label))
}

/// Хост рассылает Sync, гость импортирует. Сверяет состояние после Sync.
fn sync_state(host: &mut Peer, guest: &mut Peer) -> Result<(), String> {
    let data = host.game.export_state();
    host.net.send(OutMsg::Sync(data));
    let ev = wait_event(guest, "Sync", |e| matches!(e, NetEvent::Sync(_)))?;
    let NetEvent::Sync(data) = ev else { unreachable!() };
    if !guest.game.import_state(&data) {
        return Err("гость: import_state отверг данные Sync".into());
    }
    let a = net::position_hash(&host.game);
    let b = net::position_hash(&guest.game);
    if a != b {
        return Err(format!("после Sync хеши разошлись: {a:016X} / {b:016X}"));
    }
    if host.game.history.len() != guest.game.history.len() {
        return Err(format!(
            "после Sync история разной длины: {} / {}",
            host.game.history.len(),
            guest.game.history.len()
        ));
    }
    if host.game.position_history != guest.game.position_history {
        return Err("после Sync ключи повторений разошлись".into());
    }
    if host.game.no_capture_plies() != guest.game.no_capture_plies()
        || host.game.quiet_king_plies() != guest.game.quiet_king_plies()
    {
        return Err("после Sync счётчики ничьих разошлись".into());
    }
    if host.game.go_stones != guest.game.go_stones
        || host.game.go_pool != guest.game.go_pool
        || host.game.go_caught != guest.game.go_caught
        || host.game.go_fresh != guest.game.go_fresh
    {
        return Err("после Sync состояние «Ловушек» разошлось".into());
    }
    if host.game.traps_hidden != guest.game.traps_hidden {
        return Err("после Sync «Ловушки соперника: скрыты» разошлись".into());
    }
    Ok(())
}

/// Запускает сценарий; Ok — число пройденных проверок, Err — что упало.
fn run_inner() -> Result<usize, String> {
    let mut checks = 0usize;
    let mut host = Peer::new("хост")?;
    host.net.set_greeting("net-selftest".to_string());
    host.net.set_settings(0);
    host.net.host();
    std::thread::sleep(Duration::from_millis(350));

    // 1. Подключение.
    let addr = SocketAddr::from(([127, 0, 0, 1], net::TCP_PORT));
    let mut guest = Peer::new("гость")?;
    guest.net.connect(addr);
    wait_connected(&mut host, &mut guest)?;
    checks += 1;

    // 2. Seed → старт партии → ходы с хешами.
    host.game = fresh_game(SEED_A, false);
    host.net.send(OutMsg::Seed(SEED_A));
    let ev = wait_event(&mut guest, "Seed", |e| matches!(e, NetEvent::Seed(_)))?;
    let NetEvent::Seed(seed) = ev else { unreachable!() };
    if seed != SEED_A {
        return Err("гость получил не тот seed".into());
    }
    guest.game = fresh_game(seed, false);
    if net::position_hash(&host.game) != net::position_hash(&guest.game) {
        return Err("стартовая позиция у сторон разная".into());
    }
    play_plies(&mut host, &mut guest, true, 0, PLAIN_PLIES)?;
    if host.game.history.len() != guest.game.history.len()
        || net::position_hash(&host.game) != net::position_hash(&guest.game)
    {
        return Err("после первых ходов стороны разошлись".into());
    }
    checks += 1;

    // 3. Обрыв → реконнект → Sync: история и счётчики ничьих.
    let before_len = host.game.history.len();
    let before_rep = host.game.position_history.clone();
    guest.net.shutdown();
    drop(guest);
    let deadline = Instant::now() + WAIT;
    let mut down = false;
    while Instant::now() < deadline && !down {
        for ev in host.net.poll() {
            // Штатное прощание (shutdown гостя) — Bye; аварийный обрыв —
            // Disconnected. В сценарии реконнекта подходит любой из них.
            if matches!(ev, NetEvent::Disconnected(_) | NetEvent::Bye(_)) {
                down = true;
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    if !down {
        return Err("хост не заметил обрыв".into());
    }
    // Закрываем старый сеанс хоста (как App по Bye) и ждём, пока host_loop
    // снова начнёт принимать подключения.
    host.net.close_session("selftest reconnect");
    // Как App после обрыва: хост снова слушает порт (hosting после сеанса
    // сбрасывается).
    if !host.net.hosting() {
        host.net.host();
    }
    std::thread::sleep(Duration::from_millis(400));
    let mut guest = Peer::new("гость-2")?;
    guest.net.connect(addr);
    wait_connected(&mut host, &mut guest)?;
    sync_state(&mut host, &mut guest)?;
    if host.game.history.len() != before_len || guest.game.history.len() != before_len {
        return Err("Sync потерял историю ходов".into());
    }
    if host.game.position_history != before_rep {
        return Err("Sync изменил ключи повторений".into());
    }
    checks += 1;
    play_plies(&mut host, &mut guest, true, PLAIN_PLIES, AFTER_PLIES)?;
    checks += 1;

    // 4. Реванш: новый seed, смена цвета — хост играет чёрными.
    host.game = fresh_game(SEED_B, false);
    host.net.send(OutMsg::RematchStart {
        seed: SEED_B,
        host_black: true,
    });
    let ev = wait_event(&mut guest, "RematchStart", |e| {
        matches!(e, NetEvent::RematchStart { .. })
    })?;
    let NetEvent::RematchStart { seed, host_black } = ev else { unreachable!() };
    if seed != SEED_B || !host_black {
        return Err("RematchStart пришёл с неверными параметрами".into());
    }
    guest.game = fresh_game(seed, false);
    if host.game.turn != Side::White || guest.game.turn != Side::White {
        return Err("после реванша белые не ходят первыми".into());
    }
    if host.game.history.len() != 0 || guest.game.history.len() != 0 {
        return Err("после реванша история не сброшена".into());
    }
    if net::position_hash(&host.game) != net::position_hash(&guest.game) {
        return Err("после реванша стартовые позиции разные".into());
    }
    // Хост чёрными → первый ход делает гость (белые).
    play_plies(&mut host, &mut guest, false, 0, AFTER_PLIES)?;
    checks += 1;

    // 5. «Ловушки» по сети: играем, пока не появятся камни/мины, потом Sync.
    //    Заодно «Ловушки соперника: скрыты» (0.26.1): флаг должен пережить Sync.
    host.game = fresh_game(SEED_C, true);
    host.game.traps_hidden = true;
    host.net.send(OutMsg::RematchStart {
        seed: SEED_C,
        host_black: false,
    });
    let ev = wait_event(&mut guest, "RematchStart(ловушки)", |e| {
        matches!(e, NetEvent::RematchStart { .. })
    })?;
    let NetEvent::RematchStart { seed, host_black } = ev else { unreachable!() };
    if seed != SEED_C || host_black {
        return Err("RematchStart(ловушки) с неверными параметрами".into());
    }
    guest.game = fresh_game(seed, true);
    guest.game.traps_hidden = true;

    let mut traps_seen = false;
    let mut traps_synced = false;
    let mut steps = 0usize;
    while steps < TRAPS_MAX_PLIES {
        if host.game.is_over() {
            break;
        }
        play_one(&mut host, &mut guest, true, steps)?;
        steps += 1;
        let engaged = host.game.go_stones[0] != 0
            || host.game.go_stones[1] != 0
            || host.game.go_pool != [0, 0]
            || host.game.go_caught != [0, 0];
        if engaged {
            traps_seen = true;
        }
        if traps_seen && !traps_synced && steps > 24 {
            sync_state(&mut host, &mut guest)?;
            traps_synced = true;
        }
    }
    if !traps_seen {
        return Err(format!(
            "ловушки не проявились за {steps} полуходов — сценарий не проверен"
        ));
    }
    if !traps_synced {
        return Err("не успели сделать Sync в партии с ловушками".into());
    }
    let a = net::position_hash(&host.game);
    let b = net::position_hash(&guest.game);
    if a != b {
        return Err(format!("после партии с ловушками позиции разошлись: {a:016X} / {b:016X}"));
    }
    if host.game.go_stones != guest.game.go_stones
        || host.game.go_pool != guest.game.go_pool
        || host.game.go_caught != guest.game.go_caught
        || host.game.go_spent != guest.game.go_spent
    {
        return Err("состояние «Ловушек» у сторон разошлось".into());
    }
    if !host.game.traps_hidden || !guest.game.traps_hidden {
        return Err("«Ловушки соперника: скрыты» потерялись (Sync/игра)".into());
    }
    checks += 1;

    host.net.shutdown();
    guest.net.shutdown();
    println!(
        "net-selftest: ходы — {PLAIN_PLIES}+{AFTER_PLIES}+{AFTER_PLIES}, ловушки — {steps} полуходов (Sync: {traps_synced})"
    );
    Ok(checks)
}

/// Точка входа `--net-selftest`: 0 — всё прошло, 1 — ошибка (в stdout).
pub fn run() -> i32 {
    match run_inner() {
        Ok(n) => {
            println!("net-selftest: OK — проверок {n}");
            0
        }
        Err(e) => {
            println!("net-selftest: FAIL — {e}");
            1
        }
    }
}
