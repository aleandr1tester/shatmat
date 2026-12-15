//! Код правил — компактное буквенно-цифровое представление игровых настроек.
//!
//! Код один, и он полный: правила пакуются в 31 бит, сверху кладутся четыре
//! бита версии формата, и всё это кодируется в 7 символов base32 (алфавит без
//! похожих букв I, L, O, U). Код отображается как `XXXX-XXX`: его удобно
//! продиктовать или скопировать, и он восстанавливает настройки бит в бит.
//!
//! Когда правил стало больше, чем помещается в 35 бит (чип «Пешка-дамка →
//! ферзь»), код вырос до 9 символов `XXXX-XXXXX`: младшие 35 бит — тот же
//! старый код, старшие 10 — версия расширения и новые флаги. Старые
//! 7-символьные коды читаются как «новый флаг выключен», а при выключенном
//! флаге игра по-прежнему выдаёт старый код — так старые и новые сборки
//! понимают друг друга, пока новое правило не включено.
//!
//! Контрольной суммы нет: код короткий, алфавит без похожих символов,
//! а главное — правила, пришедшие по сети, передаются байтами и проверяются
//! версией формата. Версия в старших битах отсекает код, записанный сборкой
//! с другой раскладкой.
//!
//! Ввод нормализуется: регистр любой, дефисы, плюсы и пробелы игнорируются,
//! O→0, I→1, L→1.

use crate::game::{Game, Nature, Phase};

/// База версии формата кода.
///
/// Четыре бита версии в старшей части слова несут сразу две вещи: формат
/// раскладки и фиксированную природу партии. Значения 4..=6 — одна и та же
/// раскладка payload: `BASE + 0` — гибрид, `+1` — только шахматы,
/// `+2` — только шашки. Так природа входит в код бесплатно, без новых битов,
/// а смена самой раскладки начнётся со значения 8.
pub const CODE_VERSION_BASE: u8 = 4;

/// Версия формата, природа и флаг «бить только вперёд» одним числом.
///
/// Значения 4..=6 — природа без флага, 8..=10 — те же природы с флагом.
fn code_version(r: &Rules) -> u8 {
    // Значение версии кодирует раскладку целиком: 4 + (природа, флаг боя,
    // флаг «нет хода — поражение»). Двенадцать комбинаций укладываются
    // в четвёрку бит (4..=15), а другие значения остаются под новые раскладки.
    let mut mode = r.nature.as_u8();
    if r.capture_forward_only {
        mode += 3;
    }
    if r.no_move_loss {
        mode += 6;
    }
    CODE_VERSION_BASE + mode
}

/// Разбирает версию кода: (природа, «бить только вперёд»). Чужая версия — None.
fn unpack_version(version: u8) -> Option<(Nature, bool, bool)> {
    // 4 + (природа 0..2, +3 «бить только вперёд», +6 «нет хода — поражение»).
    if version < CODE_VERSION_BASE || version > CODE_VERSION_BASE + 11 {
        return None;
    }
    let mode = version - CODE_VERSION_BASE;
    let no_move_loss = mode >= 6;
    let rest = mode % 6;
    let forward_only = rest >= 3;
    let nature = Nature::from_u8(rest % 3);
    Some((nature, forward_only, no_move_loss))
}

/// Base32 без похожих символов (Crockford-алфавит).
///
/// Исключены I, L, O и U: первые три путаются с 1 и 0 на слух и в рукописном
/// виде, U — чтобы в алфавите не возникало случайных нецензурных сочетаний.
const ALPHABET: &[u8] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// Параметры правил, достаточные для воспроизведения партии.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Rules {
    /// Природа партии: гибрид или одна игра.
    pub nature: Nature,
    /// Смена фаз: true — по ходам, false — по времени.
    pub twilight_by_moves: bool,
    /// Случайная длительность фаз (режим «по времени»).
    pub auto_phase: bool,
    /// Длительность фазы шахмат, 5–60 с.
    pub chess_len: f32,
    /// Длительность фазы шашек, 5–60 с.
    pub checkers_len: f32,
    /// Максимум случайной длительности фазы, 10–60 с.
    pub auto_max: f32,
    /// Время на один ход в режиме «по ходам», 10–180 с.
    pub move_time_limit: f32,
    /// Превращение пешки: true — выбор фигуры, false — всегда ферзь.
    pub promotion_choice: bool,
    /// Обязательное взятие в шашках.
    pub mandatory_capture: bool,
    /// Дамки: true — превращаются все фигуры, false — только пешки.
    pub crown_non_pawns: bool,
    /// Максимальная цепочка: брать надо самую длинную серию взятий.
    pub max_chain: bool,
    /// Король под боем может уйти вместо обязательного взятия.
    pub king_escape: bool,
    /// Чип «Пешка-дамка → ферзь»: пешка, ставшая в шашках дамкой, при
    /// переходе в шахматы становится ферзём, где бы ни стояла. false —
    /// ферзём становится только пешка на последнем ряду (старое правило).
    /// Имеет смысл только в сумерках (`nature == Hybrid`).
    pub damka_pawn_queen: bool,
    /// Простые шашки бьют только вперёд.
    pub capture_forward_only: bool,
    /// Нет хода — поражение (иначе пропуск хода).
    pub no_move_loss: bool,
    /// Длина шахматной фазы в полных ходах (1–8), режим «по ходам».
    pub chess_moves: u8,
    /// Длина шашечной фазы в полных ходах (1–8), режим «по ходам».
    pub checkers_moves: u8,
    /// Скрывать время и число ходов до смены природы (только сумерки).
    pub hide_switch_hint: bool,
}

