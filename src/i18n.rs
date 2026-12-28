//! Локализация интерфейса.
//!
//! Переводы лежат в папке `lang` рядом с игрой:
//! `lang/ru.po`, `lang/en.po`, `lang/es.po`, `lang/de.po`, `lang/fr.po`,
//! `lang/tr.po` (или скомпилированные `.mo`). Формат — обычный gettext:
//! `msgid` — русская строка, `msgstr` — перевод. Русский каталог можно не
//! заполнять: он показывает исходные строки.
//!
//! Выбранный язык запоминается в `lang/current.txt`.
//!
//! Ключевое правило: **msgid — это русский текст**, он же запасной вариант.
//! Если перевода нет, показывается msgid, поэтому интерфейс никогда не
//! остаётся с пустыми кнопками. Проверить полноту каталогов можно
//! `tools/check_i18n.py`.
//!
//! Журнал партии локализуется отдельно (`log`, `logf`): он всегда английский,
//! кроме русской локализации. Так лог читается разработчиком и не зависит
//! от языка интерфейса, а русский игрок всё равно видит родной текст.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Mutex, OnceLock};

/// Поддерживаемые языки.
///
/// `ALL` задаёт порядок кнопок в настройках; `code` — имя файла каталога,
/// `label` — подпись на кнопке. Значение `as u8` используется как ключ кэша,
/// поэтому порядок вариантов менять нельзя без сброса кэша.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lang {
    Ru,
    En,
    Es,
    De,
    Fr,
    Tr,
}

impl Lang {
    /// Все языки в порядке показа: русский первым как исходный.
    pub const ALL: [Lang; 6] = [
        Lang::Ru,
        Lang::En,
        Lang::Es,
        Lang::De,
        Lang::Fr,
        Lang::Tr,
    ];

    /// Код языка — он же имя файла каталога: `en.po`, `en.mo`.
    pub fn code(self) -> &'static str {
        match self {
            Lang::Ru => "ru",
            Lang::En => "en",
            Lang::Es => "es",
            Lang::De => "de",
            Lang::Fr => "fr",
            Lang::Tr => "tr",
        }
    }

    /// Короткая подпись для кнопки в настройках.
    pub fn label(self) -> &'static str {
        match self {
            Lang::Ru => "RU",
            Lang::En => "EN",
            Lang::Es => "ES",
            Lang::De => "DE",
            Lang::Fr => "FR",
            Lang::Tr => "TR",
        }
    }

    /// Разбирает код из `current.txt`. Регистр и пробелы не важны,
    /// незнакомый код означает «не переключаться» (остаётся русский).
    pub fn from_code(code: &str) -> Option<Lang> {
        match code.trim().to_ascii_lowercase().as_str() {
            "ru" => Some(Lang::Ru),
            "en" => Some(Lang::En),
            "es" => Some(Lang::Es),
            "de" => Some(Lang::De),
            "fr" => Some(Lang::Fr),
            "tr" => Some(Lang::Tr),
            _ => None,
        }
    }
}

/// Текущий язык в виде байта: 0 — русский, дальше по порядку `Lang`.
static LANG: AtomicU8 = AtomicU8::new(0);
/// Каталог текущего языка: `msgid` → перевод.
static CATALOG: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();
/// Английский каталог для журнала; грузится один раз и не зависит от
/// выбранного языка интерфейса.
static EN_CATALOG: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();
/// Кэш уже переведённых строк: `tr` возвращает `&'static str`, поэтому
/// строка один раз утекает и дальше отдаётся по ссылке.
static CACHE: OnceLock<Mutex<HashMap<(u8, &'static str), &'static str>>> = OnceLock::new();

/// Каталог текущего языка (пустой для русского).
fn catalog() -> &'static Mutex<HashMap<String, String>> {
    CATALOG.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Английский каталог: журнал партии всегда пишется по-английски,
/// кроме русской локализации, где он остаётся русским.
fn en_catalog() -> &'static Mutex<HashMap<String, String>> {
    EN_CATALOG.get_or_init(|| Mutex::new(load_catalog(Lang::En)))
}

