//! Компьютерный соперник: перебор вариантов с оценкой позиции.
//!
//! Сложность задаёт глубину поиска: легко — случайный ход, средне — 3 полухода,
//! сложно — 5 полуходов с отсечением. Перебор переходит через смену фаз.
//! Оценка учитывает и шахматную, и шашечную силу фигур, потому что через
//! несколько секунд природа фигур меняется.
//!
//! Устройство:
//! - `best_move` — точка входа: отбор безопасных ходов, затем negamax
//!   с альфа-бета-отсечением;
//! - `negamax` — сам поиск: оценка всегда со стороны того, кто ходит,
//!   поэтому знак переворачивается при смене стороны;
//! - `eval_white` — статическая оценка: материал, проход пешек, безопасность
//!   короля в шашках и риск короля перед сменой фаз;
//! - вспомогательные функции считают атаки на короля по диагоналям.
//!
//! Важная особенность правил: серия взятий не меняет сторону, поэтому
//! в negamax такой ход не уменьшает глубину и не переворачивает знак.

use crate::game::{Board, Game, Kind, Move, Phase, Side, Square, Status};

/// Уровни сложности ИИ.
///
/// Отличаются не только глубиной: «легко» вообще не считает варианты,
/// а выбирает случайный безопасный ход — так новичок видит живую игру,
/// а не мгновенный разгром.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Difficulty {
    Easy,
    Medium,
    Hard,
}

impl Difficulty {
    /// Подпись для интерфейса.
    pub fn label_ru(self) -> &'static str {
        match self {
            Difficulty::Easy => crate::i18n::tr("легко"),
            Difficulty::Medium => crate::i18n::tr("средне"),
            Difficulty::Hard => crate::i18n::tr("сложно"),
        }
    }

    /// Подпись для журнала: русская для русской локализации, английская для остальных.
    pub fn label_log(self) -> &'static str {
        match self {
            Difficulty::Easy => crate::i18n::log("легко"),
            Difficulty::Medium => crate::i18n::log("средне"),
            Difficulty::Hard => crate::i18n::log("сложно"),
        }
    }

    /// Глубина поиска в полуходах для среднего и сложного уровня.
    ///
    /// У «легко» глубина 0: до negamax дело не доходит, ход и так случайный.
    fn depth(self) -> u8 {
        match self {
            // Глубина в шахматной фазе; в шашках к ней добавляется два
            // полухода (см. `best_move`): ветвление там меньше, а серии
            // взятий длиннее — именно на них раньше терялся король.
            Difficulty::Easy => 1,
            Difficulty::Medium => 3,
            Difficulty::Hard => 4,
        }
    }
}

/// Все уровни в порядке показа — для переключателя в настройках.
pub const ALL_DIFFICULTIES: [Difficulty; 3] = [
    Difficulty::Easy,
    Difficulty::Medium,
    Difficulty::Hard,
];

/// Оценка мата: заведомо больше любой материальной оценки.
///
/// Из неё вычитается номер полухода (`ply`), чтобы мат в один ход ценился
/// выше мата в три: иначе поиск мог бы отложить победу «на потом».
const MATE: f32 = 100_000.0;
/// Граница «бесконечности» для начальных значений оценки и альфы.
const INF: f32 = 1_000_000.0;

