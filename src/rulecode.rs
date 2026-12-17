//! Код правил — компактное буквенно-цифровое представление игровых настроек.
//!
//! Код один, и он полный: всегда 9 символов `XXXX-XXXXX` — это 45 бит base32
//! (алфавит без похожих букв I, L, O, U): 31 бит данных, 4 бита версии формата
//! и 10 бит расширения (природа партии, три флага шашек, чип «Пешка-дамка →
//! ферзь», «подсказка до смены» и запас под будущие правила). Код
//! восстанавливает настройки бит в бит; его удобно скопировать, продиктовать
//! или увидеть в логе.
//!
//! Совместимости со старыми 7-символьными кодами нет: игра — прототип, и
//! формат менялся вместе с правилами. 7-символьный код — просто неверный код:
//! один и тот же текст не должен значить разное в разных сборках. Коды другой
//! раскладки отсекает версия формата в битах 31–34.
//!
//! Контрольной суммы нет: код короткий, алфавит без похожих символов, а
//! правила, пришедшие по сети, передаются байтами и проверяются той же
//! версией формата.
//!
//! Ввод нормализуется: регистр любой, дефисы, плюсы и пробелы игнорируются,
//! O→0, I→1, L→1.

use crate::game::{Game, MineMode, Nature, Phase};

/// Версия формата кода (биты 31–34). Единица — нынешняя раскладка: 31 бит
/// данных + 10 бит расширения. Код с другой версией не принимается — так
/// отсекаются и старые 7-символьные коды, и будущие раскладки.
const FORMAT_VERSION: u8 = 1;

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
    /// «Ловушки» (прототип): срубленные фигуры возвращаются камнями в
    /// шашечной фазе. Имеет смысл только в сумерках.
    pub go_traps: bool,
    /// Смена фаз «по ходам» с нечётным порогом: фазу заканчивает тот, кто её
    /// начинал (начинающий делает N ходов, второй — N−1). Только сумерки.
    pub starter_ends: bool,
    /// Циклер «Мина»: что мина делает с попавшейся фигурой («для всех»,
    /// «антидамка», «задержание»). Имеет смысл только при включённых ловушках.
    pub mine_mode: MineMode,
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
            hide_switch_hint: game.hide_switch_hint && game.nature == Nature::Hybrid,
            go_traps: game.go_traps && game.nature == Nature::Hybrid,
            starter_ends: game.starter_ends && game.nature == Nature::Hybrid,
            mine_mode: game.mine_mode,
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
        // «Ловушки» — расширение только для сумерек.
        game.go_traps = self.go_traps && self.nature == Nature::Hybrid;
        // Нечётный порог смены фаз — правило сумерек «по ходам».
        game.starter_ends = self.starter_ends && self.nature == Nature::Hybrid;
        game.mine_mode = self.mine_mode;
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
        if self.starter_ends {
            line.push_str(crate::i18n::tr(" · фазу заканчивает начинающий"));
        }
        if self.hide_switch_hint {
            line.push_str(crate::i18n::tr(" · без подсказки до смены"));
        }
        line
    }
}

fn fmt(secs: f32) -> String {
    format!("{:.0}", secs)
}