/// Кэш переводов: ключ — (язык, msgid), значение — утёкшая строка.
///
/// Утечка здесь намеренная и ограниченная: `tr` обязан вернуть `&'static str`,
/// а каталог знает лишь `String`. На каждую пару «язык + строка» утекает
/// одна копия, всего таких пар — несколько сотен, то есть десятки килобайт
/// на весь срок работы. Зато в кадре перевода не происходит вовсе.
fn cache() -> &'static Mutex<HashMap<(u8, &'static str), &'static str>> {
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Папка с переводами: рядом с исполняемым файлом, иначе текущая.
///
/// Проверяется именно существование каталога: если рядом с exe папки `lang`
/// нет (запуск из исходников), берётся `lang` из рабочего каталога.
pub fn lang_dir() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let p = dir.join("lang");
            if p.is_dir() {
                return p;
            }
        }
    }
    PathBuf::from("lang")
}

/// Текущий язык.
///
/// Язык хранится числом, а не строкой: чтение атомарное и не требует
/// блокировки в каждом кадре, а переводы и так кэшируются.
pub fn current() -> Lang {
    match LANG.load(Ordering::Relaxed) {
        1 => Lang::En,
        2 => Lang::Es,
        3 => Lang::De,
        4 => Lang::Fr,
        5 => Lang::Tr,
        _ => Lang::Ru,
    }
}

/// Загружает язык из `lang/current.txt` (по умолчанию русский).
///
/// Вызывается при старте до отрисовки. Битый или отсутствующий файл не
/// ошибка: игра просто остаётся на русском.
pub fn init() {
    // Порядок выбора: сохранённый выбор игрока → язык системы → русский.
    // Так на английской Windows игра сразу открывается по-английски, но
    // явный выбор в настройках всегда главнее.
    let saved = saved_lang_code();
    // В браузере язык браузера, который игра не поддерживает, — английский
    // (дальше его может уточнить страна IP); на десктопе — русский, как раньше.
    #[cfg(target_arch = "wasm32")]
    let fallback = Lang::En;
    #[cfg(not(target_arch = "wasm32"))]
    let fallback = Lang::Ru;
    let had_saved = saved.as_deref().and_then(Lang::from_code).is_some();
    let lang = saved
        .as_deref()
        .and_then(Lang::from_code)
        .or_else(system_lang)
        .unwrap_or(fallback);
    // В браузере язык по умолчанию (браузера) не записываем как выбор игрока:
    // иначе страна IP уже не смогла бы его уточнить (start_geo_language).
    #[cfg(target_arch = "wasm32")]
    {
        if had_saved {
            set_lang(lang);
        } else {
            set_lang_session(lang);
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        set_lang(lang);
    }
}

/// Ключ языка в localStorage браузера.
const WEB_LANG_KEY: &str = "shatmat.lang";

/// Сохранённый код языка: desktop — `lang/current.txt`, wasm — localStorage.
pub fn saved_lang_code() -> Option<String> {
    #[cfg(target_arch = "wasm32")]
    {
        // Сначала cookie (основное хранилище выбора), потом localStorage —
        // для тех, у кого выбор сохранился ещё старыми версиями.
        if let Some(code) = cookie_get(WEB_LANG_KEY) {
            if Lang::from_code(&code).is_some() {
                return Some(code);
            }
        }
        let ls = web_sys::window()?.local_storage().ok()??;
        ls.get_item(WEB_LANG_KEY).ok()?
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::fs::read_to_string(lang_dir().join("current.txt")).ok()
    }
}

/// Основной язык интерфейса системы, если игра его поддерживает.
///
/// На Windows это `GetUserDefaultUILanguage` (без лишних зависимостей,
/// напрямую из kernel32). На остальных платформах — переменная `LANG`,
/// чтобы будущие сборки под Linux/Android вели себя так же.
#[cfg(target_os = "windows")]
pub fn system_lang() -> Option<Lang> {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetUserDefaultUILanguage() -> u16;
    }
    let primary = unsafe { GetUserDefaultUILanguage() } & 0x3ff;
    match primary {
        0x19 => Some(Lang::Ru),
        0x09 => Some(Lang::En),
        0x0a => Some(Lang::Es),
        0x07 => Some(Lang::De),
        0x0c => Some(Lang::Fr),
        0x1f => Some(Lang::Tr),
        _ => None,
    }
}

