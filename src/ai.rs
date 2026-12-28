//! Компьютерный соперник: перебор вариантов с оценкой позиции.
//!
//! Сложность задаёт глубину поиска: легко — мелкий поиск и жребий, средне — 3 полухода,
//! сложно — 5 полуходов с отсечением. Перебор переходит через смену фаз.
//! Оценка учитывает и шахматную, и шашечную силу фигур, потому что через
//! несколько секунд природа фигур меняется.
//!
//! Устройство:
//! - `best_move` — точка входа: отбор безопасных ходов, затем negamax
//!   с альфа-бета-отсечением;
//! - смена фаз видна поиску и по ходам, и по времени: в таймерном режиме
//!   перебор ведёт часы фазы (`TIME_PLY_SECS` за полуход), поэтому
//!   переворот случается внутри варианта, а не застаёт врасплох;
//! - `negamax` — сам поиск: оценка всегда со стороны того, кто ходит,
//!   поэтому знак переворачивается при смене стороны;
//! - `eval_white` — статическая оценка: материал, проход пешек, безопасность
//!   короля в шашках, ловушка «короли вплотную» и риск короля перед сменой фаз;
//! - вспомогательные функции считают атаки на короля по диагоналям.
//!
//! Важная особенность правил: серия взятий не меняет сторону, поэтому
//! в negamax такой ход не уменьшает глубину и не переворачивает знак.

use crate::game::{Board, Game, Kind, Move, Phase, Side, Square, Status};
use std::time::Duration;
use web_time::Instant;

/// Уровни сложности ИИ.
///
/// Отличаются не только глубиной: «легко» считает мелко и выбирает случайный
/// из разумных ходов — так новичок видит живую игру, а не мгновенный разгром.
/// «Эксперт» — четвёртый, самый сильный уровень: глубже «сложно» и думает
/// дольше.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Difficulty {
    Easy,
    Medium,
    Hard,
    Expert,
}

impl Difficulty {
    /// Подпись для интерфейса.
    pub fn label_ru(self) -> &'static str {
        match self {
            Difficulty::Easy => crate::i18n::tr("легко"),
            Difficulty::Medium => crate::i18n::tr("средне"),
            Difficulty::Hard => crate::i18n::tr("сложно"),
            Difficulty::Expert => crate::i18n::tr("эксперт"),
        }
    }

    /// Подпись для журнала: русская для русской локализации, английская для остальных.
    pub fn label_log(self) -> &'static str {
        match self {
            Difficulty::Easy => crate::i18n::log("легко"),
            Difficulty::Medium => crate::i18n::log("средне"),
            Difficulty::Hard => crate::i18n::log("сложно"),
            Difficulty::Expert => crate::i18n::log("эксперт"),
        }
    }

    /// Глубина поиска в полуходах для каждого уровня.
    ///
    /// «Легко» — не жребий без расчёта, а мелкий поиск (2 полухода в
    /// шахматах, 3 в шашках): он видит немедленные взятия и мат в один ход,
    /// но не дальше. Из ходов, что не хуже лучшего на `EASY_MARGIN`, берётся
    /// случайный — ошибки остаются, но худшие варианты отсеяны.
    fn depth(self) -> u8 {
        match self {
            // Глубина в шахматной фазе; в шашках к ней добавляется два
            // полухода (см. `best_move`): ветвление там меньше, а серии
            // взятий длиннее — именно на них раньше терялся король.
            Difficulty::Easy => 2,
            Difficulty::Medium => 3,
            Difficulty::Hard => 4,
            // «Эксперт» — на полуход глубже «сложно»: в шахматах 5, в шашках 6.
            Difficulty::Expert => 5,
        }
    }
}

/// Все уровни в порядке показа — для переключателя в настройках.
pub const ALL_DIFFICULTIES: [Difficulty; 4] = [
    Difficulty::Easy,
    Difficulty::Medium,
    Difficulty::Hard,
    Difficulty::Expert,
];

/// «Легко»: насколько ход может быть хуже лучшего, чтобы ещё попасть в
/// жребий (в единицах оценки — «пешках»). Ходы хуже отсеиваются; из
/// оставшихся берётся случайный. Так «легко» ошибается, но не играет
/// заведомо проигрышные ходы вроде подставки ферзя.
const EASY_MARGIN: f32 = 1.0;

/// Оценка мата: заведомо больше любой материальной оценки.
///
/// Из неё вычитается номер полухода (`ply`), чтобы мат в один ход ценился
/// выше мата в три: иначе поиск мог бы отложить победу «на потом».
const MATE: f32 = 100_000.0;
/// Граница «бесконечности» для начальных значений оценки и альфы.
const INF: f32 = 1_000_000.0;

/// Сколько секунд в среднем «стоит» один полуход при смене фаз по времени.
///
/// Перебор не идёт по реальному времени: он клонирует позиции и делает ходы
/// мгновенно, а часы фазы в игре тикают по секундам. Чтобы поиск видел
/// таймерный переворот, часам нужна оценка темпа. Ориентир — партия с
/// компьютером: человек думает в среднем 2–4 с, компьютер — 2–3 с, но его
/// ходы часы фазы не тратят (`phase_hold`). Ошибка в пару секунд сдвигает
/// переворот на один полуход — это всё равно лучше, чем не видеть его вовсе.
const TIME_PLY_SECS: f32 = 3.0;

/// Часы фазы для перебора.
///
/// В режиме «по времени» смена фаз наступает по секундам, а не по счётчику
/// ходов, поэтому перебору нужно знать темп. `hold` повторяет `phase_hold`
/// из игры: пока думает компьютер, часы фазы стоят; `root` — сторона,
/// которая ходит в корне, чтобы отличить её полуходы от полуходов соперника.
#[derive(Clone, Copy)]
struct Clock {
    hold: bool,
    root: Side,
}

/// Что поиск знает о позиции корня на весь перебор.
#[derive(Clone, Copy)]
struct Ctx {
    clock: Clock,
    /// Считать ли камни в переборе. Пока камней нет ни в руке, ни на доске,
    /// поиск не ставит их и не оценивает угрозы: «думать о камнях» начинаем,
    /// когда они действительно появились, а не с первого хода партии.
    stones: bool,
    /// Срок поиска (итеративное углубление); None — полный перебор.
    deadline: Option<Instant>,
}

fn deadline_passed(deadline: Option<Instant>) -> bool {
    match deadline {
        Some(d) => Instant::now() >= d,
        None => false,
    }
}

/// Нужно ли перебору думать о камнях: они уже есть в руке или на доске.
///
/// В шахматной фазе камни спят, но пул и мины переходят в шашки внутри
/// варианта, поэтому решает не фаза, а наличие камней у сторон. Свежесрубленная
/// фигура в варианте даст камень только в реальной партии — в переборе этот
/// камень не «предзаказывается»: пока его нет, камни не считаются.
fn stones_in_search(g: &Game) -> bool {
    g.traps_enabled()
        && (g.go_pool[0] > 0
            || g.go_pool[1] > 0
            || g.go_stones[0] != 0
            || g.go_stones[1] != 0)
}

/// Сколько времени даётся на ход в игре: итеративное углубление прерывается
/// по этому сроку, и ход не затягивается на десятки секунд в шашках, где
/// тихих ходов много. «Средне» — 0,75 с, «сложно» — 2,5 с: на тяжёлых шашечных
/// позициях полный перебор глубины 5 занимает ~1–3 с (зависит от машины), и
/// запас 2,5 с позволяет досчитать её там, где полный укладывается в бюджет
/// (раньше с 1,6 с ИИ часто останавливался на глубине 4). Полный перебор без срока
/// (`best_move`) остаётся для тестов и турнира ИИ — там результат
/// детерминирован и не зависит от скорости машины.
pub fn time_budget(difficulty: Difficulty) -> Duration {
    match difficulty {
        Difficulty::Easy => Duration::from_millis(0),
        Difficulty::Medium => Duration::from_millis(750),
        // «Сложно» — 2,5 с: на тяжёлых шашечных позициях (много тихих ходов)
        // полный перебор глубины 5 занимает ~1–3 с. Запас 2,5 с позволяет
        // досчитать её там, где полный укладывается в бюджет (с прежними
        // 1,6 с ИИ почти всегда останавливался на глубине 4). Ход всё равно
        // укладывается в ~3 с вместе с паузой перед ним (см. `App::ai_wait`).
        Difficulty::Hard => Duration::from_millis(2500),
        // «Эксперт» — 6 с: глубина 5 в шахматах / 6 в шашках. Итеративное
        // углубление берёт лучший ход последней доигранной глубины, поэтому
        // в тяжёлых позициях он может остановиться на 4–5 — это честный
        // «глубокий» уровень, а не ожидание впустую.
        Difficulty::Expert => Duration::from_millis(6000),
    }
}

/// Лучший ход для стороны, которая сейчас ходит (полный перебор без срока).
///
/// Порядок работы:
/// 1. Отбрасываются ходы, после которых свой король в шашках остаётся
///    под боем, ходы, подставляющие короля под удар сразу после смены
///    фаз, и ходы, оставляющие королей вплотную в гибридных шашках (при
///    перевороте короля забирает тот, чей ход). Если безопасных нет —
///    берутся все: лучше плохой ход, чем отказ.
/// 2. «Легко» — случайный безопасный ход, без перебора.
/// 3. Иначе — negamax с альфа-бета-отсечением. В шашках глубина на один
///    полуход больше: ветвление там меньше, а серии взятий длиннее.
///    Смена фаз по ходам и по времени доигрывается внутри перебора: при
///    таймерной смене часы фазы идут в ход человека, а в ход компьютера
///    стоят — как `phase_hold` в игре.
///
/// Одинаковые по оценке ходы иногда заменяются (шанс 1 из 3): иначе ИИ
/// играл бы одну и ту же партию от одного и того же сида без вариативности.
///
/// Это полный перебор: в шашечной фазе с 30–60 тихими ходами он может идти
/// секунды, поэтому в игре зовётся `best_move_budgeted` (срок + итеративное
/// углубление). Здесь же — эталон для тестов и `--arena-full`.
#[allow(dead_code)] // эталон для тестов; турнир и игра зовут вариант с глубиной/сроком
pub fn best_move(g: &Game, difficulty: Difficulty, seed: &mut u64) -> Option<Move> {
    best_move_with_depth(g, difficulty, seed).0
}

/// То же, что `best_move`, но возвращает и достигнутую глубину: турниру ИИ
/// она нужна в CSV, чтобы отличать «бюджет закончился» от «глубина дошла».
pub fn best_move_with_depth(
    g: &Game,
    difficulty: Difficulty,
    seed: &mut u64,
) -> (Option<Move>, u8) {
    best_move_impl(g, difficulty, seed, None)
}

/// Лучший ход с ограничением времени: итеративное углубление от глубины 1
/// до целевой; если срок вышел — берётся лучший ход последней доигранной
/// глубины. Так ход компьютера в игре не затягивается: в шашечной фазе с
/// 30–60 ходами полный перебор глубины 5 занимал 5–30 секунд, а со сроком
/// 0.75–2.5 с ход укладывается в ~2–3 секунды вместе с паузой перед ходом.
pub fn best_move_budgeted(
    g: &Game,
    difficulty: Difficulty,
    seed: &mut u64,
    budget: Duration,
) -> Option<Move> {
    best_move_budgeted_depth(g, difficulty, seed, budget).0
}

/// Бюджетный поиск с глубиной: для турнира ИИ, чтобы писать её в CSV.
/// Поведение то же, что у `best_move_budgeted`.
pub fn best_move_budgeted_depth(
    g: &Game,
    difficulty: Difficulty,
    seed: &mut u64,
    budget: Duration,
) -> (Option<Move>, u8) {
    best_move_impl(g, difficulty, seed, Some(Instant::now() + budget))
}

/// Общая часть: `deadline == None` — ровно прежний полный перебор (тот же
/// порядок ходов, тот же жребий, те же результаты); `Some` — итеративное
/// углубление со сроком. Возвращает ход и достигнутую глубину.
fn best_move_impl(
    g: &Game,
    difficulty: Difficulty,
    seed: &mut u64,
    deadline: Option<Instant>,
) -> (Option<Move>, u8) {
    let stones = stones_in_search(g);
    let all_moves = ai_moves_in(g, stones);
    if all_moves.is_empty() {
        return (None, 0);
    }
    // В шашках король — король: не разрешаем ИИ добровольно ставить его
    // под удар, если есть хотя бы один безопасный ход.
    let safe: Vec<Move> = all_moves
        .iter()
        .copied()
        .filter(|mv| !move_leaves_king_attacked(g, *mv))
        .filter(|mv| !exposes_king_after_flip(g, *mv))
        .filter(|mv| !move_leaves_kings_adjacent(g, *mv))
        .collect();
    let moves = if safe.is_empty() { all_moves } else { safe };
    // Порядок ходов канонический и зеркально-симметричный (см. `order`),
    // поэтому и «лёгкий» жребий, и перебор одинаково видят зеркала.
    let ordered = order(g, moves);

    // В шашечной фазе ветвление меньше — смотрим на полуход глубже, иначе
    // серии взятий остаются вне горизонта поиска.
    // В шашках смотрим глубже: ветвление меньше, а серии взятий длиннее.
    // «Среднему» добавляем два полухода — именно там человек и выигрывал
    // сериями; «сложному» хватает одного, иначе на цепочках оно считает
    // десятки секунд.
    let depth = match (difficulty, g.phase) {
        (Difficulty::Medium, Phase::Checkers) => difficulty.depth() + 2,
        (_, Phase::Checkers) => difficulty.depth() + 1,
        _ => difficulty.depth(),
    };
    // Диагностические ручки калибровки (в обычной игре не заданы).
    let mut depth = depth;
    if let Ok(v) = std::env::var("SHATMAT_DEPTH_BONUS") {
        depth += v.parse::<u8>().unwrap_or(0);
    }
    if g.turn == Side::White {
        if let Ok(v) = std::env::var("SHATMAT_WHITE_DEPTH_BONUS") {
            depth += v.parse::<u8>().unwrap_or(0);
        }
    }
    // Калибровка «эксперта» (замер 18.12.2026): в гибриде 6/4 с «фазу
    // заканчивает начинающий» «эксперт» белыми играл 43,8% против 85,4%
    // чёрными — белым не хватало темпа. +1 к глубине белым (6 в шахматах /
    // 7 в шашках) поднял белых до 62,5% (24 пары) — цель ≥65% не достигнута,
    // пробуем +2: 7 в шахматах / 8 в шашках (у чёрных по-прежнему 5/6).
    // Замер — в BALANCE P0.9. Только гибрид: в классике перекоса не мерили
    // и глубину не меняем.
    if difficulty == Difficulty::Expert && g.turn == Side::White && g.twilight_on() {
        depth += 2;
    }
    // Часы фазы: в режиме «по времени» переворот наступает по секундам, и
    // без этой модели поиск играл бы в шахматы «как будто они навсегда».
    let clock = Clock {
        hold: g.phase_hold,
        root: g.turn,
    };
    let ctx = Ctx {
        clock,
        stones,
        deadline,
    };

    // «Легко»: считаем мелким поиском (глубина 2 в шахматах, 3 в шашках —
    // видит немедленные взятия и мат в один ход), но выбираем случайно среди
    // ходов, что не хуже лучшего на EASY_MARGIN. Худшие варианты отсеяны,
    // заведомо проигрышные ходы не играются, а «человеческая» случайность
    // остаётся. Срок (deadline) здесь не используется: расчёт короткий.
    if difficulty == Difficulty::Easy {
        if ordered.len() == 1 {
            return (Some(ordered[0]), 0);
        }
        let easy_ctx = Ctx {
            deadline: None,
            ..ctx
        };
        let mut scored: Vec<(Move, f32)> = Vec::with_capacity(ordered.len());
        for mv in ordered.iter().copied() {
            let s = search_root_move(g, mv, depth, -INF, easy_ctx).unwrap_or(-INF);
            scored.push((mv, s));
        }
        let best = scored.iter().map(|x| x.1).fold(-INF, f32::max);
        let picks: Vec<Move> = scored
            .iter()
            .filter(|(_, s)| *s >= best - EASY_MARGIN - 0.001)
            .map(|(m, _)| *m)
            .collect();
        // Порядок в `picks` канонический, жребий — тот же next_rand(seed):
        // зеркальная позиция получает зеркальный ход.
        let i = (next_rand(seed) as usize) % picks.len();
        return (Some(picks[i]), depth);
    }

    if deadline.is_none() {
        // Полный перебор: порядок и жребий — как раньше (на нём стоят тесты
        // и турнир ИИ, поэтому он не меняется).
        let mut best = ordered[0];
        let mut best_score = -INF;
        let mut alpha = -INF;
        for mv in ordered {
            let mut score = search_root_move(g, mv, depth, alpha, ctx).unwrap_or(-INF);
            // Закрытое окно `-alpha` даёт для слабых ходов лишь верхнюю
            // границу, и она может совпасть с оценкой лучшего хода. Тогда
            // ход выглядел бы «равным» и жребий мог бы заменить лучший ход
            // на проигрышный. Пересчитываем подозрительно близкий ход с
            // полным окном, чтобы сравнивать настоящие оценки.
            if (score - best_score).abs() <= 0.001 {
                score = search_root_move(g, mv, depth, -INF, ctx).unwrap_or(-INF);
            }
            if score > best_score + 0.001 {
                best_score = score;
                best = mv;
                alpha = alpha.max(score);
            } else if (score - best_score).abs() <= 0.001 && next_rand(seed) % 3 == 0 {
                best = mv;
            }
        }
        return (Some(best), depth);
    }

    // Итеративное углубление: глубина 1, 2, … до целевой, пока не вышел срок.
    // На следующей глубине лучший ход предыдущей идёт первым, остальные
    // сохраняют статический порядок (взятия впереди). В шашках это ускоряет
    // поиск в разы (тихий ход, оказавшийся лучшим, сразу поднимает альфу),
    // а в шахматах не хуже статического: взятия всё равно идут следом.
    let mut best = ordered[0];
    let mut best_depth = 0u8;
    let mut root_order = ordered;
    for d in 1..=depth {
        if deadline_passed(deadline) {
            break;
        }
        let mut alpha = -INF;
        let mut iter_best = root_order[0];
        let mut iter_score = -INF;
        let mut aborted = false;
        for mv in root_order.iter().copied() {
            let Some(mut score) = search_root_move(g, mv, d, alpha, ctx) else {
                aborted = true;
                break;
            };
            // Как и в полном переборе: граница отсечения не должна
            // выдавать себя за равный по оценке ход.
            if (score - iter_score).abs() <= 0.001 {
                match search_root_move(g, mv, d, -INF, ctx) {
                    Some(exact) => score = exact,
                    None => {
                        aborted = true;
                        break;
                    }
                }
            }
            if score > iter_score + 0.001 {
                iter_score = score;
                iter_best = mv;
                alpha = alpha.max(score);
            } else if (score - iter_score).abs() <= 0.001 && next_rand(seed) % 3 == 0 {
                iter_best = mv;
            }
            if deadline_passed(deadline) {
                aborted = true;
                break;
            }
        }
        if aborted {
            break;
        }
        best = iter_best;
        best_depth = d;
        // Лучший ход — первым, остальные — в статическом порядке.
        let key = |m: &Move| (m.from, m.to, m.captured);
        let mut next: Vec<Move> = Vec::with_capacity(root_order.len());
        next.push(best);
        for m in &root_order {
            if key(m) != key(&best) {
                next.push(*m);
            }
        }
        root_order = next;
    }
    (Some(best), best_depth)
}

