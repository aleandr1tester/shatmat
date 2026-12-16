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
//! в CSV, а сводка печатается в stdout.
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
use crate::game::{Game, Kind, Phase, Side, Status};

/// Режим поиска хода в турнире.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Search {
    /// Как в игре: итеративное углубление со сроком (`ai::time_budget`).
    Budget,
    /// Полный перебор без срока: детерминирован и не зависит от машины.
    Full,
}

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
}

/// Результат одной партии — строка будущего CSV и данные для сводки.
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
) -> Row {
    let mut g = Game::new(60.0);
    g.set_twilight_by_moves(true);
    g.set_phase_len(Phase::Chess, chess);
    g.set_phase_len(Phase::Checkers, checkers);
    g.set_move_time_limit(180.0);
    g.mandatory_capture = true;
    g.crown_non_pawns = true;
    g.max_chain = true;
    g.king_escape = true;
    g.promotion_choice = false;
    g.hold_max = holds;
    g.draw_plies = draw_plies;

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

    while !g.is_over() && plies < 400 {
        // Докручиваем паузу сумерек и сам переход, чтобы следующий ход
        // не «перескочил» смену природы.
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
        if g.is_over() {
            break;
        }
        let side_difficulty = if g.turn == Side::White { white } else { black };
        let started = Instant::now();
        let (mv, depth) = match search {
            Search::Budget => ai::best_move_budgeted_depth(
                &g,
                side_difficulty,
                &mut seed,
                ai::time_budget(side_difficulty),
            ),
            Search::Full => ai::best_move_with_depth(&g, side_difficulty, &mut seed),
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
        g.apply(mv);
        plies += 1;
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
        if g.phase != prev_phase {
            flips += 1;
            prev_phase = g.phase;
            last_flip_ply = plies;
            last_flip_material = g.material_diff();
        }
    }

    let (result, winner) = match &g.status {
        Status::Win { side, reason } => (format!("win {:?} {}", side, reason), Some(*side)),
        Status::Draw { reason } => (format!("draw {}", reason), None),
        _ => ("unfinished".to_string(), None),
    };
    let winner_behind = match winner {
        Some(Side::White) => last_flip_material < 0,
        Some(Side::Black) => last_flip_material > 0,
        None => false,
    };
    let flip_decided = winner.is_some() && plies.saturating_sub(last_flip_ply) <= 2;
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
    }
}

/// Играет сетку партий и возвращает строки.
fn play_all(cfg: &Config) -> Vec<Row> {
    let mut rows: Vec<Row> = Vec::new();
    let a = cfg.difficulty;
    let b = cfg.difficulty_black.unwrap_or(a);
    for &chess in &cfg.chess {
        for &checkers in &cfg.checkers {
            for index in 0..cfg.games {
                let seed = seed_for(index);
                // Пара: A белыми, затем B белыми — тот же seed, те же часы.
                rows.push(play(
                    chess,
                    checkers,
                    a,
                    b,
                    cfg.holds,
                    cfg.draw_plies,
                    seed,
                    index,
                    cfg.search,
                ));
                rows.push(play(
                    chess,
                    checkers,
                    b,
                    a,
                    cfg.holds,
                    cfg.draw_plies,
                    seed,
                    index,
                    cfg.search,
                ));
            }
            eprint!(
                "\rсыграно: шахматы {} / шашки {} — {} пар ({} партий)",
                chess,
                checkers,
                cfg.games,
                cfg.games * 2
            );
        }
    }
    eprintln!();
    rows
}

/// CSV: подробные данные по каждой партии (по нему можно строить свои срезы).
///
/// Старые колонки оставлены на своих местах, новые добавлены в конец, чтобы
/// внешние срезы не ломались.
fn csv_text(cfg: &Config, rows: &[Row]) -> String {
    let mut csv = String::from(
        "holds,draw_plies,chess_moves,checkers_moves,seed,result,winner,plies,caps_chess,caps_checkers,flips,last_flip_material,winner_behind,flip_decided,plies_chess,plies_checkers,pair,white_diff,black_diff,ms,ms_total,depth,depth_max\n",
    );
    for r in rows {
        let winner = match r.winner {
            Some(Side::White) => "white",
            Some(Side::Black) => "black",
            None => "",
        };
        let moves = r.plies.max(1) as u128;
        let ms = r.ms_total / moves;
        let depth = r.depth_sum as f32 / r.plies.max(1) as f32;
        csv.push_str(&format!(
            "{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{:.1},{}\n",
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
        ));
    }
    csv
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
    let rows = play_all(cfg);

    let mode = match cfg.search {
        Search::Budget => "бюджетный, как в игре",
        Search::Full => "полный перебор (--arena-full)",
    };
    println!("поиск: {mode}; парные игры с обменом цветов");
    println!();

    let csv = csv_text(cfg, &rows);
    if let Ok(mut f) = std::fs::File::create(&cfg.out) {
        let _ = f.write_all(csv.as_bytes());
        println!("CSV: {}", cfg.out.display());
    } else {
        println!("не удалось записать {}", cfg.out.display());
    }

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
    for &chess in &cfg.chess {
        for &checkers in &cfg.checkers {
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
                chess,
                checkers,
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
    }

    println!();
    // Сводка 2: динамика партии и разбивка по фазам.
    println!(
        "{:>6} {:>7} | {:>6} {:>6} {:>7} {:>6} | {:>6} {:>6} {:>6} {:>6}",
        "шахм.", "шашки", "длина", "смены", "лидер↓", "флип", "шах.х", "шаш.х", "шах.вз", "шаш.вз"
    );
    for &chess in &cfg.chess {
        for &checkers in &cfg.checkers {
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
                chess,
                checkers,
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
}