/// Лучший ход для стороны, которая сейчас ходит.
///
/// Порядок работы:
/// 1. Отбрасываются ходы, после которых свой король в шашках остаётся
///    под боем, и ходы, подставляющие короля под удар сразу после смены
///    фаз. Если безопасных нет — берутся все: лучше плохой ход, чем отказ.
/// 2. «Легко» — случайный безопасный ход, без перебора.
/// 3. Иначе — negamax с альфа-бета-отсечением. В шашках глубина на один
///    полуход больше: ветвление там меньше, а серии взятий длиннее.
///
/// Одинаковые по оценке ходы иногда заменяются (шанс 1 из 3): иначе ИИ
/// играл бы одну и ту же партию от одного и того же сида без вариативности.
pub fn best_move(g: &Game, difficulty: Difficulty, seed: &mut u64) -> Option<Move> {
    let all_moves = g.all_moves();
    if all_moves.is_empty() {
        return None;
    }
    // В шашках король — король: не разрешаем ИИ добровольно ставить его
    // под удар, если есть хотя бы один безопасный ход.
    let safe: Vec<Move> = all_moves
        .iter()
        .copied()
        .filter(|mv| !move_leaves_king_attacked(g, *mv))
        .filter(|mv| !exposes_king_after_flip(g, *mv))
        .collect();
    let moves = if safe.is_empty() { all_moves } else { safe };
    if difficulty == Difficulty::Easy && moves.len() > 1 {
        let i = (next_rand(seed) as usize) % moves.len();
        return Some(moves[i]);
    }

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
    let mut best = moves[0];
    let mut best_score = -INF;
    let mut alpha = -INF;
    for mv in order(g, moves) {
        let mut child = g.clone();
        child.trim_for_search();
        apply_auto(&mut child, mv);
        child.settle_twilight();
        child.trim_for_search();
        // Серия взятий: ход остался у того же игрока. Знак не переворачиваем,
        // иначе цепочка соперника выглядит как наш выигрыш.
        let score = if child.turn == g.turn {
            negamax(&child, depth, -INF, INF, 1)
        } else {
            -negamax(&child, depth.saturating_sub(1), -INF, -alpha, 1)
        };
        if score > best_score + 0.001 {
            best_score = score;
            best = mv;
            alpha = alpha.max(score);
        } else if (score - best_score).abs() <= 0.001 && next_rand(seed) % 3 == 0 {
            best = mv;
        }
    }
    Some(best)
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
fn negamax(g: &Game, depth: u8, mut alpha: f32, beta: f32, ply: u8) -> f32 {
    match &g.status {
        Status::Win { side, .. } => {
            return if *side == g.turn {
                MATE - ply as f32
            } else {
                -MATE + ply as f32
            };
        }
        // Ничья одинаково ничейна для обеих сторон.
        Status::Draw { .. } => return 0.0,
        _ => {}
    }
    if depth == 0 {
        // Продление на взятиях: обрывать поиск ровно в момент, когда фигуры
        // можно бить, — значит «не видеть» серию. Особенно больно это в шашках,
        // где цепочка доходит до короля. Доигрываем только взятия, не больше
        // трёх полуходов, чтобы время оставалось разумным.
        return quiesce(g, alpha, beta, 3);
    }
    let moves = g.all_moves();
    if moves.is_empty() {
        return eval_for_turn(g);
    }

    let mut best = -INF;
    for mv in order(g, moves) {
        let mut child = g.clone();
        child.trim_for_search();
        apply_auto(&mut child, mv);
        // Смена фаз доигрывается внутри перебора: предсказуемый переворот
        // должен просчитываться, а не заставать врасплох.
        child.settle_twilight();
        // Серия взятий идёт без смены стороны: глубина не тратится,
        // знак не меняется.
        let score = if child.turn == g.turn {
            negamax(&child, depth, alpha, beta, ply + 1)
        } else {
            -negamax(&child, depth - 1, -beta, -alpha, ply + 1)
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
    best
}

/// Доигрывает серию взятий за горизонтом поиска.
///
/// Это «тихий» поиск: рассматриваются только ходы со взятием, поэтому
/// ветвление маленькое. Оценка берётся и по текущей позиции — если бить
/// невыгодно, лучше просто остановиться. Сторона, продолжающая цепочку
/// (серия не передаёт ход), сохраняет глубину `q`.
fn quiesce(g: &Game, mut alpha: f32, beta: f32, q: u8) -> f32 {
    let stand = match &g.status {
        Status::Win { side, .. } => {
            return if *side == g.turn { MATE } else { -MATE };
        }
        Status::Draw { .. } => return 0.0,
        _ => eval_for_turn(g),
    };
    if q == 0 {
        return stand;
    }
    let captures: Vec<Move> = g
        .all_moves()
        .into_iter()
        .filter(|mv| mv.captured.is_some())
        .collect();
    if captures.is_empty() {
        return stand;
    }
    let mut best = stand;
    for mv in order(g, captures) {
        let mut child = g.clone();
        child.trim_for_search();
        apply_auto(&mut child, mv);
        child.settle_twilight();
        let score = if child.turn == g.turn {
            quiesce(&child, alpha, beta, q)
        } else {
            -quiesce(&child, -beta, -alpha, q - 1)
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
    best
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

/// Оценка, развёрнутая к ходящей стороне: белым плюс, чёрным минус.
fn eval_for_turn(g: &Game) -> f32 {
    let white = eval_white(g);
    if g.turn == Side::White {
        white
    } else {
        -white
    }
}

/// Статическая оценка позиции с точки зрения белых.
///
/// Считаются две «валюты» сразу: шахматный материал и шашечный. Смешивание
/// весов зависит от фазы, потому что фигуры вот-вот поменяют природу:
/// в шахматах шашечный вес — добавка (0.45), в шашках наоборот.
///
/// Отдельно оценивается король в шашках: он не «ноль материала», а главная
/// фигура. Его цена — 18, плюс штраф за каждого, кто может его съесть,
/// плюс бонус за перекрытые поля приземления (реальная защита от прыжка)
/// и за свободные поля отхода.
///
/// В шахматной фазе король неуязвим, но смена фаз сделает его обычной
/// шашкой. Поэтому перед переворотом добавляется риск: чем ближе смена,
/// тем дороже стоять королём в центре чужой половины.
fn eval_white(g: &Game) -> f32 {
    let mut chess = 0.0;
    let mut checkers = 0.0;
    for (r, row) in g.board.iter().enumerate() {
        for cell in row.iter() {
            let Some(p) = cell else { continue };
            let s = if p.side == Side::White { 1.0 } else { -1.0 };
            chess += s * chess_value(p.kind);
            checkers += s * if p.is_damka() { 3.2 } else { 1.0 };
            if g.phase == Phase::Checkers && p.kind == Kind::King {
                // Король в шашках — главная фигура, а не «ноль материала».
                checkers += s * 18.0;
            }
            if !p.is_damka() {
                let adv = if p.side == Side::White {
                    r as f32
                } else {
                    (7 - r) as f32
                } / 7.0;
                checkers += s * 0.35 * adv;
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
        for side in [Side::White, Side::Black] {
            if let Some(k) = g.king_sq(side) {
                let threats = king_capturers(&g.board, k, side.other());
                let cover = blocked_landings(&g.board, k, side);
                let pen = 26.0 * threats as f32 - 7.0 * cover as f32;
                score += if side == Side::White { -pen } else { pen };
                // Свобода короля: без пары полей отхода он легко запирается.
                if threats == 0 {
                    let freedom = king_steps(&g.board, k);
                    let bonus = 1.2 * freedom as f32;
                    score += if side == Side::White { bonus } else { -bonus };
                }
            }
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
        for side in [Side::White, Side::Black] {
            if let Some(k) = g.king_sq(side) {
                let mut pen = 0.0;
                if checker_attacked(&g.board, k, side.other()) {
                    pen += 12.0;
                }
                let back = if side == Side::White { 0.0 } else { 7.0 };
                pen += 1.5 * (k.1 as f32 - back).abs();
                score += if side == Side::White { -pen } else { pen } * risk;
            }
        }
    }
    score
}

/// Насколько близка смена фаз для шахматной фазы: 0 — далеко, 1 — вот-вот.
///
/// Возвращает 0, если смена идёт по времени: предсказать момент нельзя,
/// и штрафовать короля за неизвестность было бы нечестно по отношению
/// к оценке.
fn king_risk_weight(g: &Game) -> f32 {
    if !g.twilight_by_moves {
        return 0.0;
    }
    match g.full_moves_to_switch() {
        0 | 1 => 1.0,
        2 => 0.5,
        _ => 0.25,
    }
}

/// Окажется ли король под боем сразу после смены фаз, если сделать этот ход.
pub(crate) fn exposes_king_after_flip(g: &Game, mv: Move) -> bool {
    if g.phase != Phase::Chess || g.twilight_by_moves && g.full_moves_to_switch() > 1 {
        return false;
    }
    let mut child = g.clone();
    apply_auto(&mut child, mv);
    match child.king_sq(g.turn) {
        Some(k) => checker_attacked(&child.board, k, g.turn.other()),
        None => false,
    }
}

/// Сколько вражеских фигур могут съесть короля следующим ходом.
///
/// Перебираются все фигуры соперника и проверяется `can_capture_at` —
/// та же функция, что использует движок правил, поэтому оценка не может
/// разойтись с реальными правилами взятия.
fn king_capturers(b: &Board, target: Square, by: Side) -> usize {
    let mut n = 0;
    for r in 0..8 {
        for f in 0..8 {
            let Some(p) = b[r][f] else { continue };
            if p.side != by {
                continue;
            }
            if crate::game::can_capture_at(b, (f as i32, r as i32), p, target) {
                n += 1;
            }
        }
    }
    n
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

/// Атакован ли король в шашечной фазе: вражеская шашка или дамка
/// может съесть его следующим ходом.
///
/// Дамка проверяется полётом по диагонали: идём до первой фигуры, и если
/// это цель, смотрим, свободна ли клетка за ней. Обычная шашка — только
/// соседняя диагональ и свободное поле за целью. Именно из-за этой разницы
/// король опасен тем больше, чем больше дамок у соперника.
fn checker_attacked(b: &Board, target: (usize, usize), by: Side) -> bool {
    for r in 0..8 {
        for f in 0..8 {
            let Some(p) = b[r][f] else { continue };
            if p.side != by {
                continue;
            }
            let (xf, yr) = (f as i32, r as i32);
            if p.is_damka() {
                for (dx, dy) in DIAG {
                    let (mut x, mut y) = (xf + dx, yr + dy);
                    while inb(x, y) {
                        if let Some(_) = b[y as usize][x as usize] {
                            if (x as usize, y as usize) == target {
                                let (lx, ly) = (x + dx, y + dy);
                                if inb(lx, ly) && b[ly as usize][lx as usize].is_none() {
                                    return true;
                                }
                            }
                            break;
                        }
                        x += dx;
                        y += dy;
                    }
                }
            } else {
                for (dx, dy) in DIAG {
                    let (tx, ty) = (xf + dx, yr + dy);
                    if (tx as usize, ty as usize) != target {
                        continue;
                    }
                    let (lx, ly) = (tx + dx, ty + dy);
                    if inb(lx, ly) && b[ly as usize][lx as usize].is_none() {
                        return true;
                    }
                }
            }
        }
    }
    false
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
    let Some(king) = g.king_sq(g.turn) else {
        return false;
    };
    if let Some(cap) = mv.captured {
        if let Some(victim) = g.board[cap.1][cap.0] {
            if victim.kind == Kind::King {
                // Съесть короля соперника — это победа, можно.
                return false;
            }
        }
    }
    let mut b = g.board;
    let Some(piece) = b[mv.from.1][mv.from.0].take() else {
        return false;
    };
    if let Some(cap) = mv.captured {
        b[cap.1][cap.0] = None;
    }
    b[mv.to.1][mv.to.0] = Some(piece);
    let king_after = if mv.from == king { mv.to } else { king };
    checker_attacked(&b, king_after, g.turn.other())
}

/// Сначала взятия пожирнее — так отсечение работает заметно лучше.
///
/// Сортировка не меняет результат перебора, но позволяет альфе подняться
/// раньше и отрезать больше веток: при глубине 5 разница в скорости
/// заметна на глаз.
fn order(g: &Game, mut moves: Vec<Move>) -> Vec<Move> {
    moves.sort_by(|a, b| {
        let va = a
            .captured
            .map(|sq| capture_value(g, sq))
            .unwrap_or(0.0);
        let vb = b
            .captured
            .map(|sq| capture_value(g, sq))
            .unwrap_or(0.0);
        vb.partial_cmp(&va).unwrap_or(std::cmp::Ordering::Equal)
    });
    moves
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
        for d in ALL_DIFFICULTIES {
            let g = Game::new(25.0);
            let mv = best_move(&g, d, &mut seed()).expect("есть ходы");
            assert!(g
                .all_moves()
                .iter()
                .any(|m| m.from == mv.from && m.to == mv.to));
        }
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
}

    #[test]
    fn ai_thinking_time_is_acceptable() {
        for (diff, name) in [(Difficulty::Medium, "medium"), (Difficulty::Hard, "hard")] {
            let mut g = Game::new(20.0);
            g.set_phase_len(Phase::Chess, 6);
    g.set_phase_len(Phase::Checkers, 6);
            let mut seed = 0x9E37_79B9u64;
            let start = std::time::Instant::now();
            let _ = best_move(&g, diff, &mut seed);
            let ms = start.elapsed().as_millis();
            println!("{name}: {ms} ms");
            let limit = if cfg!(debug_assertions) { 9000 } else { 2500 };
            assert!(ms < limit, "{name} слишком долго: {ms} ms");
        }
    }