/// Оценка хода из корня. Для соперника в ребёнке передаём окно с границей
/// `-alpha`, чтобы слабые ходы отсекались сразу; серия взятий остаётся у
/// ходящего и считается полным окном. Возвращает `None` только при обрыве
/// по сроку.
fn search_root_move(
    g: &Game,
    mv: Move,
    depth: u8,
    alpha: f32,
    ctx: Ctx,
) -> Option<f32> {
    let mut child = g.clone();
    child.trim_for_search();
    apply_auto(&mut child, mv);
    finish_after_move(&mut child, ctx.clock);
    child.trim_for_search();
    if child.turn == g.turn {
        // Серия взятий: знак не переворачиваем, глубина не тратится.
        negamax(&child, depth, -INF, INF, 1, ctx)
    } else {
        negamax(&child, depth.saturating_sub(1), -INF, -alpha, 1, ctx).map(|s| -s)
    }
}

/// Оценка со стороны того, кто ходит: чем больше, тем лучше для него.
///
/// Классический negamax: одна функция и для максимизирующей, и для
/// минимизирующей стороны, потому что оценка меняет знак при передаче хода.
/// `alpha`/`beta` — окно отсечения: если оценка уже хуже найденной
/// альтернативы у родителя, ветку можно не доигрывать.
///
/// Терминальные состояния проверяются до глубины: мат ценится почти
/// бесконечно, ничья — ровно ноль. Из мата вычитается `ply`, поэтому
/// быстрая победа предпочтительнее медленной.
fn negamax(g: &Game, depth: u8, mut alpha: f32, beta: f32, ply: u8, ctx: Ctx) -> Option<f32> {
    // Срок вышел — узел не доигрываем: итерация отбрасывается целиком.
    if deadline_passed(ctx.deadline) {
        return None;
    }
    match &g.status {
        Status::Win { side, .. } => {
            return Some(if *side == g.turn {
                MATE - ply as f32
            } else {
                -MATE + ply as f32
            });
        }
        // Ничья одинаково ничейна для обеих сторон.
        Status::Draw { .. } => return Some(0.0),
        _ => {}
    }
    if depth == 0 {
        // Продление на взятиях: обрывать поиск ровно в момент, когда фигуры
        // можно бить, — значит «не видеть» серию. Особенно больно это в шашках,
        // где цепочка доходит до короля. Доигрываем только взятия, не больше
        // трёх полуходов, чтобы время оставалось разумным.
        return quiesce(g, alpha, beta, 3, ctx);
    }
    let moves = ai_moves_in(g, ctx.stones);
    if moves.is_empty() {
        return Some(eval_for_turn(g, ctx.stones));
    }

    let mut best = -INF;
    for mv in order(g, moves) {
        let mut child = g.clone();
        child.trim_for_search();
        apply_auto(&mut child, mv);
        // Смена фаз доигрывается внутри перебора: и предсказуемая (по ходам),
        // и по часам — переворот не должен заставать врасплох.
        finish_after_move(&mut child, ctx.clock);
        // Снимок/журнал/ключ повтора, дописанные `apply`, в переборе не нужны:
        // не тащим их в клоны потомков.
        child.trim_for_search();
        // Серия взятий идёт без смены стороны: глубина не тратится,
        // знак не меняется.
        let score = if child.turn == g.turn {
            negamax(&child, depth, alpha, beta, ply + 1, ctx)?
        } else {
            let s = negamax(&child, depth - 1, -beta, -alpha, ply + 1, ctx)?;
            -s
        };
        if score > best {
            best = score;
        }
        if best > alpha {
            alpha = best;
        }
        if alpha >= beta {
            break;
        }
    }
    Some(best)
}

/// Доигрывает серию взятий за горизонтом поиска.
///
/// Это «тихий» поиск: рассматриваются только ходы со взятием, поэтому
/// ветвление маленькое. Оценка берётся и по текущей позиции — если бить
/// невыгодно, лучше просто остановиться. Сторона, продолжающая цепочку
/// (серия не передаёт ход), сохраняет глубину `q`.
fn quiesce(g: &Game, mut alpha: f32, beta: f32, q: u8, ctx: Ctx) -> Option<f32> {
    if deadline_passed(ctx.deadline) {
        return None;
    }
    let stand = match &g.status {
        Status::Win { side, .. } => {
            return Some(if *side == g.turn { MATE } else { -MATE });
        }
        Status::Draw { .. } => return Some(0.0),
        _ => eval_for_turn(g, ctx.stones),
    };
    if q == 0 {
        return Some(stand);
    }
    // Только взятия и ровно они: в шашках тихих ходов в разы больше, и
    // строить все ходы на каждом листе перебора, чтобы взять из них два-три
    // взятия, было дорого (на старте шашек — заметная доля времени хода).
    let captures = g.capture_moves();
    if captures.is_empty() {
        return Some(stand);
    }
    let mut best = stand;
    for mv in order(g, captures) {
        let mut child = g.clone();
        child.trim_for_search();
        apply_auto(&mut child, mv);
        finish_after_move(&mut child, ctx.clock);
        child.trim_for_search();
        let score = if child.turn == g.turn {
            quiesce(&child, alpha, beta, q, ctx)?
        } else {
            let s = quiesce(&child, -beta, -alpha, q - 1, ctx)?;
            -s
        };
        if score > best {
            best = score;
        }
        if best > alpha {
            alpha = best;
        }
        if alpha >= beta {
            break;
        }
    }
    Some(best)
}

/// Применяет ход и, если пешка дошла до края, сразу выбирает ферзя.
/// Компьютер не спрашивает игрока — он всегда превращает в ферзя.
///
/// Нужен, чтобы перебор не останавливался на состоянии «ждём выбора
/// превращения»: иначе поиск считал бы такой узел листом.
fn apply_auto(g: &mut Game, mv: Move) {
    g.apply(mv);
    if g.pending_promotion.is_some() {
        g.choose_promotion(Kind::Queen);
    }
}

/// Доигрывает всё, что случилось после хода в переборе: часы фазы (режим
/// «по времени»), отложенную смену фаз и превращение после переворота.
///
/// В игре после переворота пешка на последнем ряду (и пешка-дамка по чипу
/// «Пешка-дамка → ферзь») ждёт выбора игрока; компьютер всегда берёт ферзя.
/// Без этого поиск считал бы такую позицию листом и не видел бы, что пешка
/// превратилась.
fn finish_after_move(g: &mut Game, clock: Clock) {
    tick_clock(g, clock);
    let was = g.phase;
    g.settle_twilight();
    if g.pending_promotion.is_some() {
        g.choose_promotion(Kind::Queen);
    }
    // Новая фаза по времени: длину берём ожидаемую, а не случайную из
    // генератора — иначе оценка одного и того же узла зависела бы от того,
    // сколько случайных чисел потянули соседние ветки.
    if g.twilight_on() && !g.twilight_by_moves && g.phase != was {
        let secs = if g.auto_phase {
            (crate::game::MIN_AUTO_SECS + g.auto_max) * 0.5
        } else if g.phase == Phase::Chess {
            g.chess_len
        } else {
            g.checkers_len
        };
        g.phase_left = secs;
        g.phase_total = secs;
    }
}

/// Досчитывает часы фазы в переборе и, если они дотикали, назначает смену
/// фаз до хода соперника — ровно как в игре, где таймер истекает в его ход.
///
/// Темп — `TIME_PLY_SECS` за полуход; в игре с компьютером часы стоят, пока
/// думает компьютер (`hold`), поэтому его полуходы время не тратят. В шашках
/// смена ждёт решающей ситуации (`twilight_should_wait`): если короля можно
/// съесть, переворот откладывается на ход — иначе поиск «отнял» бы у
/// ходящего уже готовое взятие короля.
fn tick_clock(g: &mut Game, clock: Clock) {
    if !g.twilight_on() || g.twilight_by_moves || g.is_over() {
        return;
    }
    if clock.hold && g.turn == clock.root {
        return;
    }
    g.phase_left -= TIME_PLY_SECS;
    if g.phase_left > 0.0 {
        return;
    }
    g.phase_left = 0.0;
    if g.phase == Phase::Checkers && g.king_capture_available() {
        return;
    }
    g.move_twilight_pending = true;
}

/// Оценка, развёрнутая к ходящей стороне: белым плюс, чёрным минус.
fn eval_for_turn(g: &Game, traps: bool) -> f32 {
    let white = eval_white_in(g, traps);
    if g.turn == Side::White {
        white
    } else {
        -white
    }
}

/// Статическая оценка с точки зрения белых — как в игре (камни считаются,
/// если включены). Тесты оценки зовут её напрямую; в игре оценка идёт через
/// `eval_white_in(g, ctx.stones)`.
#[cfg(test)]
fn eval_white(g: &Game) -> f32 {
    eval_white_in(g, true)
}

/// Статическая оценка позиции с точки зрения белых.
///
/// Считаются две «валюты» сразу: шахматный материал и шашечный. Смешивание
/// весов зависит от фазы, потому что фигуры вот-вот поменяют природу:
/// в шахматах шашечный вес — добавка (0.45), в шашках наоборот.
///
/// Отдельно оценивается король в шашках: он не «ноль материала», а главная
/// фигура. Его цена — 18, плюс штраф за каждого, кто может его съесть;
/// прикрытие своими фигурами на диагоналях лишь уменьшает этот штраф,
/// но не даёт бонуса, когда угроз нет. Плюс бонус за свободные поля отхода.
/// Короли вплотную в гибриде — преимущество ходящей стороны: при перевороте
/// она забирает чужого короля.
///
/// В шахматной фазе король неуязвим, но смена фаз сделает его обычной
/// шашкой. Поэтому перед переворотом добавляется риск: чем ближе смена,
/// тем дороже стоять королём в центре чужой половины. Близость считается
/// и по ходам, и по остатку часов фазы (см. `king_risk_weight`).
fn eval_white_in(g: &Game, traps: bool) -> f32 {
    // Ценность каждой стороны считается отдельно в её собственных
    // координатах (для чёрных ряд переворачивается), а итог — разность.
    // Так зеркало (переворот доски + обмен цветов) меняет местами два
    // одинаково вычисленных слагаемых и даёт ровно противоположное число,
    // без зависимости от порядка суммирования по рядам доски.
    eval_side(g, Side::White, traps) - eval_side(g, Side::Black, traps)
}

/// Ценность позиции для одной стороны в её собственных координатах:
/// ряд 0 — её тыл, ряд 7 — поле превращения. Положительное число — польза
/// этой стороне; `eval_white_in` вычитает ценность чёрных из ценности белых.
fn eval_side(g: &Game, side: Side, traps: bool) -> f32 {
    let mut chess = 0.0f32;
    let mut checkers = 0.0f32;
    for own_r in 0..8usize {
        let r = if side == Side::White { own_r } else { 7 - own_r };
        for f in 0..8usize {
            let Some(p) = g.board[r][f] else { continue };
            if p.side != side {
                continue;
            }
            chess += chess_value(p.kind);
            checkers += if p.is_damka() { 3.2 } else { 1.0 };
            if g.phase == Phase::Checkers && p.kind == Kind::King {
                // Король в шашках — главная фигура, а не «ноль материала».
                checkers += 18.0;
            }
            if !p.is_damka() {
                let adv = own_r as f32 / 7.0;
                checkers += 0.35 * adv;
            }
        }
    }
    let mut score = match g.phase {
        Phase::Chess => chess + checkers * 0.45,
        Phase::Checkers => checkers * 1.6 + chess * 0.35,
    };
    if g.phase == Phase::Checkers {
        // Король под боем — почти проигрыш, поэтому каждую фигуру, которая
        // может его взять, считаем отдельно; перекрытые поля за королём —
        // это реальная защита от прыжка.
        if let Some(k) = g.king_sq(side) {
            let threats = king_capturers(&g.board, k, side.other(), g.capture_forward_only);
            let cover = blocked_landings(&g.board, k, side);
            // Прикрытие только уменьшает штраф за реальные угрозы.
            // Без угроз бонуса за фигуры у короля быть не должно:
            // иначе три своих шашки рядом с королём «дороже» ферзя,
            // и ИИ готов отдать ферзя, лишь бы поднять cover.
            let pen = (26.0 * threats as f32 - 7.0 * cover as f32).max(0.0);
            score -= pen;
            // Свобода короля: без пары полей отхода он легко запирается.
            if threats == 0 {
                let freedom = king_steps(&g.board, k);
                score += 1.2 * freedom as f32;
            }
        }
        // Короли вплотную: в шашках это законно, но при перевороте
        // в шахматы позиция невозможна — тот, чей ход, забирает чужого
        // короля (см. `Game::flip_phase`). Поэтому такое положение
        // выгодно ходящей стороне; оставлять его сопернику — проигрыш.
        if g.twilight_on() && g.turn == side && kings_adjacent(g) {
            score += 10.0;
        }
    }
    // Шахматная фаза: король неуязвим, но смена фаз вот-вот сделает его
    // обычной шашкой. Чем ближе переворот, тем дороже стоять королём
    // в центре чужой половины.
    let risk = if g.phase == Phase::Chess {
        king_risk_weight(g)
    } else {
        0.0
    };
    if risk > 0.0 {
        if let Some(k) = g.king_sq(side) {
            let mut pen = 0.0f32;
            if checker_attacked(&g.board, k, side.other(), g.capture_forward_only) {
                pen += 12.0;
            }
            let own_back = if side == Side::White { k.1 } else { 7 - k.1 };
            pen += 1.5 * own_back as f32;
            score -= pen * risk;
        }
    }
    // «Ловушки»: угрозы и мины. В шашечной фазе фигура под реальной
    // угрозой, если у соперника есть камень в руке и он может прямо сейчас
    // замкнуть на её клетке мину: свободный угол не в толпе и с открытым
    // проходом (`completing_vertex_with_reach`). В шахматной фазе камни спят:
    // считается только уже собранная мина под фигурой — при перевороте она
    // сработает. `traps == false` — в переборе камней ещё нет (см.
    // `stones_in_search`): угрозы не считаем, чтобы не «думать о камнях»
    // раньше времени. Считаем только свои фигуры: штраф за угрозу — этой
    // стороне (в eval_white_in её ценность вычитается из ценности белых).
    // Невидимые ловушки соперника (`go_unseen`) в оценке не участвуют: ИИ
    // не знает, где мины игрока, и не штрафует себя за «угрозы» от них.
    if traps && g.traps_enabled() && !g.go_unseen[crate::traps::side_idx(side.other())] {
        let risk = if g.phase == Phase::Chess {
            king_risk_weight(g)
        } else {
            0.0
        };
        // Открытые проходы сторон — один раз на оценку, а не на каждую фигуру.
        let reach = if g.phase == Phase::Checkers {
            (
                crate::traps::passage_mask(&g.board, Side::White),
                crate::traps::passage_mask(&g.board, Side::Black),
            )
        } else {
            (0, 0)
        };
        for own_r in 0..8usize {
            let r = if side == Side::White { own_r } else { 7 - own_r };
            for f in 0..8usize {
                let Some(p) = g.board[r][f] else { continue };
                if p.side != side {
                    continue;
                }
                // Король вне ловушек в режиме «для всех»; недвинутая фигура
                // на старте миной не ловится, пока не сойдёт с начальной клетки.
                if (p.kind == Kind::King && g.mine_mode == crate::game::MineMode::All)
                    || g.is_fresh(side, (f, r))
                {
                    continue;
                }
                let enemy = side.other();
                // Цена попадания под мину по режиму: «антидамка» и «задержание»
                // не снимают фигуру, а разжаловывают/задерживают — потеря меньше.
                let ev = match g.mine_mode {
                    crate::game::MineMode::All => trap_value(&p),
                    crate::game::MineMode::AntiDamka => {
                        if p.kind == Kind::King {
                            3.0
                        } else if p.is_damka() {
                            1.2
                        } else {
                            trap_value(&p)
                        }
                    }
                    crate::game::MineMode::Detain => {
                        if p.kind == Kind::King {
                            1.5
                        } else {
                            0.6
                        }
                    }
                };
                if g.phase == Phase::Checkers {
                    // Угроза фигуре: у врага есть камень в руке, и он реально
                    // может замкнуть мину на этой клетке следующим ходом.
                    let reach_enemy = if enemy == Side::White { reach.0 } else { reach.1 };
                    if g.go_pool[crate::traps::side_idx(enemy)] > 0
                        && crate::traps::completing_vertex_with_reach(
                            &g.board,
                            &g.go_stones,
                            enemy,
                            (f, r),
                            reach_enemy,
                        )
                        .is_some()
                    {
                        score -= 0.55 * ev;
                    }
                } else if risk > 0.0
                    && !crate::game::mines_masked(&g.go_stones, g.go_unseen, enemy, (f, r)).is_empty()
                {
                    // Собранная мина под фигурой в шахматах спит до переворота.
                    score -= 1.6 * ev * risk;
                }
            }
        }
    }
    score
}