impl Rules {
    /// Текущие правила партии.
    pub fn from_game(game: &Game) -> Self {
        Self {
            nature: game.nature,
            twilight_by_moves: game.twilight_by_moves,
            auto_phase: game.auto_phase,
            chess_len: game.chess_len,
            checkers_len: game.checkers_len,
            auto_max: game.auto_max,
            move_time_limit: game.move_time_limit,
            promotion_choice: game.promotion_choice,
            mandatory_capture: game.mandatory_capture,
            crown_non_pawns: game.crown_non_pawns,
            max_chain: game.max_chain,
            king_escape: game.king_escape,
            damka_pawn_queen: game.damka_pawn_queen && game.nature == Nature::Hybrid,
            capture_forward_only: game.capture_forward_only,
            no_move_loss: game.no_move_loss,
            chess_moves: game.chess_moves,
            checkers_moves: game.checkers_moves,
            hide_switch_hint: game.hide_switch_hint,
        }
    }

    /// Применяет правила к партии: сначала лимит хода, затем режим смены фаз,
    /// чтобы новые значения вступили в силу сразу.
    pub fn apply(&self, game: &mut Game) {
        game.set_nature(self.nature);
        game.set_move_time_limit(self.move_time_limit);
        game.set_twilight_by_moves(self.twilight_by_moves);
        game.set_len(Phase::Chess, self.chess_len);
        game.set_len(Phase::Checkers, self.checkers_len);
        game.set_auto_max(self.auto_max);
        game.set_auto(self.auto_phase);
        game.promotion_choice = self.promotion_choice;
        game.mandatory_capture = self.mandatory_capture;
        game.crown_non_pawns = self.crown_non_pawns;
        game.max_chain = self.max_chain;
        game.king_escape = self.king_escape;
        // Чип имеет смысл только в сумерках: в одной игре переворота нет.
        game.damka_pawn_queen = self.damka_pawn_queen && self.nature == Nature::Hybrid;
        game.capture_forward_only = self.capture_forward_only;
        game.no_move_loss = self.no_move_loss;
        game.set_phase_len(Phase::Chess, self.chess_moves);
        game.set_phase_len(Phase::Checkers, self.checkers_moves);
        game.hide_switch_hint = self.hide_switch_hint && self.nature == Nature::Hybrid;
    }

    /// Краткое описание правил для сообщения «применено».
    pub fn summary(&self) -> String {
        if self.nature != Nature::Hybrid {
            return crate::i18n::trf(
                "Природа: {mode}",
                &[("mode", self.nature.one_ru())],
            );
        }
        let mode = if self.twilight_by_moves {
            crate::i18n::trf(
                "по ходам, полных ходов в фазе — шахматы {c}, шашки {s}",
                &[
                    ("c", &self.chess_moves.to_string()),
                    ("s", &self.checkers_moves.to_string()),
                ],
            )
        } else if self.auto_phase {
            crate::i18n::trf(
                "по времени, случайно 10–{max} с",
                &[("max", &fmt(self.auto_max))],
            )
        } else {
            crate::i18n::trf(
                "по времени, шахматы {chess} с, шашки {checkers} с",
                &[("chess", &fmt(self.chess_len)), ("checkers", &fmt(self.checkers_len))],
            )
        };
        let mut line = crate::i18n::trf("Смена фаз: {mode}", &[("mode", &mode)]);
        if self.hide_switch_hint {
            line.push_str(crate::i18n::tr(" · без подсказки до смены"));
        }
        line
    }
}

fn fmt(secs: f32) -> String {
    format!("{:.0}", secs)
}

