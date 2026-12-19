//! Турнир ИИ против ИИ без окна: сравнение силы и соотношений длин фаз.
//!
//! Запуск: `shatmat --arena --games 50 --out arena.csv`.
//! Сетка по умолчанию: шахматы 4/6/8 × шашки 2/4/6/8.
//! Каждая пара — две партии с одним seed и обменом цветов, поэтому первый ход
//! не смешивается с разницей в силе. `--games N` — число пар (2N партий).
//!
//! По умолчанию поиск бюджетный, как в игре (`best_move_budgeted` со сроком
//! `ai::time_budget`): так турнир измеряет то, что видит игрок. Цена —
//! зависимость от скорости машины и заметно более долгий прогон.
//! `--arena-full` возвращает прежний полный перебор без срока: он
//! детерминирован и годится как эталон для сравнений.
//!
//! Каждая партия играется до конца (или до 400 полуходов), метрики пишутся
//! в CSV сразу после партии, а сводка печатается в stdout. При равной силе
//! вторая партия пары — копия первой (тот же seed и те же силы), поиск для неё
//! не повторяется: это экономит половину времени и не теряет информации.
//!
//! Турнир нужен, чтобы подбирать длины фаз не на глаз: при каком отношении
//! «сколько ходов в шахматах на сколько в шашках» партии заканчиваются
//! содержательно, а не вырождаются в ничьи или мгновенные разгромы после
//! смены природы. Ключевые метрики:
//! - `flips` — сколько раз за партию сменилась фаза;
//! - `winner_behind` — победитель на момент последней смены был позади
//!   по материалу (значит, смена фаз реально переламывает партию);
//! - `flip_decided` — партия решилась в первые два полухода после смены
//!   (значит, перелом слишком резкий).

use std::io::Write;
use std::path::PathBuf;
use std::time::Instant;

use crate::ai::{self, Difficulty};
use crate::game::{Game, Kind, Nature, Phase, Side, Status, MAX_PHASE, MIN_AUTO_SECS};

/// Режим поиска хода в турнире.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Search {
    /// Как в игре: итеративное углубление со сроком (`ai::time_budget`).
    Budget,
    /// Полный перебор без срока: детерминирован и не зависит от машины.
    Full,
}

/// Как в турнире меняется природа фигур.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Twilight {
    /// По ходам: длины фаз `chess`/`checkers` в полных ходах.
    ByMoves,
    /// По времени, как в игре: каждая фаза длится случайные `10..max_secs`
    /// секунд (`set_auto`). Часы фазы в безоконном прогоне виртуальные:
    /// каждый полуход тратит 3 с (как `TIME_PLY_SECS` в ИИ), тик — 0,1 с.
    Auto { max_secs: f32 },
}

/// Виртуальные часы турнира для смены по времени.
///
/// `tick` режет шаг до 0,1 с и списывает время фазы только после анимации
/// хода (`MOVE_ANIM_SECS` = 0,5 с): 5 тиков на анимацию и 30 тиков по 0,1 с
/// на ровно 3 с хода, как `TIME_PLY_SECS` в ИИ. Итого 35 тиков = 3 с фазы.
const VIRTUAL_TICK: f32 = 0.1;
const VIRTUAL_PLY_TICKS: usize = 35;

/// Настройки турнира.
///
/// `chess` и `checkers` — не одна длина, а сетка: турнир перебирает все
/// комбинации, поэтому сравнение идёт сразу по всем соотношениям.
pub struct Config {
    /// Сколько партий на каждую комбинацию.
    pub games: usize,
    /// Длины шахматных фаз в полных ходах.
    pub chess: Vec<u8>,
    /// Длины шашечных фаз в полных ходах.
    pub checkers: Vec<u8>,
    pub difficulty: Difficulty,
    /// Сила чёрных, если она отличается (матч «сложно против средне»).
    pub difficulty_black: Option<Difficulty>,
    /// Сколько отложек смены фаз разрешено (0–2).
    pub holds: u8,
    /// Порог ничьей без взятий в мёртвом эндшпиле, полуходов.
    pub draw_plies: usize,
    pub out: PathBuf,
    /// Бюджетный поиск (как в игре) или старый полный перебор.
    pub search: Search,
    /// Смена природы: по ходам (сетка `chess` × `checkers`) или авто по времени.
    pub twilight: Twilight,
    /// Природа партии: сумерки (смена фаз), чистые шахматы или чистые шашки.
    /// Для классики сетка длин фаз не используется — одна комбинация.
    pub nature: Nature,
    /// Правило «фазу заканчивает начинающий» (нечётный порог по ходам).
    pub starter_ends: bool,
}

/// Метка природы для CSV (не зависит от языка и локализации).
fn nature_tag(nature: Nature) -> &'static str {
    match nature {
        Nature::Hybrid => "hybrid",
        Nature::Chess => "chess",
        Nature::Checkers => "checkers",
    }
}

/// Ограниченный максимум авто-фазы для подписи и CSV: как в `game.rs`.
fn auto_max_clamped(max_secs: f32) -> f32 {
    max_secs.clamp(MIN_AUTO_SECS, MAX_PHASE)
}

/// Одна комбинация длин фаз. В авто-режиме длины в ходах не задаются —
/// одна строка `(0, 0)`, сетка `chess`/`checkers` не используется.
fn combos(cfg: &Config) -> Vec<(u8, u8)> {
    // У классики смены природы нет: длины фаз не нужны, одна комбинация.
    if cfg.nature != Nature::Hybrid {
        return vec![(0, 0)];
    }
    match cfg.twilight {
        Twilight::Auto { .. } => vec![(0, 0)],
        Twilight::ByMoves => cfg
            .chess
            .iter()
            .flat_map(|&c| cfg.checkers.iter().map(move |&k| (c, k)))
            .collect(),
    }
}

/// Подписи колонок «шахм./шашки» для сводки: в авто-режиме длин в ходах нет.
fn combo_labels(cfg: &Config, chess: u8, checkers: u8) -> (String, String) {
    match cfg.nature {
        Nature::Chess => return ("шахматы".to_string(), "—".to_string()),
        Nature::Checkers => return ("—".to_string(), "шашки".to_string()),
        Nature::Hybrid => {}
    }
    match cfg.twilight {
        Twilight::Auto { max_secs } => (
            "авто".to_string(),
            format!("10–{:.0}с", auto_max_clamped(max_secs)),
        ),
        Twilight::ByMoves => (chess.to_string(), checkers.to_string()),
    }
}