/// Ценность фигуры для оценки ловушек: король вне ловушек (0), дамка
/// дороже, у пешки/шашки — минимум.
fn trap_value(p: &crate::game::Piece) -> f32 {
    let base = chess_value(p.kind);
    (if base > 0.0 { base } else { 1.0 }) + if p.is_damka() { 3.0 } else { 0.0 }
}

/// Насколько близка смена фаз для шахматной фазы: 0 — далеко, 1 — вот-вот.
///
/// По ходам — по счётчику `full_moves_to_switch`. По времени — по остатку
/// часов фазы: в игре с компьютером они тикают в ход человека (пока думает
/// компьютер — стоят), поэтому ходов до смены примерно столько, сколько
/// секунд осталось, делённых на темп одного хода. Оценка грубая, но лучше,
/// чем считать, что смены не будет вовсе.
fn king_risk_weight(g: &Game) -> f32 {
    if !g.twilight_by_moves {
        let turns = g.phase_left / TIME_PLY_SECS;
        return if turns <= 1.0 {
            1.0
        } else if turns <= 2.0 {
            0.5
        } else {
            0.25
        };
    }
    match g.full_moves_to_switch() {
        0 | 1 => 1.0,
        2 => 0.5,
        _ => 0.25,
    }
}

/// Окажется ли король под боем сразу после смены фаз, если сделать этот ход.
pub(crate) fn exposes_king_after_flip(g: &Game, mv: Move) -> bool {
    if g.phase != Phase::Chess || g.is_over() {
        return false;
    }
    if g.twilight_by_moves {
        if g.full_moves_to_switch() > 1 {
            return false;
        }
    } else if g.phase_left > TIME_PLY_SECS {
        // По времени: переворот случится в ход соперника, только если часы
        // фазы дотикают за это время. Раньше — успеем увести короля.
        return false;
    }
    let mut child = g.clone();
    apply_auto(&mut child, mv);
    match child.king_sq(g.turn) {
        Some(k) => checker_attacked(
            &child.board,
            k,
            g.turn.other(),
            g.capture_forward_only,
        ),
        None => false,
    }
}

/// Сколько вражеских фигур могут съесть короля следующим ходом.
///
/// Перебираются все фигуры соперника и проверяется `can_capture_at` —
/// та же функция, что использует движок правил, поэтому оценка не может
/// разойтись с реальными правилами взятия. `forward_only` — правило «бить
/// только вперёд»: без него ИИ считал бы угрозой и запрещённый обратный удар.
fn king_capturers(b: &Board, target: Square, by: Side, forward_only: bool) -> usize {
    let mut n = 0;
    for r in 0..8 {
        for f in 0..8 {
            let Some(p) = b[r][f] else { continue };
            if p.side != by {
                continue;
            }
            if crate::game::can_capture_at(b, (f as i32, r as i32), p, target, forward_only) {
                n += 1;
            }
        }
    }
    n
}

/// Стоят ли короли вплотную (по вертикали, горизонтали или диагонали).
///
/// В шашках такая позиция законна, но при перевороте в шахматы она
/// невозможна: тот, чей ход, забирает чужого короля (см. `flip_phase`).
fn kings_adjacent(g: &Game) -> bool {
    let (Some(a), Some(b)) = (g.king_sq(Side::White), g.king_sq(Side::Black)) else {
        return false;
    };
    (a.0 as i32 - b.0 as i32).abs() <= 1 && (a.1 as i32 - b.1 as i32).abs() <= 1
}

/// Сколько полей приземления за королём уже заняты своими фигурами.
///
/// Шашка бьёт через соседнюю клетку на свободную за ней. Если за королём
/// стоят свои, прыжок невозможен — это настоящая защита, а не просто
/// «много фигур рядом».
fn blocked_landings(b: &Board, k: Square, side: Side) -> usize {
    let mut n = 0;
    for (df, dr) in DIAG {
        let f = k.0 as i32 + df;
        let r = k.1 as i32 + dr;
        if inb(f, r) {
            if let Some(p) = b[r as usize][f as usize] {
                if p.side == side {
                    n += 1;
                }
            }
        }
    }
    n
}

/// Сколько диагональных полей вокруг короля свободно — его подвижность.
///
/// Ноль означает, что король заперт: даже без немедленной угрозы он
/// не сможет уйти, когда угроза появится.
fn king_steps(b: &Board, k: Square) -> usize {
    let mut n = 0;
    for (df, dr) in DIAG {
        let f = k.0 as i32 + df;
        let r = k.1 as i32 + dr;
        if inb(f, r) && b[r as usize][f as usize].is_none() {
            n += 1;
        }
    }
    n
}

/// Шахматная стоимость фигуры в «пешках».
///
/// Король стоит 0: в шахматах его нельзя съесть, поэтому отдельная цена
/// только искажала бы оценку. В шашках его цена считается отдельно —
/// см. `eval_white`.
fn chess_value(kind: Kind) -> f32 {
    match kind {
        Kind::Pawn => 1.0,
        Kind::Knight => 3.0,
        Kind::Bishop => 3.15,
        Kind::Rook => 5.0,
        Kind::Queen => 9.0,
        Kind::King => 0.0,
    }
}

/// Четыре диагональных направления — единственные, куда ходят шашки
/// и куда бьёт король.
const DIAG: [(i32, i32); 4] = [(-1, -1), (-1, 1), (1, -1), (1, 1)];

/// Внутри ли координата доски.
fn inb(x: i32, y: i32) -> bool {
    (0..8).contains(&x) && (0..8).contains(&y)
}

/// Атакован ли король в шашечной фазе: вражеская шашка, дамка или король
/// может съесть его следующим ходом.
///
/// Вопрос ровно тот же, что у `king_capturers`, поэтому и правила должны быть
/// те же — `can_capture_at` из движка. Раньше здесь была своя копия правил
/// взятия, и она отставала: дамка (и король) могут взять короля наступлением
/// на его клетку, даже когда поля приземления за ним нет (король на краю) или
/// оно занято, а копия этого не знала.
fn checker_attacked(
    b: &Board,
    target: (usize, usize),
    by: Side,
    forward_only: bool,
) -> bool {
    king_capturers(b, target, by, forward_only) > 0
}

/// Останется ли король ходящей стороны под ударом после этого хода.
///
/// Ход проигрывается на копии доски без проверки правил — нужен только
/// результат. Особый случай: если ход съедает чужого короля, это победа,
/// и проверять свою безопасность уже незачем.
///
/// Если король сам ушёл этим ходом, проверяется его новая клетка,
/// иначе — прежняя.
fn move_leaves_king_attacked(g: &Game, mv: Move) -> bool {
    if g.phase != Phase::Checkers {
        return false;
    }
    if g.king_sq(g.turn).is_none() {
        return false;
    }
    if let Some(cap) = mv.captured {
        if let Some(victim) = g.board[cap.1][cap.0] {
            if victim.kind == Kind::King {
                // Съесть короля соперника — это победа, можно.
                return false;
            }
        }
    }
    // Ход применяется на копии: так учитываются и взятие, и превращение, и
    // «Ловушки» (камень может снять атакующего, а фигура на мине —
    // погибнуть). Раньше доска правилась вручную и знала только о взятии.
    let mut child = g.clone();
    apply_auto(&mut child, mv);
    match child.king_sq(g.turn) {
        Some(k) => checker_attacked(&child.board, k, g.turn.other(), g.capture_forward_only),
        None => false,
    }
}

/// Окажутся ли короли вплотную после этого хода в гибридных шашках.
///
/// В шашках короли могут стоять рядом по горизонтали и вертикали, но при
/// смене фаз такой ход — подарок сопернику: тот, чей ход, забирает чужого
/// короля (`flip_phase`). Поэтому ИИ не должен добровольно оставлять
/// королей вплотную, если есть ход, разводящий их.
///
/// Исключение — взятие чужого короля: это победа, а не ловушка.
/// В классических шашках (`Nature::Checkers`) переворота нет, и фильтр
/// не применяется.
fn move_leaves_kings_adjacent(g: &Game, mv: Move) -> bool {
    if g.phase != Phase::Checkers || !g.twilight_on() {
        return false;
    }
    let (Some(white_king), Some(black_king)) = (g.king_sq(Side::White), g.king_sq(Side::Black))
    else {
        return false;
    };
    // Камень не двигает фигуру: короли остаются на своих местах. Раньше
    // камень, чья точка совпадала по координатам с чужим королём (например,
    // h8), ошибочно считался ходом этого короля.
    if mv.from == mv.to {
        return kings_adjacent(g);
    }
    if let Some(cap) = mv.captured {
        if let Some(victim) = g.board[cap.1][cap.0] {
            if victim.kind == Kind::King {
                // Съесть короля соперника — победа, королей больше нет.
                return false;
            }
        }
    }
    let Some(piece) = g.board[mv.from.1][mv.from.0] else {
        return false;
    };
    // Король мог уйти или прийти этим ходом; чужой король не двигается,
    // потому что взятие короля уже обработано выше.
    let moved_king = if piece.kind == Kind::King {
        Some(mv.to)
    } else {
        None
    };
    let (w, bl) = match g.turn {
        Side::White => (moved_king.unwrap_or(white_king), black_king),
        Side::Black => (white_king, moved_king.unwrap_or(black_king)),
    };
    (w.0 as i32 - bl.0 as i32).abs() <= 1 && (w.1 as i32 - bl.1 as i32).abs() <= 1
}

/// Ключ хода в системе координат стороны, которая его делает: для белых —
/// как на доске, для чёрных — с перевёрнутым рядом. Инвариантен относительно
/// зеркала (вертикальный переворот доски + обмен цветов + смена очереди),
/// поэтому при равных приоритетах порядок ходов не зависит от того, за кого
/// идёт игра, и не ломает симметрию перебора.
fn canon_move_key(mv: Move, side: Side) -> [u8; 4] {
    if mv.from == mv.to {
        // Камень записан точкой (i,j) в 1..=7; для чёрных ряд зеркалится.
        let (f, r) = mv.from;
        let r = if side == Side::White { r } else { 8 - r };
        [1, (r * 8 + f) as u8, 0, 0]
    } else {
        let own = |sq: Square| -> u8 {
            let r = if side == Side::White { sq.1 } else { 7 - sq.1 };
            (r * 8 + sq.0) as u8
        };
        [
            0,
            own(mv.from),
            own(mv.to),
            mv.captured.map(own).unwrap_or(64),
        ]
    }
}

/// Сначала взятия пожирнее — так отсечение работает заметно лучше.
///
/// Сортировка не меняет результат перебора, но позволяет альфе подняться
/// раньше и отрезать больше веток: при глубине 5 разница в скорости
/// заметна на глаз. При равном приоритете порядок задаёт канонический ключ
/// хода (`canon_move_key`), а не порядок обхода доски: иначе зеркало позиции
/// обходило бы равные ходы наоборот, и жребий/отсечение ломали бы симметрию.
fn order(g: &Game, mut moves: Vec<Move>) -> Vec<Move> {
    // Ключ считается один раз на ход: при 40–60 ходах в шашках это заметно
    // Ключ считается один раз на ход: при 40–60 ходах в шашках это заметно
    // дешевле, чем звать `move_priority` из компаратора. Открытые проходы
    // считаем один раз на сортировку (а не на каждый камень). При равном
    // приоритете порядок задаёт канонический ключ хода (`canon_move_key`) —
    // иначе зеркало обходило бы равные ходы наоборот и жребий/отсечение
    // ломали бы симметрию.
    let (rw, rb) = if g.traps_active() {
        (
            crate::traps::passage_mask(&g.board, Side::White),
            crate::traps::passage_mask(&g.board, Side::Black),
        )
    } else {
        (0, 0)
    };
    moves.sort_by_cached_key(|m| {
        let p = move_priority(g, *m, rw, rb);
        (
            -((p * 1000.0).round() as i64),
            canon_move_key(*m, g.turn),
        )
    });
    moves
}

/// Приоритет хода для сортировки: взятие — по ценности жертвы; ход-камень —
/// по локальной выгоде (см. `stone_priority`). Полный обход доски не нужен:
/// камень влияет только на клетки, для которых он угол (их не больше четырёх).
fn move_priority(g: &Game, m: Move, rw: u64, rb: u64) -> f32 {
    if m.from != m.to {
        return m.captured.map(|sq| capture_value(g, sq)).unwrap_or(0.0);
    }
    if !g.traps_active() {
        return 0.0;
    }
    match crate::traps::vertex_of_sq(m.from) {
        Some(v) => stone_priority(g, g.turn, v, rw, rb),
        None => 0.0,
    }
}

/// Сколько лучших камней оставлять в переборе. Все осмысленные постановки
/// всё равно почти не влияют на выбор, а ветвление с ними растёт быстро:
/// десять — компромисс между широтой и временем.
const TRAPS_STONE_BRANCH: usize = 10;

/// Ходы для перебора. В «Ловушках» постановки камней отбираются по смыслу,
/// иначе 49 пустых пересечений раздувают ветвление: камень, который сразу
/// ловит фигуру, создаёт реальную угрозу (полумину) фигуре противника или
/// перекрывает реальную вражескую угрозу своей фигуре. Если осмысленных
/// камней нет — ИИ их не ставит (тихий камень ради темпа не нужен).
/// Все ходы с камнями, если они уже есть (для тестов и ручного бенча).
#[cfg(test)]
fn ai_moves(g: &Game) -> Vec<Move> {
    ai_moves_in(g, stones_in_search(g))
}

/// Ходы для перебора с учётом того, считать ли камни (`stones`).
///
/// Пока камней нет ни в руке, ни на доске, ни постановки, ни угрозы в
/// переборе не рассматриваются — «думать о камнях» начинаем, когда они
/// действительно появились (см. `stones_in_search`). Взятия и тихие ходы
/// фигур — обычные ходы, они остаются всегда.
fn ai_moves_in(g: &Game, stones: bool) -> Vec<Move> {
    let mut all = g.all_moves();
    if !stones {
        all.retain(|m| m.from != m.to);
        return all;
    }
    if !g.traps_active() || !all.iter().any(|m| m.from == m.to) {
        return all;
    }
    let me = g.turn;
    let rw = crate::traps::passage_mask(&g.board, Side::White);
    let rb = crate::traps::passage_mask(&g.board, Side::Black);
    let mut regular: Vec<Move> = Vec::new();
    let mut stones: Vec<(f32, Move)> = Vec::new();
    for mv in &all {
        if mv.from != mv.to {
            regular.push(*mv);
            continue;
        }
        let Some(v) = crate::traps::vertex_of_sq(mv.from) else {
            continue;
        };
        let pr = stone_priority(g, me, v, rw, rb);
        if pr > 0.0 {
            stones.push((pr, *mv));
        }
    }
    // Сначала самые ценные; при равенстве — по каноническому ключу,
    // чтобы отбор лучших 10 не зависел от зеркала позиции.
    stones.sort_by(|a, b| {
        b.0.partial_cmp(&a.0)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| canon_move_key(a.1, me).cmp(&canon_move_key(b.1, me)))
    });
    stones.truncate(TRAPS_STONE_BRANCH);
    regular.extend(stones.into_iter().map(|(_, m)| m));
    regular
}

/// Насколько осмыслен камень стороны `me` в точке `v` (0 — не нужен).
///
/// Смотрим только клетки, для которых `v` — угол (их не больше четырёх), и
/// только стоящие на них фигуры: камень не может повлиять на остальную доску.
/// Короли и недвинутые фигуры на старте миной не ловятся — их пропускаем.
///
/// Приоритеты (по убыванию):
/// - `30 + ценность` — сразу замыкает мину и снимает фигуру противника;
/// - `1 + 0.2 * ценность` — создаёт новую реальную полумину: после постановки
///   у стороны остаётся камень в руке (`go_pool >= 2`), а замкнуть мину есть
///   куда (`completing_vertex`); если угроза на клетке уже была, второй камень
///   на ту же клетку ничего не добавляет;
/// - `1.5` — перекрывает реальную угрозу своей фигуре: у врага есть камень в
///   руке, он мог замкнуть мину на клетке, а после нашей постановки — уже нет.
fn stone_priority(g: &Game, me: Side, v: usize, rw: u64, rb: u64) -> f32 {
    // Ловушки стороны `me` невидимы в этом представлении — ИИ не знает,
    // какие камни соперника замкнут мину, и камни этой стороны в переборе
    // не считает осмысленными (агенда соперника не «знает» своих мин).
    if g.go_unseen[crate::traps::side_idx(me)] {
        return 0.0;
    }
    let (reach_me, reach_enemy) = if me == Side::White { (rw, rb) } else { (rb, rw) };
    if !crate::traps::stone_placeable_with_reach(&g.board, &g.go_stones, v, reach_me) {
        return 0.0;
    }
    let old = g.go_stones;
    let new = crate::traps::with_stone(&old, me, v);
    let enemy = me.other();
    let enemy_ammo = g.go_pool[crate::traps::side_idx(enemy)] > 0;
    // После постановки в руке должен остаться камень: иначе угроза не реальна —
    // замкнуть мину будет нечем (а соперник может просто уйти).
    let my_ammo_after = g.go_pool[crate::traps::side_idx(me)] >= 2;
    let mut best = 0.0f32;
    for cell in crate::traps::vertex_cells(v) {
        let Some(p) = g.board[cell.1][cell.0] else {
            continue;
        };
        // Король вне ловушек в режиме «для всех»; недвинутая фигура на
        // старте миной не ловится.
        if (p.kind == Kind::King && g.mine_mode == crate::game::MineMode::All)
            || g.is_fresh(p.side, cell)
        {
            continue;
        }
        if p.side == enemy {
            if !crate::game::mines_masked(&new, g.go_unseen, me, cell).is_empty() {
                // Камень замыкает мину: в «для всех» фигура гибнет, в
                // «антидамке» — разжаловывается, в «задержании» — замирает.
                let val = match g.mine_mode {
                    crate::game::MineMode::All => capture_value(g, cell),
                    crate::game::MineMode::AntiDamka => {
                        if p.kind == Kind::King {
                            5.0
                        } else if p.is_damka() {
                            2.0
                        } else {
                            capture_value(g, cell)
                        }
                    }
                    crate::game::MineMode::Detain => 1.5,
                };
                best = best.max(30.0 + val);
            } else if my_ammo_after
                && crate::traps::completing_vertex_with_reach(&g.board, &new, me, cell, reach_me)
                    .is_some()
                && crate::traps::completing_vertex_with_reach(&g.board, &old, me, cell, reach_me)
                    .is_none()
            {
                // Новая реальная угроза: следующим камнем мина замкнётся.
                best = best.max(1.0 + 0.2 * capture_value(g, cell));
            }
        } else if !g.go_unseen[crate::traps::side_idx(enemy)]
            && enemy_ammo
            && crate::traps::completing_vertex_with_reach(
                &g.board,
                &old,
                enemy,
                cell,
                reach_enemy,
            )
            .is_some()
            && crate::traps::completing_vertex_with_reach(
                &g.board,
                &new,
                enemy,
                cell,
                reach_enemy,
            )
            .is_none()
        {
            // Перекрываем врагу реальный способ замкнуть мину на нашей фигуре.
            best = best.max(1.5);
        }
    }
    best
}

