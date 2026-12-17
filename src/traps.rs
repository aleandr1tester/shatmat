//! Ловушки — экспериментальное расширение «Сумерек» (прототип).
//!
//! Идея: срубленные фигуры возвращаются в шашечной фазе маленькими камнями
//! на пересечениях доски. Два своих камня на диагонали клетки — мина:
//! фигура противника на этой клетке гибнет вместе с камнями, и ни камни,
//! ни фигура в игру не возвращаются.
//!
//! Где включено (и почему это легко откатить):
//! - только в «Сумерках» (`nature == Hybrid`) и только при `Game::go_traps`
//!   (переключатель «Ловушки» в настройках; бит 41 кода правил);
//! - камни ставятся и мины срабатывают только в шашечной фазе
//!   (`Phase::Checkers`); в шахматной фазе камни «спят»;
//! - только на внутренних 7×7 пересечениях доски: клетки у стены и в углу
//!   заминировать нельзя — их углы лежат на рамке 9×9, куда камни не ставятся;
//! - в «Сумерках», «Шахматах» и «Шашках» с выключенным флагом ни одна
//!   строка ниже не выполняется: `Game::traps_enabled()` / `traps_active()`.
//!
//! Как откатить, если режим не понравится (см. `docs/GO_TRAPS.md`):
//! 1. выключить флаг по умолчанию (или убрать переключатель) — вся логика
//!    уже завязана на `go_traps`;
//! 2. удалить `src/traps.rs` и `mod traps;` в `main.rs`;
//! 3. убрать поля `go_traps` / `go_stones` / `go_pool` / счётчики из `Game`,
//!    `Rules`, `Snapshot`, экспорт/импорт состояния, строку «Ловушки» из
//!    лога и разбора, бит 41 из `rulecode`, переключатель и отрисовку в
//!    `main.rs` — всё перечислено в `docs/GO_TRAPS.md`.
//! Старые партии и логи при этом не ломаются: без полей всё читается как
//! «выключено».
//!
//! Раскладка пересечений: внутренние 7×7 точек доски 8×8. Точка (i, j),
//! где i — файл, j — ряд от нижнего края (1..=7), лежит на пересечении
//! клеток (i-1, j-1), (i, j-1), (i-1, j), (i, j). Номер точки
//! `v = (j-1)*7 + (i-1)`; бит v — камень на этой точке.

use crate::game::{Board, Kind, Piece, Side, Square};

/// Сторона внутренней сетки пересечений: 7×7.
pub const N: usize = 7;
/// Всего точек под камни.
pub const VERTICES: usize = N * N;
/// Индекс стороны для массивов `[белые, чёрные]` (пул, камни, счётчики).
pub fn side_idx(side: Side) -> usize {
    match side {
        Side::White => 0,
        Side::Black => 1,
    }
}

/// Номер точки по координатам (файл, ряд от нижнего края), оба 1..=7.
/// Вне сетки — None: там камни не ставятся.
pub fn vertex(i: usize, j: usize) -> Option<usize> {
    if (1..=N).contains(&i) && (1..=N).contains(&j) {
        Some((j - 1) * N + (i - 1))
    } else {
        None
    }
}

/// Координаты (файл, ряд) точки — для `Move` и записи хода.
pub fn vertex_sq(v: usize) -> (usize, usize) {
    (v % N + 1, v / N + 1)
}

/// Точка по клетке доски, если координаты `Square` задают пересечение.
/// Ход-камень записывается как `Move` с `from == to`: обе координаты —
/// точка (i, j) в 1..=7.
pub fn vertex_of_sq(sq: (usize, usize)) -> Option<usize> {
    vertex(sq.0, sq.1)
}

/// Углы клетки (файл, ряд) — две диагональные пары точек:
/// `[(низ-лево, верх-право), (низ-право, верх-лево)]`.
///
/// None — клетка у стены или в углу: её углы лежат на рамке, куда камни не
/// ставятся, поэтому заминировать её нельзя. Именно поэтому прототип
/// ограничен внутренними 7×7 пересечениями и не трогает поле 8×8.
pub fn cell_pairs(f: usize, r: usize) -> Option<[[usize; 2]; 2]> {
    if !(1..=6).contains(&f) || !(1..=6).contains(&r) {
        return None;
    }
    let v = |i: usize, j: usize| (j - 1) * N + (i - 1);
    Some([[v(f, r), v(f + 1, r + 1)], [v(f + 1, r), v(f, r + 1)]])
}

/// Сколько камней даёт срубленная фигура: пешка/шашка — 1, сильная
/// (конь, слон, ладья, ферзь, дамка) — 2, король — 0 (его взятие кончает
/// партию). Коронованная фигура — дамка, то есть сильная.
///
/// Слон в перечне сильных не назван, но считается сильным, как конь.
pub fn stone_value(p: &Piece) -> u8 {
    if p.kind == Kind::King {
        0
    } else if p.kind == Kind::Pawn && !p.crowned {
        1
    } else {
        2
    }
}