#[cfg(target_arch = "wasm32")]
pub fn system_lang() -> Option<Lang> {
    // Язык браузера: navigator.language, первые два символа.
    let lang = web_sys::window()?.navigator().language()?;
    let code = lang.get(0..2)?;
    Lang::from_code(code)
}

#[cfg(not(any(target_os = "windows", target_arch = "wasm32")))]
pub fn system_lang() -> Option<Lang> {
    let value = std::env::var("LANG").ok()?;
    let code = value.get(0..2)?;
    Lang::from_code(code)
}

/// Переключает язык только на этот запуск, не записывая `current.txt`.
///
/// Нужно для `--lang en` в автоматических скриншотах и тестах: после такого
/// запуска выбор игрока в настройках не меняется.
pub fn set_lang_session(lang: Lang) {
    LANG.store(lang as u8, Ordering::Relaxed);
    let map = load_catalog(lang);
    *catalog().lock().unwrap() = map;
}

/// Переключает язык и перезагружает каталог.
///
/// Порядок важен: сначала выставляется язык, потом каталог, потому что
/// каталог зависит от языка. Кэш не чистится: его ключ содержит язык,
/// поэтому старые переводы не мешают новым. Выбор сохраняется в
/// `current.txt`, чтобы пережить перезапуск.
pub fn set_lang(lang: Lang) {
    LANG.store(lang as u8, Ordering::Relaxed);
    let map = load_catalog(lang);
    *catalog().lock().unwrap() = map;
    #[cfg(target_arch = "wasm32")]
    {
        // Выбор языка — в cookie (живёт год, переживает перезагрузку и
        // переходы по сайту); localStorage дублируем для старых версий.
        cookie_set(WEB_LANG_KEY, lang.code());
        if let Some(ls) = web_sys::window().and_then(|w| w.local_storage().ok()).flatten() {
            let _ = ls.set_item(WEB_LANG_KEY, lang.code());
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = std::fs::create_dir_all(lang_dir());
        let _ = std::fs::write(lang_dir().join("current.txt"), lang.code());
    }
}

// ---------------------------------------------------------------------------
// Cookie в браузере (язык и настройки)
// ---------------------------------------------------------------------------

/// Прочитать cookie по имени (wasm). Значение декодируется из percent-encoding.
#[cfg(target_arch = "wasm32")]
pub fn cookie_get(name: &str) -> Option<String> {
    use wasm_bindgen::JsCast as _;
    let doc = web_sys::window()?.document()?;
    let html: web_sys::HtmlDocument = doc.dyn_into().ok()?;
    let raw = html.cookie().ok()?;
    for part in raw.split(';') {
        let part = part.trim();
        let Some((k, v)) = part.split_once('=') else {
            continue;
        };
        if k == name {
            let decoded = js_sys::decode_uri_component(v)
                .ok()
                .and_then(|s| s.as_string())
                .unwrap_or_else(|| v.to_string());
            return Some(decoded);
        }
    }
    None
}

/// Записать cookie на год (wasm). Значение кодируется percent-encoding.
#[cfg(target_arch = "wasm32")]
pub fn cookie_set(name: &str, value: &str) {
    use wasm_bindgen::JsCast as _;
    if let Some(doc) = web_sys::window().and_then(|w| w.document()) {
        if let Ok(html) = doc.dyn_into::<web_sys::HtmlDocument>() {
            let enc = js_sys::encode_uri_component(value)
                .as_string()
                .unwrap_or_else(|| value.to_string());
            let _ = html.set_cookie(&format!(
                "{name}={enc}; max-age=31536000; path=/; SameSite=Lax"
            ));
        }
    }
}


/// Перевод строки-идентификатора. Для русского возвращает исходную строку.
///
/// Возвращает `&'static str`, поэтому результат можно рисовать в кадре без
/// аллокаций: строка либо уже лежит в кэше, либо один раз утекает в него.
/// При отсутствии перевода отдаётся сам msgid — русский текст, а не пустота.
pub fn tr(msgid: &'static str) -> &'static str {
    let lang = current();
    if lang == Lang::Ru {
        return msgid;
    }
    let key = (lang as u8, msgid);
    if let Some(v) = cache().lock().unwrap().get(&key).copied() {
        return v;
    }
    let translated = catalog().lock().unwrap().get(msgid).cloned();
    match translated {
        Some(t) => {
            let leaked: &'static str = Box::leak(t.into_boxed_str());
            cache().lock().unwrap().insert(key, leaked);
            leaked
        }
        None => msgid,
    }
}

/// Перевод уже собранной строки (для текста, нарисованного на канвасе).
///
/// Нужен там, где строка формируется во время выполнения: например, причина
/// окончания партии хранится в `Game` готовым текстом. В отличие от `tr`
/// возвращает `String` и не кэшируется — вызов не в горячем пути кадра.
pub fn tr_owned(s: String) -> String {
    if current() == Lang::Ru {
        return s;
    }
    if let Some(t) = catalog().lock().unwrap().get(&s) {
        return t.clone();
    }
    s
}

/// Перевод уже собранной строки для журнала: ru для русской локализации,
/// en для остальных.
///
/// Отдельная функция от `tr_owned`, потому что источник другой: журнал
/// берёт английский каталог, а не каталог интерфейса.
pub fn log_owned(s: String) -> String {
    if log_lang() == Lang::Ru {
        return s;
    }
    if let Some(t) = en_catalog().lock().unwrap().get(&s) {
        return t.clone();
    }
    s
}

/// Перевод с подстановкой именованных частей: `{name}`.
///
/// Подстановка — обычная замена подстроки, без форматирования: значения
/// приходят уже готовыми строками. Порядок аргументов не важен, повторное
/// вхождение одного и того же `{name}` заменяется во всех местах.
pub fn trf(msgid: &'static str, args: &[(&str, &str)]) -> String {
    let mut s = tr(msgid).to_string();
    for (k, v) in args {
        s = s.replace(&format!("{{{k}}}"), v);
    }
    s
}

/// Язык журнала партии: русский для русской локализации, английский для всех
/// остальных. Так логи остаются читаемыми для разработчика и не смешиваются
/// с языком интерфейса.
///
/// Правило действует и для дат, и для названий фигур: журнал — это артефакт
/// для разбора, а не элемент интерфейса.
pub fn log_lang() -> Lang {
    if current() == Lang::Ru {
        Lang::Ru
    } else {
        Lang::En
    }
}

/// Перевод строки журнала по правилу: ru для русской локализации, en для всех
/// остальных. Для русского возвращает исходную строку.
///
/// Кэш общий с `tr`, но ключ содержит `Lang::En`, поэтому английские строки
/// журнала не конфликтуют с переводами интерфейса того же текста.
pub fn log(msgid: &'static str) -> &'static str {
    if log_lang() == Lang::Ru {
        return msgid;
    }
    let key = (Lang::En as u8, msgid);
    if let Some(v) = cache().lock().unwrap().get(&key).copied() {
        return v;
    }
    let translated = en_catalog().lock().unwrap().get(msgid).cloned();
    match translated {
        Some(t) => {
            let leaked: &'static str = Box::leak(t.into_boxed_str());
            cache().lock().unwrap().insert(key, leaked);
            leaked
        }
        None => msgid,
    }
}

/// Перевод строки журнала с подстановкой именованных частей: `{name}`.
///
/// Строки журнала содержат `\n` прямо в msgid: перевод ищется вместе с ним,
/// поэтому в каталоге ключ обязан включать перевод строки. Иначе поиск не
/// найдёт запись и в журнал попадёт русский текст.
pub fn logf(msgid: &'static str, args: &[(&str, &str)]) -> String {
    let mut s = log(msgid).to_string();
    for (k, v) in args {
        s = s.replace(&format!("{{{k}}}"), v);
    }
    s
}

// ---------------------------------------------------------------------------
// Каталоги
// ---------------------------------------------------------------------------

/// Загружает каталог языка: сначала `.po`, затем `.mo`.
///
/// `.po` в приоритете: его можно править без компиляции, и он же лежит
/// в репозитории. `.mo` — запасной вариант для сборок, где удобнее
/// скомпилированный каталог. Русскому каталог не нужен вовсе: msgid уже
/// русские, и пустая карта экономит память.
fn load_catalog(lang: Lang) -> HashMap<String, String> {
    if lang == Lang::Ru {
        return HashMap::new();
    }
    // В браузере файловой системы нет — переводы зашиты в wasm-сборку.
    #[cfg(target_arch = "wasm32")]
    {
        let text: &'static str = match lang {
            Lang::En => include_str!("../lang/en.po"),
            Lang::Es => include_str!("../lang/es.po"),
            Lang::De => include_str!("../lang/de.po"),
            Lang::Fr => include_str!("../lang/fr.po"),
            Lang::Tr => include_str!("../lang/tr.po"),
            _ => "",
        };
        parse_po(text)
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let dir = lang_dir();
        let po = dir.join(format!("{}.po", lang.code()));
        let mo = dir.join(format!("{}.mo", lang.code()));
        if po.is_file() {
            if let Ok(text) = std::fs::read_to_string(&po) {
                return parse_po(&text);
            }
        }
        if mo.is_file() {
            if let Ok(bytes) = std::fs::read(&mo) {
                return parse_mo(&bytes);
            }
        }
        HashMap::new()
    }
}

/// Раскрывает escape-последовательности из `.po`: `\n`, `\t`, `\r`, `\"`, `\\`.
///
/// Незнакомую последовательность оставляет как есть (обратная косая плюс
/// символ): лучше показать лишний слеш, чем потерять данные. Это важно для
/// строк с `\n` в конце: именно по ним ищутся ключи журнала.
fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('"') => out.push('"'),
            Some('\\') => out.push('\\'),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}

/// Разбирает .po-файл gettext.
///
/// Это конечный автомат по строкам: `msgid` открывает запись, `msgstr`
/// задаёт перевод, строки в кавычках без префикса — продолжение предыдущего
/// поля (так в gettext записывают многострочные тексты). Пустая строка
/// завершает запись и кладёт её в карту.
///
/// Особенности: комментарии пропускаются, а флаг `#, fuzzy` помечает
/// следующую запись как неготовую — она не попадает в карту, и в интерфейсе
/// остаётся русский текст. Записи с пустым `msgstr` тоже пропускаются:
/// пустой перевод хуже исходной строки.
pub fn parse_po(text: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let mut msgid: Option<String> = None;
    let mut msgstr: Option<String> = None;
    let mut last: Option<bool> = None; // true — msgid, false — msgstr
    let mut skip = false;
    // Флаг fuzzy относится к следующей записи, а не к текущей.
    let mut pending_skip = false;

    fn flush(
        map: &mut HashMap<String, String>,
        msgid: &mut Option<String>,
        msgstr: &mut Option<String>,
        skip: &mut bool,
    ) {
        if let (Some(id), Some(st)) = (msgid.take(), msgstr.take()) {
            if !*skip && !id.is_empty() && !st.is_empty() {
                map.insert(id, st);
            }
        }
        *msgid = None;
        *msgstr = None;
        *skip = false;
    }

    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() {
            flush(&mut map, &mut msgid, &mut msgstr, &mut skip);
            last = None;
            continue;
        }
        if line.starts_with('#') {
            // Флаг fuzzy означает, что перевод ещё не готов.
            if line.contains("fuzzy") {
                pending_skip = true;
            }
            continue;
        }
        if let Some(rest) = line.strip_prefix("msgid ") {
            flush(&mut map, &mut msgid, &mut msgstr, &mut skip);
            skip = pending_skip;
            pending_skip = false;
            msgid = Some(unescape(rest.trim_matches('"')));
            last = Some(true);
        } else if let Some(rest) = line.strip_prefix("msgstr ") {
            msgstr = Some(unescape(rest.trim_matches('"')));
            last = Some(false);
        } else if line.starts_with('"') {
            let part = unescape(line.trim_matches('"'));
            match last {
                Some(true) => {
                    if let Some(v) = msgid.as_mut() {
                        v.push_str(&part);
                    }
                }
                Some(false) => {
                    if let Some(v) = msgstr.as_mut() {
                        v.push_str(&part);
                    }
                }
                None => {}
            }
        }
    }
    flush(&mut map, &mut msgid, &mut msgstr, &mut skip);
    map
}