/// Ценность съеденной фигуры для сортировки ходов.
///
/// Числа не совпадают с шахматной шкалой: король в шашках несравнимо дороже
/// всего остального (50), дамка заметно дороже шашки (5 против 1).
fn capture_value(g: &Game, sq: (usize, usize)) -> f32 {
    match g.board[sq.1][sq.0] {
        Some(p) if p.kind == Kind::King => 50.0,
        Some(p) if p.is_damka() => 5.0,
        Some(_) => 1.0,
        None => 0.0,
    }
}

/// Линейный конгруэнтный генератор: состояние — само зерно.
///
/// Взят простейший вариант с константами PCG/MMIX и сдвигом вправо на 33
/// бита: младшие биты LCG плохие, а старшие распределены достаточно ровно
/// для выбора хода. Детерминированность важна: одна и та же партия при
/// одном зерне должна воспроизводиться.
fn next_rand(seed: &mut u64) -> u64 {
    *seed = seed
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    *seed >> 33
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::{Piece, Side};

    fn seed() -> u64 {
        0xDEAD_BEEF_1234_5678
    }

    #[test]
    fn ai_returns_legal_moves() {
        // Полный перебор без срока: «эксперт» (глубина 5 на старте) сюда не
        // входит — для него проверка ниже, с коротким сроком.
        for d in [Difficulty::Easy, Difficulty::Medium, Difficulty::Hard] {
            let g = Game::new(25.0);
            let mv = best_move(&g, d, &mut seed()).expect("есть ходы");
            assert!(g
                .all_moves()
                .iter()
                .any(|m| m.from == mv.from && m.to == mv.to));
        }
        let g = Game::new(25.0);
        let mv = best_move_budgeted(
            &g,
            Difficulty::Expert,
            &mut seed(),
            Duration::from_millis(300),
        )
        .expect("есть ходы");
        assert!(g
            .all_moves()
            .iter()
            .any(|m| m.from == mv.from && m.to == mv.to));
    }

    /// «Эксперт» — четвёртый уровень: на полуход глубже «сложно» и с большим
    /// сроком на ход (6 с против 2,5 с). В шашках он доигрывает до глубины 6.
    #[test]
    fn expert_is_deeper_and_more_patient() {
        assert_eq!(ALL_DIFFICULTIES.len(), 4);
        assert_eq!(
            ALL_DIFFICULTIES,
            [
                Difficulty::Easy,
                Difficulty::Medium,
                Difficulty::Hard,
                Difficulty::Expert
            ]
        );
        assert_eq!(Difficulty::Medium.depth(), 3);
        assert_eq!(Difficulty::Hard.depth(), 4);
        assert_eq!(Difficulty::Expert.depth(), 5, "шахматы: 5 полуходов");
        assert_eq!(
            time_budget(Difficulty::Expert),
            Duration::from_millis(6000)
        );
        assert!(time_budget(Difficulty::Expert) > time_budget(Difficulty::Hard));
        assert!(time_budget(Difficulty::Hard) > time_budget(Difficulty::Medium));
        assert!(time_budget(Difficulty::Medium) > time_budget(Difficulty::Easy));

        // Небольшая шашечная позиция: полный перебор эксперта доходит до 6.
        let mut g = Game::new(25.0);
        g.board = [[None; 8]; 8];
        g.phase = Phase::Checkers;
        g.turn = Side::Black;
        g.board[4][4] = Some(Piece::new(Side::Black, Kind::King)); // e5
        g.board[4][2] = Some(Piece::new(Side::White, Kind::Pawn)); // c5
        let (mv, d) = best_move_with_depth(&g, Difficulty::Expert, &mut seed());
        assert!(mv.is_some(), "ход есть");
        assert_eq!(d, 6, "шашки: 6 полуходов (глубина 5 + 1)");

        // Калибровка: в гибриде «эксперт» БЕЛЫМИ получает +2 к глубине
        // (перекос 43,8% / 85,4% в пользу чёрных; +1 дал 62,5%) — 8 полуходов
        // в шашках. Чёрными — без бонуса (проверено выше: 6).
        g.turn = Side::White;
        let (mv, d) = best_move_with_depth(&g, Difficulty::Expert, &mut seed());
        assert!(mv.is_some(), "ход есть");
        assert_eq!(d, 8, "белые в гибриде: 6 + 2 = 8 полуходов");
    }

    #[test]
    fn ai_takes_the_king() {
        let mut g = Game::new(25.0);
        g.board = [[None; 8]; 8];
        g.phase = Phase::Checkers;
        g.board[0][0] = Some(Piece::new(Side::White, Kind::King)); // a1
        g.board[4][4] = Some(Piece::new(Side::Black, Kind::King)); // e5 — под боем
        let mut damka = Piece::new(Side::White, Kind::Rook);
        damka.crowned = true;
        g.board[3][3] = Some(damka); // d4 — дамка
        g.turn = Side::White;
        let mv = best_move(&g, Difficulty::Hard, &mut seed()).unwrap();
        assert_eq!(mv.captured, Some((4, 4)), "нужно съесть короля");
    }

    /// Король бьёт чужого короля — ИИ обязан это увидеть.
    /// Раньше победа считалась поражением: после взятия короля ход
    /// не переключался, и negamax менял знак.
    #[test]
    fn ai_takes_the_king_when_not_forced() {
        let mut g = Game::new(25.0);
        g.board = [[None; 8]; 8];
        g.phase = Phase::Checkers;
        g.board[4][2] = Some(Piece::new(Side::Black, Kind::King)); // c5
        g.board[2][4] = Some(Piece::new(Side::White, Kind::King)); // e3
        g.board[6][6] = Some(Piece::new(Side::Black, Kind::Pawn)); // g7
        g.turn = Side::Black;
        let mv = best_move(&g, Difficulty::Medium, &mut seed()).expect("есть ходы");
        assert_eq!(mv.captured, Some((4, 2)), "ИИ должен съесть короля");
    }

    fn sqn(name: &str) -> Square {
        let b = name.as_bytes();
        ((b[0] - b'a') as usize, (b[1] - b'1') as usize)
    }

    /// Проигрывает партию по записанным ходам (для регрессий по логам).
    fn replay(moves: &[(Side, Phase, &str, &str)]) -> Game {
        let mut g = Game::new(20.0);
        for (side, phase, from, to) in moves {
            g.phase = *phase;
            g.turn = *side;
            let (f, t) = (sqn(from), sqn(to));
            let mv = g
                .all_moves()
                .into_iter()
                .find(|m| m.from == f && m.to == t)
                .unwrap_or_else(|| panic!("нет хода {from}->{to}"));
            apply_auto(&mut g, mv);
        }
        g
    }

    /// Регрессия по партии 11:54: чёрные сыграли f6-g5, и белая шашка
    /// цепочкой h4xf6, f6xe7 (король), f6xd8 забрала короля. Поиск не
    /// учитывал серию (ход в цепочке не переходит к сопернику), поэтому
    /// ИИ считал такой размен выгодным для себя.
    #[test]
    fn checkers_ai_does_not_let_king_be_chained() {
        use Phase::{Checkers as C, Chess as H};
        let mut g = replay(&[
            (Side::White, H, "h2", "h4"),
            (Side::Black, H, "e7", "e5"),
            (Side::White, H, "d2", "d3"),
            (Side::Black, H, "d8", "f6"),
            (Side::White, H, "b2", "b3"),
            (Side::Black, H, "e8", "e7"),
            (Side::White, H, "a2", "a4"),
        ]);
        g.phase = C;
        g.turn = Side::Black;
        let mv = best_move(&g, Difficulty::Medium, &mut seed()).expect("ходы есть");
        assert_ne!(
            (mv.from, mv.to),
            (sqn("f6"), sqn("g5")),
            "нельзя подставлять короля под цепочку"
        );
    }

    /// Регрессия по партии 11:54: d6-e5 → d4xf6 → f6xe7 (король) → f6xd8.
    #[test]
    fn checkers_ai_does_not_give_king_to_chain_second_position() {
        use Phase::{Checkers as C, Chess as H};
        let mut g = replay(&[
            (Side::White, H, "h2", "h4"),
            (Side::Black, H, "e7", "e5"),
            (Side::White, H, "b2", "b4"),
            (Side::Black, H, "e8", "e7"),
            (Side::White, H, "f2", "f3"),
            (Side::Black, H, "e5", "e4"),
            (Side::White, H, "b1", "c3"),
            (Side::Black, C, "c7", "d6"),
            (Side::White, C, "f3", "d5"),
            (Side::Black, C, "b7", "c6"),
            (Side::White, C, "d5", "b7"),
            (Side::Black, C, "a8", "c6"),
            (Side::White, C, "e2", "f3"),
            (Side::Black, H, "e7", "e8"),
            (Side::White, H, "g1", "h3"),
            (Side::Black, H, "d8", "h4"),
            (Side::White, H, "e1", "e2"),
            (Side::Black, H, "e8", "e7"),
            (Side::White, H, "d2", "d4"),
        ]);
        g.phase = C;
        g.turn = Side::Black;
        let mv = best_move(&g, Difficulty::Medium, &mut seed()).expect("ходы есть");
        assert_ne!(
            (mv.from, mv.to),
            (sqn("d6"), sqn("e5")),
            "нельзя подставлять короля под цепочку"
        );
    }

    #[test]
    fn ai_does_not_put_checkers_king_under_fire() {
        let mut g = Game::new(25.0);
        g.board = [[None; 8]; 8];
        g.phase = Phase::Checkers;
        g.board[4][4] = Some(Piece::new(Side::Black, Kind::King)); // e5
        g.board[4][2] = Some(Piece::new(Side::White, Kind::Pawn)); // c5
        g.turn = Side::Black;
        for d in ALL_DIFFICULTIES {
            let mv = best_move(&g, d, &mut seed()).expect("есть ходы");
            assert_ne!(mv.to, (3, 5), "король не идёт на d6 под бой: {d:?}");
            assert_ne!(mv.to, (3, 3), "король не идёт на d4 под бой: {d:?}");
        }
    }

    #[test]
    fn ai_plays_a_short_game() {
        let mut g = Game::new(20.0);
        let mut seed = seed();
        for _ in 0..60 {
            if g.is_over() {
                break;
            }
            g.tick(0.1);
            if g.is_locked() {
                continue;
            }
            if let Some(mv) = best_move(&g, Difficulty::Medium, &mut seed) {
                apply_auto(&mut g, mv);
                g.tick(0.0);
            } else {
                g.tick(0.01);
            }
        }
    }

    fn nm(sq: Square) -> String {
        format!("{}{}", (b'a' + sq.0 as u8) as char, sq.1 + 1)
    }

    /// Собирает гибридную позицию по списку «клетка → фигура»: `Q*` — дамка,
    /// `k*` — король-дамка; регистр задаёт сторону, как в шахматной записи.
    ///
    /// Остальные правила — по умолчанию (`Game::new`): обязательное взятие,
    /// «дамки: все», король уходит от боя, серия любая. Смена фаз — по
    /// времени, как в партии 15.12.
    fn hybrid_position(phase: Phase, turn: Side, pieces: &[(&str, &str)]) -> Game {
        let mut g = Game::new(20.0);
        g.board = [[None; 8]; 8];
        g.nature = crate::game::Nature::Hybrid;
        g.phase = phase;
        g.turn = turn;
        g.twilight_by_moves = false;
        for (name, code) in pieces {
            let b = code.as_bytes();
            let side = if b[0].is_ascii_uppercase() {
                Side::White
            } else {
                Side::Black
            };
            let kind = match b[0].to_ascii_uppercase() {
                b'P' => Kind::Pawn,
                b'N' => Kind::Knight,
                b'B' => Kind::Bishop,
                b'R' => Kind::Rook,
                b'Q' => Kind::Queen,
                b'K' => Kind::King,
                other => panic!("неизвестная фигура {:?} в {code}", other as char),
            };
            let (f, r) = sqn(name);
            let mut p = Piece::new(side, kind);
            p.crowned = code.contains('*');
            g.board[r][f] = Some(p);
        }
        g
    }

    /// Гибридная шашечная позиция для чёрных (как в партии 15.12).
    fn checkers_position(pieces: &[(&str, &str)]) -> Game {
        hybrid_position(Phase::Checkers, Side::Black, pieces)
    }

    /// Корневые оценки всех ходов так же, как их считает `best_move`
    /// (средняя сложность, полное окно): нужны, чтобы проверить не только
    /// выбранный ход, но и то, что поиск видит его последствия.
    fn root_scores(g: &Game) -> Vec<(Move, f32)> {
        let clock = Clock {
            hold: g.phase_hold,
            root: g.turn,
        };
        let depth = match g.phase {
            Phase::Checkers => Difficulty::Medium.depth() + 2,
            _ => Difficulty::Medium.depth(),
        };
        let ctx = Ctx {
            clock,
            stones: stones_in_search(g),
            deadline: None,
        };
        let mut out = Vec::new();
        let mut alpha = -INF;
        for mv in order(g, ai_moves_in(g, ctx.stones)) {
            let mut child = g.clone();
            child.trim_for_search();
            apply_auto(&mut child, mv);
            finish_after_move(&mut child, clock);
            child.trim_for_search();
            let score = if child.turn == g.turn {
                negamax(&child, depth, -INF, INF, 1, ctx).expect("полный перебор")
            } else {
                -negamax(&child, depth.saturating_sub(1), -INF, -alpha, 1, ctx)
                    .expect("полный перебор")
            };
            alpha = alpha.max(score);
            out.push((mv, score));
        }
        out
    }

    fn move_between(g: &Game, from: &str, to: &str) -> Move {
        let (f, t) = (sqn(from), sqn(to));
        g.all_moves()
            .into_iter()
            .find(|m| m.from == f && m.to == t)
            .unwrap_or_else(|| panic!("нет хода {from}-{to}"))
    }

    fn king_pair_adjacent(g: &Game) -> bool {
        match (g.king_sq(Side::White), g.king_sq(Side::Black)) {
            (Some(a), Some(b)) => {
                (a.0 as i32 - b.0 as i32).abs() <= 1 && (a.1 as i32 - b.1 as i32).abs() <= 1
            }
            _ => false,
        }
    }

    /// Прикрытие короля своими фигурами без реальных угроз не должно
    /// превращаться в бонус: раньше три шашки на диагоналях давали +21
    /// (больше ферзя), и ИИ отдавал ферзя, лишь бы поднять cover.
    #[test]
    fn checkers_cover_does_not_bonus_without_threats() {
        // Белый король d5, три своих пешки на диагоналях (c6, e6, c4):
        // cover = 3, угроз нет.
        let with_cover = checkers_position(&[
            ("d5", "K"),
            ("c6", "P"),
            ("e6", "P"),
            ("c4", "P"),
            ("h8", "k"),
        ]);
        let bare = checkers_position(&[("d5", "K"), ("h8", "k")]);
        let a = eval_white(&with_cover);
        let b = eval_white(&bare);
        // Три пешки стоят ~5.85; одиночный король получает +1.2 за каждое
        // свободное поле отхода. Разница ~3.3, а не ~24, как было бы с +21.
        assert!(
            (a - b).abs() < 5.0,
            "прикрытие без угроз не должно давать бонус: с фигурами {a:.2}, без них {b:.2}"
        );
        assert!(
            a - b > 0.0,
            "три свои пешки всё же стоят своего материала: {a:.2} против {b:.2}"
        );
        // Без исправления cover=3 давал бы +21 и разницу больше 20.
        assert!(
            a - b < 10.0,
            "разница не должна быть на уровне старого бонуса +21: {a:.2} против {b:.2}"
        );
    }

    /// Реальная угроза королю без прикрытия должна стоить около 26:
    /// чёрная шашка c6 может взять белого короля d5 прыжком на e4.
    #[test]
    fn checkers_king_threat_penalty_is_real() {
        let threatened = checkers_position(&[("d5", "K"), ("h8", "k"), ("c6", "p")]);
        // Та же позиция, но шашка стоит на a6 и короля не достаёт.
        let safe = checkers_position(&[("d5", "K"), ("h8", "k"), ("a6", "p")]);
        let t = eval_white(&threatened);
        let s = eval_white(&safe);
        assert!(
            t <= -26.0,
            "король под боем без прикрытия должен стоить 26+: {t:.2}"
        );
        assert!(
            s - t >= 26.0,
            "угроза королю должна штрафоваться не меньше чем на 26: {s:.2} против {t:.2}"
        );
    }

    /// Позиция перед 77… в партии 15.12 (после 76 b1-a2), ход чёрных.
    /// h5-d1 (и h5-e2) оставляли королей вплотную к белому королю e1:
    /// при перевороте белые забирали чёрного короля. Фильтр не должен
    /// пускать такие ходы, пока есть разводящие.
    #[test]
    fn hybrid_ai_does_not_leave_kings_adjacent_at_move_77() {
        let g = checkers_position(&[
            ("a1", "R"),
            ("c1", "B"),
            ("e1", "K"),
            ("a2", "N"),
            ("c2", "P"),
            ("e3", "P"),
            ("g3", "Q*"),
            ("d6", "Q*"),
            ("f6", "P*"),
            ("c4", "p"),
            ("h5", "k"),
        ]);
        assert!(!king_pair_adjacent(&g), "до хода короли не вплотную");
        let bad = move_between(&g, "h5", "d1");
        assert!(
            move_leaves_kings_adjacent(&g, bad),
            "h5-d1 оставляет королей вплотную"
        );
        let bad2 = move_between(&g, "h5", "e2");
        assert!(
            move_leaves_kings_adjacent(&g, bad2),
            "h5-e2 оставляет королей вплотную"
        );
        let good = move_between(&g, "h5", "f3");
        assert!(
            !move_leaves_kings_adjacent(&g, good),
            "h5-f3 разводит королей"
        );
        // В классических шашках переворота нет — фильтр не срабатывает.
        let mut classic = g.clone();
        classic.nature = crate::game::Nature::Checkers;
        assert!(
            !move_leaves_kings_adjacent(&classic, bad),
            "в классических шашках короли вплотную законны"
        );
        for sd in [seed(), 1, 2, 3] {
            let mut s = sd;
            let mv = best_move(&g, Difficulty::Medium, &mut s).expect("ходы есть");
            assert!(
                !move_leaves_kings_adjacent(&g, mv),
                "ИИ оставил королей вплотную: {}-{}",
                nm(mv.from),
                nm(mv.to)
            );
            let mut after = g.clone();
            apply_auto(&mut after, mv);
            assert!(
                !king_pair_adjacent(&after),
                "после {}-{} короли всё ещё вплотную",
                nm(mv.from),
                nm(mv.to)
            );
        }
    }

    /// Позиция после 78 c2-b3 (перед 79…) в партии 15.12: короли d1/e1
    /// вплотную, ход чёрных. ИИ обязан развести королей (лучше — взять b3),
    /// а не двигать пешку c4. Если сыграть c4-d3 и дождаться переворота,
    /// белые забирают чёрного короля — «король взят».
    #[test]
    fn hybrid_ai_separates_kings_at_move_79() {
        let g = checkers_position(&[
            ("a1", "R"),
            ("c1", "B"),
            ("e1", "K"),
            ("a2", "N"),
            ("b3", "P"),
            ("e3", "P"),
            ("g3", "Q*"),
            ("d6", "Q*"),
            ("f6", "P*"),
            ("d1", "k*"),
            ("c4", "p"),
        ]);
        assert!(king_pair_adjacent(&g), "короли d1/e1 вплотную");
        for (from, to) in [("c4", "d3"), ("c4", "b5"), ("c4", "d5"), ("d1", "e2")] {
            let mv = move_between(&g, from, to);
            assert!(
                move_leaves_kings_adjacent(&g, mv),
                "{from}-{to} оставляет королей вплотную"
            );
        }
        let take = move_between(&g, "d1", "a4");
        assert!(
            !move_leaves_kings_adjacent(&g, take),
            "взятие b3 разводит королей"
        );
        for sd in [seed(), 1, 2, 3] {
            let mut s = sd;
            let mv = best_move(&g, Difficulty::Medium, &mut s).expect("ходы есть");
            assert!(
                !move_leaves_kings_adjacent(&g, mv),
                "ИИ оставил королей вплотную: {}-{}",
                nm(mv.from),
                nm(mv.to)
            );
            assert_eq!(
                (mv.from, mv.to),
                (sqn("d1"), sqn("a4")),
                "ожидалось взятие d1-a4 (b3), получено {}-{}",
                nm(mv.from),
                nm(mv.to)
            );
        }
        // Контрольный сценарий партии: 79…c4-d3, затем переворот.
        let mut bad = g.clone();
        apply_auto(&mut bad, move_between(&g, "c4", "d3"));
        bad.trans = 1.0;
        bad.settle_twilight();
        assert!(
            matches!(bad.status, Status::Win { side: Side::White, .. }),
            "после 79…c4-d3 переворот должен отдавать победу белым: {:?}",
            bad.status
        );
    }

    /// Позиция перед 12… в партии 15.12 (после 11 e5-d6): 12…a8-b7,
    /// 12…c8-b7 и 12…e8-c6 вынуждают 13 d6xb4, 14…Qa5xc3, 15 d2xb4
    /// и теряют ферзя. Раньше ИИ считал их лучшими (4.31 против 3.66
    /// у 12…Qa5-b6) из-за +7 за каждую фигуру у короля; теперь уводит ферзя.
    #[test]
    fn hybrid_ai_saves_queen_before_move_12() {
        let g = checkers_position(&[
            ("a1", "R"),
            ("b1", "N"),
            ("c1", "B"),
            ("d1", "Q"),
            ("e1", "K"),
            ("h1", "R"),
            ("a2", "P"),
            ("b2", "P"),
            ("c2", "P"),
            ("d2", "P"),
            ("e2", "P"),
            ("f2", "P"),
            ("g2", "B"),
            ("h3", "P"),
            ("g4", "P"),
            ("d6", "N"),
            ("a8", "r"),
            ("b8", "n"),
            ("c8", "b"),
            ("e8", "k"),
            ("f8", "b"),
            ("h8", "r"),
            ("a7", "p"),
            ("b5", "p"),
            ("c5", "p"),
            ("d5", "p"),
            ("e7", "p"),
            ("f7", "p"),
            ("g7", "p"),
            ("h7", "p"),
            ("a5", "q"),
            ("f6", "n"),
        ]);
        let losing = [
            (sqn("a8"), sqn("b7")),
            (sqn("c8"), sqn("b7")),
            (sqn("e8"), sqn("c6")),
        ];
        for sd in [seed(), 1, 2, 3] {
            let mut s = sd;
            let mv = best_move(&g, Difficulty::Medium, &mut s).expect("ходы есть");
            assert!(
                !losing.contains(&(mv.from, mv.to)),
                "ход {}-{} теряет ферзя, а ИИ выбрал его",
                nm(mv.from),
                nm(mv.to)
            );
            assert_eq!(
                (mv.from, mv.to),
                (sqn("a5"), sqn("b6")),
                "ожидалось 12…Qa5-b6 (уводит ферзя), получено {}-{}",
                nm(mv.from),
                nm(mv.to)
            );
        }
    }

    /// Позиция перед 38… в партии 15.12: у чёрного короля c6 три своих
    /// на диагоналях (b7, b5, d5), угроз нет. Раньше это давало +21 и
    /// eval_white = −21.44; ИИ выбирал 38…f5-e4, теряя слона после 39 d3xf5.
    /// Теперь оценка по материалу (около нуля), а f5-e4 — не лучший ход.
    #[test]
    fn checkers_eval_at_move_38_is_material_like() {
        let g = checkers_position(&[
            ("a1", "R"),
            ("b1", "N"),
            ("c1", "B"),
            ("d1", "Q"),
            ("e1", "K"),
            ("a2", "P"),
            ("b2", "P"),
            ("c2", "P"),
            ("d3", "P"),
            ("e3", "P"),
            ("h4", "P"),
            ("b7", "r"),
            ("a6", "n"),
            ("c6", "k"),
            ("d6", "p"),
            ("f6", "n"),
            ("b5", "p"),
            ("d5", "p"),
            ("f5", "b"),
            ("h5", "p"),
            ("a7", "p"),
            ("g7", "p"),
            ("f8", "b"),
        ]);
        let v = eval_white(&g);
        assert!(
            v > -5.0,
            "прикрытие без угроз не должно давать +21: eval_white={v:.2}, ожидалось около нуля"
        );
        assert!(
            v < 5.0,
            "оценка должна быть по материалу, а не бонусом за прикрытие: {v:.2}"
        );
        for sd in [seed(), 1, 2, 3] {
            let mut s = sd;
            let mv = best_move(&g, Difficulty::Medium, &mut s).expect("ходы есть");
            assert_ne!(
                (mv.from, mv.to),
                (sqn("f5"), sqn("e4")),
                "38…f5-e4 теряет слона после 39 d3xf5"
            );
        }
    }


    /// «Бить только вперёд» учитывается в оценке угроз королю: чёрная шашка
    /// e3 может взять белого короля d4 только назад, и ИИ не должен считать
    /// это угрозой (иначе он зря боится и занижает оценку).
    #[test]
    fn forward_only_is_respected_by_king_attacks() {
        let mut g = hybrid_position(
            Phase::Checkers,
            Side::White,
            &[("d4", "K"), ("a8", "k"), ("e3", "p"), ("a1", "P")],
        );
        g.capture_forward_only = true;
        assert_eq!(
            king_capturers(&g.board, (3, 3), Side::Black, true),
            0,
            "обратный удар не считается угрозой"
        );
        assert_eq!(
            king_capturers(&g.board, (3, 3), Side::Black, false),
            1,
            "без правила угроза есть"
        );
        assert!(!checker_attacked(&g.board, (3, 3), Side::Black, true));
        assert!(checker_attacked(&g.board, (3, 3), Side::Black, false));

        // Ход в стороне от короля: с правилом король не «под ударом».
        let mv = move_between(&g, "a1", "b2");
        assert!(
            !move_leaves_king_attacked(&g, mv),
            "с «бить только вперёд» обратный удар не угрожает"
        );
        g.capture_forward_only = false;
        assert!(
            move_leaves_king_attacked(&g, mv),
            "без правила король под ударом"
        );
    }

    /// Позиция перед 53… в партии 15.12 (после 52 h3-h4): шахматы, ход
    /// чёрных, часы фазы на исходе. 53…f8-b4+ — шах, но переворот случается
    /// в ход белых: слон на b4 становится простой шашкой и теряется —
    /// 54 b2-a3, 56 a3xc5 (прыжок через b4). Раньше поиск не видел
    /// таймерного переворота и считал 53…f8-b4+ лучшим ходом.
    #[test]
    fn hybrid_ai_sees_timer_flip_before_move_53() {
        let mut g = hybrid_position(
            Phase::Chess,
            Side::Black,
            &[
                ("a1", "R"),
                ("b1", "N"),
                ("c1", "B"),
                ("d1", "Q"),
                ("e1", "K"),
                ("a2", "P"),
                ("b2", "P"),
                ("c2", "P"),
                ("e3", "P"),
                ("h4", "P"),
                ("f6", "P*"),
                ("a6", "n"),
                ("b5", "p"),
                ("b6", "p"),
                ("c6", "k"),
                ("d5", "p"),
                ("d7", "r"),
                ("f8", "b"),
            ],
        );
        // Партия 0.24.5: чипа «Пешка-дамка → ферзь» ещё не было, выбор
        // превращения был выключен, а часы фазы стоят на ходу компьютера.
        g.damka_pawn_queen = false;
        g.promotion_choice = false;
        g.phase_hold = true;
        g.auto_phase = true;
        g.auto_max = 15.0;
        g.phase_left = 2.0;
        g.phase_total = 15.0;

        let scores = root_scores(&g);
        let best = scores
            .iter()
            .map(|(_, s)| *s)
            .fold(-INF, f32::max);
        let blunder = scores
            .iter()
            .find(|(m, _)| (m.from, m.to) == (sqn("f8"), sqn("b4")))
            .expect("f8-b4 есть среди ходов");
        assert!(
            blunder.1 < best - 5.0,
            "53…f8-b4+ теряет слона после переворота: {:.2} против лучшего {:.2}",
            blunder.1,
            best
        );
        for sd in [seed(), 1, 2, 3] {
            let mut s = sd;
            let mv = best_move(&g, Difficulty::Medium, &mut s).expect("ходы есть");
            assert_ne!(
                (mv.from, mv.to),
                (sqn("f8"), sqn("b4")),
                "ИИ не должен играть 53…f8-b4+, когда часы фазы на исходе"
            );
        }
    }

    /// В режиме «по времени» перебор ведёт часы фазы: если они дотикали
    /// в ход соперника, переворот случается прямо в варианте. Часы стоят
    /// на ходу компьютера (`phase_hold`), поэтому его полуход время не тратит.
    #[test]
    fn time_mode_flips_inside_search() {
        let mut g = hybrid_position(
            Phase::Chess,
            Side::Black,
            &[("e1", "K"), ("e8", "k"), ("a1", "R"), ("h8", "r")],
        );
        g.phase_hold = true;
        let clock = Clock {
            hold: g.phase_hold,
            root: g.turn,
        };
        let mv = move_between(&g, "h8", "h7");
        // Часы на исходе: после хода чёрных часы белых дотикают — шашки.
        let mut near = g.clone();
        near.phase_left = 2.0;
        let mut child = near.clone();
        apply_auto(&mut child, mv);
        finish_after_move(&mut child, clock);
        assert_eq!(
            child.phase,
            Phase::Checkers,
            "часы дотикали — переворот в ход белых"
        );
        // Часов ещё много: фаза остаётся шахматной.
        let mut far = g.clone();
        far.phase_left = 20.0;
        let mut child = far.clone();
        apply_auto(&mut child, mv);
        finish_after_move(&mut child, clock);
        assert_eq!(child.phase, Phase::Chess, "часов ещё много — фаза та же");
        // На ходу компьютера часы стоят: в его собственный полуход тика нет.
        let mut own = g.clone();
        own.phase_left = 0.5;
        let mut child = own.clone();
        child.turn = Side::Black; // снова ход чёрных (root = чёрные, hold)
        finish_after_move(&mut child, clock);
        assert_eq!(child.phase, Phase::Chess, "в ход компьютера часы стоят");
        assert_eq!(child.phase_left, 0.5, "часы не тронуты");
    }

    /// По времени риск короля в шахматной фазе растёт по мере того, как
    /// тают часы фазы; по ходам — как раньше, по счётчику.
    #[test]
    fn time_mode_king_risk_grows_near_flip() {
        let mut g = hybrid_position(Phase::Chess, Side::Black, &[("e1", "K"), ("e8", "k")]);
        g.phase_left = 30.0;
        assert_eq!(king_risk_weight(&g), 0.25, "далеко до смены");
        g.phase_left = 6.0;
        assert_eq!(king_risk_weight(&g), 0.5, "пара ходов до смены");
        g.phase_left = 2.0;
        assert_eq!(king_risk_weight(&g), 1.0, "смена на носу");
        let mut m = g.clone();
        m.twilight_by_moves = true;
        m.set_phase_len(Phase::Chess, 1);
        assert_eq!(king_risk_weight(&m), 1.0, "по ходам — по счётчику");
    }

    /// `exposes_king_after_flip` в режиме «по времени» срабатывает только
    /// когда часы действительно дотикают в ход соперника: иначе король
    /// успеет уйти, и запрещать ход незачем.
    #[test]
    fn exposes_king_after_flip_only_when_timer_near() {
        // Белые: король e1, ладья a1; чёрные: король e8 и пешка-дамка b4.
        // В шахматах это просто чёрная пешка (шаха нет), а после переворота
        // дамка b4 бьёт короля e1 наступлением по диагонали b4-c3-d2-e1.
        let mut g = hybrid_position(
            Phase::Chess,
            Side::White,
            &[("e1", "K"), ("a1", "R"), ("e8", "k"), ("b4", "p*")],
        );
        g.phase_hold = true;
        let mv = move_between(&g, "a1", "a2");
        g.phase_left = 2.0;
        assert!(
            exposes_king_after_flip(&g, mv),
            "часы на исходе: после хода белых переворот и удар по королю"
        );
        g.phase_left = 30.0;
        assert!(
            !exposes_king_after_flip(&g, mv),
            "часов ещё много: переворота в ход чёрных не будет"
        );
    }

    /// Переворот внутри перебора превращает пешку-дамку в ферзя (чип по
    /// умолчанию включён): компьютер выбирает ферзя сам, и поиск не должен
    /// останавливаться на «ждём выбора». Раньше после `settle_twilight`
    /// в узле оставался `pending_promotion`, и поиск считал позицию листом.
    #[test]
    fn time_mode_flip_promotes_pawn_for_search() {
        let mut g = hybrid_position(
            Phase::Checkers,
            Side::Black,
            &[("e1", "K"), ("f6", "P*"), ("h5", "k"), ("c4", "p")],
        );
        g.phase_hold = true;
        g.phase_left = 2.0;
        g.promotion_choice = true;
        g.damka_pawn_queen = true;
        let clock = Clock {
            hold: g.phase_hold,
            root: g.turn,
        };
        let mv = move_between(&g, "c4", "b3");
        let mut child = g.clone();
        apply_auto(&mut child, mv);
        finish_after_move(&mut child, clock);
        assert_eq!(child.phase, Phase::Chess, "часы дотикали — шахматы");
        assert!(
            child.pending_promotion.is_none(),
            "поиск сам выбирает ферзя: ожидания выбора не остаётся"
        );
        let f6 = child.board[5][5].expect("пешка на f6");
        assert_eq!(f6.kind, Kind::Queen, "пешка-дамка стала ферзём");
    }

    // ---------- P0.3: симметрия оценки и поиска ----------

    fn same_move(a: Move, b: Move) -> bool {
        a.from == b.from && a.to == b.to && a.captured == b.captured
    }

    /// Ход в зеркальной позиции: вертикальный переворот клеток/точек камней.
    fn mirrored_move(mv: Move) -> Move {
        if mv.from == mv.to {
            let (i, j) = mv.from;
            let sq = (i, 8 - j);
            Move {
                from: sq,
                to: sq,
                captured: None,
            }
        } else {
            let fs = |sq: Square| (sq.0, 7 - sq.1);
            Move {
                from: fs(mv.from),
                to: fs(mv.to),
                captured: mv.captured.map(fs),
            }
        }
    }

    /// Набор позиций для проверки зеркальной симметрии: старт, мидгейм,
    /// шашки (с дамками и серией), сумерки по ходам и по времени, ловушки.
    fn mirror_positions() -> Vec<(&'static str, Game)> {
        let mut out = Vec::new();
        out.push(("старт", Game::new(30.0)));
        let mid = replay(&[
            (Side::White, Phase::Chess, "e2", "e4"),
            (Side::Black, Phase::Chess, "e7", "e5"),
            (Side::White, Phase::Chess, "g1", "f3"),
            (Side::Black, Phase::Chess, "b8", "c6"),
            (Side::White, Phase::Chess, "f1", "c4"),
            (Side::Black, Phase::Chess, "g8", "f6"),
            (Side::White, Phase::Chess, "d2", "d3"),
            (Side::Black, Phase::Chess, "f8", "e7"),
        ]);
        out.push(("мидгейм", mid));
        let mut ch = checkers_position(&[
            ("d5", "K"),
            ("h8", "k"),
            ("c6", "p"),
            ("e2", "P"),
            ("g1", "p"),
            ("b4", "P"),
            ("f6", "P*"),
        ]);
        ch.twilight_by_moves = true;
        ch.set_phase_len(Phase::Checkers, 4);
        ch.plies_in_phase = 5;
        out.push(("шашки у смены", ch));
        let mut tauto = hybrid_position(
            Phase::Chess,
            Side::Black,
            &[
                ("e8", "k"),
                ("e1", "K"),
                ("a2", "P"),
                ("h7", "p"),
                ("d4", "Q"),
                ("f5", "n"),
                ("c3", "B"),
                ("g6", "R"),
            ],
        );
        tauto.twilight_by_moves = false;
        tauto.auto_phase = true;
        tauto.auto_max = 20.0;
        tauto.phase_left = 2.6;
        tauto.phase_total = 12.0;
        out.push(("сумерки auto", tauto));
        let mut ttime = checkers_position(&[
            ("d5", "K"),
            ("h8", "k"),
            ("c6", "p"),
            ("e2", "P"),
        ]);
        ttime.twilight_by_moves = false;
        ttime.phase_left = 3.1;
        ttime.phase_total = 12.0;
        out.push(("сумерки по времени", ttime));
        out.push(("ловушки демо", traps_demo()));
        out.push(("ловушки тяжёлые", traps_heavy(false)));
        let mut fresh = traps_game();
        fresh.go_pool = [2, 1];
        fresh.board[2][2] = Some(Piece::new(Side::White, Kind::Pawn)); // c3
        fresh.board[3][3] = Some(Piece::new(Side::Black, Kind::Pawn)); // d4
        fresh.go_stones[0] = 1u64 << tv(2, 2);
        fresh.go_stones[1] = (1u64 << tv(3, 3)) | (1u64 << tv(4, 4));
        out.push(("ловушки камни/мины", fresh));
        out
    }

    #[test]
    fn mirror_eval_is_antisymmetric() {
        for (name, g) in mirror_positions() {
            let m = g.mirrored();
            for traps in [false, true] {
                let a = eval_white_in(&g, traps);
                let b = eval_white_in(&m, traps);
                assert!(
                    (a + b).abs() < 1e-3,
                    "{name} (traps={traps}): оценка {a} и зеркало {b} не антисимметричны"
                );
                // Оценка «со стороны ходящего» в зеркале та же: очередь тоже
                // сменилась, знак переворачивается дважды.
                let fa = eval_for_turn(&g, traps);
                let fb = eval_for_turn(&m, traps);
                assert!(
                    (fa - fb).abs() < 1e-3,
                    "{name} (traps={traps}): eval_for_turn {fa} != {fb}"
                );
            }
            // Ходы зеркальной позиции — ровно зеркала ходов исходной.
            let mut a: Vec<[u8; 4]> = g
                .all_moves()
                .iter()
                .map(|mv| canon_move_key(*mv, g.turn))
                .collect();
            let mut b: Vec<[u8; 4]> = m
                .all_moves()
                .iter()
                .map(|mv| canon_move_key(*mv, m.turn))
                .collect();
            a.sort();
            b.sort();
            assert_eq!(a, b, "{name}: набор ходов в зеркале другой");
            for mv in g.all_moves() {
                let want = mirrored_move(mv);
                assert!(
                    m.all_moves().iter().any(|x| x.from == want.from
                        && x.to == want.to
                        && x.captured == want.captured),
                    "{name}: зеркального хода {want:?} нет в зеркальной позиции"
                );
            }
        }
    }

    /// Применение зеркального хода (и немедленная смена фаз, если она
    /// отложена) обязано оставлять позиции зеркалами друг друга. Это
    /// проверяет и правила хода/взятия, и `arm_move_twilight` (счётчик
    /// `by_moves` — кто ходит после смены), и `flip_phase`, и ловушки.
    #[test]
    fn mirror_transitions_stay_mirrored() {
        fn assert_mirror(a: &Game, b: &Game, label: &str) {
            let e = a.mirrored();
            assert_eq!(b.turn, e.turn, "{label}: очередь хода");
            assert_eq!(b.phase, e.phase, "{label}: фаза");
            assert_eq!(b.status, e.status, "{label}: статус");
            for r in 0..8 {
                for f in 0..8 {
                    match (e.board[r][f], b.board[r][f]) {
                        (None, None) => {}
                        (Some(x), Some(y)) => assert!(
                            x.side == y.side
                                && x.kind == y.kind
                                && x.crowned == y.crowned,
                            "{label}: клетка ({f},{r}) — {x:?} != {y:?}"
                        ),
                        (x, y) => panic!("{label}: клетка ({f},{r}) — {x:?} != {y:?}"),
                    }
                }
            }
            assert_eq!(b.chain, e.chain, "{label}: chain");
            assert_eq!(b.selected, e.selected, "{label}: selected");
            assert_eq!(b.pending_promotion, e.pending_promotion, "{label}: превращение");
            assert_eq!(b.go_stones, e.go_stones, "{label}: go_stones");
            assert_eq!(b.go_pool, e.go_pool, "{label}: go_pool");
            assert_eq!(b.go_caught, e.go_caught, "{label}: go_caught");
            assert_eq!(b.go_spent, e.go_spent, "{label}: go_spent");
            assert_eq!(b.go_fresh, e.go_fresh, "{label}: go_fresh");
            assert_eq!(b.captured_by_white, e.captured_by_white, "{label}: счёт белых");
            assert_eq!(b.captured_by_black, e.captured_by_black, "{label}: счёт чёрных");
            assert_eq!(b.plies_in_phase, e.plies_in_phase, "{label}: plies_in_phase");
            assert_eq!(b.move_twilight_pending, e.move_twilight_pending, "{label}: pending");
            assert!(
                (b.phase_left - e.phase_left).abs() < 1e-4,
                "{label}: phase_left {} != {}",
                b.phase_left,
                e.phase_left
            );
            assert!(
                (b.phase_total - e.phase_total).abs() < 1e-4,
                "{label}: phase_total {} != {}",
                b.phase_total,
                e.phase_total
            );
        }
        for (name, g) in mirror_positions() {
            let m = g.mirrored();
            for mv in g.all_moves() {
                let mm = mirrored_move(mv);
                let mut a = g.clone();
                let mut b = m.clone();
                a.apply(mv);
                b.apply(mm);
                assert_mirror(&a, &b, &format!("{name}, ход {mv:?}"));
                a.settle_twilight();
                b.settle_twilight();
                assert_mirror(&a, &b, &format!("{name}, ход {mv:?}, сумерки"));
            }
        }
    }

    #[test]
    fn mirror_full_search_returns_mirrored_move() {
        for (name, g) in mirror_positions() {
            let m = g.mirrored();
            // Лёгкий уровень — жребий по каноническому порядку.
            for sd in [seed(), 1, 0x9E37_79B9u64] {
                let mut s1 = sd;
                let mut s2 = sd;
                let a = best_move(&g, Difficulty::Easy, &mut s1).expect("есть ходы");
                let b = best_move(&m, Difficulty::Easy, &mut s2).expect("есть ходы");
                assert!(
                    same_move(b, mirrored_move(a)),
                    "{name}, Easy, сид {sd}: {a:?} != {b:?}"
                );
            }
            // Средний уровень — полный перебор на всех позициях; достигнутая
            // глубина в зеркале та же (выбор глубины не зависит от цвета).
            for sd in [seed(), 0x9E37_79B9u64] {
                let mut s1 = sd;
                let mut s2 = sd;
                let (a, da) = best_move_with_depth(&g, Difficulty::Medium, &mut s1);
                let (b, db) = best_move_with_depth(&m, Difficulty::Medium, &mut s2);
                let a = a.expect("есть ходы");
                let b = b.expect("есть ходы");
                assert_eq!(da, db, "{name}, Medium, сид {sd}: разная глубина");
                assert!(
                    same_move(b, mirrored_move(a)),
                    "{name}, Medium, сид {sd}: {a:?} != {b:?}"
                );
            }
        }
        // Сложный уровень — на характерных позициях (без самых тяжёлых,
        // чтобы тест не дублировал тайминговые прогоны по 2.5 с).
        for (name, g) in mirror_positions() {
            if name == "ловушки тяжёлые" {
                continue;
            }
            let m = g.mirrored();
            let mut s1 = seed();
            let mut s2 = seed();
            let (a, da) = best_move_with_depth(&g, Difficulty::Hard, &mut s1);
            let (b, db) = best_move_with_depth(&m, Difficulty::Hard, &mut s2);
            let a = a.expect("есть ходы");
            let b = b.expect("есть ходы");
            assert_eq!(da, db, "{name}, Hard: разная глубина");
            assert!(
                same_move(b, mirrored_move(a)),
                "{name}, Hard: {a:?} != {b:?}"
            );
        }
    }

    #[test]
    fn mirror_budgeted_search_returns_mirrored_move() {
        let budget = std::time::Duration::from_secs(10);
        for (name, g) in mirror_positions() {
            if name == "ловушки тяжёлые" || name == "старт" || name == "мидгейм" {
                // Эти позиции дольше всего считаются; бюджетный поиск на них
                // проверяется ниже отдельно на «Среднем» с запасом.
                continue;
            }
            let m = g.mirrored();
            for diff in [Difficulty::Medium, Difficulty::Hard] {
                let mut s1 = seed();
                let mut s2 = seed();
                let (a, da) = best_move_budgeted_depth(&g, diff, &mut s1, budget);
                let (b, db) = best_move_budgeted_depth(&m, diff, &mut s2, budget);
                let a = a.expect("есть ходы");
                let b = b.expect("есть ходы");
                assert_eq!(da, db, "{name}, {diff:?}: разная достигнутая глубина");
                assert!(
                    same_move(b, mirrored_move(a)),
                    "{name}, {diff:?} (глубина {da}): {a:?} != {b:?}"
                );
            }
        }
        // Старт и мидгейм: «Средний» с большим бюджетом успевает досчитать
        // целевую глубину, поэтому ход тоже обязан совпасть с зеркалом.
        for (name, g) in [("старт", Game::new(30.0)), ("мидгейм", mirror_positions()[1].1.clone())] {
            let m = g.mirrored();
            let mut s1 = seed();
            let mut s2 = seed();
            let (a, da) = best_move_budgeted_depth(&g, Difficulty::Medium, &mut s1, budget);
            let (b, db) = best_move_budgeted_depth(&m, Difficulty::Medium, &mut s2, budget);
            let a = a.expect("есть ходы");
            let b = b.expect("есть ходы");
            assert_eq!(da, db, "{name}: разная глубина");
            assert!(
                same_move(b, mirrored_move(a)),
                "{name}: ход не зеркальный"
            );
        }
    }

    /// Служебные функции симметрии по отдельности: близость смены фаз,
    /// «короли вплотную», прикрытие/атаки короля, канонический порядок ходов
    /// ИИ (`order`, включая отбор камней в «Ловушках») и фильтр `safe`.
    #[test]
    fn mirror_helpers_and_order_are_symmetric() {
        let flip_sq = |sq: Square| -> Square { (sq.0, 7 - sq.1) };
        for (name, g) in mirror_positions() {
            let m = g.mirrored();
            assert!(
                (king_risk_weight(&g) - king_risk_weight(&m)).abs() < 1e-6,
                "{name}: king_risk_weight {} != {}",
                king_risk_weight(&g),
                king_risk_weight(&m)
            );
            assert_eq!(
                kings_adjacent(&g),
                kings_adjacent(&m),
                "{name}: kings_adjacent"
            );
            for side in [Side::White, Side::Black] {
                if let Some(k) = g.king_sq(side) {
                    let mk = flip_sq(k);
                    assert_eq!(
                        blocked_landings(&g.board, k, side),
                        blocked_landings(&m.board, mk, side.other()),
                        "{name}: blocked_landings {side:?}"
                    );
                    assert_eq!(
                        king_steps(&g.board, k),
                        king_steps(&m.board, mk),
                        "{name}: king_steps {side:?}"
                    );
                    assert_eq!(
                        king_capturers(&g.board, k, side.other(), g.capture_forward_only),
                        king_capturers(&m.board, mk, side, m.capture_forward_only),
                        "{name}: king_capturers {side:?}"
                    );
                }
            }
            // Порядок ходов ИИ в зеркале — ровно зеркала ходов: и при
            // равных приоритетах (канонический ключ), и в отборе «лучших
            // 10» камней в «Ловушках».
            let moves_a = ai_moves(&g);
            let moves_b = ai_moves(&m);
            let oa = order(&g, moves_a.clone());
            let ob = order(&m, moves_b.clone());
            assert_eq!(oa.len(), moves_a.len(), "{name}: order теряет ходы");
            assert_eq!(ob.len(), moves_b.len(), "{name}: order теряет ходы (зеркало)");
            assert_eq!(oa.len(), ob.len(), "{name}: разное число ходов ИИ");
            for (x, y) in oa.iter().zip(ob.iter()) {
                assert!(
                    same_move(*y, mirrored_move(*x)),
                    "{name}: порядок ходов не зеркальный: {x:?} vs {y:?}"
                );
            }
            // Фильтр `safe` — каждый из трёх признаков хода в зеркале тот же.
            for mv in g.all_moves() {
                let mm = mirrored_move(mv);
                assert_eq!(
                    move_leaves_king_attacked(&g, mv),
                    move_leaves_king_attacked(&m, mm),
                    "{name}: move_leaves_king_attacked {mv:?}"
                );
                assert_eq!(
                    exposes_king_after_flip(&g, mv),
                    exposes_king_after_flip(&m, mm),
                    "{name}: exposes_king_after_flip {mv:?}"
                );
                assert_eq!(
                    move_leaves_kings_adjacent(&g, mv),
                    move_leaves_kings_adjacent(&m, mm),
                    "{name}: move_leaves_kings_adjacent {mv:?}"
                );
            }
        }
    }

    /// `quiesce` и `negamax` считают оценку со стороны ходящего, поэтому в
    /// зеркале (очередь тоже сменилась) числа обязаны совпасть, а не
    /// поменять знак. Заодно проверяются листья оценки и доигрывание взятий.
    #[test]
    fn mirror_quiesce_and_negamax_scores_match() {
        let ctx = |x: &Game| Ctx {
            clock: Clock {
                hold: x.phase_hold,
                root: x.turn,
            },
            stones: stones_in_search(x),
            deadline: None,
        };
        for (name, g) in mirror_positions() {
            if name == "ловушки тяжёлые" {
                // Слишком тяжёлая позиция для полного negamax в тесте.
                continue;
            }
            let m = g.mirrored();
            for q in [0u8, 1, 2] {
                let a = quiesce(&g, -INF, INF, q, ctx(&g));
                let b = quiesce(&m, -INF, INF, q, ctx(&m));
                match (a, b) {
                    (Some(x), Some(y)) => assert!(
                        (x - y).abs() < 1e-3,
                        "{name}, quiesce q={q}: {x} != {y}"
                    ),
                    (None, None) => {}
                    _ => panic!("{name}, quiesce q={q}: {a:?} vs {b:?}"),
                }
            }
            for depth in [1u8, 2] {
                let a = negamax(&g, depth, -INF, INF, 1, ctx(&g));
                let b = negamax(&m, depth, -INF, INF, 1, ctx(&m));
                match (a, b) {
                    (Some(x), Some(y)) => assert!(
                        (x - y).abs() < 1e-3,
                        "{name}, negamax depth={depth}: {x} != {y}"
                    ),
                    (None, None) => {}
                    _ => panic!("{name}, negamax depth={depth}: {a:?} vs {b:?}"),
                }
            }
        }
    }

    /// Счётчик смены по ходам (`by_moves`): в зеркале он тот же, а после
    /// хода, который назначает смену, оба движка показывают паузу и после
    /// неё в шахматы ходит зеркальная сторона.
    #[test]
    fn mirror_by_moves_counter_and_who_moves_after_flip() {
        let mut g = checkers_position(&[
            ("d5", "K"),
            ("h8", "k"),
            ("c6", "p"),
            ("e2", "P"),
            ("g1", "p"),
            ("b4", "P"),
        ]);
        g.twilight_by_moves = true;
        g.set_phase_len(Phase::Checkers, 4); // 4 полных хода = 7 полуходов (начинающий — на ход больше)
        g.plies_in_phase = 6; // остался один полуход до смены
        g.turn = Side::White;
        assert_eq!(g.full_moves_to_switch(), 1, "до смены один полный ход");
        let m = g.mirrored();
        assert_eq!(
            m.full_moves_to_switch(),
            1,
            "счётчик by_moves в зеркале тот же"
        );
        assert_eq!(m.plies_in_phase, g.plies_in_phase);
        let mut saw_flip = 0;
        for mv in g.all_moves() {
            let mm = mirrored_move(mv);
            let mut a = g.clone();
            let mut b = m.clone();
            a.apply(mv);
            b.apply(mm);
            assert_eq!(
                a.move_twilight_pending, b.move_twilight_pending,
                "пауза сумерек после {mv:?} разная"
            );
            assert_eq!(
                a.plies_in_phase, b.plies_in_phase,
                "счётчик полуходов после {mv:?} разный"
            );
            let was_phase = a.phase;
            a.settle_twilight();
            b.settle_twilight();
            // После паузы (или сразу, если её не было) позиции — зеркала:
            // очередь, фаза и счётчики переворота совпадают.
            assert_eq!(b.turn, a.turn.other(), "кто ходит после {mv:?}");
            assert_eq!(b.phase, a.phase, "фаза после {mv:?}");
            assert_eq!(
                b.move_twilight_pending, a.move_twilight_pending,
                "pending после паузы {mv:?}"
            );
            assert_eq!(b.plies_in_phase, a.plies_in_phase, "полуходы {mv:?}");
            if was_phase == Phase::Checkers && a.phase == Phase::Chess {
                saw_flip += 1;
            }
        }
        assert!(saw_flip > 0, "ни один ход не назначил смену фаз");
    }

    /// «Легко» больше не жребий без расчёта: мелкий поиск (глубина 2 в
    /// шахматах) видит мат в один ход, а жребий идёт только среди ходов, что
    /// не хуже лучшего на `EASY_MARGIN`. Мат в один ход выбирается всегда.
    #[test]
    fn easy_finds_mate_in_one() {
        // Белые: Kf6, Qg6; чёрные: Kh8. Qg7# — мат: h7 и g8 под боем ферзя,
        // взять ферзя на g7 король не может (его защищает король f6).
        let g = hybrid_position(
            Phase::Chess,
            Side::White,
            &[("f6", "K"), ("g6", "Q"), ("h8", "k")],
        );
        for sd in [1u64, 2, 0x9E37_79B9, 0xDEAD_BEEF] {
            let mut s = sd;
            let mv = best_move(&g, Difficulty::Easy, &mut s).expect("есть ходы");
            assert_eq!(
                (mv.from, mv.to),
                ((6, 5), (6, 6)),
                "сид {sd}: Easy должен поставить мат Qg7#; ход {mv:?}"
            );
        }
    }

}

    // ---------- «Ловушки» (прототип) ----------

    /// Заготовка для тестов ловушек: шашечная фаза «Сумерек» с ловушками,
    /// короли по углам, ход белых, бой не обязателен.
    #[cfg(test)]
    fn traps_game() -> Game {
        let mut g = Game::new(25.0);
        g.nature = crate::game::Nature::Hybrid;
        g.phase = Phase::Checkers;
        g.twilight_by_moves = true;
        g.set_phase_len(Phase::Chess, 8);
        g.set_phase_len(Phase::Checkers, 8);
        g.mandatory_capture = false;
        g.go_traps = true;
        g.board = [[None; 8]; 8];
        g.board[0][0] = Some(crate::game::Piece::new(Side::White, Kind::King)); // a1
        g.board[7][0] = Some(crate::game::Piece::new(Side::Black, Kind::King)); // a8
        g.turn = Side::White;
        g
    }

    #[cfg(test)]
    fn tv(i: usize, j: usize) -> usize {
        crate::traps::vertex(i, j).expect("точка внутри сетки")
    }

    /// Позиция демо `--demo go`: белые камни на углах d5 и f6 (угрозы чёрным
    /// пешке d5 и коню f6), чёрные — мина на e4 и камень на углу c7 (угроза
    /// белой шашке c7), у белых 3 камня в руке, у чёрных 2. Ход белых,
    /// шашечная фаза, смена фаз по ходам (6 шахматных, 4 шашечных).
    #[cfg(test)]
    fn traps_demo() -> Game {
        let mut g = traps_game();
        g.set_phase_len(Phase::Chess, 6);
        g.set_phase_len(Phase::Checkers, 4);
        g.board = [[None; 8]; 8];
        g.board[0][0] = Some(crate::game::Piece::new(Side::White, Kind::King)); // a1
        g.board[7][7] = Some(crate::game::Piece::new(Side::Black, Kind::King)); // h8
        g.board[2][2] = Some(crate::game::Piece::new(Side::White, Kind::Pawn)); // c3
        g.board[6][2] = Some(crate::game::Piece::new(Side::White, Kind::Pawn)); // c7
        g.board[4][3] = Some(crate::game::Piece::new(Side::Black, Kind::Pawn)); // d5
        g.board[5][5] = Some(crate::game::Piece::new(Side::Black, Kind::Knight)); // f6
        g.go_stones[0] = (1u64 << tv(3, 4)) | (1u64 << tv(6, 6));
        g.go_stones[1] = (1u64 << tv(4, 3)) | (1u64 << tv(5, 4)) | (1u64 << tv(2, 7));
        g.go_pool = [3, 2];
        g
    }

    /// Demo-подобная позиция, где взятие камнем выигрышно. От демо: белый
    /// король b1, чёрный — a8 (короли не на одной диагонали, поэтому конь f6
    /// не пришпилен); белые пешки c3 и c7 убраны (c7 не надо спасать, а c3
    /// после ухода коня с f6 съедается чёрным королём), вместо них пешка b3 —
    /// она закрывает королю b1 диагональ на d5. У белых только камень (6,6):
    /// свободный угол (5,5) замыкает мину на коне f6 — это единственное
    /// взятие; камень (3,4) на d5 не стоит, чтобы «подождать и взять пешку»
    /// не было равноценной альтернативой. Смена фаз — по времени и далеко,
    /// чтобы переворот не влиял на поиск.
    #[cfg(test)]
    fn traps_demo_like() -> Game {
        let mut g = traps_demo();
        g.set_phase_len(Phase::Checkers, 8);
        // Смена фаз — по времени и далеко: переворот не случится внутри
        // горизонта поиска и не будет влиять на оценку ловушек.
        g.twilight_by_moves = false;
        g.phase_left = 1000.0;
        g.phase_total = 1000.0;
        g.board[0][0] = None;
        g.board[0][1] = Some(crate::game::Piece::new(Side::White, Kind::King)); // b1
        g.board[7][7] = None;
        g.board[7][0] = Some(crate::game::Piece::new(Side::Black, Kind::King)); // a8
        g.board[2][2] = None; // без пешки c3
        g.board[6][2] = None; // без пешки c7
        g.board[2][1] = Some(crate::game::Piece::new(Side::White, Kind::Pawn)); // b3
        g.go_stones[0] = 1u64 << tv(6, 6); // только камень-угол f6
        g
    }

    /// Тяжёлый мидгейм с ловушками: 16 фигур, у обеих сторон камни в руке,
    /// у белых две реальные угрозы (b5 и f6) и блок (5,4), у чёрных — мина на
    /// e4, реальная угроза белому слону f4 и два перекрытия. Здесь старый
    /// перебор с полным обходом доски для каждого из 49 камней и тормозил.
    #[cfg(test)]
    fn traps_heavy(mandatory_capture: bool) -> Game {
        let mut g = traps_game();
        g.set_phase_len(Phase::Chess, 6);
        g.set_phase_len(Phase::Checkers, 6);
        g.mandatory_capture = mandatory_capture;
        g.board = [[None; 8]; 8];
        // Белые: Kg1, пешки b3, e3, g3, c4; конь d3, ладья a4, ферзь d4, слон f4.
        g.board[0][6] = Some(crate::game::Piece::new(Side::White, Kind::King)); // g1
        g.board[2][1] = Some(crate::game::Piece::new(Side::White, Kind::Pawn)); // b3
        g.board[2][3] = Some(crate::game::Piece::new(Side::White, Kind::Knight)); // d3
        g.board[2][4] = Some(crate::game::Piece::new(Side::White, Kind::Pawn)); // e3
        g.board[2][6] = Some(crate::game::Piece::new(Side::White, Kind::Pawn)); // g3
        g.board[3][0] = Some(crate::game::Piece::new(Side::White, Kind::Rook)); // a4
        g.board[3][2] = Some(crate::game::Piece::new(Side::White, Kind::Pawn)); // c4
        g.board[3][3] = Some(crate::game::Piece::new(Side::White, Kind::Queen)); // d4
        g.board[3][5] = Some(crate::game::Piece::new(Side::White, Kind::Bishop)); // f4
        // Чёрные: Kb8, пешки b5, d5, g5; ладья h5, конь c6, слон f6.
        g.board[7][1] = Some(crate::game::Piece::new(Side::Black, Kind::King)); // b8
        g.board[4][1] = Some(crate::game::Piece::new(Side::Black, Kind::Pawn)); // b5
        g.board[4][3] = Some(crate::game::Piece::new(Side::Black, Kind::Pawn)); // d5
        g.board[4][6] = Some(crate::game::Piece::new(Side::Black, Kind::Pawn)); // g5
        g.board[4][7] = Some(crate::game::Piece::new(Side::Black, Kind::Rook)); // h5
        g.board[5][2] = Some(crate::game::Piece::new(Side::Black, Kind::Knight)); // c6
        g.board[5][5] = Some(crate::game::Piece::new(Side::Black, Kind::Bishop)); // f6
        // Белые камни: (2,4) — полумина на b5 (замкнуть (1,5)); (6,6) — на f6
        // (замкнуть (5,5)). Чёрные: (6,3) — угроза слону f4 (замкнуть (5,4));
        // (5,3)+(4,4) — мина на пустой e4; (4,4) — полумина на e5.
        g.go_stones[0] = (1u64 << tv(2, 4)) | (1u64 << tv(6, 6));
        g.go_stones[1] = (1u64 << tv(6, 3)) | (1u64 << tv(5, 3)) | (1u64 << tv(4, 4));
        g.go_pool = [3, 2];
        g
    }

    /// Оценка видит угрозу: чёрная фигура с белым камнем на углу и свободным
    /// противоположным углом (у белых есть камень) стоит для белых дороже,
    /// чем та же позиция без камня.
    #[test]
    fn eval_sees_trap_threat() {
        let mut base = traps_game();
        base.board[3][3] = Some(crate::game::Piece::new(Side::Black, Kind::Queen)); // d4
        let clean = eval_white(&base);

        let mut threatened = traps_game();
        threatened.board[3][3] = Some(crate::game::Piece::new(Side::Black, Kind::Queen)); // d4
        threatened.go_pool = [1, 0];
        threatened.go_stones[0] = 1u64 << tv(3, 3); // угол d4; противоположный (4,4) свободен
        let with_stone = eval_white(&threatened);
        assert!(
            with_stone > clean + 1.0,
            "белая угроза должна цениться: без камня {clean}, с камнем {with_stone}"
        );

        // Без камня в руке угроза нереальна — оценка не растёт.
        let mut no_ammo = traps_game();
        no_ammo.board[3][3] = Some(crate::game::Piece::new(Side::Black, Kind::Queen));
        no_ammo.go_stones[0] = 1u64 << tv(3, 3);
        assert!(
            (eval_white(&no_ammo) - clean).abs() < 0.01,
            "без камня в руке угроза ничего не значит"
        );

        // Симметрично: угроза чёрных белому ферзю — минус белым.
        let mut black_threat = traps_game();
        black_threat.board[3][3] = Some(crate::game::Piece::new(Side::White, Kind::Queen));
        black_threat.go_pool = [0, 1];
        black_threat.go_stones[1] = 1u64 << tv(3, 3);
        let mut black_clean = traps_game();
        black_clean.board[3][3] = Some(crate::game::Piece::new(Side::White, Kind::Queen));
        assert!(
            eval_white(&black_threat) < eval_white(&black_clean) - 1.0,
            "угроза чёрных белому ферзю — минус белым"
        );
    }

    /// ИИ сам замыкает мину: белый камень уже на углу d4, второй угол
    /// свободен — ход-камень на (4,4) снимает чёрного ферзя, и ИИ его находит.
    #[test]
    fn ai_closes_the_mine() {
        let mut g = traps_game();
        g.go_pool = [1, 0];
        // Белый король b1: не видит ферзя d4 по диагонали, и после взрыва
        // мины чёрный король a8 его не бьёт (короли не на одной диагонали).
        g.board[0][0] = None;
        g.board[0][1] = Some(crate::game::Piece::new(Side::White, Kind::King)); // b1
        g.board[3][3] = Some(crate::game::Piece::new(Side::Black, Kind::Queen)); // d4 — под миной
        g.go_stones[0] = 1u64 << tv(3, 3);
        let mv = best_move(&g, Difficulty::Hard, &mut 0xDEAD_BEEF_1234_5678u64).expect("есть ходы");
        assert_eq!(mv.from, mv.to, "нужен ход-камень: {mv:?}");
        assert_eq!(mv.from, (4, 4), "камень на противоположном углу d4");
        // Применяем — ферзь действительно снят.
        let mut g2 = g.clone();
        g2.apply(mv);
        assert!(g2.board[3][3].is_none(), "ферзь пойман миной");
        assert_eq!(g2.go_caught, [1, 0]);
    }

    /// ИИ не ставит бессмысленный камень (далеко от фигур) и не ведёт
    /// фигуру на мину: из безопасных ходов он выбирает безопасный.
    #[test]
    fn ai_ignores_pointless_stone_and_mine() {
        // Далеко от фигур: (1,1) не угол ни одной фигуры — в кандидатах его нет.
        let mut g = traps_game();
        g.go_pool = [1, 0];
        g.board[2][2] = Some(crate::game::Piece::new(Side::White, Kind::Pawn)); // c3
        g.board[3][3] = Some(crate::game::Piece::new(Side::Black, Kind::Pawn)); // d4
        let moves = ai_moves(&g);
        assert!(
            !moves.iter().any(|m| m.from == m.to && m.from == (1, 1)),
            "бессмысленный камень не предлагается"
        );

        // Белая шашка c3, чёрная мина на d4: тихий ход d4 — гибель на мине.
        let mut h = traps_game();
        h.board[2][2] = Some(crate::game::Piece::new(Side::White, Kind::Pawn)); // c3
        h.go_stones[1] = (1u64 << tv(3, 3)) | (1u64 << tv(4, 4)); // мина d4
        let mv = best_move(&h, Difficulty::Hard, &mut 0xDEAD_BEEF_1234_5678u64).expect("есть ходы");
        assert!(
            !(mv.from == (2, 2) && mv.to == (3, 3)),
            "ИИ не должен вести шашку на мину: {mv:?}"
        );
    }

    /// 0.26.1: «Ловушки соперника: скрыты» — ИИ не видит чужих ловушек.
    /// В демо-позиции с отравленными камнями скрытый режим даёт ровно тот же
    /// ход, что и позиция вовсе без чужих камней и мин (`clean`), а видимый
    /// режим — другой: отравленные камни он обходит (см.
    /// `ai_avoids_poisoned_traps_in_demo_position`).
    #[test]
    fn hidden_enemy_traps_make_ai_play_as_if_they_were_absent() {
        let seeds = [0xDEAD_BEEF_1234_5678u64, 0x9E37_79B9, 1, 2, 3];
        for sd in seeds {
            let visible_g = traps_demo();
            let mut s = sd;
            let visible = best_move(&visible_g, Difficulty::Hard, &mut s).expect("есть ходы");

            let mut hidden_g = traps_demo();
            hidden_g.go_unseen = [false, true]; // ловушки чёрных (соперника) невидимы
            let mut s = sd;
            let hidden = best_move(&hidden_g, Difficulty::Hard, &mut s).expect("есть ходы");

            let mut clean_g = traps_demo();
            clean_g.go_stones[1] = 0;
            clean_g.go_pool[1] = 0;
            let mut s = sd;
            let clean = best_move(&clean_g, Difficulty::Hard, &mut s).expect("есть ходы");

            // Move не выводит PartialEq — сравниваем по полям.
            let key = |m: Move| (m.from, m.to, m.captured);
            assert_eq!(
                key(hidden),
                key(clean),
                "скрытые чужие ловушки для ИИ не существуют (сид {sd})"
            );
            assert_ne!(
                key(visible),
                key(hidden),
                "видимые чужие ловушки меняют выбор ИИ (сид {sd})"
            );
        }
    }

    /// 0.26.1: при скрытых чужих ловушках ИИ по-прежнему видит и использует
    /// свои: в демо-позиции он, как и раньше, замыкает свою мину на коне f6.
    #[test]
    fn hidden_ai_still_uses_own_mines() {
        let mut g = traps_demo_like();
        g.go_unseen = [false, true]; // чужие (чёрные) ловушки скрыты
        let mv = best_move(&g, Difficulty::Hard, &mut 0xDEAD_BEEF_1234_5678u64).expect("есть ходы");
        assert_eq!(
            (mv.from, mv.to),
            ((5, 5), (5, 5)),
            "свою мину ИИ замыкает и в скрытом режиме: {mv:?}"
        );
    }

    /// 0.26.1: угроза от невидимых ловушек соперника не штрафует оценку:
    /// та же позиция с `go_unseen[чёрные]` оценивается как без угрозы.
    #[test]
    fn hidden_trap_threat_not_in_eval() {
        let mut clean = traps_game();
        clean.board[3][3] = Some(crate::game::Piece::new(Side::White, Kind::Queen)); // d4
        let mut black_threat = traps_game();
        black_threat.board[3][3] = Some(crate::game::Piece::new(Side::White, Kind::Queen));
        black_threat.go_pool = [0, 1];
        black_threat.go_stones[1] = 1u64 << tv(3, 3); // чёрный камень-угол, белый ферзь d4
        assert!(
            eval_white(&black_threat) < eval_white(&clean) - 1.0,
            "видимая угроза чёрных штрафует белых"
        );
        let mut hidden = black_threat.clone();
        hidden.go_unseen = [false, true]; // ловушки чёрных невидимы
        assert!(
            (eval_white(&hidden) - eval_white(&clean)).abs() < 0.01,
            "невидимая угроза чёрных в оценке не участвует: {} vs {}",
            eval_white(&hidden),
            eval_white(&clean)
        );
    }

    /// Точная демо-позиция `--demo go`: короли a1 и h8 на одной большой
    /// диагонали, на ней же c3 и f6 (взаимный пин). Взятия камнем здесь
    /// отравлены: после (5,5) (снят конь) чёрные бьют Kxc3-b2-xa1, после
    /// (4,5) (снята пешка d5) — Nf6-e7 со вскрытием диагонали и тем же
    /// Kxc3-b2-xa1. ИИ обязан это видеть: не брать отравленные камни и не
    /// зевать короля. Лучшие ходы белых по поиску — c7-b8/c7-d8 (пешка в
    /// дамку) и c3-b4 (пешка уходит с диагонали и наглухо пришпиливает коня
    /// f6: уйдёт — белый король возьмёт h8; оценка у них равная, поэтому
    /// жребий может выбрать любой из них). Все они держат короля a1.
    #[test]
    fn ai_avoids_poisoned_traps_in_demo_position() {
        for sd in [0xDEAD_BEEF_1234_5678u64, 0x9E37_79B9, 1, 2, 3] {
            let mut s = sd;
            let g = traps_demo();
            let mv = best_move(&g, Difficulty::Hard, &mut s).expect("есть ходы");
            assert!(
                !(mv.from == mv.to && (mv.from == (4, 5) || mv.from == (5, 5))),
                "нельзя брать отравленный камень (сид {sd}): {mv:?}"
            );
            let promotion =
                mv.from == (2, 6) && (mv.to == (1, 7) || mv.to == (3, 7));
            // c3-b4 — второй равный по оценке безопасный ход: пешка уходит
            // с диагонали a1–h8 и пришпиливает коня f6.
            let unpin = mv.from == (2, 2) && mv.to == (1, 3);
            assert!(
                promotion || unpin,
                "ожидался c7-b8/c7-d8 (дамка) или c3-b4 (пин), а не {mv:?} (сид {sd})"
            );
            assert!(
                !move_leaves_king_attacked(&g, mv),
                "ход {mv:?} оставляет короля a1 под боем"
            );
            let mut after = g.clone();
            after.apply(mv);
            if promotion {
                assert!(
                    after.board[mv.to.1][mv.to.0].map(|p| p.crowned).unwrap_or(false),
                    "пешка c7 должна стать дамкой: {mv:?}"
                );
            }
            assert!(
                after.board[0][0].is_some() && after.board[7][7].is_some(),
                "короли целы после хода {mv:?}"
            );
        }
    }

    /// Demo-подобная позиция, где взятие камнем выигрышно: белый король b1,
    /// чёрный a8, пешка b3, у белых один камень (6,6) с угрозой коню f6.
    /// ИИ обязан выбрать камень (5,5), замыкающий мину на коне f6, и сразу
    /// снять коня — а не тихий ход и не «подготовку» к пешке d5.
    #[test]
    fn ai_uses_traps_in_demo_position() {
        for diff in [Difficulty::Medium, Difficulty::Hard] {
        for sd in [0xDEAD_BEEF_1234_5678u64, 0x9E37_79B9, 1, 2, 3] {
            let mut s = sd;
            let g = traps_demo_like();
            let mv = best_move(&g, diff, &mut s).expect("есть ходы");
            assert_eq!(
                (mv.from, mv.to),
                ((5, 5), (5, 5)),
                "{diff:?}: нужен камень (5,5) на коне f6 (сид {sd}), а не {mv:?}"
            );
            let mut after = g.clone();
            after.apply(mv);
            assert!(after.board[5][5].is_none(), "конь f6 снят миной");
            assert_eq!(after.go_caught, [1, 0], "счётчик пойманных миной");
            assert!(after.board[4][3].is_some(), "пешка d5 цела — брали коня");
            assert_eq!(
                after.go_stones[0].count_ones()
                    + after.go_spent[0]
                    + after.go_pool[0] as u32,
                g.go_stones[0].count_ones() + g.go_pool[0] as u32,
                "баланс камней: доска + сожжённые + рука сохраняются"
            );
        }
        }
    }

    /// Все уровни (включая «Легко» и «Эксперт») видят отравленные камни в
    /// демо-позиции: (4,5)/(5,5) замыкают мину, которая съедает свою же
    /// фигуру. Раньше avoidance проверялся только на Hard.
    #[test]
    fn all_levels_avoid_poisoned_traps_in_demo_position() {
        for diff in [Difficulty::Easy, Difficulty::Medium, Difficulty::Hard] {
            for sd in [0xDEAD_BEEF_1234_5678u64, 0x9E37_79B9, 1] {
                let mut s = sd;
                let g = traps_demo();
                let mv = best_move(&g, diff, &mut s).expect("есть ходы");
                assert!(
                    !(mv.from == mv.to && (mv.from == (4, 5) || mv.from == (5, 5))),
                    "{diff:?}: нельзя брать отравленный камень (сид {sd}): {mv:?}"
                );
                assert!(
                    !move_leaves_king_attacked(&g, mv),
                    "{diff:?}: ход {mv:?} оставляет короля под боем (сид {sd})"
                );
            }
        }
        // «Эксперт» — один сид: полный перебор на глубине 8 долгий (~10–20 с).
        let mut s = 0xDEAD_BEEF_1234_5678u64;
        let g = traps_demo();
        let mv = best_move(&g, Difficulty::Expert, &mut s).expect("есть ходы");
        assert!(
            !(mv.from == mv.to && (mv.from == (4, 5) || mv.from == (5, 5))),
            "Expert: нельзя брать отравленный камень: {mv:?}"
        );
    }

    /// Свежая (не ходившая со старта) фигура миной не ловится: если у чёрных
    /// только король и свежая пешка a7, а у белых один камень в руке, ИИ не
    /// предлагает ни одной постановки камня — ловить некого.
    #[test]
    fn ai_does_not_target_fresh_piece() {
        let mut g = traps_game();
        g.go_pool = [1, 0];
        g.board[6][0] = Some(crate::game::Piece::new(Side::Black, Kind::Pawn)); // a7
        assert!(g.is_fresh(Side::Black, (0, 6)), "a7 — стартовая клетка чёрных");
        let moves = ai_moves(&g);
        assert!(
            !moves.iter().any(|m| m.from == m.to),
            "свежую пешку миной не взять — камни не предлагаются: {moves:?}"
        );
    }

    /// «Ловушки» не должны превращать перебор в бесконечное раздумье.
    /// Лимит — по тяжёлому мидгейму (16 фигур, камни у обеих сторон): Medium
    /// до 1 с, Hard до 2.5 с в release; в debug запас больше. Демо-позиция
    /// меряется рядом для сравнения (она гораздо легче).
    #[test]
    fn ai_thinking_time_with_traps_is_acceptable() {
        let mut cases: Vec<(String, Game, Difficulty)> = Vec::new();
        for (diff, name) in [(Difficulty::Medium, "medium"), (Difficulty::Hard, "hard")] {
            cases.push((format!("demo/{name}"), traps_demo(), diff));
            cases.push((format!("heavy/{name}"), traps_heavy(false), diff));
            cases.push((format!("heavy-forced/{name}"), traps_heavy(true), diff));
        }
        let mut results: Vec<(String, Difficulty, u128)> = Vec::new();
        for (label, g, diff) in &cases {
            let mut seed = 0x9E37_79B9u64;
            let start = web_time::Instant::now();
            let _ = best_move(g, *diff, &mut seed);
            let ms = start.elapsed().as_millis();
            println!("traps {label}: {ms} ms");
            results.push((label.clone(), *diff, ms));
        }
        for (label, diff, ms) in results {
            let limit = if cfg!(debug_assertions) {
                60000
            } else if diff == Difficulty::Medium {
                1000
            } else {
                2500
            };
            assert!(
                ms < limit,
                "traps {label} слишком долго: {ms} ms (лимит {limit})"
            );
        }
    }

    #[test]
    fn ai_thinking_time_is_acceptable() {
        for (diff, name) in [(Difficulty::Medium, "medium"), (Difficulty::Hard, "hard")] {
            let mut g = Game::new(20.0);
            g.set_phase_len(Phase::Chess, 6);
    g.set_phase_len(Phase::Checkers, 6);
            let mut seed = 0x9E37_79B9u64;
            let start = web_time::Instant::now();
            let _ = best_move(&g, diff, &mut seed);
            let ms = start.elapsed().as_millis();
            println!("{name}: {ms} ms");
            let limit = if cfg!(debug_assertions) { 9000 } else { 2500 };
            assert!(ms < limit, "{name} слишком долго: {ms} ms");
        }
    }