/// Все камни на доске одной маской: `[белые, чёрные]`.
pub fn occupied(stones: &[u64; 2]) -> u64 {
    stones[0] | stones[1]
}

/// Чей камень стоит на точке.
pub fn stone_owner(stones: &[u64; 2], v: usize) -> Option<Side> {
    let bit = 1u64 << v;
    if stones[0] & bit != 0 {
        Some(Side::White)
    } else if stones[1] & bit != 0 {
        Some(Side::Black)
    } else {
        None
    }
}

/// Доска с добавленным камнем стороны `side` на точке `v`.
pub fn with_stone(stones: &[u64; 2], side: Side, v: usize) -> [u64; 2] {
    let mut out = *stones;
    out[side_idx(side)] |= 1u64 << v;
    out
}

/// Полные мины стороны `side` на клетке: все диагонали, где оба угла —
/// её камни. Пусто — мины нет. Возвращает пары точек (их и снимают).
pub fn mines_on(stones: &[u64; 2], side: Side, cell: (usize, usize)) -> Vec<[usize; 2]> {
    let Some(pairs) = cell_pairs(cell.0, cell.1) else {
        return Vec::new();
    };
    let s = stones[side_idx(side)];
    pairs
        .iter()
        .filter(|p| s & (1u64 << p[0]) != 0 && s & (1u64 << p[1]) != 0)
        .cloned()
        .collect()
}

/// Дыры (свободные противоположные углы) у полумин стороны `side` на клетке:
/// точки, куда сторона может поставить второй камень и замкнуть мину.
/// Используется ИИ для отбора осмысленных постановок.
pub fn finishing_vertices(stones: &[u64; 2], side: Side, cell: (usize, usize)) -> Vec<usize> {
    let Some(pairs) = cell_pairs(cell.0, cell.1) else {
        return Vec::new();
    };
    let s = stones[side_idx(side)];
    let occ = occupied(stones);
    let mut out = Vec::new();
    for p in pairs.iter() {
        let a = s & (1u64 << p[0]) != 0;
        let b = s & (1u64 << p[1]) != 0;
        if a && occ & (1u64 << p[1]) == 0 {
            out.push(p[1]);
        }
        if b && occ & (1u64 << p[0]) == 0 {
            out.push(p[0]);
        }
    }
    out
}

/// Клетки, которые можно заминировать (внутренние 6×6: файл и ряд 1..=6).
pub fn trappable_cells() -> impl Iterator<Item = (usize, usize)> {
    (1..=6).flat_map(|r| (1..=6).map(move |f| (f, r)))
}

/// Клетки (файл, ряд; 0-based), для которых точка `v` — угол. Их всегда
/// четыре: точка лежит на стыке четырёх клеток.
pub fn vertex_cells(v: usize) -> [(usize, usize); 4] {
    let i = v % N;
    let j = v / N;
    [(i, j), (i + 1, j), (i, j + 1), (i + 1, j + 1)]
}

/// Сколько фигур стоит в четырёх клетках вокруг точки (0..=4).
pub fn crowd_count(b: &Board, v: usize) -> u8 {
    let mut n = 0u8;
    for (f, r) in vertex_cells(v) {
        if b[r][f].is_some() {
            n += 1;
        }
    }
    n
}

/// Кэш «открытых проходов» на последнюю доску: в оценке ИИ `open_passage`
/// зовётся на каждую фигуру по многу раз для одной и той же доски, а заливка
/// от края до края — самая дорогая часть правила.
#[derive(Clone, Copy)]
struct PassageCache {
    key: [u64; 2],
    reach: [u64; 2],
    valid: bool,
}

thread_local! {
    static PASSAGE_CACHE: std::cell::RefCell<PassageCache> = const {
        std::cell::RefCell::new(PassageCache {
            key: [0, 0],
            reach: [0, 0],
            valid: false,
        })
    };
}

/// Маски занятых клеток сторон `[белые, чёрные]` (бит = ряд*8 + файл).
fn occ_masks(b: &Board) -> [u64; 2] {
    let mut m = [0u64; 2];
    for r in 0..8 {
        for f in 0..8 {
            if let Some(p) = b[r][f] {
                m[side_idx(p.side)] |= 1u64 << (r * 8 + f);
            }
        }
    }
    m
}

/// Заливка «открытого прохода»: от своего края доски по пустым клеткам и
/// своим фигурам (всё, кроме фигур соперника). Возвращает маску достижимых
/// клеток.
fn flood_passage(occ: &[u64; 2], side: Side) -> u64 {
    let passable = !occ[side_idx(side.other())];
    let home_row = match side {
        Side::White => 0u32,
        Side::Black => 7u32,
    };
    let mut reach = passable & (0xFFu64 << (home_row * 8));
    // !LEFT/!RIGHT не дают перетекать через край доски на соседний ряд.
    const LEFT: u64 = 0x0101_0101_0101_0101;
    const RIGHT: u64 = 0x8080_8080_8080_8080;
    loop {
        let next = (reach
            | ((reach & !RIGHT) << 1)
            | ((reach & !LEFT) >> 1)
            | (reach << 8)
            | (reach >> 8))
            & passable;
        if next == reach {
            break;
        }
        reach = next;
    }
    reach
}

