//! Шрифты интерфейса: встроенный Noto Sans и пользовательские TTF/OTF из
//! папки `fonts` рядом с exe.
//!
//! Встроенный шрифт гарантирует, что интерфейс одинаково выглядит на любой
//! машине и не зависит от установленных в системе. Пользовательские шрифты
//! подхватываются из папки, чтобы можно было сменить вид без пересборки:
//! приложение только читает файлы, ничего не устанавливая в систему.

use eframe::egui;
use std::path::PathBuf;
use std::sync::Arc;

/// Один шрифт: имя для списка выбора и байты файла.
pub struct FontFace {
    /// Отображаемое имя — имя файла без расширения.
    pub name: String,
    /// Содержимое TTF/OTF целиком: egui разбирает его при применении.
    pub bytes: Vec<u8>,
}

/// Папка пользовательских шрифтов рядом с исполняемым файлом.
fn fonts_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|p| p.join("fonts")))
        .unwrap_or_else(|| PathBuf::from("fonts"))
}

/// Создаёт папку `fonts`, если её нет.
///
/// Ошибка игнорируется: папка нужна только для удобства пользователя,
/// а отсутствие прав на запись рядом с exe не должно мешать запуску.
pub fn prepare() {
    let _ = std::fs::create_dir_all(fonts_dir());
}

/// Собирает список доступных шрифтов: встроенный Noto Sans первым, затем
/// пользовательские из `fonts`, отсортированные по имени без учёта регистра.
///
/// Берутся только `.ttf` и `.otf`. Файлы меньше 12 байт пропускаются: это
/// заведомо не шрифт, а обрывок или заглушка, и egui на нём падал бы при
/// разборе. Встроенный `noto_sans` не дублируется, даже если пользователь
/// положил его в папку.
pub fn load() -> Vec<FontFace> {
    prepare();
    // Noto Sans — единственный встроенный шрифт: высокий x-height и полное
    // покрытие латиницы (включая турецкие буквы) и кириллицы, поэтому мелкие
    // подписи читаются хорошо. Остальные шрифты — из папки `fonts`.
    let mut faces = vec![FontFace {
        name: "Noto Sans".to_string(),
        bytes: include_bytes!("../fonts/noto_sans.ttf").to_vec(),
    }];
    let mut custom = Vec::new();
    if let Ok(entries) = std::fs::read_dir(fonts_dir()) {
        for entry in entries.flatten() {
            let path = entry.path();
            let ext = path
                .extension()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if ext != "ttf" && ext != "otf" {
                continue;
            }
            let stem = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("font")
                .to_string();
            // Встроенные шрифты не дублируем, даже если файл лежит в папке.
            if stem.eq_ignore_ascii_case("noto_sans") || stem.eq_ignore_ascii_case("noto_arrows") {
                continue;
            }
            if let Ok(bytes) = std::fs::read(&path) {
                if bytes.len() > 12 {
                    custom.push(FontFace {
                        name: stem,
                        bytes,
                    });
                }
            }
        }
    }
    custom.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    faces.extend(custom);
    faces
}

/// Применяет выбранный шрифт к интерфейсу.
///
/// В определения загружаются все шрифты сразу: переключение тогда не требует
/// повторного разбора файлов, достаточно поменять порядок. Выбранный шрифт
/// ставится первым и в пропорциональное, и в моноширинное семейство — игра
/// почти не использует моноширинный текст, но если использует, он должен
/// выглядеть так же. Если индекс выбранного шрифта вне списка, берётся
/// первый; если шрифтов нет вовсе, остаются системные настройки egui.
pub fn apply(ctx: &egui::Context, faces: &[FontFace], selected: usize) {
    let Some(selected_face) = faces.get(selected).or_else(|| faces.first()) else {
        return;
    };
    let mut defs = egui::FontDefinitions::default();
    for face in faces {
        defs.font_data.insert(
            face.name.clone(),
            Arc::new(egui::FontData::from_owned(face.bytes.clone())),
        );
    }
    // Запасной шрифт-стрелка: в Noto Sans нет глифов «→ ← ↑ ↓» (и прочих
    // стрелок), а они нужны в подписях вроде «Пешка → Всегда ферзь». Это
    // Noto Sans Symbols, урезанный до стрелок (SIL OFL 1.1, см.
    // `fonts/LICENSE-Noto-Symbols.txt`), поэтому он ничего не весит.
    defs.font_data.insert(
        ARROWS_FONT.to_string(),
        Arc::new(egui::FontData::from_owned(
            include_bytes!("../fonts/noto_arrows.ttf").to_vec(),
        )),
    );
    for family in [
        egui::FontFamily::Proportional,
        egui::FontFamily::Monospace,
    ] {
        let list = defs.families.entry(family).or_default();
        list.insert(0, selected_face.name.clone());
        // Стрелки — сразу после выбранного шрифта и до системных запасных,
        // иначе на «→» в подписях получился бы пустой квадратик.
        list.insert(1, ARROWS_FONT.to_string());
    }
    ctx.set_fonts(defs);
}

/// Имя встроенного запасного шрифта со стрелками.
const ARROWS_FONT: &str = "Noto Sans Symbols (arrows)";