/// Диагностика скорости ИИ (запускать вручную, в обычный прогон не входит):
/// `cargo test --release --offline bench_ai_speed -- --ignored --nocapture`
///
/// Секции: (1) полный перебор `best_move` против бюджетного (как в игре) на
/// характерных позициях; (2) самопартия бюджетным поиском по правилам
/// пользователя (сумерки по ходам 6/4, ловушки, бой не обязателен).
#[cfg(test)]
#[test]
#[ignore]
fn bench_ai_speed() {
    use web_time::Instant;
    fn setup(traps: bool, mc: bool) -> Game {
        let mut g = Game::new(25.0);
        g.nature = crate::game::Nature::Hybrid;
        g.set_phase_len(Phase::Chess, 6);
        g.set_phase_len(Phase::Checkers, 4);
        g.mandatory_capture = mc;
        g.go_traps = traps;
        g
    }
    fn checker_start(traps: bool, mc: bool) -> Game {
        let mut g = setup(traps, mc);
        g.phase = Phase::Checkers;
        g.plies_in_phase = 0;
        g.phase_left = 25.0;
        g.phase_total = 25.0;
        g.turn = Side::White;
        g
    }
    fn random_walk(mut g: Game, plies: usize) -> Game {
        let mut seed = 0xC0FFEEu64;
        for _ in 0..plies {
            if g.is_over() {
                break;
            }
            let moves = g.all_moves();
            if moves.is_empty() {
                break;
            }
            let mv = moves[(next_rand(&mut seed) as usize) % moves.len()];
            g.apply(mv);
            if g.pending_promotion.is_some() {
                g.choose_promotion(Kind::Queen);
            }
            g.settle_twilight();
            if g.pending_promotion.is_some() {
                g.choose_promotion(Kind::Queen);
            }
        }
        g
    }
    println!("== позиции: полный перебор vs бюджетный (в игре) ==");
    for (label, g) in [
        ("шашки: старт (полная доска)", checker_start(true, false)),
        ("шашки: мидгейм, пул 2/0", random_walk(checker_start(true, false), 22)),
        ("шахматы: старт", setup(true, false)),
        ("шахматы: мидгейм, камни на доске", random_walk(checker_start(true, true), 28)),
    ] {
        for diff in [Difficulty::Medium, Difficulty::Hard] {
            let target = match (diff, g.phase) {
                (Difficulty::Medium, Phase::Checkers) => 5,
                (_, Phase::Checkers) => 5,
                _ => diff.depth(),
            };
            let mut s1 = 0x9E37_79B9u64;
            let t1 = Instant::now();
            let full = best_move(&g, diff, &mut s1);
            let full_ms = t1.elapsed().as_millis();
            let budget = time_budget(diff);
            let mut s2 = 0x9E37_79B9u64;
            let t2 = Instant::now();
            let (mv, d) = best_move_impl(&g, diff, &mut s2, Some(Instant::now() + budget));
            let ms = t2.elapsed().as_millis();
            println!(
                "  {label}: {diff:?} ходов={} камни_в_поиске={} | бюджет {} мс -> {ms} мс, глубина {d}/{target}, ход {:?} | полный: {full_ms} мс, ход {:?}",
                g.all_moves().len(),
                stones_in_search(&g),
                budget.as_millis(),
                mv.map(|m| (m.from, m.to, m.captured)),
                full.map(|m| (m.from, m.to, m.captured)),
            );
        }
    }
    for (name, diff, mc) in [
        ("Hard, бой не обязателен (как у пользователя)", Difficulty::Hard, false),
        ("Medium, бой не обязателен", Difficulty::Medium, false),
    ] {
        let mut g = setup(true, mc);
        let mut seed = 0x1234_5678_9ABC_DEF0u64;
        let mut times: Vec<(usize, Phase, u128, u8)> = Vec::new();
        for ply in 0..40 {
            if g.is_over() || g.all_moves().is_empty() {
                break;
            }
            let ph = g.phase;
            let budget = time_budget(diff);
            let t = Instant::now();
            let (mv, d) =
                best_move_impl(&g, diff, &mut seed, Some(Instant::now() + budget));
            let ms = t.elapsed().as_millis();
            times.push((ply, ph, ms, d));
            let Some(mv) = mv else { break };
            g.apply(mv);
            if g.pending_promotion.is_some() {
                g.choose_promotion(Kind::Queen);
            }
            g.settle_twilight();
            if g.pending_promotion.is_some() {
                g.choose_promotion(Kind::Queen);
            }
        }
        let total: u128 = times.iter().map(|r| r.2).sum();
        let mx = times.iter().map(|r| r.2).max().unwrap_or(0);
        let n = times.len().max(1);
        println!(
            "== самопартия {name}: plies={} total={} мс, avg={:.0} мс, max={} мс",
            times.len(),
            total,
            total as f64 / n as f64,
            mx
        );
        for (ply, ph, ms, d) in &times {
            println!("    ply={ply:2} {ph:?} {ms} мс глубина {d}");
        }
    }
}