/// Маска клеток, вокруг которых есть достижимая клетка (ширина 1 вокруг
/// залива): точка `v` доступна, если пересечение с её четырьмя клетками
/// непусто. Считается по кэшу доски.
fn passage_reach(b: &Board, side: Side) -> u64 {
    let key = occ_masks(b);
    let idx = side_idx(side);
    PASSAGE_CACHE.with(|c| {
        let mut c = c.borrow_mut();
        if !c.valid || c.key != key {
            c.key = key;
            c.reach[0] = flood_passage(&key, Side::White);
            c.reach[1] = flood_passage(&key, Side::Black);
            c.valid = true;
        }
        c.reach[idx]
    })
}

/// Маска клеток, достижимых «открытым проходом» стороны (см. `open_passage`).
/// Считается заново от доски — для мест, где маска нужна сразу на много
/// точек (генерация ходов, сортировка, оценка).
pub fn passage_mask(b: &Board, side: Side) -> u64 {
    let occ = occ_masks(b);
    flood_passage(&occ, side)
}

/// Маска четырёх клеток вокруг точки `v`.
fn adj_mask(v: usize) -> u64 {
    let i0 = v % N;
    let j0 = v / N;
    (1u64 << (j0 * 8 + i0))
        | (1u64 << (j0 * 8 + i0 + 1))
        | (1u64 << ((j0 + 1) * 8 + i0))
        | (1u64 << ((j0 + 1) * 8 + i0 + 1))
}

/// `stone_placeable`, но с заранее посчитанной маской прохода `reach`:
/// занятость, «не в толпе» и достижимость хотя бы одной клетки вокруг.
pub fn stone_placeable_with_reach(b: &Board, stones: &[u64; 2], v: usize, reach: u64) -> bool {
    if occupied(stones) & (1u64 << v) != 0 {
        return false;
    }
    if crowd_count(b, v) > 1 {
        return false;
    }
    reach & adj_mask(v) != 0
}

/// `completing_vertex` с заранее посчитанной маской прохода стороны `side`.
pub fn completing_vertex_with_reach(
    b: &Board,
    stones: &[u64; 2],
    side: Side,
    cell: Square,
    reach: u64,
) -> Option<usize> {
    finishing_vertices(stones, side, cell)
        .into_iter()
        .find(|v| stone_placeable_with_reach(b, stones, *v, reach))
}

/// «Открытый проход»: можно ли добраться до точки от своего края доски
/// (у белых — ряд 1, у чёрных — ряд 8) по пустым клеткам и клеткам со своими
/// фигурами, не пересекая фигур соперника. Достаточно, чтобы достижимой была
/// хотя бы одна из четырёх клеток вокруг точки.
///
/// Так работает «стена фигур»: сплошной ряд чужих фигур отрезает тыл — туда
/// камня не поставить; щель в стене (пустая клетка, как d7 после d7–d5)
/// открывает проход, и точки сразу за щелью становятся доступны.
pub fn open_passage(b: &Board, side: Side, v: usize) -> bool {
    passage_reach(b, side) & adj_mask(v) != 0
}

/// Можно ли поставить камень стороны `side` на точку: она свободна; вокруг
/// неё не больше одной фигуры — «не в толпе» (камень на общем углу двух фигур
/// не ставится); и к ней есть открытый проход от своего края доски — точка не
/// за стеной фигур соперника (см. `open_passage`). См. `docs/TRAPS.md`.
pub fn stone_placeable(b: &Board, stones: &[u64; 2], side: Side, v: usize) -> bool {
    if occupied(stones) & (1u64 << v) != 0 {
        return false;
    }
    if crowd_count(b, v) > 1 {
        return false;
    }
    open_passage(b, side, v)
}

/// Точка, которой сторона `side` может замкнуть мину на клетке `cell`:
/// полумина уже стоит, противоположный угол свободен, не в толпе и есть
/// открытый проход. None — замкнуть нечем.
pub fn completing_vertex(b: &Board, stones: &[u64; 2], side: Side, cell: Square) -> Option<usize> {
    finishing_vertices(stones, side, cell)
        .into_iter()
        .find(|v| stone_placeable(b, stones, side, *v))
}

/// Стартовые клетки стороны (маска по клеткам `ряд*8 + файл`): белые —
/// ряды 0–1, чёрные — ряды 6–7. Фигура, ещё не уходившая со старта, миной
/// не ловится: она должна «совершить выход из начальной позиции».
pub fn starting_mask(side: Side) -> u64 {
    match side {
        Side::White => 0x0000_0000_0000_FFFF,
        Side::Black => 0xFFFF_0000_0000_0000,
    }
}
