//! Код правил — компактное буквенно-цифровое представление игровых настроек.
//!
//! Правила пакуются в 31 бит и защищаются контрольной суммой CRC8, затем
//! кодируются в 8 символов base32 (алфавит без похожих букв I, L, O, U).
//! Код отображается как `XXXX-XXXX`: его удобно продиктовать или скопировать.
//! Ввод нормализуется: регистр любой, дефисы и пробелы игнорируются,
//! O→0, I→1, L→1. Ошибка в одном символе отсеивается контрольной суммой.
//!
//! Зачем так: код передаётся голосом и руками, поэтому важны три свойства —
//! короткий, без похожих символов и с обнаружением опечаток. 31 бит данных
//! плюс 8 бит CRC дают ровно 39 бит, а 8 символов по 5 бит — 40: старший
//! разряд всегда ноль, и он же отсекает мусор при разборе.
//!
//! Формат версионирован (`CODE_VERSION`), но новые правила добавляются
//! в свободные биты: так старые коды продолжают читаться, а новый бит
//! в них просто равен нулю.
//!
//! Кроме полного кода есть компактный, 4 символа (20 бит) — для кода
//! приглашения. В нём нет контрольной суммы: он служит предпросмотром,
//! а точные правила приходят в рукопожатии.

use crate::game::{Game, Phase};

/// Версия формата кода: меняется, если состав правил изменится.
///
/// Версия входит в байты, по которым считается CRC. Это ловит не только
/// опечатки, но и коды, записанные другой версией игры с другой раскладкой
/// битов: такой код просто не пройдёт проверку.
const CODE_VERSION: u8 = 2;

/// Base32 без похожих символов (Crockford-алфавит).
///
/// Исключены I, L, O и U: первые три путаются с 1 и 0 на слух и в рукописном
/// виде, U — чтобы в алфавите не возникало случайных нецензурных сочетаний.
const ALPHABET: &[u8] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// Параметры правил, достаточные для воспроизведения партии.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Rules {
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
    /// Длина шахматной фазы в полных ходах (1–8), режим «по ходам».
    pub chess_moves: u8,
    /// Длина шашечной фазы в полных ходах (1–8), режим «по ходам».
    pub checkers_moves: u8,
}

impl Rules {
    /// Текущие правила партии.
    pub fn from_game(game: &Game) -> Self {
        Self {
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
            chess_moves: game.chess_moves,
            checkers_moves: game.checkers_moves,
        }
    }

    /// Применяет правила к партии: сначала лимит хода, затем режим смены фаз,
    /// чтобы новые значения вступили в силу сразу.
    pub fn apply(&self, game: &mut Game) {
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
        game.set_phase_len(Phase::Chess, self.chess_moves);
        game.set_phase_len(Phase::Checkers, self.checkers_moves);
    }