/// «Ловушки» в переборе считаются только когда камни уже есть: пока их нет
/// ни в руке, ни на доске, ИИ не рассматривает ни постановки, ни угрозы —
/// даже если взятие в варианте дало бы камень. Как только камень в руке
/// появился (в корне), постановки и оценка угроз включаются.
#[test]
fn traps_are_not_searched_until_stones_exist() {
    use crate::game::Piece;
    // Позиция без камней: белая шашка c3, чёрная d4, ход белых.
    let mut g = traps_game();
    g.board[2][2] = Some(Piece::new(Side::White, Kind::Pawn)); // c3
    g.board[3][3] = Some(Piece::new(Side::Black, Kind::Pawn)); // d4
    assert!(!stones_in_search(&g), "камней нет — в поиске их не считаем");
    assert!(
        !ai_moves_in(&g, false).iter().any(|m| m.from == m.to),
        "без камней в руке постановок нет"
    );

    // Взятие в варианте даёт камень в руку, но пока камней не было в корне,
    // поддерево камни не рассматривает (в корне их не было).
    let cap = g
        .all_moves()
        .into_iter()
        .find(|m| m.captured == Some((3, 3)))
        .expect("взятие c3xd4");
    let mut after = g.clone();
    after.apply(cap);
    // Камни получает владелец срубленной фигуры (здесь — чёрные за пешку d4).
    assert!(after.go_pool[1] > 0, "владелец срубленной фигуры получает камень");
    assert!(
        !ai_moves_in(&after, false).iter().any(|m| m.from == m.to),
        "в поддереве без камней в корне постановки не рассматриваются"
    );
    // А если камни в поиске включены — осмысленные постановки есть:
    // у чёрных два камня и камень на углу e5, можно замкнуть мину.
    after.go_pool[1] = 2;
    after.go_stones[1] = 1u64 << tv(5, 4);
    assert!(stones_in_search(&after));
    assert!(
        ai_moves_in(&after, true).iter().any(|m| m.from == m.to),
        "с включёнными камнями постановка-поимка есть"
    );
    // А если камень в руке уже есть в корне — постановки рассматриваются.
    let with_stone = traps_demo();
    assert!(stones_in_search(&with_stone));
    assert!(
        ai_moves_in(&with_stone, true).iter().any(|m| m.from == m.to),
        "с камнем в руке постановки есть"
    );

    // Оценка: без камней в переборе угроза не считается; с камнями — считается.
    let mut base = traps_game();
    base.board[3][3] = Some(Piece::new(Side::Black, Kind::Queen)); // d4
    let mut threatened = traps_game();
    threatened.board[3][3] = Some(Piece::new(Side::Black, Kind::Queen));
    threatened.go_pool = [1, 0];
    threatened.go_stones[0] = 1u64 << tv(3, 3); // полумина на d4
    assert!(
        (eval_white_in(&threatened, false) - eval_white_in(&base, false)).abs() < 0.01,
        "без камней в переборе угроза не оценивается"
    );
    assert!(
        eval_white_in(&threatened, true) > eval_white_in(&base, true) + 1.0,
        "с камнями угроза оценивается"
    );
}