/// Упаковывает правила в payload (26 бит). Длины — с шагом 5 с:
/// для рукопожатия этого достаточно, а биты нужны новым правилам.
///
/// Карта битов (порядок фиксирован, менять нельзя — старые коды):
/// ```text
/// 0      twilight_by_moves      6..7   младшие биты chess_moves
/// 1      auto_phase             8..11  chess_len   (5..60 с шагом 5)
/// 2      promotion_choice       12..15 checkers_len (5..60 с шагом 5)
/// 3      mandatory_capture      16..19 auto_max   (10..60 с шагом 5)
/// 4      crown_non_pawns        20..25 move_time  (10..180 с шагом 5)
/// 5      max_chain              26     king_escape
/// 27     старший бит chess_moves 28..30 checkers_moves (1..8)
/// ```
/// Бит 26 был свободен и отдан `king_escape`: в кодах старой версии он
/// равен нулю, поэтому они читаются как «правило выключено».
///
/// Новых битов в раскладке нет, поэтому `hide_switch_hint` кодируется
/// запасными значениями неиспользуемого в этом режиме поля: в «по ходам»
/// и «случайной» автосмене длина фазы по времени не нужна, а в режиме
/// фиксированного времени не нужен максимум случайного интервала. Запасное
/// значение 15 (реальные значения — 0..11 и 0..10) означает «подсказка
/// скрыта»; старые коды его не содержат и читаются как «подсказка видна».
fn pack(r: &Rules) -> u32 {
    let chess = ((r.chess_len.round().clamp(5.0, 60.0) - 5.0) / 5.0) as u32;
    let checkers = ((r.checkers_len.round().clamp(5.0, 60.0) - 5.0) / 5.0) as u32;
    let auto_max = ((r.auto_max.round().clamp(10.0, 60.0) - 10.0) / 5.0) as u32;
    let mtl = ((r.move_time_limit.round().clamp(10.0, 180.0) - 10.0) / 5.0) as u32;
    // Подсказка до смены скрыта: занимаем запасное значение 15 в поле,
    // которое в этом режиме не используется.
    let mut chess = chess;
    let mut auto_max = auto_max;
    if r.hide_switch_hint && r.nature == Nature::Hybrid {
        if r.twilight_by_moves || r.auto_phase {
            chess = 15;
        } else {
            auto_max = 15;
        }
    }
    let mut v: u32 = 0;
    v |= r.twilight_by_moves as u32; // 0
    v |= (r.auto_phase as u32) << 1; // 1
    v |= (r.promotion_choice as u32) << 2; // 2
    v |= (r.mandatory_capture as u32) << 3; // 3
    v |= (r.crown_non_pawns as u32) << 4; // 4
    v |= (r.max_chain as u32) << 5; // 5
    let cm = (r.chess_moves.clamp(1, 8) - 1) as u32; // 0..7
    v |= (cm & 0x3) << 6; // 6..7: младшие биты длины шахматной фазы
    v |= (cm >> 2) << 27; // 27: старший бит
    v |= ((r.checkers_moves.clamp(1, 8) - 1) as u32) << 28; // 28..30: шашечная фаза
    v |= chess << 8; // 8..11
    v |= checkers << 12; // 12..15
    v |= auto_max << 16; // 16..19
    v |= mtl << 20; // 20..25
    // Бит 26 свободен: новое правило не ломает старые коды (там он 0).
    v |= (r.king_escape as u32) << 26;
    v
}

/// Распаковывает payload в правила — обратное к `pack`, бит в бит.
fn unpack(v: u32) -> Rules {
    Rules {
        nature: Nature::Hybrid,
        capture_forward_only: false,
        no_move_loss: true,
        twilight_by_moves: v & 1 != 0,
        auto_phase: (v >> 1) & 1 != 0,
        promotion_choice: (v >> 2) & 1 != 0,
        mandatory_capture: (v >> 3) & 1 != 0,
        crown_non_pawns: (v >> 4) & 1 != 0,
        max_chain: (v >> 5) & 1 != 0,
        chess_moves: ((((v >> 6) & 0x3) | (((v >> 27) & 1) << 2)) as u8) + 1,
        checkers_moves: (((v >> 28) & 0x7) as u8) + 1,
        hide_switch_hint: {
            // 15 в длине фазы — флаг «подсказка скрыта» для режимов «по ходам»
            // и «случайно»; в фиксированном времени флаг живёт в auto_max.
            let by_moves = v & 1 != 0;
            let auto = (v >> 1) & 1 != 0;
            if by_moves || auto {
                ((v >> 8) & 0xF) == 15
            } else {
                ((v >> 16) & 0xF) == 15
            }
        },
        chess_len: {
            let raw = (v >> 8) & 0xF;
            let by_moves = v & 1 != 0;
            let auto = (v >> 1) & 1 != 0;
            if (by_moves || auto) && raw == 15 {
                25.0
            } else {
                (raw as f32) * 5.0 + 5.0
            }
        },
        checkers_len: ((((v >> 12) & 0xF) as f32) * 5.0) + 5.0,
        auto_max: {
            let raw = (v >> 16) & 0xF;
            let by_moves = v & 1 != 0;
            let auto = (v >> 1) & 1 != 0;
            if !by_moves && !auto && raw == 15 {
                60.0
            } else {
                (raw as f32) * 5.0 + 10.0
            }
        },
        move_time_limit: ((((v >> 20) & 0x3F) as f32) * 5.0) + 10.0,
        king_escape: (v >> 26) & 1 != 0,
        // Новый флаг живёт в расширении 9-символьного кода; в старых
        // 7-символьных кодах его нет — читается как «выключен».
        damka_pawn_queen: false,
    }
}