    /// Краткое описание правил для сообщения «применено».
    pub fn summary(&self) -> String {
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
        crate::i18n::trf("Смена фаз: {mode}", &[("mode", &mode)])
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
fn pack(r: &Rules) -> u32 {
    let chess = ((r.chess_len.round().clamp(5.0, 60.0) - 5.0) / 5.0) as u32;
    let checkers = ((r.checkers_len.round().clamp(5.0, 60.0) - 5.0) / 5.0) as u32;
    let auto_max = ((r.auto_max.round().clamp(10.0, 60.0) - 10.0) / 5.0) as u32;
    let mtl = ((r.move_time_limit.round().clamp(10.0, 180.0) - 10.0) / 5.0) as u32;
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
        twilight_by_moves: v & 1 != 0,
        auto_phase: (v >> 1) & 1 != 0,
        promotion_choice: (v >> 2) & 1 != 0,
        mandatory_capture: (v >> 3) & 1 != 0,
        crown_non_pawns: (v >> 4) & 1 != 0,
        max_chain: (v >> 5) & 1 != 0,
        chess_moves: ((((v >> 6) & 0x3) | (((v >> 27) & 1) << 2)) as u8) + 1,
        checkers_moves: (((v >> 28) & 0x7) as u8) + 1,
        chess_len: ((((v >> 8) & 0xF) as f32) * 5.0) + 5.0,
        checkers_len: ((((v >> 12) & 0xF) as f32) * 5.0) + 5.0,
        auto_max: ((((v >> 16) & 0xF) as f32) * 5.0) + 10.0,
        move_time_limit: ((((v >> 20) & 0x3F) as f32) * 5.0) + 10.0,
        king_escape: (v >> 26) & 1 != 0,
    }
}

/// CRC8-полином 0x07, начальное значение 0x29.
///
/// Ненулевое начальное значение выбрано, чтобы код из одних нулей не давал
/// нулевую контрольную сумму: иначе «пустой» ввод выглядел бы валидным.
/// Полином 0x07 — стандартный CRC-8/ATM, обнаруживает все одиночные
/// и двойные ошибки в байтах.
fn crc8(data: &[u8]) -> u8 {
    let mut crc: u8 = 0x29;
    for &b in data {
        crc ^= b;
        for _ in 0..8 {
            crc = if crc & 0x80 != 0 { (crc << 1) ^ 0x07 } else { crc << 1 };
        }
    }
    crc
}

/// Кодирует правила в строку вида `XXXX-XXXX`.
///
/// Шаги: payload 31 бит → байты [версия, 4 байта payload] → CRC8 по ним →
/// 39-битное слово `payload | crc << 31` → 8 групп по 5 бит → символы
/// алфавита. Младшие биты идут первыми, поэтому код получается устойчивым:
/// изменение одного поля меняет только свой участок строки.
pub fn encode(r: &Rules) -> String {
    let payload = pack(r);
    let bytes = [CODE_VERSION, payload as u8, (payload >> 8) as u8, (payload >> 16) as u8, (payload >> 24) as u8];
    let crc = crc8(&bytes);
    let bits = (payload as u64) | ((crc as u64) << 31);
    let mut chars = [0u8; 8];
    for (i, c) in chars.iter_mut().enumerate() {
        *c = ALPHABET[((bits >> (i * 5)) & 0x1F) as usize];
    }
    let s = String::from_utf8_lossy(&chars).into_owned();
    format!("{}-{}", &s[..4], &s[4..])
}

/// Красивый вид сетевого кода: `XXXX+XXXX`. В отличие от игрового
/// (4 символа) плюс сразу показывает, что это код рукопожатия.
///
/// Разделители любого вида выкидываются, поэтому функция идемпотентна:
/// повторный вызов на уже красивом коде ничего не меняет. Код другой длины
/// возвращается как есть — портить чужую строку незачем.
/// Байты правил для провода: версия формата и 31-битный payload.
///
/// По сети правила едут бинарно: канал уже шифруется и аутентифицируется
/// (Noise_XX), поэтому контрольная сумма для обнаружения порчи не нужна.
/// Текстовый код с CRC остаётся там, где его читает человек: в логах,
/// в поле «код правил» и в приглашении.
pub fn to_bytes(r: &Rules) -> [u8; 5] {
    let payload = pack(r);
    [
        CODE_VERSION,
        payload as u8,
        (payload >> 8) as u8,
        (payload >> 16) as u8,
        (payload >> 24) as u8,
    ]
}

/// Разбирает байты правил. None — чужая версия формата или мусор.
///
/// Версия в байтах заменяет проверку CRC: сборка с другой раскладкой битов
/// не примет приветствие вместо того, чтобы начать партию с другими правилами.
pub fn from_bytes(bytes: &[u8; 5]) -> Option<Rules> {
    if bytes[0] != CODE_VERSION {
        return None;
    }
    let payload = u32::from_le_bytes([bytes[1], bytes[2], bytes[3], bytes[4]]);
    if payload >> 31 != 0 {
        return None;
    }
    Some(unpack(payload))
}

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
/// дефисы, плюсы и пробелы удаляются. Возвращает None, если остались посторонние
/// символы или длина не 8.
///
/// Замены не случайны: человек, диктующий код, путает 0 и O, 1 и I/L.
/// Поэтому оба варианта сводятся к цифрам, и код, набранный «как услышал»,
/// всё равно декодируется.
fn normalize(input: &str) -> Option<[u8; 8]> {
    let mut out = [0u8; 8];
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
                out[n] = up as u8;
                n += 1;
            }
            _ => return None,
        }
    }
    if n == 8 {
        Some(out)
    } else {
        None
    }
}