/// Бюджетный поиск (как в игре): ход возвращается не позже срока + запас,
/// ход законный, глубина хотя бы 1. Проверяем на тяжёлой шашечной позиции —
/// именно там полный перебор глубины 5 занимал секунды.
#[test]
fn budgeted_search_respects_budget_and_returns_legal_move() {
    use web_time::Instant;
    let mut g = Game::new(25.0);
    g.nature = crate::game::Nature::Hybrid;
    g.set_phase_len(Phase::Chess, 6);
    g.set_phase_len(Phase::Checkers, 4);
    g.mandatory_capture = false;
    g.go_traps = true;
    g.phase = Phase::Checkers;
    g.plies_in_phase = 0;
    g.phase_left = 25.0;
    g.phase_total = 25.0;
    g.turn = Side::White;
    for diff in [Difficulty::Medium, Difficulty::Hard] {
        let budget = time_budget(diff);
        let mut seed = 0x9E37_79B9u64;
        let t = Instant::now();
        let (mv, d) = best_move_impl(&g, diff, &mut seed, Some(Instant::now() + budget));
        let ms = t.elapsed().as_millis();
        let limit = budget.as_millis() + 600;
        assert!(
            ms <= limit,
            "{diff:?}: {ms} мс при сроке {} мс (лимит {limit})",
            budget.as_millis()
        );
        let mv = mv.expect("ход есть");
        assert!(d >= 1, "хотя бы глубина 1 должна доиграться");
        assert!(
            g.all_moves().iter().any(|m| m.from == mv.from && m.to == mv.to && m.captured == mv.captured),
            "вернулся недопустимый ход {mv:?}"
        );
    }
}