/// Раскладка кода — 45 бит, всегда 9 символов `XXXX-XXXXX`.
///
/// ```text
/// 0      twilight_by_moves      6..7   младшие биты chess_moves
/// 1      auto_phase             8..11  chess_len   (5..60 с шагом 5)
/// 2      promotion_choice       12..15 checkers_len (5..60 с шагом 5)
/// 3      mandatory_capture      16..19 auto_max   (20..60 с шагом 5; коды 0–1 = 10/15 с больше не выдаются)
/// 4      crown_non_pawns        20..25 move_time  (10..180 с шагом 5)
/// 5      max_chain              26     king_escape
/// 27     старший бит chess_moves 28..30 checkers_moves (1..8)
/// 31..34 версия формата (1)
/// 35..36 природа: 0 — сумерки, 1 — шахматы, 2 — шашки
/// 37     «бить только вперёд»
/// 38     «нет хода — поражение»
/// 39     чип «Пешка-дамка → ферзь»
/// 40     «подсказка до смены» скрыта
/// 41     «Ловушки» (прототип, только сумерки)
/// 42..43 циклер «Мина»: 0 — для всех, 1 — антидамка, 2 — задержание
/// 44     «фазу заканчивает начинающий» (нечётный порог по ходам)
/// ```
///
/// Длины — с шагом 5 с: для рукопожатия этого достаточно. Запасные значения
/// полей (12..15 у длин фаз, 11..15 у максимума автосмены, 35..63 у лимита
/// хода) в коде не встречаются: `rules_from_bits` их отвергает, поэтому
/// случайная строка почти всегда оказывается «неверным кодом». Прежняя версия
/// прятала «подсказку до смены» в запасное значение 15 — теперь у неё свой
/// бит 40.
fn bits_of(r: &Rules) -> u64 {
    let chess = ((r.chess_len.round().clamp(5.0, 60.0) - 5.0) / 5.0) as u64;
    let checkers = ((r.checkers_len.round().clamp(5.0, 60.0) - 5.0) / 5.0) as u64;
    let auto_max = ((r.auto_max.round().clamp(10.0, 60.0) - 10.0) / 5.0) as u64;
    let mtl = ((r.move_time_limit.round().clamp(10.0, 180.0) - 10.0) / 5.0) as u64;
    let mut v: u64 = 0;
    v |= r.twilight_by_moves as u64; // 0
    v |= (r.auto_phase as u64) << 1; // 1
    v |= (r.promotion_choice as u64) << 2; // 2
    v |= (r.mandatory_capture as u64) << 3; // 3
    v |= (r.crown_non_pawns as u64) << 4; // 4
    v |= (r.max_chain as u64) << 5; // 5
    let cm = (r.chess_moves.clamp(1, 8) - 1) as u64; // 0..7
    v |= (cm & 0x3) << 6; // 6..7: младшие биты длины шахматной фазы
    v |= (cm >> 2) << 27; // 27: старший бит
    v |= ((r.checkers_moves.clamp(1, 8) - 1) as u64) << 28; // 28..30: шашечная фаза
    v |= chess << 8; // 8..11
    v |= checkers << 12; // 12..15
    v |= auto_max << 16; // 16..19
    v |= mtl << 20; // 20..25
    v |= (r.king_escape as u64) << 26; // 26
    v |= (FORMAT_VERSION as u64) << 31; // 31..34
    v |= (r.nature.as_u8() as u64) << 35; // 35..36
    v |= (r.capture_forward_only as u64) << 37;
    v |= (r.no_move_loss as u64) << 38;
    v |= (r.damka_pawn_queen as u64) << 39;
    v |= (r.hide_switch_hint as u64) << 40;
    v |= (r.go_traps as u64) << 41; // 41: «Ловушки» (прототип)
    v |= (r.mine_mode.as_u8() as u64) << 42; // 42..43: режим мин
    v |= (r.starter_ends as u64) << 44; // 44: фазу заканчивает начинающий
    v
}