/// Результат одной партии — строка будущего CSV и данные для сводки.
#[derive(Clone)]
struct Row {
    chess: u8,
    checkers: u8,
    seed: u64,
    /// Номер пары: у двух партий пары он одинаковый.
    pair: usize,
    /// Сила белых и чёрных в этой партии (в паре они меняются местами).
    white: Difficulty,
    black: Difficulty,
    result: String,
    winner: Option<Side>,
    plies: usize,
    caps_chess: u32,
    caps_checkers: u32,
    flips: u32,
    /// Сколько полуходов реально прошло в шахматной и шашечной фазах.
    plies_chess: usize,
    plies_checkers: usize,
    /// Перевес материала на момент последней смены фаз: `> 0` — в пользу
    /// белых, `< 0` — в пользу чёрных.
    last_flip_material: i32,
    /// Победитель на последней смене фаз был позади по материалу.
    winner_behind: bool,
    /// Партия решилась не позже двух полуходов после смены фаз.
    flip_decided: bool,
    /// Суммарное время поиска ходов, мс.
    ms_total: u128,
    /// Сумма достигнутых глубин по ходам (для среднего).
    depth_sum: u64,
    /// Максимальная достигнутая глубина за партию.
    depth_max: u8,
    // --- «Ловушки» (0.26.2): диагностика поведения ИИ ---
    /// Ходы-камни каждой стороны.
    stones_w: u32,
    stones_b: u32,
    /// Всего поймано минами (`go_caught` на конец партии, сторона-ловец).
    caught_w: u32,
    caught_b: u32,
    /// Шашка сама вошла на готовую мину соперника (по ходу фигуры).
    stepped_w: u32,
    stepped_b: u32,
    /// Камень замкнул мину на фигуре (мина сработала при постановке).
    closed_w: u32,
    closed_b: u32,
    /// Полных мин на доске в конце партии.
    mines_end_w: u32,
    mines_end_b: u32,
}