/// Разбирает скомпилированный .mo-файл gettext.
///
/// Формат бинарный и little-endian: заголовок 28 байт с магией `0x950412de`,
/// числом строк и смещениями двух таблиц — оригиналов и переводов. Каждая
/// запись таблицы — пара `(длина, смещение)`. Любая нехватка байтов означает
/// битый файл, и тогда возвращается то, что успели прочитать; в худшем
/// случае карта пустая и интерфейс откатывается к русскому.
pub fn parse_mo(bytes: &[u8]) -> HashMap<String, String> {
    let mut map = HashMap::new();
    if bytes.len() < 28 {
        return map;
    }
    let u32_at = |off: usize| -> Option<u32> {
        let b = bytes.get(off..off + 4)?;
        Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    };
    let magic = u32_at(0).unwrap_or(0);
    if magic != 0x9504_12de {
        return map;
    }
    let count = u32_at(8).unwrap_or(0) as usize;
    let orig_off = u32_at(12).unwrap_or(0) as usize;
    let trans_off = u32_at(16).unwrap_or(0) as usize;
    let read_str = |table: usize, i: usize| -> Option<String> {
        let len = u32_at(table + i * 8)? as usize;
        let off = u32_at(table + i * 8 + 4)? as usize;
        let slice = bytes.get(off..off + len)?;
        Some(String::from_utf8_lossy(slice).into_owned())
    };
    for i in 0..count {
        if let (Some(id), Some(st)) = (read_str(orig_off, i), read_str(trans_off, i)) {
            if !id.is_empty() && !st.is_empty() {
                map.insert(id, st);
            }
        }
    }
    map
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn po_parses_simple_entries() {
        let src = r#"
msgid ""
msgstr ""
"Content-Type: text/plain; charset=UTF-8\n"

msgid "Настройки"
msgstr "Settings"

msgid "Ход {n}"
msgstr "Move {n}"
"#;
        let map = parse_po(src);
        assert_eq!(map.get("Настройки").map(String::as_str), Some("Settings"));
        assert_eq!(map.get("Ход {n}").map(String::as_str), Some("Move {n}"));
    }

    #[test]
    fn po_skips_fuzzy() {
        let src = "#, fuzzy\nmsgid \"Правила\"\nmsgstr \"Rules\"\n";
        let map = parse_po(src);
        assert!(map.is_empty());
    }

    /// Набор подстановок `{name}` в переводе должен совпадать с русской
    /// строкой: иначе в интерфейсе покажется «{total}» вместо числа.
    #[test]
    fn po_placeholders_match_msgids() {
        fn keys(s: &str) -> Vec<String> {
            let mut out = Vec::new();
            let mut rest = s;
            while let Some(pos) = rest.find('{') {
                match rest[pos + 1..].find('}') {
                    Some(end) => {
                        out.push(rest[pos + 1..pos + 1 + end].to_string());
                        rest = &rest[pos + 1 + end + 1..];
                    }
                    None => break,
                }
            }
            out.sort();
            out
        }
        for lang in [Lang::En, Lang::Es, Lang::De, Lang::Fr, Lang::Tr] {
            let path = format!("lang/{}.po", lang.code());
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            let map = parse_po(&text);
            for (msgid, translated) in &map {
                if translated.trim().is_empty() {
                    continue;
                }
                assert_eq!(
                    keys(msgid),
                    keys(translated),
                    "{}: подстановки расходятся: {msgid:?} -> {translated:?}",
                    lang.code()
                );
            }
        }
    }

    #[test]
    fn lang_codes_round_trip() {
        for lang in Lang::ALL {
            assert_eq!(Lang::from_code(lang.code()), Some(lang));
        }
    }

    #[test]
    fn bundled_po_covers_all_msgids() {
        let Ok(msgids) = std::fs::read_to_string("lang/msgids.txt") else {
            return; // в собранной игре каталога исходников может не быть
        };
        let expected: Vec<String> = msgids.lines().map(unescape).collect();
        for lang in [Lang::En, Lang::Es, Lang::De, Lang::Fr, Lang::Tr] {
            let path = format!("lang/{}.po", lang.code());
            let Ok(text) = std::fs::read_to_string(&path) else {
                panic!("нет файла {path}");
            };
            let map = parse_po(&text);
            let missing: Vec<&str> = expected
                .iter()
                .filter(|id| !map.contains_key(*id))
                .map(String::as_str)
                .collect();
            assert!(
                missing.is_empty(),
                "{}: нет переводов для {:?}",
                lang.code(),
                missing
            );
        }
    }
}
