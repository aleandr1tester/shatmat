//! Проверки перед компиляцией: словари, README, CODE_MAP, глоссарий,
//! защита модальных окон и картинки сайта. Если что-то разошлось — сборка
//! падает с понятным сообщением, а не уезжает в релиз.
//!
//! Тяжёлые проверки (наплывы кнопок, помещение текста, язык скриншотов и
//! анимаций) живут в `tools/check_all.py` — их гоняют отдельно, перед
//! релизом, потому что для них нужен запуск игры.

use std::path::{Path, PathBuf};
use std::process::Command;

fn find_windres() -> Option<PathBuf> {
    if let Ok(path) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path) {
            let p = dir.join("windres.exe");
            if p.is_file() {
                return Some(p);
            }
        }
    }
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(home) = std::env::var("USERPROFILE") {
        candidates.push(
            PathBuf::from(&home)
                .join("mingw64")
                .join("mingw64")
                .join("bin")
                .join("windres.exe"),
        );
        candidates.push(PathBuf::from(&home).join("mingw64").join("bin").join("windres.exe"));
    }
    candidates.push(PathBuf::from(r"C:\mingw64\bin\windres.exe"));
    candidates.push(PathBuf::from(r"C:\msys64\mingw64\bin\windres.exe"));
    candidates.into_iter().find(|p| p.is_file())
}

/// Встраивает иконку приложения в exe: `assets/icon.ico` → `.rc` → `windres`
/// → объект, который отдаётся линкеру. Нет windres — собираем без иконки и
/// пишем предупреждение, сборка не падает.
fn embed_icon() {
    // wasm-сборке иконка окна не нужна (и windres-объект ломает линковку).
    if std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("wasm32") {
        return;
    }
    println!("cargo:rerun-if-changed=assets/icon.ico");
    let icon = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("assets")
        .join("icon.ico");
    if !icon.is_file() {
        return;
    }
    let Some(windres) = find_windres() else {
        println!("cargo:warning=windres не найден: exe собирается без иконки");
        return;
    };
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));
    let rc = out.join("shatmat_icon.rc");
    let obj = out.join("shatmat_icon.o");
    // В .rc путь к иконке пишем с прямыми слэшами: так понимает windres.
    let icon_path = icon.display().to_string().replace('\\', "/");
    if std::fs::write(&rc, format!("1 ICON \"{}\"\n", icon_path)).is_err() {
        return;
    }
    let status = Command::new(&windres)
        .arg(&rc)
        .arg("-O")
        .arg("coff")
        .arg("-o")
        .arg(&obj)
        .status();
    match status {
        Ok(s) if s.success() && obj.is_file() => {
            println!("cargo:rustc-link-arg={}", obj.display());
        }
        Ok(s) => println!("cargo:warning=windres завершился с {s}: иконка не встроена"),
        Err(e) => println!("cargo:warning=windres не запустился ({e}): иконка не встроена"),
    }
}
fn main() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let mut errors: Vec<String> = Vec::new();

    check_dicts(&root, &mut errors);
    check_docs(&root, &mut errors);
    check_modals(&root, &mut errors);
    check_site_images(&root, &mut errors);
    embed_icon();

    if !errors.is_empty() {
        for e in &errors {
            eprintln!("ПРОВЕРКА ПЕРЕД СБОРКОЙ: {e}");
        }
        panic!(
            "проверки не пройдены: {} (подробности выше; словарь — tools/check_i18n.py)",
            errors.len()
        );
    }

    println!("cargo:rerun-if-changed=lang/msgids.txt");
    println!("cargo:rerun-if-changed=lang/en.po");
    println!("cargo:rerun-if-changed=lang/de.po");
    println!("cargo:rerun-if-changed=lang/es.po");
    println!("cargo:rerun-if-changed=lang/fr.po");
    println!("cargo:rerun-if-changed=lang/tr.po");
    println!("cargo:rerun-if-changed=README.md");
    println!("cargo:rerun-if-changed=README.en.md");
    println!("cargo:rerun-if-changed=docs/GLOSSARY.md");
    println!("cargo:rerun-if-changed=docs/CODE_MAP.md");
}

fn read(p: &Path) -> String {
    std::fs::read_to_string(p).unwrap_or_else(|_| panic!("нет файла {}", p.display()))
}