/// Одна партия ИИ против ИИ с заданными длинами фаз.
///
/// Правила включаются «как в игре по умолчанию» (обязательное взятие,
/// коронация, максимальная цепочка, уход короля), время хода не важно:
/// ИИ отвечает мгновенно, лимит стоит только чтобы движок не считал
/// партию просроченной.
///
/// В цикле партии перед каждым ходом прокручиваются сумерки: иначе ИИ
/// сделал бы ход ещё в старой фазе, и статистика смен оказалась бы
/// смещённой. Смена фазы фиксируется вместе с материалом на тот момент —
/// это и есть материал `last_flip_material` для метрики перелома.
fn play(
    chess: u8,
    checkers: u8,
    white: Difficulty,
    black: Difficulty,
    holds: u8,
    draw_plies: usize,
    seed0: u64,
    pair: usize,
    search: Search,
    twilight: Twilight,
    nature: Nature,
    starter_ends: bool,
) -> Row {
    // `new_nature`: шашки — на шашечной доске и с русскими правилами
    // (любая серия), шахматы — обычная расстановка, гибрид — как раньше.
    let mut g = Game::new_nature(60.0, nature);
    // Длительности авто-фаз берутся из RNG игры; один seed на пару — те же
    // «случайные» интервалы у обеих партий пары. У классики смены фаз нет,
    // поэтому её счётчики и часы не трогаем.
    g.seed_rng(seed0);
    if nature == Nature::Hybrid {
        g.set_phase_len(Phase::Chess, chess);
        g.set_phase_len(Phase::Checkers, checkers);
        g.set_twilight_by_moves(matches!(twilight, Twilight::ByMoves));
        if let Twilight::Auto { max_secs } = twilight {
            g.set_auto_max(max_secs);
            g.set_auto(true);
        }
    }
    g.set_move_time_limit(180.0);
    g.mandatory_capture = true;
    g.crown_non_pawns = true;
    // «Как в игре по умолчанию»: в сумерках — максимальная цепочка и уход
    // короля от боя. В классических шашках — русские правила: любая серия,
    // как их ставит `new_nature`; шахматные поля к цепочкам не относятся.
    if nature == Nature::Hybrid {
        g.max_chain = true;
        g.king_escape = true;
        g.starter_ends = starter_ends;
    }
    g.promotion_choice = false;
    g.hold_max = holds;
    g.draw_plies = draw_plies;
    // «Ловушки» в турнире ИИ (0.26.1): SHATMAT_ARENA_TRAPS=1 включает ловушки
    // (только в сумерках), SHATMAT_ARENA_TRAPS_HIDDEN=1 — ещё и «Ловушки
    // соперника: скрыты». По умолчанию — как раньше: без ловушек.
    if nature == Nature::Hybrid && std::env::var_os("SHATMAT_ARENA_TRAPS").is_some() {
        g.go_traps = true;
        g.traps_hidden = std::env::var_os("SHATMAT_ARENA_TRAPS_HIDDEN").is_some();
    }

    let mut seed = seed0 | 1;
    let mut plies = 0usize;
    let mut plies_chess = 0usize;
    let mut plies_checkers = 0usize;
    let mut caps_chess = 0u32;
    let mut caps_checkers = 0u32;
    let mut flips = 0u32;
    let mut last_flip_ply = 0usize;
    let mut last_flip_material = 0i32;
    let mut prev_phase = g.phase;
    let mut ms_total = 0u128;
    let mut depth_sum = 0u64;
    let mut depth_max = 0u8;
    let mut last_mover: Option<Side> = None;
    let mut escapes = 0u32;
    let time_mode = matches!(twilight, Twilight::Auto { .. }) && nature == Nature::Hybrid;
    // «Ловушки» (0.26.2): счётчики для анализа поведения ИИ.
    // `stones` — ходы-камни; `stepped` — шашка сама вошла на готовую мину;
    // `closed` — камень замкнул мину на фигуре (сработала при постановке).
    let mut stones_c = [0u32; 2];
    let mut stepped_c = [0u32; 2];
    let mut closed_c = [0u32; 2];
    // Частоты: где стоят полные мины (клетки 8×8) и куда ставят камни
    // (пересечения 7×7). Пишутся в файл по env SHATMAT_ARENA_TRAPS_MAP.
    let mut mine_hist = [[0u32; 64]; 2];
    let mut stone_hist = [[0u32; 49]; 2];
    // Клетки, на которых камень замкнул мину (`closed`) и клетки, на которых
    // камень создал новую угрозу (`threat`) — для «тепловой карты» ловушек.
    let mut closed_hist = [[0u32; 64]; 2];
    let mut threat_hist = [[0u32; 64]; 2];

    while !g.is_over() && plies < 400 {
        // Докручиваем паузу сумерек и сам переход, чтобы следующий ход
        // не «перескочил» смену природы.
        let mut guard = 0;
        while !g.is_over() && guard < 600 {
            if g.pending_promotion.is_some() {
                g.choose_promotion(Kind::Queen);
            }
            // В режиме по времени часы могли истечь и ждать «решающей
            // ситуации» (`twilight_hold_secs`): докручиваем, пока переход
            // не начнётся и не завершится.
            let timer_wait = time_mode && g.twilight_on() && g.phase_left <= 0.0;
            if g.trans == 0.0
                && !g.move_twilight_pending
                && g.pending_promotion.is_none()
                && !timer_wait
            {
                break;
            }
            g.tick(0.1);
            guard += 1;
        }
        if g.is_over() {
            break;
        }
        // Диагностика: ход после переворота достался только что ходившему
        // (resolve_transition_check) — считаем такие «лишние» темпы.
        if g.phase == Phase::Chess && last_mover == Some(g.turn) {
            escapes += 1;
            if std::env::var_os("SHATMAT_ARENA_TRACE").is_some() {
                eprintln!("TRACE escape at ply {} turn {:?}", plies + 1, g.turn);
            }
        }
        let side_difficulty = if g.turn == Side::White { white } else { black };
        let started = Instant::now();
        // «Ловушки соперника: скрыты»: как в игре, ИИ ищет по копии позиции,
        // где чужие ловушки невидимы (камни остаются для правил постановки).
        // Настоящий ход применяется к полному состоянию `g` ниже.
        let hidden_view = if g.traps_hidden {
            let mut v = g.clone();
            v.trim_for_search();
            v.go_unseen[crate::traps::side_idx(g.turn.other())] = true;
            Some(v)
        } else {
            None
        };
        let view = hidden_view.as_ref().unwrap_or(&g);
        let (mv, depth) = match search {
            Search::Budget => ai::best_move_budgeted_depth(
                view,
                side_difficulty,
                &mut seed,
                std::env::var("SHATMAT_BUDGET_MS")
                    .ok()
                    .and_then(|v| v.parse::<u64>().ok())
                    .map(std::time::Duration::from_millis)
                    .unwrap_or_else(|| ai::time_budget(side_difficulty)),
            ),
            Search::Full => ai::best_move_with_depth(view, side_difficulty, &mut seed),
        };
        let elapsed_ms = started.elapsed().as_millis();
        let Some(mv) = mv else {
            break;
        };
        ms_total += elapsed_ms;
        depth_sum += depth as u64;
        depth_max = depth_max.max(depth);
        let phase = g.phase;
        let captured = mv.captured.is_some();
        last_mover = Some(g.turn);
        if std::env::var_os("SHATMAT_ARENA_TRACE").is_some() {
            eprintln!(
                "TRACE ply {:3} {:?}/{:?} {:?}->{:?} cap={} flip_pending={}",
                plies + 1,
                g.turn,
                phase,
                mv.from,
                mv.to,
                captured,
                g.move_twilight_pending
            );
        }
        let mover = g.turn;
        let caught_before = g.go_caught;
        if mv.from == mv.to {
            if let Some(v) = crate::traps::vertex_of_sq(mv.from) {
                let mi = crate::traps::side_idx(mover);
                let old = g.go_stones;
                let new = crate::traps::with_stone(&old, mover, v);
                let reach_me = crate::traps::passage_mask(&g.board, mover);
                for cell in crate::traps::vertex_cells(v) {
                    if crate::traps::mines_on(&old, mover, cell).is_empty()
                        && !crate::traps::mines_on(&new, mover, cell).is_empty()
                    {
                        closed_hist[mi][cell.1 * 8 + cell.0] += 1;
                    }
                }
                for (f, r) in crate::traps::trappable_cells() {
                    let cell = (f, r);
                    let before = crate::traps::completing_vertex_with_reach(
                        &g.board, &old, mover, cell, reach_me,
                    )
                    .is_some();
                    let after = crate::traps::completing_vertex_with_reach(
                        &g.board, &new, mover, cell, reach_me,
                    )
                    .is_some();
                    if after && !before {
                        threat_hist[mi][r * 8 + f] += 1;
                    }
                }
            }
        }
        g.apply(mv);
        plies += 1;
        if mv.from == mv.to {
            let mi = crate::traps::side_idx(mover);
            stones_c[mi] += 1;
            if let Some(v) = crate::traps::vertex_of_sq(mv.from) {
                stone_hist[mi][v] += 1;
            }
            closed_c[mi] += g.go_caught[mi].saturating_sub(caught_before[mi]);
        } else {
            let oi = crate::traps::side_idx(mover.other());
            stepped_c[crate::traps::side_idx(mover)] +=
                g.go_caught[oi].saturating_sub(caught_before[oi]);
        }
        if phase == Phase::Chess {
            plies_chess += 1;
        } else {
            plies_checkers += 1;
        }
        if captured {
            if phase == Phase::Chess {
                caps_chess += 1;
            } else {
                caps_checkers += 1;
            }
        }
        if time_mode {
            // Выбор превращения — часть хода: без него `tick` стоит на месте.
            if g.pending_promotion.is_some() {
                g.choose_promotion(Kind::Queen);
            }
            // Виртуальные часы: 3 с хода на полуход (0,5 с из них уходит на
            // анимацию, когда часы фазы в игре стоят).
            for _ in 0..VIRTUAL_PLY_TICKS {
                g.tick(VIRTUAL_TICK);
            }
        }
        // Классические ничьи (троекратное повторение, 15 ходов без взятий,
        // дамки против дамки) и «нечем ходить» объявляются в `tick`. Без
        // этого классические шашки упирались в лимит 400 полуходов, а не
        // заканчивались по своим правилам. В гибриде tick крутит ожидание
        // смены фаз ниже; классику он не меняет, кроме объявления исхода.
        if nature != Nature::Hybrid {
            g.tick(0.1);
        }
        if g.phase != prev_phase {
            flips += 1;
            prev_phase = g.phase;
            last_flip_ply = plies;
            last_flip_material = g.material_diff();
        }
        if g.go_traps {
            for idx in 0..2 {
                let side = if idx == 0 { Side::White } else { Side::Black };
                for (f, r) in crate::traps::trappable_cells() {
                    if !crate::traps::mines_on(&g.go_stones, side, (f, r)).is_empty() {
                        mine_hist[idx][r * 8 + f] += 1;
                    }
                }
            }
        }
    }

    if std::env::var_os("SHATMAT_ARENA_TRACE").is_some() {
        eprintln!("TRACE escapes total {}", escapes);
    }
    let mines_end_w = crate::traps::trappable_cells()
        .filter(|&(f, r)| !crate::traps::mines_on(&g.go_stones, Side::White, (f, r)).is_empty())
        .count() as u32;
    let mines_end_b = crate::traps::trappable_cells()
        .filter(|&(f, r)| !crate::traps::mines_on(&g.go_stones, Side::Black, (f, r)).is_empty())
        .count() as u32;
    // Диагностика «Ловушек»: частотная карта (если задан SHATMAT_ARENA_TRAPS_MAP).
    if g.go_traps {
        if let Some(path) = std::env::var_os("SHATMAT_ARENA_TRAPS_MAP") {
            use std::io::Write as _;
            if let Ok(mut f) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&path)
            {
                let _ = writeln!(f, "game,{},{}", seed0, pair);
                for idx in 0..2 {
                    for c in 0..64 {
                        if mine_hist[idx][c] > 0 {
                            let _ = writeln!(f, "mine,{},{},{}", idx, c, mine_hist[idx][c]);
                        }
                    }
                    for v in 0..49 {
                        if stone_hist[idx][v] > 0 {
                            let _ = writeln!(f, "stone,{},{},{}", idx, v, stone_hist[idx][v]);
                        }
                    }
                    for c in 0..64 {
                        if closed_hist[idx][c] > 0 {
                            let _ = writeln!(f, "closed,{},{},{}", idx, c, closed_hist[idx][c]);
                        }
                        if threat_hist[idx][c] > 0 {
                            let _ = writeln!(f, "threat,{},{},{}", idx, c, threat_hist[idx][c]);
                        }
                    }
                }
            }
        }
    }
    let (result, winner) = match &g.status {
        Status::Win { side, reason } => (format!("win {:?} {}", side, reason), Some(*side)),
        Status::Draw { reason } => (format!("draw {}", reason), None),
        _ => ("unfinished".to_string(), None),
    };
    // У классики смены фаз нет вовсе: «перелом» и «флип» не определены — 0.
    let has_flips = nature == Nature::Hybrid;
    let winner_behind = has_flips
        && match winner {
            Some(Side::White) => last_flip_material < 0,
            Some(Side::Black) => last_flip_material > 0,
            None => false,
        };
    let flip_decided =
        has_flips && winner.is_some() && plies.saturating_sub(last_flip_ply) <= 2;
    Row {
        chess,
        checkers,
        seed: seed0,
        pair,
        white,
        black,
        result,
        winner,
        plies,
        caps_chess,
        caps_checkers,
        flips,
        plies_chess,
        plies_checkers,
        last_flip_material,
        winner_behind,
        flip_decided,
        ms_total,
        depth_sum,
        depth_max,
        stones_w: stones_c[0],
        stones_b: stones_c[1],
        caught_w: g.go_caught[0],
        caught_b: g.go_caught[1],
        stepped_w: stepped_c[0],
        stepped_b: stepped_c[1],
        closed_w: closed_c[0],
        closed_b: closed_c[1],
        mines_end_w,
        mines_end_b,
    }
}