/// Декодирует код в правила. None — код повреждён или неверной длины.
///
/// Три проверки: все символы есть в алфавите (иначе None), старший бит
/// 39 нулевой (иначе это не наш код), CRC совпадает. Только после них
/// payload распаковывается — так битый код не превращается в случайные
/// правила.
// Разбор полного кода нужен тестам формата: по сети правила едут байтами,
// а строка с CRC остаётся для логов и для людей.
#[allow(dead_code)]
pub fn decode(input: &str) -> Option<Rules> {
    let chars = normalize(input)?;
    let mut bits: u64 = 0;
    for (i, &c) in chars.iter().enumerate() {
        let pos = ALPHABET.iter().position(|&a| a == c)?;
        bits |= (pos as u64) << (i * 5);
    }
    // Старший бит 39 должен быть нулём.
    if bits >= 1 << 39 {
        return None;
    }
    let payload = (bits & 0x7FFF_FFFF) as u32;
    let crc = ((bits >> 31) & 0xFF) as u8;
    let bytes = [CODE_VERSION, payload as u8, (payload >> 8) as u8, (payload >> 16) as u8, (payload >> 24) as u8];
    if crc8(&bytes) != crc {
        return None;
    }
    Some(unpack(payload))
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
    let chars = normalize(input)?;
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
// Компактный код настроек для кода приглашения: 4 символа, 20 бит
// ---------------------------------------------------------------------------

/// Упаковывает правила в 20 бит (4 символа base32).
///
/// В режиме «по ходам» нужны длина фазы в полных ходах и время хода,
/// в режиме «по времени» — длины фаз и максимум случайности.
/// Биты общие, но читаются по-разному в зависимости от режима: так
/// 20 бит вмещают два взаимоисключающих набора параметров.
///
/// Шаг времени хода здесь 10 с (а не 5, как в полном коде): экономия двух
/// бит, а для предпросмотра приглашения точности достаточно.
fn pack20(r: &Rules) -> u32 {
    let mut v: u32 = 0;
    v |= r.twilight_by_moves as u32; // 0
    v |= (r.auto_phase as u32) << 1; // 1
    v |= (r.promotion_choice as u32) << 2; // 2
    v |= (r.mandatory_capture as u32) << 3; // 3
    v |= (r.crown_non_pawns as u32) << 4; // 4
    v |= (r.max_chain as u32) << 5; // 5
    // Бит 17 свободен в обоих режимах (по ходам: 13..19, по времени: 17..19).
    v |= (r.king_escape as u32) << 17;
    if r.twilight_by_moves {
        v |= ((r.chess_moves.clamp(1, 8) - 1) as u32) << 6; // 6..8
        v |= ((r.checkers_moves.clamp(1, 8) - 1) as u32) << 9; // 9..11
        let mtl =
            ((r.move_time_limit.round().clamp(10.0, 180.0) - 10.0) / 10.0) as u32; // 0..17
        v |= mtl << 12; // 12..16
    } else {
        let chess = ((r.chess_len.round().clamp(5.0, 60.0) - 5.0) / 5.0) as u32;
        let checkers = ((r.checkers_len.round().clamp(5.0, 60.0) - 5.0) / 5.0) as u32;
        let auto = ((r.auto_max.round().clamp(10.0, 60.0) - 10.0) / 10.0) as u32;
        v |= chess << 6; // 6..9
        v |= checkers << 10; // 10..13
        v |= auto << 14; // 14..16
    }
    v
}

/// Разбирает компактный код в правила (см. `pack20`).
///
/// Поля, которые не поместились в 20 бит, заполняются разумными значениями
/// по умолчанию: в режиме «по ходам» длительности фаз не передаются,
/// в режиме «по времени» — время хода. Иначе в структуре остались бы нули,
/// и предпросмотр показывал бы неверные числа.
fn unpack20(v: u32) -> Rules {
    let by_moves = v & 1 != 0;
    Rules {
        twilight_by_moves: by_moves,
        auto_phase: (v >> 1) & 1 != 0,
        promotion_choice: (v >> 2) & 1 != 0,
        mandatory_capture: (v >> 3) & 1 != 0,
        crown_non_pawns: (v >> 4) & 1 != 0,
        max_chain: (v >> 5) & 1 != 0,
        king_escape: (v >> 17) & 1 != 0,
        chess_moves: if by_moves {
            (((v >> 6) & 0x7) as u8) + 1
        } else {
            6
        },
        checkers_moves: if by_moves {
            (((v >> 9) & 0x7) as u8) + 1
        } else {
            4
        },
        chess_len: if by_moves {
            20.0
        } else {
            ((((v >> 6) & 0xF) as f32) * 5.0) + 5.0
        },
        checkers_len: if by_moves {
            20.0
        } else {
            ((((v >> 10) & 0xF) as f32) * 5.0) + 5.0
        },
        auto_max: if by_moves {
            60.0
        } else {
            ((((v >> 14) & 0x7) as f32) * 10.0) + 10.0
        },
        move_time_limit: if by_moves {
            ((((v >> 12) & 0x1F) as f32) * 10.0) + 10.0
        } else {
            60.0
        },
    }
}

/// Компактный код настроек для кода приглашения: ровно 4 символа.
///
/// Без контрольной суммы: ошибка в приглашении не страшна — точные правила
/// приходят в рукопожатии, а блок настроек здесь служит предпросмотром.
pub fn encode_compact(r: &Rules) -> String {
    let v = pack20(r);
    let mut out = [0u8; 4];
    for (i, c) in out.iter_mut().enumerate() {
        *c = ALPHABET[((v >> (i * 5)) & 0x1F) as usize];
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Разбирает компактный код настроек. None — посторонние символы или длина.
///
/// Нормализация та же, что у полного кода (регистр, O/I/L, разделители),
/// но проверять CRC нечего: в 4 символах его нет.
pub fn decode_compact(input: &str) -> Option<Rules> {
    let mut vals = [0u8; 4];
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
                if n >= 4 {
                    return None;
                }
                let pos = ALPHABET.iter().position(|&a| a == up as u8)?;
                vals[n] = pos as u8;
                n += 1;
            }
            _ => return None,
        }
    }
    if n != 4 {
        return None;
    }
    let mut v: u32 = 0;
    for (i, &p) in vals.iter().enumerate() {
        v |= (p as u32) << (i * 5);
    }
    Some(unpack20(v))
}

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
        assert!(!decode(&encode(&r)).unwrap().king_escape, "код рукопожатия");
        assert!(
            !decode_compact(&encode_compact(&r)).unwrap().king_escape,
            "компактный код"
        );
        r.king_escape = true;
        assert!(decode(&encode(&r)).unwrap().king_escape);
        assert!(decode_compact(&encode_compact(&r)).unwrap().king_escape);
    }

    #[test]
    fn code_roundtrip_defaults() {
        let r = default_rules();
        let code = encode(&r);
        assert_eq!(code.len(), 9, "код XXXX-XXXX");
        let back = decode(&code).expect("код по умолчанию декодируется");
        assert_eq!(back, r);
    }

    #[test]
    fn compact_code_roundtrip() {
        // «По ходам»: время хода и длины фаз восстанавливаются точно.
        let r = Rules {
            twilight_by_moves: true,
            auto_phase: false,
            chess_len: 25.0,
            checkers_len: 10.0,
            auto_max: 60.0,
            move_time_limit: 60.0,
            promotion_choice: false,
            mandatory_capture: true,
            crown_non_pawns: true,
                max_chain: true,
                king_escape: true,
                chess_moves: 6,
                checkers_moves: 6,
        };
        let code = encode_compact(&r);
        assert_eq!(code.chars().count(), 4, "компактный код — 4 символа");
        let back = decode_compact(&code).expect("компактный код декодируется");
        assert_eq!(back.move_time_limit, 60.0);
        assert_eq!(back.chess_moves, 6);
        assert_eq!(back.checkers_moves, 6);
        assert!(back.max_chain);
        assert!(back.mandatory_capture && back.crown_non_pawns);
        // «По времени, случайно»: восстанавливается максимум случайности.
        let r2 = Rules {
            twilight_by_moves: false,
            auto_phase: true,
            chess_len: 60.0,
            checkers_len: 45.0,
            auto_max: 30.0,
            move_time_limit: 60.0,
            promotion_choice: true,
            mandatory_capture: false,
            crown_non_pawns: false,
                max_chain: true,
                king_escape: true,
                chess_moves: 6,
                checkers_moves: 6,
        };
        let back2 = decode_compact(&encode_compact(&r2)).unwrap();
        assert_eq!(back2.auto_max, 30.0);
        assert_eq!(back2.chess_len, 60.0);
        assert_eq!(back2.checkers_len, 45.0);
        assert!(back2.promotion_choice);
        // Неиспользуемое в этом режиме поле — значение по умолчанию.
        assert_eq!(back2.move_time_limit, 60.0);
    }

    #[test]
    fn codes_carry_new_rules() {
        let r = Rules {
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
            chess_moves: 4,
                checkers_moves: 4,
        };
        let short = decode_compact(&encode_compact(&r)).expect("компактный код");
        assert_eq!(short.chess_moves, 4);
        assert_eq!(short.checkers_moves, 4);
        assert!(!short.max_chain, "«цепочка: любая» едет в компактном коде");
        let full = decode(&encode(&r)).expect("код рукопожатия");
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
                let full = decode(&encode(&r)).expect("код рукопожатия");
                assert_eq!(
                    (full.chess_moves, full.checkers_moves),
                    (chess, checkers),
                    "полный код: {chess}/{checkers}"
                );
                let short = decode_compact(&encode_compact(&r)).expect("компактный код");
                assert_eq!(
                    (short.chess_moves, short.checkers_moves),
                    (chess, checkers),
                    "компактный код: {chess}/{checkers}"
                );
            }
        }
    }

    /// Сетевой код показывается через плюс и разбирается обратно.
    #[test]
    fn network_code_is_shown_with_plus() {
        let r = default_rules();
        let code = encode(&r);
        let shown = pretty(&code);
        assert_eq!(shown.chars().count(), 9, "XXXX+XXXX");
        assert_eq!(shown.chars().filter(|c| *c == '+').count(), 1);
        assert_eq!(decode(&shown).expect("код с плюсом"), r);
    }

    #[test]
    fn code_roundtrip_all_variants() {
        let variants = [
            Rules {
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
                chess_moves: 6,
                checkers_moves: 6,
            },
            Rules {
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
                chess_moves: 6,
                checkers_moves: 6,
            },
            Rules {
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
                chess_moves: 6,
                checkers_moves: 6,
            },
        ];
        for r in variants {
            let code = encode(&r);
            let back = decode(&code).expect("декодируется");
            assert_eq!(back, r, "код {}", code);
        }
    }

    #[test]
    fn code_rejects_corrupted_char() {
        let r = default_rules();
        let code = encode(&r);
        // Портим второй символ: меняем на соседний по алфавиту.
        let mut chars: Vec<char> = code.chars().collect();
        let c = chars[1];
        let pos = ALPHABET.iter().position(|&a| a == c as u8).unwrap();
        let next = ALPHABET[(pos + 1) % ALPHABET.len()] as char;
        chars[1] = next;
        let broken: String = chars.into_iter().collect();
        if broken != code {
            assert!(decode(&broken).is_none(), "испорченный код {broken} не декодируется");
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
        let r = default_rules();
        let code = encode(&r);
        let short = &code[..7];
        assert!(decode(short).is_none());
        let extra = format!("{}X", code);
        assert!(decode(&extra).is_none());
        let bad = format!("{}#X", code);
        assert!(decode(&bad).is_none());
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