/// Версия расширения кода (биты 35–37). Единица — нынешняя раскладка:
/// бит 38 — «Пешка-дамка → ферзь», биты 39–44 зарезервированы под будущие
/// правила. Версия расширения отсекает коды, записанные сборкой с другой
/// раскладкой старших битов.
const EXT_VERSION_BASE: u8 = 1;

/// Старшие 10 бит 9-символьного кода: версия расширения и новый флаг.
fn ext_bits(flag: bool) -> u16 {
    (EXT_VERSION_BASE as u16) | ((flag as u16) << 3)
}

/// Упаковывает 35-битное ядро (версия формата + payload) в base32.
fn core_chars(bits: u64, n: usize) -> String {
    let mut chars = vec![0u8; n];
    for (i, c) in chars.iter_mut().enumerate() {
        *c = ALPHABET[((bits >> (i * 5)) & 0x1F) as usize];
    }
    String::from_utf8_lossy(&chars).into_owned()
}

/// Кодирует правила в строку вида `XXXX-XXX` (7 символов) или `XXXX-XXXXX`
/// (9 символов — когда включён чип «Пешка-дамка → ферзь»).
///
/// Шаги: payload 31 бит | версия в битах 31–34 → 35-битное ядро → 7 групп
/// по 5 бит. Если новый флаг включён, сверху добавляются 10 бит расширения
/// (версия расширения + флаг) — получается 45 бит и 9 символов. При
/// выключенном флаге выдаётся старый 7-символьный код: его понимают и
/// прежние сборки.
pub fn encode(r: &Rules) -> String {
    let core = (pack(r) as u64) | ((code_version(r) as u64) << 31);
    if r.damka_pawn_queen {
        let bits = core | ((ext_bits(true) as u64) << 35);
        let s = core_chars(bits, 9);
        return format!("{}-{}", &s[..4], &s[4..]);
    }
    let s = core_chars(core, 7);
    format!("{}-{}", &s[..4], &s[4..])
}

/// Байты правил для провода: версия формата, 31-битный payload и байт
/// расширения (версия расширения + чип «Пешка-дамка → ферзь»).
///
/// По сети правила едут бинарно: канал уже шифруется и аутентифицируется
/// (Noise_XX), поэтому контрольная сумма для обнаружения порчи не нужна.
/// Текстовый код с CRC остаётся там, где его читает человек: в логах,
/// в поле «код правил» и в приглашении.
pub fn to_bytes(r: &Rules) -> [u8; 6] {
    let payload = pack(r);
    [
        code_version(r),
        payload as u8,
        (payload >> 8) as u8,
        (payload >> 16) as u8,
        (payload >> 24) as u8,
        ext_bits(r.damka_pawn_queen) as u8,
    ]
}

/// Разбирает байты правил. None — чужая версия формата или мусор.
///
/// Принимает 5 байт (старый формат без расширения — новый флаг выключен)
/// и 6 байт (с байтом расширения). Версия в байтах заменяет проверку CRC:
/// сборка с другой раскладкой битов не примет приветствие вместо того,
/// чтобы начать партию с другими правилами.
pub fn from_bytes(bytes: &[u8]) -> Option<Rules> {
    if bytes.len() != 5 && bytes.len() != 6 {
        return None;
    }
    let (nature, forward_only, no_move_loss) = unpack_version(bytes[0])?;
    let payload = u32::from_le_bytes([bytes[1], bytes[2], bytes[3], bytes[4]]);
    if payload >> 31 != 0 {
        return None;
    }
    let ext = if bytes.len() == 6 {
        bytes[5] as u16
    } else {
        // Старый формат: расширения нет, новый флаг выключен.
        ext_bits(false)
    };
    if ext != ext_bits(false) && ext != ext_bits(true) {
        return None;
    }
    let mut rules = unpack(payload);
    rules.nature = nature;
    rules.capture_forward_only = forward_only;
    rules.no_move_loss = no_move_loss;
    rules.damka_pawn_queen = ext == ext_bits(true);
    Some(rules)
}