/// Сид зависит только от номера пары: все комбинации играют одни и те же
/// «открытия», поэтому сравнение получается парным.
///
/// Множитель — золотое сечение в 64 битах: оно хорошо перемешивает номера,
/// а `| 1` гарантирует нечётность, чтобы сид не оказался нулём.
fn seed_for(index: usize) -> u64 {
    const GOLDEN: u64 = 0x9E37_79B9_7F4A_7C15;
    GOLDEN.wrapping_mul(index as u64 + 1).rotate_left(17) | 1
}

/// Короткая метка сложности для CSV: не зависит от языка и локализации.
fn diff_tag(d: Difficulty) -> &'static str {
    match d {
        Difficulty::Easy => "easy",
        Difficulty::Medium => "medium",
        Difficulty::Hard => "hard",
        Difficulty::Expert => "expert",
    }
}

/// Играет сетку партий и возвращает строки.
///
/// `out` — открытый CSV: каждая партия дописывается и сбрасывается на диск
/// сразу, поэтому длинный прогон не теряет результаты при остановке. При
/// равной силе вторая партия пары — точная копия первой: тот же seed и те же
/// силы дают тот же ход, повторять поиск незачем.
fn play_all(cfg: &Config, out: &mut Option<std::fs::File>) -> Vec<Row> {
    let mut rows: Vec<Row> = Vec::new();
    let a = cfg.difficulty;
    let b = cfg.difficulty_black.unwrap_or(a);
    let equal = a == b;
    // Диагностика калибровки: сдвиг номеров пар → другие сиды (открытия).
    // По умолчанию 0 — как раньше (сиды 0..games-1). Нужен, чтобы «добить ещё
    // N пар» тем же матчем, но на новых открытиях: SHATMAT_ARENA_SEED_OFFSET=12.
    let seed_offset: usize = std::env::var("SHATMAT_ARENA_SEED_OFFSET")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    for (chess, checkers) in combos(cfg) {
        let label = match cfg.twilight {
            Twilight::Auto { max_secs } => format!("авто 10–{:.0} с", auto_max_clamped(max_secs)),
            Twilight::ByMoves => format!("шахматы {chess} / шашки {checkers}"),
        };
        let started = Instant::now();
        for index in 0..cfg.games {
            if let Ok(only) = std::env::var("SHATMAT_ARENA_ONLY") {
                if only.parse::<usize>().ok() != Some(index) {
                    continue;
                }
            }
            let pair_no = index + seed_offset;
            let seed = seed_for(pair_no);
            if equal {
                // Пара при равной силе: играем один раз, вторую строку копируем.
                let row = play(
                    chess,
                    checkers,
                    a,
                    b,
                    cfg.holds,
                    cfg.draw_plies,
                    seed,
                    pair_no,
                    cfg.search,
                    cfg.twilight,
                    cfg.nature,
                    cfg.starter_ends,
                );
                emit(cfg, row.clone(), &mut rows, out);
                emit(cfg, row, &mut rows, out);
            } else {
                // Пара: A белыми, затем B белыми — тот же seed, те же часы.
                let first = play(
                    chess,
                    checkers,
                    a,
                    b,
                    cfg.holds,
                    cfg.draw_plies,
                    seed,
                    pair_no,
                    cfg.search,
                    cfg.twilight,
                    cfg.nature,
                    cfg.starter_ends,
                );
                emit(cfg, first, &mut rows, out);
                let second = play(
                    chess,
                    checkers,
                    b,
                    a,
                    cfg.holds,
                    cfg.draw_plies,
                    seed,
                    pair_no,
                    cfg.search,
                    cfg.twilight,
                    cfg.nature,
                    cfg.starter_ends,
                );
                emit(cfg, second, &mut rows, out);
            }
            let done = index + 1;
            let elapsed = started.elapsed().as_secs_f64();
            let per = elapsed / done as f64;
            let eta = per * (cfg.games - done) as f64;
            eprint!(
                "\r{label}: пара {done}/{}; {:.0} с; осталось ~{:.0} с",
                cfg.games, elapsed, eta
            );
        }
        eprintln!();
    }
    rows
}

