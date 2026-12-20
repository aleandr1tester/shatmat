//! «Сумерки» — правила гибрида шахмат и шашек.
//!
//! Партия идёт на доске 8×8. Раз в N секунд начинается «сумеречный переход»,
//! после которого все фигуры меняют природу: шахматные фигуры начинают ходить
//! по правилам шашек и наоборот. Ходы в момент перехода замирают.
//!
//! Модель данных:
//! - доска — `[[Option<Piece>; 8]; 8]`, индексы `[ряд][файл]`, ряд 0 — низ,
//!   белые идут вверх (`Side::forward`), поэтому `sq_name` печатает `a1` для (0, 0);
//! - `Phase` задаёт, по каким правилам сейчас ходят фигуры: шахматным
//!   или шашечным. Одна и та же `Kind` в шашках означает шашку, дамку
//!   или короля — различает флаг `crowned` и `Kind::King`;
//! - `Status` описывает состояние партии: идёт, шах, победа, ничья;
//! - `snapshots` хранит позицию после каждого полухода — по ним работает
//!   листание разбора, поэтому снимок делается всегда, даже в ИИ-партии.
//!
//! Два режима смены фаз: по времени (`phase_left` тикает в `tick`)
//! и по ходам (`twilight_by_moves`, считаются `plies_in_phase`). Смена
//! не мгновенная: сначала набегает пауза `MOVE_TWILIGHT_PAUSE`, затем
//! анимация перехода `TRANS_SECS`, и только потом `flip_phase` меняет правила.
//!
//! Все настройки правил (обязательное взятие, коронация, максимальная
//! цепочка, уход короля) — поля `Game`, а не глобальные константы: их
//! можно менять в партии и передавать кодом правил в сетевой игре.

use crate::traps;

// Длительности в секундах. Границы подобраны так, чтобы фаза успевала
// начаться и закончиться по правилам, но не растягивала партию: 5 секунд —
// минимум, за который реально сделать ход, 60 — максимум, дальше игра
// превращается в ожидание.
pub const TRANS_SECS: f32 = 1.7;
pub const MOVE_ANIM_SECS: f32 = 0.50;
/// «Камни → контур зоны»: сколько секунд камни пары медленно тают, а контур
/// клетки проявляется после постановки, замкнувшей мину.
pub const ZONE_MORPH_SECS: f32 = 1.20;
pub const MIN_PHASE: f32 = 5.0;
pub const MAX_PHASE: f32 = 60.0;
pub const MIN_AUTO_SECS: f32 = 20.0;
/// Время на один ход в режиме «сумерки по ходам».
pub const MIN_MOVE_SECS: f32 = 10.0;
pub const MAX_MOVE_SECS: f32 = 180.0;
pub const DEFAULT_MOVE_SECS: f32 = 60.0;
/// Пауза после хода перед появлением сумерек в режиме «по ходам»:
/// игрок успевает увидеть результат хода.
pub const MOVE_TWILIGHT_PAUSE: f32 = 2.0;
/// Сколько секунд сумерки могут ждать решающую ситуацию за один раз:
/// две отложки по паузе хода — и фаза меняется принудительно.
pub const TWILIGHT_HOLD_MAX: f32 = 4.0;

/// Ничья в мёртвом эндшпиле, если столько полуходов подряд сыграно
/// без единого взятия: одинокого короля с одной фигурой не добить.
pub const NO_CAPTURE_DRAW_PLIES: usize = 20;

/// Сторона: белые идут вверх по доске, чёрные — вниз.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Side {
    White,
    Black,
}

impl Side {
    pub fn other(self) -> Side {
        match self {
            Side::White => Side::Black,
            Side::Black => Side::White,
        }
    }

    /// Направление движения пешек и простых шашек по рангам (0 — низ доски).
    pub fn forward(self) -> i32 {
        match self {
            Side::White => 1,
            Side::Black => -1,
        }
    }

    pub fn name_ru(self) -> &'static str {
        match self {
            Side::White => crate::i18n::tr("Белые"),
            Side::Black => crate::i18n::tr("Чёрные"),
        }
    }

    pub fn gen_ru(self) -> &'static str {
        match self {
            Side::White => crate::i18n::tr("белых"),
            Side::Black => crate::i18n::tr("чёрных"),
        }
    }

    /// Имя стороны для журнала: ru для русской локализации, en для остальных.
    pub fn name_log(self) -> &'static str {
        match self {
            Side::White => crate::i18n::log("Белые"),
            Side::Black => crate::i18n::log("Чёрные"),
        }
    }

    pub fn name_log_lower(self) -> &'static str {
        match self {
            Side::White => crate::i18n::log("белые"),
            Side::Black => crate::i18n::log("чёрные"),
        }
    }
}

/// Тип фигуры. Один набор на обе фазы: в шашках `Pawn` — шашка,
/// `Rook`/`Knight`/`Bishop` с флагом `crowned` — дамка, `King` — король.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Pawn,
    Knight,
    Bishop,
    Rook,
    Queen,
    King,
}

impl Kind {
    pub fn letter(self) -> &'static str {
        match self {
            Kind::Pawn => "П",
            Kind::Knight => "К",
            Kind::Bishop => "С",
            Kind::Rook => "Л",
            Kind::Queen => "Ф",
            Kind::King => "Кр",
        }
    }

    /// Буква фигуры для журнала: русская для русской локализации,
    /// латинская для всех остальных.
    pub fn letter_log(self) -> &'static str {
        if crate::i18n::log_lang() == crate::i18n::Lang::Ru {
            return self.letter();
        }
        match self {
            Kind::Pawn => "P",
            Kind::Knight => "N",
            Kind::Bishop => "B",
            Kind::Rook => "R",
            Kind::Queen => "Q",
            Kind::King => "K",
        }
    }

    pub fn material(self) -> i32 {
        match self {
            Kind::Pawn => 1,
            Kind::Knight | Kind::Bishop => 3,
            Kind::Rook => 5,
            Kind::Queen => 9,
            Kind::King => 0,
        }
    }
}

/// Фигура на доске.
///
/// `side` и `kind` описывают, кто это и какая это фигура в шахматном смысле.
/// `crowned` — отдельный флаг шашечной фазы: после перехода на последний ряд
/// фигура становится дамкой, но её `kind` сохраняется, чтобы при обратном
/// переходе в шахматы вернуться к прежней роли.
#[derive(Clone, Copy, Debug)]
pub struct Piece {
    pub side: Side,
    pub kind: Kind,
    /// Пешка/конь, дошедшие до последнего ряда в шашечной фазе, становятся дамкой.
    pub crowned: bool,
    /// Король, потерявший дамку (мягкая мина «антидамка»): в шашках ходит и
    /// бьёт как простая шашка. В шахматах на него не влияет.
    pub bounded: bool,
    /// Фигура задержана миной-ловушкой: не может ходить до смены фаз
    /// (шашки → шахматы). При переходе в шахматы снимается.
    pub held: bool,
}

impl Piece {
    pub fn new(side: Side, kind: Kind) -> Self {
        Piece {
            side,
            kind,
            crowned: false,
            bounded: false,
            held: false,
        }
    }

    pub fn is_damka(&self) -> bool {
        self.crowned
    }

    /// «Летает» по диагонали, как дамка: дамка — да; король — пока не
    /// разжалован миной; простая шашка и разжалованный король — нет.
    pub fn flies(&self) -> bool {
        if self.kind == Kind::King {
            !self.bounded
        } else {
            self.crowned
        }
    }
}

/// Что мина делает с попавшейся фигурой — циклер «Мина» в настройках.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum MineMode {
    /// «Для всех»: любая фигура, кроме короля, гибнет вместе с камнями
    /// (король вне ловушек). Зона после срабатывания деактивируется.
    #[default]
    All,
    /// «Антидамка»: простая шашка гибнет; дамка становится простой шашкой;
    /// король теряет дамку и ходит как обычная шашка. Зона деактивируется.
    AntiDamka,
    /// «Задержание»: камни остаются (зона не расходуется); вражеская фигура
    /// замирает на заминированной клетке до смены фаз. Ловит всякого, кто
    /// попадёт на зону, всю шашечную фазу.
    Detain,
}

impl MineMode {
    pub fn as_u8(self) -> u8 {
        match self {
            MineMode::All => 0,
            MineMode::AntiDamka => 1,
            MineMode::Detain => 2,
        }
    }

    pub fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(MineMode::All),
            1 => Some(MineMode::AntiDamka),
            2 => Some(MineMode::Detain),
            _ => None,
        }
    }

    /// Следующий режим циклера: для всех → антидамка → задержание → …
    pub fn next(self) -> Self {
        match self {
            MineMode::All => MineMode::AntiDamka,
            MineMode::AntiDamka => MineMode::Detain,
            MineMode::Detain => MineMode::All,
        }
    }

    /// Строка для журнала/настроек (стабильный ключ settings.cfg).
    pub fn key(self) -> &'static str {
        match self {
            MineMode::All => "all",
            MineMode::AntiDamka => "anti",
            MineMode::Detain => "detain",
        }
    }
}

/// Что мина сделала с одной фигурой (см. `Game::apply_mine_hit`).
#[derive(Clone, Copy, PartialEq, Eq)]
enum MineHit {
    Killed,
    Demoted,
    Held,
}

/// Итог срабатывания мин (за ход или при смене фаз): кого сняли, кого
/// разжаловали («антидамка»), кого задержали («задержание»).
#[derive(Clone, Default)]
pub struct MineOutcome {
    pub killed: Vec<(Square, Piece)>,
    pub demoted: Vec<(Square, Piece)>,
    pub held: Vec<(Square, Piece)>,
}

impl MineOutcome {
    pub fn is_empty(&self) -> bool {
        self.killed.is_empty() && self.demoted.is_empty() && self.held.is_empty()
    }

    /// Сколько фигур поймано минами (снято + разжаловано + задержано).
    pub fn caught(&self) -> usize {
        self.killed.len() + self.demoted.len() + self.held.len()
    }
}

/// Зафиксированная природа партии.
///
/// «Гибрид» — обычные сумерки: природа меняется по правилам смены фаз.
/// «Только шахматы» и «Только шашки» фиксируют одну игру: таймер фаз не идёт,
/// переворот невозможен, а партия заканчивается по правилам этой игры.
/// В сетевом состоянии и в коде правил природа передаётся одним числом.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Nature {
    Hybrid,
    Chess,
    Checkers,
}

impl Nature {
    /// Фаза, в которой партия идёт при фиксированной природе.
    pub fn fixed_phase(self) -> Option<Phase> {
        match self {
            Nature::Hybrid => None,
            Nature::Chess => Some(Phase::Chess),
            Nature::Checkers => Some(Phase::Checkers),
        }
    }

    /// Подпись строчными — для строк «природа: …» в логах и подсказках.
    pub fn one_ru(self) -> &'static str {
        match self {
            Nature::Hybrid => crate::i18n::tr("сумерки"),
            Nature::Chess => crate::i18n::tr("Упрощённые шахматы XV века"),
            Nature::Checkers => crate::i18n::tr("Русские шашки 8×8"),
        }
    }

    pub fn as_u8(self) -> u8 {
        match self {
            Nature::Hybrid => 0,
            Nature::Chess => 1,
            Nature::Checkers => 2,
        }
    }

    pub fn from_u8(v: u8) -> Nature {
        match v {
            1 => Nature::Chess,
            2 => Nature::Checkers,
            _ => Nature::Hybrid,
        }
    }
}

/// Текущая природа фигур: шахматы или шашки.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Phase {
    Chess,
    Checkers,
}

impl Phase {
    pub fn other(self) -> Phase {
        match self {
            Phase::Chess => Phase::Checkers,
            Phase::Checkers => Phase::Chess,
        }
    }

    pub fn label_ru(self) -> &'static str {
        match self {
            Phase::Chess => crate::i18n::tr("ШАХМАТЫ"),
            Phase::Checkers => crate::i18n::tr("ШАШКИ"),
        }
    }

    pub fn one_ru(self) -> &'static str {
        match self {
            Phase::Chess => crate::i18n::tr("шахматы"),
            Phase::Checkers => crate::i18n::tr("шашки"),
        }
    }
}

/// Клетка: `(файл, ряд)`, оба 0..7, ряд 0 — нижний.
pub type Square = (usize, usize);
/// Доска: первая ось — ряд, вторая — файл.
pub type Board = [[Option<Piece>; 8]; 8];

/// Ход: откуда, куда и кого съели (если съели).
///
/// `captured` — клетка съеденной фигуры, а не сама фигура: после хода
/// её уже нет на доске, а для анимации и записи в историю нужна именно
/// клетка, чтобы было понятно, откуда исчезла фигура.
#[derive(Clone, Copy, Debug)]
pub struct Move {
    pub from: Square,
    pub to: Square,
    pub captured: Option<Square>,
}

/// Позиция после полухода — для пошагового просмотра партии.
///
/// Снимок намеренно не хранит таймеры и настройки: при листании разбора
/// они не нужны, а копирование ещё и удвоило бы память на длинных партиях.
/// Достаточно доски, очереди хода и последнего хода для подсветки.
#[derive(Clone, Copy)]
pub struct Snapshot {
    pub board: Board,
    pub turn: Side,
    pub phase: Phase,
    pub last_move: Option<(Square, Square)>,
    pub last_capture: Option<(Square, Piece)>,
    /// Ловушки: камни и пул на этот полуход — чтобы разбор и листание
    /// показывали доску вместе с минами.
    pub go_traps: bool,
    pub go_stones: [u64; 2],
    pub go_pool: [u8; 2],
}

/// Один полуход для файла лога партии.
///
/// Пишется в момент хода и дальше не меняется: `kind` и `damka` фиксируют,
/// чем ходили до возможного превращения, иначе журнал показывал бы ферзя
/// там, где походили пешкой и лишь потом её превратили.
#[derive(Clone, Debug)]
pub struct MoveRecord {
    pub side: Side,
    pub kind: Kind,
    /// Был ли ходящий уже дамкой (для шашечной фазы).
    pub damka: bool,
    pub from: Square,
    pub to: Square,
    pub captured: Option<(Side, Kind)>,
    pub phase: Phase,
    /// Фигура, выбранная при превращении пешки (`promotion_choice`).
    /// `None` — превращение не выбиралось (авто-ферзь или не превращение).
    /// Пишется в лог суффиксом `=Ф`/`=К`…, чтобы `--replay` проверял тот же ход.
    pub promo: Option<Kind>,
}

/// Одна снятая фигура — для показа «срублено» и счёта камней.
///
/// В отличие от `MoveRecord.captured` (одна жертва на запись, только ходы),
/// журнал снятий помнит **всех**: и обычные взятия, и фигур, снятых миной
/// (в том числе несколько за один ход и разом при смене фаз). По нему
/// интерфейс рисует срубленные фигуры, камешки за них и перечёркивает
/// пойманных миной: камней они не дают.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CaptureNote {
    /// Чья фигура снята (владелец; ему и достаются камни).
    pub side: Side,
    pub kind: Kind,
    /// Была ли фигура дамкой (коронованной) на момент снятия.
    pub damka: bool,
    /// Камней владельцу: 1 — простая, 2 — сильная, 0 — мина или король.
    pub stones: u8,
    /// Снята миной (камней не дала).
    pub mine: bool,
    /// Сколько записей `history` было после хода, которым она снята:
    /// показывается, когда в разборе/листании включено не меньше `ply` ходов.
    pub ply: usize,
    /// Клетка снятой фигуры — по ней интерфейс рисует плавное исчезновение.
    pub sq: Square,
}

/// Состояние партии: идёт, шах, победа, ничья.
///
/// `Check` — отдельное состояние, а не флаг: шах должен показываться
/// в интерфейсе и попадать в журнал, но партия при нём продолжается.
#[derive(Clone, PartialEq, Debug)]
pub enum Status {
    /// Партия продолжается.
    Playing,
    /// Шах стороне: она обязана ответить.
    Check(Side),
    /// Победа с причиной словами (мат, взятие короля, сдача и т.п.).
    Win { side: Side, reason: String },
    /// Ничья: обе стороны остались с королями и не могут зажать друг друга.
    Draw { reason: String },
}

/// Полное состояние партии: доска, правила, таймеры и служебные счётчики.
///
/// Структура клонируется целиком для поиска ИИ и для снимков, поэтому
/// тяжёлых полей здесь нет. Поля условно делятся на:
/// - постоянные правила (`mandatory_capture`, `crown_non_pawns`, ...);
/// - текущее состояние (доска, очередь, фаза, статус);
/// - таймеры и анимации (`phase_left`, `trans`, `move_anim`);
/// - историю (`log`, `history`, `snapshots`) и счётчики правил.
///
/// Поля с `pub` доступны интерфейсу, приватные (`royal_captured`,
/// `twilight_flip`, `pending`, `twilight_hold_secs`) — внутренние: их
/// нельзя менять снаружи, иначе поедет логика статуса.
#[derive(Clone)]
pub struct Game {
    pub board: Board,
    pub turn: Side,
    pub phase: Phase,
    /// Зафиксированная природа: гибрид (сумерки) или одна игра.
    pub nature: Nature,
    /// Длительность шахматной фазы, секунды.
    pub chess_len: f32,
    /// Длительность шашечной фазы, секунды.
    pub checkers_len: f32,
    pub phase_left: f32,
    /// Длительность текущей фазы на момент её начала.
    pub phase_total: f32,
    /// Случайная автосмена сумерек.
    pub auto_phase: bool,
    pub auto_max: f32,
    pub rng_state: u64,
    /// Начальное зерно партии: пишется в лог, чтобы её можно было воспроизвести.
    pub seed: u64,
    pub last_phase_len: f32,
    /// 0..1 — прогресс сумеречного перехода (0 — обычная фаза).
    pub trans: f32,
    pub paused: bool,
    pub status: Status,
    pub selected: Option<Square>,
    pub legal: Vec<Move>,
    pub chain: Option<Square>,
    /// Последний ход для подсветки: откуда и куда. У серии взятий — начало
    /// серии и итоговая клетка (серия — один ход); у камня `from == to` —
    /// точка постановки (i, j) в 1..=7, а не клетка.
    pub last_move: Option<(Square, Square)>,
    /// Последнее взятие: клетка и съеденная фигура (для анимации и повтора).
    pub last_capture: Option<(Square, Piece)>,
    /// Прогресс анимации последнего хода: 0 — начало, 1 — конец.
    pub move_anim: f32,
    /// Длительность анимации хода в секундах (настраивается в меню).
    pub move_anim_secs: f32,
    /// Анимация жертв мин, сработавших при смене фаз: 1.0 — не идёт.
    /// Отдельная от `move_anim`: у перехода нет хода, а прошлый ход
    /// переигрывать нельзя.
    pub flip_anim: f32,
    /// С какого места `capture_log` начинаются жертвы этой вспышки.
    pub flip_anim_from: usize,
    /// Анимация «камни → контур зоны» после постановки, замкнувшей мину:
    /// 0 — только что замкнули, 1 — закончена (или не идёт).
    pub zone_anim: f32,
    /// Клетки (ряд * 8 + файл), где только что замкнули мину: их контур
    /// проявляется, а камни новых пар тают.
    pub zone_anim_cells: u64,
    /// Камни (маска по точкам, [белые, чёрные]), которые тают в этой анимации.
    pub zone_anim_stones: [u64; 2],
    pub log: Vec<String>,
    /// Заметки-события для файла лога и журнала: (после скольких полуходов,
    /// текст). В отличие от `log`, привязаны к номеру хода: по ним `--replay`
    /// понимает, что ход перешёл по тайм-ауту, а не по правилам, а человек
    /// видит в логе, почему сторона сходила «дважды».
    pub notes: Vec<(usize, String)>,
    /// Структурированная история полуходов для файла лога.
    pub history: Vec<MoveRecord>,
    /// Позиции: начальная и после каждого полухода.
    pub snapshots: Vec<Snapshot>,
    /// Журнал снятых фигур для показа «срублено» и камней: в отличие от
    /// `history`, помнит и всех, кого сняли миной (включая нескольких за ход
    /// и разом при смене фаз), и сколько камней фигура дала владельцу.
    /// Как и `history`, в сетевое состояние не входит.
    pub capture_log: Vec<CaptureNote>,
    pub ply: u32,
    pub captured_by_white: u32,
    pub captured_by_black: u32,
    pub anim: f32,
    pub crowned_flash: Option<(Square, f32)>,
    /// Сколько ходов подряд пропущено из-за отсутствия ходов в шашках.
    pub passes: u8,
    /// Сколько подряд пустых (без взятия) полуходов сделано, когда у сторон
    /// осталось только по королю — счётчик правила «король против короля».
    pub kings_only_plies: u8,
    /// Пешка дошла до последнего ряда и ждёт, какую фигуру выбрать.
    pub pending_promotion: Option<Square>,
    /// Превращение после смены фазы: это не ход, очередь не передаётся.
    pub promotion_free: bool,
    /// true — пешка на последнем ряду ждёт выбора игрока; false — сразу ферзь.
    pub promotion_choice: bool,
    /// true — бить обязательно; false — можно ходить без взятия.
    pub mandatory_capture: bool,
    /// true — не-пешки тоже становятся дамками; false — только пешки.
    pub crown_non_pawns: bool,
    /// Максимальная цепочка: брать надо самую длинную серию взятий.
    pub max_chain: bool,
    /// Король под боем может уйти вместо обязательного взятия.
    pub king_escape: bool,
    /// Нечётный порог смены фаз в «по ходам»: фазу заканчивает тот, кто её
    /// начинал (начинающий делает N ходов, второй — N−1). Тогда в 6/4
    /// шахматы — белые 6 / чёрные 5, шашки — чёрные 4 / белые 3: оба цвета
    /// получают и первый, и последний ход в своей фазе. По умолчанию
    /// выключено — старое поведение (по N ходов каждому, фазу кончает чёрный).
    pub starter_ends: bool,
    /// Чип «Пешка-дамка → ферзь» (по умолчанию включён): пешка, ставшая в
    /// шашках дамкой, при переходе в шахматы становится ферзём, где бы ни
    /// стояла. false — ферзём становится только пешка на последнем ряду.
    /// Имеет смысл только в сумерках; в одной игре переворота нет.
    pub damka_pawn_queen: bool,
    /// Простые шашки бьют только вперёд (вариант для классических шашек);
    /// false — бьют в любую сторону, как в русских.
    pub capture_forward_only: bool,
    /// «Нет хода — поражение» (по умолчанию) или ничья: правило шашек.
    /// Поле осталось ради сетевого состояния и кода правил.
    pub no_move_loss: bool,
    /// Превращение в бою завершает ход (по умолчанию включено). Выключено —
    /// дамка продолжает серию взятий.
    pub promotion_ends_chain: bool,
    /// Таймер хода в классических режимах (по умолчанию выключен):
    /// по истечении время переходит противнику, как в сумерках по ходам.
    pub move_timer: bool,
    /// Скрывать в сумерках время и число ходов до смены природы: правило
    /// партии, поэтому входит в код правил. Скрытие касается только подсказок.
    pub hide_switch_hint: bool,
    /// «Ловушки» — экспериментальное расширение «Сумерек» (прототип):
    /// см. `traps.rs`. Входит в код правил (бит 41) и в настройки; по
    /// умолчанию выключено, в классических режимах не действует.
    pub go_traps: bool,
    /// «Ловушки соперника: видны / скрыты» (0.26.1): при `true` каждый видит
    /// только свои ловушки — чужие зоны и угрозы не рисуются, а ИИ не видит
    /// мин соперника (см. `go_unseen`). В код правил не входит — как
    /// сложность и сторона игрока; в лог пишется отдельной строкой.
    pub traps_hidden: bool,
    /// Служебное поле представления для поиска ИИ: чьи ловушки в нём не
    /// видны. Камни такой стороны остаются на доске (занимают точки и важны
    /// для правил постановки), но мин не образуют и не срабатывают.
    /// В настоящей партии всегда `[false; 2]`.
    pub go_unseen: [bool; 2],
    /// Циклер «Мина»: что мина делает с попавшейся фигурой («для всех»,
    /// «антидамка», «задержание»). По умолчанию «для всех».
    pub mine_mode: MineMode,
    /// Камни на внутренних 7×7 пересечениях: `[белые, чёрные]`, бит
    /// `(ряд-1)*7 + (файл-1)`. Ставятся только в шашечной фазе, в шахматной
    /// «спят» (не ставятся и не срабатывают).
    pub go_stones: [u64; 2],
    /// Пул камней в руке: `[белые, чёрные]`. Растёт, когда срубают фигуру
    /// (пешка/шашка — 1 камень, сильная — 2), тратится по одному на постановку.
    pub go_pool: [u8; 2],
    /// Учёт ловушек отдельно от обычных взятий: сколько фигур поймано
    /// минами и сколько камней при этом истрачено (по стороне-ловцу).
    pub go_caught: [u32; 2],
    pub go_spent: [u32; 2],
    /// Недвинутые фигуры на стартовых клетках: бит — клетка (`ряд*8 + файл`),
    /// где стоит фигура стороны, ещё ни разу не ходившая. Таких мина не
    /// ловит — «должны совершить выход из начальной позиции». Бит снимается,
    /// когда фигура уходит со старта (или её берут).
    pub go_fresh: [u64; 2],
    /// Ключи позиций партии: нужны для правила троекратного повторения.
    /// В сетевое состояние не входят — это память конкретной стороны.
    pub position_history: Vec<u64>,
    /// Длина шахматной фазы в полных ходах (1–8), режим «по ходам».
    pub chess_moves: u8,
    /// Длина шашечной фазы в полных ходах (1–8), режим «по ходам».
    pub checkers_moves: u8,
    /// Сколько полуходов сыграно в текущей фазе.
    pub plies_in_phase: u16,
    /// true — фаза меняется после хода случайным образом, а не по времени.
    pub twilight_by_moves: bool,
    /// Ход завершён: на следующем тике можно бросить «остаться/смениться».
    pub move_twilight_pending: bool,
    /// Сколько ещё ждать перед решением о сумерках после хода.
    pub move_twilight_wait: f32,
    /// Сколько уже копится удержание сумерек (сбрасывается при смене фазы).
    /// Порог ничьей без взятий в мёртвом эндшпиле, полуходов.
    pub draw_plies: usize,
    /// Сколько раз подряд разрешено отложить смену фаз в решающий
    /// момент (турнир ИИ показывает, сколько пользы от каждой отложки).
    pub hold_max: u8,
    twilight_hold_secs: f32,
    /// Время на один ход в режиме «по ходам» (10–180 с).
    pub move_time_limit: f32,
    /// Остаток времени на текущий ход.
    pub move_left: f32,
    /// true — фаза ждёт: не тикает таймер (например, ход компьютера).
    pub phase_hold: bool,
    royal_captured: Option<Side>,
    /// true только на время проверки статуса сразу после смены фазы:
    /// мат, найденный в этот момент, — следствие сумерек, а не хода.
    twilight_flip: bool,
    pending: String,
}

/// Мины стороны `side` на клетке с учётом невидимости представления
/// (`Game::go_unseen`): невидимые ловушки для правил этого представления не
/// существуют (камни при этом остаются на доске).
pub(crate) fn mines_masked(
    stones: &[u64; 2],
    unseen: [bool; 2],
    side: Side,
    cell: Square,
) -> Vec<[usize; 2]> {
    if unseen[traps::side_idx(side)] {
        return Vec::new();
    }
    traps::mines_on(stones, side, cell)
}

impl Game {
    /// Новая партия: расставляет фигуры и включает правила по умолчанию.
    ///
    /// `phase_len` — длительность фазы в секундах для режима «по времени»;
    /// в режиме «по ходам» она не используется, но поле всё равно нужно.
    /// Автосмена и смена по времени считаются взаимоисключающими: включает
    /// их интерфейс через сеттеры.
    pub fn new(phase_len: f32) -> Self {
        let mut board: Board = [[None; 8]; 8];
        let back = [
            Kind::Rook,
            Kind::Knight,
            Kind::Bishop,
            Kind::Queen,
            Kind::King,
            Kind::Bishop,
            Kind::Knight,
            Kind::Rook,
        ];
        for (f, k) in back.iter().enumerate() {
            board[0][f] = Some(Piece::new(Side::White, *k));
            board[7][f] = Some(Piece::new(Side::Black, *k));
            board[1][f] = Some(Piece::new(Side::White, Kind::Pawn));
            board[6][f] = Some(Piece::new(Side::Black, Kind::Pawn));
        }
        Game {
            board,
            turn: Side::White,
            phase: Phase::Chess,
            nature: Nature::Hybrid,
            chess_len: phase_len.clamp(MIN_PHASE, MAX_PHASE),
            checkers_len: phase_len.clamp(MIN_PHASE, MAX_PHASE),
            phase_left: phase_len.clamp(MIN_PHASE, MAX_PHASE),
            phase_total: phase_len.clamp(MIN_PHASE, MAX_PHASE),
            auto_phase: false,
            auto_max: MAX_PHASE,
            rng_state: 0x9E37_79B9_7F4A_7C15,
        seed: 0x9E37_79B9_7F4A_7C15,
            last_phase_len: phase_len.clamp(MIN_PHASE, MAX_PHASE),
            trans: 0.0,
            paused: false,
            status: Status::Playing,
            selected: None,
            legal: Vec::new(),
            chain: None,
            last_move: None,
            last_capture: None,
            move_anim: 1.0,
            move_anim_secs: MOVE_ANIM_SECS,
            flip_anim: 1.0,
            flip_anim_from: 0,
            zone_anim: 1.0,
            zone_anim_cells: 0,
            zone_anim_stones: [0, 0],
            log: Vec::new(),
            notes: Vec::new(),
            history: Vec::new(),
            capture_log: Vec::new(),
            snapshots: vec![Snapshot {
                board,
                turn: Side::White,
                phase: Phase::Chess,
                last_move: None,
                last_capture: None,
                go_traps: false,
                go_stones: [0; 2],
                go_pool: [0; 2],
            }],
            ply: 0,
            captured_by_white: 0,
            captured_by_black: 0,
            anim: 0.0,
            crowned_flash: None,
            passes: 0,
            kings_only_plies: 0,
            pending_promotion: None,
            promotion_free: false,
            // По умолчанию пешка не превращается автоматически: игрок
            // сам выбирает фигуру, когда доходит до последнего ряда.
            promotion_choice: true,
            mandatory_capture: true,
            crown_non_pawns: true,
            // В русских шашках взятие обязательно, но серию можно выбирать
            // любую; «только самая длинная» — правило международных шашек.
            max_chain: false,
            king_escape: true,
            // Правило «фазу заканчивает начинающий» включено по умолчанию:
            // иначе в «по ходам» последний ход перед сменой всегда за чёрными
            // (HH 6/4 — 24% белых; с правилом 48%). Выключено — старое поведение.
            starter_ends: true,
            // Чип «Пешка-дамка → ферзь» включён по умолчанию: пешка,
            // ставшая дамкой в шашках, возвращается в шахматы ферзём.
            damka_pawn_queen: true,
            capture_forward_only: false,
            no_move_loss: true,
            promotion_ends_chain: true,
        move_timer: false,
        hide_switch_hint: false,
            // «Ловушки»: расширение выключено по умолчанию.
            go_traps: false,
            // «Ловушки» убраны из игры в 0.26.3; поле — спящий код (история).
            traps_hidden: false,
            go_unseen: [false; 2],
            mine_mode: MineMode::All,
            go_stones: [0; 2],
            go_pool: [0; 2],
            go_caught: [0; 2],
            go_spent: [0; 2],
            go_fresh: [
                traps::starting_mask(Side::White),
                traps::starting_mask(Side::Black),
            ],
            position_history: Vec::new(),
            // Турнир ИИ (--arena) показал: 6/4 даёт ровный баланс цветов
            // и примерно равные доли мата и взятого короля.
            chess_moves: 6,
            checkers_moves: 4,
            plies_in_phase: 0,
            twilight_by_moves: true,
            move_twilight_pending: false,
            move_twilight_wait: 0.0,
            twilight_hold_secs: 0.0,
            hold_max: 2,
            draw_plies: NO_CAPTURE_DRAW_PLIES,
            move_time_limit: DEFAULT_MOVE_SECS,
            move_left: DEFAULT_MOVE_SECS,
            phase_hold: false,
            royal_captured: None,
            twilight_flip: false,
            pending: String::new(),
        }
    }

    // ---------- состояние ----------

    /// Кладёт снимок текущей позиции в историю для листания.
    ///
    /// Вызывается после каждого полухода и при восстановлении состояния:
    /// без снимка разбор партии не смог бы показать позицию на этом ходу.
    fn push_snapshot(&mut self) {
        self.snapshots.push(Snapshot {
            board: self.board,
            turn: self.turn,
            phase: self.phase,
            last_move: self.last_move,
            last_capture: self.last_capture,
            go_traps: self.go_traps,
            go_stones: self.go_stones,
            go_pool: self.go_pool,
        });
    }

    /// На доске ровно по королю у каждой стороны — и больше ничего.
    ///
    /// Именно «по одному и разных сторон»: два короля одной стороны или
    /// король без соперника не считаются.
    fn kings_only(&self) -> bool {
        let mut n = 0;
        let mut white = false;
        let mut black = false;
        for row in &self.board {
            for cell in row {
                if let Some(p) = cell {
                    if p.kind != Kind::King {
                        return false;
                    }
                    n += 1;
                    match p.side {
                        Side::White => white = true,
                        Side::Black => black = true,
                    }
                }
            }
        }
        n == 2 && white && black
    }

    /// Может ли кто-то прямо сейчас взять короля: в шашечной фазе король
    /// бьётся как дамка, и тогда позиция не ничейная, а выигрышная.
    /// Может ли хоть один король прямо сейчас съесть фигуру.
    ///
    /// Проверяются только короли и только в шашках: в шахматах король
    /// не бьёт, а взятие короля — отдельная ситуация.
    fn king_capture_possible(&self) -> bool {
        if self.phase != Phase::Checkers {
            return false;
        }
        for r in 0..8 {
            for f in 0..8 {
                if let Some(p) = self.board[r][f] {
                    if p.kind == Kind::King && !self.checker_captures_from((f, r)).is_empty() {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// Учёт полухода для правила «король против короля».
    fn note_kings_only_ply(&mut self, captured: bool) {
        if captured || !self.kings_only() {
            self.kings_only_plies = 0;
        } else {
            self.kings_only_plies = self.kings_only_plies.saturating_add(1);
        }
    }

    /// Может ли сторона, чей сейчас ход, съесть чужого короля (в шашках).
    pub fn king_capture_available(&self) -> bool {
        if self.phase != Phase::Checkers {
            return false;
        }
        let Some(enemy) = self.king_sq(self.turn.other()) else {
            return false;
        };
        self.all_moves()
            .iter()
            .any(|m| m.captured == Some(enemy))
    }

    /// Два короля стоят вплотную (по вертикали, горизонтали или диагонали):
    /// в шахматах такая позиция невозможна — они «бьют» друг друга.
    fn kings_adjacent(&self) -> bool {
        let (Some(a), Some(b)) = (
            self.king_sq(Side::White),
            self.king_sq(Side::Black),
        ) else {
            return false;
        };
        (a.0 as i32 - b.0 as i32).abs() <= 1 && (a.1 as i32 - b.1 as i32).abs() <= 1
    }

    /// Есть ли в текущем режиме решающая ситуация, которую нельзя обрывать
    /// сменой фазы: в шашках — король под боем (взятие отменилось бы),
    /// в шахматах — шах, который надо отыграть.
    /// Нужно ли отложить смену фаз: идёт решающая ситуация.
    ///
    /// В шашках смена сейчас либо отменила бы взятие короля, либо оставила
    /// бы королей вплотную — позицию, невозможную в шахматах. Поэтому
    /// сумерки ждут, пока ситуация разрешится ходом. В шахматах отложка
    /// не нужна: там ход и так блокируется по счётчику.
    fn twilight_should_wait(&self) -> bool {
        if self.is_over() {
            return false;
        }
        match self.phase {
            // Короля можно съесть или короли стоят вплотную: смена фазы
            // отменила бы взятие либо дала бы невозможную шахматную позицию.
            Phase::Checkers => self.king_capture_available() || self.kings_adjacent(),
            // Отложка нужна только в шашках (серия взятий); в шахматах
            // ход блокируется по счётчику.
            Phase::Chess => false,
        }
    }

    /// Мёртвый эндшпиль: у одной стороны только король, у другой —
    /// король и ровно одна сильная фигура, и больше ничего: такую позицию
    /// не доиграть.
    ///
    /// Сила — по фазе: в шашках сильная фигура — дамка (корона), а
    /// несокручённые ферзь или ладья там простые шашки; в шахматах —
    /// любой не-пешечный вид, а пешка с короной (память о дамке) остаётся
    /// пешкой. Лишние пешки и фигуры у сильной стороны условие не проходят:
    /// «король и ферзь и пешка против короля» — не мёртвая позиция.
    ///
    /// Такую позицию нельзя довести до мата в одиночку, поэтому после
    /// `NO_CAPTURE_DRAW_PLIES` полуходов без взятий объявляется ничья.
    /// Проверяется обе стороны: формулировка симметрична.
    fn lone_king_endgame(&self) -> bool {
        let mut sides: [Vec<Piece>; 2] = [Vec::new(), Vec::new()];
        for row in self.board.iter() {
            for cell in row.iter() {
                let Some(p) = cell else {
                    continue;
                };
                sides[usize::from(p.side == Side::Black)].push(*p);
            }
        }
        let is_king = |p: &Piece| p.kind == Kind::King;
        let is_strong = |p: &Piece| {
            if is_king(p) {
                return false;
            }
            if self.phase == Phase::Checkers {
                p.crowned
            } else {
                !matches!(p.kind, Kind::Pawn)
            }
        };
        let lone = |v: &Vec<Piece>| v.len() == 1 && is_king(&v[0]);
        let one_strong = |v: &Vec<Piece>| {
            v.len() == 2
                && v.iter().filter(|p| is_king(p)).count() == 1
                && v.iter().filter(|p| is_strong(p)).count() == 1
        };
        (lone(&sides[0]) && one_strong(&sides[1]))
            || (lone(&sides[1]) && one_strong(&sides[0]))
    }

    /// Сколько полуходов подряд сыграно без взятий.
    pub fn no_capture_plies(&self) -> usize {
        self.history
            .iter()
            .rev()
            .take_while(|m| m.captured.is_none())
            .count()
    }

    /// Полуходы, где не было взятий и двигались только дамки.
    ///
    /// Русские шашки: 15 ходов каждой стороны без взятий и без хода простой
    /// шашкой — ничья. Считаем именно «тихие» ходы дамок.
    pub fn quiet_king_plies(&self) -> usize {
        self.history
            .iter()
            .rev()
            .take_while(|m| m.captured.is_none() && m.damka)
            .count()
    }

    /// Запоминает позицию после хода — для правила троекратного повторения.
    ///
    /// Храним только последние 64 ключа: для повтора этого с запасом хватает,
    /// а память не растёт в долгой партии.
    fn remember_position(&mut self) {
        self.position_history.push(self.position_key());
        if self.position_history.len() > 64 {
            self.position_history.remove(0);
        }
    }

    /// Сколько раз текущая позиция уже встречалась в партии.
    pub fn repetition_count(&self) -> usize {
        let key = self.position_key();
        self.position_history.iter().filter(|k| **k == key).count()
    }

    /// Дамки и простые стороны в шашках.
    fn kings_men(&self, side: Side) -> (usize, usize) {
        let (mut kings, mut men) = (0, 0);
        for row in &self.board {
            for cell in row {
                if let Some(p) = cell {
                    if p.side == side {
                        if p.crowned {
                            kings += 1;
                        } else {
                            men += 1;
                        }
                    }
                }
            }
        }
        (kings, men)
    }

    /// Ключ позиции для правила повторения: доска, ход и фаза.
    ///
    /// Хеш не криптографический — он нужен только для сравнения позиций
    /// между собой. Совпадение считается повтором, коллизии редки настолько,
    /// что на партию их влияния нет.
    pub fn position_key(&self) -> u64 {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        let mut mix = |v: u64| {
            h ^= v;
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        };
        for row in &self.board {
            for cell in row {
                let v = match cell {
                    None => 0,
                    Some(p) => {
                        (1 + p.kind as u64)
                            + 8 * (p.side as u64)
                            + 16 * (p.crowned as u64)
                            + 32 * (p.bounded as u64)
                            + 64 * (p.held as u64)
                    }
                };
                mix(v);
            }
        }
        mix(match self.turn {
            Side::White => 1,
            Side::Black => 2,
        });
        mix(match self.phase {
            Phase::Chess => 3,
            Phase::Checkers => 4,
        });
        // Ловушки: позиция включает камни на доске, пул в руке, режим мин и
        // сам флаг — иначе повтор с другими камнями считался бы той же позицией.
        mix(self.go_traps as u64);
        mix(self.mine_mode.as_u8() as u64);
        for s in self.go_stones {
            mix(s);
        }
        for p in self.go_pool {
            mix(p as u64);
        }
        // Кто ещё не выходил со старта — тоже часть позиции (мина их не ловит).
        for f in self.go_fresh {
            mix(f);
        }
        h
    }


    // ---------- ловушки (прототип; правила — в `traps.rs`) ----------

    /// Включено ли расширение «Ловушки»: флаг и природа «Сумерки».
    /// В классических шахматах и шашках расширения нет.
    pub fn traps_enabled(&self) -> bool {
        self.go_traps && self.nature == Nature::Hybrid
    }

    /// Активны ли ловушки прямо сейчас. Только в шашечной фазе: в шахматной
    /// камни «спят» — их не ставят, и мины не срабатывают (в том числе на
    /// только что вставшую на них фигуру).
    pub fn traps_active(&self) -> bool {
        self.traps_enabled() && self.phase == Phase::Checkers
    }

    /// Сколько камней в руке у стороны (для интерфейса и ИИ).
    pub fn stone_pool(&self, side: Side) -> u8 {
        self.go_pool[traps::side_idx(side)]
    }

    /// Стоит ли на клетке фигура стороны, ещё не ходившая со старта:
    /// такие миной не ловятся («должны совершить выход из начальной позиции»).
    pub fn is_fresh(&self, side: Side, sq: Square) -> bool {
        self.go_fresh[traps::side_idx(side)] & (1u64 << (sq.1 * 8 + sq.0)) != 0
    }

    /// Снимает отметку «не ходила» с клетки старта: фигура ушла или снята.
    pub(crate) fn clear_fresh(&mut self, side: Side, sq: Square) {
        self.go_fresh[traps::side_idx(side)] &= !(1u64 << (sq.1 * 8 + sq.0));
    }

    /// Обязан ли ходящий бить не-королём: при «обязательном бое» и наличии
    /// таких взятий камень поставить нельзя — камень это тихий ход, а бой
    /// обязателен. Взятия одним королём необязательны и камень не запрещают.
    fn forced_capture_obligation(&self) -> bool {
        if !self.mandatory_capture {
            return false;
        }
        self.checker_all_captures().iter().any(|m| {
            !matches!(
                board_at(&self.board, m.from).map(|p| p.kind),
                Some(Kind::King)
            )
        })
    }

    /// Можно ли сейчас поставить камень (интерфейс, ИИ, проверка ходов):
    /// «Сумерки» с флагом, шашечная фаза, пул не пуст, не серия, не
    /// заблокировано, и бой не обязателен.
    pub fn can_place_stone(&self) -> bool {
        self.traps_active()
            && !self.is_locked()
            && self.chain.is_none()
            && self.go_pool[traps::side_idx(self.turn)] > 0
            && !self.forced_capture_obligation()
    }

    /// Ходы-камни: постановка на свободное пересечение. Записываются как
    /// `Move` с `from == to` (координаты точки в 1..=7); у обычного хода
    /// `from == to` не бывает.
    fn stone_moves(&self) -> Vec<Move> {
        if !self.can_place_stone() {
            return Vec::new();
        }
        let reach = traps::passage_mask(&self.board, self.turn);
        (0..traps::VERTICES)
            .filter(|v| traps::stone_placeable_with_reach(&self.board, &self.go_stones, *v, reach))
            .map(|v| {
                let sq = traps::vertex_sq(v);
                Move {
                    from: sq,
                    to: sq,
                    captured: None,
                }
            })
            .collect()
    }

    /// Досыпает постановки камней в список ходов (только когда камень —
    /// законный тихий ход; вызывается из `checkers_all`).
    fn add_stone_moves(&self, moves: &mut Vec<Move>) {
        if self.can_place_stone() {
            moves.extend(self.stone_moves());
        }
    }

    /// Снимает сработавшие камни стороны `miner` (маска `used`) и ведёт
    /// отдельный учёт истраченных камней.
    fn spend_stones(&mut self, miner: Side, used: u64) -> u32 {
        if used == 0 {
            return 0;
        }
        let idx = traps::side_idx(miner);
        let n = used.count_ones();
        self.go_stones[idx] &= !used;
        self.go_spent[idx] = self.go_spent[idx].saturating_add(n);
        n
    }

    /// Попадает ли фигура под мину в текущем режиме: король — только не в
    /// режиме «для всех» (там он вне ловушек, как и раньше).
    fn mine_can_catch(&self, p: &Piece) -> bool {
        p.kind != Kind::King || self.mine_mode != MineMode::All
    }

    /// Применяет попадание мины к фигуре по режиму `mine_mode`: снимает,
    /// разжаловывает (дамка → шашка, король без дамки) или задерживает.
    /// `miner` — сторона, чья мина сработала.
    fn apply_mine_hit(&mut self, cell: Square, p: Piece, miner: Side) -> MineHit {
        match self.mine_mode {
            MineMode::Detain => {
                // Ловушка-задержание: фигура остаётся, но замирает до смены фаз.
                let mut q = p;
                q.held = true;
                self.board[cell.1][cell.0] = Some(q);
                MineHit::Held
            }
            MineMode::AntiDamka if p.kind == Kind::King || p.is_damka() => {
                // «Антидамка»: дамка становится простой шашкой, король теряет
                // дамку и ходит как обычная шашка.
                let mut q = p;
                if q.kind == Kind::King {
                    q.bounded = true;
                } else {
                    q.crowned = false;
                }
                self.board[cell.1][cell.0] = Some(q);
                MineHit::Demoted
            }
            _ => {
                self.board[cell.1][cell.0] = None;
                self.clear_fresh(p.side, cell);
                match miner {
                    Side::White => self.captured_by_white += 1,
                    Side::Black => self.captured_by_black += 1,
                }
                self.last_capture = Some((cell, p));
                MineHit::Killed
            }
        }
    }

    /// Последствия постановки камня: мина срабатывает по попавшимся вражеским
    /// фигурам (режим `mine_mode`: снимает / разжаловывает / задерживает) и —
    /// кроме режима «задержание» — убирает камни сработавших мин.
    /// Возвращает, кого сняли, разжаловали и задержали (для журнала и счётчиков).
    pub(crate) fn fire_mines_after_stone(&mut self, by: Side) -> MineOutcome {
        let enemy = by.other();
        let mut out = MineOutcome::default();
        let mut used: u64 = 0;
        let detain = self.mine_mode == MineMode::Detain;
        for r in 0..8 {
            for f in 0..8 {
                let Some(p) = self.board[r][f] else { continue };
                if p.side != enemy || !self.mine_can_catch(&p) {
                    continue;
                }
                // Недвинутая фигура на старте миной не ловится.
                if self.is_fresh(p.side, (f, r)) {
                    continue;
                }
                let pairs = mines_masked(&self.go_stones, self.go_unseen, by, (f, r));
                if pairs.is_empty() {
                    continue;
                }
                // Задержанная уже стоит под этой ловушкой — второй раз не считаем.
                if p.held {
                    continue;
                }
                if !detain {
                    for pair in &pairs {
                        used |= (1u64 << pair[0]) | (1u64 << pair[1]);
                    }
                }
                match self.apply_mine_hit((f, r), p, by) {
                    MineHit::Killed => out.killed.push(((f, r), p)),
                    MineHit::Demoted => {
                        if let Some(q) = self.board[r][f] {
                            out.demoted.push(((f, r), q));
                        }
                    }
                    MineHit::Held => {
                        if let Some(q) = self.board[r][f] {
                            out.held.push(((f, r), q));
                        }
                    }
                }
            }
        }
        if !out.is_empty() {
            let idx = traps::side_idx(by);
            self.go_caught[idx] = self.go_caught[idx].saturating_add(out.caught() as u32);
        }
        self.spend_stones(by, used);
        out
    }

    /// Мина под фигурой, вставшей на клетке: срабатывает по режиму
    /// `mine_mode`. В режиме «задержание» камни остаются. Пустой итог —
    /// мина не сработала (король в режиме «для всех», свежая фигура, нет мины).
    pub(crate) fn fire_mine_on(&mut self, cell: Square) -> MineOutcome {
        let mut out = MineOutcome::default();
        if !self.traps_active() {
            return out;
        }
        let Some(p) = self.board[cell.1][cell.0] else {
            return out;
        };
        if !self.mine_can_catch(&p) {
            return out;
        }
        // Недвинутая фигура на старте миной не ловится (мина остаётся).
        if self.is_fresh(p.side, cell) || p.held {
            return out;
        }
        let miner = p.side.other();
        let pairs = mines_masked(&self.go_stones, self.go_unseen, miner, cell);
        if pairs.is_empty() {
            return out;
        }
        if self.mine_mode == MineMode::Detain {
            // Ловушка-задержание: камни не расходуются, зона остаётся.
            let mut q = p;
            q.held = true;
            self.board[cell.1][cell.0] = Some(q);
            out.held.push((cell, q));
            let idx = traps::side_idx(miner);
            self.go_caught[idx] = self.go_caught[idx].saturating_add(1);
            return out;
        }
        let mut used: u64 = 0;
        for pair in &pairs {
            used |= (1u64 << pair[0]) | (1u64 << pair[1]);
        }
        match self.apply_mine_hit(cell, p, miner) {
            MineHit::Killed => out.killed.push((cell, p)),
            MineHit::Demoted => {
                if let Some(q) = self.board[cell.1][cell.0] {
                    out.demoted.push((cell, q));
                }
            }
            MineHit::Held => {}
        }
        let idx = traps::side_idx(miner);
        self.go_caught[idx] = self.go_caught[idx].saturating_add(1);
        self.spend_stones(miner, used);
        out
    }

    /// Разом сработавшие мины на всех клетках — при входе в шашечную фазу
    /// «просыпаются» и мины, поставленные в прошлую шашечную фазу и спавшие
    /// в шахматах. Сначала находим все мины (пары могут делить камни), потом
    /// применяем попадания и только затем — камни (кроме режима «задержание»).
    pub(crate) fn fire_all_mines(&mut self) -> MineOutcome {
        let mut out = MineOutcome::default();
        if !self.traps_active() {
            return out;
        }
        let detain = self.mine_mode == MineMode::Detain;
        let mut hits: Vec<(Square, Piece, Side)> = Vec::new();
        let mut used: [u64; 2] = [0, 0];
        for r in 0..8 {
            for f in 0..8 {
                let Some(p) = self.board[r][f] else { continue };
                if !self.mine_can_catch(&p) {
                    continue;
                }
                // Недвинутые фигуры на старте миной не ловятся.
                if self.is_fresh(p.side, (f, r)) || p.held {
                    continue;
                }
                let miner = p.side.other();
                let pairs = mines_masked(&self.go_stones, self.go_unseen, miner, (f, r));
                if pairs.is_empty() {
                    continue;
                }
                if !detain {
                    let idx = traps::side_idx(miner);
                    for pair in &pairs {
                        used[idx] |= (1u64 << pair[0]) | (1u64 << pair[1]);
                    }
                }
                hits.push(((f, r), p, miner));
            }
        }
        for (cell, p, miner) in hits {
            match self.apply_mine_hit(cell, p, miner) {
                MineHit::Killed => out.killed.push((cell, p)),
                MineHit::Demoted => {
                    if let Some(q) = self.board[cell.1][cell.0] {
                        out.demoted.push((cell, q));
                    }
                }
                MineHit::Held => {
                    if let Some(q) = self.board[cell.1][cell.0] {
                        out.held.push((cell, q));
                    }
                }
            }
        }
        // Все пойманные (снятые, разжалованные, задержанные) — «поймано минами».
        for (_, p) in out
            .killed
            .iter()
            .chain(out.demoted.iter())
            .chain(out.held.iter())
        {
            let idx = traps::side_idx(p.side.other());
            self.go_caught[idx] = self.go_caught[idx].saturating_add(1);
        }
        if !detain {
            for idx in 0..2 {
                let miner = if idx == 0 { Side::White } else { Side::Black };
                self.spend_stones(miner, used[idx]);
            }
        }
        out
    }

    /// Постановка камня: ход без движения фигуры. `sq` — пересечение (i, j)
    /// в 1..=7. Возвращает false, если ход невозможен (занято, пул пуст,
    /// не тот режим/фаза, обязан бить и т.п.).
    fn apply_stone(&mut self, sq: Square) -> bool {
        let Some(v) = traps::vertex_of_sq(sq) else {
            return false;
        };
        let me = self.turn;
        if !self.can_place_stone()
            || !traps::stone_placeable(&self.board, &self.go_stones, me, v)
        {
            return false;
        }
        let idx = traps::side_idx(me);
        let stones_before = self.go_stones;
        self.go_pool[idx] -= 1;
        self.go_stones[idx] |= 1u64 << v;
        self.move_anim = 0.0;
        self.flip_anim = 1.0;
        self.last_capture = None;
        self.last_move = Some((sq, sq));
        self.selected = None;
        self.legal.clear();
        let outcome = self.fire_mines_after_stone(me);
        // Мина камней не даёт — и всем снятым за этот ход, даже если их
        // несколько. В `history` попадает только первый (как и раньше).
        for (cell, p) in &outcome.killed {
            self.capture_log.push(CaptureNote {
                side: p.side,
                kind: p.kind,
                damka: p.is_damka(),
                stones: 0,
                mine: true,
                ply: self.history.len() + 1,
                sq: *cell,
            });
        }
        // Мины, которые только что замкнулись: их камни медленно тают, а на
        // клетках проявляются контуры зон (`zone_anim`). В «для всех» и
        // «антидамке» сработавшая мина камней не оставляет — зоны нет; в
        // «задержании» камни остаются, и зона остаётся.
        let mut new_zones: u64 = 0;
        let mut new_stones: [u64; 2] = [0, 0];
        for (f, r) in traps::vertex_cells(v) {
            if !mines_masked(&stones_before, self.go_unseen, me, (f, r)).is_empty() {
                continue; // такая мина уже была до этого камня
            }
            let pairs = mines_masked(&self.go_stones, self.go_unseen, me, (f, r));
            if pairs.is_empty() {
                continue; // мина сработала и камни ушли вместе с жертвой
            }
            new_zones |= 1u64 << (r * 8 + f);
            for pair in pairs {
                new_stones[idx] |= (1u64 << pair[0]) | (1u64 << pair[1]);
            }
        }
        if new_zones != 0 {
            self.zone_anim = 0.0;
            self.zone_anim_cells = new_zones;
            self.zone_anim_stones = new_stones;
        }
        let mut captured_info: Option<(Side, Kind)> = None;
        if let Some((_, p)) = outcome.killed.first() {
            captured_info = Some((p.side, p.kind));
        }
        // Журнал: «камень d4» и что сделала мина. Таблица лога собирается
        // из истории (`from == to` — строка «камень»).
        let mut text = format!("камень {}", sq_name(sq));
        if let Some((_, p)) = outcome.killed.first() {
            text.push_str(&format!(
                " (мина: {})",
                crate::logging::kind_name(p.kind, self.phase, p.is_damka())
            ));
            if outcome.killed.len() > 1 {
                text.push_str(&format!(" и ещё {}", outcome.killed.len() - 1));
            }
        }
        for (_, p) in &outcome.demoted {
            if p.kind == Kind::King {
                text.push_str(" (мина: король без дамки)");
            } else {
                text.push_str(" (мина: дамка → шашка)");
            }
        }
        for _ in &outcome.held {
            text.push_str(" (мина: задержана)");
        }
        self.pending = text;
        self.note_kings_only_ply(captured_info.is_some());
        self.history.push(MoveRecord {
            side: me,
            // Вида у камня нет; `from == to` — метка постановки камня.
            kind: Kind::Pawn,
            damka: false,
            from: sq,
            to: sq,
            captured: captured_info,
            phase: self.phase,
            promo: None,
        });
        self.push_snapshot();
        self.chain = None;
        self.passes = 0;
        self.turn = self.turn.other();
        self.remember_position();
        self.refresh_status();
        self.arm_move_twilight();
        true
    }

    /// Король стороны под боем: соперник может взять его следующим ходом.
    pub fn king_under_attack(&self, side: Side) -> bool {
        if self.phase != Phase::Checkers {
            return false;
        }
        let Some(king) = self.king_sq(side) else {
            return false;
        };
        for r in 0..8 {
            for f in 0..8 {
                let Some(p) = self.board[r][f] else {
                    continue;
                };
                if p.side != side.other() {
                    continue;
                }
                if can_capture_at(
                    &self.board,
                    (f as i32, r as i32),
                    p,
                    king,
                    self.capture_forward_only,
                ) {
                    return true;
                }
            }
        }
        false
    }

    /// Шахматная фаза и смена уже на следующем ходу: окажется ли король
    /// под боем сразу после переворота — по шашечной геометрии текущей доски.
    pub fn king_danger_after_flip(&self, side: Side) -> bool {
        if self.phase != Phase::Chess || self.is_over() {
            return false;
        }
        let imminent = if self.twilight_by_moves {
            self.full_moves_to_switch() <= 1
        } else {
            self.phase_left <= 12.0
        };
        if !imminent {
            return false;
        }
        let Some(king) = self.king_sq(side) else {
            return false;
        };
        for r in 0..8 {
            for f in 0..8 {
                let Some(p) = self.board[r][f] else {
                    continue;
                };
                if p.side != side.other() {
                    continue;
                }
                if can_capture_at(
                    &self.board,
                    (f as i32, r as i32),
                    p,
                    king,
                    self.capture_forward_only,
                ) {
                    return true;
                }
            }
        }
        false
    }

    pub fn is_over(&self) -> bool {
        matches!(self.status, Status::Win { .. } | Status::Draw { .. })
    }

    /// Сдача в сетевой партии: победа присуждается стороне `loser.other()`.
    ///
    /// Отдельный метод, а не просто `status = …`: так причину («соперник
    /// сдался») видят и карточка результата, и лог, и `--replay`.
    pub fn resign(&mut self, loser: Side) {
        if self.is_over() {
            return;
        }
        self.status = Status::Win {
            side: loser.other(),
            reason: "соперник сдался".into(),
        };
        self.end_turn();
    }

    /// Ничья по согласию сторон (сетевая партия).
    pub fn agree_draw(&mut self) {
        if self.is_over() {
            return;
        }
        self.status = Status::Draw {
            reason: "по согласию".into(),
        };
        self.end_turn();
    }

    /// Ввод заблокирован: партия кончена, идёт переход, пауза или выбор
    /// фигуры превращения.
    ///
    /// Отдельно от `twilight_pause`: пауза блокирует только ввод игрока,
    /// а `is_locked` останавливает и движок — во время перехода ходы
    /// не принимаются вообще.
    pub fn is_locked(&self) -> bool {
        self.is_over() || self.trans > 0.0 || self.paused || self.pending_promotion.is_some()
    }

    /// Пауза сумерек не блокирует движок, но блокирует ввод: иначе быстрый
    /// игрок успевает сделать лишний ход в старой фазе, и счётчик
    /// «смена через N ходов» перестаёт быть правдой.
    pub fn twilight_pause(&self) -> bool {
        self.twilight_on() && self.move_twilight_pending && self.trans == 0.0 && !self.is_over()
    }

    pub fn twilight_pending(&self) -> bool {
        self.twilight_on() && self.trans == 0.0 && self.phase_left <= 0.0 && !self.is_over()
    }

    /// Остаток таймера текущего режима: фаза по времени или часы хода.
    /// Игрок держит фигуру в последние 5 секунд до смены — таймер замирает,
    /// чтобы ход успел завершиться и его результат был виден до смены игры.
    pub fn grace_hold(&self) -> bool {
        // Раньше пауза давалась за сам факт выбранной фигуры. Это позволяло
        // тянуть время: выбрать фигуру заранее и держать её, пока противник
        // думает. Теперь ход применяется сразу, а анимацию и серию взятий
        // tick учитывает сам, поэтому отдельная пауза не нужна.
        false
    }

    /// Сколько фигур у стороны, включая короля.
    ///
    /// Используется для победы «у соперника не осталось фигур» и для
    /// проверки, что в шашках кто-то ещё есть. Считается линейно по доске:
    /// 64 клетки дешевле, чем поддерживать счётчики при каждом ходе.
    pub fn count(&self, side: Side) -> usize {
        let mut n = 0;
        for row in self.board.iter() {
            for cell in row.iter() {
                if let Some(p) = cell {
                    if p.side == side {
                        n += 1;
                    }
                }
            }
        }
        n
    }

    /// Клетки шашек, которые обязаны бить сейчас (для красной пульсации).
    pub fn forced_capture_squares(&self) -> Vec<Square> {
        if self.phase != Phase::Checkers
            || !self.mandatory_capture
            || self.is_over()
            || self.trans > 0.0
            || self.pending_promotion.is_some()
        {
            return Vec::new();
        }
        let mut out = Vec::new();
        for mv in self.all_moves() {
            if mv.captured.is_some()
                && !out.contains(&mv.from)
                && !matches!(board_at(&self.board, mv.from).map(|p| p.kind), Some(Kind::King))
            {
                out.push(mv.from);
            }
        }
        out
    }

    /// Клетка короля стороны, если он ещё на доске.
    pub fn king_sq(&self, side: Side) -> Option<Square> {
        find_king(&self.board, side)
    }

    /// Клетки фигур стороны `by`, которые атакуют клетку `target` по
    /// шахматным правилам (для линий мата).
    pub fn attackers_to(&self, target: Square, by: Side) -> Vec<(Square, Kind)> {
        let mut out = Vec::new();
        for r in 0..8 {
            for f in 0..8 {
                if let Some(p) = self.board[r][f] {
                    if p.side == by && piece_attacks(&self.board, (f, r), p, target) {
                        out.push(((f, r), p.kind));
                    }
                }
            }
        }
        out
    }

    /// Стоит ли король стороны под боем прямо сейчас.
    ///
    /// Не то же самое, что `Status::Check`: статус обновляется после хода,
    /// а эта функция отвечает на вопрос «атакован ли король» в любой момент.
    pub fn in_check(&self, side: Side) -> bool {
        match self.king_sq(side) {
            Some(k) => attacked(&self.board, k, side.other()),
            None => false,
        }
    }

    /// Клетка короля, которому объявлен шах — для подсветки.
    ///
    /// Именно клетка короля, а не атакующей фигуры: в интерфейсе красным
    /// отмечается тот, кому плохо, а не тот, кто атакует.
    pub fn check_square(&self) -> Option<Square> {
        match self.status {
            Status::Check(side) => self.king_sq(side),
            _ => None,
        }
    }

    /// Победитель, если партия закончена победой.
    ///
    /// Нужен только тестам (`cfg(test)`): интерфейс читает `status` напрямую,
    /// потому что ему нужна ещё и причина. Без ограничения метод висел бы
    /// мёртвым кодом в релизной сборке.
    #[cfg(test)]
    pub fn winner(&self) -> Option<Side> {
        match self.status {
            Status::Win { side, .. } => Some(side),
            _ => None,
        }
    }

    /// Настроенная длительность фазы в секундах (для режима «по времени»).
    pub fn len_for(&self, phase: Phase) -> f32 {
        match phase {
            Phase::Chess => self.chess_len,
            Phase::Checkers => self.checkers_len,
        }
    }

    /// Меняет длительность фазы; если она идёт сейчас — перезапускает отсчёт.
    pub fn set_len(&mut self, phase: Phase, secs: f32) {
        let secs = secs.clamp(MIN_PHASE, MAX_PHASE);
        match phase {
            Phase::Chess => self.chess_len = secs,
            Phase::Checkers => self.checkers_len = secs,
        }
        if self.phase == phase && self.trans == 0.0 {
            self.phase_left = secs;
            self.phase_total = secs;
        }
    }

    /// Следующее случайное число в диапазоне 0..1 (xorshift64).
    ///
    /// Состояние хранится в `rng_state` и переносится в сетевом `export_state`:
    /// иначе после переподключения стороны получили бы разные «случайные»
    /// длительности фаз и разошлись бы. `max(1)` защищает от нулевого
    /// состояния, в котором xorshift навсегда остаётся нулём.
    fn next_rand(&mut self) -> f32 {
        let mut x = self.rng_state.max(1);
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.rng_state = x;
        (x % 10_000) as f32 / 10_000.0
    }

    /// Случайная длительность следующей фазы: 20..auto_max секунд,
    /// причём не совпадает с предыдущей, если диапазон это позволяет.
    pub fn random_phase_len(&mut self) -> f32 {
        let max = self.auto_max.clamp(MIN_AUTO_SECS, MAX_PHASE);
        let min = MIN_AUTO_SECS;
        if max <= min {
            self.last_phase_len = min;
            return min;
        }
        let mut value = min;
        for _ in 0..10 {
            value = (min + (max - min) * self.next_rand()).round();
            if (value - self.last_phase_len).abs() >= 1.0 {
                break;
            }
        }
        if (value - self.last_phase_len).abs() < 1.0 {
            value = if value + 1.0 <= max {
                value + 1.0
            } else {
                (value - 1.0).max(min)
            };
        }
        self.last_phase_len = value;
        value
    }

    /// Запускает отсчёт текущей фазы: фиксированный или случайный.
    /// Классическая шашечная расстановка: по 12 шашек на тёмных полях.
    ///
    /// Нужна режиму «только шашки»: шахматной расстановки там нет — ни короля,
    /// ни пешек, только шашки. Тёмные поля — там, где сумма ряда и файла чётна.
    fn checkers_board() -> Board {
        let mut board: Board = [[None; 8]; 8];
        for (r, row) in board.iter_mut().enumerate() {
            for (f, cell) in row.iter_mut().enumerate() {
                if (r + f) % 2 != 0 {
                    continue;
                }
                let side = match r {
                    0..=2 => Side::White,
                    5..=7 => Side::Black,
                    _ => continue,
                };
                *cell = Some(Piece::new(side, Kind::Pawn));
            }
        }
        board
    }

    /// Новая партия нужной природы: гибрид и шахматы — обычная расстановка,
    /// «только шашки» — классическая шашечная.
    pub fn new_nature(phase_len: f32, nature: Nature) -> Self {
        let mut g = Game::new(phase_len);
        g.set_nature(nature);
        // В русских шашках бить можно любым взятием: максимум серии
        // не обязателен. Это настройка, её можно вернуть в «максимум».
        if nature == Nature::Checkers {
            g.max_chain = false;
        }
        if nature == Nature::Checkers {
            g.board = Self::checkers_board();
            g.turn = Side::White;
            g.last_move = None;
            g.refresh_phase_timer();
            g.refresh_status();
        }
        g
    }

    /// Фиксирует природу партии или возвращает гибрид.
    ///
    /// В фиксированном режиме фаза одна: выставляем её сразу, гасим переход
    /// и отложки, пересчитываем таймер (он всё равно не тикает) и статус —
    /// иначе партия осталась бы в состоянии «шах» от прежней природы.
    pub fn set_nature(&mut self, nature: Nature) {
        let changed = self.nature != nature;
        self.nature = nature;
        if changed && nature == Nature::Checkers {
            // Правила шашек «по умолчанию», как в русских шашках 8×8:
            // бить обязательно, серия — любая, простые бьют в обе стороны,
            // дамкой становится любая фигура на последнем ряду.
            self.mandatory_capture = true;
            self.max_chain = false;
            self.capture_forward_only = false;
            self.crown_non_pawns = true;
            self.promotion_ends_chain = true;
        }
        self.trans = 0.0;
        self.chain = None;
        self.move_twilight_pending = false;
        self.twilight_hold_secs = 0.0;
        self.plies_in_phase = 0;
        self.passes = 0;
        if let Some(phase) = nature.fixed_phase() {
            self.phase = phase;
        }
        self.refresh_phase_timer();
        self.refresh_status();
    }

    /// Идут ли сумерки: при фиксированной природе их нет.
    pub fn twilight_on(&self) -> bool {
        self.nature == Nature::Hybrid
    }

    pub fn refresh_phase_timer(&mut self) {
        self.phase_left = if self.auto_phase {
            self.random_phase_len()
        } else {
            self.len_for(self.phase)
        };
        self.phase_total = self.phase_left;
    }

    pub fn set_auto(&mut self, on: bool) {
        self.auto_phase = on;
        self.refresh_phase_timer();
    }

    /// Переключает режим смены фаз: по времени или по ходам.
    ///
    /// При переключении обнуляются счётчики и отложки: иначе в новом режиме
    /// остались бы «хвосты» от старого (например, недосчитанный полуход),
    /// и первая смена наступила бы раньше или позже положенного.
    pub fn set_twilight_by_moves(&mut self, on: bool) {
        self.twilight_by_moves = on;
        self.move_twilight_pending = false;
        self.move_twilight_wait = 0.0;
        self.plies_in_phase = 0;
        if on {
            self.move_left = self.move_time_limit;
        } else {
            self.refresh_phase_timer();
        }
    }

    /// Длина фазы в полных ходах: 4, 6 или 8. Смена идёт строго после хода каждой
    /// стороны, поэтому чётность полуходов не даёт перевеса.
    /// Завершить ожидающие сумерки сразу, без анимации: нужно перебору,
    /// чтобы видеть позицию уже в новой природе.
    /// Сбросить тяжёлые для клонирования поля: журнал и снимки в переборе
    /// не нужны, а копируются они на каждом узле.
    pub fn trim_for_search(&mut self) {
        self.log.clear();
        self.snapshots.clear();
        self.capture_log.clear();
        self.flip_anim = 1.0;
        self.flip_anim_from = 0;
        self.zone_anim = 1.0;
        self.zone_anim_cells = 0;
        self.zone_anim_stones = [0, 0];
        self.pending.clear();
    }

    /// Мгновенно доигрывает отложенную смену фаз.
    ///
    /// Нужен ИИ и турниру: перебор не должен делать ход «сквозь» переход.
    /// В отличие от `tick`, время не идёт — переход просто применяется.
    pub fn settle_twilight(&mut self) {
        if self.move_twilight_pending {
            self.move_twilight_pending = false;
            self.move_twilight_wait = 0.0;
            if !self.is_over() {
                self.trans = 1.0;
            }
        }
        if self.trans > 0.0 {
            self.trans = 0.0;
            self.flip_phase();
        }
    }

    /// Длина фазы в полных ходах для указанной природы.
    pub fn phase_len(&self, phase: Phase) -> u8 {
        match phase {
            Phase::Chess => self.chess_moves,
            Phase::Checkers => self.checkers_moves,
        }
        .max(1)
    }

    /// Задаёт длину фазы в полных ходах отдельно для шахмат и шашек (1–8).
    pub fn set_phase_len(&mut self, phase: Phase, n: u8) {
        let n = n.clamp(1, 8);
        match phase {
            Phase::Chess => self.chess_moves = n,
            Phase::Checkers => self.checkers_moves = n,
        }
        self.plies_in_phase = 0;
        self.move_twilight_pending = false;
    }

    /// Сколько полуходов длится фаза в «по ходам»: 2N, а с правилом «фазу
    /// заканчивает начинающий» — 2N−1 (начинающий делает N ходов, второй N−1).
    fn switch_after_plies(&self, phase: Phase) -> u16 {
        let total = (self.phase_len(phase) as u16) * 2;
        if self.starter_ends && self.twilight_on() && self.twilight_by_moves && total > 1 {
            total - 1
        } else {
            total
        }
    }

    /// Сколько полных ходов осталось до смены фаз (для интерфейса).
    pub fn full_moves_to_switch(&self) -> u8 {
        if !self.twilight_by_moves {
            return 0;
        }
        let total = self.switch_after_plies(self.phase);
        let left = total.saturating_sub(self.plies_in_phase);
        ((left + 1) / 2) as u8
    }

    /// Время на один ход: 10–180 с. Текущий отсчёт подрезается под новый лимит.
    pub fn set_move_time_limit(&mut self, secs: f32) {
        self.move_time_limit = secs.clamp(MIN_MOVE_SECS, MAX_MOVE_SECS);
        self.move_left = self.move_left.min(self.move_time_limit);
    }

    /// Готовит паузу сумерек после хода в режиме «по ходам».
    ///
    /// Сброс таймера хода, затем проверки: переход уже идёт, партия кончена,
    /// идёт серия взятий или ждём превращения — во всех этих случаях пауза
    /// не нужна. Отдельно считается, сколько полных ходов осталось до смены:
    /// именно счётчик, а не время, решает, когда показать паузу.
    fn arm_move_twilight(&mut self) {
        // Отсчёт нового хода нужен и в сумерках по ходам, и в классических
        // режимах с включённым таймером хода.
        if self.twilight_by_moves || self.move_timer {
            self.move_left = self.move_time_limit;
        }
        if !self.twilight_on()
            || !self.twilight_by_moves
            || self.is_over()
            || self.trans > 0.0
            || self.chain.is_some()
            || self.pending_promotion.is_some()
        {
            return;
        }
        self.plies_in_phase += 1;
        // Порог фазы: 2N полуходов, а с правилом «фазу заканчивает начинающий»
        // (нечётный порог) — 2N−1: начинающий делает N ходов, второй N−1.
        if self.plies_in_phase >= self.switch_after_plies(self.phase) {
            self.plies_in_phase = 0;
            self.move_twilight_pending = true;
            self.move_twilight_wait = MOVE_TWILIGHT_PAUSE;
        }
    }

    pub fn set_auto_max(&mut self, secs: f32) {
        self.auto_max = secs.clamp(MIN_AUTO_SECS, MAX_PHASE);
    }

    pub fn seed_rng(&mut self, seed: u64) {
        self.seed = seed.max(1);
        self.rng_state = self.seed;
    }

    /// Фигура на клетке, если она есть.
    pub fn piece_at(&self, sq: Square) -> Option<Piece> {
        self.board[sq.1][sq.0]
    }

    // ---------- выбор и ходы ----------

    /// Обработка клика по клетке: выбор, ход или отмена.
    ///
    /// Единая точка входа для мыши: интерфейс не решает, что значит клик,
    /// а передаёт клетку сюда. Логика: во время паузы сумерек и перехода
    /// ходить нельзя, но выбор снимается; в серии взятий клик обязан
    /// продолжить серию; повторный клик по выбранной фигуре отменяет выбор.
    pub fn click(&mut self, sq: Square) {
        // Пауза перед сменой фаз тоже блокирует ввод: иначе игрок успевает
        // сделать лишний ход в старой фазе и счётчик перестаёт быть честным.
        if self.is_locked() || self.twilight_pause() {
            // Ходить во время паузы сумерек и перехода нельзя, но фигуру
            // можно вернуть на место: иначе игрок обязан сделать ход, и
            // фаза удлиняется сверх счётчика.
            if !self.is_over() && self.pending_promotion.is_none() {
                self.deselect();
            }
            return;
        }
        if self.chain.is_some() {
            if let Some(mv) = self.legal.iter().find(|m| m.to == sq).copied() {
                self.apply(mv);
            }
            return;
        }
        if let Some(sel) = self.selected {
            // Повторный клик по взятой фигуре — вернуть её на место.
            if sel == sq {
                self.deselect();
                return;
            }
            if let Some(mv) = self.legal.iter().find(|m| m.to == sq && m.from == sel).copied() {
                self.apply(mv);
                return;
            }
        }
        self.select(sq);
    }

    /// Выбирает фигуру и запоминает её ходы для подсветки.
    ///
    /// Если ходов нет (чужая фигура, пустая клетка, заблокирована), выбор
    /// снимается: клик по пустому полю должен не «залипать», а сбрасывать.
    pub fn select(&mut self, sq: Square) {
        let mv = self.moves_for(sq);
        if mv.is_empty() {
            self.selected = None;
            self.legal.clear();
        } else {
            self.selected = Some(sq);
            self.legal = mv;
        }
    }

    /// Снимает выбор, если он не часть серии взятий.
    ///
    /// В серии (`chain`) снимать нельзя: фигура обязана продолжить бить,
    /// и подсветка должна остаться.
    pub fn deselect(&mut self) {
        if self.chain.is_some() {
            return;
        }
        self.selected = None;
        self.legal.clear();
    }

    /// Ходы конкретной фигуры — для подсветки после клика.
    ///
    /// В шахматах ходы считаются от фигуры, в шашках — из общего списка,
    /// потому что там действуют правила обязательного боя и максимальной
    /// цепочки: отдельная фигура не может «не знать» о них.
    pub fn moves_for(&self, sq: Square) -> Vec<Move> {
        if self.is_locked() {
            return Vec::new();
        }
        match self.piece_at(sq) {
            Some(p) if p.side == self.turn => {}
            _ => return Vec::new(),
        }
        if let Some(c) = self.chain {
            if c != sq {
                return Vec::new();
            }
            return self.checker_captures_from(sq);
        }
        match self.phase {
            Phase::Chess => self.chess_from(sq),
            Phase::Checkers => self
                .checkers_all()
                .into_iter()
                .filter(|m| m.from == sq)
                .collect(),
        }
    }

    /// Все ходы стороны, которая сейчас ходит. Используется ИИ и проверкой
    /// «есть ли ход вообще»; для интерфейса есть `moves_for`.
    pub fn all_moves(&self) -> Vec<Move> {
        match self.phase {
            Phase::Chess => self.chess_all(),
            Phase::Checkers => self.checkers_all(),
        }
    }

    /// Все допустимые ходы в шашечной фазе: одно место правил, чтобы клик
    /// и перебор ходов не расходились.
    ///
    /// Здесь собираются вместе три правила, которые в шашках нельзя
    /// рассматривать по отдельности: серия взятий (`chain`), обязательный
    /// бой и максимальная цепочка. Король — исключение: он бьёт по желанию,
    /// но его взятия всё равно предлагаются, когда бить нечем.
    fn checkers_all(&self) -> Vec<Move> {
        self.checkers_all_inner(false)
    }

    /// Только взятия — ровно те же и в том же порядке, что и взятия из
    /// `all_moves()` (фильтр по `captured`), но без тихих ходов и камней.
    ///
    /// Нужен тихому поиску ИИ (`quiesce`): на каждом листе перебора он
    /// раньше строил все ходы шашек (их в позиции бывает 20–60), а брал из
    /// них два-три взятия. В шашках это была заметная доля времени хода.
    pub fn capture_moves(&self) -> Vec<Move> {
        match self.phase {
            Phase::Chess => self
                .chess_all()
                .into_iter()
                .filter(|m| m.captured.is_some())
                .collect(),
            Phase::Checkers => self.checkers_all_inner(true),
        }
    }

    /// Общее тело `checkers_all`; `only_captures` отключает генерацию тихих
    /// ходов и камней (для `capture_moves`).
    fn checkers_all_inner(&self, only_captures: bool) -> Vec<Move> {
        {
            {
                if let Some(c) = self.chain {
                    let caps = self.checker_captures_from(c);
                    return if self.max_chain {
                        self.only_longest(caps, c)
                    } else {
                        caps
                    };
                }
                if !self.mandatory_capture {
                    let mut moves = if only_captures {
                        Vec::new()
                    } else {
                        self.checker_all_quiet()
                    };
                    moves.extend(self.checker_all_captures());
                    // «Ловушки»: камень — тихий ход, доступен, когда бой
                    // не обязателен (сюда же попадает и случай «бить нечем»).
                    if !only_captures {
                        self.add_stone_moves(&mut moves);
                    }
                    return moves;
                }
                // Обязательный бой — для всех шашек, кроме короля: он бьёт
                // только по желанию. Но если король бьёт, это тоже взятие,
                // поэтому его ходы не «прикалываются», пока бьёт шашка.
                let all = self.checker_all_captures();
                let is_king = |m: &Move| {
                    matches!(board_at(&self.board, m.from).map(|p| p.kind), Some(Kind::King))
                };
                let mut forced: Vec<Move> = all.iter().copied().filter(|m| !is_king(m)).collect();
                let kings: Vec<Move> = all.into_iter().filter(is_king).collect();
                if forced.is_empty() {
                    let mut moves = if only_captures {
                        Vec::new()
                    } else {
                        self.checker_all_quiet()
                    };
                    // Взятия короля необязательны, но доступны.
                    for mv in kings {
                        if !moves.iter().any(|m| m.from == mv.from && m.to == mv.to) {
                            moves.push(mv);
                        }
                    }
                    // «Ловушки»: обязательного боя нет — камень можно
                    // поставить (в ветках с обязательным боем камней нет).
                    if !only_captures {
                        self.add_stone_moves(&mut moves);
                    }
                    return moves;
                }
                // Король под боем: правило «король дороже боя» разрешает
                // увести его вместо обязательного взятия. Иначе игрок
                // обязан бить и теряет короля без выбора.
                if !only_captures && self.king_escape && self.king_under_attack(self.turn) {
                    if let Some(king) = self.king_sq(self.turn) {
                        for mv in self.checker_quiet_from(king) {
                            if !forced.iter().any(|m| m.from == mv.from && m.to == mv.to) {
                                forced.push(mv);
                            }
                        }
                    }
                }
                // «Максимальная цепочка»: длинную серию обходить нельзя.
                let need = if self.max_chain {
                    self.longest_run_from_any().max(1)
                } else {
                    1
                };
                // Взять короля можно всегда: это победа, а не серия, —
                // и «максимум» не должен запрещать такое взятие. Тихий уход
                // короля — тоже не взятие: правило длины серии к нему не
                // относится (иначе «Король уходит» ломался при «Цепочке:
                // максимум»).
                let takes_royal = |m: &Move| {
                    m.captured
                        .and_then(|c| board_at(&self.board, c))
                        .map(|p| p.kind == Kind::King)
                        .unwrap_or(false)
                };
                let policy = ChainPolicy::of(self);
                if self.max_chain && need > 1 {
                    forced.retain(|m| {
                        m.captured.is_none()
                            || takes_royal(m)
                            || 1 + run_after(&self.board, *m, &policy) == need
                    });
                    for mv in kings {
                        if takes_royal(&mv)
                            || 1 + run_after(&self.board, mv, &policy) >= need
                        {
                            forced.push(mv);
                        }
                    }
                } else {
                    forced.extend(kings);
                }
                forced
            }
        }
    }

    /// Применяет ход: двигает фигуру, снимает жертву, ведёт историю и снимок.
    ///
    /// Порядок важен: сначала проверка «не заблокировано», затем взятие
    /// (в шахматах — фигура на клетке назначения, в шашках — на промежуточной),
    /// затем перемещение, затем превращения и обновление статуса.
    /// В шашках серия взятий не передаёт ход — `chain` остаётся, и ходящий
    /// продолжает бить.
    pub fn apply(&mut self, mv: Move) {
        if self.is_locked() {
            return;
        }
        // Ловушка-камень: ход, не двигающий фигуры (`from == to` — точка
        // пересечения). Обычный ход так записать нельзя: from == to у него
        // не бывает, поэтому метка однозначна.
        if mv.from == mv.to {
            self.apply_stone(mv.from);
            return;
        }
        if self.phase == Phase::Chess {
            if let Some(cap) = mv.captured {
                if self
                    .board
                    .get(cap.1)
                    .and_then(|row| row.get(cap.0))
                    .and_then(|p| *p)
                    .map(|p| p.kind == Kind::King)
                    .unwrap_or(false)
                {
                    // В шахматах короля не берут: это шах или мат.
                    return;
                }
            }
        }
        self.move_anim = 0.0;
        self.flip_anim = 1.0;
        self.last_capture = None;
        let from = mv.from;
        let to = mv.to;
        let piece = match self.board[from.1][from.0].take() {
            Some(p) => p,
            None => return,
        };
        let orig_kind = piece.kind;
        let mut captured_info = None;
        // Фигура ушла со стартовой клетки — мина её теперь ловит.
        self.clear_fresh(piece.side, from);

        // «Задержание»: мина защищает свои фигуры. Если враг рубит фигуру,
        // стоявшую на её собственной мине, бьющий сам задержится на клетке
        // приземления (held ставится ниже, после взятия и срабатывания мин).
        let mine_protected_victim = match mv.captured {
            Some(cap) => {
                self.mine_mode == MineMode::Detain
                    && self.traps_active()
                    && self.board[cap.1][cap.0]
                        .map(|v| !mines_masked(&self.go_stones, self.go_unseen, v.side, cap).is_empty())
                        .unwrap_or(false)
            }
            None => false,
        };
        if let Some(cap) = mv.captured {
            if let Some(victim) = self.board[cap.1][cap.0].take() {
                self.clear_fresh(victim.side, cap);
                match piece.side {
                    Side::White => self.captured_by_white += 1,
                    Side::Black => self.captured_by_black += 1,
                }
                if victim.kind == Kind::King {
                    self.royal_captured = Some(victim.side);
                }
                // «Ловушки»: срубленная фигура возвращается владельцу
                // камнями (пешка/шашка — 1, сильная — 2). Это обычное взятие;
                // фигура, снятая миной, камней не даёт — см. `fire_mine_on`.
                let stones = if self.traps_enabled() {
                    let idx = traps::side_idx(victim.side);
                    let v = traps::stone_value(&victim);
                    self.go_pool[idx] = self.go_pool[idx].saturating_add(v);
                    v
                } else {
                    0
                };
                self.capture_log.push(CaptureNote {
                    side: victim.side,
                    kind: victim.kind,
                    damka: victim.is_damka(),
                    stones,
                    mine: false,
                    ply: self.history.len() + 1,
                    sq: cap,
                });
                captured_info = Some((victim.side, victim.kind));
                self.last_capture = Some((cap, victim));
            }
        }

        self.board[to.1][to.0] = Some(piece);
        // «Ловушки»: фигура, вставшая на мину, по режиму `mine_mode` гибнет,
        // разжаловывается или задерживается (король в режиме «для всех» —
        // исключение). Только в шашечной фазе; в шахматной камни «спят».
        let mut mine_hit = MineOutcome::default();
        let mover_died = if self.royal_captured.is_none() && self.traps_active() {
            mine_hit = self.fire_mine_on(to);
            if let Some((_, victim)) = mine_hit.killed.first().copied() {
                // Мина камней не даёт: фигура сгорела вместе с камнями.
                self.capture_log.push(CaptureNote {
                    side: victim.side,
                    kind: victim.kind,
                    damka: victim.is_damka(),
                    stones: 0,
                    mine: true,
                    ply: self.history.len() + 1,
                    sq: to,
                });
                if captured_info.is_none() {
                    // В истории полухода — погибшая фигура: по `captured.is_some()`
                    // считаются ничьи «без взятий», и мина — это взятие.
                    captured_info = Some((piece.side, orig_kind));
                }
            }
            !mine_hit.killed.is_empty()
        } else {
            false
        };
        // «Задержание»: враг, срубивший фигуру на её собственной мине, сам
        // задерживается на клетке приземления. `held` обрывает серию:
        // `checker_captures_from` задержанную фигуру уже не видит.
        if mine_protected_victim && !mover_died && mine_hit.held.is_empty() {
            if let Some(mut q) = self.board[to.1][to.0] {
                if !q.held {
                    q.held = true;
                    self.board[to.1][to.0] = Some(q);
                    mine_hit.held.push((to, q));
                    let idx = traps::side_idx(q.side.other());
                    self.go_caught[idx] = self.go_caught[idx].saturating_add(1);
                }
            }
        }
        // Серия взятий — один ход: подсветка показывает, откуда фигура вышла
        // в начале серии, и куда встала в итоге (как последний ход на chess.com).
        // Продолжение серии узнаём по `chain` (на входе в `apply` он уже стоит).
        let series_from = if self.chain.is_some() {
            self.last_move.map(|(f, _)| f).unwrap_or(from)
        } else {
            from
        };
        self.last_move = Some((series_from, to));
        // Ничья «король против короля»: считаем пустые полуходы.
        self.note_kings_only_ply(captured_info.is_some());
        self.selected = None;
        self.legal.clear();
        self.history.push(MoveRecord {
            side: piece.side,
            kind: orig_kind,
            damka: piece.is_damka(),
            from,
            to,
            captured: captured_info,
            phase: self.phase,
            promo: None,
        });

        // запись хода
        if self.phase == Phase::Checkers {
            if self.pending.is_empty() {
                self.pending = sq_name(from);
            }
            if mv.captured.is_some() {
                self.pending.push('×');
            } else {
                self.pending.push('–');
            }
            self.pending.push_str(&sq_name(to));
        } else {
            let mut s = String::new();
            if self.turn == Side::White {
                self.ply += 1;
                s.push_str(&format!("{}. ", self.ply));
            } else {
                s.push_str(&format!("{}… ", self.ply.max(1)));
            }
            if orig_kind != Kind::Pawn {
                s.push_str(orig_kind.letter());
                s.push(' ');
            }
            s.push_str(&sq_name(from));
            if mv.captured.is_some() {
                s.push('×');
            } else {
                s.push('–');
            }
            s.push_str(&sq_name(to));
            self.pending = s;
        }

        // «Ловушки»: пометка в журнале о том, что мина сделала с фигурой.
        for (_, p) in &mine_hit.demoted {
            if p.kind == Kind::King {
                self.pending.push_str(" (мина: король без дамки)");
            } else {
                self.pending.push_str(" (мина: дамка → шашка)");
            }
        }
        if !mine_hit.held.is_empty() {
            self.pending.push_str(" (мина: задержана)");
        }
        if mover_died {
            // Фигура погибла на мине: ни превращения, ни серии — ход окончен,
            // очередь переходит сопернику (как после обычного хода).
            self.pending.push_str(" (мина)");
            self.push_snapshot();
            self.chain = None;
            self.passes = 0;
            self.turn = self.turn.other();
            self.remember_position();
            self.refresh_status();
            self.arm_move_twilight();
            return;
        }

        if self.royal_captured.is_some() {
            if self.count(Side::White) == 0 || self.count(Side::Black) == 0 {
                // всё равно победа по королю
            }
            self.push_snapshot();
            self.passes = 0;
            // Ход всё равно переходит сопернику: на этом держится оценка
            // «победа/поражение» у ИИ (после победы ход у проигравшего).
            self.turn = self.turn.other();
            self.refresh_status();
            return;
        }

        // Пешка на последнем ряду: по умолчанию сразу ферзь,
        // выбор фигуры включается в настройках.
        if self.phase == Phase::Chess && piece.kind == Kind::Pawn {
            let last = if piece.side == Side::White { 7 } else { 0 };
            if to.1 == last {
                if self.promotion_choice {
                    self.pending_promotion = Some(to);
                    self.promotion_free = false;
                    self.chain = None;
                    self.passes = 0;
                    self.push_snapshot();
                    return;
                }
                let mut queen = piece;
                queen.kind = Kind::Queen;
                self.board[to.1][to.0] = Some(queen);
                self.pending.push_str("=Ф");
            }
        }

        // Шашечная фаза: сначала коронация, затем продолжение серии.
        //
        // Шашка, вставшая на последний ряд, становится дамкой и продолжает
        // серию уже как дамка. Что делать дальше — решает сама серия: если
        // взятие обязательно («Цепочка: максимум»), игрок обязан её завершить;
        // при «Цепочке: любая» он может остановиться сам. Так покрываются оба
        // варианта: закончить ход на дамочном поле или бить дальше уже дамкой.
        if self.phase == Phase::Checkers {
            let mut crowned_now = false;
            if let Some(mut p) = self.board[to.1][to.0] {
                let last = if p.side == Side::White { 7 } else { 0 };
                if to.1 == last && (self.crown_non_pawns || p.kind == Kind::Pawn) {
                    p.crowned = true;
                    self.board[to.1][to.0] = Some(p);
                    self.crowned_flash = Some((to, 1.0));
                    self.pending.push_str(" (дамка)");
                    crowned_now = true;
                }
            }
            // «Превращение завершает ход»: в классических шашках дамка,
            // появившаяся на последнем ряду, не продолжает серию.
            let stop_after_promo =
                crowned_now && self.nature == Nature::Checkers && self.promotion_ends_chain;
            if mv.captured.is_some() && !stop_after_promo {
                let more = self.checker_captures_from(to);
                if !more.is_empty() {
                    self.chain = Some(to);
                    self.selected = Some(to);
                    self.legal = more;
                    self.push_snapshot();
                    return;
                }
            }
        }

        self.push_snapshot();
        self.chain = None;
        self.passes = 0;
        self.turn = self.turn.other();
        self.remember_position();
        self.refresh_status();
        self.arm_move_twilight();
    }

    /// Завершить серию взятий, не продолжая её (когда взятие необязательно).
    /// Завершает серию взятий досрочно, когда взятие необязательно.
    ///
    /// Нужно для правила «бить по желанию»: игрок может остановить цепочку,
    /// и тогда ход переходит сопернику. Счётчик пропусков сбрасывается —
    /// это был осознанный ход, а не вынужденный пас.
    pub fn end_chain(&mut self) {
        if self.chain.is_none() {
            return;
        }
        self.chain = None;
        self.selected = None;
        self.legal.clear();
        self.passes = 0;
        self.turn = self.turn.other();
        self.refresh_status();
        self.arm_move_twilight();
    }

    /// Игрок выбрал фигуру для превращения пешки.
    /// Игрок выбрал фигуру для превращения пешки.
    ///
    /// Допустимы только ферзь, ладья, слон и конь — пешкой или королём
    /// превратиться нельзя. Флаг `promotion_free` означает превращение
    /// после смены фаз: это не ход, и очередь не передаётся.
    pub fn choose_promotion(&mut self, kind: Kind) {
        let Some(sq) = self.pending_promotion else {
            return;
        };
        if !matches!(kind, Kind::Queen | Kind::Rook | Kind::Bishop | Kind::Knight) {
            return;
        }
        self.pending_promotion = None;
        let free = self.promotion_free;
        self.promotion_free = false;
        self.move_anim = 1.0;
        if let Some(mut p) = self.board[sq.1][sq.0] {
            p.kind = kind;
            self.board[sq.1][sq.0] = Some(p);
        }
        if let Some(last) = self.snapshots.last_mut() {
            last.board = self.board;
        }
        if free {
            self.log.push(crate::i18n::logf(
                "{side} — пешка {sq} стала {piece}",
                &[
                    ("side", self.turn.name_log()),
                    ("sq", &sq_name(sq)),
                    ("piece", kind.letter_log()),
                ],
            ));
        } else {
            // Запоминаем выбор в записи хода: по нему лог пишет суффикс
            // `=Ф`/`=К`…, а `--replay` проверяет ход с той же фигурой.
            if let Some(last) = self.history.last_mut() {
                last.promo = Some(kind);
            }
            self.pending.push('=');
            self.pending.push_str(kind.letter());
        }
        self.chain = None;
        self.passes = 0;
        if !free {
            self.turn = self.turn.other();
            self.refresh_status();
            self.arm_move_twilight();
        } else {
            // Превращение после переворота — не ход, но именно теперь
            // решается судьба очереди: если под шахом оказался только что
            // ходивший король, ход передаётся ему (как и без отложенного
            // выбора). Раньше проверка пропадала вместе с ожиданием выбора.
            self.resolve_transition_check();
            self.twilight_flip = true;
            self.refresh_status();
            self.twilight_flip = false;
        }
    }

    /// Один шаг времени партии: анимации, таймеры фаз, пауза сумерек.
    ///
    /// `dt` ограничивается 0.1 с: после подвисания окна большой шаг сделал бы
    /// скачок через несколько состояний, и переход прошёл бы незаметно.
    /// Вызывается каждый кадр интерфейсом; ИИ вызывает его же через
    /// `settle_twilight`, чтобы доиграть переход перед ходом.
    pub fn tick(&mut self, dt: f32) {
        let dt = dt.clamp(0.0, 0.1);
        self.anim += dt;
        if self.move_anim < 1.0 {
            self.move_anim =
                (self.move_anim + dt / self.move_anim_secs.max(0.03)).min(1.0);
        }
        if self.flip_anim < 1.0 {
            self.flip_anim =
                (self.flip_anim + dt / self.move_anim_secs.max(0.03)).min(1.0);
        }
        if self.zone_anim < 1.0 {
            self.zone_anim = (self.zone_anim + dt / ZONE_MORPH_SECS).min(1.0);
            if self.zone_anim >= 1.0 {
                self.zone_anim_cells = 0;
                self.zone_anim_stones = [0, 0];
            }
        }
        if let Some((_, t)) = self.crowned_flash {
            let t = t - dt * 1.6;
            self.crowned_flash = if t > 0.0 {
                self.crowned_flash.map(|(s, _)| (s, t))
            } else {
                None
            };
        }
        if self.paused || self.is_over() || self.pending_promotion.is_some() {
            return;
        }
        // Классические шашки: канонические ничьи.
        if self.nature == Nature::Checkers && !self.is_over() {
            let (wk, wm) = self.kings_men(Side::White);
            let (bk, bm) = self.kings_men(Side::Black);
            let no_cap = self.no_capture_plies();
            let only_kings = wm == 0 && bm == 0;
            let three_vs_one = only_kings && ((wk == 3 && bk == 1) || (wk == 1 && bk == 3));
            let one_vs_one = only_kings && wk == 1 && bk == 1;
            let reason = if (three_vs_one || one_vs_one) && no_cap >= 30 {
                Some("дамки против дамки")
            } else if self.quiet_king_plies() >= 30 {
                Some("15 ходов без взятий")
            } else if self.repetition_count() >= 3 {
                Some("троекратное повторение")
            } else {
                None
            };
            if let Some(reason) = reason {
                self.status = Status::Draw {
                    reason: reason.into(),
                };
                self.end_turn();
                return;
            }
        }
        // Классические шашки: нечем ходить. По умолчанию это поражение,
        // но настройкой «нет хода — ничья» тот же случай закрывается ничьей.
        if self.nature == Nature::Checkers
            && !self.twilight_on()
            && self.phase == Phase::Checkers
            && self.chain.is_none()
            && !self.is_over()
            && self.all_moves().is_empty()
        {
            self.status = if self.no_move_loss {
                Status::Win {
                    side: self.turn.other(),
                    reason: "у соперника нет ходов".into(),
                }
            } else {
                Status::Draw {
                    reason: "нет хода — ничья".into(),
                }
            };
            self.end_turn();
            return;
        }
        // Сначала пропуски: если оба застряли, сумерки выводят из тупика.
        self.auto_pass();
        if self.phase == Phase::Checkers && self.passes >= 2 {
            if self.twilight_on() {
                self.start_rescue_twilight();
            } else {
                // Классические шашки: сменить природу нельзя. По умолчанию
                // тот, чей ход без ходов, проигрывает; с настройкой «ничья» —
                // партия заканчивается вничью.
                self.status = if self.no_move_loss {
                    Status::Win {
                        side: self.turn.other(),
                        reason: "у соперника нет ходов".into(),
                    }
                } else {
                    Status::Draw {
                        reason: "нет хода — ничья".into(),
                    }
                };
                self.end_turn();
            }
            return;
        }
        if self.trans > 0.0 {
            self.trans += dt / TRANS_SECS;
            if self.trans >= 1.0 {
                self.trans = 0.0;
                self.flip_phase();
            }
        } else if self.twilight_on() && self.twilight_by_moves {
            if self.move_twilight_pending
                && self.move_anim >= 1.0
                && self.chain.is_none()
                && self.selected.is_none()
            {
                // Пауза после хода: игрок видит результат до смены игры.
                self.move_twilight_wait -= dt;
                if self.move_twilight_wait <= 0.0 {
                    let may_hold = self.hold_max > 0
                        && self.twilight_hold_secs
                            < MOVE_TWILIGHT_PAUSE * self.hold_max as f32;
                    if self.twilight_should_wait() && may_hold {
                        // Решающий момент: король под боем или шах. Смена
                        // фазы сейчас отменила бы сам смысл хода — ждём,
                        // пока ситуация не разрешится следующим ходом.
                        // Дольше двух отложек подряд держать нельзя.
                        self.twilight_hold_secs += MOVE_TWILIGHT_PAUSE;
                        self.move_twilight_pending = false;
                        self.move_twilight_wait = 0.0;
                        let threshold = (self.phase_len(self.phase) as u16) * 2;
                        self.plies_in_phase = threshold.saturating_sub(1);
                    } else {
                        // Фаза меняется по счёту ходов: обе стороны знают,
                        // сколько полных ходов осталось до смены природы.
                        self.move_twilight_pending = false;
                        self.trans = 0.0001;
                        self.selected = None;
                        self.legal.clear();
                    }
                }
            }
            // Часы хода: по истечении ход переходит противнику. Идут и пока
            // компьютер думает (`phase_hold` держит только часы фазы): время
            // компьютера тает до фиксации его хода, а после хода очередь и
            // часы сразу переходят сопернику.
            if self.trans == 0.0
                && !self.grace_hold()
                && self.move_anim >= 1.0
                && self.chain.is_none()
            {
                self.move_left -= dt;
                if self.move_left <= 0.0 {
                    self.timeout_pass();
                }
            }
        } else if self.twilight_on()
            && !self.phase_hold
            && !self.grace_hold()
            && self.move_anim >= 1.0
            && self.chain.is_none()
        {
            self.phase_left -= dt;
            if self.phase_left <= 0.0 {
                self.phase_left = 0.0;
                // переход ждёт, пока игрок завершит цепочку взятий
                if self.chain.is_none() {
                    if self.twilight_should_wait()
                        && self.twilight_hold_secs < TWILIGHT_HOLD_MAX
                    {
                        // Решающая ситуация: ждём, но не дольше лимита.
                        self.twilight_hold_secs += dt;
                    } else {
                        self.trans = 0.0001;
                        self.selected = None;
                        self.legal.clear();
                    }
                }
            }
        }
        // Классические режимы с включённым таймером хода: по истечении
        // ход переходит противнику — ровно как в сумерках по ходам.
        if !self.twilight_on()
            && self.move_timer
            && !self.paused
            && !self.is_over()
            && self.trans == 0.0
            && !self.grace_hold()
            && self.move_anim >= 1.0
            && self.chain.is_none()
            && self.pending_promotion.is_none()
        {
            self.move_left -= dt;
            if self.move_left <= 0.0 {
                self.timeout_pass();
            }
        }
    }

    /// Ход переходит сопернику по истечении времени хода.
    ///
    /// Один путь для `tick` и для разбора лога (`--replay`): в логе тайм-аут —
    /// не ход, и без этой заметки воспроизведение партии расходилось на первом
    /// же ходе после истечения часов. Событие пишется в `notes` — оно попадёт
    /// в файл лога («Примечания») и в журнал партии.
    pub fn timeout_pass(&mut self) {
        self.turn = self.turn.other();
        self.selected = None;
        self.legal.clear();
        self.move_left = self.move_time_limit;
        self.refresh_status();
        let msg = crate::i18n::log("— время хода истекло: ход переходит противнику").to_string();
        self.log.push(msg.clone());
        if self.log.len() > 240 {
            self.log.remove(0);
        }
        self.notes.push((self.history.len(), msg));
    }

    /// В шашках «нечем ходить» — это пропуск хода, а не поражение.
    /// Если застряли оба, переходим в шахматы без сумерек.
    /// Вынужденный пас в шашках: ходов нет — очередь переходит сопернику.
    ///
    /// Не поражение и не ничья: в этом варианте правил запертая сторона
    /// просто пропускает ход. Два паса подряд означают, что заперты обе —
    /// тогда `tick` запускает спасительные сумерки, чтобы сменить правила.
    fn auto_pass(&mut self) {
        if self.phase != Phase::Checkers
            || self.trans > 0.0
            || self.chain.is_some()
            || self.is_over()
            || self.passes >= 2
        {
            return;
        }
        if !self.all_moves().is_empty() {
            return;
        }
        let side = self.turn;
        self.turn = self.turn.other();
        self.passes = self.passes.saturating_add(1);
        self.selected = None;
        self.legal.clear();
        let name = match side {
            Side::White => crate::i18n::log("белым"),
            Side::Black => crate::i18n::log("чёрным"),
        };
        self.log.push(crate::i18n::logf(
            "— {side} нечем ходить: пропуск",
            &[("side", name)],
        ));
        if self.log.len() > 240 {
            self.log.remove(0);
        }
        self.refresh_status();
    }

    /// Оба соперника не могут ходить в шашках: сумерки запускаются сразу
    /// и временно переводят игру в шахматы, чтобы выйти из тупика.
    /// Спасительные сумерки: обе стороны заперты, ходов нет ни у кого.
    ///
    /// Единственный выход из тупика — сменить природу фигур вне очереди.
    /// Переход запускается так же, как обычный, но без паузы и счётчиков:
    /// это не запланированная смена, а спасение партии.
    fn start_rescue_twilight(&mut self) {
        // В фиксированной природе спасать сумерками нечего.
        if !self.twilight_on() || self.trans > 0.0 {
            return;
        }
        self.phase_left = 0.0;
        self.trans = 0.0001;
        self.selected = None;
        self.legal.clear();
        self.chain = None;
        self.passes = 0;
        self.log.push(
            crate::i18n::log("— в шашках застряли оба: сумерки выводят в шахматы").to_string(),
        );
        if self.log.len() > 240 {
            self.log.remove(0);
        }
    }

    /// Пат в шахматах: не ничья, а повод для сумерек.
    ///
    /// В обычных шахматах пат — ничья, но здесь у игры есть выход: смена
    /// природы меняет правила, и позиция оживает. Поэтому пат запускает
    /// переход и пишется в журнал, а не завершает партию.
    fn start_stalemate_twilight(&mut self) {
        if !self.twilight_on() || self.trans > 0.0 {
            return;
        }
        self.trans = 0.0001;
        self.selected = None;
        self.legal.clear();
        self.chain = None;
        self.log.push(crate::i18n::log("— пат: сумерки продолжают бой").to_string());
        if self.log.len() > 240 {
            self.log.remove(0);
        }
    }

    /// «Ловушки»: отпускает задержанных миной фигур (при переходе в шахматы).
    pub(crate) fn release_held(&mut self) {
        for r in 0..8 {
            for f in 0..8 {
                if let Some(mut p) = self.board[r][f] {
                    if p.held {
                        p.held = false;
                        self.board[r][f] = Some(p);
                    }
                }
            }
        }
    }

    /// Меняет природу фигур: шахматы ↔ шашки.
    ///
    /// Сбрасывается всё временное: выбор, серия взятий, ожидание превращения,
    /// счётчики удержания и пасов. Дальше вызываются проверки перехода
    /// (король под шахом после смены получает право ответить) и коронация
    /// фигур на последнем ряду, если включено «Дамки: все».
    fn flip_phase(&mut self) {
        // Страховка: при фиксированной природе переворота быть не может.
        if !self.twilight_on() {
            self.trans = 0.0;
            return;
        }
        self.phase = self.phase.other();
        // «Ловушки»: задержанные фигуры свободны, как только шашки сменяются
        // шахматами, — задержание длится весь период сумерек (шашечную фазу).
        if self.phase == Phase::Chess {
            self.release_held();
        }
        self.twilight_hold_secs = 0.0;
        self.refresh_phase_timer();
        self.trans = 0.0;
        self.selected = None;
        self.legal.clear();
        self.chain = None;
        self.pending.clear();
        self.pending_promotion = None;
        self.promotion_free = false;
        self.last_capture = None;
        self.move_anim = 1.0;
        self.passes = 0;
        self.plies_in_phase = 0;
        // При переходе в шашки на последнем ряду коронуются: с «Дамки: все»
        // — все фигуры, с «Дамки: пешки» — только пешки. Пешка на последнем
        // ряду становится дамкой всегда: это базовое правило шашек, а не
        // опция (раньше массовая коронация целиком зависела от «Дамки: все»,
        // и пешка на последнем ряду при «Дамки: пешки» оставалась простой).
        // Уже коронованные фигуры (дамки прошлых шашечных фаз) сохраняют
        // корону: она не снимается при переходе в шахматы.
        let mut mass_crowned = false;
        if self.phase == Phase::Checkers && !self.is_over() {
            for r in 0..8 {
                for f in 0..8 {
                    let Some(p) = self.board[r][f] else {
                        continue;
                    };
                    let last = if p.side == Side::White { 7 } else { 0 };
                    if r == last
                        && !p.crowned
                        && (self.crown_non_pawns || p.kind == Kind::Pawn)
                    {
                        let mut d = p;
                        d.crowned = true;
                        self.board[r][f] = Some(d);
                        if self.crown_non_pawns {
                            mass_crowned = true;
                        }
                    }
                }
            }
        }
        if self.phase == Phase::Chess && !self.is_over() {
            self.promote_pawns_after_flip();
        }
        // Принудительная смена фазы, а короли стоят вплотную: позиция в
        // шахматах невозможна, поэтому взятие не отменяется — тот, чей ход,
        // забирает чужого короля.
        if self.phase == Phase::Chess && self.kings_adjacent() {
            self.royal_captured = Some(self.turn.other());
            self.pending_promotion = None;
        }
        // «Ловушки»: при входе в шашечную фазу мины «просыпаются» — в том
        // числе поставленные в прошлую шашечную фазу и спавшие в шахматах.
        if self.phase == Phase::Checkers && self.traps_active() {
            let outcome = self.fire_all_mines();
            let n = outcome.killed.len();
            for (cell, p) in &outcome.killed {
                // Мины при смене фаз: камней пойманные не дают. `ply` — без
                // новой записи истории (переход — не ход), на текущей длине.
                self.capture_log.push(CaptureNote {
                    side: p.side,
                    kind: p.kind,
                    damka: p.is_damka(),
                    stones: 0,
                    mine: true,
                    ply: self.history.len(),
                    sq: *cell,
                });
            }
            if n > 0 {
                // Жертвы мин тают отдельной анимацией `flip_anim` (переход —
                // не ход, `move_anim` прошлого хода не трогаем); запоминаем,
                // с какого места `capture_log` начинаются эти жертвы.
                self.flip_anim_from = self.capture_log.len() - n;
                self.flip_anim = 0.0;
            }
            let d = outcome.demoted.len();
            let h = outcome.held.len();
            if n > 0 || d > 0 || h > 0 {
                if d == 0 && h == 0 {
                    self.log.push(crate::i18n::logf(
                        "— ловушки: мины сработали, снято фигур: {n}",
                        &[("n", &n.to_string())],
                    ));
                } else {
                    self.log.push(crate::i18n::logf(
                        "— ловушки: мины сработали: снято {n}, разжаловано {d}, задержано {h}",
                        &[
                            ("n", &n.to_string()),
                            ("d", &d.to_string()),
                            ("h", &h.to_string()),
                        ],
                    ));
                }
                if self.log.len() > 240 {
                    self.log.remove(0);
                }
            }
        }
        if !self.is_over() && self.pending_promotion.is_none() {
            self.resolve_transition_check();
            self.twilight_flip = true;
            self.refresh_status();
            self.twilight_flip = false;
            if mass_crowned {
                self.log.push(
                    crate::i18n::log("— «Дамки: все»: фигуры на последнем ряду стали дамками")
                        .to_string(),
                );
                if self.log.len() > 240 {
                    self.log.remove(0);
                }
            }
        }
    }

    /// Если после перехода в шахматы под шахом оказался только что
    /// ходивший король, передаём ему ход, чтобы он мог уйти из-под удара,
    /// а не даём сопернику просто «съесть» короля.
    fn resolve_transition_check(&mut self) {
        if self.phase != Phase::Chess
            || self.is_over()
            || self.pending_promotion.is_some()
        {
            return;
        }
        let mover = self.turn;
        if self.in_check(mover.other()) && !self.in_check(mover) {
            self.turn = mover.other();
            // После смены фаз король только что ходившего под шахом — ход
            // снова у него. Пишем в заметки: иначе в логе «два хода подряд»
            // выглядят как ошибка (так и было в партии 20.12).
            let msg = crate::i18n::log(
                "— после смены фаз король под шахом: ход снова у той же стороны",
            )
            .to_string();
            self.log.push(msg.clone());
            if self.log.len() > 240 {
                self.log.remove(0);
            }
            self.notes.push((self.history.len(), msg));
        }
    }

    /// После перехода в шахматы пешка на последнем ряду не должна оставаться
    /// пешкой — она становится ферзём (или выбранной фигурой). То же самое
    /// происходит с пешкой, которая в шашках уже стала дамкой: чип «Пешка-дамка
    /// → ферзь» (по умолчанию включён) повышает её, где бы она ни стояла.
    /// Одну пешку ходящей стороны показываем в диалоге выбора, остальные
    /// автоматически становятся ферзями.
    ///
    /// Это не ход: превращение не передаёт очередь (`promotion_free`).
    /// Если включён выбор фигуры, запоминается клетка и интерфейс спрашивает
    /// игрока; иначе пешка сразу становится ферзём.
    fn promote_pawns_after_flip(&mut self) {
        let mut prompt = None;
        for r in 0..8 {
            for f in 0..8 {
                let Some(p) = self.board[r][f] else {
                    continue;
                };
                if p.kind != Kind::Pawn {
                    continue;
                }
                let last = if p.side == Side::White { 7 } else { 0 };
                // Обычное правило — пешка на последнем ряду. Чип «Пешка-дамка
                // → ферзь» добавляет пешку с короной (дамку) на любой клетке:
                // она уже прошла последний ряд в шашках, значит, заслужила
                // ферзя и в шахматах. При выключенном чипе — только ряд.
                let promoted_by_damka = self.damka_pawn_queen && p.crowned;
                if r != last && !promoted_by_damka {
                    continue;
                }
                let give_choice =
                    self.promotion_choice && p.side == self.turn && prompt.is_none();
                if give_choice {
                    prompt = Some((f, r));
                } else {
                    let mut q = p;
                    q.kind = Kind::Queen;
                    self.board[r][f] = Some(q);
                    self.log.push(crate::i18n::logf(
                        "{side} — пешка {sq} стала ферзём",
                        &[("side", p.side.name_log()), ("sq", &sq_name((f, r)))],
                    ));
                }
            }
        }
        if self.log.len() > 240 {
            self.log.remove(0);
        }
        if let Some(sq) = prompt {
            self.pending_promotion = Some(sq);
            self.promotion_free = true;
            self.selected = None;
            self.legal.clear();
        }
    }

    // ---------- перенос состояния (реконнект) ----------

    /// Полное состояние партии для продолжения после переподключения.
    /// Включает состояние генератора случайности: без него хеши позиций
    /// сторон разъедутся на первой же случайной смене фаз.
    /// Двоичное состояние партии для переподключения в сети.
    ///
    /// Формат: магия `SMST`, версия, флаги правил, таймеры, зерно генератора,
    /// затем доска побайтно. Зерно обязательно: без него после восстановления
    /// стороны разойдутся в случайных автосменах фаз.
    pub fn export_state(&self) -> Vec<u8> {
        let mut b = Vec::with_capacity(300);
        b.extend_from_slice(b"SMST");
        b.push(1); // версия формата
        b.push(match self.phase {
            Phase::Chess => 0,
            Phase::Checkers => 1,
        });
        b.push(match self.turn {
            Side::White => 0,
            Side::Black => 1,
        });
        b.push(self.twilight_by_moves as u8);
        b.push(self.auto_phase as u8);
        b.push(self.mandatory_capture as u8);
        b.push(self.crown_non_pawns as u8);
        b.push(self.promotion_choice as u8);
        b.push(self.promotion_free as u8);
        b.push(self.passes);
        b.push(match self.royal_captured {
            None => 0xFF,
            Some(s) => match s {
                Side::White => 0,
                Side::Black => 1,
            },
        });
        for v in [
            self.phase_left,
            self.phase_total,
            self.chess_len,
            self.checkers_len,
            self.auto_max,
            self.move_time_limit,
            self.move_left,
            self.move_anim_secs,
            self.move_twilight_wait,
        ] {
            b.extend_from_slice(&v.to_le_bytes());
        }
        b.push(self.move_twilight_pending as u8);
        // Сумеречный переход в момент обрыва: обе стороны завершат его
        // одинаково, потому что зерно генератора переносится вместе.
        b.extend_from_slice(&self.trans.to_le_bytes());
        b.extend_from_slice(&self.rng_state.to_le_bytes());
        b.extend_from_slice(&self.ply.to_le_bytes());
        b.extend_from_slice(&(self.captured_by_white as u32).to_le_bytes());
        b.extend_from_slice(&(self.captured_by_black as u32).to_le_bytes());
        for row in &self.board {
            for cell in row {
                match cell {
                    None => b.push(0xFF),
                    Some(p) => {
                        b.push(match p.side {
                            Side::White => 0,
                            Side::Black => 1,
                        });
                        b.push(match p.kind {
                            Kind::Pawn => 0,
                            Kind::King => 1,
                            Kind::Queen => 2,
                            Kind::Rook => 3,
                            Kind::Bishop => 4,
                            Kind::Knight => 5,
                        });
                        b.push(p.crowned as u8);
                    }
                }
            }
        }
        match self.chain {
            None => b.push(0xFF),
            Some(s) => b.push(pack_sq(s)),
        }
        match self.last_move {
            None => {
                b.push(0xFF);
                b.push(0xFF);
            }
            Some((from, to)) => {
                b.push(pack_sq(from));
                b.push(pack_sq(to));
            }
        }
        match self.pending_promotion {
            None => b.push(0xFF),
            Some(s) => b.push(pack_sq(s)),
        }
        b.push(self.max_chain as u8);
        b.push(self.chess_moves);
        b.push(self.checkers_moves);
        b.extend_from_slice(&self.plies_in_phase.to_le_bytes());
        // Добавлено в 0.21.1: старые состояния короче на один байт.
        b.push(self.kings_only_plies);
        // Добавлено в 0.24.0: природа партии. Старые сборки читают состояние
        // без хвоста (у них остаётся гибрид), новые понимают и старый формат.
        b.push(self.nature.as_u8());
        // Добавлено в 0.24.0: «бить только вперёд».
        b.push(self.capture_forward_only as u8);
        b.push(self.no_move_loss as u8);
        b.push(self.promotion_ends_chain as u8);
        // Добавлено в 0.24.5: скрытие подсказки до смены и начальное зерно.
        b.push(self.hide_switch_hint as u8);
        b.extend_from_slice(&self.seed.to_le_bytes());
        // Добавлено в 0.25.0: чип «Пешка-дамка → ферзь».
        b.push(self.damka_pawn_queen as u8);
        // Добавлено в 0.25.0 (прототип): «Ловушки» — флаг, камни, пул,
        // счётчики ловушек. Хвост необязателен: без него всё читается как
        // «выключено» (старые состояния и логи).
        b.push(self.go_traps as u8);
        b.extend_from_slice(&self.go_stones[0].to_le_bytes());
        b.extend_from_slice(&self.go_stones[1].to_le_bytes());
        b.push(self.go_pool[0]);
        b.push(self.go_pool[1]);
        b.extend_from_slice(&self.go_caught[0].to_le_bytes());
        b.extend_from_slice(&self.go_caught[1].to_le_bytes());
        b.extend_from_slice(&self.go_spent[0].to_le_bytes());
        b.extend_from_slice(&self.go_spent[1].to_le_bytes());
        // Недвинутые фигуры на стартовых клетках (0.25.1): без них старые
        // состояния читаются как «никто не отмечен» — мины ведут себя как раньше.
        b.extend_from_slice(&self.go_fresh[0].to_le_bytes());
        b.extend_from_slice(&self.go_fresh[1].to_le_bytes());
        // После 0.25.1: режим мин («для всех» / «антидамка» / «задержание»)
        // и флаги фигур — маски клеток (король без дамки, задержанные).
        // Хвост необязателен: старые состояния читаются как «для всех».
        b.push(self.mine_mode.as_u8());
        let mut bounded_mask: u64 = 0;
        let mut held_mask: u64 = 0;
        for r in 0..8 {
            for f in 0..8 {
                if let Some(p) = self.board[r][f] {
                    let bit = 1u64 << (r * 8 + f);
                    if p.bounded {
                        bounded_mask |= bit;
                    }
                    if p.held {
                        held_mask |= bit;
                    }
                }
            }
        }
        b.extend_from_slice(&bounded_mask.to_le_bytes());
        b.extend_from_slice(&held_mask.to_le_bytes());
        // Далее: «фазу заканчивает начинающий». Хвост необязателен: без него
        // правило выключено (старые состояния читаются как выключенное).
        b.push(self.starter_ends as u8);
        // P1.1 (#39): Sync с историей и счётчиками. Хвост после `starter_ends`
        // необязателен: без него состояние читается как «истории нет».
        // Без истории после реконнекта обнулялись бы счётчики ничьих
        // (`no_capture_plies`, `quiet_king_plies`) и троекратное повторение.
        let kind_u8 = |k: Kind| -> u8 {
            match k {
                Kind::Pawn => 0,
                Kind::King => 1,
                Kind::Queen => 2,
                Kind::Rook => 3,
                Kind::Bishop => 4,
                Kind::Knight => 5,
            }
        };
        let mut ext_flags = 0u8;
        if self.king_escape {
            ext_flags |= 1;
        }
        if self.move_timer {
            ext_flags |= 2;
        }
        b.push(ext_flags);
        b.push(self.draw_plies.min(255) as u8);
        b.push(self.hold_max);
        b.extend_from_slice(&(self.history.len() as u16).to_le_bytes());
        b.extend_from_slice(&(self.position_history.len() as u16).to_le_bytes());
        for m in &self.history {
            b.push(match m.side {
                Side::White => 0,
                Side::Black => 1,
            });
            b.push(kind_u8(m.kind));
            b.push(m.damka as u8);
            b.push(pack_sq(m.from));
            b.push(pack_sq(m.to));
            match m.captured {
                None => {
                    b.push(0xFF);
                    b.push(0xFF);
                }
                Some((s, k)) => {
                    b.push(match s {
                        Side::White => 0,
                        Side::Black => 1,
                    });
                    b.push(kind_u8(k));
                }
            }
            b.push(match m.phase {
                Phase::Chess => 0,
                Phase::Checkers => 1,
            });
        }
        for k in &self.position_history {
            b.extend_from_slice(&k.to_le_bytes());
        }
        // 0.26.1: «Ловушки соперника: скрыты». Байт в самом конце хвоста:
        // старые состояния без него читаются как «видны».
        b.push(self.traps_hidden as u8);
        // 0.26.3: выбранная при превращении фигура — по байту на запись хода
        // (0 — без выбора, 1..4 — ферзь/ладья/слон/конь). Старые состояния
        // без этих байтов читаются как «без выбора».
        for m in &self.history {
            b.push(match m.promo {
                Some(Kind::Queen) => 1,
                Some(Kind::Rook) => 2,
                Some(Kind::Bishop) => 3,
                Some(Kind::Knight) => 4,
                _ => 0,
            });
        }
        b
    }

    /// Применяет переданное состояние. false — данные повреждены.
    /// Восстанавливает партию из `export_state`. false — данные битые.
    ///
    /// После разбора поля перезаписываются, а затем вызывается
    /// `refresh_status` и делается снимок: иначе восстановленная партия
    /// не попала бы в разбор и не знала бы, закончена ли она.
    pub fn import_state(&mut self, data: &[u8]) -> bool {
        let Some(st) = parse_game_state(data) else {
            return false;
        };
        self.phase = st.phase;
        self.nature = st.nature;
        self.capture_forward_only = st.capture_forward_only;
        self.no_move_loss = st.no_move_loss;
        self.promotion_ends_chain = st.promotion_ends_chain;
        self.hide_switch_hint = st.hide_switch_hint;
        self.seed = st.seed;
        self.damka_pawn_queen = st.damka_pawn_queen;
        self.go_traps = st.go_traps;
        self.go_stones = st.go_stones;
        self.go_pool = st.go_pool;
        self.go_caught = st.go_caught;
        self.go_spent = st.go_spent;
        self.go_fresh = st.go_fresh;
        self.starter_ends = st.starter_ends;
        self.mine_mode = st.mine_mode;
        self.traps_hidden = st.traps_hidden;
        // P1.1 (#39): история и счётчики ничьих переживают Sync/реконнект.
        self.king_escape = st.king_escape;
        self.move_timer = st.move_timer;
        self.draw_plies = st.draw_plies;
        self.hold_max = st.hold_max;
        self.history = st.history;
        self.position_history = st.position_history;
        self.turn = st.turn;
        self.board = st.board;
        self.twilight_by_moves = st.twilight_by_moves;
        self.auto_phase = st.auto_phase;
        self.mandatory_capture = st.mandatory_capture;
        self.crown_non_pawns = st.crown_non_pawns;
        self.promotion_choice = st.promotion_choice;
        self.promotion_free = st.promotion_free;
        self.max_chain = st.max_chain;
        self.chess_moves = st.chess_moves;
        self.checkers_moves = st.checkers_moves;
        self.plies_in_phase = st.plies_in_phase;
        self.kings_only_plies = st.kings_only_plies;
        self.passes = st.passes;
        self.royal_captured = st.royal_captured;
        self.phase_left = st.phase_left;
        self.phase_total = st.phase_total;
        self.chess_len = st.chess_len;
        self.checkers_len = st.checkers_len;
        self.auto_max = st.auto_max;
        self.move_time_limit = st.move_time_limit;
        self.move_left = st.move_left;
        self.move_anim_secs = st.move_anim_secs;
        self.move_twilight_wait = st.move_twilight_wait;
        self.move_twilight_pending = st.move_twilight_pending;
        self.rng_state = st.rng_state;
        self.ply = st.ply;
        self.captured_by_white = st.captured_by_white;
        self.captured_by_black = st.captured_by_black;
        self.chain = st.chain;
        self.last_move = st.last_move;
        self.pending_promotion = st.pending_promotion;
        self.trans = st.trans;
        self.selected = None;
        self.legal.clear();
        self.pending.clear();
        // Журнал снятий — локальная история (в сеть не входит): после
        // синхронизации начинаем заново; срубленные до неё, как и раньше,
        // достраиваются по `history`.
        self.capture_log.clear();
        self.flip_anim = 1.0;
        self.flip_anim_from = 0;
        self.zone_anim = 1.0;
        self.zone_anim_cells = 0;
        self.zone_anim_stones = [0, 0];
        self.anim = 0.0;
        self.move_anim = 1.0;
        self.crowned_flash = None;
        self.last_capture = None;
        self.refresh_status();
        self.push_snapshot();
        true
    }

    /// Пересчитывает статус партии: победа, шах, ничья или игра.
    ///
    /// Проверки идут от самого необратимого к самому частому: сначала
    /// съеденный король, затем отсутствие фигур у соперника, потом мат,
    /// пат/ничьи и только в конце — шах. Порядок важен: съеденный король
    /// в шашках не должен превращаться в «шах».
    fn refresh_status(&mut self) {
        if let Some(loser) = self.royal_captured {
            self.status = Status::Win {
                side: loser.other(),
                reason: "король взят".into(),
            };
            self.end_turn();
            return;
        }
        // «Истребление фигур»: у какой-то стороны не осталось фигур. Раньше
        // проверялась только сторона, которая только что ходила; мина при
        // входе в шашечную фазу может снять фигуры у любой из сторон, поэтому
        // смотрим обе (если пусто у обеих — победа белых, как и раньше).
        for loser in [Side::White, Side::Black] {
            if self.count(loser) == 0 {
                self.status = Status::Win {
                    side: loser.other(),
                    reason: "у соперника не осталось фигур".into(),
                };
                self.end_turn();
                return;
            }
        }
        let moves = self.all_moves();
        // Мат важнее любых ничьих: предохранитель не должен «съесть» победу.
        let mate = self.phase == Phase::Chess && moves.is_empty() && self.in_check(self.turn);
        if !mate {
            // Два короля не могут зажать друг друга: в шашках они к тому же
            // стоят на разных диагоналях, а в шахматах микрошагами не загнать
            // в угол. После пустого полухода каждого — ничья.
            if self.kings_only() && self.kings_only_plies >= 2 && !self.king_capture_possible() {
                self.status = Status::Draw {
                    reason: "король против короля".into(),
                };
                self.end_turn();
                return;
            }
            // Одинокий король против короля и одной фигуры: добить нельзя,
            // и через 10 полуходов без взятий объявляем ничью. В «Ловушках го»
            // одинокий король может поймать сильную фигуру миной — авто-ничья
            // тут отбирала бы победу, поэтому правило не действует.
            if self.lone_king_endgame()
                && self.no_capture_plies() >= self.draw_plies
                && !self.traps_enabled()
            {
                self.status = Status::Draw {
                    reason: "нет взятий".into(),
                };
                self.end_turn();
                return;
            }
        }
        match self.phase {
            Phase::Chess => {
                let checked = self.in_check(self.turn);
                if moves.is_empty() {
                    if checked {
                        // Мат, открывшийся сразу после смены фазы, — следствие
                        // сумерек: последний ход был в прежней игре.
                        let reason = if self.twilight_flip {
                            "мат после сумерек"
                        } else {
                            "мат"
                        };
                        self.status = Status::Win {
                            side: self.turn.other(),
                            reason: reason.into(),
                        };
                    } else if self.twilight_on() {
                        // Гибрид: пат — не ничья, сумерки переводят бой в шашки.
                        self.status = Status::Playing;
                        self.start_stalemate_twilight();
                    } else {
                        // Классические шахматы: пат — ничья, как и положено.
                        self.status = Status::Draw {
                            reason: "пат".into(),
                        };
                    }
                } else if checked {
                    self.status = Status::Check(self.turn);
                } else {
                    self.status = Status::Playing;
                }
            }
            Phase::Checkers => {
                // Нет ходов — не поражение: ход просто переходит сопернику.
                // Этим занимается tick().
                self.status = Status::Playing;
            }
        }
        let checked = matches!(self.status, Status::Check(_));
        self.end_turn();
        if checked {
            if let Some(last) = self.log.last_mut() {
                if !last.ends_with('+') {
                    last.push('+');
                }
            }
        }
    }

    /// Дописывает накопленную строку хода в журнал и держит размер 240.
    ///
    /// Строка собирается в `pending` по частям (ход, взятие, шах), а в журнал
    /// попадает целиком в конце — иначе в логе оказались бы обрывки.
    /// Ограничение 240 строк не даёт журналу расти бесконечно в долгой партии.
    fn end_turn(&mut self) {
        if self.pending.is_empty() {
            return;
        }
        let line = std::mem::take(&mut self.pending);
        self.log.push(line);
        if self.log.len() > 240 {
            self.log.remove(0);
        }
    }

    // ---------- шахматы ----------

    /// Все ходы стороны в шахматной фазе.
    fn chess_all(&self) -> Vec<Move> {
        let mut out = Vec::new();
        for r in 0..8 {
            for f in 0..8 {
                if let Some(p) = self.board[r][f] {
                    if p.side == self.turn {
                        out.extend(self.chess_from((f, r)));
                    }
                }
            }
        }
        out
    }

    /// Псевдолегальные ходы шахматной фигуры — без проверки, что король
    /// останется в безопасности.
    ///
    /// Сначала собираются все ходы по геометрии фигуры, затем `king_safe`
    /// отбрасывает те, после которых свой король под боем. Разделение нужно,
    /// потому что проверка безопасности дорогая, а геометрия простая.
    fn chess_from(&self, sq: Square) -> Vec<Move> {
        let p = match self.piece_at(sq) {
            Some(p) if p.side == self.turn => p,
            _ => return Vec::new(),
        };
        let (f, r) = (sq.0 as i32, sq.1 as i32);
        let mut pseudo: Vec<Move> = Vec::new();

        match p.kind {
            Kind::Pawn => {
                let dir = p.side.forward();
                let start_rank = if p.side == Side::White { 1 } else { 6 };
                if self.empty_i(f, r + dir) {
                    push_move(&mut pseudo, sq, (f, r + dir), None);
                    if r == start_rank && self.empty_i(f, r + 2 * dir) {
                        push_move(&mut pseudo, sq, (f, r + 2 * dir), None);
                    }
                }
                for dx in [-1, 1] {
                    if let Some(v) = self.at_i(f + dx, r + dir) {
                        if v.side != p.side && v.kind != Kind::King {
                            push_move(&mut pseudo, sq, (f + dx, r + dir), Some((f + dx, r + dir)));
                        }
                    }
                }
            }
            Kind::Knight => {
                for (dx, dy) in KNIGHT {
                    if self.inb(f + dx, r + dy) {
                        match self.at_i(f + dx, r + dy) {
                            None => push_move(&mut pseudo, sq, (f + dx, r + dy), None),
                            Some(v) if v.side != p.side && v.kind != Kind::King => {
                                push_move(&mut pseudo, sq, (f + dx, r + dy), Some((f + dx, r + dy)))
                            }
                            _ => {}
                        }
                    }
                }
            }
            Kind::King => {
                for (dx, dy) in KING {
                    if self.inb(f + dx, r + dy) {
                        match self.at_i(f + dx, r + dy) {
                            None => push_move(&mut pseudo, sq, (f + dx, r + dy), None),
                            Some(v) if v.side != p.side && v.kind != Kind::King => {
                                push_move(&mut pseudo, sq, (f + dx, r + dy), Some((f + dx, r + dy)))
                            }
                            _ => {}
                        }
                    }
                }
            }
            Kind::Bishop | Kind::Rook | Kind::Queen => {
                let dirs: &[(i32, i32)] = match p.kind {
                    Kind::Bishop => &DIAG,
                    Kind::Rook => &ORTHO,
                    _ => &ALL8,
                };
                for (dx, dy) in dirs {
                    let (mut x, mut y) = (f + dx, r + dy);
                    while self.inb(x, y) {
                        match self.at_i(x, y) {
                            None => {
                                push_move(&mut pseudo, sq, (x, y), None);
                                x += dx;
                                y += dy;
                            }
                            Some(v) => {
                                if v.side != p.side && v.kind != Kind::King {
                                    push_move(&mut pseudo, sq, (x, y), Some((x, y)));
                                }
                                break;
                            }
                        }
                    }
                }
            }
        }

        pseudo
            .into_iter()
            .filter(|m| self.king_safe(self.turn, m))
            .collect()
    }

    /// Останется ли король стороны в безопасности после хода.
    ///
    /// Ход проигрывается на копии доски, затем ищется король и проверяется,
    /// не атакован ли он. В шашечной фазе не используется: там своя логика
    /// через `move_leaves_king_attacked` в ИИ и обязательный бой.
    fn king_safe(&self, side: Side, mv: &Move) -> bool {
        let mut b = self.board;
        let piece = match b[mv.from.1][mv.from.0].take() {
            Some(p) => p,
            None => return false,
        };
        if let Some(cap) = mv.captured {
            b[cap.1][cap.0] = None;
        }
        b[mv.to.1][mv.to.0] = Some(piece);
        match find_king(&b, side) {
            Some(k) => !attacked(&b, k, side.other()),
            None => true,
        }
    }

    // ---------- шашки ----------

    /// Все взятия стороны в шашечной фазе.
    fn checker_all_captures(&self) -> Vec<Move> {
        let mut out = Vec::new();
        for r in 0..8 {
            for f in 0..8 {
                if let Some(p) = self.board[r][f] {
                    if p.side == self.turn {
                        out.extend(self.checker_captures_from((f, r)));
                    }
                }
            }
        }
        out
    }

    /// Взятия конкретной фигуры в шашках.
    ///
    /// Дамка (и король) летит по диагонали до первой фигуры, затем проверяет
    /// свободное поле за ней; простая шашка — только на соседнюю клетку.
    /// Серия продолжается, пока есть взятия, поэтому функция вызывается
    /// рекурсивно из `checker_all` при активной цепочке.
    fn checker_captures_from(&self, sq: Square) -> Vec<Move> {
        let p = match self.piece_at(sq) {
            Some(p) if p.side == self.turn => p,
            _ => return Vec::new(),
        };
        // Задержанная миной фигура до смены фаз не ходит и не бьёт.
        if p.held {
            return Vec::new();
        }
        let (f, r) = (sq.0 as i32, sq.1 as i32);
        let mut out = Vec::new();
        // Король в шашках — сильная фигура: бьёт как дамка (если не разжалован).
        if p.flies() {
            for (dx, dy) in DIAG {
                let (mut x, mut y) = (f + dx, r + dy);
                while self.inb(x, y) && self.empty_i(x, y) {
                    x += dx;
                    y += dy;
                }
                if !self.inb(x, y) {
                    continue;
                }
                let victim = match self.at_i(x, y) {
                    Some(v) => v,
                    None => continue,
                };
                if victim.side == p.side {
                    continue;
                }
                // Короля дамка (и король) берёт наступлением на его клетку:
                // на краю доски за королём нет поля приземления, и без этого
                // правила край был бы для него неприступной крепостью.
                if victim.kind == Kind::King {
                    push_move(&mut out, sq, (x, y), Some((x, y)));
                }
                let (mut lx, mut ly) = (x + dx, y + dy);
                while self.inb(lx, ly) && self.empty_i(lx, ly) {
                    push_move(&mut out, sq, (lx, ly), Some((x, y)));
                    lx += dx;
                    ly += dy;
                }
            }
        } else {
            for (dx, dy) in DIAG {
                // Опция «бить только вперёд»: назад простая шашка не бьёт.
                if self.capture_forward_only && dy != p.side.forward() {
                    continue;
                }
                let (vx, vy) = (f + dx, r + dy);
                let (lx, ly) = (f + 2 * dx, r + 2 * dy);
                if !self.inb(lx, ly) {
                    continue;
                }
                if let Some(victim) = self.at_i(vx, vy) {
                    if victim.side != p.side && self.empty_i(lx, ly) {
                        push_move(&mut out, sq, (lx, ly), Some((vx, vy)));
                    }
                }
            }
        }
        out
    }

    /// Самая длинная серия взятий, доступная стороне, которая ходит.
    /// Самая длинная серия взятий, доступная любым фигурам, кроме короля.
    ///
    /// Король исключён намеренно: правило максимальной цепочки на него
    /// не распространяется, он бьёт по желанию.
    fn longest_run_from_any(&self) -> usize {
        let policy = ChainPolicy::of(self);
        let mut best = 0;
        for r in 0..8 {
            for f in 0..8 {
                if let Some(p) = self.board[r][f] {
                    if p.side == self.turn && p.kind != Kind::King {
                        let run = max_capture_run(&self.board, (f, r), 0, &policy);
                        if run > best {
                            best = run;
                        }
                    }
                }
            }
        }
        best
    }

    /// Оставить только продолжения, ведущие к самой длинной серии из `from`.
    /// Оставляет только ходы, дающие максимальную серию взятий.
    ///
    /// Проверка идёт по длине серии после каждого хода: если вариантов
    /// несколько, все они остаются допустимыми — правило требует максимум
    /// длины, а не конкретный путь.
    fn only_longest(&self, caps: Vec<Move>, from: Square) -> Vec<Move> {
        let policy = ChainPolicy::of(self);
        let need = max_capture_run(&self.board, from, 0, &policy);
        if need <= 1 {
            return caps;
        }
        caps.into_iter()
            .filter(|m| {
                // Взятие чужого короля — победа, а не серия: его можно
                // сделать и коротким путём.
                let takes_royal = m
                    .captured
                    .and_then(|c| board_at(&self.board, c))
                    .map(|p| p.kind == Kind::King)
                    .unwrap_or(false);
                takes_royal || 1 + run_after(&self.board, *m, &policy) == need
            })
            .collect()
    }

    fn checker_all_quiet(&self) -> Vec<Move> {
        let mut out = Vec::new();
        for r in 0..8 {
            for f in 0..8 {
                if let Some(p) = self.board[r][f] {
                    if p.side == self.turn {
                        out.extend(self.checker_quiet_from((f, r)));
                    }
                }
            }
        }
        out
    }

    /// Тихие ходы конкретной фигуры в шашках.
    ///
    /// Все фигуры ходят по диагонали; дамка и король — на любое расстояние,
    /// остальные — на одну клетку. Простые шашки могут и назад: в этом
    /// варианте правил «назад нельзя» не действует.
    fn checker_quiet_from(&self, sq: Square) -> Vec<Move> {
        let p = match self.piece_at(sq) {
            Some(p) if p.side == self.turn => p,
            _ => return Vec::new(),
        };
        // Задержанная миной фигура до смены фаз не ходит.
        if p.held {
            return Vec::new();
        }
        let (f, r) = (sq.0 as i32, sq.1 as i32);
        let mut out = Vec::new();
        // Король в шашках ходит как дамка — пока не разжалован миной.
        if p.flies() {
            for (dx, dy) in DIAG {
                let (mut x, mut y) = (f + dx, r + dy);
                while self.inb(x, y) && self.empty_i(x, y) {
                    push_move(&mut out, sq, (x, y), None);
                    x += dx;
                    y += dy;
                }
            }
        } else if self.nature == Nature::Checkers {
            // «Только шашки» — русские шашки: простая идёт вперёд,
            // а бьёт в любую сторону (это ниже, в шашечных взятиях).
            let dy = p.side.forward();
            for dx in [-1, 1] {
                if self.empty_i(f + dx, r + dy) {
                    push_move(&mut out, sq, (f + dx, r + dy), None);
                }
            }
        } else {
            // Гибрид: простая шашка ходит по диагонали и вперёд, и назад.
            for dy in [-1, 1] {
                for dx in [-1, 1] {
                    if self.empty_i(f + dx, r + dy) {
                        push_move(&mut out, sq, (f + dx, r + dy), None);
                    }
                }
            }
        }
        out
    }

    // ---------- вспомогательное ----------

    fn inb(&self, f: i32, r: i32) -> bool {
        (0..8).contains(&f) && (0..8).contains(&r)
    }

    fn at_i(&self, f: i32, r: i32) -> Option<Piece> {
        if self.inb(f, r) {
            self.board[r as usize][f as usize]
        } else {
            None
        }
    }

    fn empty_i(&self, f: i32, r: i32) -> bool {
        self.inb(f, r) && self.board[r as usize][f as usize].is_none()
    }

    /// Разница материала: плюс — в пользу белых, минус — чёрных.
    ///
    /// Считается по шахматной шкале `Kind::material`, поэтому в шашках
    /// значение условное: король в этой шкале весит ноль, а дамка — вес
    /// своей шахматной фигуры. Для оценки ИИ есть отдельная функция
    /// в `ai.rs`, здесь — только грубая сводка для интерфейса.
    pub fn material_diff(&self) -> i32 {
        let mut white = 0;
        let mut black = 0;
        for row in self.board.iter() {
            for cell in row.iter() {
                if let Some(p) = cell {
                    let v = p.kind.material();
                    match p.side {
                        Side::White => white += v,
                        Side::Black => black += v,
                    }
                }
            }
        }
        white - black
    }
}

/// Зеркало позиции для проверок симметрии: вертикальный переворот доски
/// (`ряд r -> 7-r`), обмен цветов фигур, камней и счётчиков и смена очереди.
///
/// Инвариант: оценка белых в зеркале равна минус оценке исходной позиции,
/// а полный поиск с тем же зерном возвращает зеркальный ход.
#[cfg(test)]
impl Game {
    pub(crate) fn mirrored(&self) -> Game {
        let flip_sq = |sq: Square| -> Square { (sq.0, 7 - sq.1) };
        let flip_vertex = |v: usize| -> usize {
            let n = crate::traps::N;
            let (row, col) = (v / n, v % n);
            (n - 1 - row) * n + col
        };
        let flip_mask7 = |mask: u64| -> u64 {
            let mut out = 0u64;
            for v in 0..crate::traps::VERTICES {
                if mask & (1u64 << v) != 0 {
                    out |= 1u64 << flip_vertex(v);
                }
            }
            out
        };
        let flip_mask8 = |mask: u64| -> u64 {
            let mut out = 0u64;
            for r in 0..8 {
                for f in 0..8 {
                    if mask & (1u64 << (r * 8 + f)) != 0 {
                        out |= 1u64 << ((7 - r) * 8 + f);
                    }
                }
            }
            out
        };
        let flip_piece = |mut p: Piece| -> Piece {
            p.side = p.side.other();
            p
        };
        // Ход-камень записан точкой (i,j) в 1..=7 (from == to); обычный ход —
        // клетками доски 0..=7.
        let is_stone_sq = |sq: Square| crate::traps::vertex_of_sq(sq).is_some();
        let flip_stone_sq = |sq: Square| -> Square {
            let v = crate::traps::vertex_of_sq(sq).expect("точка камня");
            crate::traps::vertex_sq(flip_vertex(v))
        };
        let flip_move = |mv: Move| -> Move {
            if mv.from == mv.to && is_stone_sq(mv.from) {
                let sq = flip_stone_sq(mv.from);
                Move {
                    from: sq,
                    to: sq,
                    captured: None,
                }
            } else {
                Move {
                    from: flip_sq(mv.from),
                    to: flip_sq(mv.to),
                    captured: mv.captured.map(flip_sq),
                }
            }
        };
        let flip_pair = |pair: Option<(Square, Square)>| -> Option<(Square, Square)> {
            pair.map(|(a, b)| {
                if a == b && is_stone_sq(a) {
                    let sq = flip_stone_sq(a);
                    (sq, sq)
                } else {
                    (flip_sq(a), flip_sq(b))
                }
            })
        };

        let mut g = self.clone();
        let mut board: Board = [[None; 8]; 8];
        for (r, row) in self.board.iter().enumerate() {
            for (f, cell) in row.iter().enumerate() {
                if let Some(p) = cell {
                    board[7 - r][f] = Some(flip_piece(*p));
                }
            }
        }
        g.board = board;
        g.turn = self.turn.other();
        g.status = match &self.status {
            Status::Win { side, reason } => Status::Win {
                side: side.other(),
                reason: reason.clone(),
            },
            Status::Check(side) => Status::Check(side.other()),
            other => other.clone(),
        };
        g.selected = self.selected.map(flip_sq);
        g.legal = self.legal.iter().copied().map(flip_move).collect();
        g.chain = self.chain.map(flip_sq);
        g.last_move = flip_pair(self.last_move);
        g.last_capture = self.last_capture.map(|(sq, p)| (flip_sq(sq), flip_piece(p)));
        g.crowned_flash = self.crowned_flash.map(|(sq, t)| (flip_sq(sq), t));
        g.captured_by_white = self.captured_by_black;
        g.captured_by_black = self.captured_by_white;
        g.pending_promotion = self.pending_promotion.map(flip_sq);
        g.go_stones = [
            flip_mask7(self.go_stones[1]),
            flip_mask7(self.go_stones[0]),
        ];
        g.go_pool = [self.go_pool[1], self.go_pool[0]];
        g.go_caught = [self.go_caught[1], self.go_caught[0]];
        g.go_spent = [self.go_spent[1], self.go_spent[0]];
        g.go_fresh = [
            flip_mask8(self.go_fresh[1]),
            flip_mask8(self.go_fresh[0]),
        ];
        g.go_unseen = [self.go_unseen[1], self.go_unseen[0]];
        g.royal_captured = self.royal_captured.map(Side::other);
        g.history = self
            .history
            .iter()
            .map(|rec| {
                let mv = flip_move(Move {
                    from: rec.from,
                    to: rec.to,
                    captured: None,
                });
                MoveRecord {
                    side: rec.side.other(),
                    kind: rec.kind,
                    damka: rec.damka,
                    from: mv.from,
                    to: mv.to,
                    captured: rec.captured.map(|(s, k)| (s.other(), k)),
                    phase: rec.phase,
                    promo: rec.promo,
                }
            })
            .collect();
        g.snapshots = self
            .snapshots
            .iter()
            .map(|s| {
                let mut sboard: Board = [[None; 8]; 8];
                for (r, row) in s.board.iter().enumerate() {
                    for (f, cell) in row.iter().enumerate() {
                        if let Some(p) = cell {
                            sboard[7 - r][f] = Some(flip_piece(*p));
                        }
                    }
                }
                Snapshot {
                    board: sboard,
                    turn: s.turn.other(),
                    phase: s.phase,
                    last_move: flip_pair(s.last_move),
                    last_capture: s.last_capture.map(|(sq, p)| (flip_sq(sq), flip_piece(p))),
                    go_traps: s.go_traps,
                    go_stones: [
                        flip_mask7(s.go_stones[1]),
                        flip_mask7(s.go_stones[0]),
                    ],
                    go_pool: [s.go_pool[1], s.go_pool[0]],
                }
            })
            .collect();
        // Ключи повторов привязаны к исходной раскладке; для зеркала их
        // пришлось бы пересчитывать из позиций, которых в истории нет.
        g.position_history.clear();
        g
    }
}

const KNIGHT: [(i32, i32); 8] = [
    (1, 2),
    (2, 1),
    (2, -1),
    (1, -2),
    (-1, -2),
    (-2, -1),
    (-2, 1),
    (-1, 2),
];

const KING: [(i32, i32); 8] = [
    (1, 1),
    (1, 0),
    (1, -1),
    (0, 1),
    (0, -1),
    (-1, 1),
    (-1, 0),
    (-1, -1),
];

const DIAG: [(i32, i32); 4] = [(1, 1), (1, -1), (-1, 1), (-1, -1)];
const ORTHO: [(i32, i32); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];
const ALL8: [(i32, i32); 8] = [
    (1, 0),
    (-1, 0),
    (0, 1),
    (0, -1),
    (1, 1),
    (1, -1),
    (-1, 1),
    (-1, -1),
];

fn push_move(out: &mut Vec<Move>, from: Square, to: (i32, i32), cap: Option<(i32, i32)>) {
    out.push(Move {
        from,
        to: (to.0 as usize, to.1 as usize),
        captured: cap.map(|(f, r)| (f as usize, r as usize)),
    });
}

/// Клетка в шахматной нотации: `(4, 0)` → `e1`.
///
/// Ряд печатается со сдвигом на единицу, потому что на доске он с нуля,
/// а в нотации — с единицы.
pub fn sq_name(sq: Square) -> String {
    let file = (b'a' + sq.0 as u8) as char;
    format!("{}{}", file, sq.1 + 1)
}

/// Ищет короля стороны линейным обходом доски.
///
/// Возвращает None, если короля нет: в шашках его могли съесть, и это
/// не ошибка, а состояние партии.
fn find_king(b: &Board, side: Side) -> Option<Square> {
    for (r, row) in b.iter().enumerate() {
        for (f, cell) in row.iter().enumerate() {
            if let Some(p) = cell {
                if p.side == side && p.kind == Kind::King {
                    return Some((f, r));
                }
            }
        }
    }
    None
}

/// Атакует ли фигура `p` клетку `target` по геометрии хода.
///
/// Это не «может ли пойти»: пешка атакует по диагонали вперёд независимо
/// от того, занята клетка или нет. Нужна для шаха и для проверки, что король
/// после хода не окажется под боем. Ладья/слон/ферзь проверяют, что путь
/// между ними и целью пуст — иначе шах «сквозь фигуры» был бы ложным.
fn piece_attacks(b: &Board, from: Square, p: Piece, target: Square) -> bool {
    if from == target {
        return false;
    }
    let (f, r) = (from.0 as i32, from.1 as i32);
    let (tf, tr) = (target.0 as i32, target.1 as i32);
    let dx = tf - f;
    let dy = tr - r;
    match p.kind {
        Kind::Pawn => {
            dy == p.side.forward() && dx.abs() == 1
        }
        Kind::Knight => KNIGHT.contains(&(dx, dy)),
        Kind::King => dx.abs() <= 1 && dy.abs() <= 1,
        Kind::Bishop | Kind::Rook | Kind::Queen => {
            let diag = dx.abs() == dy.abs() && dx != 0;
            let ortho = (dx == 0) != (dy == 0);
            let ok = match p.kind {
                Kind::Bishop => diag,
                Kind::Rook => ortho,
                _ => diag || ortho,
            };
            if !ok {
                return false;
            }
            let sx = dx.signum();
            let sy = dy.signum();
            let mut x = f + sx;
            let mut y = r + sy;
            while (x, y) != (tf, tr) {
                if b[y as usize][x as usize].is_some() {
                    return false;
                }
                x += sx;
                y += sy;
            }
            true
        }
    }
}

/// Атакована ли клетка стороной `by` хоть какой-нибудь фигурой.
///
/// Проверяются пешки (единственная асимметричная фигура), затем остальные
/// фигуры по кругу. Для дальнобойных важно, что `piece_attacks` проверяет
/// пустоту пути: иначе ладья «атаковала» бы сквозь свою же пешку.
fn attacked(b: &Board, sq: Square, by: Side) -> bool {
    let (f, r) = (sq.0 as i32, sq.1 as i32);
    let pd = by.forward();

    // пешки
    for dx in [-1, 1] {
        if let Some(p) = at_b(b, f + dx, r - pd) {
            if p.side == by && p.kind == Kind::Pawn {
                return true;
            }
        }
    }
    // кони
    for (dx, dy) in KNIGHT {
        if let Some(p) = at_b(b, f + dx, r + dy) {
            if p.side == by && p.kind == Kind::Knight {
                return true;
            }
        }
    }
    // король
    for (dx, dy) in KING {
        if let Some(p) = at_b(b, f + dx, r + dy) {
            if p.side == by && p.kind == Kind::King {
                return true;
            }
        }
    }
    // дальнобойные
    for (dx, dy) in ALL8 {
        let (mut x, mut y) = (f + dx, r + dy);
        loop {
            if !(0..8).contains(&x) || !(0..8).contains(&y) {
                break;
            }
            if let Some(p) = b[y as usize][x as usize] {
                if p.side == by {
                    let diag = dx != 0 && dy != 0;
                    let ok = match p.kind {
                        Kind::Queen => true,
                        Kind::Bishop => diag,
                        Kind::Rook => !diag,
                        _ => false,
                    };
                    if ok {
                        return true;
                    }
                }
                break;
            }
            x += dx;
            y += dy;
        }
    }
    false
}

/// Клетка на доске (любая очередь, без проверок).
/// Может ли фигура `p` с клетки `from` взять фигуру на `target` (шашки).
/// Дамка и король бьют с любого расстояния по свободной диагонали,
/// простая шашка — только через соседнюю клетку.
///
/// `forward_only` — правило «бить только вперёд»: простая шашка бьёт лишь в
/// сторону своего хода (дама и король — как обычно). Тот же флаг передаётся
/// из `Game`, поэтому угрозы королю, оценка ИИ и генерация ходов не расходятся.
pub(crate) fn can_capture_at(
    b: &Board,
    from: (i32, i32),
    p: Piece,
    target: Square,
    forward_only: bool,
) -> bool {
    let (tf, tr) = (target.0 as i32, target.1 as i32);
    let (df, dr) = (tf - from.0, tr - from.1);
    if df == 0 || df.abs() != dr.abs() {
        return false;
    }
    let (sx, sy) = (df.signum(), dr.signum());
    let flyer = p.flies();
    // «Бить только вперёд»: простая шашка назад не бьёт.
    if forward_only && !flyer && sy != p.side.forward() {
        return false;
    }
    // Дамка и король бьют короля и наступлением на его клетку: на краю
    // доски поля приземления за ним нет, а взять его всё равно нужно.
    let step_on_king = flyer
        && at_b(b, tf, tr)
            .map(|v| v.side != p.side && v.kind == Kind::King)
            .unwrap_or(false);
    // Поле приземления — сразу за целью, оно должно быть свободным.
    let (lx, ly) = (tf + sx, tr + sy);
    if !step_on_king && (!inb(lx, ly) || b[ly as usize][lx as usize].is_some()) {
        return false;
    }
    if flyer {
        let mut x = from.0 + sx;
        let mut y = from.1 + sy;
        while (x, y) != (tf, tr) {
            if !inb(x, y) || b[y as usize][x as usize].is_some() {
                return false;
            }
            x += sx;
            y += sy;
        }
        true
    } else {
        // Простая шашка бьёт только через соседнюю клетку: цель рядом,
        // поле приземления за ней уже проверено.
        df.abs() == 1
    }
}

fn inb(f: i32, r: i32) -> bool {
    (0..8).contains(&f) && (0..8).contains(&r)
}

fn board_at(b: &Board, sq: Square) -> Option<Piece> {
    at_b(b, sq.0 as i32, sq.1 as i32)
}

fn empty_b(b: &Board, f: i32, r: i32) -> bool {
    (0..8).contains(&f) && (0..8).contains(&r) && b[r as usize][f as usize].is_none()
}

fn inb_b(f: i32, r: i32) -> bool {
    (0..8).contains(&f) && (0..8).contains(&r)
}

/// Взятия фигуры с клетки по доске: всё, что может взять эта фигура.
/// Все взятия фигуры на клетке — для подсчёта максимальной цепочки.
///
/// Дублирует логику `checker_captures_from`, но работает по «голой» доске
/// Что влияет на длину серии взятий при расчёте по «голой» доске:
/// «бить только вперёд» (простая шашка назад не бьёт), «дамки: все»
/// (коронация не-пешки) и «превращение в бою завершает ход» в классических
/// шашках (дальше серия не продолжается). Всё это — правила игры, поэтому
/// расчёт серии обязан брать их оттуда же, откуда и генерация ходов.
#[derive(Clone, Copy)]
struct ChainPolicy {
    forward_only: bool,
    crown_non_pawns: bool,
    stop_on_promo: bool,
}

impl ChainPolicy {
    fn of(g: &Game) -> Self {
        Self {
            forward_only: g.capture_forward_only,
            crown_non_pawns: g.crown_non_pawns,
            // В сумерках превращение в бою серию не останавливает; в
            // классических шашках — останавливает (если так настроено).
            stop_on_promo: g.nature == Nature::Checkers && g.promotion_ends_chain,
        }
    }
}

/// `Board`, без `Game`: так считается длина серии на гипотетической доске
/// после хода, где уже нет очереди хода и флагов партии.
fn captures_on(b: &Board, sq: Square, policy: &ChainPolicy) -> Vec<Move> {
    let Some(p) = board_at(b, sq) else {
        return Vec::new();
    };
    // Задержанная фигура не бьёт — и серии у неё нет.
    if p.held {
        return Vec::new();
    }
    let (f, r) = (sq.0 as i32, sq.1 as i32);
    let mut out = Vec::new();
    if p.flies() {
        for (dx, dy) in DIAG {
            let (mut x, mut y) = (f + dx, r + dy);
            while inb_b(x, y) && empty_b(b, x, y) {
                x += dx;
                y += dy;
            }
            if !inb_b(x, y) {
                continue;
            }
            let Some(v) = at_b(b, x, y) else { continue };
            if v.side == p.side {
                continue;
            }
            // Король берётся и наступлением на его клетку — см. checker_captures_from.
            if v.kind == Kind::King {
                push_move(&mut out, sq, (x, y), Some((x, y)));
            }
            let (mut lx, mut ly) = (x + dx, y + dy);
            while inb_b(lx, ly) && empty_b(b, lx, ly) {
                push_move(&mut out, sq, (lx, ly), Some((x, y)));
                lx += dx;
                ly += dy;
            }
        }
    } else {
        for (dx, dy) in DIAG {
            // «Бить только вперёд»: простая шашка назад не бьёт.
            if policy.forward_only && dy != p.side.forward() {
                continue;
            }
            let (vx, vy) = (f + dx, r + dy);
            let (lx, ly) = (f + 2 * dx, r + 2 * dy);
            if !inb_b(lx, ly) {
                continue;
            }
            if let Some(v) = at_b(b, vx, vy) {
                if v.side != p.side && empty_b(b, lx, ly) {
                    push_move(&mut out, sq, (lx, ly), Some((vx, vy)));
                }
            }
        }
    }
    out
}

/// Коронуется ли фигура этим взятием: последний ряд и «дамки: все» либо пешка.
fn crowns_on_move(b: &Board, mv: Move, crown_non_pawns: bool) -> bool {
    let Some(p) = board_at(b, mv.from) else {
        return false;
    };
    let last = if p.side == Side::White { 7 } else { 0 };
    mv.to.1 as usize == last && (crown_non_pawns || p.kind == Kind::Pawn)
}

/// Доска после взятия этим ходом (с коронацией на последнем ряду).
fn board_after_capture(b: &Board, mv: Move, policy: &ChainPolicy) -> Board {
    let mut out = *b;
    let Some(mut p) = out[mv.from.1][mv.from.0].take() else {
        return out;
    };
    if let Some(cap) = mv.captured {
        out[cap.1][cap.0] = None;
    }
    if crowns_on_move(b, mv, policy.crown_non_pawns) {
        p.crowned = true;
    }
    out[mv.to.1][mv.to.0] = Some(p);
    out
}

/// Сколько ещё взятий даёт ход (без учёта самого этого взятия).
///
/// В классических шашках превращение в бою завершает ход — дальше серия не
/// идёт, поэтому и считать её продолжение после короны нельзя.
fn run_after(b: &Board, mv: Move, policy: &ChainPolicy) -> usize {
    if policy.stop_on_promo && crowns_on_move(b, mv, policy.crown_non_pawns) {
        return 0;
    }
    let after = board_after_capture(b, mv, policy);
    max_capture_run(&after, mv.to, 0, policy)
}

/// Максимальная длина серии взятий из клетки: число взятых фигур.
/// Длина самой длинной серии взятий с клетки.
///
/// Рекурсия с ограничением глубины 12: в шашках серия физически не длиннее
/// этого (на доске 32 фигуры, но каждая съедает минимум одну, а путь
/// ограничен диагоналями). Ограничение защищает от зацикливания на битой
/// доске, которую можно получить при разборе чужого лога.
fn max_capture_run(b: &Board, sq: Square, depth: u8, policy: &ChainPolicy) -> usize {
    if depth > 12 {
        return 0;
    }
    let caps = captures_on(b, sq, policy);
    let mut best = 0;
    for mv in caps {
        let run = 1 + run_after(b, mv, policy);
        if run > best {
            best = run;
        }
    }
    best
}

fn at_b(b: &Board, f: i32, r: i32) -> Option<Piece> {
    if (0..8).contains(&f) && (0..8).contains(&r) {
        b[r as usize][f as usize]
    } else {
        None
    }
}

/// Клетка в один байт: файл × 8 + ряд; 0xFF — пусто.
/// Клетка в один байт для сериализации: `f * 8 + r`.
fn pack_sq(sq: Square) -> u8 {
    (sq.0 as u8) * 8 + sq.1 as u8
}

/// Обратное к `pack_sq`; 0xFF и значения за пределами доски — None.
fn unpack_sq(b: u8) -> Option<Square> {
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

/// Разобранное состояние партии (см. `Game::export_state`).
struct GameStateData {
    phase: Phase,
    nature: Nature,
    capture_forward_only: bool,
    no_move_loss: bool,
    promotion_ends_chain: bool,
    turn: Side,
    twilight_by_moves: bool,
    auto_phase: bool,
    mandatory_capture: bool,
    crown_non_pawns: bool,
    promotion_choice: bool,
    promotion_free: bool,
    passes: u8,
    royal_captured: Option<Side>,
    phase_left: f32,
    phase_total: f32,
    chess_len: f32,
    checkers_len: f32,
    auto_max: f32,
    move_time_limit: f32,
    move_left: f32,
    move_anim_secs: f32,
    move_twilight_wait: f32,
    move_twilight_pending: bool,
    trans: f32,
    rng_state: u64,
    ply: u32,
    captured_by_white: u32,
    captured_by_black: u32,
    board: Board,
    chain: Option<Square>,
    last_move: Option<(Square, Square)>,
    pending_promotion: Option<Square>,
    max_chain: bool,
    chess_moves: u8,
    checkers_moves: u8,
    plies_in_phase: u16,
    kings_only_plies: u8,
    hide_switch_hint: bool,
    seed: u64,
    damka_pawn_queen: bool,
    /// «Ловушки» (прототип): хвост состояния; без него — выключено.
    go_traps: bool,
    go_stones: [u64; 2],
    go_pool: [u8; 2],
    go_caught: [u32; 2],
    go_spent: [u32; 2],
    /// Недвинутые фигуры на стартовых клетках (0.25.1, после счётчиков).
    go_fresh: [u64; 2],
    /// Режим мин (после 0.25.1); без хвоста — «для всех».
    mine_mode: MineMode,
    /// «Фазу заканчивает начинающий» (хвост после масок); без байта — выкл.
    starter_ends: bool,
    /// P1.1 (#39): история ходов, ключи позиций и счётчики/флаги для ничьих.
    king_escape: bool,
    move_timer: bool,
    draw_plies: usize,
    hold_max: u8,
    history: Vec<MoveRecord>,
    position_history: Vec<u64>,
    /// 0.26.1: «Ловушки соперника: скрыты» (в самом конце хвоста).
    traps_hidden: bool,
}

fn rd_u8(d: &[u8], i: &mut usize) -> Option<u8> {
    let v = *d.get(*i)?;
    *i += 1;
    Some(v)
}

fn rd_f32(d: &[u8], i: &mut usize) -> Option<f32> {
    if *i + 4 > d.len() {
        return None;
    }
    let mut b = [0u8; 4];
    b.copy_from_slice(&d[*i..*i + 4]);
    *i += 4;
    Some(f32::from_le_bytes(b))
}

fn rd_u32(d: &[u8], i: &mut usize) -> Option<u32> {
    if *i + 4 > d.len() {
        return None;
    }
    let mut b = [0u8; 4];
    b.copy_from_slice(&d[*i..*i + 4]);
    *i += 4;
    Some(u32::from_le_bytes(b))
}

fn rd_u64(d: &[u8], i: &mut usize) -> Option<u64> {
    if *i + 8 > d.len() {
        return None;
    }
    let mut b = [0u8; 8];
    b.copy_from_slice(&d[*i..*i + 8]);
    *i += 8;
    Some(u64::from_le_bytes(b))
}

/// Разбирает двоичное состояние партии, проверяя магию и версию.
///
/// Чтение идёт последовательно с курсором `i`: каждый шаг может вернуть
/// None, если байтов не хватило. Такой стиль выбран специально — при
/// повреждённых данных не будет паники, только отказ от восстановления.
/// Формат версионирован: версия не 1 означает «не наша запись».
fn parse_game_state(d: &[u8]) -> Option<GameStateData> {
    if d.len() < 5 || &d[0..4] != b"SMST" || d[4] != 1 {
        return None;
    }
    let mut i = 5usize;
    let phase = match rd_u8(d, &mut i)? {
        0 => Phase::Chess,
        1 => Phase::Checkers,
        _ => return None,
    };
    let turn = match rd_u8(d, &mut i)? {
        0 => Side::White,
        1 => Side::Black,
        _ => return None,
    };
    let flags = [
        rd_u8(d, &mut i)?,
        rd_u8(d, &mut i)?,
        rd_u8(d, &mut i)?,
        rd_u8(d, &mut i)?,
        rd_u8(d, &mut i)?,
        rd_u8(d, &mut i)?,
    ];
    let passes = rd_u8(d, &mut i)?;
    let royal = rd_u8(d, &mut i)?;
    let royal_captured = match royal {
        0xFF => None,
        0 => Some(Side::White),
        1 => Some(Side::Black),
        _ => return None,
    };
    let phase_left = rd_f32(d, &mut i)?;
    let phase_total = rd_f32(d, &mut i)?;
    let chess_len = rd_f32(d, &mut i)?;
    let checkers_len = rd_f32(d, &mut i)?;
    let auto_max = rd_f32(d, &mut i)?;
    let move_time_limit = rd_f32(d, &mut i)?;
    let move_left = rd_f32(d, &mut i)?;
    let move_anim_secs = rd_f32(d, &mut i)?;
    let move_twilight_wait = rd_f32(d, &mut i)?;
    let move_twilight_pending = rd_u8(d, &mut i)? != 0;
    let trans = rd_f32(d, &mut i)?;
    let rng_state = rd_u64(d, &mut i)?;
    let ply = rd_u32(d, &mut i)?;
    let captured_by_white = rd_u32(d, &mut i)?;
    let captured_by_black = rd_u32(d, &mut i)?;
    let mut board: Board = [[None; 8]; 8];
    for r in 0..8 {
        for f in 0..8 {
            let side_b = rd_u8(d, &mut i)?;
            if side_b == 0xFF {
                continue;
            }
            let side = match side_b {
                0 => Side::White,
                1 => Side::Black,
                _ => return None,
            };
            let kind = match rd_u8(d, &mut i)? {
                0 => Kind::Pawn,
                1 => Kind::King,
                2 => Kind::Queen,
                3 => Kind::Rook,
                4 => Kind::Bishop,
                5 => Kind::Knight,
                _ => return None,
            };
            let crowned = rd_u8(d, &mut i)? != 0;
            board[r][f] = Some(Piece { side, kind, crowned, bounded: false, held: false });
        }
    }
    let opt_sq = |d: &[u8], i: &mut usize| -> Option<Option<Square>> {
        let b = rd_u8(d, i)?;
        if b == 0xFF {
            return Some(None);
        }
        Some(unpack_sq(b))
    };
    let chain = opt_sq(d, &mut i)?;
    let last_move = match (opt_sq(d, &mut i)?, opt_sq(d, &mut i)?) {
        (None, None) => None,
        (Some(from), Some(to)) => Some((from, to)),
        _ => return None,
    };
    let pending_promotion = opt_sq(d, &mut i)?;
    let max_chain = *d.get(i)? != 0;
    let chess_moves = (*d.get(i + 1)?).clamp(1, 8);
    let checkers_moves = (*d.get(i + 2)?).clamp(1, 8);
    let plies_in_phase = u16::from_le_bytes([*d.get(i + 3)?, *d.get(i + 4)?]);
    // Байт добавлен в 0.21.1; обрезанные данные по-прежнему отвергаются.
    let kings_only_plies = *d.get(i + 5)?;
    // Байт добавлен в 0.24.0: без него состояние считается гибридным.
    let nature = d
        .get(i + 6)
        .map(|b| Nature::from_u8(*b))
        .unwrap_or(Nature::Hybrid);
    let capture_forward_only = d.get(i + 7).map(|b| *b != 0).unwrap_or(false);
    let no_move_loss = d.get(i + 8).map(|b| *b != 0).unwrap_or(true);
    let promotion_ends_chain = d.get(i + 9).map(|b| *b != 0).unwrap_or(true);
    // Добавлено в 0.24.5: скрытие подсказки и начальное зерно.
    let hide_switch_hint = d.get(i + 10).map(|b| *b != 0).unwrap_or(false);
    let seed = d
        .get(i + 11..i + 19)
        .and_then(|s| s.try_into().ok())
        .map(u64::from_le_bytes)
        .unwrap_or(rng_state);
    // Добавлено в 0.25.0: чип «Пешка-дамка → ферзь». Старые состояния
    // короче на байт — в них чипа не было, читаем как «выключен».
    let damka_pawn_queen = d.get(i + 19).map(|b| *b != 0).unwrap_or(false);
    // Добавлено в 0.25.0 (прототип): «Ловушки». Хвост необязателен —
    // без него расширение считается выключенным.
    let tail = i + 20;
    let go_traps = d.get(tail).map(|b| *b != 0).unwrap_or(false);
    let rd = |off: usize| -> Option<u64> {
        d.get(off..off + 8)
            .and_then(|s| s.try_into().ok())
            .map(u64::from_le_bytes)
    };
    let go_stones = [rd(tail + 1).unwrap_or(0), rd(tail + 9).unwrap_or(0)];
    let go_pool = [
        d.get(tail + 17).copied().unwrap_or(0),
        d.get(tail + 18).copied().unwrap_or(0),
    ];
    let rd32 = |off: usize| -> u32 {
        d.get(off..off + 4)
            .and_then(|s| s.try_into().ok())
            .map(u32::from_le_bytes)
            .unwrap_or(0)
    };
    let go_caught = [rd32(tail + 19), rd32(tail + 23)];
    let go_spent = [rd32(tail + 27), rd32(tail + 31)];
    let go_fresh = [rd(tail + 35).unwrap_or(0), rd(tail + 43).unwrap_or(0)];
    // После 0.25.1: режим мин и маски флагов фигур; без хвоста — «для всех».
    let mine_mode = d
        .get(tail + 51)
        .and_then(|b| MineMode::from_u8(*b))
        .unwrap_or(MineMode::All);
    let bounded_mask = rd(tail + 52).unwrap_or(0);
    let held_mask = rd(tail + 60).unwrap_or(0);
    if bounded_mask != 0 || held_mask != 0 {
        for r in 0..8 {
            for f in 0..8 {
                if let Some(p) = board[r][f].as_mut() {
                    let bit = 1u64 << (r * 8 + f);
                    p.bounded = bounded_mask & bit != 0;
                    p.held = held_mask & bit != 0;
                }
            }
        }
    }
    let starter_ends = d.get(tail + 68).map(|b| *b != 0).unwrap_or(false);
    // P1.1 (#39): хвост с историей и счётчиками после `starter_ends`:
    // флаги (king_escape, move_timer), draw_plies, hold_max, длины истории и
    // position_history, записи ходов (8 байт), ключи позиций (u64).
    let ext = tail + 69;
    let (king_escape, move_timer, draw_plies, hold_max, history, position_history, traps_hidden) = if ext < d.len() {
        let flags = *d.get(ext)?;
        let draw_plies = *d.get(ext + 1)? as usize;
        let hold_max = *d.get(ext + 2)?;
        let n = u16::from_le_bytes([*d.get(ext + 3)?, *d.get(ext + 4)?]) as usize;
        let m = u16::from_le_bytes([*d.get(ext + 5)?, *d.get(ext + 6)?]) as usize;
        if n > 4096 || m > 4096 {
            return None;
        }
        let kind_from = |b: u8| -> Option<Kind> {
            match b {
                0 => Some(Kind::Pawn),
                1 => Some(Kind::King),
                2 => Some(Kind::Queen),
                3 => Some(Kind::Rook),
                4 => Some(Kind::Bishop),
                5 => Some(Kind::Knight),
                _ => None,
            }
        };
        let mut off = ext + 7;
        let mut history = Vec::with_capacity(n);
        for _ in 0..n {
            let rec = d.get(off..off + 8)?;
            let side = match rec[0] {
                0 => Side::White,
                1 => Side::Black,
                _ => return None,
            };
            let kind = kind_from(rec[1])?;
            let damka = rec[2] != 0;
            let from = unpack_sq(rec[3])?;
            let to = unpack_sq(rec[4])?;
            let captured = match rec[5] {
                0xFF => None,
                0 => Some((Side::White, kind_from(rec[6])?)),
                1 => Some((Side::Black, kind_from(rec[6])?)),
                _ => return None,
            };
            let phase = match rec[7] {
                0 => Phase::Chess,
                1 => Phase::Checkers,
                _ => return None,
            };
            history.push(MoveRecord {
                side,
                kind,
                damka,
                from,
                to,
                captured,
                phase,
                promo: None,
            });
            off += 8;
        }
        let mut position_history = Vec::with_capacity(m);
        for _ in 0..m {
            let b8 = d.get(off..off + 8)?;
            position_history.push(u64::from_le_bytes(b8.try_into().ok()?));
            off += 8;
        }
        // 0.26.1: «Ловушки соперника: скрыты» — байт в конце хвоста; старые
        // состояния без него читаются как «видны».
        let traps_hidden = d.get(off).map(|b| *b != 0).unwrap_or(false);
        // 0.26.3: выбранная при превращении фигура — байты после traps_hidden.
        let promo_off = off + 1;
        if promo_off + history.len() <= d.len() {
            for (i, rec) in history.iter_mut().enumerate() {
                rec.promo = match d[promo_off + i] {
                    1 => Some(Kind::Queen),
                    2 => Some(Kind::Rook),
                    3 => Some(Kind::Bishop),
                    4 => Some(Kind::Knight),
                    _ => None,
                };
            }
        }
        (
            flags & 1 != 0,
            flags & 2 != 0,
            draw_plies,
            hold_max,
            history,
            position_history,
            traps_hidden,
        )
    } else {
        // Старое состояние без хвоста: истории нет, счётчики — по умолчанию.
        (true, false, crate::game::NO_CAPTURE_DRAW_PLIES, 2, Vec::new(), Vec::new(), false)
    };
    Some(GameStateData {
        phase,
        nature,
        capture_forward_only,
        no_move_loss,
        promotion_ends_chain,
        hide_switch_hint,
        seed,
        damka_pawn_queen,
        go_traps,
        go_stones,
        go_pool,
        go_caught,
        go_spent,
        go_fresh,
        mine_mode,
        starter_ends,
        king_escape,
        move_timer,
        draw_plies,
        hold_max,
        history,
        position_history,
        traps_hidden,
        turn,
        twilight_by_moves: flags[0] != 0,
        auto_phase: flags[1] != 0,
        mandatory_capture: flags[2] != 0,
        crown_non_pawns: flags[3] != 0,
        promotion_choice: flags[4] != 0,
        promotion_free: flags[5] != 0,
        passes,
        royal_captured,
        phase_left,
        phase_total,
        chess_len,
        checkers_len,
        auto_max,
        move_time_limit,
        move_left,
        move_anim_secs,
        move_twilight_wait,
        move_twilight_pending,
        trans,
        rng_state,
        ply,
        captured_by_white,
        captured_by_black,
        board,
        chain,
        last_move,
        pending_promotion,
        max_chain,
        chess_moves,
        checkers_moves,
        plies_in_phase,
        kings_only_plies,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

        fn test_game() -> Game {
        Game::new(25.0)
    }

    /// Сумерки не сменяют фазу, пока в шашках можно съесть короля.
    #[test]
    fn twilight_waits_while_king_can_be_captured() {
        let mut g = test_game();
        g.board = [[None; 8]; 8];
        g.phase = Phase::Checkers;
        g.board[0][0] = Some(Piece::new(Side::White, Kind::King)); // a1
        g.board[3][3] = Some(Piece::new(Side::Black, Kind::King)); // d4
        g.board[2][2] = Some(Piece::new(Side::White, Kind::Pawn)); // c3 — бьёт короля
        g.turn = Side::White;
        g.twilight_by_moves = true;
        g.set_phase_len(Phase::Chess, 6);
        g.set_phase_len(Phase::Checkers, 6);
        g.move_twilight_pending = true;
        g.move_twilight_wait = 0.0;
        g.move_anim = 1.0;
        g.tick(0.01);
        assert_eq!(g.trans, 0.0, "сумерки ждут: короля можно съесть");
        assert_eq!(g.phase, Phase::Checkers, "фаза не сменилась");
    }

    /// Сумерки не сменяют фазу, пока в шахматах не отыгран шах.
    /// В шахматах отложки нет: по счётчику фаза меняется даже под шахом.
    /// Отложка нужна только в шашках — чтобы доиграть серию взятий.
    #[test]
    fn chess_twilight_does_not_wait_in_check() {
        let mut g = test_game();
        g.board = [[None; 8]; 8];
        g.phase = Phase::Chess;
        g.board[0][4] = Some(Piece::new(Side::White, Kind::King)); // e1
        g.board[7][7] = Some(Piece::new(Side::Black, Kind::King)); // h8
        g.board[7][4] = Some(Piece::new(Side::Black, Kind::Rook)); // e8 — шах
        g.turn = Side::White;
        g.twilight_by_moves = true;
        g.move_twilight_pending = true;
        g.move_twilight_wait = 0.0;
        g.move_anim = 1.0;
        g.tick(0.01);
        assert!(g.trans > 0.0, "шахматная фаза меняется без отложки");
    }

    /// Короли вплотную: сумерки ждут, иначе в шахматах получился бы «мат»
    /// из невозможной позиции (так закончилась одна из демо-партий).
    #[test]
    fn twilight_waits_while_kings_are_adjacent() {
        let mut g = test_game();
        g.board = [[None; 8]; 8];
        g.phase = Phase::Checkers;
        g.board[0][4] = Some(Piece::new(Side::White, Kind::King)); // e1
        g.board[1][4] = Some(Piece::new(Side::Black, Kind::King)); // e2 — вплотную
        g.board[7][0] = Some(Piece::new(Side::Black, Kind::Pawn)); // a8
        g.turn = Side::White;
        g.twilight_by_moves = true;
        g.move_twilight_pending = true;
        g.move_twilight_wait = 0.0;
        g.move_anim = 1.0;
        g.tick(0.01);
        assert_eq!(g.trans, 0.0, "короли рядом — сумерки ждут");
        assert_eq!(g.phase, Phase::Checkers, "фаза не сменилась");
    }

    /// Удержание сумерек ограничено: после двух отложек фаза меняется
    /// принудительно, а короли вплотную — тот, чей ход, забирает короля.
    #[test]
    fn twilight_forces_flip_after_two_holds() {
        let mut g = test_game();
        g.board = [[None; 8]; 8];
        g.phase = Phase::Checkers;
        g.board[0][4] = Some(Piece::new(Side::White, Kind::King)); // e1
        g.board[1][4] = Some(Piece::new(Side::Black, Kind::King)); // e2 — вплотную
        g.board[0][0] = Some(Piece::new(Side::White, Kind::Pawn)); // a1
        g.board[7][0] = Some(Piece::new(Side::Black, Kind::Pawn)); // a8
        g.turn = Side::White;
        g.twilight_by_moves = true;
        g.set_phase_len(Phase::Chess, 6);
        g.set_phase_len(Phase::Checkers, 6);
        let mut w = (4, 0);
        let mut b = (0, 7);
        for _ in 0..12 {
            if g.is_over() {
                break;
            }
            if g.turn == Side::White {
                let to = if w == (4, 0) { (3, 1) } else { (4, 0) };
                g.apply(Move {
                    from: w,
                    to,
                    captured: None,
                });
                w = to;
            } else {
                let to = (b.0 + 1, b.1 - 1);
                g.apply(Move {
                    from: b,
                    to,
                    captured: None,
                });
                b = to;
            }
            // Смена фаз «наступила бы сейчас».
            g.move_anim = 1.0;
            g.move_twilight_pending = true;
            g.move_twilight_wait = 0.0;
            g.tick(0.1);
            for _ in 0..30 {
                if g.trans == 0.0 {
                    break;
                }
                g.tick(0.1);
            }
        }
        assert!(g.is_over(), "фаза не сменилась принудительно: {:?}", g.phase);
        assert!(
            matches!(g.status, Status::Win { .. }),
            "короли вплотную — король съеден: {:?}",
            g.status
        );
    }

    /// Мат, открывшийся сразу после смены фазы, помечается отдельно:
    /// последний ход был в прежней игре, и «мат» без пояснения сбивает.
    #[test]
    fn mate_right_after_twilight_is_marked() {
        let mut g = test_game();
        g.board = [[None; 8]; 8];
        g.phase = Phase::Checkers;
        g.board[7][0] = Some(Piece::new(Side::Black, Kind::King)); // a8
        g.board[0][0] = Some(Piece::new(Side::White, Kind::Rook)); // a1 — шах по вертикали
        g.board[6][2] = Some(Piece::new(Side::White, Kind::King)); // c7 — держит b7/b8
        g.turn = Side::White;

        g.flip_phase();
        match &g.status {
            Status::Win { side, reason } => {
                assert_eq!(*side, Side::White);
                assert_eq!(reason, "мат после сумерек");
            }
            other => panic!("ожидали мат, получили {:?}", other),
        }
    }

    /// Мат, найденный обычным ходом, остаётся просто «мат».
    #[test]
    fn mate_after_regular_move_is_plain() {
        let mut g = test_game();
        g.board = [[None; 8]; 8];
        g.phase = Phase::Chess;
        g.board[7][0] = Some(Piece::new(Side::Black, Kind::King)); // a8
        g.board[0][4] = Some(Piece::new(Side::White, Kind::King)); // e1
        g.board[6][6] = Some(Piece::new(Side::White, Kind::Queen)); // g7
        g.board[5][1] = Some(Piece::new(Side::White, Kind::Queen)); // b6
        g.turn = Side::White;

        // Ферзь g7 идёт на b7 — мат, но это следствие хода, а не сумерек.
        g.apply(Move {
            from: (6, 6),
            to: (1, 6),
            captured: None,
        });
        match &g.status {
            Status::Win { side, reason } => {
                assert_eq!(*side, Side::White);
                assert_eq!(reason, "мат");
            }
            other => panic!("ожидали мат, получили {:?}", other),
        }
    }

    /// В спокойной позиции сумерки начинаются как обычно.
    #[test]
    fn twilight_flips_when_position_is_quiet() {
        let mut g = test_game();
        g.board = [[None; 8]; 8];
        g.phase = Phase::Chess;
        g.board[0][4] = Some(Piece::new(Side::White, Kind::King)); // e1
        g.board[7][4] = Some(Piece::new(Side::Black, Kind::King)); // e8
        g.turn = Side::White;
        g.twilight_by_moves = true;
        g.move_twilight_pending = true;
        g.move_twilight_wait = 0.0;
        g.move_anim = 1.0;
        g.tick(0.01);
        assert!(g.trans > 0.0, "спокойная позиция — сумерки пошли");
    }

    /// Мёртвый эндшпиль: одинокий король против короля и одной сильной
    /// фигуры — ничья через 10 полуходов без взятий.
    #[test]
    fn draw_in_lone_king_endgame_after_no_captures() {
        let mut g = test_game();
        g.board = [[None; 8]; 8];
        g.phase = Phase::Chess;
        g.board[0][0] = Some(Piece::new(Side::White, Kind::King)); // a1
        g.board[0][7] = Some(Piece::new(Side::White, Kind::Queen)); // h1
        g.board[7][7] = Some(Piece::new(Side::Black, Kind::King)); // h8
        g.turn = Side::White;
        let mut sq_w = (0, 0);
        let mut sq_b = (7, 7);
        for _ in 0..NO_CAPTURE_DRAW_PLIES {
            let (from, to) = if g.turn == Side::White {
                let to = if sq_w == (0, 0) { (0, 1) } else { (0, 0) };
                let m = (sq_w, to);
                sq_w = to;
                m
            } else {
                let to = if sq_b == (7, 7) { (7, 6) } else { (7, 7) };
                let m = (sq_b, to);
                sq_b = to;
                m
            };
            g.apply(Move {
                from,
                to,
                captured: None,
            });
        }
        assert!(
            matches!(g.status, Status::Draw { .. }),
            "одинокий король против фигуры: {:?}",
            g.status
        );
    }

    /// Две сильные фигуры у соперника: правило не применяется.
    #[test]
    fn lone_king_with_two_pieces_is_not_auto_draw() {
        let mut g = test_game();
        g.board = [[None; 8]; 8];
        g.phase = Phase::Chess;
        g.board[0][0] = Some(Piece::new(Side::White, Kind::King)); // a1
        g.board[0][7] = Some(Piece::new(Side::White, Kind::Queen)); // h1
        g.board[0][6] = Some(Piece::new(Side::White, Kind::Rook)); // g1
        g.board[7][7] = Some(Piece::new(Side::Black, Kind::King)); // h8
        g.turn = Side::White;
        let mut sq_w = (0, 0);
        let mut sq_b = (7, 7);
        for _ in 0..NO_CAPTURE_DRAW_PLIES {
            let (from, to) = if g.turn == Side::White {
                let to = if sq_w == (0, 0) { (0, 1) } else { (0, 0) };
                let m = (sq_w, to);
                sq_w = to;
                m
            } else {
                let to = if sq_b == (7, 7) { (7, 6) } else { (7, 7) };
                let m = (sq_b, to);
                sq_b = to;
                m
            };
            g.apply(Move {
                from,
                to,
                captured: None,
            });
        }
        assert!(
            !matches!(g.status, Status::Draw { .. }),
            "две сильные фигуры — не мёртвая позиция: {:?}",
            g.status
        );
    }

    /// Король под боем может уйти вместо обязательного взятия.
    #[test]
    fn king_escape_lets_king_leave_forced_capture() {
        let pos = || {
            let mut g = test_game();
            g.board = [[None; 8]; 8];
            g.phase = Phase::Checkers;
            g.board[1][1] = Some(Piece::new(Side::White, Kind::King)); // b2
            g.board[2][0] = Some(Piece::new(Side::Black, Kind::Pawn)); // a3
            g.board[3][3] = Some(Piece::new(Side::White, Kind::Pawn)); // d4
            g.board[4][2] = Some(Piece::new(Side::Black, Kind::Pawn)); // c5
            g.turn = Side::White;
            g.mandatory_capture = true;
            g.max_chain = true;
            g
        };
        let mut on = pos();
        on.king_escape = true;
        let moves_on = on.all_moves();
        assert!(
            moves_on
                .iter()
                .any(|m| m.from == (1, 1) && m.captured.is_none()),
            "король уходит из-под боя: {:?}",
            moves_on
        );
        let mut off = pos();
        off.king_escape = false;
        let moves_off = off.all_moves();
        assert!(
            !moves_off
                .iter()
                .any(|m| m.from == (1, 1) && m.captured.is_none()),
            "без правила король не ходит: {:?}",
            moves_off
        );
        assert!(
            moves_off.iter().any(|m| m.captured.is_some()),
            "взятие шашкой остаётся обязательным"
        );
    }

    #[test]
    fn kings_only_draw_after_two_empty_plies() {
        let mut g = test_game();
        g.board = [[None; 8]; 8];
        g.phase = Phase::Chess;
        g.board[0][0] = Some(Piece::new(Side::White, Kind::King));
        g.board[7][7] = Some(Piece::new(Side::Black, Kind::King));
        g.turn = Side::White;
        g.apply(Move {
            from: (0, 0),
            to: (0, 1),
            captured: None,
        });
        assert!(
            matches!(g.status, Status::Playing),
            "после одного пустого полухода ничьей ещё нет: {:?}",
            g.status
        );
        g.apply(Move {
            from: (7, 7),
            to: (7, 6),
            captured: None,
        });
        assert!(
            matches!(g.status, Status::Draw { .. }),
            "оба короля сходили пусто — ничья: {:?}",
            g.status
        );
        assert!(g.is_over(), "ничья завершает партию");
    }

    /// Шашка обязана бить — но король всё равно может срубить чужого
    /// короля. Раньше в такой позиции король считался «приколотым»
    /// и его взятия не попадали в список ходов.
    #[test]
    fn king_can_capture_royal_while_checker_must_capture() {
        let mut g = test_game();
        g.board = [[None; 8]; 8];
        g.phase = Phase::Checkers;
        g.board[4][2] = Some(Piece::new(Side::Black, Kind::King)); // c5
        g.board[2][4] = Some(Piece::new(Side::White, Kind::King)); // e3
        g.board[6][6] = Some(Piece::new(Side::Black, Kind::Pawn)); // g7
        g.board[5][5] = Some(Piece::new(Side::White, Kind::Pawn)); // f6
        g.turn = Side::Black;
        g.mandatory_capture = true;
        let moves = g.all_moves();
        assert!(
            moves.iter().any(|m| m.captured == Some((4, 2))),
            "король бьёт чужого короля: {:?}",
            moves
        );
        assert!(
            moves.iter().any(|m| m.captured == Some((5, 5))),
            "шашка обязана бить: {:?}",
            moves
        );
    }

    #[test]
    fn kings_only_draw_skipped_when_king_can_be_captured() {
        let mut g = test_game();
        g.board = [[None; 8]; 8];
        g.phase = Phase::Checkers;
        // Белый король на (2,2) бьёт чёрного на (1,1): это победа, а не тупик.
        g.board[2][2] = Some(Piece::new(Side::White, Kind::King));
        g.board[1][1] = Some(Piece::new(Side::Black, Kind::King));
        g.turn = Side::White;
        g.kings_only_plies = 5;
        g.refresh_status();
        assert!(
            !matches!(g.status, Status::Draw { .. }),
            "взятие короля возможно — ничьей нет: {:?}",
            g.status
        );
    }

    #[test]
    fn draw_counter_roundtrips_in_state() {
        let mut g = test_game();
        g.kings_only_plies = 2;
        let data = g.export_state();
        let mut back = test_game();
        assert!(back.import_state(&data));
        assert_eq!(back.kings_only_plies, 2, "счётчик ничьей переносится");
    }

    #[test]
    fn phase_switches_after_full_moves() {
        let mut g = test_game();
        g.starter_ends = false; // старое поведение: по N ходов каждому
        g.set_twilight_by_moves(true);
        g.set_phase_len(Phase::Chess, 4);
        g.set_phase_len(Phase::Checkers, 4);
        let phase = g.phase;
        // Четыре полных хода = восемь полуходов: только тогда фаза меняется.
        for _ in 0..7 {
            let mv = g.all_moves()[0];
            g.apply(mv);
        }
        assert!(!g.move_twilight_pending, "на семи полуходах смены нет");
        let mv = g.all_moves()[0];
        g.apply(mv);
        assert_eq!(g.plies_in_phase, 0, "счётчик сбрасывается");
        assert!(g.move_twilight_pending, "после четырёх полных ходов — смена");
        assert_eq!(g.phase, phase, "фаза меняется после перехода сумерек");
    }

    /// «Фазу заканчивает начинающий»: нечётный порог — фаза длится 2N−1
    /// полуходов (начинающий делает N ходов, второй N−1). В 6/4 шахматы
    /// кончаются после хода белых (11 полуходов), шашки — после хода чёрных
    /// (7 полуходов): каждый цвет получает и первый, и последний ход в «своей»
    /// фазе; цикл повторяется.
    #[test]
    fn starter_ends_makes_odd_phase_switch() {
        let mut g = test_game();
        g.set_twilight_by_moves(true);
        g.set_phase_len(Phase::Chess, 6);
        g.set_phase_len(Phase::Checkers, 4);
        g.starter_ends = true;
        assert_eq!(g.phase, Phase::Chess);
        assert_eq!(g.full_moves_to_switch(), 6, "11 полуходов = 6 полных ходов");
        for _ in 0..10 {
            let mv = g.all_moves()[0];
            g.apply(mv);
            assert!(!g.move_twilight_pending, "на 10 полуходах смены ещё нет");
        }
        assert_eq!(g.turn, Side::White, "11-й полуход — белых");
        let mv = g.all_moves()[0];
        g.apply(mv);
        assert!(g.move_twilight_pending, "после 11-го полухода (ход белых) — смена");
        g.settle_twilight();
        assert_eq!(g.phase, Phase::Checkers, "переход в шашки");
        assert_eq!(g.turn, Side::Black, "шашечную фазу начинает чёрный");
        for _ in 0..6 {
            let mv = g.all_moves()[0];
            g.apply(mv);
            assert!(!g.move_twilight_pending, "в шашках на 6 полуходах смены нет");
        }
        assert_eq!(g.turn, Side::Black, "7-й полуход шашечной фазы — чёрных");
        let mv = g.all_moves()[0];
        g.apply(mv);
        assert!(g.move_twilight_pending, "после 7-го полухода (ход чёрных) — смена");
        g.settle_twilight();
        assert_eq!(g.phase, Phase::Chess, "возврат в шахматы");
        assert_eq!(g.turn, Side::White, "и снова начинают белые");
    }

    #[test]
    fn full_moves_to_switch_counts_down() {
        let mut g = test_game();
        g.starter_ends = false; // старое поведение: по N ходов каждому
        g.set_twilight_by_moves(true);
        g.set_phase_len(Phase::Chess, 6);
        g.set_phase_len(Phase::Checkers, 6);
        assert_eq!(g.full_moves_to_switch(), 6);
        let mv = g.all_moves()[0];
        g.apply(mv);
        assert_eq!(g.full_moves_to_switch(), 6, "после своего хода ещё шесть");
        let mv = g.all_moves()[0];
        g.apply(mv);
        assert_eq!(g.full_moves_to_switch(), 5, "после полного хода — пять");
    }

    #[test]
    fn king_moves_like_damka_in_checkers() {
        let mut g = test_game();
        g.phase = Phase::Checkers;
        g.board = [[None; 8]; 8];
        g.board[0][0] = Some(Piece::new(Side::White, Kind::King));
        g.turn = Side::White;
        let moves = g.moves_for((0, 0));
        assert!(
            moves.iter().any(|m| m.to == (3, 3)),
            "король в шашках ходит как дамка по диагонали"
        );
    }

    #[test]
    fn king_is_not_forced_to_capture() {
        let mut g = test_game();
        g.phase = Phase::Checkers;
        g.board = [[None; 8]; 8];
        g.board[2][2] = Some(Piece::new(Side::White, Kind::King));
        g.board[3][1] = Some(Piece::new(Side::Black, Kind::Pawn));
        g.turn = Side::White;
        g.mandatory_capture = true;
        let moves = g.moves_for((2, 2));
        assert!(
            moves.iter().any(|m| m.captured.is_none()),
            "король не обязан бить: обычный ход доступен"
        );
        assert!(
            moves.iter().any(|m| m.captured.is_some()),
            "король может бить по желанию"
        );
        // Обычная шашка в той же позиции обязана бить.
        g.board[2][2] = Some(Piece::new(Side::White, Kind::Pawn));
        let pawn_moves = g.moves_for((2, 2));
        assert!(!pawn_moves.is_empty());
        assert!(
            pawn_moves.iter().all(|m| m.captured.is_some()),
            "шашка обязана брать"
        );
    }

    #[test]
    fn max_chain_requires_longest_series() {
        let mut g = test_game();
        g.phase = Phase::Checkers;
        g.board = [[None; 8]; 8];
        g.board[2][2] = Some(Piece::new(Side::White, Kind::Pawn));
        g.board[3][1] = Some(Piece::new(Side::Black, Kind::Pawn));
        g.board[3][3] = Some(Piece::new(Side::Black, Kind::Pawn));
        g.board[5][1] = Some(Piece::new(Side::Black, Kind::Pawn));
        g.turn = Side::White;
        g.mandatory_capture = true;
        g.max_chain = false;
        let any = g.all_moves();
        g.max_chain = true;
        let longest = g.all_moves();
        assert!(any.len() >= 2, "без ограничения доступны оба взятия");
        assert_eq!(longest.len(), 1, "с максимумом остаётся только длинная серия");
        assert_eq!(longest[0].from, (2, 2));
    }

    /// Чип «Пешка-дамка → ферзь»: пешка с короной вне последнего ряда
    /// становится ферзём при переходе в шахматы; выключенный чип возвращает
    /// старую роль пешки.
    #[test]
    fn flip_crowned_pawn_becomes_queen_by_chip() {
        for chip in [true, false] {
            let mut g = test_game();
            g.nature = Nature::Hybrid;
            g.twilight_by_moves = false;
            g.board = [[None; 8]; 8];
            g.phase = Phase::Checkers;
            g.board[0][4] = Some(Piece::new(Side::White, Kind::King)); // e1
            g.board[7][4] = Some(Piece::new(Side::Black, Kind::King)); // e8
            let mut pawn = Piece::new(Side::White, Kind::Pawn);
            pawn.crowned = true;
            g.board[5][5] = Some(pawn); // f6 — пешка-дамка не на последнем ряду
            g.turn = Side::Black;
            g.damka_pawn_queen = chip;
            g.flip_phase();
            assert_eq!(g.phase, Phase::Chess);
            let q = g.piece_at((5, 5)).expect("пешка на f6");
            assert_eq!(
                q.kind,
                if chip { Kind::Queen } else { Kind::Pawn },
                "чип={chip}: f6 становится {}",
                if chip { "ферзём" } else { "пешкой" }
            );
            assert!(q.crowned, "корона (дамка) сохраняется и в шахматах");
            if chip {
                assert!(
                    g.log.iter().any(|l| l.contains("f6") && l.contains("ферз")),
                    "в журнале отмечено превращение: {:?}",
                    g.log
                );
            }
        }
    }

    /// Пешка на последнем ряду становится ферзём и при выключенном чипе:
    /// это обычное правило шахмат, а не «Пешка-дамка → ферзь».
    #[test]
    fn flip_crowned_pawn_on_last_rank_still_queen() {
        let mut g = test_game();
        g.nature = Nature::Hybrid;
        g.board = [[None; 8]; 8];
        g.phase = Phase::Checkers;
        g.board[0][4] = Some(Piece::new(Side::White, Kind::King)); // e1
        g.board[7][4] = Some(Piece::new(Side::Black, Kind::King)); // e8
        let mut pawn = Piece::new(Side::White, Kind::Pawn);
        pawn.crowned = true;
        g.board[7][7] = Some(pawn); // h8 — последний ряд белых
        g.turn = Side::White;
        g.damka_pawn_queen = false;
        g.promotion_choice = false;
        g.flip_phase();
        assert_eq!(g.piece_at((7, 7)).unwrap().kind, Kind::Queen);
    }

    /// «Дамки: пешки»: пешка на последнем ряду при переходе в шашки
    /// коронуруется всегда, а не-пешки — только с «Дамки: все».
    #[test]
    fn flip_to_checkers_crowns_pawns_even_when_restricted() {
        let mut g = test_game();
        g.board = [[None; 8]; 8];
        g.phase = Phase::Chess;
        g.crown_non_pawns = false;
        g.board[0][4] = Some(Piece::new(Side::White, Kind::King)); // e1
        g.board[7][4] = Some(Piece::new(Side::Black, Kind::King)); // e8
        g.board[7][0] = Some(Piece::new(Side::White, Kind::Pawn)); // a8 — последний ряд белых
        g.board[0][0] = Some(Piece::new(Side::Black, Kind::Pawn)); // a1 — последний ряд чёрных
        g.board[7][3] = Some(Piece::new(Side::White, Kind::Queen)); // d8
        g.board[0][3] = Some(Piece::new(Side::Black, Kind::Rook)); // d1
        g.turn = Side::White;
        g.flip_phase();
        assert_eq!(g.phase, Phase::Checkers);
        assert!(
            g.piece_at((0, 7)).unwrap().crowned,
            "белая пешка на a8 стала дамкой и при «Дамки: пешки»"
        );
        assert!(
            g.piece_at((0, 0)).unwrap().crowned,
            "чёрная пешка на a1 стала дамкой и при «Дамки: пешки»"
        );
        assert!(
            !g.piece_at((3, 7)).unwrap().crowned,
            "ферзь на d8 при «Дамки: пешки» не коронуётся"
        );
        assert!(
            !g.piece_at((3, 0)).unwrap().crowned,
            "ладья на d1 при «Дамки: пешки» не коронуётся"
        );
    }

    /// Корона (дамка) сохраняется между шашечными фазами: пешка, ставшая
    /// дамкой, в следующей шашечной фазе снова дамка, даже если отошла с
    /// последнего ряда. Чип «Пешка-дамка → ферзь» превращает её в ферзя.
    #[test]
    fn crown_persists_across_phases() {
        let mut g = test_game();
        g.nature = Nature::Hybrid;
        g.board = [[None; 8]; 8];
        g.phase = Phase::Checkers;
        g.board[0][4] = Some(Piece::new(Side::White, Kind::King)); // e1
        g.board[7][4] = Some(Piece::new(Side::Black, Kind::King)); // e8
        let mut pawn = Piece::new(Side::White, Kind::Pawn);
        pawn.crowned = true;
        g.board[5][5] = Some(pawn); // f6
        g.turn = Side::Black;
        g.damka_pawn_queen = true;
        g.promotion_choice = false;
        g.flip_phase(); // → шахматы: ферзь на f6
        assert_eq!(g.piece_at((5, 5)).unwrap().kind, Kind::Queen);
        g.flip_phase(); // → шашки: корона осталась
        let p = g.piece_at((5, 5)).unwrap();
        assert!(p.crowned, "корона сохраняется при возврате в шашки");
        assert_eq!(p.kind, Kind::Queen, "вид фигуры тоже сохранён");
        g.mandatory_capture = false;
        g.turn = Side::White;
        let moves = g.moves_for((5, 5));
        let far = moves.iter().any(|m| {
            let df = (m.to.0 as i32 - 5).abs();
            let dr = (m.to.1 as i32 - 5).abs();
            df == dr && df > 1
        });
        assert!(far, "дамка-ферзь летит по диагонали: {:?}", moves);
    }

    #[test]
    fn state_export_import_preserves_hash() {
        let mut g = test_game();
        let mv = g.all_moves()[0];
        g.apply(mv);
        let mv2 = g.all_moves()[0];
        g.apply(mv2);
        g.phase_left = 13.5;
        g.move_left = 33.3;
        g.seed_rng(0x1234_5678);
        g.crown_non_pawns = true;
        g.mandatory_capture = false;
        g.damka_pawn_queen = false;
        let data = g.export_state();
        let mut back = test_game();
        assert!(back.import_state(&data));
        assert_eq!(back.turn, g.turn);
        assert_eq!(back.phase, g.phase);
        assert_eq!(back.ply, g.ply);
        assert_eq!(back.rng_state, 0x1234_5678);
        assert!((back.phase_left - 13.5).abs() < 0.001);
        assert!((back.move_left - 33.3).abs() < 0.001);
        assert!(back.crown_non_pawns);
        assert!(!back.mandatory_capture);
        assert!(!back.damka_pawn_queen, "чип «Пешка-дамка → ферзь» переносится");
        assert_eq!(
            crate::net::position_hash(&back),
            crate::net::position_hash(&g),
            "хеши позиций совпадают после переноса"
        );
        // Повреждённые данные отклоняются. Хвост «Ловушек» необязателен
        // (старые сборки его не присылают), поэтому отрезаем больше — до
        // обязательной части состояния (хвост: 51 байт ловушек + 17 новых).
        assert!(!back.import_state(&data[..data.len() - 140]));
        assert!(!back.import_state(b"XXXX"));
    }

    #[test]
    fn initial_chess_moves() {
        let g = test_game();
        assert_eq!(g.all_moves().len(), 20, "у белых 20 ходов в начале");
        assert!(g.king_sq(Side::White).is_some());
        assert!(g.king_sq(Side::Black).is_some());
    }

    #[test]
    fn initial_position_has_16_pieces_each() {
        let g = test_game();
        assert_eq!(g.count(Side::White), 16, "у белых 16 фигур");
        assert_eq!(g.count(Side::Black), 16, "у чёрных 16 фигур");
    }

    #[test]
    fn checkers_start_without_damki() {
        let g = test_game();
        assert!(
            g.board.iter().flatten().flatten().all(|p| !p.is_damka()),
            "в начале шашечной фазы дамок нет"
        );
    }

    #[test]
    fn checker_crowns_on_last_rank() {
        let mut g = test_game();
        g.board = [[None; 8]; 8];
        g.phase = Phase::Checkers;
        g.board[6][0] = Some(Piece::new(Side::White, Kind::Pawn)); // a7
        g.board[7][7] = Some(Piece::new(Side::Black, Kind::King)); // h8
        g.turn = Side::White;
        let mv = Move {
            from: (0, 6),
            to: (1, 7),
            captured: None,
        };
        g.apply(mv);
        let p = g.piece_at((1, 7)).unwrap();
        assert!(p.crowned, "простая шашка на последнем ряду стала дамкой");
        assert!(p.is_damka());
    }

    #[test]
    fn black_checker_crowns_on_last_rank() {
        let mut g = test_game();
        g.board = [[None; 8]; 8];
        g.phase = Phase::Checkers;
        g.board[1][1] = Some(Piece::new(Side::Black, Kind::Pawn)); // b2
        g.turn = Side::Black;
        let mv = Move {
            from: (1, 1),
            to: (0, 0),
            captured: None,
        };
        g.apply(mv);
        let p = g.piece_at((0, 0)).unwrap();
        assert!(p.crowned, "чёрная шашка на последнем ряду стала дамкой");
        assert!(p.is_damka());
    }

    #[test]
    fn checker_crowns_and_continues_as_damka() {
        let mut g = test_game();
        g.board = [[None; 8]; 8];
        g.phase = Phase::Checkers;
        g.board[5][1] = Some(Piece::new(Side::White, Kind::Pawn)); // b6
        g.board[6][2] = Some(Piece::new(Side::Black, Kind::Pawn)); // c7
        g.board[5][5] = Some(Piece::new(Side::Black, Kind::Pawn)); // f6
        g.turn = Side::White;
        let mv = Move {
            from: (1, 5),
            to: (3, 7),
            captured: Some((2, 6)),
        };
        g.apply(mv);
        let p = g.piece_at((3, 7)).unwrap();
        assert!(p.crowned, "шашка стала дамкой на последнем ряду");
        assert_eq!(g.chain, Some((3, 7)), "серия взятий продолжается");
        assert!(
            g.legal.iter().any(|m| m.to == (6, 4)),
            "дамка продолжает серию дальним взятием f6"
        );
    }

    #[test]
    fn move_history_records_piece_and_coords() {
        let mut g = test_game();
        g.apply(Move {
            from: (4, 1),
            to: (4, 3),
            captured: None,
        });
        assert_eq!(g.history.len(), 1);
        let m = &g.history[0];
        assert_eq!(m.side, Side::White);
        assert_eq!(m.kind, Kind::Pawn);
        assert_eq!(m.from, (4, 1));
        assert_eq!(m.to, (4, 3));
        assert_eq!(m.phase, Phase::Chess);
        assert!(m.captured.is_none());
        assert_eq!(sq_name(m.from), "e2");
        assert_eq!(sq_name(m.to), "e4");
    }

    #[test]
    fn chess_king_cannot_be_captured() {
        let mut g = test_game();
        g.board = [[None; 8]; 8];
        g.board[0][4] = Some(Piece::new(Side::White, Kind::King)); // e1
        g.board[7][7] = Some(Piece::new(Side::Black, Kind::King)); // h8
        g.board[6][5] = Some(Piece::new(Side::White, Kind::Knight)); // f7
        g.turn = Side::White;
        assert!(
            g.chess_from((5, 6)).iter().all(|m| m.to != (7, 7)),
            "в шахматах короля не бьют — только шах/мат"
        );
        g.apply(Move {
            from: (5, 6),
            to: (7, 7),
            captured: Some((7, 7)),
        });
        assert!(!g.is_over(), "король не может быть съеден");
        assert!(g.piece_at((7, 7)).is_some(), "король остался на доске");
    }

    #[test]
    fn transition_gives_checked_king_a_move() {
        let mut g = test_game();
        // Проверяем именно автопревращение: по умолчанию теперь выбор фигуры.
        g.promotion_choice = false;
        g.board = [[None; 8]; 8];
        g.phase = Phase::Checkers;
        g.turn = Side::White;
        g.board[0][0] = Some(Piece::new(Side::White, Kind::King)); // a1
        g.board[7][6] = Some(Piece::new(Side::Black, Kind::King)); // g8
        g.board[7][3] = Some(Piece::new(Side::White, Kind::Pawn)); // d8
        g.flip_phase();
        assert_eq!(g.phase, Phase::Chess);
        assert_eq!(g.turn, Side::Black, "король под шахом получает ход");
        assert!(matches!(g.status, Status::Check(Side::Black)));
        // Возврат хода после смены фаз — тоже в заметках (видно в логе).
        assert_eq!(g.notes.len(), 1, "заметка о возврате хода после смены фаз");
        assert!(g.notes[0].1.contains("после смены фаз"));
    }

    #[test]
    fn pawn_cannot_jump_over_piece() {
        let mut g = test_game();
        g.board[1][4] = None; // e2 убрана
        g.board[2][4] = Some(Piece::new(Side::White, Kind::Pawn)); // e3
        let moves = g.chess_from((4, 2));
        assert!(moves.iter().all(|m| m.to.1 != 4), "e4 занята своей пешкой");
    }

    #[test]
    fn checkers_mandatory_capture() {
        let mut g = test_game();
        g.board = [[None; 8]; 8];
        g.phase = Phase::Checkers;
        g.board[3][2] = Some(Piece::new(Side::White, Kind::Pawn)); // c4
        g.board[4][3] = Some(Piece::new(Side::Black, Kind::Pawn)); // d5
        g.turn = Side::White;
        let moves = g.all_moves();
        assert_eq!(moves.len(), 1);
        assert_eq!(moves[0].to, (4, 5)); // e6
        assert_eq!(moves[0].captured, Some((3, 4)));
    }

    #[test]
    fn damka_flies_and_captures_at_distance() {
        let mut g = test_game();
        g.board = [[None; 8]; 8];
        g.phase = Phase::Checkers;
        let mut damka = Piece::new(Side::White, Kind::Rook);
        damka.crowned = true;
        g.board[0][0] = Some(damka); // a1 — дамка
        g.board[3][3] = Some(Piece::new(Side::Black, Kind::Pawn)); // d4
        g.turn = Side::White;
        let moves = g.all_moves();
        assert!(moves.iter().any(|m| m.to == (5, 5) && m.captured == Some((3, 3))));
        assert!(moves.iter().any(|m| m.to == (6, 6)));
    }

    #[test]
    fn royal_capture_ends_game_in_checkers() {
        let mut g = test_game();
        g.board = [[None; 8]; 8];
        g.phase = Phase::Checkers;
        g.board[3][2] = Some(Piece::new(Side::White, Kind::Pawn)); // c4
        g.board[4][3] = Some(Piece::new(Side::Black, Kind::King)); // d5
        g.turn = Side::White;
        let moves = g.all_moves();
        let mv = moves[0];
        g.apply(mv);
        assert_eq!(g.winner(), Some(Side::White));
    }

    #[test]
    fn phase_flip_changes_rules() {
        let mut g = test_game();
        g.twilight_by_moves = false;
        g.phase_left = 0.05;
        g.tick(0.05);
        assert!(g.trans > 0.0, "переход начался");
        for _ in 0..40 {
            g.tick(0.1);
        }
        assert_eq!(g.phase, Phase::Checkers);
        // в шашках пешка e2 не может пойти на e4
        assert!(g.moves_for((4, 1)).iter().all(|m| m.to != (4, 3)));
        // а по диагонали — может
        assert!(g.moves_for((4, 1)).iter().any(|m| m.to == (3, 2) || m.to == (5, 2)));
    }

    #[test]
    fn phase_lengths_are_independent() {
        let mut g = test_game();
        g.twilight_by_moves = false;
        assert_eq!(g.chess_len, 25.0);
        assert_eq!(g.checkers_len, 25.0);
        g.set_len(Phase::Chess, 10.0);
        g.set_len(Phase::Checkers, 40.0);
        assert_eq!(g.phase_left, 10.0, "текущая шахматная фаза перезапущена");
        g.phase_left = 0.05;
        g.tick(0.05);
        while g.phase == Phase::Chess {
            g.tick(0.1);
        }
        assert!(
            (g.phase_left - 40.0).abs() < 0.2,
            "после перехода включилось своё время шашек: {}",
            g.phase_left
        );
    }

    #[test]
    fn auto_phase_intervals_vary_and_stay_in_range() {
        let mut g = test_game();
        g.auto_max = 60.0;
        g.seed_rng(0x1234_5678_9ABC_DEF1);
        g.set_auto(true);
        let mut prev = g.phase_left;
        assert!((MIN_AUTO_SECS..=MAX_PHASE).contains(&prev), "{prev}");
        for _ in 0..12 {
            g.flip_phase();
            let next = g.phase_left;
            assert!((MIN_AUTO_SECS..=MAX_PHASE).contains(&next), "{next}");
            assert!(
                (next - prev).abs() >= 1.0 || g.auto_max <= MIN_AUTO_SECS,
                "соседние интервалы разные: {prev} и {next}"
            );
            prev = next;
        }
    }

    #[test]
    fn check_and_mate() {
        let mut g = test_game();
        g.board = [[None; 8]; 8];
        g.board[0][4] = Some(Piece::new(Side::White, Kind::King)); // e1
        g.board[7][7] = Some(Piece::new(Side::Black, Kind::King)); // h8
        g.board[7][0] = Some(Piece::new(Side::White, Kind::Rook)); // a8
        g.board[6][6] = Some(Piece::new(Side::Black, Kind::Pawn)); // g7
        g.board[6][7] = Some(Piece::new(Side::Black, Kind::Pawn)); // h7
        g.turn = Side::Black;
        g.refresh_status();
        assert_eq!(g.winner(), Some(Side::White));
    }

    #[test]
    fn check_is_reported() {
        let mut g = test_game();
        g.board = [[None; 8]; 8];
        g.board[0][4] = Some(Piece::new(Side::White, Kind::King)); // e1
        g.board[7][4] = Some(Piece::new(Side::Black, Kind::Rook)); // e8
        g.board[7][7] = Some(Piece::new(Side::Black, Kind::King)); // h8
        g.turn = Side::White;
        assert!(g.in_check(Side::White));
        let moves = g.all_moves();
        assert!(moves.iter().all(|m| m.from == (4, 0)), "из-под шаха только король");
    }

    #[test]
    fn stalemate_starts_twilight() {
        let mut g = test_game();
        g.board = [[None; 8]; 8];
        g.board[7][0] = Some(Piece::new(Side::Black, Kind::King)); // a8
        g.board[5][2] = Some(Piece::new(Side::White, Kind::King)); // c6
        g.board[5][1] = Some(Piece::new(Side::White, Kind::Queen)); // b6
        g.turn = Side::Black;
        g.refresh_status();
        assert!(matches!(g.status, Status::Playing), "пат не ничья: {:?}", g.status);
        assert!(g.trans > 0.0, "пат запускает сумерки");
        assert_eq!(g.winner(), None);
    }

    #[test]
    fn pawn_promotes_to_queen() {
        let mut g = test_game();
        g.promotion_choice = true;
        g.board = [[None; 8]; 8];
        g.board[0][4] = Some(Piece::new(Side::White, Kind::King)); // e1
        g.board[7][7] = Some(Piece::new(Side::Black, Kind::King)); // h8
        g.board[6][0] = Some(Piece::new(Side::White, Kind::Pawn)); // a7
        g.turn = Side::White;
        let mv = g
            .moves_for((0, 6))
            .into_iter()
            .find(|m| m.to == (0, 7))
            .unwrap();
        g.apply(mv);
        assert_eq!(g.pending_promotion, Some((0, 7)), "пешка ждёт выбора");
        assert_eq!(g.turn, Side::White, "ход ещё не передан");
        g.choose_promotion(Kind::Queen);
        assert_eq!(g.piece_at((0, 7)).unwrap().kind, Kind::Queen);
        assert_eq!(g.turn, Side::Black);
        assert!(g.log.last().unwrap().contains("=Ф"));
    }

    #[test]
    fn pawn_promotes_to_queen_by_default() {
        let mut g = test_game();
        // Проверяем именно автопревращение: по умолчанию теперь выбор фигуры.
        g.promotion_choice = false;
        g.board = [[None; 8]; 8];
        g.board[0][4] = Some(Piece::new(Side::White, Kind::King)); // e1
        g.board[7][7] = Some(Piece::new(Side::Black, Kind::King)); // h8
        g.board[6][0] = Some(Piece::new(Side::White, Kind::Pawn)); // a7
        g.turn = Side::White;
        let mv = Move {
            from: (0, 6),
            to: (0, 7),
            captured: None,
        };
        g.apply(mv);
        assert_eq!(g.pending_promotion, None, "по умолчанию без диалога");
        assert_eq!(g.piece_at((0, 7)).unwrap().kind, Kind::Queen);
        assert_eq!(g.turn, Side::Black);
        assert!(g.log.last().unwrap().contains("=Ф"));
    }

    #[test]
    fn pawn_can_promote_to_any_piece() {
        for kind in [Kind::Queen, Kind::Rook, Kind::Bishop, Kind::Knight] {
            let mut g = test_game();
            g.promotion_choice = true;
            g.board = [[None; 8]; 8];
            g.board[0][4] = Some(Piece::new(Side::White, Kind::King)); // e1
            g.board[7][7] = Some(Piece::new(Side::Black, Kind::King)); // h8
            g.board[6][0] = Some(Piece::new(Side::White, Kind::Pawn)); // a7
            g.turn = Side::White;
            let mv = Move {
                from: (0, 6),
                to: (0, 7),
                captured: None,
            };
            g.apply(mv);
            g.choose_promotion(kind);
            assert_eq!(g.piece_at((0, 7)).unwrap().kind, kind);
            assert_eq!(g.turn, Side::Black);
        }
    }

    #[test]
    fn flip_promotes_all_to_queens_by_default() {
        let mut g = test_game();
        // Проверяем именно автопревращение: по умолчанию теперь выбор фигуры.
        g.promotion_choice = false;
        g.board = [[None; 8]; 8];
        g.phase = Phase::Checkers;
        g.board[0][4] = Some(Piece::new(Side::White, Kind::King)); // e1
        g.board[0][7] = Some(Piece::new(Side::Black, Kind::King)); // a8
        let mut e8 = Piece::new(Side::White, Kind::Pawn);
        e8.crowned = true;
        let mut h8 = Piece::new(Side::White, Kind::Pawn);
        h8.crowned = true;
        g.board[7][4] = Some(e8);
        g.board[7][7] = Some(h8);
        g.turn = Side::White;
        g.flip_phase();
        assert_eq!(g.pending_promotion, None, "по умолчанию без диалога");
        assert_eq!(g.piece_at((4, 7)).unwrap().kind, Kind::Queen);
        assert_eq!(g.piece_at((7, 7)).unwrap().kind, Kind::Queen);
    }

    // ---------- «Ловушки» (прототип) ----------

    /// Заготовка: пустая доска «Сумерек», два короля по углам, шашечная
    /// фаза, ход белых, ловушки включены, бой не обязателен.
    fn traps_game() -> Game {
        let mut g = test_game();
        g.nature = Nature::Hybrid;
        g.phase = Phase::Checkers;
        g.twilight_by_moves = true;
        g.chess_moves = 8;
        g.checkers_moves = 8;
        g.plies_in_phase = 0;
        g.mandatory_capture = false;
        g.go_traps = true;
        g.board = [[None; 8]; 8];
        g.board[0][0] = Some(Piece::new(Side::White, Kind::King)); // a1
        g.board[7][7] = Some(Piece::new(Side::Black, Kind::King)); // h8
        g.turn = Side::White;
        g.log.clear();
        g.history.clear();
        g.snapshots.clear();
        g
    }

    fn trap_v(i: usize, j: usize) -> usize {
        traps::vertex(i, j).expect("внутреннее пересечение")
    }

    /// Ход-камень из all_moves по координатам пересечения.
    fn stone_move(g: &Game, i: usize, j: usize) -> Move {
        g.all_moves()
            .into_iter()
            .find(|m| m.from == (i, j) && m.to == (i, j))
            .unwrap_or_else(|| panic!("нет хода-камня ({i},{j})"))
    }

    /// Два своих камня на диагонали клетки ловят фигуру противника; камни и
    /// фигура исчезают вместе и в игру не возвращаются: пул врага не растёт,
    /// счётчики ловушек ведутся отдельно.
    #[test]
    fn go_mine_two_diagonal_stones_capture_and_consume() {
        let mut g = traps_game();
        g.go_pool = [2, 0];
        g.board[3][3] = Some(Piece::new(Side::Black, Kind::Pawn)); // d4 — под миной
        // Первый камень (d4, нижний левый угол) — мины ещё нет.
        g.apply(stone_move(&g, 3, 3));
        assert!(g.board[3][3].is_some(), "одного камня мало");
        assert_eq!(g.go_pool, [1, 0], "камень потрачен");
        assert_eq!(g.go_stones[0].count_ones(), 1);
        // Второй камень — на противоположном углу той же диагонали.
        g.turn = Side::White;
        g.apply(stone_move(&g, 4, 4));
        assert!(g.board[3][3].is_none(), "фигура на мине снята");
        assert_eq!(g.go_stones, [0, 0], "камни мины исчезли вместе с фигурой");
        assert_eq!(g.go_pool, [0, 0], "потрачены оба камня");
        assert_eq!(g.go_pool[traps::side_idx(Side::Black)], 0, "пойманная фигура камней не даёт");
        assert_eq!(g.captured_by_white, 1);
        assert_eq!(g.go_caught, [1, 0], "поймано минами: 1 у белых");
        assert_eq!(g.go_spent, [2, 0], "истрачено камней: 2 у белых");
        let last = g.history.last().expect("история");
        assert_eq!(last.from, last.to, "запись камня: from == to");
        assert_eq!(last.captured, Some((Side::Black, Kind::Pawn)));
        assert_eq!(g.no_capture_plies(), 0, "поимка миной — это взятие");
        assert_eq!(g.turn, Side::Black, "ход перешёл сопернику");
        // Занятое пересечение второй раз не занять: после взрыва точка (3,3)
        // свободна — ставим туда камень и пробуем поставить ещё раз.
        g.turn = Side::White;
        g.go_pool = [2, 0];
        g.apply(stone_move(&g, 3, 3));
        assert_eq!(g.go_stones[0].count_ones(), 1, "камень встал");
        g.turn = Side::White;
        g.go_pool = [2, 0];
        g.apply(Move { from: (3, 3), to: (3, 3), captured: None });
        assert_eq!(g.go_stones[0].count_ones(), 1, "на занятую точку камень не ставится");
        assert_eq!(g.go_pool, [2, 0], "и пул не тратится");
    }

    /// Обычное взятие даёт владельцу срубленной фигуры камни: пешка/шашка —
    /// 1, сильная фигура и дамка — 2.
    #[test]
    fn go_pool_grows_from_ordinary_captures() {
        let mut g = traps_game();
        g.board[2][2] = Some(Piece::new(Side::White, Kind::Pawn)); // c3
        g.board[3][3] = Some(Piece::new(Side::Black, Kind::Pawn)); // d4
        g.apply(Move {
            from: (2, 2),
            to: (4, 4),
            captured: Some((3, 3)),
        });
        assert_eq!(g.go_pool, [0, 1], "чёрным за пешку — 1 камень");

        let mut h = traps_game();
        h.board[2][2] = Some(Piece::new(Side::White, Kind::Pawn));
        h.board[3][3] = Some(Piece::new(Side::Black, Kind::Knight));
        h.apply(Move {
            from: (2, 2),
            to: (4, 4),
            captured: Some((3, 3)),
        });
        assert_eq!(h.go_pool, [0, 2], "чёрным за коня — 2 камня");

        let mut d = traps_game();
        d.board[2][2] = Some(Piece::new(Side::White, Kind::Pawn));
        let mut damka = Piece::new(Side::Black, Kind::Pawn);
        damka.crowned = true;
        d.board[3][3] = Some(damka);
        d.apply(Move {
            from: (2, 2),
            to: (4, 4),
            captured: Some((3, 3)),
        });
        assert_eq!(d.go_pool, [0, 2], "чёрным за дамку — 2 камня");

        // Пики без камней: ловушки выключены — пул не растёт.
        let mut off = traps_game();
        off.go_traps = false;
        off.board[2][2] = Some(Piece::new(Side::White, Kind::Pawn));
        off.board[3][3] = Some(Piece::new(Side::Black, Kind::Pawn));
        off.apply(Move {
            from: (2, 2),
            to: (4, 4),
            captured: Some((3, 3)),
        });
        assert_eq!(off.go_pool, [0, 0], "без ловушек пул пуст");
    }

    /// Фигура, вставшая на мину (тихим ходом), гибнет вместе с камнями:
    /// ни превращения, ни серии; пул врага не растёт, камни истрачены.
    #[test]
    fn go_moving_into_mine_kills_mover_with_stones() {
        let mut g = traps_game();
        g.board[2][2] = Some(Piece::new(Side::White, Kind::Pawn)); // c3 → d4
        g.go_stones[traps::side_idx(Side::Black)] =
            (1u64 << trap_v(3, 3)) | (1u64 << trap_v(4, 4)); // мина на d4
        g.apply(Move {
            from: (2, 2),
            to: (3, 3),
            captured: None,
        });
        assert!(g.board[3][3].is_none(), "фигура на мине снята");
        assert_eq!(g.go_stones, [0, 0], "камни мины исчезли");
        assert_eq!(g.go_pool, [0, 0], "за снятую миной фигуру камней не дают");
        assert_eq!(g.captured_by_black, 1);
        assert_eq!(g.go_caught, [0, 1]);
        assert_eq!(g.go_spent, [0, 2]);
        assert_eq!(g.history.last().unwrap().captured, Some((Side::White, Kind::Pawn)));
        assert_eq!(g.no_capture_plies(), 0);
        assert_eq!(g.turn, Side::Black);
        assert_eq!(g.chain, None, "серии нет — фигура погибла");
    }

    /// Взятие с приземлением на мину: жертва даёт камни своему владельцу,
    /// а бьющая фигура гибнет вместе с камнями; серия обрывается.
    #[test]
    fn go_capture_landing_on_mine_kills_mover() {
        let mut g = traps_game();
        g.board[2][2] = Some(Piece::new(Side::White, Kind::Pawn)); // c3
        g.board[3][3] = Some(Piece::new(Side::Black, Kind::Pawn)); // d4 — жертва
        g.go_stones[traps::side_idx(Side::Black)] =
            (1u64 << trap_v(5, 4)) | (1u64 << trap_v(4, 5)); // мина на e5
        g.apply(Move {
            from: (2, 2),
            to: (4, 4),
            captured: Some((3, 3)),
        });
        assert!(g.board[4][4].is_none(), "бьющая фигура погибла на мине");
        assert_eq!(g.go_stones, [0, 0]);
        assert_eq!(g.go_pool, [0, 1], "за d4 чёрные получили камень");
        assert_eq!(g.go_pool[0], 0, "мина камней не возвращает");
        assert_eq!((g.captured_by_white, g.captured_by_black), (1, 1));
        assert_eq!(g.go_caught, [0, 1]);
        assert_eq!(g.go_spent, [0, 2]);
        assert_eq!(g.chain, None, "серия оборвана гибелью бьющей");
        assert_eq!(g.turn, Side::Black);
    }

    /// Камень ставится только «не в толпе»: если у точки (пересечения) две
    /// фигуры на прилегающих клетках — нельзя; у отдельно стоящей фигуры и
    /// на пустом месте (заранее) — можно.
    #[test]
    fn go_stones_only_where_not_crowded() {
        let mut g = traps_game();
        g.go_pool = [2, 0];
        g.board[3][3] = Some(Piece::new(Side::Black, Kind::Pawn)); // d4
        g.board[4][4] = Some(Piece::new(Side::Black, Kind::Pawn)); // e5 — по диагонали
        let stones: Vec<(usize, usize)> = g
            .all_moves()
            .into_iter()
            .filter(|m| m.from == m.to)
            .map(|m| m.from)
            .collect();
        // Общий угол d4 и e5 — (4,4): вокруг две фигуры → «толпа».
        assert!(!stones.contains(&(4, 4)), "общий угол двух фигур — нельзя");
        // Углы только d4: (4,3) и (3,4) — вокруг по одной фигуре → можно.
        assert!(stones.contains(&(4, 3)), "угол d4 (4,3) — можно");
        assert!(stones.contains(&(3, 4)), "угол d4 (3,4) — можно");
        // Пустое место — камни ставятся заранее, если к точке есть открытый
        // проход от своего края (здесь доска почти пустая — проход везде).
        assert!(stones.contains(&(2, 5)), "пустое пересечение в шашечной зоне — можно заранее");
        assert!(stones.contains(&(6, 2)), "пустое пересечение — можно заранее");
        // Постановка в «толпе» отклоняется и пул не тратится.
        g.apply(Move { from: (4, 4), to: (4, 4), captured: None });
        assert_eq!(g.go_stones[0].count_ones(), 0, "камень в толпу не встал");
        assert_eq!(g.go_pool, [2, 0], "пул не потрачен");
        // Диагональ вокруг d4 натягивается: (4,3) + (3,4) — мина.
        g.apply(stone_move(&g, 4, 3));
        assert!(g.board[3][3].is_some(), "одного камня мало");
        assert_eq!(g.go_pool, [1, 0], "один камень потрачен");
        g.turn = Side::White;
        g.apply(stone_move(&g, 3, 4));
        assert!(g.board[3][3].is_none(), "d4 поймана второй диагональю");
        assert_eq!(g.go_pool, [0, 0], "второй камень потрачен");
        assert_eq!(g.go_caught, [1, 0]);
    }

    /// Замкнутая мина без жертвы запускает «камни → контур зоны»: клетка
    /// запоминается, камни пары — в `zone_anim_stones`, а по `tick` анимация
    /// доходит до конца и обнуляется. Мина, сработавшая сразу, зоны не оставляет.
    #[test]
    fn stone_mine_completion_starts_zone_morph() {
        let mut g = traps_game();
        g.go_pool = [2, 0];
        g.apply(stone_move(&g, 4, 3));
        assert_eq!(
            (g.zone_anim, g.zone_anim_cells),
            (1.0, 0),
            "полумина — ещё не зона"
        );
        g.turn = Side::White;
        g.apply(stone_move(&g, 3, 4));
        let cell_bit = 1u64 << (3 * 8 + 3); // d4
        assert_eq!(g.zone_anim, 0.0, "замкнутая мина запускает анимацию");
        assert_eq!(g.zone_anim_cells, cell_bit, "зона — клетка d4");
        let pair = (1u64 << trap_v(4, 3)) | (1u64 << trap_v(3, 4));
        assert_eq!(g.zone_anim_stones, [pair, 0], "тают камни новой пары");
        assert!(
            !traps::mines_on(&g.go_stones, Side::White, (3, 3)).is_empty(),
            "мина на d4 осталась в логике"
        );
        for _ in 0..3 {
            g.tick(0.1);
        }
        assert!(
            g.zone_anim > 0.0 && g.zone_anim < 1.0,
            "анимация идёт: {}",
            g.zone_anim
        );
        for _ in 0..20 {
            g.tick(0.1);
        }
        assert_eq!(g.zone_anim, 1.0, "анимация дошла до конца");
        assert_eq!(
            (g.zone_anim_cells, g.zone_anim_stones),
            (0, [0, 0]),
            "состояние анимации очищено"
        );

        // Мина с жертвой (чёрная пешка на d4): камни ушли вместе с фигурой —
        // зоны не остаётся, анимация не запускается.
        let mut h = traps_game();
        h.go_pool = [2, 0];
        h.board[3][3] = Some(Piece::new(Side::Black, Kind::Pawn)); // d4
        h.apply(stone_move(&h, 4, 3));
        h.turn = Side::White;
        h.apply(stone_move(&h, 3, 4));
        assert!(h.board[3][3].is_none(), "жертва снята");
        assert_eq!(
            (h.zone_anim, h.zone_anim_cells),
            (1.0, 0),
            "сработавшая мина зоны не оставляет"
        );
    }

    /// «Антидамка»: дамка под миной не гибнет, а становится простой шашкой;
    /// простая шашка по-прежнему гибнет; камни мины истрачены, зона деактивирована.
    #[test]
    fn mine_mode_anti_damka_demotes_damka_not_kills() {
        let mut g = traps_game();
        g.mine_mode = MineMode::AntiDamka;
        g.go_pool = [2, 0];
        let mut d = Piece::new(Side::Black, Kind::Pawn);
        d.crowned = true;
        g.board[3][3] = Some(d); // d4 — чёрная дамка
        g.apply(stone_move(&g, 4, 3));
        g.turn = Side::White;
        g.apply(stone_move(&g, 3, 4));
        let p = g.board[3][3].expect("дамка осталась на d4");
        assert!(!p.crowned, "дамка стала простой шашкой");
        assert_eq!(g.go_caught, [1, 0], "поймана миной");
        assert_eq!(g.captured_by_white, 0, "не снята — счёт взятий прежний");
        assert!(g.capture_log.is_empty(), "не снята — в журнал снятий не попала");
        assert_eq!(g.go_spent, [2, 0], "камни мины истрачены");
        assert_eq!(g.go_stones[0], 0, "зона деактивирована");
        assert_eq!(g.zone_anim, 1.0, "зоны-контура нет — мина сработала");

        // Простая шашка в том же режиме гибнет.
        let mut h = traps_game();
        h.mine_mode = MineMode::AntiDamka;
        h.go_pool = [2, 0];
        h.board[3][3] = Some(Piece::new(Side::Black, Kind::Pawn));
        h.apply(stone_move(&h, 4, 3));
        h.turn = Side::White;
        h.apply(stone_move(&h, 3, 4));
        assert!(h.board[3][3].is_none(), "простая шашка гибнет");
        assert_eq!(h.go_caught, [1, 0]);
        assert_eq!(h.capture_log.len(), 1, "снятая — в журнале");
        assert!(h.capture_log[0].mine);
    }

    /// «Антидамка»: король под миной не гибнет, а теряет дамку (bounded).
    /// В режиме «для всех» король по-прежнему вне ловушек.
    #[test]
    fn mine_mode_anti_damka_king_loses_damka_but_survives() {
        let mut g = traps_game();
        g.mine_mode = MineMode::AntiDamka;
        g.go_pool = [2, 0];
        g.board[3][3] = Some(Piece::new(Side::Black, Kind::King)); // d4
        g.apply(stone_move(&g, 4, 3));
        g.turn = Side::White;
        g.apply(stone_move(&g, 3, 4));
        let p = g.board[3][3].expect("король остался");
        assert_eq!(p.kind, Kind::King);
        assert!(p.bounded, "король потерял дамку");
        assert_eq!(g.go_caught, [1, 0]);
        assert!(g.capture_log.is_empty(), "король не снят");
        assert_eq!(g.go_spent, [2, 0], "камни мины истрачены");

        // «Для всех»: король вне ловушек — мина под ним не срабатывает.
        let mut h = traps_game();
        h.go_pool = [2, 0];
        h.board[3][3] = Some(Piece::new(Side::Black, Kind::King));
        h.apply(stone_move(&h, 4, 3));
        h.turn = Side::White;
        h.apply(stone_move(&h, 3, 4));
        let k = h.board[3][3].expect("король на месте");
        assert!(!k.bounded, "в «для всех» король вне ловушек");
        assert_eq!(h.go_caught, [0, 0], "никого не поймали");
        assert_eq!(h.go_stones[0].count_ones(), 2, "камни остались — зона ждёт");
    }

    /// Разжалованный король (bounded) в шашках ходит и бьёт как простая шашка,
    /// а обычный король — летит как дамка.
    #[test]
    fn bounded_king_moves_and_captures_like_simple_checker() {
        let mut g = traps_game();
        g.board = [[None; 8]; 8];
        g.board[0][0] = Some(Piece::new(Side::White, Kind::King)); // a1
        g.board[7][7] = Some(Piece::new(Side::Black, Kind::King)); // h8
        let mut k = Piece::new(Side::White, Kind::King);
        k.bounded = true;
        g.board[3][3] = Some(k); // d4
        g.turn = Side::White;
        let quiet: Vec<(usize, usize)> = g
            .all_moves()
            .into_iter()
            .filter(|m| m.from == (3, 3) && m.captured.is_none())
            .map(|m| m.to)
            .collect();
        assert_eq!(quiet.len(), 4, "только соседние клетки: {quiet:?}");
        for d in [(2, 2), (4, 2), (2, 4), (4, 4)] {
            assert!(quiet.contains(&d), "тихий ход на {d:?}");
        }

        // Обычный король (не разжалован) летит как дамка.
        let mut f = traps_game();
        f.board = [[None; 8]; 8];
        f.board[3][3] = Some(Piece::new(Side::White, Kind::King));
        f.board[7][7] = Some(Piece::new(Side::Black, Kind::King));
        f.turn = Side::White;
        let n = f
            .all_moves()
            .into_iter()
            .filter(|m| m.from == (3, 3))
            .count();
        assert!(n > 4, "обычный король летит по диагонали: {n} ходов");

        // Бьёт разжалованный король как простая шашка: прыжок через соседнюю
        // фигуру ровно на клетку за ней (а не на любое расстояние).
        let mut c = traps_game();
        c.board = [[None; 8]; 8];
        c.board[0][0] = Some(Piece::new(Side::White, Kind::King));
        c.board[7][7] = Some(Piece::new(Side::Black, Kind::King)); // h8
        let mut ck = Piece::new(Side::White, Kind::King);
        ck.bounded = true;
        c.board[3][3] = Some(ck); // d4
        c.board[4][4] = Some(Piece::new(Side::Black, Kind::Pawn)); // e5
        c.turn = Side::White;
        let caps: Vec<Move> = c
            .all_moves()
            .into_iter()
            .filter(|m| m.from == (3, 3) && m.captured.is_some())
            .collect();
        assert!(
            caps.iter().any(|m| m.to == (5, 5) && m.captured == Some((4, 4))),
            "прыжок через e5 на f6: {caps:?}"
        );
        assert!(
            !caps.iter().any(|m| m.to == (6, 6)),
            "дальше одной клетки не летит: {caps:?}"
        );
    }

    /// «Задержание»: камни остаются (зона не расходуется), вражеская фигура
    /// замирает на мине до смены фаз; ловит всякого, кто попадёт на зону.
    #[test]
    fn mine_mode_detain_freezes_piece_and_keeps_stones() {
        let mut g = traps_game();
        g.mine_mode = MineMode::Detain;
        g.go_pool = [2, 0];
        g.board[3][3] = Some(Piece::new(Side::Black, Kind::Pawn)); // d4
        g.apply(stone_move(&g, 4, 3));
        g.turn = Side::White;
        g.apply(stone_move(&g, 3, 4));
        let p = g.board[3][3].expect("задержанная фигура осталась");
        assert!(p.held, "фигура задержана");
        assert_eq!(g.go_caught, [1, 0], "поймана миной");
        assert_eq!(g.go_spent, [0, 0], "камни не истрачены");
        assert_eq!(g.go_stones[0].count_ones(), 2, "зона осталась на доске");
        assert!(g.capture_log.is_empty(), "никто не снят");
        assert_eq!(g.zone_anim, 0.0, "новую зону показываем анимацией");

        // Задержанная фигура не ходит.
        g.turn = Side::Black;
        assert!(
            g.all_moves().iter().all(|m| m.from != (3, 3)),
            "задержанная фигура не ходит"
        );

        // «Всякий раз»: как только клетка освободилась, следующий враг,
        // вставший на зону, тоже задерживается — камни всё ещё там.
        g.board[3][3] = None;
        g.board[4][2] = Some(Piece::new(Side::Black, Kind::Pawn)); // c5
        g.turn = Side::Black;
        let mv = g
            .all_moves()
            .into_iter()
            .find(|m| m.from == (2, 4) && m.to == (3, 3) && m.captured.is_none())
            .expect("ход c5-d4 на заминированную клетку");
        g.apply(mv);
        assert!(g.board[3][3].unwrap().held, "вторая фигура тоже задержана");
        assert_eq!(g.go_caught, [2, 0], "поймано минами: 2");
        assert_eq!(g.go_stones[0].count_ones(), 2, "зона по-прежнему на доске");

        // Смена фаз (шашки → шахматы) освобождает задержанную.
        g.phase = Phase::Checkers;
        g.flip_phase();
        assert_eq!(g.phase, Phase::Chess);
        assert!(!g.board[3][3].unwrap().held, "освобождена при переходе в шахматы");

        // Вернулись в шашки — мина снова «просыпается» и держит фигуру на зоне.
        g.flip_phase();
        assert_eq!(g.phase, Phase::Checkers);
        assert!(g.board[3][3].unwrap().held, "снова задержана: зона всё ещё там");
        assert_eq!(g.go_stones[0].count_ones(), 2, "камни остались");
    }

    /// «Задержание»: мина защищает свои фигуры от сруба — враг, срубивший
    /// фигуру, стоявшую на своей мине, сам задерживается на клетке
    /// приземления, и серия взятий обрывается. В других режимах защиты нет.
    #[test]
    fn mine_mode_detain_protects_piece_on_own_mine_from_capture() {
        let setup = |mode: MineMode| -> Game {
            let mut g = traps_game();
            g.mine_mode = mode;
            // Белая мина на d4: камни (4,3) и (3,4).
            g.go_stones[0] = (1u64 << trap_v(4, 3)) | (1u64 << trap_v(3, 4));
            g.board[3][3] = Some(Piece::new(Side::White, Kind::Pawn)); // d4 — своя мина
            g.board[4][2] = Some(Piece::new(Side::Black, Kind::Pawn)); // c5 — бьёт через d4
            g.board[1][5] = Some(Piece::new(Side::White, Kind::Pawn)); // f2 — продолжение e3xg1
            g.turn = Side::Black;
            g
        };
        let capture = |g: &Game| {
            g.all_moves()
                .into_iter()
                .find(|m| m.from == (2, 4) && m.to == (4, 2) && m.captured == Some((3, 3)))
                .expect("чёрные бьют c5xe3 через d4")
        };

        // «Задержание»: взятие есть, но бьющий задержан на e3 — серия оборвана.
        let mut g = setup(MineMode::Detain);
        let mv = capture(&g);
        g.apply(mv);
        assert!(g.board[3][3].is_none(), "белая шашка срублена");
        let b = g.board[2][4].expect("чёрная шашка на e3");
        assert!(b.held, "бьющий задержан миной");
        assert_eq!(g.go_caught, [1, 0], "поймано минами: +1 у белых");
        assert_eq!(g.go_spent, [0, 0], "камни не истрачены");
        assert_eq!(g.go_stones[0].count_ones(), 2, "зона осталась на доске");
        assert!(g.chain.is_none(), "серия взятий оборвана");
        assert_eq!(g.turn, Side::White, "ход перешёл белым");
        assert!(g.capture_log.iter().any(|c| !c.mine && c.sq == (3, 3)), "срублена обычным взятием");
        // Продолжения e3xg1 нет: задержанная фигура не бьёт.
        g.turn = Side::Black;
        assert!(
            g.all_moves().iter().all(|m| m.from != (4, 2)),
            "задержанный не бьёт дальше"
        );
        // Освобождение — как обычно, при переходе в шахматы.
        g.turn = Side::White;
        g.phase = Phase::Checkers;
        g.flip_phase();
        assert!(!g.board[2][4].unwrap().held, "при переходе в шахматы свободен");

        // В «для всех» мина так не защищает: после взятия серия продолжается.
        let mut h = setup(MineMode::All);
        let mv = capture(&h);
        h.apply(mv);
        let b = h.board[2][4].expect("чёрная шашка на e3");
        assert!(!b.held, "в «для всех» бьющий не задержан");
        assert_eq!(h.chain, Some((4, 2)), "серия продолжается");
        assert!(
            h.all_moves().iter().any(|m| m.from == (4, 2) && m.to == (6, 0) && m.captured == Some((5, 1))),
            "доступно продолжение e3xg1"
        );
        assert_eq!(h.go_caught, [0, 0], "в «для всех» мина не ловила");
    }

    /// Состояние переносит режим мин и флаги фигур (bounded/held).
    #[test]
    fn state_carries_mine_mode_and_piece_flags() {
        for mode in [MineMode::All, MineMode::AntiDamka, MineMode::Detain] {
            let mut g = traps_game();
            g.mine_mode = mode;
            let mut k = Piece::new(Side::Black, Kind::King);
            k.bounded = true;
            g.board[4][4] = Some(k);
            g.board[2][2] = Some(Piece {
                side: Side::Black,
                kind: Kind::Pawn,
                crowned: false,
                bounded: false,
                held: true,
            });
            let data = g.export_state();
            let mut b = Game::new(25.0);
            assert!(b.import_state(&data), "состояние читается: {mode:?}");
            assert_eq!(b.mine_mode, mode, "режим мин пережил перенос");
            assert!(b.board[4][4].unwrap().bounded, "король без дамки");
            assert!(b.board[2][2].unwrap().held, "задержанная");
        }
    }

    /// «Стена фигур»: сплошной ряд чужих фигур отрезает тыл — за стеной
    /// камень не поставить; щель в стене (пустая клетка, как d7 после d7–d5)
    /// открывает проход, и точки сразу за щелью становятся доступны.
    #[test]
    fn go_stones_wall_blocks_behind_until_gap() {
        let mut g = traps_game(); // ход белых; белый король a1, чёрный h8
        g.go_pool = [1, 0];
        // Сплошная стена чёрных пешек на 7-м ряду: a7…h7.
        for f in 0..8 {
            g.board[6][f] = Some(Piece::new(Side::Black, Kind::Pawn));
        }
        let stones = |gg: &Game| -> Vec<(usize, usize)> {
            gg.all_moves()
                .into_iter()
                .filter(|m| m.from == m.to)
                .map(|m| m.from)
                .collect()
        };
        let ws = stones(&g);
        // d8 — за стеной (вокруг одна фигура — d7 — «не в толпе» проходит),
        // но открытого прохода нет: стена сплошная.
        assert!(!ws.contains(&(3, 7)), "за сплошной стеной d8 — нельзя: {ws:?}");
        // Перед стеной — можно.
        assert!(ws.contains(&(3, 5)), "перед стеной (d6) — можно");
        assert!(ws.contains(&(4, 5)), "перед стеной (e6) — можно");

        // Щель: пешка d7 ушла (d7–d5) — d7 пуст.
        g.board[6][3] = None;
        let ws = stones(&g);
        assert!(ws.contains(&(3, 6)), "d7 в щели — можно");
        assert!(ws.contains(&(4, 6)), "e7 в щели — можно");
        assert!(ws.contains(&(3, 7)), "d8 за щелью — можно");
        assert!(ws.contains(&(4, 7)), "e8 за щелью — можно");
        // А за пешками, где щели нет, по-прежнему нельзя.
        assert!(!ws.contains(&(0, 7)), "a8 за пешками a7/b7 — нельзя");
        assert!(!ws.contains(&(6, 7)), "g8 за пешками g7/h7 — нельзя");

        // То же зеркально для чёрных: белая стена на 2-м ряду без щели.
        let mut b = traps_game();
        b.turn = Side::Black;
        b.go_pool = [0, 1];
        for f in 0..8 {
            b.board[1][f] = Some(Piece::new(Side::White, Kind::Pawn));
        }
        let bs = stones(&b);
        assert!(!bs.contains(&(3, 1)), "за сплошной белой стеной — нельзя");
        assert!(!bs.contains(&(3, 2)), "в стене без щели — нельзя");
        b.board[1][3] = None; // щель d2
        let bs = stones(&b);
        assert!(bs.contains(&(3, 2)), "d3 в щели d2 — можно");
        assert!(bs.contains(&(4, 2)), "e3 в щели d2 — можно");
        assert!(bs.contains(&(3, 1)), "d2 за щелью — можно");
        assert!(bs.contains(&(4, 1)), "e2 за щелью — можно");
    }

    /// Недвинутая фигура на стартовой клетке миной не ловится — «должна
    /// совершить выход из начальной позиции»; как только она сходит со
    /// старта (или её берут), мина срабатывает как обычно. Сама мина при
    /// этом не тратится.
    #[test]
    fn go_fresh_piece_is_not_mined_until_it_moves() {
        let mut g = traps_game();
        g.board[0][0] = None; // убираем белого короля a1, чтобы не мешал
        g.board[1][3] = Some(Piece::new(Side::White, Kind::Pawn)); // d2 — на старте, ещё не ходила
        // Чёрная мина на d2 поставлена вручную (проверяем правило «свежей»
        // фигуры, а не постановку).
        g.go_stones[traps::side_idx(Side::Black)] =
            (1u64 << trap_v(3, 1)) | (1u64 << trap_v(4, 2));
        assert!(g.is_fresh(Side::White, (3, 1)), "d2 — стартовая клетка");
        let n = g.fire_all_mines().killed.len();
        assert_eq!(n, 0, "недвинутую фигуру мина не берёт");
        assert!(g.board[1][3].is_some(), "d2 уцелела");
        assert_eq!(
            g.go_stones[traps::side_idx(Side::Black)].count_ones(),
            2,
            "мина осталась заряженной"
        );
        assert_eq!(g.go_caught, [0, 0], "никого не поймали");
        assert_eq!(g.go_spent, [0, 0], "камни мины не истрачены");
        // Фигура «сходила» (вышла со старта) — мина её теперь берёт.
        g.clear_fresh(Side::White, (3, 1));
        g.turn = Side::Black;
        let n = g.fire_all_mines().killed.len();
        assert_eq!(n, 1, "ходившая фигура поймана");
        assert!(g.board[1][3].is_none(), "d2 снята");
        assert_eq!(g.go_stones, [0, 0], "камни мины ушли");
        assert_eq!(g.go_caught, [0, 1]);
        assert_eq!(g.go_spent, [0, 2]);
    }

    /// Журнал снятий: обычное взятие — запись с весом (1 — пешка, 2 — конь
    /// или дамка), мина — с нулём и пометкой `mine`; `ply` — число полуходов
    /// после хода, которым фигура снята.
    #[test]
    fn go_capture_log_records_stones_and_mines() {
        let mut g = traps_game();
        g.board[2][2] = Some(Piece::new(Side::White, Kind::Pawn)); // c3
        g.board[3][3] = Some(Piece::new(Side::Black, Kind::Knight)); // d4
        g.apply(Move {
            from: (2, 2),
            to: (4, 4),
            captured: Some((3, 3)),
        });
        assert_eq!(g.capture_log.len(), 1);
        let n = g.capture_log[0];
        assert_eq!(
            (n.side, n.kind, n.damka, n.stones, n.mine, n.ply, n.sq),
            (Side::Black, Kind::Knight, false, 2, false, 1, (3, 3)),
            "конь — 2 камня, запись видна после первого полухода; клетка — d4"
        );

        // Пешка — 1 камень; дамка (коронованная пешка) — 2.
        let mut h = traps_game();
        h.board[2][2] = Some(Piece::new(Side::White, Kind::Pawn));
        h.board[3][3] = Some(Piece::new(Side::Black, Kind::Pawn));
        h.apply(Move {
            from: (2, 2),
            to: (4, 4),
            captured: Some((3, 3)),
        });
        assert_eq!((h.capture_log[0].stones, h.capture_log[0].kind), (1, Kind::Pawn));
        assert_eq!(h.capture_log[0].sq, (3, 3), "клетка снятой фигуры");

        let mut d = traps_game();
        d.board[2][2] = Some(Piece::new(Side::White, Kind::Pawn));
        let mut damka = Piece::new(Side::Black, Kind::Pawn);
        damka.crowned = true;
        d.board[3][3] = Some(damka);
        d.apply(Move {
            from: (2, 2),
            to: (4, 4),
            captured: Some((3, 3)),
        });
        assert_eq!((d.capture_log[0].stones, d.capture_log[0].damka), (2, true));
        assert_eq!(d.capture_log[0].sq, (3, 3));

        // Без «Ловушек» запись есть, но камней ноль: значков не будет.
        let mut off = traps_game();
        off.go_traps = false;
        off.board[2][2] = Some(Piece::new(Side::White, Kind::Pawn));
        off.board[3][3] = Some(Piece::new(Side::Black, Kind::Pawn));
        off.apply(Move {
            from: (2, 2),
            to: (4, 4),
            captured: Some((3, 3)),
        });
        assert_eq!(off.capture_log.len(), 1);
        assert_eq!((off.capture_log[0].stones, off.capture_log[0].mine), (0, false));
    }

    /// Фигура, снятая миной (стрельба камнем, ход на мину, взятие с
    /// приземлением на мину, мины при смене фаз), попадает в журнал с нулём
    /// камней и пометкой `mine` — «перечёркнутый камешек».
    #[test]
    fn go_capture_log_marks_every_mine_kill_with_zero_stones() {
        // 1) Стрельба камнем: второй камень добирает мину на d4.
        let mut g = traps_game();
        g.go_pool = [2, 0];
        g.board[3][3] = Some(Piece::new(Side::Black, Kind::Pawn)); // d4 — под миной
        g.apply(stone_move(&g, 3, 3));
        assert!(g.capture_log.is_empty(), "полумина ещё никого не сняла");
        g.turn = Side::White;
        g.apply(stone_move(&g, 4, 4));
        assert_eq!(g.capture_log.len(), 1);
        let n = g.capture_log[0];
        assert_eq!(
            (n.side, n.kind, n.stones, n.mine, n.ply, n.sq),
            (Side::Black, Kind::Pawn, 0, true, 2, (3, 3)),
            "снятая миной пешка камней не дала; клетка — d4"
        );

        // 2) Ход на мину: гибнет сама ходившая фигура.
        let mut g = traps_game();
        g.board[2][2] = Some(Piece::new(Side::White, Kind::Pawn)); // c3 → d4
        g.go_stones[traps::side_idx(Side::Black)] =
            (1u64 << trap_v(3, 3)) | (1u64 << trap_v(4, 4)); // мина на d4
        g.apply(Move {
            from: (2, 2),
            to: (3, 3),
            captured: None,
        });
        assert_eq!(g.capture_log.len(), 1);
        let n = g.capture_log[0];
        assert_eq!(
            (n.side, n.kind, n.stones, n.mine, n.sq),
            (Side::White, Kind::Pawn, 0, true, (3, 3))
        );

        // 3) Взятие с приземлением на мину: две записи — обычная жертва и
        // погибшая бьющая фигура.
        let mut g = traps_game();
        g.board[2][2] = Some(Piece::new(Side::White, Kind::Pawn)); // c3
        g.board[3][3] = Some(Piece::new(Side::Black, Kind::Pawn)); // d4 — жертва
        g.go_stones[traps::side_idx(Side::Black)] =
            (1u64 << trap_v(5, 4)) | (1u64 << trap_v(4, 5)); // мина на e5
        g.apply(Move {
            from: (2, 2),
            to: (4, 4),
            captured: Some((3, 3)),
        });
        assert_eq!(g.capture_log.len(), 2);
        assert_eq!(
            (g.capture_log[0].side, g.capture_log[0].kind, g.capture_log[0].stones, g.capture_log[0].mine, g.capture_log[0].sq),
            (Side::Black, Kind::Pawn, 1, false, (3, 3)),
            "обычная жертва даёт камни владельцу (клетка d4)"
        );
        assert_eq!(
            (g.capture_log[1].side, g.capture_log[1].kind, g.capture_log[1].stones, g.capture_log[1].mine, g.capture_log[1].sq),
            (Side::White, Kind::Pawn, 0, true, (4, 4)),
            "бьющая фигура на мине камней не даёт (клетка e5 — куда встала)"
        );
        assert!(g.capture_log.iter().all(|n| n.ply == 1));
    }

    /// Мины при входе в шашечную фазу: срабатывают разом, и **каждая**
    /// жертва попадает в журнал с нулём камней (а не только первая, как в
    /// `history`).
    #[test]
    fn go_capture_log_records_all_phase_flip_mine_victims() {
        let mut g = traps_game();
        g.phase = Phase::Chess; // flip_phase вернёт шашки и «разбудит» мины
        g.board[3][3] = Some(Piece::new(Side::Black, Kind::Pawn)); // d4
        g.board[5][5] = Some(Piece::new(Side::Black, Kind::Knight)); // f6
        g.go_stones[0] = (1u64 << trap_v(3, 3))
            | (1u64 << trap_v(4, 4))
            | (1u64 << trap_v(5, 5))
            | (1u64 << trap_v(6, 6));
        g.flip_phase();
        assert_eq!(g.phase, Phase::Checkers);
        assert!(g.board[3][3].is_none() && g.board[5][5].is_none(), "обе жертвы мин сняты");
        let notes: Vec<&CaptureNote> = g.capture_log.iter().filter(|n| n.mine).collect();
        assert_eq!(notes.len(), 2, "обе жертвы мин попали в журнал");
        assert!(notes.iter().all(|n| n.side == Side::Black && n.stones == 0));
        let mut kinds: Vec<Kind> = notes.iter().map(|n| n.kind).collect();
        kinds.sort_by_key(|k| k.material());
        assert_eq!(kinds, vec![Kind::Pawn, Kind::Knight]);
        assert!(notes.iter().all(|n| n.ply == g.history.len()), "переход — не ход");
        let mut sqs: Vec<Square> = notes.iter().map(|n| n.sq).collect();
        sqs.sort();
        assert_eq!(sqs, vec![(3, 3), (5, 5)], "клетки жертв — d4 и f6");
        assert_eq!(g.go_pool, [0, 0], "мины камней не дают");
        assert_eq!((g.flip_anim, g.flip_anim_from), (0.0, 0), "запущена анимация жертв мин");
    }

    /// Выход со старта снимает «недвинутость»: пешка d2 пошла d2–d4 —
    /// теперь её можно поймать миной, даже если она вернётся на d2.
    #[test]
    fn go_moving_off_start_clears_fresh() {
        let mut g = traps_game();
        g.board[1][3] = Some(Piece::new(Side::White, Kind::Pawn)); // d2
        assert!(g.is_fresh(Side::White, (3, 1)));
        g.apply(Move { from: (3, 1), to: (3, 3), captured: None }); // d2-d4
        assert!(!g.is_fresh(Side::White, (3, 1)), "ушла со старта");
        assert!(!g.is_fresh(Side::White, (3, 3)), "на d4 — уже не «свежая»");
        // Вернулась на d2 — «свежей» не становится.
        g.turn = Side::White;
        g.apply(Move { from: (3, 3), to: (3, 1), captured: None }); // d4-d2
        assert!(!g.is_fresh(Side::White, (3, 1)), "возврат на старт не делает недвинутой");
    }

    /// Король вне ловушек: мина под ним не срабатывает, камни остаются;
    /// при входе в шашечную фазу мины снимают только не-королей.
    #[test]
    fn go_king_is_not_captured_by_mines() {
        let mut g = traps_game();
        g.phase = Phase::Chess;
        g.board[7][7] = None;
        g.board[3][3] = Some(Piece::new(Side::Black, Kind::King)); // d4 — король
        g.board[4][4] = Some(Piece::new(Side::Black, Kind::Pawn)); // e5 — пешка
        // Белые мины: на d4 (под королём) и на e5 (под пешкой).
        g.go_stones[0] = (1u64 << trap_v(3, 3))
            | (1u64 << trap_v(4, 4))
            | (1u64 << trap_v(5, 4))
            | (1u64 << trap_v(4, 5));
        g.flip_phase(); // шахматы → шашки: мины просыпаются
        assert_eq!(g.phase, Phase::Checkers);
        assert!(g.board[3][3].is_some(), "король не ловится миной");
        assert!(g.board[4][4].is_none(), "пешка на мине снята");
        assert_eq!(g.go_stones[0].count_ones(), 2, "камни мины под королём остались");
        assert_eq!(g.go_caught, [1, 0], "поймана только пешка");
        assert_eq!(g.go_spent, [2, 0], "истрачены камни только её мины");
        assert_eq!(g.captured_by_white, 1);
        // Мина под королём не срабатывает и на постановке.
        let mut h = traps_game();
        h.go_pool = [1, 0];
        h.board[7][7] = None;
        h.board[3][3] = Some(Piece::new(Side::Black, Kind::King)); // d4
        h.go_stones[0] = 1u64 << trap_v(3, 3);
        h.apply(stone_move(&h, 4, 4));
        assert!(h.board[3][3].is_some(), "король уцелел");
        assert_eq!(h.go_stones[0].count_ones(), 2, "мина под королём осталась на доске");
        assert_eq!(h.go_caught, [0, 0]);
    }

    /// Камни «спят» в шахматной фазе: постановка недоступна, фигура на мине
    /// не гибнет; мина срабатывает при входе в шашечную фазу.
    #[test]
    fn go_mines_sleep_in_chess_phase() {
        let mut g = traps_game();
        g.phase = Phase::Chess;
        g.board[2][3] = Some(Piece::new(Side::White, Kind::Pawn)); // d3
        g.go_stones[traps::side_idx(Side::Black)] =
            (1u64 << trap_v(3, 3)) | (1u64 << trap_v(4, 4)); // мина на d4
        assert!(
            !g.all_moves().iter().any(|m| m.from == m.to),
            "в шахматах камни не ставят"
        );
        g.apply(Move {
            from: (3, 2),
            to: (3, 3),
            captured: None,
        });
        assert!(g.board[3][3].is_some(), "в шахматах мина спит");
        assert_eq!(g.go_stones[1].count_ones(), 2, "камни на месте");
        g.flip_phase();
        assert_eq!(g.phase, Phase::Checkers);
        assert!(g.board[3][3].is_none(), "в шашках мина сработала");
        assert_eq!(g.go_stones, [0, 0]);
        assert_eq!(g.go_caught, [0, 1]);
        assert_eq!(g.go_pool, [0, 0], "мина камней не даёт");
    }

    /// Постановка камня — только в шашечной фазе «Сумерек», при пуле и
    /// когда бой не обязателен; в классике и при обязательном бое камней нет.
    #[test]
    fn go_stone_moves_only_when_free_and_in_checkers() {
        let mut g = traps_game();
        g.go_pool = [1, 0];
        assert!(
            g.all_moves().iter().any(|m| m.from == m.to),
            "свободный ход — камень доступен"
        );
        // Обязательный бой и есть взятие: камни запрещены.
        g.mandatory_capture = true;
        g.board[3][3] = Some(Piece::new(Side::Black, Kind::Pawn)); // d4
        g.board[2][2] = Some(Piece::new(Side::White, Kind::Pawn)); // c3
        let moves = g.all_moves();
        assert!(
            !moves.iter().any(|m| m.from == m.to),
            "при обязательном бое камней нет"
        );
        assert!(moves.iter().any(|m| m.captured.is_some()), "взятие доступно");
        g.mandatory_capture = false;
        assert!(
            g.all_moves().iter().any(|m| m.from == m.to),
            "бой не обязателен — камень снова можно"
        );
        // Пул пуст — камней нет.
        g.go_pool = [0, 0];
        assert!(!g.all_moves().iter().any(|m| m.from == m.to), "пул пуст");
        // В шахматной фазе камней нет.
        let mut c = traps_game();
        c.go_pool = [1, 0];
        c.phase = Phase::Chess;
        assert!(!c.all_moves().iter().any(|m| m.from == m.to), "в шахматах камней нет");
        // Классические шашки: флаг ловушек не действует.
        let mut k = traps_game();
        k.nature = Nature::Checkers;
        k.go_pool = [1, 0];
        assert!(
            !k.all_moves().iter().any(|m| m.from == m.to),
            "в классике ловушек нет"
        );
        // Камни не ставятся, когда идёт серия взятий.
        let mut ch = traps_game();
        ch.go_pool = [1, 0];
        ch.board[2][2] = Some(Piece::new(Side::White, Kind::Pawn));
        ch.board[3][3] = Some(Piece::new(Side::Black, Kind::Pawn));
        ch.board[5][5] = Some(Piece::new(Side::Black, Kind::Pawn));
        ch.mandatory_capture = false;
        ch.apply(Move {
            from: (2, 2),
            to: (4, 4),
            captured: Some((3, 3)),
        });
        // После взятия c3×d4→e5 серия может продолжиться: e5 × ... — камни
        // в серии не предлагаются, даже если в all_moves она попала.
        if ch.chain.is_some() {
            assert!(
                !ch.all_moves().iter().any(|m| m.from == m.to),
                "в серии камней нет"
            );
        }
    }

    /// «Одинокий король» в «Ловушках го» не объявляется ничьей: король с
    /// камнями может поймать сильную фигуру миной.
    #[test]
    fn go_disables_lone_king_draw() {
        let setup = |go: bool| {
            let mut g = traps_game();
            g.phase = Phase::Chess;
            g.mandatory_capture = true;
            g.go_traps = go;
            g.board = [[None; 8]; 8];
            g.board[0][7] = Some(Piece::new(Side::White, Kind::King)); // h1
            g.board[7][0] = Some(Piece::new(Side::Black, Kind::King)); // a8
            g.board[7][3] = Some(Piece::new(Side::Black, Kind::Queen)); // d8
            g.turn = Side::White;
            for _ in 0..NO_CAPTURE_DRAW_PLIES {
                g.history.push(MoveRecord {
                    side: Side::White,
                    kind: Kind::King,
                    damka: false,
                    from: (7, 0),
                    to: (7, 1),
                    captured: None,
                    phase: Phase::Chess,
                    promo: None,
                });
            }
            g
        };
        let mut off = setup(false);
        off.refresh_status();
        assert!(
            matches!(off.status, Status::Draw { .. }),
            "без ловушек одинокий король — ничья: {:?}",
            off.status
        );
        let mut on = setup(true);
        on.refresh_status();
        assert!(
            !matches!(on.status, Status::Draw { .. }),
            "с ловушками авто-ничьей нет: {:?}",
            on.status
        );
    }

    /// Состояние партии и ключ позиции учитывают камни и пул.
    #[test]
    fn go_state_and_position_key_include_stones() {
        let mut g = traps_game();
        g.go_pool = [2, 0];
        g.board[3][3] = Some(Piece::new(Side::Black, Kind::Pawn));
        g.apply(stone_move(&g, 3, 3));
        let k1 = g.position_key();
        let data = g.export_state();
        let mut back = Game::new(25.0);
        assert!(back.import_state(&data), "состояние читается");
        assert_eq!(back.go_traps, g.go_traps);
        assert_eq!(back.go_stones, g.go_stones);
        assert_eq!(back.go_pool, g.go_pool);
        assert_eq!(back.go_caught, g.go_caught);
        assert_eq!(back.go_spent, g.go_spent);
        // Другой набор камней при той же доске — другая позиция.
        g.go_stones[0] ^= 1u64 << trap_v(1, 1);
        assert_ne!(g.position_key(), k1, "камни входят в ключ позиции");
    }

    /// «Бить только вперёд» учитывается и в генерации ходов, и в длине серии:
    /// белая шашка c3 может взять вперёд (d4 → e5) и назад (d2 → e1 → g3).
    /// С «Бить только вперёд» + «Цепочка: максимум» доступно только переднее
    /// взятие; раньше расчёт серии видел и обратную цепочку из двух взятий и
    /// отбрасывал единственный законный ход — ходов не оставалось вовсе.
    #[test]
    fn forward_only_respected_by_chain_length_and_moves() {
        let mut g = test_game();
        g.nature = Nature::Hybrid;
        g.phase = Phase::Checkers;
        g.board = [[None; 8]; 8];
        g.board[0][7] = Some(Piece::new(Side::White, Kind::King)); // h1
        g.board[2][2] = Some(Piece::new(Side::White, Kind::Pawn)); // c3
        g.board[7][7] = Some(Piece::new(Side::Black, Kind::King)); // h8
        g.board[3][3] = Some(Piece::new(Side::Black, Kind::Pawn)); // d4 — вперёд
        g.board[1][3] = Some(Piece::new(Side::Black, Kind::Pawn)); // d2 — назад
        g.board[1][5] = Some(Piece::new(Side::Black, Kind::Pawn)); // f2 — назад
        g.turn = Side::White;
        g.mandatory_capture = true;
        g.max_chain = true;
        g.king_escape = false;
        g.capture_forward_only = true;

        let moves = g.all_moves();
        assert_eq!(
            moves.len(),
            1,
            "доступно только взятие вперёд, а не пустой список: {:?}",
            moves
        );
        assert_eq!((moves[0].from, moves[0].to), ((2, 2), (4, 4)), "c3xe5 через d4");
        assert_eq!(g.longest_run_from_any(), 1, "обратная серия из двух не в счёт");

        // Без «бить только вперёд» максимум — цепочка из двух взятий назад.
        g.capture_forward_only = false;
        let moves = g.all_moves();
        assert_eq!(moves.len(), 1, "по «Цепочке: максимум» остаётся длинная серия: {:?}", moves);
        assert_eq!(
            (moves[0].from, moves[0].to),
            ((2, 2), (4, 0)),
            "c3xe1 через d2 — начало серии из двух"
        );
        assert_eq!(g.longest_run_from_any(), 2);
    }

    /// Угрозы королю считаются с учётом «бить только вперёд»: чёрная шашка e3
    /// может взять белого короля d4 только назад — при включённом правиле это
    /// не угроза, и подсказка «король под ударом» не должна гореть.
    #[test]
    fn forward_only_respected_by_king_attack() {
        let pos = || {
            let mut g = test_game();
            g.nature = Nature::Hybrid;
            g.phase = Phase::Checkers;
            g.board = [[None; 8]; 8];
            g.board[3][3] = Some(Piece::new(Side::White, Kind::King)); // d4
            g.board[7][0] = Some(Piece::new(Side::Black, Kind::King)); // a8
            g.board[2][4] = Some(Piece::new(Side::Black, Kind::Pawn)); // e3
            g.turn = Side::White;
            g
        };
        let mut g = pos();
        g.capture_forward_only = false;
        assert!(g.king_under_attack(Side::White), "без правила удар назад есть");
        g.capture_forward_only = true;
        assert!(
            !g.king_under_attack(Side::White),
            "с «бить только вперёд» обратный удар — не угроза"
        );

        // То же для шахматной фазы перед переворотом.
        let mut c = pos();
        c.phase = Phase::Chess;
        c.twilight_by_moves = true;
        c.set_phase_len(Phase::Chess, 1);
        c.capture_forward_only = false;
        assert!(c.king_danger_after_flip(Side::White));
        c.capture_forward_only = true;
        assert!(!c.king_danger_after_flip(Side::White));
    }

    /// Расчёт серии в классических шашках останавливается на превращении
    /// (как и ход в игре), а «Дамки: пешки» не коронует не-пешку.
    #[test]
    fn chain_length_respects_promotion_rules() {
        // Классические шашки: белая b6 бьёт c7 и встаёт на d8 (дамка).
        // Дальше дамка могла бы взять e7 → f6, но превращение в бою
        // завершает ход — серия из одного взятия.
        let mut g = test_game();
        g.nature = Nature::Checkers;
        g.phase = Phase::Checkers;
        g.board = [[None; 8]; 8];
        g.board[5][1] = Some(Piece::new(Side::White, Kind::Pawn)); // b6
        g.board[6][2] = Some(Piece::new(Side::Black, Kind::Pawn)); // c7
        g.board[6][4] = Some(Piece::new(Side::Black, Kind::Pawn)); // e7
        g.turn = Side::White;
        g.promotion_ends_chain = true;
        assert_eq!(
            max_capture_run(&g.board, (1, 5), 0, &ChainPolicy::of(&g)),
            1,
            "классика: превращение завершает серию"
        );
        g.promotion_ends_chain = false;
        assert_eq!(
            max_capture_run(&g.board, (1, 5), 0, &ChainPolicy::of(&g)),
            2,
            "без остановки дамка бьёт дальше"
        );
        g.nature = Nature::Hybrid;
        assert_eq!(
            max_capture_run(&g.board, (1, 5), 0, &ChainPolicy::of(&g)),
            2,
            "в сумерках серия продолжается"
        );

        // «Дамки: пешки»: конь (не пешка) на последнем ряду не коронуётся
        // и дальше бьёт только как простая шашка — серия короче.
        let mut h = test_game();
        h.nature = Nature::Hybrid;
        h.phase = Phase::Checkers;
        h.board = [[None; 8]; 8];
        h.board[5][1] = Some(Piece::new(Side::White, Kind::Knight)); // b6 — не пешка
        h.board[6][2] = Some(Piece::new(Side::Black, Kind::Pawn)); // c7
        h.board[5][5] = Some(Piece::new(Side::Black, Kind::Pawn)); // f6 — далеко
        h.turn = Side::White;
        h.crown_non_pawns = false;
        assert_eq!(
            max_capture_run(&h.board, (1, 5), 0, &ChainPolicy::of(&h)),
            1,
            "без короны конь на d8 не достаёт f6"
        );
        h.crown_non_pawns = true;
        assert_eq!(
            max_capture_run(&h.board, (1, 5), 0, &ChainPolicy::of(&h)),
            2,
            "дамка с d8 достаёт f6"
        );
    }

    /// Правило передачи хода при перевороте не должно пропадать, если на
    /// последнем ряду ждёт выбор превращения: чёрные только что сходили,
    /// белая пешка a8 становится ферзём, и чёрный король e8 оказывается под
    /// шахом — ход передаётся ему, чтобы он мог уйти.
    #[test]
    fn flip_promotion_check_passes_turn_to_checked_king() {
        let mut g = test_game();
        g.nature = Nature::Hybrid;
        g.twilight_by_moves = false;
        g.phase = Phase::Checkers;
        g.board = [[None; 8]; 8];
        g.board[0][4] = Some(Piece::new(Side::White, Kind::King)); // e1
        let mut a8 = Piece::new(Side::White, Kind::Pawn);
        a8.crowned = true;
        g.board[7][0] = Some(a8); // a8 — пешка-дамка на последнем ряду
        g.board[7][4] = Some(Piece::new(Side::Black, Kind::King)); // e8
        g.board[4][7] = Some(Piece::new(Side::Black, Kind::Pawn)); // h5
        g.turn = Side::Black;
        g.promotion_choice = true;
        g.damka_pawn_queen = true;

        // 55…h5-h4, затем переворот в шахматы.
        g.apply(Move {
            from: (7, 4),
            to: (7, 3),
            captured: None,
        });
        g.trans = 1.0;
        g.settle_twilight();
        assert_eq!(g.phase, Phase::Chess);
        assert_eq!(g.turn, Side::White, "белые ходят первыми в шахматах");
        assert_eq!(g.pending_promotion, Some((0, 7)), "пешка a8 ждёт выбора");

        g.choose_promotion(Kind::Queen);
        assert_eq!(g.piece_at((0, 7)).unwrap().kind, Kind::Queen);
        assert_eq!(g.pending_promotion, None);
        assert_eq!(
            g.turn,
            Side::Black,
            "чёрный король под шахом — ход передаётся ему, как и без выбора"
        );
        assert!(
            matches!(g.status, Status::Check(Side::Black)),
            "чёрным шах: {:?}",
            g.status
        );
    }

    /// «Цепочка: максимум» не запрещает взять короля: это победа, а не
    /// серия. Белая шашка c4 бьёт короля d5 прыжком на e6, а шашка a1 может
    /// взять двух (b2, d4) — но взятие короля всё равно должно остаться.
    #[test]
    fn max_chain_allows_king_capture() {
        let mut g = test_game();
        g.nature = Nature::Checkers;
        g.phase = Phase::Checkers;
        g.board = [[None; 8]; 8];
        g.board[0][4] = Some(Piece::new(Side::White, Kind::King)); // e1
        g.board[3][2] = Some(Piece::new(Side::White, Kind::Pawn)); // c4
        g.board[0][0] = Some(Piece::new(Side::White, Kind::Pawn)); // a1
        g.board[4][3] = Some(Piece::new(Side::Black, Kind::King)); // d5
        g.board[1][1] = Some(Piece::new(Side::Black, Kind::Pawn)); // b2
        g.board[3][3] = Some(Piece::new(Side::Black, Kind::Pawn)); // d4
        g.turn = Side::White;
        g.max_chain = true;
        g.mandatory_capture = true;
        g.king_escape = true;

        let moves = g.all_moves();
        let royal = moves
            .iter()
            .find(|m| m.from == (2, 3) && m.to == (4, 5))
            .unwrap_or_else(|| panic!("взятие короля c4xe6 пропало: {:?}", moves));
        assert_eq!(royal.captured, Some((3, 4)), "взят король на d5");
        assert!(
            g.king_capture_available(),
            "движок должен видеть, что короля можно взять"
        );
        // Серия из двух взятий (a1xb2, затем d4) при этом тоже доступна.
        assert!(
            moves
                .iter()
                .any(|m| m.from == (0, 0) && m.to == (2, 2) && m.captured == Some((1, 1))),
            "длинная серия a1xc3 тоже осталась"
        );
    }

    /// «Король уходит» работает и при «Цепочке: максимум»: тихий уход
    /// короля — не взятие, и правило длины серии его не отменяет.
    #[test]
    fn king_escape_survives_max_chain() {
        let mut g = test_game();
        g.nature = Nature::Checkers;
        g.phase = Phase::Checkers;
        g.board = [[None; 8]; 8];
        g.board[0][4] = Some(Piece::new(Side::White, Kind::King)); // e1 — под боем короля b4
        g.board[0][0] = Some(Piece::new(Side::White, Kind::Pawn)); // a1
        g.board[2][6] = Some(Piece::new(Side::White, Kind::Pawn)); // g4 — бьёт f5
        g.board[1][3] = Some(Piece::new(Side::Black, Kind::King)); // b4 — бьёт короля e1
        g.board[1][1] = Some(Piece::new(Side::Black, Kind::Pawn)); // b2
        g.board[3][3] = Some(Piece::new(Side::Black, Kind::Pawn)); // d4
        g.board[4][5] = Some(Piece::new(Side::Black, Kind::Pawn)); // f5
        g.turn = Side::White;
        g.max_chain = true;
        g.mandatory_capture = true;
        g.king_escape = true;

        let moves = g.all_moves();
        let escapes: Vec<_> = moves
            .iter()
            .filter(|m| m.from == (4, 0) && m.captured.is_none())
            .collect();
        assert!(
            !escapes.is_empty(),
            "король под боем должен уметь уйти тихо и при «Цепочке: максимум»: {:?}",
            moves
        );
        // Без «Король уходит» тихих ходов короля нет: он обязан участвовать
        // в обязательном бое.
        let mut strict = g.clone();
        strict.king_escape = false;
        assert!(
            !strict
                .all_moves()
                .iter()
                .any(|m| m.from == (4, 0) && m.captured.is_none()),
            "с выключенным «Король уходит» тихий уход короля недоступен"
        );
    }

    /// «Одинокий король против короля и одной сильной фигуры»: сильная
    /// сторона должна иметь ровно короля и одну сильную фигуру, без лишних
    /// пешек; сила зависит от фазы (в шашках — корона, в шахматах — не-пешка).
    #[test]
    fn lone_king_endgame_requires_exactly_one_strong_piece() {
        let mut g = test_game();
        g.board = [[None; 8]; 8];
        // Шахматы: белый король e1, чёрный король e8 + ферзь d8.
        g.phase = Phase::Chess;
        g.board[0][4] = Some(Piece::new(Side::White, Kind::King));
        g.board[7][4] = Some(Piece::new(Side::Black, Kind::King));
        g.board[7][3] = Some(Piece::new(Side::Black, Kind::Queen));
        assert!(g.lone_king_endgame(), "король и ферзь — мёртвая позиция");
        // Лишняя пешка у сильной стороны — уже не мёртвая.
        g.board[6][0] = Some(Piece::new(Side::Black, Kind::Pawn));
        assert!(
            !g.lone_king_endgame(),
            "король, ферзь и пешка — не мёртвая позиция"
        );
        // Пешка с короной в шахматах — пешка, а не сильная фигура.
        g.board[6][0] = None;
        g.board[7][3] = None;
        let mut p = Piece::new(Side::Black, Kind::Pawn);
        p.crowned = true;
        g.board[6][3] = Some(p);
        assert!(
            !g.lone_king_endgame(),
            "коронованная пешка в шахматах не сильная фигура"
        );
        // Шашки: дамка (корона) — сильная, несокручённый ферзь — простая шашка.
        g.phase = Phase::Checkers;
        g.board[6][3] = None;
        g.board[7][3] = Some(Piece::new(Side::Black, Kind::Queen)); // несокручённый ферзь
        assert!(
            !g.lone_king_endgame(),
            "в шашках несокручённый ферзь — простая шашка"
        );
        let mut q = Piece::new(Side::Black, Kind::Queen);
        q.crowned = true;
        g.board[7][3] = Some(q);
        assert!(g.lone_king_endgame(), "дамка в шашках — сильная фигура");
    }

    #[test]
    fn flip_promotes_pawns_on_last_rank() {
        let mut g = test_game();
        g.promotion_choice = true;
        g.board = [[None; 8]; 8];
        g.phase = Phase::Checkers;
        g.board[0][4] = Some(Piece::new(Side::White, Kind::King)); // e1
        // Чёрный король — a5: после превращения ферзи e8/h8 его не бьют,
        // поэтому очередь меняться не должна (правило передачи хода при
        // перевороте — отдельное, см. тест ниже).
        g.board[4][0] = Some(Piece::new(Side::Black, Kind::King)); // a5
        let mut e8 = Piece::new(Side::White, Kind::Pawn);
        e8.crowned = true;
        let mut h8 = Piece::new(Side::White, Kind::Pawn);
        h8.crowned = true;
        g.board[7][4] = Some(e8); // e8
        g.board[7][7] = Some(h8); // h8
        g.turn = Side::White;

        g.flip_phase(); // шашки -> шахматы
        assert_eq!(g.phase, Phase::Chess);
        assert_eq!(
            g.pending_promotion,
            Some((4, 7)),
            "первая пешка на последнем ряду ждёт выбора"
        );
        assert_eq!(
            g.piece_at((7, 7)).unwrap().kind,
            Kind::Queen,
            "вторая пешка сразу стала ферзём"
        );
        assert_eq!(g.turn, Side::White);

        g.choose_promotion(Kind::Queen);
        assert_eq!(g.piece_at((4, 7)).unwrap().kind, Kind::Queen);
        assert_eq!(
            g.turn,
            Side::White,
            "превращение после перехода не передаёт очередь"
        );
    }

    /// Обратная сторона правила: если на переходе в шахматы дамка
    /// (пешка с короной) принадлежит стороне, чей ход, — выбор фигуры
    /// предлагается ей (первой такой пешке), а не только что сходившему.
    #[test]
    fn crowned_damka_asks_choice_when_its_side_is_to_move() {
        let mut g = test_game();
        g.nature = Nature::Hybrid;
        g.promotion_choice = true;
        g.damka_pawn_queen = true;
        g.starter_ends = true;
        g.twilight_by_moves = true;
        g.set_phase_len(Phase::Chess, 6);
        g.set_phase_len(Phase::Checkers, 1);
        g.board = [[None; 8]; 8];
        g.phase = Phase::Checkers;
        g.board[0][0] = Some(Piece::new(Side::White, Kind::King)); // a1
        g.board[7][7] = Some(Piece::new(Side::Black, Kind::King)); // h8
        let mut w = Piece::new(Side::White, Kind::Pawn);
        w.crowned = true;
        g.board[3][5] = Some(w); // f4 — белая дамка
        g.turn = Side::Black;
        // Ход чёрных заканчивает шашечную фазу (1 ход); очередь — снова белым.
        let mv = g.all_moves().into_iter().next().expect("ход чёрных");
        g.apply(mv);
        g.settle_twilight();
        assert_eq!(g.phase, Phase::Chess);
        assert_eq!(g.turn, Side::White, "ход у белых — хозяев дамки");
        assert_eq!(
            g.pending_promotion,
            Some((5, 3)),
            "выбор фигуры предлагается пешке ходящей стороны"
        );
        g.choose_promotion(Kind::Knight);
        assert_eq!(g.piece_at((5, 3)).map(|p| p.kind), Some(Kind::Knight));
        assert_eq!(g.turn, Side::White, "свободное превращение не передаёт ход");
    }

    /// «Пешка → выбор фигуры» включён, но в шашках обязательный бой: пешка,
    /// прошедшая длинной цепочкой взятий до последнего ряда, становится
    /// дамкой сама (выбора в бою нет), а при переходе в шахматы — сразу
    /// ферзём, без диалога: выбор спрашивается только у пешки ходящей
    /// стороны, а после цепочки ход уже у соперника.
    #[test]
    fn chain_crowning_auto_queens_despite_promotion_choice() {
        let mut g = test_game();
        g.nature = Nature::Hybrid;
        g.promotion_choice = true;
        g.mandatory_capture = true;
        g.damka_pawn_queen = true;
        g.starter_ends = true;
        g.twilight_by_moves = true;
        g.set_phase_len(Phase::Chess, 6);
        g.set_phase_len(Phase::Checkers, 1);
        g.board = [[None; 8]; 8];
        g.phase = Phase::Checkers;
        g.board[0][0] = Some(Piece::new(Side::White, Kind::King)); // a1
        g.board[7][7] = Some(Piece::new(Side::Black, Kind::King)); // h8
        g.board[5][1] = Some(Piece::new(Side::White, Kind::Pawn)); // b6
        g.board[6][2] = Some(Piece::new(Side::Black, Kind::Pawn)); // c7
        g.board[5][5] = Some(Piece::new(Side::Black, Kind::Pawn)); // f6
        g.turn = Side::White;

        // Первое взятие цепочки: b6 x d8 — пешка доходит до последнего ряда
        // и сразу становится дамкой (диалога «выбор фигуры» в шашках нет).
        g.apply(Move { from: (1, 5), to: (3, 7), captured: Some((2, 6)) });
        let p = g.piece_at((3, 7)).unwrap();
        assert!(p.crowned, "шашка стала дамкой на последнем ряду");
        assert!(g.pending_promotion.is_none(), "в бою выбор не спрашивают");
        assert_eq!(g.chain, Some((3, 7)), "серия продолжается");

        // Второе взятие — дамка заканчивает цепочку: d8 x g5 (через f6).
        let mv = g
            .legal
            .iter()
            .copied()
            .find(|m| m.to == (6, 4) && m.captured == Some((5, 5)))
            .expect("дальнее взятие f6 в серии");
        g.apply(mv);
        assert_eq!(g.chain, None, "цепочка закончена");
        assert_eq!(g.turn, Side::Black, "ход перешёл сопернику");
        assert!(g.move_twilight_pending, "фаза по ходам закончилась (1 ход)");
        g.settle_twilight();
        assert_eq!(g.phase, Phase::Chess, "перешли в шахматы");
        assert_eq!(
            g.piece_at((6, 4)).map(|p| p.kind),
            Some(Kind::Queen),
            "дамка после цепочки — сразу ферзь"
        );
        assert!(
            g.pending_promotion.is_none(),
            "без диалога: ход уже у соперника, выбор не спрашивают"
        );
        assert_eq!(g.turn, Side::Black);
    }

    #[test]
    fn flip_to_checkers_crowns_all_last_rank_pieces() {
        let mut g = test_game();
        g.board = [[None; 8]; 8];
        g.phase = Phase::Chess;
        g.crown_non_pawns = true;
        g.board[0][4] = Some(Piece::new(Side::White, Kind::King)); // e1
        g.board[7][4] = Some(Piece::new(Side::Black, Kind::King)); // e8
        g.board[7][3] = Some(Piece::new(Side::White, Kind::Queen)); // d8 — последний ряд белых
        g.board[0][3] = Some(Piece::new(Side::Black, Kind::Rook)); // d1 — последний ряд чёрных
        g.turn = Side::White;

        g.flip_phase();
        assert_eq!(g.phase, Phase::Checkers);
        assert!(
            g.piece_at((3, 7)).unwrap().crowned,
            "ферзь на последнем ряду стал дамкой при переходе"
        );
        assert!(
            g.piece_at((3, 0)).unwrap().crowned,
            "ладья на последнем ряду чёрных стала дамкой при переходе"
        );
        assert!(
            !g.piece_at((4, 0)).unwrap().crowned,
            "белый король не на своём последнем ряду — не дамка"
        );
        assert!(
            !g.piece_at((4, 7)).unwrap().crowned,
            "чёрный король не на своём последнем ряду — не дамка"
        );
        assert!(
            g.log
                .iter()
                .any(|l| l.contains("Дамки: все")),
            "в журнале отмечена массовая коронация"
        );
    }

    #[test]
    fn flip_to_checkers_crowns_only_pawns_when_restricted() {
        let mut g = test_game();
        g.board = [[None; 8]; 8];
        g.phase = Phase::Chess;
        g.crown_non_pawns = false;
        g.board[0][4] = Some(Piece::new(Side::White, Kind::King)); // e1
        g.board[7][4] = Some(Piece::new(Side::Black, Kind::King)); // e8
        g.board[7][3] = Some(Piece::new(Side::White, Kind::Queen)); // d8
        g.board[0][3] = Some(Piece::new(Side::Black, Kind::Rook)); // d1
        g.turn = Side::White;

        g.flip_phase();
        assert_eq!(g.phase, Phase::Checkers);
        assert!(
            !g.piece_at((3, 7)).unwrap().crowned,
            "с «Дамки: пешки» ферзь не коронуется при переходе"
        );
        assert!(
            !g.piece_at((3, 0)).unwrap().crowned,
            "с «Дамки: пешки» ладья не коронуется при переходе"
        );
    }

    #[test]
    fn phase_timer_waits_for_move_animation() {
        let mut g = test_game();
        g.twilight_by_moves = false;
        g.phase_left = 0.01;
        g.move_anim = 0.0;
        g.tick(0.03);
        assert_eq!(g.trans, 0.0, "переход не начался во время анимации хода");
        for _ in 0..6 {
            g.tick(0.1);
        }
        assert!(g.trans > 0.0, "после анимации переход начался");
    }

    #[test]
    fn phase_hold_stops_phase_timer() {
        let mut g = test_game();
        g.twilight_by_moves = false;
        g.phase_left = 0.01;
        g.move_anim = 1.0;
        g.phase_hold = true;
        g.tick(0.1);
        assert_eq!(g.trans, 0.0, "на паузе фазы переход не начался");
        g.phase_hold = false;
        g.tick(0.1);
        assert!(g.trans > 0.0, "после снятия паузы переход начался");
    }

    #[test]
    fn grace_hold_does_not_stop_phase_timer_in_last_seconds() {
        let mut g = test_game();
        g.twilight_by_moves = false;
        g.phase_left = 4.0;
        g.move_anim = 1.0;
        // Игрок взял фигуру в последние 5 секунд до смены: это не повод
        // останавливать часы, иначе время можно тянуть выбором фигуры.
        g.selected = Some((4, 1));
        assert!(!g.grace_hold(), "выбор фигуры не держит таймер");
        g.tick(0.1);
        assert!(g.phase_left < 4.0, "таймер идёт, пока фигура в руке");
    }

    #[test]
    fn grace_hold_does_not_stop_move_clock_in_last_seconds() {
        let mut g = test_game();
        g.twilight_by_moves = true;
        g.move_time_limit = 60.0;
        g.move_left = 4.0;
        g.move_anim = 1.0;
        g.selected = Some((4, 1));
        assert!(!g.grace_hold(), "выбор фигуры не держит часы хода");
        g.tick(0.1);
        assert!(g.move_left < 4.0, "часы идут, пока фигура в руке");
        assert_eq!(g.turn, Side::White, "ход не перешёл противнику");
    }

    #[test]
    fn grace_hold_is_never_active() {
        // Пауза за сам факт выбранной фигуры убрана: иначе таймер можно было
        // бесконечно откладывать, держа фигуру заранее.
        let mut g = test_game();
        g.twilight_by_moves = false;
        g.phase_left = 4.0;
        g.move_anim = 1.0;
        g.selected = Some((4, 1));
        assert!(!g.grace_hold(), "последние секунды не включают паузу");
        g.tick(0.1);
        assert!(g.phase_left < 4.0, "в последние секунды таймер идёт");
    }

    /// Часы хода идут и в ход компьютера: пока он думает, его время тает;
    /// после его хода очередь и часы сразу переходят сопернику.
    #[test]
    fn move_clock_runs_during_computer_turn() {
        let mut g = test_game();
        g.twilight_by_moves = true;
        g.move_time_limit = 60.0;
        g.move_left = 60.0;
        g.move_anim = 1.0;
        for _ in 0..30 {
            g.tick(0.1);
        }
        assert!((g.move_left - 57.0).abs() < 0.05, "свои часы идут");
        g.apply(Move {
            from: (7, 1),
            to: (7, 3),
            captured: None,
        }); // h2-h4
        assert_eq!(g.turn, Side::Black);
        assert_eq!(g.move_left, 60.0, "новый ход — новые 60 секунд");
        // Ход компьютера: приложение выставляет phase_hold — часы фазы стоят,
        // но часы хода идут: время компьютера тает, пока он думает.
        g.phase_hold = true;
        for _ in 0..30 {
            g.tick(0.1);
        }
        assert!(
            g.move_left < 59.0 && g.move_left > 56.0,
            "часы компьютера идут, пока он думает: {}",
            g.move_left
        );
        // Ответил — ход и часы сразу перешли сопернику: полный лимит заново
        // и отсчёт с первого кадра (минус анимация хода).
        g.phase_hold = false;
        g.apply(Move {
            from: (4, 6),
            to: (4, 4),
            captured: None,
        }); // e7-e5
        assert_eq!(g.turn, Side::White);
        assert_eq!(g.move_left, 60.0, "ход перешёл — часы соперника с лимита");
        for _ in 0..10 {
            g.tick(0.1);
        }
        assert!(
            g.move_left < 60.0 && g.move_left > 58.0,
            "часы соперника идут сразу: {}",
            g.move_left
        );
    }

    #[test]
    fn crown_option_can_restrict_damki_to_pawns() {
        let mut g = test_game();
        g.board = [[None; 8]; 8];
        g.phase = Phase::Checkers;
        g.crown_non_pawns = false;
        g.board[6][1] = Some(Piece::new(Side::White, Kind::Knight)); // b7
        // Соперник на доске: без него «истребление фигур» заканчивает партию
        // сразу после первого хода, и второй ход уже не применить.
        g.board[7][7] = Some(Piece::new(Side::Black, Kind::King)); // h8
        g.turn = Side::White;
        g.apply(Move {
            from: (1, 6),
            to: (0, 7),
            captured: None,
        });
        assert!(!g.board[7][0].unwrap().crowned, "не-пешка не коронуется");
        g.crown_non_pawns = true;
        g.board[6][1] = Some(Piece::new(Side::White, Kind::Knight));
        g.board[7][0] = None;
        g.turn = Side::White;
        g.apply(Move {
            from: (1, 6),
            to: (0, 7),
            captured: None,
        });
        assert!(g.board[7][0].unwrap().crowned, "не-пешка коронуется");
    }

    #[test]
    fn snapshots_grow_with_moves() {
        let mut g = test_game();
        let before = g.snapshots.len();
        let mv = g.all_moves()[0];
        g.apply(mv);
        assert_eq!(g.snapshots.len(), before + 1);
    }

    #[test]
    fn forced_capture_squares_are_reported() {
        let mut g = test_game();
        g.board = [[None; 8]; 8];
        g.phase = Phase::Checkers;
        g.board[3][2] = Some(Piece::new(Side::White, Kind::Pawn)); // c4
        g.board[4][3] = Some(Piece::new(Side::Black, Kind::Pawn)); // d5
        g.turn = Side::White;
        assert_eq!(g.forced_capture_squares(), vec![(2, 3)]);
        g.mandatory_capture = false;
        assert!(g.forced_capture_squares().is_empty(), "без обязательного боя нет красной пульсации");
    }

    #[test]
    fn move_twilight_holds_time_and_arms_after_move() {
        let mut g = test_game();
        g.twilight_by_moves = true;
        // Автопревращение: иначе пешка на последнем ряду остановит партию
        // ожиданием выбора фигуры, и цикл ниже станет бесконечным.
        g.promotion_choice = false;
        g.phase_left = 10.0;
        g.phase_total = 10.0;
        g.tick(0.5);
        assert_eq!(g.phase_left, 10.0, "по ходам таймер не идёт");
        // Смена фаз идёт по полным ходам: после одного полухода её ещё нет.
        let mv = g.all_moves()[0];
        g.apply(mv);
        assert_eq!(g.plies_in_phase, 1);
        assert!(
            !g.move_twilight_pending,
            "после одного полухода смена не взводится"
        );
        // Страховка от зависания: партия обязана взвести сумерки за пару фаз.
        let mut guard = 0;
        while !g.move_twilight_pending {
            let mv = g.all_moves()[0];
            g.apply(mv);
            guard += 1;
            assert!(guard < 500, "сумерки не взвелись за 500 полуходов");
        }
        assert_eq!(g.plies_in_phase, 0, "после полных ходов счётчик сброшен");
        g.phase_left = 10.0;
        g.tick(0.1);
        assert_eq!(g.phase_left, 10.0, "таймер по-прежнему не идёт");
    }

    #[test]
    fn move_twilight_waits_two_seconds_after_move() {
        let mut g = test_game();
        g.twilight_by_moves = true;
        g.move_twilight_pending = true;
        g.move_twilight_wait = MOVE_TWILIGHT_PAUSE;
        g.move_anim = 1.0;
        // 0,5 с: решение ещё не принято.
        for _ in 0..5 {
            g.tick(0.1);
        }
        assert!(g.move_twilight_pending, "через 0,5 с сумерки ещё не решены");
        // Ещё 1,6 с: суммарно 2,1 с — решение принято.
        for _ in 0..16 {
            g.tick(0.1);
        }
        assert!(!g.move_twilight_pending, "через 2,1 с решение уже принято");
    }

    #[test]
    fn move_clock_expires_and_passes_turn() {
        let mut g = test_game();
        g.twilight_by_moves = true;
        g.move_time_limit = 10.0;
        g.move_left = 0.05;
        g.tick(0.1);
        assert_eq!(g.turn, Side::Black, "время хода истекло — ход у чёрных");
        assert_eq!(g.move_left, 10.0, "часы сброшены на новый ход");
        assert!(
            !g.move_twilight_pending,
            "истечение времени не запускает сумерки"
        );
        // Событие — в заметках и в файле лога: иначе «два хода подряд»
        // в логе выглядят ошибкой, а `--replay` ломается на первом ходе.
        assert_eq!(g.notes.len(), 1, "тайм-аут записан в заметки");
        assert!(g.notes[0].1.contains("время хода истекло"));
        let text = crate::logging::format_game_log(&g, "—", "—", "вдвоём", "не завершена", 1);
        assert!(text.contains("Примечания:"), "у файла лога есть раздел Примечания");
    }

    #[test]
    fn move_twilight_waits_while_piece_is_held() {
        let mut g = test_game();
        g.twilight_by_moves = true;
        g.move_twilight_pending = true;
        g.move_twilight_wait = MOVE_TWILIGHT_PAUSE;
        g.move_anim = 1.0;
        g.selected = Some((4, 1));
        // 2,5 с — дольше паузы, но фигура в руке: решение не принято.
        for _ in 0..25 {
            g.tick(0.1);
        }
        assert!(
            g.move_twilight_pending,
            "сумерки не решаются, пока фигура в руке"
        );
        g.selected = None;
        // Отпускание запускает отсчёт паузы: 2,1 с — решение принято.
        for _ in 0..21 {
            g.tick(0.1);
        }
        assert!(!g.move_twilight_pending, "после отпускания фигуры решение принято");
    }

    #[test]
    fn move_time_limit_is_clamped() {
        let mut g = test_game();
        g.set_move_time_limit(5.0);
        assert_eq!(g.move_time_limit, MIN_MOVE_SECS);
        g.set_move_time_limit(500.0);
        assert_eq!(g.move_time_limit, MAX_MOVE_SECS);
    }

    #[test]
    fn optional_capture_allows_quiet_move() {
        let mut g = test_game();
        g.board = [[None; 8]; 8];
        g.phase = Phase::Checkers;
        g.board[3][2] = Some(Piece::new(Side::White, Kind::Pawn)); // c4
        g.board[4][3] = Some(Piece::new(Side::Black, Kind::Pawn)); // d5
        g.turn = Side::White;
        assert!(
            g.all_moves().iter().all(|m| m.captured.is_some()),
            "по умолчанию бить обязательно"
        );
        g.mandatory_capture = false;
        assert!(
            g.all_moves().iter().any(|m| m.captured.is_none()),
            "без обязательного взятия можно тихо ходить"
        );
        assert!(
            g.moves_for((2, 3)).iter().any(|m| m.captured.is_none()),
            "у c4 есть тихие ходы"
        );
    }

    #[test]
    fn optional_capture_can_end_chain() {
        let mut g = test_game();
        g.board = [[None; 8]; 8];
        g.phase = Phase::Checkers;
        g.mandatory_capture = false;
        g.board[5][1] = Some(Piece::new(Side::White, Kind::Pawn)); // b6
        g.board[6][2] = Some(Piece::new(Side::Black, Kind::Pawn)); // c7
        g.board[5][5] = Some(Piece::new(Side::Black, Kind::Pawn)); // f6
        g.turn = Side::White;
        g.apply(Move {
            from: (1, 5),
            to: (3, 7),
            captured: Some((2, 6)),
        });
        assert!(g.chain.is_some(), "серия продолжается");
        g.end_chain();
        assert!(g.chain.is_none());
        assert_eq!(g.turn, Side::Black);
    }

    #[test]
    fn checkers_can_move_backward() {
        let mut g = test_game();
        g.board = [[None; 8]; 8];
        g.phase = Phase::Checkers;
        g.board[3][3] = Some(Piece::new(Side::White, Kind::Pawn)); // d4
        g.turn = Side::White;
        let moves = g.all_moves();
        assert!(moves.iter().any(|m| m.to == (2, 2)), "назад-влево");
        assert!(moves.iter().any(|m| m.to == (4, 2)), "назад-вправо");
        assert!(moves.iter().any(|m| m.to == (2, 4)), "вперёд-влево");
        assert!(moves.iter().any(|m| m.to == (4, 4)), "вперёд-вправо");
    }

    #[test]
    fn checkers_keep_their_square_color() {
        let mut g = test_game();
        g.phase = Phase::Checkers;
        for _ in 0..12 {
            if g.is_over() {
                break;
            }
            for mv in g.all_moves() {
                assert_eq!(
                    (mv.from.0 + mv.from.1) % 2,
                    (mv.to.0 + mv.to.1) % 2,
                    "шашка осталась на своём цвете: {mv:?}"
                );
            }
            let moves = g.all_moves();
            if moves.is_empty() {
                break;
            }
            g.apply(moves[0]);
            g.tick(0.0);
        }
    }

    #[test]
    fn checker_may_move_into_attack() {
        let mut g = test_game();
        g.board = [[None; 8]; 8];
        g.phase = Phase::Checkers;
        g.board[3][3] = Some(Piece::new(Side::White, Kind::Pawn)); // d4
        g.board[5][5] = Some(Piece::new(Side::Black, Kind::Pawn)); // f6 — бьёт d4
        g.turn = Side::White;
        // белая шашка может пойти на e5 под удар чёрной с f6
        assert!(
            g.all_moves().iter().any(|m| m.to == (4, 4)),
            "ход под удар разрешён"
        );
    }

    #[test]
    fn checkers_multi_capture_keeps_turn() {
        let mut g = test_game();
        g.board = [[None; 8]; 8];
        g.phase = Phase::Checkers;
        g.board[3][2] = Some(Piece::new(Side::White, Kind::Pawn)); // c4
        g.board[4][3] = Some(Piece::new(Side::Black, Kind::Pawn)); // d5
        g.board[6][5] = Some(Piece::new(Side::Black, Kind::Pawn)); // f7
        g.board[7][7] = Some(Piece::new(Side::Black, Kind::King)); // h8
        g.turn = Side::White;
        let first = g
            .all_moves()
            .into_iter()
            .find(|m| m.captured == Some((3, 4)))
            .unwrap();
        g.apply(first);
        assert_eq!(g.turn, Side::White, "серия взятий продолжается");
        assert_eq!(g.chain, Some((4, 5)));
        let second = g.all_moves();
        assert_eq!(second.len(), 1);
        assert_eq!(second[0].to, (6, 7)); // g8
        g.apply(second[0]);
        assert_eq!(g.turn, Side::Black);
        let crowned = g.piece_at((6, 7)).unwrap();
        assert_eq!(crowned.kind, Kind::Pawn);
        assert!(crowned.crowned, "дошла до последнего ряда — стала дамкой");
    }

    #[test]
    fn random_games_do_not_break() {
        let mut seed = 0x9E3779B97F4A7C15u64;
        let mut next = move || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) as usize
        };
        for _ in 0..4 {
            let mut g = Game::new(15.0);
            for _ in 0..500 {
                if g.is_over() {
                    break;
                }
                let dt = (next() % 4) as f32 * 0.1;
                g.tick(dt);
                if g.trans > 0.0 || g.paused {
                    continue;
                }
                let moves = g.all_moves();
                if moves.is_empty() {
                    break;
                }
                let mv = moves[next() % moves.len()];
                g.apply(mv);
                if g.pending_promotion.is_some() {
                    g.choose_promotion(Kind::Queen);
                }
                assert!(g.count(Side::White) <= 16 && g.count(Side::Black) <= 16);
            }
        }
    }

    #[test]
    fn checkers_no_moves_is_a_pass() {
        let mut g = Game::new(25.0);
        g.board = [[None; 8]; 8];
        g.phase = Phase::Checkers;
        g.board[0][7] = Some(Piece::new(Side::White, Kind::King)); // h1 — дамка
        g.board[0][0] = Some(Piece::new(Side::Black, Kind::Pawn)); // a1
        g.board[1][1] = Some(Piece::new(Side::White, Kind::Pawn)); // b2 — закрывает ход
        g.board[2][2] = Some(Piece::new(Side::White, Kind::Pawn)); // c3 — закрывает взятие
        g.turn = Side::Black;
        g.tick(0.05);
        assert_eq!(g.turn, Side::White, "ход перешёл белым");
        assert_eq!(g.passes, 1);
        assert!(g.log.iter().any(|l| l.contains("пропуск")), "пропуск в журнале");
        assert!(!g.is_over(), "это не поражение");
    }

    #[test]
    fn auto_pass_stops_after_two() {
        let mut g = Game::new(25.0);
        g.board = [[None; 8]; 8];
        g.phase = Phase::Checkers;
        g.board[0][0] = Some(Piece::new(Side::Black, Kind::Pawn)); // a1
        g.board[1][1] = Some(Piece::new(Side::White, Kind::Pawn)); // b2
        g.board[2][2] = Some(Piece::new(Side::White, Kind::Pawn)); // c3
        g.turn = Side::Black;
        g.passes = 2;
        g.auto_pass();
        assert_eq!(g.turn, Side::Black, "после двух пропусков ждём сумерки");
        assert_eq!(g.passes, 2);
    }

    #[test]
    fn both_stuck_triggers_rescue_twilight() {
        let mut g = Game::new(25.0);
        g.phase = Phase::Checkers;
        for r in 0..8 {
            for f in 0..8 {
                let side = if (r + f) % 2 == 0 {
                    Side::White
                } else {
                    Side::Black
                };
                g.board[r][f] = Some(Piece::new(side, Kind::Pawn));
            }
        }
        g.turn = Side::White;
        // первый пропуск, второй сразу запускает сумерки
        g.tick(0.05);
        assert_eq!(g.passes, 1, "первый пропуск");
        g.tick(0.05);
        assert!(g.trans > 0.0, "оба застряли — сумерки включились");
        assert_eq!(g.phase, Phase::Checkers, "фаза сменится после перехода");
        assert_eq!(g.passes, 0);
        assert!(g
            .log
            .iter()
            .any(|l| l.contains("сумерки выводят в шахматы")));
        // переход завершается — выходим в шахматы
        for _ in 0..40 {
            g.tick(0.05);
        }
        assert_eq!(g.phase, Phase::Chess, "сумерки вывели в шахматы");
        assert_eq!(g.trans, 0.0);
    }

    #[test]
    fn rescue_twilight_is_temporary() {
        let mut g = Game::new(25.0);
        g.twilight_by_moves = false;
        g.phase = Phase::Checkers;
        g.passes = 2;
        g.tick(0.05);
        assert!(g.trans > 0.0, "тупик запускает сумерки");
        for _ in 0..40 {
            g.tick(0.05);
        }
        assert_eq!(g.phase, Phase::Chess, "вышли в шахматы");
        // обычный таймер снова работает: следующий переход вернёт шашки
        g.phase_left = 0.0;
        g.tick(0.05);
        assert!(g.trans > 0.0, "обычные сумерки не отключены");
        for _ in 0..40 {
            g.tick(0.05);
        }
        assert_eq!(g.phase, Phase::Checkers, "цикл продолжается");
    }

    #[test]
    fn winning_capture_is_recorded() {
        let mut g = test_game();
        g.phase = Phase::Checkers;
        g.board = [[None; 8]; 8];
        let mut damka = Piece::new(Side::White, Kind::Rook);
        damka.crowned = true;
        g.board[3][3] = Some(damka); // d4
        g.board[4][4] = Some(Piece::new(Side::Black, Kind::King)); // e5
        g.turn = Side::White;
        g.apply(Move {
            from: (3, 3),
            to: (5, 5),
            captured: Some((4, 4)),
        });
        assert!(g.is_over());
        assert_eq!(g.last_move, Some(((3, 3), (5, 5))));
        assert_eq!(
            g.last_capture.map(|(sq, p)| (sq, p.kind)),
            Some(((4, 4), Kind::King))
        );
        assert!(g.piece_at((5, 5)).is_some());
    }

    fn dump(g: &Game) -> String {
        let mut s = String::new();
        for r in (0..8).rev() {
            for f in 0..8 {
                let c = match g.board[r][f] {
                    None => '.',
                    Some(p) => {
                        let base = match p.kind {
                            Kind::Pawn => 'p',
                            Kind::Knight => 'n',
                            Kind::Bishop => 'b',
                            Kind::Rook => 'r',
                            Kind::Queen => 'q',
                            Kind::King => 'k',
                        };
                        if p.side == Side::White {
                            base.to_ascii_uppercase()
                        } else {
                            base
                        }
                    }
                };
                s.push(c);
                s.push(' ');
            }
            s.push('\n');
        }
        s.push_str(&format!(
            "phase={:?} turn={:?} status={:?} chain={:?} trans={} left={}\n",
            g.phase, g.turn, g.status, g.chain, g.trans, g.phase_left
        ));
        s
    }

    #[test]
    fn checkers_moves_are_reachable() {
        let mut seed = 0x1234_5678_9ABC_DEF0u64;
        let mut next = move || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            (seed >> 33) as usize
        };
        for game_i in 0..200 {
            let mut g = Game::new(25.0);
            g.phase = Phase::Checkers;
            for ply in 0..200 {
                if g.is_over() {
                    break;
                }
                let moves = g.all_moves();
                if moves.is_empty() {
                    assert!(
                        g.passes > 0,
                        "пусто без пропуска: партия {game_i}, полуход {ply}\n{}",
                        dump(&g)
                    );
                    break;
                }
                for mv in &moves {
                    let reachable = g
                        .moves_for(mv.from)
                        .iter()
                        .any(|m| m.to == mv.to && m.captured == mv.captured);
                    if !reachable {
                        panic!(
                            "ход не выбирается кликом: партия {game_i}, полуход {ply}, {mv:?}\n{}",
                            dump(&g)
                        );
                    }
                }
                let mv = moves[next() % moves.len()];
                g.apply(mv);
                g.tick(0.0);
            }
        }
    }

    /// Дамка берёт короля наступлением на его клетку: на краю доски за
    /// королём нет поля приземления, иначе край был бы крепостью.
    #[test]
    fn damka_takes_king_on_board_edge() {
        let mut g = test_game();
        g.board = [[None; 8]; 8];
        g.phase = Phase::Checkers;
        g.board[0][7] = Some(Piece::new(Side::White, Kind::King)); // h1 — край
        let mut damka = Piece::new(Side::Black, Kind::Rook);
        damka.crowned = true;
        g.board[3][4] = Some(damka); // e4 — по диагонали к h1
        g.turn = Side::Black;
        let moves = g.all_moves();
        assert!(
            moves.iter().any(|m| m.to == (7, 0) && m.captured == Some((7, 0))),
            "дамка должна взять короля на краю: {moves:?}"
        );
    }

    /// Простая шашка край не пробивает: ей нужна клетка за королём.
    #[test]
    fn simple_piece_cannot_take_king_on_edge() {
        let mut g = test_game();
        g.board = [[None; 8]; 8];
        g.phase = Phase::Checkers;
        g.board[0][7] = Some(Piece::new(Side::White, Kind::King)); // h1 — край
        g.board[1][6] = Some(Piece::new(Side::Black, Kind::Pawn)); // g2
        g.turn = Side::Black;
        let moves = g.all_moves();
        assert!(
            moves.iter().all(|m| m.captured != Some((7, 0))),
            "простая шашка не берёт короля на краю: {moves:?}"
        );
    }

    /// Перед сменой фаз панель должна предупреждать: король под ударом.
    #[test]
    fn chess_phase_warns_about_king_after_flip() {
        let mut g = test_game();
        g.board = [[None; 8]; 8];
        g.phase = Phase::Chess;
        g.set_twilight_by_moves(true);
        g.set_phase_len(Phase::Chess, 1);
        g.board[1][5] = Some(Piece::new(Side::White, Kind::King)); // f2
        g.board[3][7] = Some(Piece::new(Side::Black, Kind::King)); // h4
        g.turn = Side::White;
        assert!(
            g.king_danger_after_flip(Side::White),
            "белый король на диагонали чёрного — смена фаз его погубит"
        );
    }

}

#[cfg(test)]
mod nature_tests {
    use super::*;

    /// «Только шахматы»: переворота не бывает, сколько ни идёт время.
    #[test]
    fn chess_only_never_flips() {
        let mut g = Game::new(5.0);
        g.set_nature(Nature::Chess);
        assert_eq!(g.nature, Nature::Chess);
        assert_eq!(g.phase, Phase::Chess);
        for _ in 0..400 {
            g.tick(0.05);
        }
        assert_eq!(g.phase, Phase::Chess, "природа зафиксирована");
        assert!(!g.twilight_on());
    }

    /// «Только шашки»: партия начинается в шашках и там же остаётся.
    #[test]
    fn checkers_only_starts_and_stays_in_checkers() {
        let mut g = Game::new(5.0);
        g.set_nature(Nature::Checkers);
        assert_eq!(g.phase, Phase::Checkers);
        for _ in 0..400 {
            g.tick(0.05);
        }
        assert_eq!(g.phase, Phase::Checkers);
    }

    /// Гибрид — прежнее поведение: природа меняется.
    #[test]
    fn hybrid_still_flips() {
        let mut g = Game::new(5.0);
        // Смена по времени: по умолчанию включена смена по ходам.
        g.set_twilight_by_moves(false);
        let mut flipped = false;
        for _ in 0..2000 {
            g.tick(0.05);
            if g.phase == Phase::Checkers {
                flipped = true;
                break;
            }
        }
        assert!(flipped, "сумерки должны были перевернуть природу");
    }

    /// Природа входит в состояние партии, которое уезжает по сети.
    #[test]
    fn nature_survives_state_roundtrip() {
        for nature in [Nature::Hybrid, Nature::Chess, Nature::Checkers] {
            let mut g = Game::new(20.0);
            g.set_nature(nature);
            let bytes = g.export_state();
            let mut back = Game::new(20.0);
            assert!(back.import_state(&bytes), "состояние читается");
            assert_eq!(back.nature, nature);
        }
    }
}

#[cfg(test)]
mod russian_checkers {
    use super::*;

    /// В режиме «только шашки» простая шашка не ходит назад.
    #[test]
    fn men_move_forward_only() {
        let mut g = Game::new_nature(20.0, Nature::Checkers);
        // b8 → c7/a7 назад для чёрных? берём белую шашку с c3 (старт)
        // Проще: ходим белой с b2 вперёд и проверяем, что назад из b2 нет.
        g.turn = Side::White;
        let from = (2usize, 2usize); // c3 — впереди свободно
        let quiet = g.checker_quiet_from(from);
        assert!(!quiet.is_empty(), "у шашки есть ходы");
        for mv in quiet {
            assert!(
                mv.to.1 > from.1,
                "простая шашка идёт только вперёд: {:?}",
                mv.to
            );
        }
    }

    #[test]
    fn no_moves_is_loss_or_draw_by_setting() {
        // Белая шашка на a1 заперта: b2 занята, взятие через b2 упирается
        // в занятую c3. По умолчанию — поражение, с настройкой — ничья.
        let make = || {
            let mut g = Game::new_nature(25.0, Nature::Checkers);
            g.board = [[None; 8]; 8];
            let man = |side| Piece {
                side,
                kind: Kind::Pawn,
                crowned: false,
                bounded: false,
                held: false,
            };
            g.board[0][0] = Some(man(Side::White));
            g.board[1][1] = Some(man(Side::Black));
            g.board[2][2] = Some(man(Side::Black));
            g.turn = Side::White;
            g
        };
        let mut loss = make();
        loss.no_move_loss = true;
        loss.tick(0.05);
        assert!(
            matches!(loss.status, Status::Win { side: Side::Black, .. }),
            "по умолчанию нет хода — поражение"
        );
        let mut draw = make();
        draw.no_move_loss = false;
        draw.tick(0.05);
        assert!(
            matches!(draw.status, Status::Draw { .. }),
            "с настройкой нет хода — ничья"
        );
    }

    /// `capture_moves()` — ровно взятия из `all_moves()` и в том же порядке:
    /// на него опирается тихий поиск ИИ, и расхождение меняло бы перебор.
    /// Проверяем на случайных партиях при всех сочетаниях правил шашек
    /// (обязательный бой, максимальная цепочка, уход короля, ловушки).
    #[test]
    fn capture_moves_match_filtered_all_moves() {
        for mandatory in [false, true] {
            for max_chain in [false, true] {
                for king_escape in [false, true] {
                    let mut g = Game::new(20.0);
                    g.nature = Nature::Hybrid;
                    g.set_phase_len(Phase::Chess, 6);
                    g.set_phase_len(Phase::Checkers, 4);
                    g.mandatory_capture = mandatory;
                    g.max_chain = max_chain;
                    g.king_escape = king_escape;
                    g.go_traps = true;
                    g.phase = Phase::Checkers;
                    g.plies_in_phase = 0;
                    g.phase_left = 25.0;
                    g.phase_total = 25.0;
                    g.turn = Side::White;
                    let mut seed = 0x1234_5678_9ABC_DEF0u64;
                    for _ in 0..48 {
                        if g.is_over() {
                            break;
                        }
                        let all = g.all_moves();
                        if all.is_empty() {
                            break;
                        }
                        // Move не сравнивается через ==: сравниваем по полям.
                        let key = |m: &Move| (m.from, m.to, m.captured);
                        let want: Vec<_> = all
                            .iter()
                            .filter(|m| m.captured.is_some())
                            .map(key)
                            .collect();
                        let got: Vec<_> = g.capture_moves().iter().map(key).collect();
                        assert_eq!(
                            got, want,
                            "capture_moves разошёлся: mandatory={mandatory} max_chain={max_chain} \
                             king_escape={king_escape} turn={:?} pool={:?} stones={:?}",
                            g.turn, g.go_pool, g.go_stones
                        );
                        seed = seed
                            .wrapping_mul(6364136223846793005)
                            .wrapping_add(1442695040888963407);
                        let mv = all[((seed >> 33) as usize) % all.len()];
                        g.apply(mv);
                        if g.pending_promotion.is_some() {
                            g.choose_promotion(Kind::Queen);
                        }
                        g.settle_twilight();
                        if g.pending_promotion.is_some() {
                            g.choose_promotion(Kind::Queen);
                        }
                    }
                }
            }
        }
    }


    /// Последний ход для подсветки: обычный ход — откуда/куда; серия взятий —
    /// начало серии и итоговая клетка (серия — один ход); камень — точка
    /// постановки (`from == to` в координатах пересечения 1..=7).
    #[test]
    fn last_move_spans_capture_series_and_stone() {
        let mut g = Game::new(20.0);
        g.phase = Phase::Checkers;
        g.mandatory_capture = false;
        g.board = [[None; 8]; 8];
        g.board[0][0] = Some(Piece::new(Side::White, Kind::King)); // a1
        // Чёрный король подальше от диагонали b2–d4–f6 (иначе дамка на f6
        // могла бы продолжить серию взятием короля).
        g.board[7][0] = Some(Piece::new(Side::Black, Kind::King)); // a8
        let mut damka = Piece::new(Side::White, Kind::Pawn);
        damka.crowned = true;
        g.board[1][1] = Some(damka); // b2 — белая дамка
        g.board[2][2] = Some(Piece::new(Side::Black, Kind::Pawn)); // c3
        g.board[4][4] = Some(Piece::new(Side::Black, Kind::Pawn)); // e5
        g.board[6][0] = Some(Piece::new(Side::Black, Kind::Pawn)); // a7
        g.turn = Side::White;

        // Первый отрезок серии: b2×c3 → d4.
        g.apply(Move {
            from: (1, 1),
            to: (3, 3),
            captured: Some((2, 2)),
        });
        assert_eq!(g.last_move, Some(((1, 1), (3, 3))), "первый отрезок серии");
        assert!(g.chain.is_some(), "серия продолжается");

        // Второй отрезок: d4×e5 → f6. Начало серии остаётся b2.
        g.apply(Move {
            from: (3, 3),
            to: (5, 5),
            captured: Some((4, 4)),
        });
        assert_eq!(
            g.last_move,
            Some(((1, 1), (5, 5))),
            "серия: откуда ушла в начале и куда встала в итоге"
        );
        assert!(g.chain.is_none(), "серия окончена");
        assert_eq!(g.turn, Side::Black);

        // Обычный ход соперника — подсветка переходит на него.
        g.apply(Move {
            from: (0, 6),
            to: (1, 5),
            captured: None,
        });
        assert_eq!(g.last_move, Some(((0, 6), (1, 5))));

        // Ход-камень: from == to — точка постановки (i, j) в 1..=7.
        let mut t = Game::new(20.0);
        t.phase = Phase::Checkers;
        t.go_traps = true;
        t.mandatory_capture = false;
        t.board = [[None; 8]; 8];
        t.board[0][0] = Some(Piece::new(Side::White, Kind::King)); // a1
        t.board[7][7] = Some(Piece::new(Side::Black, Kind::King)); // h8
        t.go_pool = [1, 0];
        t.turn = Side::White;
        let v = crate::traps::vertex(4, 4).expect("точка (4,4)");
        let sq = crate::traps::vertex_sq(v);
        t.apply(Move {
            from: sq,
            to: sq,
            captured: None,
        });
        assert_eq!(
            t.last_move,
            Some((sq, sq)),
            "камень: последний ход — точка постановки"
        );
        assert!(t.go_stones[0] & (1u64 << v) != 0, "камень стоит на доске");
    }

    /// Сдача в сети: победа достаётся сопернику, причина видна в статусе.
    #[test]
    fn resign_gives_win_to_opponent() {
        let mut g = Game::new(25.0);
        g.resign(Side::White);
        match &g.status {
            Status::Win { side, reason } => {
                assert_eq!(*side, Side::Black);
                assert_eq!(reason, "соперник сдался");
            }
            other => panic!("ожидалась победа чёрных: {other:?}"),
        }
        assert!(g.is_over());
    }

    /// Ничья по согласию: статус Draw с причиной «по согласию».
    #[test]
    fn agreed_draw_ends_game() {
        let mut g = Game::new(25.0);
        g.agree_draw();
        match &g.status {
            Status::Draw { reason } => assert_eq!(reason, "по согласию"),
            other => panic!("ожидалась ничья: {other:?}"),
        }
        assert!(g.is_over());
    }


    /// 0.26.1: невидимые ловушки (`go_unseen`) для правил не существуют:
    /// шашка на мину невидимой стороны не гибнет, а видимая — гибнет.
    /// Камни при этом остаются на доске (по ним работают правила постановки).
    #[test]
    fn unseen_mines_do_not_catch() {
        let make = || -> Game {
            let mut g = Game::new(25.0);
            g.phase = Phase::Checkers;
            g.nature = Nature::Hybrid;
            g.go_traps = true;
            g.mandatory_capture = false;
            g.twilight_by_moves = true;
            g.chess_moves = 8;
            g.checkers_moves = 8;
            g.board = [[None; 8]; 8];
            g.board[0][0] = Some(Piece::new(Side::White, Kind::King)); // a1
            g.board[7][7] = Some(Piece::new(Side::Black, Kind::King)); // h8
            g.board[2][2] = Some(Piece::new(Side::White, Kind::Pawn)); // c3
            // Чёрная мина на d4: камни на углах (3,3) и (4,4).
            g.go_stones[1] = (1u64 << traps::vertex(3, 3).unwrap())
                | (1u64 << traps::vertex(4, 4).unwrap());
            g.turn = Side::White;
            g
        };
        let mv = Move { from: (2, 2), to: (3, 3), captured: None };
        let mut seen = make();
        seen.apply(mv);
        assert!(seen.board[3][3].is_none(), "видимая мина ловит шашку");
        assert_eq!(seen.go_caught, [0, 1]);
        assert!(seen.go_stones[1] == 0, "видимая мина сработала — камни ушли");

        let mut blind = make();
        blind.go_unseen = [false, true];
        blind.apply(mv);
        assert!(blind.board[3][3].is_some(), "невидимая мина не срабатывает");
        assert_eq!(blind.go_caught, [0, 0], "невидимая мина никого не поймала");
        assert!(
            blind.go_stones[1].count_ones() == 2,
            "камни невидимой мины остались на доске"
        );
        // Без пометки невидимости то же состояние ловит как обычно.
        blind.go_unseen = [false, false];
        assert!(!traps::mines_on(&blind.go_stones, Side::Black, (3, 3)).is_empty());
    }

    /// P1.1 (#39): состояние для сети несёт историю и счётчики ничьих.
    /// После export → import совпадают история, ключи позиций, счётчики
    /// no_capture_plies/quiet_king_plies/repetition_count и флаги правил.
    #[test]
    fn state_roundtrip_keeps_history_and_draw_counters() {
        let mut a = Game::new(25.0);
        a.apply(Move { from: (4, 1), to: (4, 3), captured: None }); // e2-e4
        a.apply(Move { from: (4, 6), to: (4, 4), captured: None }); // e7-e5
        a.king_escape = false;
        a.move_timer = true;
        a.draw_plies = 7;
        a.hold_max = 3;
        a.traps_hidden = true;
        // #73: выбранная при превращении фигура тоже должна доехать.
        a.history[0].promo = Some(Kind::Knight);
        a.position_history.push(0x1111_2222_3333_4444);
        a.position_history.push(a.position_key());
        let before_key = a.position_key();
        let before_rep = a.repetition_count();
        assert_eq!(a.no_capture_plies(), 2, "до экспорта счётчик не нулевой");
        let data = a.export_state();
        let mut b = Game::new(25.0);
        assert!(b.import_state(&data), "состояние читается");
        assert_eq!(b.history.len(), a.history.len());
        for (x, y) in b.history.iter().zip(a.history.iter()) {
            assert_eq!(x.side, y.side);
            assert_eq!(x.kind, y.kind);
            assert_eq!(x.damka, y.damka);
            assert_eq!(x.from, y.from);
            assert_eq!(x.to, y.to);
            assert_eq!(x.captured, y.captured);
            assert_eq!(x.phase, y.phase);
            assert_eq!(x.promo, y.promo, "выбранная при превращении фигура доехала");
        }
        assert_eq!(b.position_history, a.position_history);
        assert_eq!(b.position_key(), before_key);
        assert_eq!(b.repetition_count(), before_rep, "троекратное повторение не обнулилось");
        assert_eq!(b.no_capture_plies(), a.no_capture_plies());
        assert_eq!(b.quiet_king_plies(), a.quiet_king_plies());
        assert!(!b.king_escape, "king_escape доехал");
        assert!(b.move_timer, "move_timer доехал");
        assert_eq!(b.draw_plies, 7);
        assert_eq!(b.hold_max, 3);
        assert!(b.traps_hidden, "«Ловушки соперника: скрыты» доехали");
        // Обратная совместимость: старое состояние без хвоста (ровно по
        // `starter_ends`) читается как «истории нет», счётчики по умолчанию.
        // Хвост теперь длиннее: +1 байт `traps_hidden` и +по байту
        // превращения на каждую запись хода (0.26.3, #73).
        let ext_len = 7 + 8 * a.history.len() + 8 * a.position_history.len() + 1
            + a.history.len();
        let cut = data.len() - ext_len;
        let mut old = Game::new(25.0);
        old.king_escape = false;
        assert!(old.import_state(&data[..cut]), "старое состояние без хвоста");
        assert!(old.history.is_empty());
        assert!(old.position_history.is_empty());
        assert!(old.king_escape, "без хвоста king_escape — по умолчанию true");
        assert!(!old.traps_hidden, "без байта скрытых ловушек — видны");
        // А битый хвост (посреди записей) отвергается, а не читается молча.
        let mut broken = Game::new(25.0);
        assert!(!broken.import_state(&data[..data.len() - 8]));
    }


    /// #73: выбор фигуры при превращении запоминается в записи хода —
    /// лог пишет суффикс, а `--replay` проверяет тот же ход.
    #[test]
    fn choose_promotion_remembers_choice_in_history() {
        let mut g = Game::new(25.0);
        g.nature = Nature::Chess;
        g.phase = Phase::Chess;
        g.twilight_by_moves = true;
        g.board = [[None; 8]; 8];
        g.board[0][0] = Some(Piece::new(Side::White, Kind::King)); // a1
        g.board[7][7] = Some(Piece::new(Side::Black, Kind::King)); // h8
        g.board[6][4] = Some(Piece::new(Side::White, Kind::Pawn)); // e7
        g.turn = Side::White;
        g.apply(Move { from: (4, 6), to: (4, 7), captured: None }); // e7-e8
        assert!(g.pending_promotion.is_some(), "ждём выбора фигуры");
        assert_eq!(g.history.last().map(|m| m.promo), Some(None));
        g.choose_promotion(Kind::Knight);
        assert_eq!(g.history.last().map(|m| m.promo), Some(Some(Kind::Knight)));
        assert_eq!(g.board[7][4].map(|p| p.kind), Some(Kind::Knight));
    }

}