/// Разбирает 45-битное слово кода. None — чужая версия формата, ненулевой
/// запас, недопустимая природа или значение поля вне диапазона.
fn rules_from_bits(bits: u64) -> Option<Rules> {
    // Выше 45 бит ничего быть не должно (в байтах туда попадают нули).
    if bits >> 45 != 0 {
        return None;
    }
    if ((bits >> 31) & 0xF) as u8 != FORMAT_VERSION {
        return None;
    }
    // Запасных бит больше нет: 41 — «Ловушки го», 42–43 — режим мин,
    // 44 — «фазу заканчивает начинающий». Режим мин 3 — недопустимое значение.
    let mine_raw = ((bits >> 42) & 0x3) as u8;
    if mine_raw > 2 {
        return None;
    }
    let nature_raw = ((bits >> 35) & 0x3) as u8;
    if nature_raw > 2 {
        return None;
    }
    // Поля с запасными значениями: 12..15 у длин фаз, 11..15 у максимума
    // автосмены, 35..63 у лимита хода — в коде не встречаются.
    let chess_raw = ((bits >> 8) & 0xF) as u64;
    let checkers_raw = ((bits >> 12) & 0xF) as u64;
    let auto_raw = ((bits >> 16) & 0xF) as u64;
    let mtl_raw = ((bits >> 20) & 0x3F) as u64;
    if chess_raw > 11 || checkers_raw > 11 || auto_raw > 10 || mtl_raw > 34 {
        return None;
    }
    let chess_moves = ((((bits >> 6) & 0x3) | (((bits >> 27) & 1) << 2)) as u8) + 1;
    let checkers_moves = (((bits >> 28) & 0x7) as u8) + 1;
    Some(Rules {
        nature: Nature::from_u8(nature_raw),
        capture_forward_only: (bits >> 37) & 1 != 0,
        no_move_loss: (bits >> 38) & 1 != 0,
        twilight_by_moves: bits & 1 != 0,
        auto_phase: (bits >> 1) & 1 != 0,
        promotion_choice: (bits >> 2) & 1 != 0,
        mandatory_capture: (bits >> 3) & 1 != 0,
        crown_non_pawns: (bits >> 4) & 1 != 0,
        max_chain: (bits >> 5) & 1 != 0,
        king_escape: (bits >> 26) & 1 != 0,
        damka_pawn_queen: (bits >> 39) & 1 != 0,
        hide_switch_hint: (bits >> 40) & 1 != 0,
        go_traps: (bits >> 41) & 1 != 0,
        starter_ends: (bits >> 44) & 1 != 0,
        mine_mode: MineMode::from_u8(mine_raw).unwrap_or(MineMode::All),
        chess_moves,
        checkers_moves,
        chess_len: (chess_raw as f32) * 5.0 + 5.0,
        checkers_len: (checkers_raw as f32) * 5.0 + 5.0,
        auto_max: (auto_raw as f32) * 5.0 + 10.0,
        move_time_limit: (mtl_raw as f32) * 5.0 + 10.0,
    })
}

/// Кодирует правила в строку `XXXX-XXXXX` — всегда 9 символов.
pub fn encode(r: &Rules) -> String {
    let bits = bits_of(r);
    let mut s = String::with_capacity(10);
    for i in 0..9 {
        s.push(ALPHABET[((bits >> (i * 5)) & 0x1F) as usize] as char);
    }
    format!("{}-{}", &s[..4], &s[4..])
}

/// Байты правил для провода — те же 45 бит, что и в коде: 6 байт
/// little-endian, старшие три бита последнего байта — нули.
///
/// По сети правила едут бинарно: канал уже шифруется и аутентифицируется
/// (Noise_XX), поэтому контрольная сумма для обнаружения порчи не нужна.
/// Текстовый код остаётся там, где его читает человек: в логах, в поле
/// «код правил» и в списке «игроки рядом».
pub fn to_bytes(r: &Rules) -> [u8; 6] {
    let bits = bits_of(r);
    let mut out = [0u8; 6];
    for (i, b) in out.iter_mut().enumerate() {
        *b = ((bits >> (i * 8)) & 0xFF) as u8;
    }
    out
}

/// Разбирает байты правил (ровно 6 байт — те же 45 бит). None — чужая версия
/// формата или мусор.
pub fn from_bytes(bytes: &[u8]) -> Option<Rules> {
    if bytes.len() != 6 {
        return None;
    }
    let mut bits: u64 = 0;
    for (i, &b) in bytes.iter().enumerate() {
        bits |= (b as u64) << (i * 8);
    }
    rules_from_bits(bits)
}