/// Словари: у каждой строки msgids.txt есть непустой перевод во всех языках,
/// подстановки `{name}` совпадают, а в не-русских переводах нет кириллицы.
fn check_dicts(root: &Path, errors: &mut Vec<String>) {
    let msgids = read(&root.join("lang/msgids.txt"));
    let ids: Vec<&str> = msgids
        .lines()
        .map(|l| l.trim_end_matches('\r'))
        .filter(|l| !l.is_empty())
        .collect();
    // ru — исходный язык: msgid и есть перевод, отдельного ru.po не требуется.
    for lang in ["en", "de", "es", "fr", "tr"] {
        let po = read(&root.join("lang").join(format!("{lang}.po")));
        let mut entries: Vec<(String, String)> = Vec::new();
        let mut cur: Option<(String, String)> = None;
        for line in po.lines() {
            let l = line.trim_end_matches('\r');
            if let Some(rest) = l.strip_prefix("msgid \"") {
                if let Some((id, tr)) = cur.take() {
                    entries.push((id, tr));
                }
                cur = Some((rest.trim_end_matches('"').to_string(), String::new()));
            } else if let Some(rest) = l.strip_prefix("msgstr \"") {
                if let Some((_, tr)) = cur.as_mut() {
                    *tr = rest.trim_end_matches('"').to_string();
                }
            }
        }
        if let Some(e) = cur.take() {
            entries.push(e);
        }
        let map: std::collections::HashMap<&str, &str> = entries
            .iter()
            .map(|(a, b)| (a.as_str(), b.as_str()))
            .collect();
        for id in &ids {
            match map.get(*id) {
                None => errors.push(format!("{lang}: нет перевода для «{id}»")),
                Some(s) if s.is_empty() => {
                    errors.push(format!("{lang}: пустой перевод для «{id}»"))
                }
                Some(tr) => {
                    let (mut got, mut want) = (Vec::new(), Vec::new());
                    for part in tr.split('{').skip(1) {
                        got.push(part.split('}').next().unwrap_or("").to_string());
                    }
                    for part in id.split('{').skip(1) {
                        want.push(part.split('}').next().unwrap_or("").to_string());
                    }
                    got.sort();
                    want.sort();
                    if got != want {
                        errors.push(format!("{lang}: подстановки расходятся у «{id}»"));
                    }
                    if lang != "ru" && tr.chars().any(|c| ('А'..='я').contains(&c) || c == 'ё') {
                        errors.push(format!("{lang}: в переводе остался русский текст: «{tr}»"));
                    }
                }
            }
        }
    }
}

/// Документация: файлы на месте и говорят то же, что игра.
fn check_docs(root: &Path, errors: &mut Vec<String>) {
    for f in ["README.md", "README.en.md", "docs/GLOSSARY.md", "docs/CODE_MAP.md"] {
        if !root.join(f).exists() {
            errors.push(format!("нет документа {f}"));
        }
    }
    let readme = read(&root.join("README.md"));
    let readme_en = read(&root.join("README.en.md"));
    for (doc, name, checks) in [
        (
            &readme,
            "README.md",
            vec!["Сумерки", "Упрощённые шахматы XV века", "Русские шашки 8×8", "Код правил"],
        ),
        (
            &readme_en,
            "README.en.md",
            vec!["ModeShift", "Simplified 15th-century chess", "Russian checkers 8×8", "Rules code"],
        ),
    ] {
        for c in checks {
            if !doc.contains(c) {
                errors.push(format!("{name}: не упомянуто «{c}»"));
            }
        }
    }
    let msgids = read(&root.join("lang/msgids.txt"));
    if !msgids.contains("Сумерки") {
        errors.push("словарь: русское название режима «Сумерки» потеряно".into());
    }
    let glossary = read(&root.join("docs/GLOSSARY.md"));
    if !glossary.contains("ModeShift") {
        errors.push("глоссарий: нет термина ModeShift".into());
    }
    let code_map = read(&root.join("docs/CODE_MAP.md"));
    if !code_map.contains("Nature") {
        errors.push("CODE_MAP: нет описания Nature (природа партии)".into());
    }
}

/// Модальные окна: у логов и гида должен быть перехват кликов под ними.
fn check_modals(root: &Path, errors: &mut Vec<String>) {
    let src = read(&root.join("src/main.rs"));
    for needle in ["logs_shield", "guide_shield", "modal"] {
        if !src.contains(needle) {
            errors.push(format!("защита модальных окон: нет «{needle}»"));
        }
    }
}

/// Картинки сайта: русская страница не должна брать английские скриншоты
/// и наоборот; все файлы на месте и не раздуты.
fn check_site_images(root: &Path, errors: &mut Vec<String>) {
    for (page, must_have, must_not) in [
        ("docs/ru/index.html", "transition.webp", "transition-en.webp"),
        ("docs/index.html", "transition-en.webp", ""),
    ] {
        let html = read(&root.join(page));
        if !html.contains(must_have) {
            errors.push(format!("{page}: не подключено {must_have}"));
        }
        if !must_not.is_empty() && html.contains(must_not) {
            errors.push(format!("{page}: чужая картинка {must_not}"));
        }
        for chunk in html.split("img/").skip(1) {
            let name: String = chunk
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '.')
                .collect();
            if !name.ends_with(".webp") {
                continue;
            }
            let p = root.join("docs/img").join(&name);
            match std::fs::metadata(&p) {
                Err(_) => errors.push(format!("{page}: нет файла img/{name}")),
                Ok(m) if m.len() > 1_500_000 => {
                    errors.push(format!("img/{name}: слишком тяжёлый ({} КБ)", m.len() / 1024))
                }
                Ok(_) => {}
            }
        }
    }
}