/// Красивый вид сетевого кода: `XXXX+XXXX`. В отличие от игрового
/// (7 или 9 символов) плюс сразу показывает, что это код рукопожатия.
///
/// Разделители любого вида выкидываются, поэтому функция идемпотентна:
/// повторный вызов на уже красивом коде ничего не меняет. Код другой длины
/// возвращается как есть — портить чужую строку незачем.
pub fn pretty(code: &str) -> String {
    let chars: Vec<char> = code.chars().filter(|c| *c != '-' && *c != '+' && *c != ' ').collect();
    if chars.len() == 8 {
        let head: String = chars[..4].iter().collect();
        let tail: String = chars[4..].iter().collect();
        format!("{head}+{tail}")
    } else {
        code.to_string()
    }
}

/// Нормализует введённый код: верхний регистр, O→0, I→1, L→1,
/// дефисы, плюсы и пробелы удаляются. Возвращает None, если остались
/// посторонние символы или длина не 7 и не 9.
///
/// Замены не случайны: человек, диктующий код, путает 0 и O, 1 и I/L.
/// Поэтому оба варианта сводятся к цифрам, и код, набранный «как услышал»,
/// всё равно декодируется.
fn normalize(input: &str) -> Option<Vec<u8>> {
    let mut out = [0u8; 9];
    let mut n = 0;
    for ch in input.chars() {
        let up = ch.to_ascii_uppercase();
        let up = match up {
            'O' => '0',
            'I' | 'L' => '1',
            other => other,
        };
        match up {
            '-' | '+' | ' ' => continue,
            '0'..='9' | 'A'..='Z' => {
                if n >= 9 {
                    return None;
                }
                out[n] = up as u8;
                n += 1;
            }
            _ => return None,
        }
    }
    if n == 7 || n == 9 {
        Some(out[..n].to_vec())
    } else {
        None
    }
}

/// Декодирует код в правила. None — код повреждён или неверной длины.
///
/// Проверки: все символы есть в алфавите (иначе None) и версия формата
/// наша. Контрольной суммы нет — опечатка обычно даёт чужую версию и код
/// отвергается; payload распаковывается только после этого. 7-символьный
/// код читается как старый (новый флаг выключен), 9-символьный несёт
/// расширение с флагом «Пешка-дамка → ферзь».
// Разбор полного кода нужен тестам формата: по сети правила едут байтами,
// а строка остаётся для логов и для людей.
#[allow(dead_code)]
pub fn decode(input: &str) -> Option<Rules> {
    let chars = normalize(input)?;
    let mut bits: u64 = 0;
    for (i, &c) in chars.iter().enumerate() {
        let pos = ALPHABET.iter().position(|&a| a == c)?;
        bits |= (pos as u64) << (i * 5);
    }
    // Версия формата занимает биты 31–34: код другой раскладки не принимаем.
    let (nature, forward_only, no_move_loss) = unpack_version(((bits >> 31) & 0xF) as u8)?;
    let mut rules = unpack((bits & 0x7FFF_FFFF) as u32);
    rules.nature = nature;
    rules.capture_forward_only = forward_only;
    rules.no_move_loss = no_move_loss;
    if chars.len() == 9 {
        let ext = ((bits >> 35) & 0x3FF) as u16;
        if ext != ext_bits(false) && ext != ext_bits(true) {
            return None;
        }
        rules.damka_pawn_queen = ext == ext_bits(true);
    }
    Some(rules)
}

/// Кодирует произвольные байты в base32 (Crockford-алфавит, без паддинга).
///
/// Потоковый вариант: биты накапливаются в `u64`, как только их набирается
/// пять — выдаётся символ. В конце остаток дополняется нулями, поэтому длина
/// строки всегда `ceil(бит / 5)`; распаковка такую строку понимает,
/// потому что лишние нули оказываются в младших разрядах.
pub fn base32(bytes: &[u8]) -> String {
    let mut bits: u64 = 0;
    let mut nbits: u32 = 0;
    let mut out = String::new();
    for &b in bytes {
        bits = (bits << 8) | b as u64;
        nbits += 8;
        while nbits >= 5 {
            nbits -= 5;
            out.push(ALPHABET[((bits >> nbits) & 0x1F) as usize] as char);
        }
    }
    if nbits > 0 {
        out.push(ALPHABET[((bits << (5 - nbits)) & 0x1F) as usize] as char);
    }
    out
}