/// Нормализует введённый код: верхний регистр, O→0, I→1, L→1,
/// дефисы, плюсы и пробелы удаляются. None — посторонние символы или
/// не 9 значащих символов.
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
    if n == 9 {
        Some(out.to_vec())
    } else {
        None
    }
}

/// Декодирует код в правила. None — неверная длина, посторонний символ,
/// чужая версия формата, ненулевой запас или поле вне диапазона.
///
/// Контрольной суммы нет — опечатка почти всегда даёт чужую версию или
/// значение вне диапазона, и код отвергается, не меняя правила.
pub fn decode(input: &str) -> Option<Rules> {
    let chars = normalize(input)?;
    let mut bits: u64 = 0;
    for (i, &c) in chars.iter().enumerate() {
        let pos = ALPHABET.iter().position(|&a| a == c)?;
        bits |= (pos as u64) << (i * 5);
    }
    rules_from_bits(bits)
}

/// Похож ли введённый текст на код старого формата: 7 символов (до 0.25.0)
/// или 9-символьный код прежней раскладки 0.25.0 (версия формата 4..15 и
/// старое расширение: биты 35–37 = 1, биты 39–44 = 0). Нужно только для
/// подсказки «Обновите версию»: разбор такие коды не принимает.
pub fn is_old_format(input: &str) -> bool {
    let mut chars = Vec::new();
    for ch in input.chars() {
        let up = ch.to_ascii_uppercase();
        let up = match up {
            'O' => '0',
            'I' | 'L' => '1',
            other => other,
        };
        match up {
            '-' | '+' | ' ' => continue,
            '0'..='9' | 'A'..='Z' => chars.push(up as u8),
            _ => return false,
        }
    }
    match chars.len() {
        7 => true,
        9 => {
            let mut bits: u64 = 0;
            for (i, c) in chars.iter().enumerate() {
                let Some(pos) = ALPHABET.iter().position(|a| a == c) else {
                    return false;
                };
                bits |= (pos as u64) << (i * 5);
            }
            let version = ((bits >> 31) & 0xF) as u8;
            let old_ext = ((bits >> 35) & 0x7) == 1 && ((bits >> 39) & 0x3F) == 0;
            version >= 4 && old_ext
        }
        _ => false,
    }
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

    /// Код всегда 9 символов `XXXX-XXXXX` — и с чипом, и без.
    #[test]
    fn code_roundtrip_defaults() {
        let r = default_rules();
        assert!(r.damka_pawn_queen, "по умолчанию чип включён");
        let code = encode(&r);
        assert_eq!(code.len(), 10, "код XXXX-XXXXX");
        assert_eq!(code.chars().filter(|c| *c != '-').count(), 9);
        let back = decode(&code).expect("код по умолчанию декодируется");
        assert_eq!(back, r);
        assert!(back.damka_pawn_queen);
    }

    /// Чип — обычный бит 39: включён и выключен — код всё равно 9 символов.
    #[test]
    fn chip_is_a_normal_bit() {
        let mut r = default_rules();
        r.damka_pawn_queen = false;
        let off = encode(&r);
        assert_eq!(off.len(), 10, "без чипа код тоже 9 символов");
        let back = decode(&off).expect("читается");
        assert!(!back.damka_pawn_queen, "бит чипа снят");
        assert_eq!(back, r);

        r.damka_pawn_queen = true;
        let on = encode(&r);
        assert_ne!(on, off, "код с чипом отличается");
        assert!(decode(&on).unwrap().damka_pawn_queen);
    }

    /// Все правила и их сочетания переживают код бит в бит.
    #[test]
    fn all_rules_roundtrip() {
        for nature in [Nature::Hybrid, Nature::Chess, Nature::Checkers] {
            for forward in [false, true] {
                for no_move in [false, true] {
                    for chip in [false, true] {
                        for hide in [false, true] {
                            for go in [false, true] {
                                for mm in [MineMode::All, MineMode::AntiDamka, MineMode::Detain] {
                                    let mut r = default_rules();
                                    r.nature = nature;
                                    r.capture_forward_only = forward;
                                    r.no_move_loss = no_move;
                                    r.damka_pawn_queen = chip;
                                    r.hide_switch_hint = hide;
                                    r.go_traps = go;
                                    r.mine_mode = mm;
                                    let back = decode(&encode(&r)).expect("код правил");
                                    assert_eq!(
                                        back, r,
                                        "природа {nature:?}, вперёд {forward}, нет хода {no_move}, чип {chip}, подсказка {hide}, ловушки {go}, мина {mm:?}"
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn all_checkers_flags_roundtrip() {
        let flags: [(&str, fn(&mut Rules)); 10] = [
            ("twilight_by_moves", |r| r.twilight_by_moves = !r.twilight_by_moves),
            ("auto_phase", |r| r.auto_phase = !r.auto_phase),
            ("promotion_choice", |r| r.promotion_choice = !r.promotion_choice),
            ("mandatory_capture", |r| r.mandatory_capture = !r.mandatory_capture),
            ("crown_non_pawns", |r| r.crown_non_pawns = !r.crown_non_pawns),
            ("max_chain", |r| r.max_chain = !r.max_chain),
            ("king_escape", |r| r.king_escape = !r.king_escape),
            ("damka_pawn_queen", |r| r.damka_pawn_queen = !r.damka_pawn_queen),
            ("hide_switch_hint", |r| r.hide_switch_hint = !r.hide_switch_hint),
            ("go_traps", |r| r.go_traps = !r.go_traps),
        ];
        for (name, flip) in flags {
            let mut r = default_rules();
            flip(&mut r);
            let back = decode(&encode(&r)).expect("код правил");
            assert_eq!(back, r, "флаг {name}");
        }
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

    /// Длительности фаз, максимум автосмены и лимит хода — во всех
    /// допустимых значениях с шагом 5 с.
    #[test]
    fn code_carries_time_fields() {
        let mut r = default_rules();
        for step in 0..=11u32 {
            r.chess_len = 5.0 + step as f32 * 5.0;
            r.checkers_len = 60.0 - step as f32 * 5.0;
            let back = decode(&encode(&r)).unwrap();
            assert_eq!((back.chess_len, back.checkers_len), (r.chess_len, r.checkers_len));
        }
        for step in 0..=10u32 {
            r.auto_max = 10.0 + step as f32 * 5.0;
            let back = decode(&encode(&r)).unwrap();
            assert_eq!(back.auto_max, r.auto_max);
        }
        for step in 0..=34u32 {
            r.move_time_limit = 10.0 + step as f32 * 5.0;
            let back = decode(&encode(&r)).unwrap();
            assert_eq!(back.move_time_limit, r.move_time_limit);
        }
    }

    /// «Подсказка до смены» — свой бит расширения, а не запасное значение:
    /// не зависит от режима смены фаз и от природы.
    #[test]
    fn hide_switch_hint_rides_in_extension() {
        for (by_moves, auto) in [(true, false), (false, true), (false, false), (true, true)] {
            for nature in [Nature::Hybrid, Nature::Chess, Nature::Checkers] {
                let mut r = default_rules();
                r.twilight_by_moves = by_moves;
                r.auto_phase = auto;
                r.nature = nature;
                r.hide_switch_hint = true;
                let full = decode(&encode(&r)).expect("код правил");
                assert!(full.hide_switch_hint, "флаг скрытия потерян");
                let mut off = r;
                off.hide_switch_hint = false;
                let plain = decode(&encode(&off)).expect("код правил");
                assert!(!plain.hide_switch_hint, "флаг появился сам");
            }
        }
    }

    #[test]
    fn code_roundtrip_all_variants() {
        let variants = [
            Rules {
                nature: Nature::Hybrid,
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
                go_traps: false,
                starter_ends: false,
                mine_mode: MineMode::All,
            },
            Rules {
                nature: Nature::Hybrid,
                capture_forward_only: true,
                no_move_loss: false,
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
                damka_pawn_queen: false,
                chess_moves: 1,
                checkers_moves: 8,
                hide_switch_hint: true,
                go_traps: false,
                starter_ends: true,
                mine_mode: MineMode::All,
            },
            Rules {
                nature: Nature::Checkers,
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
                chess_moves: 8,
                checkers_moves: 3,
                hide_switch_hint: false,
                go_traps: false,
                starter_ends: false,
                mine_mode: MineMode::All,
            },
            Rules {
                nature: Nature::Chess,
                capture_forward_only: false,
                no_move_loss: true,
                twilight_by_moves: false,
                auto_phase: false,
                chess_len: 20.0,
                checkers_len: 10.0,
                auto_max: 15.0,
                move_time_limit: 60.0,
                promotion_choice: true,
                mandatory_capture: true,
                crown_non_pawns: true,
                max_chain: false,
                king_escape: true,
                damka_pawn_queen: false,
                chess_moves: 4,
                checkers_moves: 4,
                hide_switch_hint: false,
                go_traps: false,
                starter_ends: false,
                mine_mode: MineMode::All,
            },
        ];
        for r in variants {
            let code = encode(&r);
            let back = decode(&code).expect("декодируется");
            assert_eq!(back, r, "код {code}");
        }
    }

    /// Собирает 45-битное слово из кода и обратно — для проверки отказов.
    fn bits_of_code(code: &str) -> u64 {
        let plain: Vec<char> = code.chars().filter(|c| *c != '-').collect();
        let mut bits: u64 = 0;
        for (i, &c) in plain.iter().enumerate() {
            let pos = ALPHABET.iter().position(|&a| a == c as u8).unwrap() as u64;
            bits |= pos << (i * 5);
        }
        bits
    }

    fn code_of_bits(bits: u64) -> String {
        let mut s = String::new();
        for i in 0..9 {
            s.push(ALPHABET[((bits >> (i * 5)) & 0x1F) as usize] as char);
        }
        s
    }

    /// Старые коды узнаются и получают подсказку «Обновите версию»:
    /// 7 символов (до 0.25.0) и 9-символьный код прежней сборки 0.25.0.
    #[test]
    fn old_formats_are_recognised() {
        // 7-символьный код старого формата.
        assert!(is_old_format("S3HW-5RT"), "старый 7-символьный");
        assert!(is_old_format("s3hw-5rt"), "регистр не важен");
        // 9-символьный код предыдущей сборки 0.25.0 (из прошлого релиза):
        // версия формата 10, расширение старого вида.
        assert!(is_old_format("YTE3-AYM90"), "код прежней раскладки");
        assert!(decode("YTE3-AYM90").is_none(), "и он больше не декодируется");
        // Нынешний код — не старый.
        let now = encode(&default_rules());
        assert!(!is_old_format(&now), "нынешний код не старый: {now}");
        // 8 символов — это ID игрока, не код правил.
        assert!(!is_old_format("ABCD-1234"), "ID игрока — не старый код");
        assert!(!is_old_format(""), "пусто");
    }

    /// Старый 7-символьный код — просто неверный код: другой длины,
    /// и никакой «старой раскладки» больше нет.
    #[test]
    fn old_seven_char_codes_are_rejected() {
        let nine = encode(&default_rules());
        let plain: String = nine.chars().filter(|c| *c != '-').collect();
        assert!(decode(&plain[..7]).is_none(), "7 значимых символов");
        assert!(decode(&plain[..8]).is_none(), "8 значимых символов");
        assert!(decode(&plain[..6]).is_none(), "6 значимых символов");
        assert!(decode(&format!("{plain}0")).is_none(), "10 значимых символов");
        assert!(decode(&format!("{plain}#")).is_none(), "посторонний символ");
        // Классический пример старого формата.
        assert!(decode("S3HW-5RT").is_none(), "старый 7-символьный код");
    }

    /// Версия формата (биты 31–34) — наша; иначе код не принимается.
    #[test]
    fn code_rejects_foreign_version() {
        let bits = bits_of_code(&encode(&default_rules()));
        assert_eq!((bits >> 31) & 0xF, FORMAT_VERSION as u64);
        // Версия 2 и 0 — чужие.
        assert!(decode(&code_of_bits((bits & !(0xF << 31)) | (2 << 31))).is_none(), "версия 2");
        assert!(decode(&code_of_bits(bits & !(1 << 31))).is_none(), "версия 0");
    }

    /// Запас расширения (бит 44), значение режима мин 3 и запасное значение
    /// природы (3) не принимаются — код с будущими правилами не должен
    /// читаться как наш.
    #[test]
    fn code_rejects_reserved_and_bad_nature() {
        let bits = bits_of_code(&encode(&default_rules()));
        // Запасных бит больше нет: 41 — «Ловушки го», 42–43 — режим мин, 44 — «фазу заканчивает начинающий».
        assert!(decode(&code_of_bits(bits | (3 << 42))).is_none(), "режим мин 3");
        let go = decode(&code_of_bits(bits | (1 << 41))).expect("бит 41 — ловушки го");
        assert!(go.go_traps, "бит 41 включает ловушки го");
        let mm = decode(&code_of_bits(bits | (2 << 42))).expect("режим мин 2");
        assert_eq!(mm.mine_mode, MineMode::Detain, "биты 42–43 — режим мин");
        let st = decode(&code_of_bits(bits | (1 << 44))).expect("бит 44 — нечётный порог фаз");
        assert!(st.starter_ends, "бит 44 включает правило «фазу заканчивает начинающий»");
        assert!(decode(&code_of_bits(bits | (3 << 35))).is_none(), "природа 3");
    }

    /// «Ловушки» — обычный бит 41 из запаса: длина кода та же (9 символов),
    /// выключенный флаг не меняет старые коды, а классическим режимам он не
    /// достаётся (только сумерки).
    #[test]
    fn go_traps_rides_in_reserve_bit() {
        let mut r = default_rules();
        assert!(!r.go_traps, "по умолчанию ловушки выключены");
        let off = encode(&r);
        r.go_traps = true;
        let on = encode(&r);
        assert_eq!(on.len(), 10, "код всё тот же — 9 символов");
        assert_eq!(on.chars().filter(|c| *c != '-').count(), 9);
        assert_ne!(on, off, "код с ловушками отличается");
        let back = decode(&on).expect("читается");
        assert!(back.go_traps, "флаг ловушек пережил код");
        assert_eq!(back, r);
        assert!(!decode(&off).unwrap().go_traps, "старый код — без ловушек");

        for nature in [Nature::Chess, Nature::Checkers] {
            let mut g = Game::new(20.0);
            g.nature = nature;
            g.go_traps = true;
            let rules = Rules::from_game(&g);
            assert!(!rules.go_traps, "ловушки — только сумерки");
            let mut o = Game::new(20.0);
            rules.apply(&mut o);
            assert!(!o.go_traps, "и не применяются в классике");
        }
    }

    /// Поля с запасными значениями (12..15 у длин, 11..15 у максимума,
    /// 35..63 у лимита хода) отвергаются: запасных значений больше нет.
    #[test]
    fn code_rejects_spare_field_values() {
        let bits = bits_of_code(&encode(&default_rules()));
        let with = |shift: u32, width: u32, value: u64| -> u64 {
            let mask = ((1u64 << width) - 1) << shift;
            (bits & !mask) | (value << shift)
        };
        for raw in 12..=15u64 {
            assert!(decode(&code_of_bits(with(8, 4, raw))).is_none(), "chess_len {raw}");
            assert!(decode(&code_of_bits(with(12, 4, raw))).is_none(), "checkers_len {raw}");
        }
        for raw in 11..=15u64 {
            assert!(decode(&code_of_bits(with(16, 4, raw))).is_none(), "auto_max {raw}");
        }
        for raw in 35..=63u64 {
            assert!(decode(&code_of_bits(with(20, 6, raw))).is_none(), "move_time {raw}");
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

    /// Байты правил — те же 45 бит: 6 байт, разбираются обратно; старые
    /// 5-байтные и 7-байтные формы не принимаются.
    #[test]
    fn bytes_roundtrip() {
        let r = default_rules();
        let bytes = to_bytes(&r);
        assert_eq!(bytes.len(), 6);
        assert_eq!(from_bytes(&bytes), Some(r), "байты → правила");
        assert_eq!(
            from_bytes(&bytes),
            decode(&encode(&r)),
            "байты и текстовый код — одно и то же"
        );
        assert!(from_bytes(&bytes[..5]).is_none(), "5 байт (старый формат)");
        assert!(from_bytes(&[0u8; 7]).is_none(), "7 байт");
        // Испорченная версия формата — отказ.
        let mut bad = bytes;
        bad[3] &= 0x7F; // бит 31 — младший бит версии
        assert!(from_bytes(&bad).is_none(), "чужая версия формата");
    }

    #[test]
    fn code_apply_matches_game() {
        let mut g = Game::new(20.0);
        g.checkers_len = 10.0;
        g.hide_switch_hint = true;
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
        other.hide_switch_hint = false;
        let back = decode(&code).unwrap();
        back.apply(&mut other);
        assert_eq!(Rules::from_game(&other), r, "после применения код совпадает");
        assert!(other.hide_switch_hint, "подсказка до смены применилась");
    }

    /// В классических режимах чип и подсказка не действуют — в правила
    /// партии они не попадают (и код у них без этих битов).
    #[test]
    fn classic_modes_clear_twilight_only_flags() {
        for nature in [Nature::Chess, Nature::Checkers] {
            let mut g = Game::new(20.0);
            g.nature = nature;
            g.damka_pawn_queen = true;
            g.hide_switch_hint = true;
            g.go_traps = true;
            let r = Rules::from_game(&g);
            assert!(!r.damka_pawn_queen, "чип — только сумерки");
            assert!(!r.hide_switch_hint, "подсказка — только сумерки");
            assert!(!r.go_traps, "ловушки — только сумерки");
            let back = decode(&encode(&r)).unwrap();
            let mut o = Game::new(20.0);
            back.apply(&mut o);
            assert!(!o.damka_pawn_queen);
            assert!(!o.hide_switch_hint);
            assert!(!o.go_traps);
        }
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

    /// «Фазу заканчивает начинающий» — бит 42 из запаса: код тот же (9
    /// символов), старые коды читаются как раньше (флаг выключен), а
    /// классическим режимам правило не достаётся.
    #[test]
    fn starter_ends_rides_in_bit_42() {
        let mut r = default_rules();
        assert!(r.starter_ends, "по умолчанию правило включено");
        let on = encode(&r);
        r.starter_ends = false;
        let off = encode(&r);
        assert_eq!(on.len(), 10, "код всё тот же — 9 символов");
        assert_ne!(on, off, "код без правила отличается");
        let back = decode(&on).expect("читается");
        assert!(back.starter_ends, "флаг пережил код");
        let back_off = decode(&off).expect("читается");
        assert!(!back_off.starter_ends, "старый код — без правила");
        assert_eq!(back_off, r);

        for nature in [Nature::Chess, Nature::Checkers] {
            let mut g = Game::new(20.0);
            g.nature = nature;
            g.starter_ends = true;
            let rr = Rules::from_game(&g);
            assert!(!rr.starter_ends, "в классике правила нет: {nature:?}");
            rr.apply(&mut g);
            assert!(!g.starter_ends, "и в игре не остаётся: {nature:?}");
        }
        let mut g = Game::new(20.0);
        g.starter_ends = true;
        let rr = Rules::from_game(&g);
        assert!(rr.starter_ends, "в сумерках правило в коде");
        let mut g2 = Game::new(20.0);
        rr.apply(&mut g2);
        assert!(g2.starter_ends, "и применяется");
    }

}