/// Бюджетный поиск видит ловушки так же, как полный: в demo-подобной позиции
/// берёт камень (5,5) с коня f6, а в точной демо-позиции не берёт отравленные
/// камни (4,5)/(5,5) — там оба взятия проигрывают.
#[test]
fn budgeted_search_sees_traps() {
    for sd in [0xDEAD_BEEF_1234_5678u64, 0x9E37_79B9, 1] {
        let mut s = sd;
        let g = traps_demo_like();
        let mv = best_move_budgeted(&g, Difficulty::Hard, &mut s, time_budget(Difficulty::Hard))
            .expect("ход есть");
        assert_eq!(
            (mv.from, mv.to),
            ((5, 5), (5, 5)),
            "бюджетный поиск должен взять коня камнем (сид {sd}), а не {mv:?}"
        );
        let mut s = sd;
        let g = traps_demo();
        let mv = best_move_budgeted(&g, Difficulty::Hard, &mut s, time_budget(Difficulty::Hard))
            .expect("ход есть");
        assert!(
            !(mv.from == mv.to && (mv.from == (4, 5) || mv.from == (5, 5))),
            "нельзя брать отравленный камень (сид {sd}): {mv:?}"
        );
        let promotion = mv.from == (2, 6) && (mv.to == (1, 7) || mv.to == (3, 7));
        let unpin = mv.from == (2, 2) && mv.to == (1, 3);
        assert!(
            promotion || unpin,
            "ожидался c7-b8/c7-d8 или c3-b4 (сид {sd}), а не {mv:?}"
        );
    }
}