/// Декодирует 8-символьный идентификатор игрока в 5 байт.
/// None — посторонние символы или неверная длина.
///
/// В отличие от кода правил здесь нет ни версии, ни CRC: идентификатор —
/// просто 40 бит, выданных генератором, и проверять в нём нечего.
pub fn decode_id(input: &str) -> Option<[u8; 5]> {
    let mut chars = [0u8; 8];
    let mut n = 0;
    for ch in input.chars() {
        let up = ch.to_ascii_uppercase();
        let up = match up {
            'O' => '0',
            'I' | 'L' => '1',
            other => other,
        };
        match up {
            '-' | '+' | ' ' => continue,
            '0'..='9' | 'A'..='Z' => {
                if n >= 8 {
                    return None;
                }
                chars[n] = up as u8;
                n += 1;
            }
            _ => return None,
        }
    }
    if n != 8 {
        return None;
    }
    let mut bits: u64 = 0;
    for &c in &chars {
        let pos = ALPHABET.iter().position(|&a| a == c)?;
        bits = (bits << 5) | pos as u64;
    }
    let mut out = [0u8; 5];
    for (i, b) in out.iter_mut().enumerate() {
        *b = ((bits >> (32 - i * 8)) & 0xFF) as u8;
    }
    Some(out)
}

// ---------------------------------------------------------------------------
// Идентификатор игрока — 40 бит ключа в 8 символах
// ---------------------------------------------------------------------------





#[cfg(test)]
mod tests {
    use super::*;

    fn default_rules() -> Rules {
        let mut g = Game::new(20.0);
        g.checkers_len = 10.0;
        Rules::from_game(&g)
    }

    #[test]
    fn king_escape_rides_in_codes() {
        let mut r = default_rules();
        r.king_escape = false;
        assert!(!decode(&encode(&r)).unwrap().king_escape);
        r.king_escape = true;
        assert!(decode(&encode(&r)).unwrap().king_escape);
    }

    #[test]
    fn code_roundtrip_defaults() {
        // По умолчанию чип «Пешка-дамка → ферзь» включён: код 9-символьный.
        let r = default_rules();
        assert!(r.damka_pawn_queen);
        let code = encode(&r);
        assert_eq!(code.len(), 10, "код XXXX-XXXXX");
        let back = decode(&code).expect("код по умолчанию декодируется");
        assert_eq!(back, r);
        assert!(back.damka_pawn_queen);
    }

    /// Выключенный чип — старый 7-символьный код; включённый — 9 символов.
    #[test]
    fn damka_pawn_queen_rides_in_codes() {
        let mut r = default_rules();
        r.damka_pawn_queen = false;
        let old = encode(&r);
        assert_eq!(old.len(), 8, "без чипа — старый код XXXX-XXX");
        let back = decode(&old).expect("старый код читается");
        assert!(!back.damka_pawn_queen, "старый код — чип выключен");
        assert_eq!(back, r);

        r.damka_pawn_queen = true;
        let new = encode(&r);
        assert_eq!(new.len(), 10, "с чипом — код XXXX-XXXXX");
        let back = decode(&new).expect("новый код читается");
        assert!(back.damka_pawn_queen);
        assert_eq!(back, r);
    }

    /// Старый 7-символьный код по-прежнему значит «чип выключен».
    #[test]
    fn old_codes_mean_flag_off() {
        let mut r = default_rules();
        r.damka_pawn_queen = false;
        r.twilight_by_moves = true;
        r.chess_moves = 4;
        r.checkers_moves = 4;
        let old = encode(&r);
        assert_eq!(old.len(), 8);
        let back = decode(&old).expect("старый код читается");
        assert!(!back.damka_pawn_queen);
        assert_eq!(back, r);
    }


    #[test]
    fn codes_carry_new_rules() {
        let r = Rules {
            nature: crate::game::Nature::Hybrid,
            capture_forward_only: false,
            no_move_loss: true,
            twilight_by_moves: true,
            auto_phase: false,
            chess_len: 20.0,
            checkers_len: 20.0,
            auto_max: 60.0,
            move_time_limit: 60.0,
            promotion_choice: false,
            mandatory_capture: true,
            crown_non_pawns: true,
            max_chain: false,
            king_escape: true,
            damka_pawn_queen: true,
            chess_moves: 4,
                checkers_moves: 4,
                hide_switch_hint: false,
        };
        let full = decode(&encode(&r)).expect("код правил");
        assert_eq!(full.chess_moves, 4);
        assert_eq!(full.checkers_moves, 4);
        assert!(!full.max_chain);
    }