/// Дописывает строку в CSV (если файл открыт) и в память для сводки.
fn emit(cfg: &Config, row: Row, rows: &mut Vec<Row>, out: &mut Option<std::fs::File>) {
    if let Some(f) = out.as_mut() {
        let _ = f.write_all(csv_row(cfg, &row).as_bytes());
        let _ = f.flush();
    }
    rows.push(row);
}

/// Шапка CSV: одна на весь турнир.
fn csv_header() -> &'static str {
    "holds,draw_plies,chess_moves,checkers_moves,seed,result,winner,plies,caps_chess,caps_checkers,flips,last_flip_material,winner_behind,flip_decided,plies_chess,plies_checkers,pair,white_diff,black_diff,ms,ms_total,depth,depth_max,twilight,auto_max_secs,nature,stones_w,stones_b,caught_w,caught_b,stepped_w,stepped_b,closed_w,closed_b,mines_end_w,mines_end_b\n"
}

/// Одна строка CSV. `result` может содержать запятую — заменяем на `;`.
fn csv_row(cfg: &Config, r: &Row) -> String {
    let (tw_tag, auto_max_secs) = match cfg.nature {
        Nature::Hybrid => match cfg.twilight {
            Twilight::Auto { max_secs } => ("auto", auto_max_clamped(max_secs)),
            Twilight::ByMoves => ("moves", 0.0),
        },
        // У классики смены природы нет: ни ходов, ни часов.
        Nature::Chess | Nature::Checkers => ("none", 0.0),
    };
    let winner = match r.winner {
        Some(Side::White) => "white",
        Some(Side::Black) => "black",
        None => "",
    };
    let moves = r.plies.max(1) as u128;
    let ms = r.ms_total / moves;
    let depth = r.depth_sum as f32 / r.plies.max(1) as f32;
    format!(
        "{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{:.1},{},{},{:.0},{},{},{},{},{},{},{},{},{},{},{}\n",
        cfg.holds,
        cfg.draw_plies,
        r.chess,
        r.checkers,
        r.seed,
        r.result.replace(',', ";"),
        winner,
        r.plies,
        r.caps_chess,
        r.caps_checkers,
        r.flips,
        r.last_flip_material,
        r.winner_behind as u8,
        r.flip_decided as u8,
        r.plies_chess,
        r.plies_checkers,
        r.pair,
        diff_tag(r.white),
        diff_tag(r.black),
        ms,
        r.ms_total,
        depth,
        r.depth_max,
        tw_tag,
        auto_max_secs,
        nature_tag(cfg.nature),
        r.stones_w,
        r.stones_b,
        r.caught_w,
        r.caught_b,
        r.stepped_w,
        r.stepped_b,
        r.closed_w,
        r.closed_b,
        r.mines_end_w,
        r.mines_end_b,
    )
}

/// Очки стороны `side` в одной партии: победа 1, ничья 0.5, поражение 0.
/// Незавершённые партии в парный счёт не идут (их отсекает `pair_score`).
fn points_for(row: &Row, side: Difficulty) -> f32 {
    if row.winner.is_none() {
        return if row.result.starts_with("draw") {
            0.5
        } else {
            0.0
        };
    }
    let side_is_white = row.white == side;
    match row.winner {
        Some(Side::White) if side_is_white => 1.0,
        Some(Side::Black) if !side_is_white => 1.0,
        _ => 0.0,
    }
}

/// Парный счёт A:B по завершённым парам; `None`, если силы равны или пар
/// не доиграно. A — `--difficulty`, B — `--difficulty-black`.
fn pair_score(cfg: &Config, set: &[&Row]) -> Option<(f32, f32)> {
    let a = cfg.difficulty;
    let b = cfg.difficulty_black?;
    if a == b {
        return None;
    }
    let mut sa = 0.0;
    let mut sb = 0.0;
    let mut done = 0usize;
    for pair in 0..cfg.games {
        let mut it = set.iter().filter(|r| r.pair == pair);
        let (Some(r1), Some(r2), None) = (it.next(), it.next(), it.next()) else {
            continue;
        };
        if r1.result.starts_with("unfinished") || r2.result.starts_with("unfinished") {
            continue;
        }
        sa += points_for(r1, a) + points_for(r2, a);
        sb += points_for(r1, b) + points_for(r2, b);
        done += 1;
    }
    if done == 0 {
        None
    } else {
        Some((sa, sb))
    }
}