    /// Код вмещает любые допустимые длины фаз — 1..8 для шахмат и шашек.
    #[test]
    fn code_carries_any_phase_lengths() {
        for chess in 1..=8u8 {
            for checkers in 1..=8u8 {
                let mut r = default_rules();
                r.twilight_by_moves = true;
                r.chess_moves = chess;
                r.checkers_moves = checkers;
                let full = decode(&encode(&r)).expect("код правил");
                assert_eq!(
                    (full.chess_moves, full.checkers_moves),
                    (chess, checkers),
                    "код: {chess}/{checkers}"
                );
            }
        }
    }


    #[test]
    fn code_carries_hide_switch_hint() {
        for (by_moves, auto) in [(true, false), (false, true), (false, false)] {
            let mut r = default_rules();
            r.twilight_by_moves = by_moves;
            r.auto_phase = auto;
            r.hide_switch_hint = true;
            let full = decode(&encode(&r)).expect("код правил");
            assert!(full.hide_switch_hint, "флаг скрытия потерян");
            let mut off = r;
            off.hide_switch_hint = false;
            let plain = decode(&encode(&off)).expect("код правил");
            assert!(!plain.hide_switch_hint, "флаг появился сам");
        }
    }

    #[test]
    fn code_roundtrip_all_variants() {
        let variants = [
            Rules {
            nature: crate::game::Nature::Hybrid,
            capture_forward_only: false,
            no_move_loss: true,
                twilight_by_moves: false,
                auto_phase: false,
                chess_len: 5.0,
                checkers_len: 60.0,
                auto_max: 10.0,
                move_time_limit: 10.0,
                promotion_choice: true,
                mandatory_capture: false,
                crown_non_pawns: false,
                max_chain: true,
                king_escape: true,
                damka_pawn_queen: true,
                chess_moves: 6,
                checkers_moves: 6,
                hide_switch_hint: false,
            },
            Rules {
            nature: crate::game::Nature::Hybrid,
            capture_forward_only: false,
            no_move_loss: true,
                twilight_by_moves: true,
                auto_phase: true,
                chess_len: 60.0,
                checkers_len: 5.0,
                auto_max: 60.0,
                move_time_limit: 180.0,
                promotion_choice: false,
                mandatory_capture: true,
                crown_non_pawns: true,
                max_chain: true,
                king_escape: true,
                damka_pawn_queen: true,
                chess_moves: 6,
                checkers_moves: 6,
                hide_switch_hint: false,
            },
            Rules {
            nature: crate::game::Nature::Hybrid,
            capture_forward_only: false,
            no_move_loss: true,
                twilight_by_moves: false,
                auto_phase: true,
                chess_len: 35.0,
                checkers_len: 25.0,
                auto_max: 45.0,
                move_time_limit: 95.0,
                promotion_choice: true,
                mandatory_capture: false,
                crown_non_pawns: true,
                max_chain: true,
                king_escape: true,
                damka_pawn_queen: false,
                chess_moves: 6,
                checkers_moves: 6,
                hide_switch_hint: false,
            },
        ];
        for r in variants {
            let code = encode(&r);
            let back = decode(&code).expect("декодируется");
            assert_eq!(back, r, "код {}", code);
        }
    }

    /// Код, записанный другой версией формата, не принимается: версия
    /// занимает биты 31–34 и проверяется вместо контрольной суммы.
    #[test]
    fn code_rejects_foreign_version() {
        // И старый 7-символьный, и новый 9-символьный код отвергают чужую
        // версию формата: она занимает биты 31–34 (значения 4..=15 — наша
        // раскладка), поэтому «чужая версия» — выставленный старший бит.
        for flag in [false, true] {
            let mut r = default_rules();
            r.damka_pawn_queen = flag;
            let code = encode(&r);
            let plain: Vec<char> = code.chars().filter(|c| *c != '-').collect();
            let mut vals: Vec<u8> = plain
                .iter()
                .map(|c| ALPHABET.iter().position(|&a| a == *c as u8).unwrap() as u8)
                .collect();
            vals[6] ^= 0b10000;
            let broken: String = vals.iter().map(|v| ALPHABET[*v as usize] as char).collect();
            assert!(decode(&broken).is_none(), "код чужой версии не принимается (чип={flag})");
        }
    }

    #[test]
    fn code_accepts_lowercase_and_hyphens() {
        let r = default_rules();
        let code = encode(&r);
        let messy: String = code
            .chars()
            .map(|c| if c == '-' { '-' } else { c.to_ascii_lowercase() })
            .collect();
        let back = decode(&messy).expect("строчный код с дефисом декодируется");
        assert_eq!(back, r);
    }

    #[test]
    fn code_accepts_lookalike_letters() {
        let r = default_rules();
        let code = encode(&r);
        // Заменяем 0→O и 1→I: нормализация должна вернуть тот же код.
        let o1: String = code
            .chars()
            .map(|c| match c {
                '0' => 'O',
                '1' => 'I',
                other => other,
            })
            .collect();
        let back = decode(&o1).expect("O/I/L нормализуются");
        assert_eq!(back, r);
    }

    #[test]
    fn code_apply_matches_game() {
        let mut g = Game::new(20.0);
        g.checkers_len = 10.0;
        let r = Rules::from_game(&g);
        assert!(r.damka_pawn_queen, "по умолчанию чип включён");
        let code = encode(&r);
        let mut other = Game::new(60.0);
        other.checkers_len = 60.0;
        other.twilight_by_moves = false;
        other.auto_phase = true;
        other.promotion_choice = true;
        other.mandatory_capture = false;
        other.crown_non_pawns = false;
        other.move_time_limit = 180.0;
        let back = decode(&code).unwrap();
        back.apply(&mut other);
        assert_eq!(Rules::from_game(&other), r, "после применения код совпадает");
    }

    #[test]
    fn code_rejects_wrong_length() {
        // Старый 7-символьный код: длины 6, 8 и 9 значимых символов — мимо.
        let mut r = default_rules();
        r.damka_pawn_queen = false;
        let old = encode(&r);
        assert!(decode(&old[..7]).is_none(), "6 значимых символов");
        assert!(decode(&format!("{old}X")).is_none(), "8 значимых символов");
        assert!(decode(&format!("{old}XX")).is_none(), "9 значимых у старого кода");
        assert!(decode(&format!("{old}#X")).is_none(), "посторонний символ");

        // Новый 9-символьный код: 8 и 10 значимых символов — мимо.
        let new = encode(&default_rules());
        let plain: String = new.chars().filter(|c| *c != '-').collect();
        assert_eq!(plain.len(), 9);
        assert!(decode(&plain[..8]).is_none(), "8 значимых");
        assert!(decode(&format!("{plain}0")).is_none(), "10 значимых");
        assert!(decode(&format!("{plain}#")).is_none(), "посторонний символ");
    }

    /// Расширение 9-символьного кода проверяется версией: чужую версию
    /// расширения и ненулевые зарезервированные биты код не принимает.
    #[test]
    fn code_rejects_foreign_extension() {
        let code = encode(&default_rules());
        let plain: Vec<char> = code.chars().filter(|c| *c != '-').collect();
        assert_eq!(plain.len(), 9);
        // Собираем 45-битное слово и правим старшие биты напрямую:
        // биты 35–37 — версия расширения (1), бит 38 — чип, 39–44 — запас.
        let mut bits: u64 = 0;
        for (i, &c) in plain.iter().enumerate() {
            let pos = ALPHABET.iter().position(|&a| a == c as u8).unwrap() as u64;
            bits |= pos << (i * 5);
        }
        let render = |bits: u64| -> String {
            let mut s = String::new();
            for i in 0..9 {
                s.push(ALPHABET[((bits >> (i * 5)) & 0x1F) as usize] as char);
            }
            s
        };
        // Чужая версия расширения: 1 → 3 (бит 36).
        assert!(decode(&render(bits ^ (1 << 36))).is_none(), "чужая версия расширения");
        // Зарезервированный бит 39 не должен быть выставлен.
        assert!(decode(&render(bits | (1 << 39))).is_none(), "зарезервированный бит");
        // А без чипа (бит 38 снят) 9-символьный код читается как «выключен».
        let off = decode(&render(bits & !(1 << 38))).expect("девятисимвольный без чипа");
        assert!(!off.damka_pawn_queen);
    }

    #[test]
    fn base32_roundtrip_for_id() {
        let key = [0x12, 0x34, 0x56, 0x78, 0x9A];
        let id = base32(&key);
        assert_eq!(id.len(), 8, "ID из 5 байт — 8 символов");
        assert_eq!(decode_id(&id).expect("ID декодируется"), key);
        let messy = format!("{}-{}", &id[..4], &id[4..]).to_lowercase();
        assert_eq!(decode_id(&messy).expect("ID с дефисом"), key);
        assert_eq!(decode_id("00O0-0O00").expect("O нормализуется"), [0; 5]);
        assert!(decode_id("12345").is_none(), "короткий ID отклоняется");
        assert!(decode_id("1234567#").is_none(), "посторонние символы отклоняются");
    }
}