/// Играет сетку партий, пишет CSV и печатает сводку.
///
/// CSV — подробные данные по каждой партии, stdout — агрегаты по
/// комбинациям длин фаз. Прогресс печатается в stderr через `\r`: при
/// сотнях партий турнир идёт минуты, и видеть, что он не завис, важно.
pub fn run(cfg: &Config) {
    let mode = match cfg.search {
        Search::Budget => "бюджетный, как в игре",
        Search::Full => "полный перебор (--arena-full)",
    };
    let tw = match cfg.nature {
        Nature::Hybrid => match cfg.twilight {
            Twilight::ByMoves => "смена по ходам".to_string(),
            Twilight::Auto { max_secs } => format!(
                "смена по времени: авто 10–{:.0} с (виртуальные 3 с/полуход)",
                auto_max_clamped(max_secs)
            ),
        },
        Nature::Chess => "классические шахматы (смены природы нет)".to_string(),
        Nature::Checkers => "классические шашки (смены природы нет)".to_string(),
    };
    // Печатаем эффективный конфиг до старта: опечатка в ключах не должна
    // приводить к многочасовому прогону «не того» турнира.
    println!(
        "конфиг: природа={}, пар={}, шахматы={:?}, шашки={:?}, A={:?}, B={:?}, holds={}, draw_plies={}",
        nature_tag(cfg.nature),
        cfg.games,
        cfg.chess,
        cfg.checkers,
        cfg.difficulty,
        cfg.difficulty_black,
        cfg.holds,
        cfg.draw_plies
    );
    println!("поиск: {mode}; {tw}; парные игры с обменом цветов");
    if cfg.difficulty == cfg.difficulty_black.unwrap_or(cfg.difficulty) {
        println!("равная сила: вторая партия пары — копия первой (поиск не повторяется)");
    }
    println!();

    // CSV открываем сразу: каждая партия дописывается на диск, и обрыв
    // длинного прогона не теряет уже сыгранное.
    let mut out = std::fs::File::create(&cfg.out).ok();
    if let Some(f) = out.as_mut() {
        let _ = f.write_all(csv_header().as_bytes());
        let _ = f.flush();
        println!("CSV: {}", cfg.out.display());
    } else {
        println!("не удалось записать {}", cfg.out.display());
    }

    let rows = play_all(cfg, &mut out);
    drop(out);

    println!();
    // Сводка 1: результаты по цветам и парный счёт.
    println!(
        "{:>6} {:>7} | {:>4} {:>6} {:>4} {:>4} {:>4} {:>4} | {:>6} {:>6} {:>8} | {:>9}",
        "шахм.",
        "шашки",
        "пар",
        "партий",
        "бел.",
        "чёрн.",
        "ничьи",
        "незав.",
        "белые%",
        "чёрные%",
        "перевес",
        "счёт A:B"
    );
    for (chess, checkers) in combos(cfg) {
        let (chess_label, checkers_label) = combo_labels(cfg, chess, checkers);
        let set: Vec<&Row> = rows
            .iter()
            .filter(|r| r.chess == chess && r.checkers == checkers)
            .collect();
        let games = set.len().max(1) as f32;
        let white = set.iter().filter(|r| r.winner == Some(Side::White)).count();
        let black = set.iter().filter(|r| r.winner == Some(Side::Black)).count();
        let draws = set.iter().filter(|r| r.result.starts_with("draw")).count();
        let unfinished = set
            .iter()
            .filter(|r| r.result.starts_with("unfinished"))
            .count();
        let white_pct = white as f32 / games * 100.0;
        let black_pct = black as f32 / games * 100.0;
        let equal = cfg.difficulty == cfg.difficulty_black.unwrap_or(cfg.difficulty);
        let edge = if equal {
            format!("{:+.0} п.п.", white_pct - black_pct)
        } else {
            "—".to_string()
        };
        let score = match pair_score(cfg, &set) {
            Some((a, b)) => format!("{a:.1}:{b:.1}"),
            None => "—".to_string(),
        };
        println!(
            "{:>6} {:>7} | {:>4} {:>6} {:>4} {:>4} {:>4} {:>4} | {:>6.0} {:>6.0} {:>8} | {:>9}",
            chess_label,
            checkers_label,
            set.len() / 2,
            set.len(),
            white,
            black,
            draws,
            unfinished,
            white_pct,
            black_pct,
            edge,
            score
        );
    }

    println!();
    // Сводка 2: динамика партии и разбивка по фазам.
    println!(
        "{:>6} {:>7} | {:>6} {:>6} {:>7} {:>6} | {:>6} {:>6} {:>6} {:>6}",
        "шахм.", "шашки", "длина", "смены", "лидер↓", "флип", "шах.х", "шаш.х", "шах.вз", "шаш.вз"
    );
    for (chess, checkers) in combos(cfg) {
        let (chess_label, checkers_label) = combo_labels(cfg, chess, checkers);
        let set: Vec<&Row> = rows
            .iter()
            .filter(|r| r.chess == chess && r.checkers == checkers)
            .collect();
        let n = set.len().max(1) as f32;
        let plies: f32 = set.iter().map(|r| r.plies as f32).sum::<f32>() / n;
        let flips: f32 = set.iter().map(|r| r.flips as f32).sum::<f32>() / n;
        let behind = set.iter().filter(|r| r.winner_behind).count() as f32 / n;
        let decided = set.iter().filter(|r| r.flip_decided).count() as f32 / n;
        let pc: f32 = set.iter().map(|r| r.plies_chess as f32).sum::<f32>() / n;
        let pk: f32 = set.iter().map(|r| r.plies_checkers as f32).sum::<f32>() / n;
        let cc: f32 = set.iter().map(|r| r.caps_chess as f32).sum::<f32>() / n;
        let ck: f32 = set.iter().map(|r| r.caps_checkers as f32).sum::<f32>() / n;
        println!(
            "{:>6} {:>7} | {:>6.1} {:>6.1} {:>6.0}% {:>5.0}% | {:>6.1} {:>6.1} {:>6.1} {:>6.1}",
            chess_label,
            checkers_label,
            plies,
            flips,
            behind * 100.0,
            decided * 100.0,
            pc,
            pk,
            cc,
            ck
        );
    }

    println!();
    println!("«пар» — число пар, «партий» — в два раза больше: цвета в паре меняются.");
    println!("«перевес» — разница побед белых и чёрных в п.п.; только при равной силе.");
    println!("«счёт A:B» — очки стороны A (--difficulty) против B (--difficulty-black) по завершённым парам.");
    println!(
        "«лидер↓» — доля партий, где победитель на последней смене фаз был позади по материалу."
    );
    println!("«флип» — доля партий, решённых в первые два полухода после смены фаз.");
    println!("«шах.х/шаш.х» — средние полуходы в фазе, «вз» — средние взятия в фазе.");
    println!("В CSV: ms — среднее время на полуход, ms_total — сумма за партию, depth — средняя глубина, depth_max — максимум.");
    if cfg.nature == Nature::Hybrid && matches!(cfg.twilight, Twilight::Auto { .. }) {
        println!("«авто» — смена по времени: каждая фаза 10..auto_max с; часы виртуальные, 3 с фазы на полуход.");
    }
    if cfg.nature != Nature::Hybrid {
        println!("классика: смены природы нет — «смены», «лидер↓» и «флип» нулевые; длина и взятия — по фазам природы.");
    }
    println!("В CSV: nature — hybrid/chess/checkers; twilight — moves/auto/none; auto_max_secs — максимум случайной длительности фазы (0 для moves и классики).");
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn tiny_config(out: PathBuf) -> Config {
        Config {
            games: 1,
            chess: vec![4],
            checkers: vec![4],
            difficulty: Difficulty::Easy,
            difficulty_black: Some(Difficulty::Easy),
            holds: 0,
            draw_plies: 20,
            out,
            search: Search::Full,
            twilight: Twilight::ByMoves,
            nature: Nature::Hybrid,
            starter_ends: false,
        }
    }

    #[test]
    fn csv_has_time_and_depth_columns() {
        let out =
            std::env::temp_dir().join(format!("shatmat-arena-csv-{}.csv", std::process::id()));
        let cfg = tiny_config(out.clone());
        run(&cfg);
        let text = std::fs::read_to_string(&out).expect("CSV записан");
        let header = text.lines().next().expect("есть шапка");
        for col in [
            "pair",
            "white_diff",
            "black_diff",
            "ms",
            "ms_total",
            "depth",
            "depth_max",
            "twilight",
            "auto_max_secs",
        ] {
            assert!(
                header.split(',').any(|c| c == col),
                "в шапке нет колонки {col}: {header}"
            );
        }
        // Шапка и две партии одной пары.
        assert_eq!(text.lines().count(), 3, "ожидались шапка + 2 партии");
        let _ = std::fs::remove_file(out);
    }

    #[test]
    fn full_search_is_deterministic() {
        let a = play(
            4,
            4,
            Difficulty::Easy,
            Difficulty::Easy,
            0,
            20,
            0xDEAD_BEEF,
            0,
            Search::Full,
            Twilight::ByMoves,
            Nature::Hybrid,
            false,
        );
        let b = play(
            4,
            4,
            Difficulty::Easy,
            Difficulty::Easy,
            0,
            20,
            0xDEAD_BEEF,
            0,
            Search::Full,
            Twilight::ByMoves,
            Nature::Hybrid,
            false,
        );
        assert_eq!(a.result, b.result);
        assert_eq!(a.plies, b.plies);
        assert_eq!(a.flips, b.flips);
        assert_eq!(a.caps_chess, b.caps_chess);
        assert_eq!(a.caps_checkers, b.caps_checkers);
    }

    #[test]
    fn budgeted_search_reports_depth() {
        let g = Game::new(60.0);
        let mut seed = 0x1234_5678_9ABC_DEF1;
        let started = Instant::now();
        let (mv, depth) = ai::best_move_budgeted_depth(
            &g,
            Difficulty::Medium,
            &mut seed,
            Duration::from_millis(300),
        );
        assert!(mv.is_some(), "на стартовой позиции есть ходы");
        assert!(depth >= 1, "итеративное углубление дошло хотя бы до 1");
        assert!(
            started.elapsed() < Duration::from_secs(3),
            "бюджет 300 мс не должен растягиваться на секунды"
        );
    }

    #[test]
    fn pair_score_counts_points_for_both_colors() {
        let cfg = Config {
            games: 1,
            chess: vec![4],
            checkers: vec![4],
            difficulty: Difficulty::Hard,
            difficulty_black: Some(Difficulty::Medium),
            holds: 0,
            draw_plies: 20,
            out: PathBuf::from("unused.csv"),
            search: Search::Full,
            twilight: Twilight::ByMoves,
            nature: Nature::Hybrid,
            starter_ends: false,
        };
        let win = |white: Difficulty, black: Difficulty, winner: Option<Side>, result: &str| Row {
            chess: 4,
            checkers: 4,
            seed: 1,
            pair: 0,
            white,
            black,
            result: result.to_string(),
            winner,
            plies: 10,
            caps_chess: 0,
            caps_checkers: 0,
            flips: 1,
            plies_chess: 5,
            plies_checkers: 5,
            last_flip_material: 0,
            winner_behind: false,
            flip_decided: false,
            ms_total: 0,
            depth_sum: 0,
            depth_max: 0,
            stones_w: 0,
            stones_b: 0,
            caught_w: 0,
            caught_b: 0,
            stepped_w: 0,
            stepped_b: 0,
            closed_w: 0,
            closed_b: 0,
            mines_end_w: 0,
            mines_end_b: 0,
        };
        // A (Hard) выиграла белыми, затем чёрными — 2:0 в парном счёте.
        let r1 = win(
            Difficulty::Hard,
            Difficulty::Medium,
            Some(Side::White),
            "win White Mate",
        );
        let r2 = win(
            Difficulty::Medium,
            Difficulty::Hard,
            Some(Side::Black),
            "win Black Mate",
        );
        let set = vec![&r1, &r2];
        assert_eq!(pair_score(&cfg, &set), Some((2.0, 0.0)));
    }

    #[test]
    fn pair_score_counts_draws_and_skips_unfinished() {
        let cfg = Config {
            games: 2,
            chess: vec![4],
            checkers: vec![4],
            difficulty: Difficulty::Hard,
            difficulty_black: Some(Difficulty::Medium),
            holds: 0,
            draw_plies: 20,
            out: PathBuf::from("unused.csv"),
            search: Search::Full,
            twilight: Twilight::ByMoves,
            nature: Nature::Hybrid,
            starter_ends: false,
        };
        let mk = |pair: usize, white: Difficulty, black: Difficulty, winner: Option<Side>, result: &str| Row {
            chess: 4,
            checkers: 4,
            seed: 1,
            pair,
            white,
            black,
            result: result.to_string(),
            winner,
            plies: 10,
            caps_chess: 0,
            caps_checkers: 0,
            flips: 1,
            plies_chess: 5,
            plies_checkers: 5,
            last_flip_material: 0,
            winner_behind: false,
            flip_decided: false,
            ms_total: 0,
            depth_sum: 0,
            depth_max: 0,
            stones_w: 0,
            stones_b: 0,
            caught_w: 0,
            caught_b: 0,
            stepped_w: 0,
            stepped_b: 0,
            closed_w: 0,
            closed_b: 0,
            mines_end_w: 0,
            mines_end_b: 0,
        };
        // Пара 0: две ничьи — по 0.5 очка каждой стороне.
        let d1 = mk(0, Difficulty::Hard, Difficulty::Medium, None, "draw повторение");
        let d2 = mk(0, Difficulty::Medium, Difficulty::Hard, None, "draw повторение");
        // Пара 1: одна партия не доиграна — пара в счёт не идёт, хотя первая
        // партия формально выиграна стороной A.
        let u1 = mk(1, Difficulty::Hard, Difficulty::Medium, Some(Side::White), "win White мат");
        let u2 = mk(1, Difficulty::Medium, Difficulty::Hard, None, "unfinished");
        let set = vec![&d1, &d2, &u1, &u2];
        assert_eq!(pair_score(&cfg, &set), Some((1.0, 1.0)));
    }

    #[test]
    fn auto_config_uses_single_combo() {
        let cfg = Config {
            games: 1,
            chess: vec![4, 6, 8],
            checkers: vec![2, 4, 6, 8],
            difficulty: Difficulty::Easy,
            difficulty_black: None,
            holds: 0,
            draw_plies: 20,
            out: PathBuf::from("unused.csv"),
            search: Search::Budget,
            twilight: Twilight::Auto { max_secs: 20.0 },
            nature: Nature::Hybrid,
            starter_ends: false,
        };
        assert_eq!(combos(&cfg), vec![(0, 0)]);
    }

    #[test]
    fn auto_time_mode_flips_phase_and_is_deterministic() {
        let tw = Twilight::Auto { max_secs: 20.0 };
        let a = play(
            0,
            0,
            Difficulty::Easy,
            Difficulty::Easy,
            0,
            20,
            0xABCD_1234_5678_9F01,
            0,
            Search::Full,
            tw,
            Nature::Hybrid,
            false,
        );
        let b = play(
            0,
            0,
            Difficulty::Easy,
            Difficulty::Easy,
            0,
            20,
            0xABCD_1234_5678_9F01,
            0,
            Search::Full,
            tw,
            Nature::Hybrid,
            false,
        );
        assert_eq!(a.result, b.result);
        assert_eq!(a.plies, b.plies);
        assert_eq!(a.flips, b.flips);
        assert!(a.plies > 0);
        assert!(
            a.flips >= 1,
            "за 10–20-секундные фазы природа должна смениться хотя бы раз"
        );
    }
    /// Классика (`--nature chess|checkers`): одна комбинация без сетки длин
    /// фаз, без смен природы и без «переломов»; шашки идут на шашечной доске
    /// с русскими правилами (любая серия), а не с гибридным максимумом.
    #[test]
    fn classic_nature_uses_single_combo_and_no_flips() {
        let cfg = Config {
            games: 1,
            chess: vec![4, 6, 8],
            checkers: vec![2, 4, 6],
            difficulty: Difficulty::Easy,
            difficulty_black: Some(Difficulty::Easy),
            holds: 0,
            draw_plies: 20,
            out: PathBuf::from("unused.csv"),
            search: Search::Full,
            twilight: Twilight::ByMoves,
            nature: Nature::Chess,
            starter_ends: false,
        };
        assert_eq!(combos(&cfg), vec![(0, 0)], "у классики одна комбинация");
        let chk = Config { nature: Nature::Checkers, ..cfg };
        assert_eq!(combos(&chk), vec![(0, 0)]);
        assert_eq!(combo_labels(&chk, 0, 0), ("—".to_string(), "шашки".to_string()));

        let chess = play(
            0,
            0,
            Difficulty::Easy,
            Difficulty::Easy,
            0,
            20,
            0xC0FF_EE12_3456_789B,
            0,
            Search::Full,
            Twilight::ByMoves,
            Nature::Chess,
            false,
        );
        assert!(chess.plies > 0, "шахматная партия сыграна");
        assert_eq!(chess.flips, 0, "в шахматах смены природы нет");
        assert_eq!(chess.plies_chess, chess.plies);
        assert_eq!(chess.plies_checkers, 0);
        assert!(!chess.flip_decided && !chess.winner_behind, "флипы — только у сумерек");

        let ch = play(
            0,
            0,
            Difficulty::Easy,
            Difficulty::Easy,
            0,
            20,
            0xC0FF_EE12_3456_789B,
            0,
            Search::Full,
            Twilight::ByMoves,
            Nature::Checkers,
            false,
        );
        assert!(ch.plies > 0, "шашечная партия сыграна");
        assert_eq!(ch.flips, 0);
        assert_eq!(ch.plies_checkers, ch.plies);
        assert_eq!(ch.plies_chess, 0);
        assert!(!ch.flip_decided && !ch.winner_behind);
    }

    /// `nature` классики попадает в CSV: одна строка-шапка, одна пара = две
    /// одинаковые строки (равная сила), `twilight=none`, `chess_moves=0`.
    #[test]
    fn classic_nature_csv_marks_nature_and_single_combo() {
        let out = std::env::temp_dir().join(format!(
            "shatmat-arena-nature-{}.csv",
            std::process::id()
        ));
        let cfg = Config {
            games: 1,
            chess: vec![4, 6, 8],
            checkers: vec![2, 4, 6],
            difficulty: Difficulty::Easy,
            difficulty_black: Some(Difficulty::Easy),
            holds: 0,
            draw_plies: 20,
            out: out.clone(),
            search: Search::Full,
            twilight: Twilight::ByMoves,
            nature: Nature::Checkers,
            starter_ends: false,
        };
        run(&cfg);
        let text = std::fs::read_to_string(&out).expect("CSV записан");
        let mut lines = text.lines();
        let header = lines.next().expect("шапка");
        assert!(header.split(',').any(|c| c == "nature"), "в шапке нет nature: {header}");
        let rows: Vec<Vec<&str>> = lines.map(|l| l.split(',').collect()).collect();
        assert_eq!(rows.len(), 2, "одна пара = две строки (равная сила)");
        let idx = header.split(',').position(|c| c == "nature").unwrap();
        let tw = header.split(',').position(|c| c == "twilight").unwrap();
        for r in &rows {
            assert_eq!(r[idx], "checkers");
            assert_eq!(r[tw], "none");
            assert_eq!(r[2], "0", "chess_moves=0 у классики");
            assert_eq!(r[3], "0", "checkers_moves=0 у классики");
        }
        let _ = std::fs::remove_file(out);
    }
}
