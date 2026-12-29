#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! ShatMat — игра «сумерки»: гибрид шахмат и шашек с периодической сменой
//! природы фигур. Это модуль приложения: он собирает остальные модули
//! (`game`, `ai`, `art`, `net`, ...) в окно и игровой цикл.
//!
//! Устройство:
//! - `App` — единственная структура состояния, всё остальное лишь её методы;
//! - `eframe::App::update` вызывается каждый кадр и играет роль главного
//!   цикла: сюда приходят время, ввод и отсюда же рисуется окно;
//! - экраны не переключаются отдельными объектами: их активность задают
//!   поля `started`, `review`, `guide`, `settings`, `rules`, `final_ply`;
//! - ресурсы (фигуры, звуки, музыка, шрифты) грузятся при старте и при
//!   смене пака; всё, что можно не грузить в лёгком режиме, не грузится.
//!
//! Интерфейс рисуется вручную через `egui::Painter`: кнопки, панели и доска
//! — свои примитивы поверх готовых виджетов, поэтому почти каждая функция
//! ниже принимает `painter` и `Layout`.

mod ai;
mod arena;
mod replay;
mod art;
mod fonts;
mod game;
mod i18n;
mod logging;
mod music;
#[cfg(not(target_arch = "wasm32"))]
mod net;
#[cfg(target_arch = "wasm32")]
#[path = "net_wasm.rs"]
mod net;
#[cfg(not(target_arch = "wasm32"))]
mod nettest;
mod rulecode;
mod traps;
mod sound;
mod updater;

use std::path::PathBuf;

use ai::{Difficulty, ALL_DIFFICULTIES};
use art::{
    alpha, blend, draw_checker, draw_chess_piece, glow_dot, gradient, mix, rr, smooth, spaced_text,
    sparkle, text, Palette,
};
use eframe::egui::{self, Align2, Color32, CursorIcon, FontId, Pos2, Rect, Sense, Stroke, Vec2};
use game::{Game, Kind, Move, Nature, Phase, Piece, Side, Square};

const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Сайт игры (ссылка из названия и из настроек).
const SITE_URL: &str = "https://aleandr1tester.github.io/shatmat/";
/// Версия canvas-оболочки: на wasm ярлык показывается как `v0.0.1c_0.26.4`
/// (первая часть — web, вторая — ядро desktop). DOM-оболочка (docs/web/v2) —
/// отдельная версия `v0.0.1d_<ядро>` (её отдаёт `web_core::version_label`).
#[cfg(target_arch = "wasm32")]
const WEB_VERSION: &str = "0.0.1c";

/// Строка версии для интерфейса: desktop — `v0.26.4`, wasm — `v0.0.1c_0.26.4`.
fn version_label() -> String {
    #[cfg(target_arch = "wasm32")]
    {
        format!("v{}_{}", WEB_VERSION, VERSION)
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        format!("v{}", VERSION)
    }
}

// ---------------------------------------------------------------------------
// Вид плашки паузы — правится здесь.
// Плотность подложки (0.0 — прозрачная, 1.0 — непрозрачная):
/// Сколько секунд молчания сетевого соперника считаем зависанием.
const NET_IDLE_LIMIT_SECS: f32 = 120.0;

const PAUSE_PLAQUE_ALPHA: f32 = 0.60;
/// То же для паузы с чатом: под ней текст сообщений, нужна плотнее.
const PAUSE_CHAT_ALPHA: f32 = 0.80;
/// Затемнение доски под плашкой (альфа чёрного поверх поля):
const PAUSE_VEIL_ALPHA: u8 = 84;
const PAUSE_CHAT_VEIL_ALPHA: u8 = 110;

/// Как показывать срубленные фигуры по бокам доски.
#[derive(Clone, Copy, PartialEq, Eq)]
enum CapturedView {
    /// Белые слева, чёрные справа.
    WhiteLeft,
    /// Чёрные слева, белые справа.
    BlackLeft,
    /// Не показывать.
    Hidden,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Hotseat,
    Computer,
    /// Партия по локальной сети: сетевой сеанс активен.
    Network,
}

// ---------------------------------------------------------------------------
// Точка входа
// ---------------------------------------------------------------------------

/// Программный OpenGL (Mesa llvmpipe, swiftshader): картинка есть и без
/// нормальной видеокарты, но очень медленно — нужен лёгкий режим.
static SOFTWARE_RENDER: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Работает ли игра на программном OpenGL (Mesa llvmpipe, swiftshader).
///
/// Флаг выставляется один раз при старте по строке `GL: ...` и дальше только
/// читается: от него зависят эффекты и ограничение частоты кадров.
fn software_render() -> bool {
    SOFTWARE_RENDER.load(std::sync::atomic::Ordering::SeqCst)
}

/// Версия Windows без манифеста: RtlGetVersion из ntdll отдаёт настоящее
/// число сборки (GetVersionEx в такой сборке врёт про 6.2).
#[cfg(windows)]
fn os_version() -> String {
    #[repr(C)]
    struct OsVersionInfo {
        size: u32,
        major: u32,
        minor: u32,
        build: u32,
        platform: u32,
        csd: [u16; 128],
    }
    #[link(name = "ntdll")]
    extern "system" {
        fn RtlGetVersion(info: *mut OsVersionInfo) -> i32;
    }
    let mut info = OsVersionInfo {
        size: std::mem::size_of::<OsVersionInfo>() as u32,
        major: 0,
        minor: 0,
        build: 0,
        platform: 0,
        csd: [0; 128],
    };
    if unsafe { RtlGetVersion(&mut info) } == 0 {
        format!("Windows {}.{}.{}", info.major, info.minor, info.build)
    } else {
        "Windows".to_string()
    }
}

#[cfg(not(windows))]
fn os_version() -> String {
    std::env::consts::OS.to_string()
}

/// «Кто это» в логе: по этим строкам видно, с какой машины прислан файл.
fn machine_label() -> String {
    let name = std::env::var("COMPUTERNAME").unwrap_or_else(|_| "?".to_string());
    let user = std::env::var("USERNAME").unwrap_or_else(|_| "?".to_string());
    let cores = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(0);
    format!(
        "{name} · пользователь {user} · {} · {} потоков · {}",
        os_version(),
        cores,
        std::env::consts::ARCH
    )
}

/// Показать системное окно с ошибкой: у сборки нет консоли, иначе причина
/// «игра не запускается» нигде не видна.
#[cfg(windows)]
fn show_error_box(text: &str) {
    #[link(name = "user32")]
    extern "system" {
        fn MessageBoxW(
            hwnd: *mut core::ffi::c_void,
            text: *const u16,
            caption: *const u16,
            flags: u32,
        ) -> i32;
    }
    let t: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let c: Vec<u16> = "ShatMat".encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        MessageBoxW(std::ptr::null_mut(), t.as_ptr(), c.as_ptr(), 0x10 /* MB_ICONERROR */);
    }
}

#[cfg(not(windows))]
fn show_error_box(_text: &str) {}

/// Диагностика запуска: пишем в logs/startup.log и, если приложение упало,
/// показываем окно с причиной.
fn install_crash_hook() {
    std::panic::set_hook(Box::new(|info| {
        let text = format!("паника при запуске: {info}");
        logging::startup(&text);
        show_error_box(&format!(
            "ShatMat не смог запуститься.\n\n{info}\n\nПодробности: logs/startup.log рядом с игрой."
        ));
    }));
}

/// Тёмная шапка окна: цвет фона — как у шахматного фона (тёмно-лиловый
/// коричнево-чёрный), а не системный голубой. Windows 11 умеет
/// `DWMWA_CAPTION_COLOR` (35) и `DWMWA_TEXT_COLOR` (36); на Windows 10
/// атрибут не поддерживается — просто остаётся системная шапка.
/// Возвращает true, когда окно найдено и атрибуты применены.
#[cfg(windows)]
fn style_window_caption() -> bool {
    #[link(name = "user32")]
    extern "system" {
        fn FindWindowW(class: *const u16, title: *const u16) -> *mut core::ffi::c_void;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn LoadLibraryW(name: *const u16) -> *mut core::ffi::c_void;
        fn GetProcAddress(module: *mut core::ffi::c_void, name: *const u8) -> *mut core::ffi::c_void;
    }
    type DwmSetWindowAttributeFn = unsafe extern "system" fn(
        hwnd: *mut core::ffi::c_void,
        attr: u32,
        value: *const core::ffi::c_void,
        size: u32,
    ) -> i32;
    let title: Vec<u16> = "ShatMat — фигуры меняют природу"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        let hwnd = FindWindowW(std::ptr::null(), title.as_ptr());
        if hwnd.is_null() {
            return false;
        }
        // dwmapi.dll грузим сами: в mingw-тулчейне нет импорт-библиотеки -ldwmapi.
        let lib: Vec<u16> = "dwmapi.dll"
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let module = LoadLibraryW(lib.as_ptr());
        if module.is_null() {
            return false;
        }
        let proc = GetProcAddress(module, b"DwmSetWindowAttribute\0".as_ptr());
        if proc.is_null() {
            return false;
        }
        let set_attr: DwmSetWindowAttributeFn = std::mem::transmute(proc);
        // COLORREF — 0x00BBGGRR. Тёмно-лиловая шапка в тон шахматного фона
        // (bg_top 13,13,22 → bg_bottom 30,19,31): берём середину — (30,22,30).
        let caption: u32 = 0x001E161E;
        let border: u32 = 0x00221C24;
        // Светлый текст, как pal.text (240,231,217) = 0x00D9E7F0.
        let text: u32 = 0x00D9E7F0;
        let dark: i32 = 1;
        let _ = set_attr(hwnd, 20, &dark as *const i32 as *const _, 4);
        let _ = set_attr(hwnd, 34, &border as *const u32 as *const _, 4);
        let _ = set_attr(hwnd, 35, &caption as *const u32 as *const _, 4);
        let _ = set_attr(hwnd, 36, &text as *const u32 as *const _, 4);
        true
    }
}

#[cfg(not(windows))]
fn style_window_caption() -> bool {
    true
}

/// Точка входа: разбор аргументов, диагностика и запуск окна либо режима
/// без интерфейса.
///
/// Порядок важен: сначала пишется стартовая строка в журнал и ставится
/// обработчик паники — если что-то упадёт при инициализации, причина
/// останется в `logs/startup.log` и в окне ошибки. Затем читается язык
/// и разбираются аргументы: `--replay`, `--arena` и `--screenshot`
/// завершают работу до создания окна, поэтому не требуют видеокарты.
/// Web Worker для ИИ (wasm): поиск хода в отдельном потоке-воркере, чтобы
/// интерфейс не замирал на «Эксперте» и длинных шашечных позициях.
#[cfg(target_arch = "wasm32")]
mod web_ai {
    use std::cell::RefCell;
    use std::collections::HashMap;

    use wasm_bindgen::prelude::*;
    use wasm_bindgen::JsCast;

    type Done = Box<dyn FnOnce(Option<crate::game::Move>, u64)>;

    thread_local! {
        static WORKER: RefCell<Option<web_sys::Worker>> = RefCell::new(None);
        static NEXT_ID: RefCell<u32> = RefCell::new(1);
        static PENDING: RefCell<HashMap<u32, Done>> = RefCell::new(HashMap::new());
    }

    fn ensure_worker() -> bool {
        WORKER.with(|w| {
            if w.borrow().is_some() {
                return true;
            }
            let opts = web_sys::WorkerOptions::new();
            opts.set_type(web_sys::WorkerType::Module);
            match web_sys::Worker::new_with_options("ai_worker.js", &opts) {
                Ok(worker) => {
                    let cb = Closure::<dyn FnMut(web_sys::MessageEvent)>::new(on_message);
                    worker.set_onmessage(Some(cb.as_ref().unchecked_ref()));
                    cb.forget();
                    *w.borrow_mut() = Some(worker);
                    true
                }
                Err(_) => false,
            }
        })
    }

    fn on_message(ev: web_sys::MessageEvent) {
        let Ok(arr) = ev.data().dyn_into::<js_sys::Array>() else {
            return;
        };
        let num = |i: u32| -> i64 { arr.get(i).as_f64().unwrap_or(-1.0) as i64 };
        let id = num(0) as u32;
        let Some(done) = PENDING.with(|p| p.borrow_mut().remove(&id)) else {
            return;
        };
        if arr.length() < 9 {
            // Хода нет или ошибка воркера.
            done(None, 0);
            return;
        }
        let from = (num(1) as usize, num(2) as usize);
        let to = (num(3) as usize, num(4) as usize);
        let (cx, cy) = (num(5), num(6));
        let captured = if cx >= 0 && cy >= 0 {
            Some((cx as usize, cy as usize))
        } else {
            None
        };
        let seed = (((num(8) as u64) & 0xffff_ffff) << 32) | ((num(7) as u64) & 0xffff_ffff);
        done(
            Some(crate::game::Move { from, to, captured }),
            seed,
        );
    }

    /// Отправить позицию в воркер. false — воркер не создался (тогда считаем
    /// ход синхронно, запасной путь).
    #[allow(clippy::boxed_local)]
    pub fn dispatch(
        state: Vec<u8>,
        difficulty: u8,
        seed: u64,
        budget_ms: u32,
        done: Done,
    ) -> bool {
        if !ensure_worker() {
            return false;
        }
        let id = NEXT_ID.with(|n| {
            let mut v = n.borrow_mut();
            let id = *v;
            *v = v.wrapping_add(1);
            id
        });
        PENDING.with(|p| p.borrow_mut().insert(id, done));
        let arr = js_sys::Array::new();
        arr.push(&JsValue::from_f64(id as f64));
        arr.push(&JsValue::from_f64(difficulty as f64));
        arr.push(&JsValue::from_f64((seed & 0xffff_ffff) as f64));
        arr.push(&JsValue::from_f64((seed >> 32) as f64));
        arr.push(&JsValue::from_f64(budget_ms as f64));
        let bytes = js_sys::Uint8Array::from(state.as_slice());
        arr.push(&bytes);
        WORKER.with(|w| {
            if let Some(worker) = w.borrow().as_ref() {
                let _ = worker.post_message(&arr);
                true
            } else {
                false
            }
        })
    }
}

/// Ключ настроек в localStorage браузера.
const WEB_SETTINGS_KEY: &str = "shatmat.settings";

/// Прочитать сохранённые настройки: на десктопе — `settings.cfg`, в wasm —
/// cookie браузера (`shatmat.settings`), с запасным чтением из localStorage
/// (там настройки лежали в прежних версиях).
fn settings_read() -> Option<String> {
    #[cfg(target_arch = "wasm32")]
    {
        if let Some(text) = i18n::cookie_get(WEB_SETTINGS_KEY) {
            return Some(text);
        }
        let ls = web_sys::window()?.local_storage().ok()??;
        ls.get_item(WEB_SETTINGS_KEY).ok()?
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::fs::read_to_string(App::settings_path()).ok()
    }
}

/// Записать настройки: на десктопе — `settings.cfg`, в wasm — cookie
/// (основное хранилище) и localStorage (копия для старых версий/страховка).
fn settings_write(text: &str) -> bool {
    #[cfg(target_arch = "wasm32")]
    {
        i18n::cookie_set(WEB_SETTINGS_KEY, text);
        if let Some(ls) = web_sys::window().and_then(|w| w.local_storage().ok()).flatten() {
            let _ = ls.set_item(WEB_SETTINGS_KEY, text);
        }
        true
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::fs::write(App::settings_path(), text).is_ok()
    }
}

/// Запуск фоновой задачи: на десктопе — отдельный поток, в wasm — синхронно.
///
/// В браузере потоков нет: поиск хода ИИ считается прямо в кадре (интерфейс
/// на это время замирает). Для MVP приемлемо; позже — Web Worker.
#[cfg(not(target_arch = "wasm32"))]
fn spawn_bg<F: FnOnce() + Send + 'static>(f: F) {
    std::thread::spawn(f);
}

/// В wasm — синхронный вызов (см. выше).
#[cfg(target_arch = "wasm32")]
fn spawn_bg<F: FnOnce() + 'static>(f: F) {
    f();
}

/// Язык по стране посетителя (web). Если игрок ещё не выбирал язык, спрашиваем
/// у нашего Worker `/geo` страну (её определяет Cloudflare по IP) и ставим
/// доступный перевод: RU→ru, ES→es, DE→de, FR→fr, TR→tr,
/// любая другая страна → en. Нет связи/таймаут 4 с — остаётся язык браузера
/// (`navigator.language`, а если он не поддерживается — английский).
/// Выбранный язык сохраняется в cookie `shatmat.lang` (см. `i18n::set_lang`).
/// Язык web-версии по стране IP: только пять стран, для остальных — английский.
/// (Страна приходит от Cloudflare в `/geo`; см. `start_geo_language`.)
fn web_lang_for_country(country: &str) -> i18n::Lang {
    match country {
        "RU" => i18n::Lang::Ru,
        "ES" => i18n::Lang::Es,
        "DE" => i18n::Lang::De,
        "FR" => i18n::Lang::Fr,
        "TR" => i18n::Lang::Tr,
        _ => i18n::Lang::En,
    }
}

/// Достаёт двухбуквенную страну из ответа релея `{"country":"ES"}`.
fn geo_country_from_json(s: &str) -> Option<String> {
    let i = s.find("\"country\":\"")? + 11;
    let code = s.get(i..i + 2)?;
    code.chars().all(|c| c.is_ascii_uppercase()).then(|| code.to_string())
}

#[cfg(target_arch = "wasm32")]
fn start_geo_language() {
    use wasm_bindgen::JsCast;
    // Явный выбор игрока (cookie/localStorage) главнее страны.
    if i18n::saved_lang_code().is_some() {
        return;
    }
    wasm_bindgen_futures::spawn_local(async move {
        let Some(win) = web_sys::window() else {
            return;
        };
        // Свой домен — основной, workers.dev — запасной.
        let urls: Vec<String> = match net::query_relay() {
            Some(r) => vec![r],
            None => vec![net::RELAY_URL.to_string(), net::RELAY_URL_FALLBACK.to_string()],
        };
        let country: Option<String> = async {
            for relay in urls {
                let base = relay.trim_end_matches('/');
                let http = if let Some(r) = base.strip_prefix("wss://") {
                    format!("https://{r}")
                } else if let Some(r) = base.strip_prefix("ws://") {
                    format!("http://{r}")
                } else {
                    base.to_string()
                };
                let url = format!("{http}/geo");
                let res: Option<String> = async {
                    let prom = win.fetch_with_str(&url);
                    // Страховка: если релей недоступен, ждать ответа вечно не нужно.
                    let timeout = js_sys::Promise::new(&mut |resolve, _reject| {
                        let _ =
                            win.set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, 4000);
                    });
                    let arr = js_sys::Array::of2(&prom, &timeout);
                    let winner =
                        wasm_bindgen_futures::JsFuture::from(js_sys::Promise::race(&arr))
                            .await
                            .ok()?;
                    let resp: web_sys::Response = winner.dyn_into().ok()?;
                    if !resp.ok() {
                        return None;
                    }
                    let text = wasm_bindgen_futures::JsFuture::from(resp.text().ok()?)
                        .await
                        .ok()?;
                    let s = text.as_string()?;
                    geo_country_from_json(&s)
                }
                .await;
                if res.is_some() {
                    return res;
                }
            }
            None
        }
        .await;
        // Пока ждали — игрок мог сам выбрать язык в настройках.
        if i18n::saved_lang_code().is_some() {
            return;
        }
        let Some(country) = country.as_deref() else {
            return; // нет связи с релеем — остаётся язык браузера
        };
        i18n::set_lang(web_lang_for_country(country));
    });
}

/// Скачать текст как файл в браузере (wasm): ссылка `data:` с атрибутом `download`.
/// Нужна для логов партии — на диск web-версия не пишет.
#[cfg(target_arch = "wasm32")]
fn download_text_file(name: &str, text: &str) {
    use wasm_bindgen::JsCast;
    let Some(win) = web_sys::window() else {
        return;
    };
    let Some(doc) = win.document() else {
        return;
    };
    let Ok(el) = doc.create_element("a") else {
        return;
    };
    let Ok(a) = el.dyn_into::<web_sys::HtmlAnchorElement>() else {
        return;
    };
    let enc = js_sys::encode_uri_component(text)
        .as_string()
        .unwrap_or_else(|| text.to_string());
    a.set_href(&format!("data:text/plain;charset=utf-8,{enc}"));
    a.set_download(name);
    if let Some(body) = doc.body() {
        let _ = body.append_child(&a);
        a.click();
        let _ = body.remove_child(&a);
    } else {
        a.click();
    }
}

#[cfg(target_arch = "wasm32")]
fn main() {
    use eframe::wasm_bindgen::JsCast as _;
    wasm_bindgen_futures::spawn_local(async {
        // Язык: сохранённый выбор → язык браузера; дальше страна IP может
        // уточнить его (start_geo_language), если выбора ещё не было.
        i18n::init();
        start_geo_language();
        let window = web_sys::window().expect("no window");
        let document = window.document().expect("no document");
        let canvas = document
            .get_element_by_id("the_canvas_id")
            .expect("нет canvas#the_canvas_id")
            .dyn_into::<web_sys::HtmlCanvasElement>()
            .expect("the_canvas_id — не canvas");
        let runner = eframe::WebRunner::new();
        runner
            .start(
                canvas,
                eframe::WebOptions::default(),
                Box::new(|cc| {
                    let mut app = App::new(cc, None, None, None);
                    app.apply_saved_settings();
                    app.web_init_net();
                    Ok(Box::new(app))
                }),
            )
            .await
            .expect("не удалось запустить eframe в браузере");
    });
}

#[cfg(not(target_arch = "wasm32"))]
fn main() -> eframe::Result<()> {
    logging::startup(&format!("старт, версия {}", env!("CARGO_PKG_VERSION")));
    logging::startup(&format!("машина: {}", machine_label()));
    install_crash_hook();
    i18n::init();
    // Если рядом с игрой лежит Mesa (opengl32.dll — его кладёт fix-mesa.bat),
    // на старых машинах надёжнее программный llvmpipe: D3D12-драйвер Mesa
    // на части систем не заводится (окно закрывается сразу после старта).
    // Пользователь может переопределить драйвер сам через GALLIUM_DRIVER.
    #[cfg(windows)]
    if std::env::var_os("GALLIUM_DRIVER").is_none() {
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                if dir.join("opengl32.dll").exists() {
                    std::env::set_var("GALLIUM_DRIVER", "llvmpipe");
                }
            }
        }
    }
    let args: Vec<String> = std::env::args().collect();
    let mut shot_path: Option<PathBuf> = None;
    let mut frames_dir_arg: Option<PathBuf> = None;
    let mut mode_arg: Option<String> = None;
    let mut frames_want_arg: usize = 40;
    let mut demo: Option<String> = None;
    let mut write_sounds: Option<PathBuf> = None;
    let mut check_update = false;
    // Турнир ИИ против ИИ без окна: --arena.
    let mut arena_mode = false;
    let mut arena_games = 100usize;
    let mut arena_chess: Vec<u8> = vec![4, 6, 8];
    let mut arena_checkers: Vec<u8> = vec![2, 4, 6, 8];
    let mut arena_difficulty = "medium".to_string();
    let mut arena_difficulty_black: Option<String> = None;
    let mut arena_holds = 2u8;
    let mut arena_draw_plies = 20usize;
    let mut arena_search = arena::Search::Budget;
    let mut arena_auto_max: Option<f32> = None;
    let mut arena_nature = "hybrid".to_string();
    // По умолчанию — как в игре: правило «фазу заканчивает начинающий» включено.
    let mut arena_starter_ends = true;
    let mut arena_out = PathBuf::from("arena.csv");
    let mut replay_path: Option<PathBuf> = None;
    // Headless-автотест сети: --net-selftest (loopback, см. nettest.rs).
    let mut net_selftest = false;
    // --lang en — язык на один запуск (скриншоты, тесты), выбор не сохраняется.
    let mut lang_arg: Option<String> = None;
    let mut i = 1;
    while i < args.len() {
        if args[i] == "--screenshot" {
            if let Some(p) = args.get(i + 1) {
                shot_path = Some(PathBuf::from(p));
                i += 1;
            }
        }
        if args[i] == "--mode" {
            if let Some(p) = args.get(i + 1) {
                mode_arg = Some(p.clone());
                i += 1;
            }
        }
        if args[i] == "--frames" {
            if let Some(p) = args.get(i + 1) {
                frames_dir_arg = Some(PathBuf::from(p));
                i += 1;
            }
        }
        if args[i] == "--frames-want" {
            if let Some(p) = args.get(i + 1) {
                frames_want_arg = p.parse().unwrap_or(frames_want_arg);
                i += 1;
            }
        }
        if args[i] == "--demo" {
            if let Some(p) = args.get(i + 1) {
                demo = Some(p.clone());
                i += 1;
            }
        }
        if args[i] == "--write-sounds" {
            if let Some(p) = args.get(i + 1) {
                write_sounds = Some(PathBuf::from(p));
                i += 1;
            }
        }
        if args[i] == "--lang" {
            if let Some(p) = args.get(i + 1) {
                lang_arg = Some(p.clone());
                i += 1;
            }
        }
        if args[i] == "--check-update" {
            check_update = true;
        }
        if args[i] == "--replay" {
            if let Some(p) = args.get(i + 1) {
                replay_path = Some(PathBuf::from(p));
                i += 1;
            }
        }
        if args[i] == "--net-selftest" {
            net_selftest = true;
        }
        if args[i] == "--arena" {
            arena_mode = true;
        }
        if args[i] == "--arena-budget" {
            arena_search = arena::Search::Budget;
        }
        if args[i] == "--arena-full" {
            arena_search = arena::Search::Full;
        }
        if args[i] == "--starter-ends" {
            arena_starter_ends = true;
        }
        if args[i] == "--no-starter-ends" {
            arena_starter_ends = false;
        }
        if args[i] == "--auto-max" {
            if let Some(p) = args.get(i + 1) {
                if let Ok(v) = p.parse::<f32>() {
                    arena_auto_max = Some(v);
                }
                i += 1;
            }
        }
        if args[i] == "--nature" {
            if let Some(p) = args.get(i + 1) {
                arena_nature = p.clone();
                i += 1;
            }
        }
        if args[i] == "--games" {
            if let Some(p) = args.get(i + 1) {
                arena_games = p.parse().unwrap_or(arena_games);
                i += 1;
            }
        }
        if args[i] == "--chess" {
            if let Some(p) = args.get(i + 1) {
                arena_chess = p.split(',').filter_map(|x| x.trim().parse().ok()).collect();
                i += 1;
            }
        }
        if args[i] == "--checkers" {
            if let Some(p) = args.get(i + 1) {
                arena_checkers = p.split(',').filter_map(|x| x.trim().parse().ok()).collect();
                i += 1;
            }
        }
        if args[i] == "--draw-plies" {
            if let Some(p) = args.get(i + 1) {
                arena_draw_plies = p.parse().unwrap_or(arena_draw_plies);
                i += 1;
            }
        }
        if args[i] == "--difficulty-black" {
            if let Some(p) = args.get(i + 1) {
                arena_difficulty_black = Some(p.clone());
                i += 1;
            }
        }
        if args[i] == "--holds" {
            if let Some(p) = args.get(i + 1) {
                arena_holds = p.parse().unwrap_or(arena_holds);
                i += 1;
            }
        }
        if args[i] == "--difficulty" {
            if let Some(p) = args.get(i + 1) {
                arena_difficulty = p.clone();
                i += 1;
            }
        }
        if args[i] == "--out" {
            if let Some(p) = args.get(i + 1) {
                arena_out = PathBuf::from(p);
                i += 1;
            }
        }
        i += 1;
    }
    if let Some(code) = lang_arg.as_deref() {
        if let Some(lang) = i18n::Lang::from_code(code) {
            i18n::set_lang_session(lang);
        }
    }
    if let Some(path) = replay_path {
        replay::run(&path);
        return Ok(());
    }
    if net_selftest {
        std::process::exit(nettest::run());
    }
    if arena_mode {
        let parse_diff = |s: &str| match s {
            "easy" => Difficulty::Easy,
            "hard" => Difficulty::Hard,
            "expert" => Difficulty::Expert,
            _ => Difficulty::Medium,
        };
        let difficulty = parse_diff(&arena_difficulty);
        let difficulty_black = arena_difficulty_black.as_deref().map(parse_diff);
        arena::run(&arena::Config {
            games: arena_games.max(1),
            chess: arena_chess,
            checkers: arena_checkers,
            difficulty,
            difficulty_black,
            holds: arena_holds,
            draw_plies: arena_draw_plies,
            out: arena_out,
            search: arena_search,
            twilight: match arena_auto_max {
                Some(max_secs) => arena::Twilight::Auto { max_secs },
                None => arena::Twilight::ByMoves,
            },
            nature: match arena_nature.as_str() {
                "chess" => Nature::Chess,
                "checkers" => Nature::Checkers,
                _ => Nature::Hybrid,
            },
            starter_ends: arena_starter_ends,
        });
        return Ok(());
    }
    if check_update {
        // Диагностика проверки обновлений без запуска окна.
        match updater::check_latest() {
            Ok(v) => println!("последний релиз: {v}; текущая версия: {}", updater::VERSION),
            Err(e) => println!("ошибка проверки: {e}"),
        }
        return Ok(());
    }
    if let Some(dir) = write_sounds {
        sound::write_defaults(&dir);
        return Ok(());
    }
    let shot_mode = shot_path.is_some();

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("ShatMat — фигуры меняют природу")
        .with_inner_size([1240.0, 820.0])
        .with_min_inner_size([900.0, 620.0]);

    if shot_mode {
        // Снимки делаются без окна на экране: тесты и сайт не должны мешать
        // работе. Окно уводим далеко за пределы любого монитора (в том числе
        // левого), убираем с панели задач и не выводим поверх других окон.
        viewport = viewport
            .with_active(false)
            .with_taskbar(false)
            .with_position([-20000.0, -20000.0]);
        #[cfg(target_os = "windows")]
        {
            viewport = viewport.with_window_level(egui::WindowLevel::AlwaysOnBottom);
        }
    }

    // Иконка окна: та же картинка, что вшита в exe (assets/icon-256.png).
    let icon = {
        let bytes: &[u8] = include_bytes!("../assets/icon-256.png");
        image::load_from_memory(bytes).ok().map(|img| {
            let rgba = img.to_rgba8();
            let (w, h) = rgba.dimensions();
            egui::IconData {
                rgba: rgba.into_raw(),
                width: w,
                height: h,
            }
        })
    };
    if let Some(icon) = icon {
        viewport = viewport.with_icon(icon);
    }

    logging::startup("рендерер: OpenGL");
    let mut native = eframe::NativeOptions {
        viewport,
        run_and_return: true,
        ..Default::default()
    };
    // Снимок не показывается на экране: вертикальная синхронизация только
    // тормозит прогон, а картинке она не нужна.
    if shot_mode {
        native.vsync = false;
    }

    #[cfg(target_os = "macos")]
    let native = {
        let mut native = native;
        if shot_mode {
            native.event_loop_builder = Some(Box::new(|builder| {
                builder.with_activate_ignoring_other_apps(false);
            }));
        }
        native
    };

    let shot_for_app = shot_path.clone();
    let frames_dir_for_app = frames_dir_arg.clone();
    let mode_for_app = mode_arg.clone();
    let frames_want_for_app = frames_want_arg;
    let demo_for_app = demo.clone();
    let result = eframe::run_native(
        "shatmat",
        native,
        Box::new(move |cc| {
            let frames_for_app = frames_dir_for_app
                .clone()
                .map(|d| (d, frames_want_for_app));
            let mut app =
                App::new(cc, shot_for_app.clone(), demo_for_app.clone(), frames_for_app);
            // Настройки с прошлой игры: применяем поверх заводских.
            app.apply_saved_settings();
            // Фиксированные демо-позиции (`--demo traps`, `board`, `review`, …)
            // самодостаточны: сохранённые правила не должны их портить. Иначе
            // при `go_traps=0` в settings.cfg `--demo traps` терял камни и мины:
            // настройки применяются после `apply_demo` в `App::new`, а
            // `Rules::apply` сбрасывает `go_traps`. `lobby` / `lobby_end` и
            // экраны настроек, наоборот, идут по сохранённым настройкам.
            if let Some(name) = demo_for_app.as_deref() {
                if !demo_follows_settings(name) {
                    let demo_game = if name == "journal" { "win" } else { name };
                    apply_demo(&mut app.game, Some(demo_game));
                }
            }
            // --mode — для аудита раскладки: фиксируем режим поверх настроек.
            if let Some(m) = mode_for_app.as_deref() {
                let nature = match m {
                    "chess" => Nature::Chess,
                    "checkers" => Nature::Checkers,
                    _ => Nature::Hybrid,
                };
                app.game.set_nature(nature);
                app.new_game();
            }
            // Природа из настроек могла прийти шашечной: собираем партию
            // под неё, иначе на доске осталась бы шахматная расстановка.
            if app.game.nature == Nature::Checkers {
                app.new_game();
            }
            // Демо-партия — в выбранной природе и по правилам игры: иначе
            // `--demo lobby --mode chess` показывал бы гибридную демонстрацию
            // с сайдбаром от шахмат.
            app.sync_demo();
            // Демо-снимки стартового экрана: `lobby` — позиция «в разгаре»
            // (16 полуходов) уже в выбранной природе; `lobby_end` — конец
            // демо-партии (sync_demo мог пересобрать демо и сбросить статус).
            match demo_for_app.as_deref() {
                Some("lobby") => {
                    app.demo = lobby_demo_preset(&app.game, 16);
                    app.demo.move_anim_secs = app.game.move_anim_secs;
                    // Снимок — статичный: демонстрация стартует через 3 с,
                    // как и при обычном запуске (кадр сделан раньше).
                    app.demo_delay = 3.0;
                }
                Some("lobby_end") => {
                    app.demo.status = game::Status::Win {
                        side: Side::White,
                        reason: "мат".into(),
                    };
                    app.demo_delay = 0.0;
                }
                _ => {}
            }
            // Первый запуск: файл настроек создаём сразу, чтобы его было видно
            // рядом с игрой и можно было править руками. Демо, снимки и
            // покадровая съёмка — не игра пользователя: им файл не создаём
            // (иначе прогон скриншотов подкладывал бы свои правила следующим
            // снимкам, например «Ловушкам» — без камней и мин).
            let scripted = shot_for_app.is_some()
                || demo_for_app.is_some()
                || frames_dir_for_app.is_some();
            if !scripted && settings_read().is_none() {
                settings_write(&app.settings_snapshot());
            }
            app.settings_last = app.settings_snapshot();
            // Скриншоты: открытые настройки с раскрытой памяткой правил.
            if demo_for_app.as_deref() == Some("settings_rules") {
                app.settings = true;
                app.rules_open = true;
            }
            Ok(Box::new(app))
        }),
    );
    if let Err(err) = &result {
        logging::startup(&format!("окно не создано: {err}"));
        show_error_box(&format!(
            "ShatMat не смог открыть окно.\n\n{err}\n\nПохоже, на этой видеокарте нет OpenGL 3.3.\nПоложите рядом с игрой opengl32.dll и libgallium_wgl.dll (Mesa) — см. README, «Системные требования».\n\nПодробности: logs/startup.log рядом с игрой."
        ));
    }
    result
}

// ---------------------------------------------------------------------------
// Приложение
// ---------------------------------------------------------------------------

struct Shot {
    path: PathBuf,
    requested: bool,
    saved: bool,
}

#[derive(Clone, Copy)]
struct SoundMark {
    last_move: Option<(Square, Square)>,
    white: u32,
    black: u32,
}

struct PieceArt {
    color: egui::TextureHandle,
    mask: egui::TextureHandle,
}

struct PieceTextures {
    white: [Option<PieceArt>; 6],
    black: [Option<PieceArt>; 6],
    /// Шашки: [белая, чёрная].
    checker: [Option<PieceArt>; 2],
    damka: [Option<PieceArt>; 2],
    royal: [Option<PieceArt>; 2],
}

impl PieceTextures {
    /// Пустой набор текстур: массивы None по всем фигурам и сторонам.
    fn empty() -> Self {
        Self {
            white: std::array::from_fn(|_| None),
            black: std::array::from_fn(|_| None),
            checker: std::array::from_fn(|_| None),
            damka: std::array::from_fn(|_| None),
            royal: std::array::from_fn(|_| None),
        }
    }

    /// Текстура шахматной фигуры стороны, если она загружена.
    fn get(&self, side: Side, kind: Kind) -> Option<&PieceArt> {
        let arr = match side {
            Side::White => &self.white,
            Side::Black => &self.black,
        };
        arr[kind_index(kind)].as_ref()
    }

    /// Индекс стороны для массивов текстур: белые — 0, чёрные — 1.
    fn side_index(side: Side) -> usize {
        if side == Side::White {
            0
        } else {
            1
        }
    }

    /// Картинка шашки: пешка-король, дамка или обычная шашка.
    fn checker_art(&self, side: Side, damka: bool, royal: bool) -> Option<&PieceArt> {
        let i = Self::side_index(side);
        if royal {
            if let Some(a) = self.royal[i].as_ref() {
                return Some(a);
            }
        }
        if damka {
            if let Some(a) = self.damka[i].as_ref() {
                return Some(a);
            }
        }
        self.checker[i].as_ref()
    }

    /// Есть ли отдельная картинка шашки-короля — иначе рисуется метка поверх.
    fn has_royal(&self, side: Side) -> bool {
        self.royal[Self::side_index(side)].is_some()
    }

    /// Есть ли отдельная картинка дамки — иначе дорисовывается корона.
    fn has_damka(&self, side: Side) -> bool {
        self.damka[Self::side_index(side)].is_some()
    }
}

/// Индекс фигуры для массива текстур: порядок совпадает с `PieceTextures`.
fn kind_index(kind: Kind) -> usize {
    match kind {
        Kind::Pawn => 0,
        Kind::Knight => 1,
        Kind::Bishop => 2,
        Kind::Rook => 3,
        Kind::Queen => 4,
        Kind::King => 5,
    }
}

/// Имя файла текстуры фигуры без расширения: `pawn`, `knight`, ...
fn kind_file(kind: Kind) -> &'static str {
    match kind {
        Kind::Pawn => "pawn",
        Kind::Knight => "knight",
        Kind::Bishop => "bishop",
        Kind::Rook => "rook",
        Kind::Queen => "queen",
        Kind::King => "king",
    }
}

/// Демонстрационная партия: компьютер играет сам с собой на стартовом экране.
/// Демонстрация на стартовом экране: те же правила, что у игрока.
///
/// Правила и природу берём из `game` (`carry_rules`) — ровно те, что сейчас
/// выбраны в настройках: длины фаз и режим смены, правила шашек, «Ловушки»,
/// таймер хода. Поэтому лобби выглядит так же, как будет идти партия.
/// Поменяли настройки — `App::fresh_demo`/`App::sync_demo` пересоберут демо.
fn lobby_demo_game(game: &Game) -> Game {
    // Демонстрация играет в той же природе, что выбрана в настройках:
    // в режиме «только шашки» на стартовом экране тоже шашечная позиция.
    let mut g = Game::new_nature(20.0, game.nature);
    carry_rules(game, &mut g);
    // Случайные длительности фаз в автосмене — свои у каждой демонстрации.
    g.seed_rng(lobby_demo_seed());
    g.refresh_phase_timer();
    g
}

/// Случайное зерно: каждая демонстрация складывается по-своему.
fn lobby_demo_seed() -> u64 {
    web_time::SystemTime::now()
        .duration_since(web_time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0x9E37_79B9_7F4A_7C15)
}

/// Позиция «в разгаре» для снимка стартового экрана: несколько ходов подряд
/// по тем же правилам, что и у игрока.
fn lobby_demo_preset(game: &Game, plies: usize) -> Game {
    let mut g = lobby_demo_game(game);
    let mut seed = 0x1234_5678_9ABC_DEF0u64;
    for _ in 0..plies {
        let moves = g.all_moves();
        if moves.is_empty() || g.is_over() {
            break;
        }
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let i = ((seed >> 33) as usize) % moves.len();
        g.apply(moves[i]);
        g.settle_twilight();
        demo_auto_promote(&mut g);
    }
    g
}

/// Демо — ИИ против ИИ: превращение пешки решается сразу ферзём (как за
/// компьютером в игре); диалог выбора — только для игрока, поэтому демо не
/// должно ждать выбора и «зависать» на нём.
fn demo_auto_promote(g: &mut Game) {
    if g.pending_promotion.is_some() {
        g.choose_promotion(Kind::Queen);
    }
}

/// Совпадают ли правила демо-партии с правилами игры. Сравниваем всё, что
/// переносит `carry_rules`: код правил (природа, длины, режим смены, правила
/// шашек, «Ловушки», подсказка) плюс два поля, которых в коде правил нет, —
/// `promotion_ends_chain` и `move_timer`. Если разошлись — лобби пересобирает
/// демонстрацию (`App::sync_demo`), чтобы показывать игру с текущими
/// настройками, а не с прежними.
fn demo_rules_match(demo: &Game, game: &Game) -> bool {
    rulecode::Rules::from_game(demo) == rulecode::Rules::from_game(game)
        && demo.promotion_ends_chain == game.promotion_ends_chain
        && demo.move_timer == game.move_timer
}

/// Одна срубленная фигура для показа у доски.
#[derive(Clone, Copy, PartialEq, Debug)]
struct CapturedItem {
    kind: Kind,
    /// Дамка/коронованная: в шашечной фазе рисуется с короной.
    damka: bool,
    /// Камней владельцу: 0 — не дала (мина или король), 1 — простая, 2 — сильная.
    stones: u8,
    /// Снята миной: рисуем перечёркнутый камешек.
    mine: bool,
}

/// Камешек для значка у срубленной фигуры: маленькая шашка цвета владельца
/// (белая — светлая с тёмным ободком, чёрная — тёмная со светлым), как камни
/// на доске.
fn paint_stone_gem(painter: &egui::Painter, c: Pos2, r: f32, side: Side) {
    // Лёгкая тень — как у камней на доске: камешек читается и на фигуре,
    // и на тёмном фоне, даже когда подложки-капсулы нет.
    painter.circle_filled(
        c + Vec2::new(0.0, r * 0.35),
        r * 1.05,
        Color32::from_black_alpha(60),
    );
    match side {
        Side::White => {
            painter.circle_filled(c, r, Color32::from_rgb(242, 236, 224));
            painter.circle_stroke(c, r, Stroke::new(1.0_f32, Color32::from_rgb(50, 44, 58)));
            painter.circle_filled(
                c + Vec2::new(-r * 0.30, -r * 0.30),
                r * 0.34,
                alpha(Color32::WHITE, 0.55),
            );
        }
        Side::Black => {
            painter.circle_filled(c, r, Color32::from_rgb(38, 34, 50));
            painter.circle_stroke(c, r, Stroke::new(1.0_f32, Color32::from_rgb(206, 198, 212)));
            painter.circle_filled(
                c + Vec2::new(-r * 0.30, -r * 0.30),
                r * 0.30,
                alpha(Color32::WHITE, 0.16),
            );
        }
    }
}

/// Срубленные фигуры по сторонам для показа у доски: белые (слева) и чёрные
/// (справа). Внутри группы — по весу: сперва пешки, потом тяжёлые; при
/// равном весе сохраняется порядок взятия. В шашках `kind` — шахматная роль
/// фигуры, поэтому на боку доски она и выглядит фигурой, а не шашкой.
///
/// Источник — `Game::capture_log`: он помнит и обычные взятия, и всех, кого
/// сняли мины, поэтому камешки за вес (1 — простая, 2 — сильная, 0 — мина
/// или король) и перечёркнутые значки считаются точно. `limit` — сколько
/// полуходов показываем (разбор/листание): записи с `ply > limit` не берём.
///
/// Если журнала нет (партию собрали из лога через `raw_apply`), берём
/// `history`: мину узнаём по ходу-камню (`from == to`), вес — по виду
/// фигуры. Дамку по истории от пешки не отличить — у неё будет 1 камешек.
fn captured_views(g: &game::Game, limit: usize) -> (Vec<CapturedItem>, Vec<CapturedItem>) {
    let mut white: Vec<CapturedItem> = Vec::new();
    let mut black: Vec<CapturedItem> = Vec::new();
    if !g.capture_log.is_empty() {
        for n in g.capture_log.iter().filter(|n| n.ply <= limit) {
            let item = CapturedItem {
                kind: n.kind,
                damka: n.damka,
                stones: n.stones,
                mine: n.mine,
            };
            match n.side {
                Side::White => white.push(item),
                Side::Black => black.push(item),
            }
        }
    } else {
        let traps_on = g.go_traps && g.nature == Nature::Hybrid;
        for r in g.history.iter().take(limit.min(g.history.len())) {
            let Some((side, kind)) = r.captured else {
                continue;
            };
            let mine = r.from == r.to;
            let stones = if mine || !traps_on {
                0
            } else {
                traps::stone_value(&game::Piece::new(side, kind))
            };
            let item = CapturedItem {
                kind,
                damka: false,
                stones,
                mine,
            };
            match side {
                Side::White => white.push(item),
                Side::Black => black.push(item),
            }
        }
    }
    // От пешек к тяжёлым: первые столбики — самый частый «улов», тяжёлые
    // фигуры читаются внизу и не отвлекают внимание.
    let by_weight = |a: &CapturedItem, b: &CapturedItem| a.kind.material().cmp(&b.kind.material());
    white.sort_by(by_weight);
    black.sort_by(by_weight);
    (white, black)
}

/// Раскладка срубленных по столбцам (индексы в `list`).
///
/// Пока фигур меньше, чем влезает в один столбец (`rows`), — один столбец,
/// как раньше. Если столбец заполнен доверху — раскладываем в два: в первом
/// только пешки, во втором — сильные фигуры по убыванию ценности (ферзь →
/// ладья → слон/конь; равные — в порядке взятия). Если сильных больше, чем
/// влезает в столбец, — они продолжаются следующими столбцами; так же и
/// пешки, если их вдруг больше `rows`.
fn capture_columns(list: &[CapturedItem], rows: usize) -> Vec<Vec<usize>> {
    let rows = rows.max(1);
    if list.len() < rows {
        return vec![(0..list.len()).collect()];
    }
    let mut pawns: Vec<usize> = Vec::new();
    let mut strong: Vec<usize> = Vec::new();
    for (i, it) in list.iter().enumerate() {
        if it.kind == Kind::Pawn {
            pawns.push(i);
        } else {
            strong.push(i);
        }
    }
    // Сильные — по убыванию ценности; sort_by устойчив, поэтому равные
    // (слон и конь) остаются в порядке взятия.
    strong.sort_by(|a, b| list[*b].kind.material().cmp(&list[*a].kind.material()));
    let mut cols: Vec<Vec<usize>> = Vec::new();
    for ch in pawns.chunks(rows) {
        cols.push(ch.to_vec());
    }
    for ch in strong.chunks(rows) {
        cols.push(ch.to_vec());
    }
    cols
}

/// Папка с картинками фигур: рядом с exe, иначе относительная `pieces`.
///
/// В отличие от звуков, папка не создаётся автоматически: если её нет,
/// используются встроенные текстуры, и пустая папка только путала бы.
fn pieces_dir() -> PathBuf {
    if let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|p| p.to_path_buf()))
    {
        let p = dir.join("pieces");
        if p.is_dir() {
            return p;
        }
    }
    PathBuf::from("pieces")
}

/// Растрирует SVG в RGBA-пиксели. Картинки фигур — векторные, поэтому
/// SVG читается в любом размере без потери качества.
fn rasterize_svg(data: &[u8], target: u32) -> Option<(Vec<u8>, usize, usize)> {
    let opt = resvg::usvg::Options::default();
    let tree = resvg::usvg::Tree::from_data(data, &opt).ok()?;
    let size = tree.size();
    let (w, h) = (size.width(), size.height());
    if !(w > 0.0 && h > 0.0) {
        return None;
    }
    let scale = target as f32 / w.max(h);
    let pw = ((w * scale).round() as u32).max(1);
    let ph = ((h * scale).round() as u32).max(1);
    let mut pixmap = resvg::tiny_skia::Pixmap::new(pw, ph)?;
    let ts = resvg::tiny_skia::Transform::from_scale(pw as f32 / w, ph as f32 / h);
    resvg::render(&tree, ts, &mut pixmap.as_mut());
    let rgba = pixmap.take_demultiplied();
    Some((rgba, pw as usize, ph as usize))
}

/// Встроенный набор фигур «standard» (SVG): в wasm файловой системы нет,
/// поэтому 12 картинок зашиты в сборку. Те же файлы лежат в
/// `packs/standard/pieces/` для десктопа.
#[cfg(target_arch = "wasm32")]
fn embedded_piece_svg(name: &str) -> Option<&'static [u8]> {
    Some(match name {
        "white_king" => include_bytes!("../packs/standard/pieces/white_king.svg").as_slice(),
        "white_queen" => include_bytes!("../packs/standard/pieces/white_queen.svg").as_slice(),
        "white_rook" => include_bytes!("../packs/standard/pieces/white_rook.svg").as_slice(),
        "white_bishop" => include_bytes!("../packs/standard/pieces/white_bishop.svg").as_slice(),
        "white_knight" => include_bytes!("../packs/standard/pieces/white_knight.svg").as_slice(),
        "white_pawn" => include_bytes!("../packs/standard/pieces/white_pawn.svg").as_slice(),
        "black_king" => include_bytes!("../packs/standard/pieces/black_king.svg").as_slice(),
        "black_queen" => include_bytes!("../packs/standard/pieces/black_queen.svg").as_slice(),
        "black_rook" => include_bytes!("../packs/standard/pieces/black_rook.svg").as_slice(),
        "black_bishop" => include_bytes!("../packs/standard/pieces/black_bishop.svg").as_slice(),
        "black_knight" => include_bytes!("../packs/standard/pieces/black_knight.svg").as_slice(),
        "black_pawn" => include_bytes!("../packs/standard/pieces/black_pawn.svg").as_slice(),
        _ => return None,
    })
}

/// Читает картинку фигуры в RGBA: сначала SVG (вектор), затем PNG.
fn read_piece_rgba(
    dir: &std::path::Path,
    name: &str,
    target: u32,
) -> Option<(Vec<u8>, usize, usize)> {
    // В браузере файлов нет: берём зашитый набор «standard».
    #[cfg(target_arch = "wasm32")]
    if let Some(bytes) = embedded_piece_svg(name) {
        if let Some(out) = rasterize_svg(bytes, target) {
            return Some(out);
        }
    }
    let svg_path = dir.join(format!("{name}.svg"));
    if svg_path.is_file() {
        if let Ok(bytes) = std::fs::read(&svg_path) {
            if let Some(out) = rasterize_svg(&bytes, target) {
                return Some(out);
            }
        }
    }
    let png_path = dir.join(format!("{name}.png"));
    let bytes = std::fs::read(&png_path).ok()?;
    let img = image::load_from_memory(&bytes).ok()?.to_rgba8();
    let (w, h) = (img.width() as usize, img.height() as usize);
    Some((img.into_raw(), w, h))
}

/// Затемняет светлую картинку фигуры для чёрной стороны.
///
/// Набору достаточно нарисовать только белый комплект: чёрные фигуры
/// получаются из них затемнением. Средние тона темнеют сильнее, тёмный
/// контур и яркие блики — умереннее, поэтому силуэт и внутренний рисунок
/// остаются читаемыми.
fn darken_rgba(rgba: &mut [u8]) {
    for px in rgba.chunks_exact_mut(4) {
        let lum = (px[0] as u32 * 30 + px[1] as u32 * 59 + px[2] as u32 * 11) / 100;
        let k = if lum > 200 {
            0.50
        } else if lum > 90 {
            0.34
        } else {
            0.55
        };
        px[0] = (px[0] as f32 * k) as u8;
        px[1] = (px[1] as f32 * k) as u8;
        px[2] = (px[2] as f32 * k) as u8;
    }
}

/// Загружает картинку фигуры: сначала пробует `.svg` (вектор), затем `.png`.
fn load_piece_textures(
    ctx: &egui::Context,
    dir: &std::path::Path,
    tag: &str,
    target: u32,
) -> PieceTextures {
    let mut out = PieceTextures::empty();
    // Текстура из готовых RGBA: цвет и белая маска для подсветки.
    let make = |name: &str, rgba: Vec<u8>, w: usize, h: usize| -> PieceArt {
        let color = egui::ColorImage::from_rgba_unmultiplied([w, h], &rgba);
        let color_tex = ctx.load_texture(
            format!("piece_{tag}_{name}"),
            color,
            egui::TextureOptions::LINEAR,
        );
        let mut mask_rgba = rgba;
        for px in mask_rgba.chunks_exact_mut(4) {
            px[0] = 255;
            px[1] = 255;
            px[2] = 255;
        }
        let mask = egui::ColorImage::from_rgba_unmultiplied([w, h], &mask_rgba);
        let mask_tex = ctx.load_texture(
            format!("piece_{tag}_{name}_mask"),
            mask,
            egui::TextureOptions::LINEAR,
        );
        PieceArt {
            color: color_tex,
            mask: mask_tex,
        }
    };
    // Фигура своего цвета; если для чёрных файла нет — берём белую и
    // затемняем, чтобы паку хватило нарисовать только белый комплект.
    let load = |prefix: &str, side: Side, base: &str| -> Option<PieceArt> {
        let name = format!("{prefix}_{base}");
        if let Some((rgba, w, h)) = read_piece_rgba(dir, &name, target) {
            return Some(make(&name, rgba, w, h));
        }
        if side == Side::Black {
            if let Some((mut rgba, w, h)) =
                read_piece_rgba(dir, &format!("white_{base}"), target)
            {
                darken_rgba(&mut rgba);
                return Some(make(&format!("black_{base}_auto"), rgba, w, h));
            }
        }
        None
    };
    for side in [Side::White, Side::Black] {
        let prefix = if side == Side::White { "white" } else { "black" };
        for kind in [
            Kind::Pawn,
            Kind::Knight,
            Kind::Bishop,
            Kind::Rook,
            Kind::Queen,
            Kind::King,
        ] {
            if let Some(art) = load(prefix, side, kind_file(kind)) {
                let arr = match side {
                    Side::White => &mut out.white,
                    Side::Black => &mut out.black,
                };
                arr[kind_index(kind)] = Some(art);
            }
        }
        let i = PieceTextures::side_index(side);
        out.checker[i] = load(prefix, side, "checker");
        out.damka[i] = load(prefix, side, "damka");
        out.royal[i] = load(prefix, side, "royal");
    }
    out
}

/// Папка паков рядом с игрой: `packs/<имя>/{pieces,sounds,music}`.
fn packs_dir() -> PathBuf {
    if let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|p| p.to_path_buf()))
    {
        let p = dir.join("packs");
        if p.is_dir() {
            return p;
        }
    }
    PathBuf::from("packs")
}

/// Пак со стандартным набором фигур: папка `packs/standard`. Он же
/// «Встроенный» в настройках, поэтому в списке наборов не дублируется.
const DEFAULT_PACK: &str = "standard";

/// Пак: папка в packs/ с фигурами, звуками и/или музыкой.
#[derive(Clone)]
struct PackInfo {
    name: String,
    label: String,
    dir: PathBuf,
}

impl PackInfo {
    /// Папка фигур внутри пака, если она есть: отсутствие — штатная ситуация,
    /// тогда берутся картинки из стандартного пака.
    fn pieces(&self) -> Option<PathBuf> {
        let p = self.dir.join("pieces");
        p.is_dir().then_some(p)
    }
    /// Папка звуков внутри пака, если она есть.
    fn sounds(&self) -> Option<PathBuf> {
        let p = self.dir.join("sounds");
        p.is_dir().then_some(p)
    }
    /// Папка музыки внутри пака, если она есть.
    fn music(&self) -> Option<PathBuf> {
        let p = self.dir.join("music");
        p.is_dir().then_some(p)
    }
}

/// Собирает список паков из папки `packs`.
///
/// Пак — это папка с подпапками `pieces`, `sounds`, `music`; пустые папки
/// тоже считаются паком, чтобы можно было заменить только один вид ресурсов.
/// Стандартный набор (`standard`) в список выбора не попадает: он всегда
/// доступен как запасной вариант.
fn discover_packs() -> Vec<PackInfo> {
    let dir = packs_dir();
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut out: Vec<PackInfo> = Vec::new();
    for e in entries.flatten() {
        let path = e.path();
        if !path.is_dir() {
            continue;
        }
        let Some(name) = path
            .file_name()
            .and_then(|n| n.to_str())
            .map(|s| s.to_string())
        else {
            continue;
        };
        let info = PackInfo {
            label: pack_label(&path, &name),
            name,
            dir: path,
        };
        if info.pieces().is_none() && info.sounds().is_none() && info.music().is_none() {
            continue;
        }
        out.push(info);
    }
    out.sort_by(|a, b| a.label.to_lowercase().cmp(&b.label.to_lowercase()));
    out
}

/// Подпись пака: `pack.txt` (строки `name.<язык>=…` или `name=…`),
/// `name.txt` (одна строка), иначе имя папки.
fn pack_label(dir: &std::path::Path, fallback: &str) -> String {
    let lang = i18n::current().code().to_string();
    if let Ok(text) = std::fs::read_to_string(dir.join("pack.txt")) {
        let mut plain: Option<String> = None;
        let mut localized: Option<String> = None;
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some((k, v)) = line.split_once('=') {
                let k = k.trim();
                let v = v.trim();
                if v.is_empty() {
                    continue;
                }
                if k == format!("name.{lang}") {
                    localized = Some(v.to_string());
                } else if k == "name" {
                    plain = Some(v.to_string());
                }
            }
        }
        if let Some(v) = localized.or(plain) {
            return v;
        }
    }
    if let Ok(text) = std::fs::read_to_string(dir.join("name.txt")) {
        if let Some(line) = text.lines().map(|l| l.trim()).find(|l| !l.is_empty()) {
            return line.to_string();
        }
    }
    fallback.to_string()
}

/// Выбор пака по категории: `pieces`, `sounds`, `music` из packs/current.txt.
fn saved_pack(kind: &str) -> Option<String> {
    let text = std::fs::read_to_string(packs_dir().join("current.txt")).ok()?;
    for line in text.lines() {
        if let Some((k, v)) = line.split_once('=') {
            if k.trim() == kind {
                let v = v.trim();
                if !v.is_empty() {
                    return Some(v.to_string());
                }
            }
        }
    }
    None
}

/// Сохраняет выбор пака в `packs/current.txt`, не теряя остальные строки.
///
/// Файл плоский, вида `pieces=standard`: так его можно править руками,
/// а отсутствие строки означает «по умолчанию».
fn save_pack(kind: &str, name: Option<&str>) {
    let path = packs_dir().join("current.txt");
    let _ = std::fs::create_dir_all(packs_dir());
    let mut lines: Vec<String> = Vec::new();
    if let Ok(text) = std::fs::read_to_string(&path) {
        for line in text.lines() {
            if let Some((k, _)) = line.split_once('=') {
                if k.trim() == kind {
                    continue;
                }
            }
            if !line.trim().is_empty() {
                lines.push(line.to_string());
            }
        }
    }
    if let Some(n) = name {
        lines.push(format!("{kind}={n}"));
    }
    let _ = std::fs::write(&path, lines.join("\n"));
}

/// Стандартный набор фигур из пака `packs/standard`. Если папку пакета
/// удалили, остаётся корень pieces/ — так старые сборки не ломаются.
fn standard_pieces_dir(packs: &[PackInfo]) -> PathBuf {
    if let Some(p) = packs
        .iter()
        .find(|p| p.name == DEFAULT_PACK)
        .and_then(|p| p.pieces())
    {
        return p;
    }
    pieces_dir()
}

/// Набор по умолчанию («Встроенный»): свои файлы в корне pieces/ важнее
/// пака, затем идёт стандартный пак.
fn default_pieces_dir(packs: &[PackInfo]) -> PathBuf {
    let root = pieces_dir();
    let has_king =
        |d: &std::path::Path| d.join("white_king.svg").is_file() || d.join("white_king.png").is_file();
    if has_king(&root) {
        return root;
    }
    standard_pieces_dir(packs)
}

/// Каталог фигур набора: сначала пак, потом старая папка в pieces/.
fn preset_dir_for(packs: &[PackInfo], preset: Option<&str>) -> PathBuf {
    if let Some(name) = preset {
        if let Some(p) = packs.iter().find(|p| p.name == name) {
            if let Some(dir) = p.pieces() {
                return dir;
            }
        }
        let legacy = pieces_dir().join(name);
        if legacy.is_dir() {
            return legacy;
        }
    }
    default_pieces_dir(packs)
}

/// Наборы фигур: подпапки в pieces/, где есть хотя бы король.
/// Возвращает (папка, подпись). Подпись берётся из name.txt, иначе — имя папки.
fn available_presets() -> Vec<(String, String)> {
    let dir = pieces_dir();
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut out: Vec<(String, String)> = Vec::new();
    for e in entries.flatten() {
        let path = e.path();
        if !path.is_dir() {
            continue;
        }
        let has = path.join("white_king.svg").is_file()
            || path.join("white_king.png").is_file();
        if !has {
            continue;
        }
        if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
            let label = std::fs::read_to_string(path.join("name.txt"))
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| name.to_string());
            out.push((name.to_string(), label));
        }
    }
    out.sort();
    out
}

/// Все доступные наборы фигур: старые папки в pieces/ плюс паки с фигурами.
fn all_piece_sets(packs: &[PackInfo]) -> Vec<(String, String)> {
    let mut out = available_presets();
    for p in packs {
        if p.name == DEFAULT_PACK {
            continue;
        }
        if p.pieces().is_some() && !out.iter().any(|(d, _)| *d == p.name) {
            out.push((p.name.clone(), p.label.clone()));
        }
    }
    out.sort_by(|a, b| a.1.to_lowercase().cmp(&b.1.to_lowercase()));
    out
}

/// Выбранный набор фигур: пишется в packs/current.txt строкой `pieces=…`
/// (пусто — «Встроенный»). Старый pieces/current.txt читается для
/// совместимости: папки pieces/ в сборке больше нет, но у пользователя
/// с прежней версией она может остаться.
fn saved_preset() -> Option<String> {
    if let Some(name) = saved_pack("pieces") {
        return Some(name);
    }
    let text = std::fs::read_to_string(pieces_dir().join("current.txt")).ok()?;
    let name = text.trim().to_string();
    if name.is_empty() {
        None
    } else {
        Some(name)
    }
}

/// Сохраняет выбранный набор фигур — это тот же пак, только вид `pieces`.
fn save_preset(name: Option<&str>) {
    save_pack("pieces", name);
}

struct Layout {
    full: Rect,
    header: Rect,
    frame: Rect,
    board: Rect,
    panel: Rect,
    cell: f32,
}

impl Layout {
    /// Считает раскладку под текущий размер окна.
    ///
    /// Ширина панели ограничена 304–384 px: уже — не влезает журнал,
    /// шире — доска становится мелкой. Доска всегда квадратная и
    /// ограничена по меньшей из доступных сторон, поэтому при узком окне
    /// растёт отступ, а не искажается клетка.
    fn new(ctx: &egui::Context) -> Self {
        let full = ctx.screen_rect();
        let m = 26.0;
        let header_h = 84.0;
        let panel_w = (full.width() * 0.30).clamp(304.0, 384.0);
        let gap = 24.0;
        let board_area = Rect::from_min_max(
            Pos2::new(full.left() + m, full.top() + header_h),
            Pos2::new(full.right() - m - panel_w - gap, full.bottom() - m),
        );
        let side = board_area.width().min(board_area.height()).max(240.0);
        let frame = Rect::from_center_size(board_area.center(), Vec2::splat(side));
        let board = frame.shrink(16.0);
        let cell = board.width() / 8.0;
        Layout {
            full,
            header: Rect::from_min_max(
                Pos2::new(full.left() + m, full.top()),
                Pos2::new(full.right() - m, full.top() + header_h),
            ),
            frame,
            board,
            panel: Rect::from_min_max(
                Pos2::new(full.right() - m - panel_w, full.top() + header_h),
                Pos2::new(full.right() - m, full.bottom() - m),
            ),
            cell,
        }
    }

    /// Прямоугольник клетки на экране.
    ///
    /// Клетки рисуются снизу вверх: ряд 0 — у нижнего края доски, поэтому
    /// из `y` вычитается `(ряд + 1)`. Без этого белые фигуры оказались бы
    /// наверху, а доска — перевёрнутой относительно правил.
    fn square_rect(&self, sq: Square) -> Rect {
        let x = self.board.left() + sq.0 as f32 * self.cell;
        let y = self.board.bottom() - (sq.1 as f32 + 1.0) * self.cell;
        Rect::from_min_size(Pos2::new(x, y), Vec2::splat(self.cell))
    }

    /// Внутреннее пересечение (7×7) под точкой экрана: ближайшая точка
    /// (i, j) в 1..=7, если до неё не дальше ~0.3 клетки. None — рядом нет
    /// пересечения (клик по центру клетки, краю доски и т.п.).
    ///
    /// Нужно «Ловушкам го»: камни ставятся на пересечениях, а не на клетках.
    fn go_vertex_at(&self, pos: Pos2) -> Option<usize> {
        if !self.board.contains(pos) {
            return None;
        }
        let fx = (pos.x - self.board.left()) / self.cell;
        let fy = (self.board.bottom() - pos.y) / self.cell;
        let i = fx.round() as i32;
        let j = fy.round() as i32;
        if !(1..=7).contains(&i) || !(1..=7).contains(&j) {
            return None;
        }
        let (di, dj) = (fx - i as f32, fy - j as f32);
        if (di * di + dj * dj).sqrt() > 0.30 {
            return None;
        }
        crate::traps::vertex(i as usize, j as usize)
    }

    /// Клетка под точкой экрана, если точка на доске.
    ///
    /// Обратное к `square_rect`. Проверка `contains` обязательна: без неё
    /// клик за пределами доски давал бы отрицательные индексы.
    fn square_at(&self, pos: Pos2) -> Option<Square> {
        if !self.board.contains(pos) {
            return None;
        }
        let f = ((pos.x - self.board.left()) / self.cell).floor() as i32;
        let r = ((self.board.bottom() - pos.y) / self.cell).floor() as i32;
        if (0..8).contains(&f) && (0..8).contains(&r) {
            Some((f as usize, r as usize))
        } else {
            None
        }
    }
}

/// Что показывает кнопка «Показать» на странице правил.
/// Один шаг серии взятий.
#[derive(Clone, Copy)]
struct RuleStep {
    from: Square,
    to: Square,
    victim: Square,
}

#[derive(Clone, Copy)]
enum RuleAction {
    /// Анимации нет.
    None,
    /// Ход или взятие: откуда, куда, кого сбивает.
    Move(Square, Square, Option<Square>),
    /// Серия взятий: несколько шагов подряд.
    Chain(&'static [RuleStep]),
    /// Смена природы: фигуры превращаются на ходу.
    Flip,
}

/// Вариант демонстрации на странице (у короля их три).
struct RuleVariant {
    label: &'static str,
    text: &'static str,
    pieces: &'static [(Square, Side, Kind, bool, bool)],
    sources: &'static [Square],
    targets: &'static [Square],
    victims: &'static [Square],
    forced: &'static [Square],
    /// Поля, куда ход запрещён — рисуются перечёркнутыми.
    blocked: &'static [Square],
    promote: bool,
    allow_dots: &'static [(usize, usize)],
    deny_dots: &'static [(usize, usize)],
    action: RuleAction,
}

/// Сцена для отрисовки: позиция и анимация (страница или её вариант).
#[derive(Clone, Copy)]
struct RuleScene<'a> {
    pieces: &'a [(Square, Side, Kind, bool, bool)],
    sources: &'a [Square],
    targets: &'a [Square],
    victims: &'a [Square],
    forced: &'a [Square],
    blocked: &'a [Square],
    promote: bool,
    allow_dots: &'a [(usize, usize)],
    deny_dots: &'a [(usize, usize)],
    action: RuleAction,
}

/// Страница гида «Правила»: заголовок, короткий текст и позиция-пример.
struct RuleDemo {
    title: &'static str,
    text: &'static str,
    /// (клетка, сторона, фигура, дамка, рисовать как шашку)
    pieces: &'static [(Square, Side, Kind, bool, bool)],
    /// Клетки, откуда идёт ход или бой (обводка).
    sources: &'static [Square],
    /// Клетки-цели (точки).
    targets: &'static [Square],
    /// Клетки со сбитыми фигурами (кружки).
    victims: &'static [Square],
    /// Кто обязан бить — красная пульсация, как в игре.
    forced: &'static [Square],
    /// После хода фигура становится дамкой (коронация).
    promote: bool,
    /// Точки-примеры: куда камень встать может / не может (координаты (i,j) 1..7).
    allow_dots: &'static [(usize, usize)],
    deny_dots: &'static [(usize, usize)],
    /// Что показывает кнопка «Показать».
    action: RuleAction,
    /// Раздел гида: 1 — сумерки, 2 — шахматы, 3 — шашки.
    section: u8,
    /// Дополнительные варианты демонстрации (например, способы взять короля).
    variants: &'static [RuleVariant],
}

const RULE_DEMOS: &[RuleDemo] = &[
    RuleDemo {
        title: "Смена природы",
        section: 1,
        text: "Партия идёт в двух природах: шахматы и шашки. В панели видно, сколько ходов осталось до смены. После последнего хода доска замирает на паузу — это не зависание: природа меняется. Шахматные фигуры становятся шашками; те, что уже были дамками, остаются дамками, а на последнем ряду дамками становятся все фигуры («Дамки: все»); король в шашках остаётся с меткой, и его можно взять. Нажмите «Показать» и посмотрите на доску.",
        pieces: &[
            // белые: весь набор рангов и одна дамка
            ((3, 0), Side::White, Kind::Queen, false, false),
            ((4, 0), Side::White, Kind::King, false, false),
            ((0, 0), Side::White, Kind::Rook, false, false),
            ((6, 0), Side::White, Kind::Knight, false, false),
            ((2, 0), Side::White, Kind::Bishop, false, false),
            ((3, 1), Side::White, Kind::Pawn, false, false),
            ((2, 2), Side::White, Kind::Pawn, true, false),
            ((5, 3), Side::White, Kind::Pawn, false, false),
            // чёрные: тот же набор и дамка
            ((3, 7), Side::Black, Kind::Queen, false, false),
            ((4, 7), Side::Black, Kind::King, false, false),
            ((7, 7), Side::Black, Kind::Rook, false, false),
            ((1, 7), Side::Black, Kind::Knight, false, false),
            ((5, 7), Side::Black, Kind::Bishop, false, false),
            ((4, 6), Side::Black, Kind::Pawn, false, false),
            ((5, 5), Side::Black, Kind::Pawn, true, false),
            ((2, 5), Side::Black, Kind::Pawn, false, false),
        ],
        sources: &[],
        targets: &[],
        victims: &[],
        forced: &[],
        promote: false,
        allow_dots: &[],
        deny_dots: &[],
        action: RuleAction::Flip,
        variants: &[],
    },
    RuleDemo {
        title: "Серия взятий",
        section: 3,
        text: "В шашках взятие обязательно, если оно есть. При «Цепочке: максимум» бить нужно самую длинную серию: красным пульсирует шашка, у которой серия длиннее. Она бьёт одну фигуру, остаётся на новом поле и продолжает — пока есть цель.",
        pieces: &[
            ((2, 2), Side::White, Kind::Pawn, false, true),
            ((5, 2), Side::White, Kind::Pawn, false, true),
            ((1, 3), Side::Black, Kind::Pawn, false, true),
            ((3, 3), Side::Black, Kind::Pawn, false, true),
            ((1, 5), Side::Black, Kind::Pawn, false, true),
        ],
        sources: &[],
        targets: &[],
        victims: &[(1, 3), (3, 3), (1, 5)],
        forced: &[(2, 2)],
        promote: false,
        allow_dots: &[],
        deny_dots: &[],
        action: RuleAction::Chain(&[
            RuleStep {
                from: (2, 2),
                to: (0, 4),
                victim: (1, 3),
            },
            RuleStep {
                from: (0, 4),
                to: (2, 6),
                victim: (1, 5),
            },
        ]),
        variants: &[],
    },
    RuleDemo {
        title: "Король",
        section: 1,
        text: "В шахматах короля не берут — ему ставят мат. В шашках король ходит и бьёт как дамка, но его можно взять, и это сразу поражение. Три способа взять короля — ниже.",
        pieces: &[
            ((2, 2), Side::White, Kind::Pawn, false, true),
            ((1, 3), Side::Black, Kind::King, false, true),
        ],
        sources: &[(2, 2)],
        targets: &[(0, 4)],
        victims: &[(1, 3)],
        forced: &[],
        promote: false,
        allow_dots: &[],
        deny_dots: &[],
        action: RuleAction::Move((2, 2), (0, 4), Some((1, 3))),
        variants: &[
            RuleVariant {
                label: "Прыжок",
                text: "Обычная шашка берёт короля-шашку прыжком через него — так же, как любую другую шашку.",
                pieces: &[
                    ((2, 2), Side::White, Kind::Pawn, false, true),
                    ((1, 3), Side::Black, Kind::King, false, true),
                ],
                sources: &[(2, 2)],
                targets: &[(0, 4)],
                victims: &[(1, 3)],
                forced: &[],
                blocked: &[],
                promote: false,
                allow_dots: &[],
                deny_dots: &[],
                action: RuleAction::Move((2, 2), (0, 4), Some((1, 3))),
            },
            RuleVariant {
                label: "Касание у края",
                text: "Король на крайней линии: прыгать некуда. Дамка (или король) берёт его наступлением на его клетку. Простая шашка так не может.",
                pieces: &[
                    ((7, 0), Side::Black, Kind::King, false, true),
                    ((3, 4), Side::White, Kind::Pawn, true, true),
                ],
                sources: &[(3, 4)],
                targets: &[],
                victims: &[(7, 0)],
                forced: &[],
                blocked: &[],
                promote: false,
                allow_dots: &[],
                deny_dots: &[],
                action: RuleAction::Move((3, 4), (7, 0), Some((7, 0))),
            },
            RuleVariant {
                label: "Защита",
                text: "За королём по диагонали стоит фигура: поле приземления занято, прыжка нет. Наступить простая шашка не может — король под защитой.",
                pieces: &[
                    ((3, 5), Side::White, Kind::Pawn, false, true),
                    ((2, 4), Side::Black, Kind::King, false, true),
                    ((1, 3), Side::Black, Kind::Pawn, false, true),
                ],
                sources: &[(3, 5)],
                targets: &[],
                victims: &[],
                forced: &[],
                blocked: &[(1, 3)],
                promote: false,
                allow_dots: &[],
                deny_dots: &[],
                action: RuleAction::None,
            },
        ],
    },
    RuleDemo {
        title: "Коронация",
        section: 3,
        text: "Шашка ходит и бьёт по диагонали, а дойдя до последнего ряда, становится дамкой: она летит по всей диагонали на любое расстояние. Дамка сохраняет корону и в следующих шашечных фазах. При смене природы на шахматы пешка, ставшая дамкой, становится ферзём — где бы она ни стояла (чип «Пешка-дамка → ферзь»). При смене природы на шашки дамками становятся все фигуры на последнем ряду — настройка «Дамки: все»; пешки — всегда.",
        pieces: &[
            ((1, 6), Side::White, Kind::Pawn, false, true),
            ((6, 1), Side::Black, Kind::Pawn, false, true),
            ((7, 7), Side::Black, Kind::Pawn, false, true),
        ],
        sources: &[(1, 6)],
        targets: &[(0, 7)],
        victims: &[],
        forced: &[],
        promote: true,
        allow_dots: &[],
        deny_dots: &[],
        action: RuleAction::Move((1, 6), (0, 7), None),
        variants: &[],
    },
    RuleDemo {
        title: "Победа и ничья",
        section: 1,
        text: "Победа: король соперника взят или ему мат. Ничья: остались только короли, или двадцать полуходов без взятий при одиноком короле.",
        pieces: &[
            ((4, 0), Side::White, Kind::King, false, false),
            ((4, 7), Side::Black, Kind::King, false, false),
        ],
        sources: &[],
        targets: &[],
        victims: &[],
        forced: &[],
        promote: false,
        allow_dots: &[],
        deny_dots: &[],
        action: RuleAction::None,
        variants: &[],
    },
];


/// Кодирование для ссылки с предзаполнением: пробелы и спецсимволы в проценты.
fn url_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.as_bytes() {
        match *b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                out.push(*b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Ссылка на Google-форму с предзаполненными полями.
/// Возвращает (ссылка, вошёл ли лог в ссылку): длинный лог в URL не влезает,
/// тогда его отправляют через буфер обмена, а в форму вставляют вручную.
fn report_form_url(
    form_url: &str,
    field_message: &str,
    field_log: &str,
    field_email: &str,
    field_meta: &str,
    message: &str,
    mail: &str,
    meta: &str,
    log: Option<&str>,
    limit: usize,
) -> Option<(String, bool)> {
    if form_url.is_empty() {
        return None;
    }
    let mut base = format!("{form_url}?usp=pp_url");
    if !field_message.is_empty() && !message.is_empty() {
        base.push_str(&format!("&entry.{field_message}={}", url_encode(message)));
    }
    if !field_email.is_empty() && !mail.is_empty() {
        base.push_str(&format!("&entry.{field_email}={}", url_encode(mail)));
    }
    if !field_meta.is_empty() && !meta.is_empty() {
        base.push_str(&format!("&entry.{field_meta}={}", url_encode(meta)));
    }
    if !field_log.is_empty() {
        if let Some(log) = log {
            let mut url = base.clone();
            url.push_str(&format!("&entry.{field_log}={}", url_encode(log)));
            if url.len() <= limit {
                return Some((url, true));
            }
        }
    }
    Some((base, false))
}

/// Тело POST-запроса для Google-формы: пары `entry.*` и служебные поля.
/// Пустые значения не отправляем, чтобы форма не считала их заполненными.
fn report_form_body(
    field_message: &str,
    field_log: &str,
    field_email: &str,
    field_meta: &str,
    message: &str,
    log: Option<&str>,
    mail: &str,
    meta: &str,
) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut push = |field: &str, value: &str| {
        if !field.is_empty() && !value.trim().is_empty() {
            parts.push(format!("entry.{field}={}", url_encode(value)));
        }
    };
    push(field_message, message);
    if let Some(log) = log {
        push(field_log, log);
    }
    push(field_email, mail);
    push(field_meta, meta);
    parts.push("fvv=1".to_string());
    parts.push("pageHistory=0".to_string());
    parts.join("&")
}

/// Текст правил (LayoutJob), общий для окна правил и раздела гида.
fn rules_job(width: f32, game: &Game) -> egui::text::LayoutJob {
    let chess_rules = [
        "Ходы классические: пешка, конь, слон, ладья, ферзь, король.",
        "Без рокировки и взятия на проходе — только чистые ходы.",
        "Пешка на последнем ряду становится ферзём; в настройках включается выбор фигуры (по умолчанию он включён).",
        "При переходе в шахматы выбор фигуры (если он включён) предлагается только одной пешке — стороны, чей ход; остальные, в том числе дамка, только что прошедшая цепочкой взятий, сразу становятся ферзями.",
        "Пешка, ставшая дамкой в шашечной фазе, при переходе в шахматы становится ферзём, даже если отошла с последнего ряда. Это чип «Пешка-дамка → ферзь»; выключенный, он возвращает пешку в пешки — тогда ферзём становится только пешка на последнем ряду.",
        "Шах и мат работают: короля нельзя оставить под боем.",
        "Пат не ничья: сумерки сразу продолжают бой.",
    ];
    let checkers_rules = [
        "В этом гибриде простые шашки ходят по диагонали вперёд и назад.",
        "Шашка остаётся на клетках своего цвета.",
        "Можно подставляться под удар, если обязательного взятия нет.",
        "Король в шашках выглядит как шашка с меткой, но ходит и бьёт как дамка. Его можно съесть — это сразу поражение.",
        "Простая шашка берёт короля только прыжком через него — как любую шашку.",
        "Дамка и король берут короля наступлением на его клетку — всегда, а не только на краю, — и могут взять его прыжком, если за королём есть свободное поле. Простая шашка берёт короля только прыжком, поэтому король на краю, за которым нет поля, для неё недосягаем.",
        "Если за королём по диагонали стоит фигура, простая шашка взять его не может: поле приземления занято, а наступить ей нельзя — король под защитой.",
        "Дамки летят по диагонали на любое расстояние.",
        "Бить обязательно; серия взятий продолжается, пока есть цель.",
        "Обязательное взятие можно отключить в настройках.",
        "Иконки на шашках показывают вид фигуры; пешки — без иконок.",
        "Пешка на последнем ряду становится дамкой всегда — и ходом, и при переходе в шашки. Остальные фигуры становятся дамками с настройкой «Дамки: все»; «Дамки: пешки» оставляет коронацию только пешкам.",
        "Дамка сохраняет корону и в следующих шашечных фазах: фигура, ставшая дамкой, остаётся ею, даже если отошла с последнего ряда.",
        "Шашка на последнем ряду становится дамкой и продолжает серию как дамка.",
        "Короля можно съесть и победить.",
        "Обязательный бой действует для всех шашек, кроме короля: он бьёт только по желанию. Если бьёт только король, тихие ходы тоже доступны.",
        "Король под боем может уйти тихим ходом, даже когда есть обязательное взятие другой шашкой, — настройка «Король уходит». Без неё он обязан участвовать в общем бою.",
        "Если застряли оба — сумерки сразу выводят в шахматы.",
    ];
    let shared = [
        "Сумерки — это смена игрового режима: игра идёт по правилам шашек, природа фигур и правила меняются вместе с ними.",
        "Сумерки длятся 1,7 секунды: ходы замирают, фигуры перетекают.",
        "Переход ждёт, пока игрок завершит серию взятий.",
        "Смена фаз не начинается, пока в шашках не решена ясная ситуация: если сторона, чей ход, может съесть короля или короли стоят вплотную, сумерки ждут следующий ход — но не дольше 4 секунд. В шахматах смена шаха не ждёт: если после переворота под шахом оказался только что ходивший король, ход передаётся ему.",
        "Держать сумерки дольше двух ходов подряд нельзя: если смена фаз всё-таки наступила, а короли стоят вплотную, тот, чей ход, забирает чужого короля.",
        "Победа: мат, съеденный король или истребление фигур.",
        "Время шахмат и шашек задаётся отдельно в настройках.",
        "Смена фаз: по времени или по полным ходам — по ходу на каждого.",
        "«Фазу заканчивает начинающий»: фаза по ходам длится 2N−1 полуходов — начинающий делает N ходов, второй N−1 (6/4: шахматы — белые 6, чёрные 5; шашки — чёрные 4, белые 3).",
        "Длина фазы задаётся отдельно для шахмат и шашек — от 2 до 8 полных ходов; счётчик виден в панели, обе стороны знают срок.",
        "В режиме по ходам у каждого хода есть время 10–180 с; по истечении ход переходит противнику.",
        "В шашках король ходит как дамка, но его можно взять — берегите короля до возврата в шахматы.",
        "«Цепочка: максимум» — брать разрешено только самую длинную серию взятий.",
        "Компьютер думает 2–3 с и подсвечивает, какую фигуру берёт.",
        "После партии «Просмотр» показывает ходы по шагам с анимацией.",
        "При мате видны красные линии атак на короля, жёлтые линии фигур, перекрывающих выходы, и список матующих фигур.",
        "С компьютером вы играете белыми или чёрными — выберите чипом «Вы играете»; сложность меняет глубину.",
    ];

    let draw_rules = [
        "Король против короля: после пустого полухода каждого — ничья (если короли не могут взять друг друга).",
        "Одинокий король против короля и ровно одной сильной фигуры (ферзь, ладья, слон, конь; в шашках — дамка) и больше ничего: после 20 полуходов без взятий — ничья, позицию не доиграть.",
    ];

    let chess_col = Color32::from_rgb(232, 179, 106);
    let check_col = Color32::from_rgb(111, 217, 229);
    let shared_col = Color32::from_rgb(150, 142, 162);
    let draw_col = Color32::from_rgb(178, 166, 208);
    let body = Color32::from_rgb(214, 208, 222);

    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = width.max(200.0);
    let classic_rules = game.nature != Nature::Hybrid;
    /// Дописывает строку в LayoutJob с увеличенным межстрочным интервалом.
    ///
    /// Так текст длинных правил дышит и читается легче, чем плотный блок.
    fn push_line(job: &mut egui::text::LayoutJob, line: &str, size: f32, color: Color32) {
        job.append(
            line,
            0.0,
            egui::TextFormat {
                font_id: egui::FontId::proportional(size),
                color,
                // Чуть больше воздуха между строками — длинные правила
                // читаются легче, особенно на испанском и немецком.
                line_height: Some(size * 1.5),
                ..Default::default()
            },
        );
    }
    if classic_rules {
        // Классические режимы: гибридные разделы про сумерки к ним не
        // относятся, поэтому показываем правила выбранного режима — те же
        // строки, что в карточке «Правила партии», с учётом настроек.
        let (heading, col, lines, draw_lines): (&str, Color32, Vec<String>, Vec<String>) =
            if game.nature == Nature::Chess {
                (
                    "КОГДА ФИГУРЫ — ШАХМАТЫ",
                    chess_col,
                    vec![
                        "Мат завершает партию, пат — ничья.".to_string(),
                        if game.promotion_choice {
                            "Превращение пешки: игрок сам выбирает фигуру.".to_string()
                        } else {
                            "Превращение пешки: всегда в ферзя.".to_string()
                        },
                        "Рокировки и взятия на проходе нет — это упрощённые правила XV века."
                            .to_string(),
                        "Ничьих по ФИДЕ нет: только мёртвые позиции.".to_string(),
                    ],
                    draw_rules.iter().map(|s| s.to_string()).collect(),
                )
            } else {
                (
                    "КОГДА ФИГУРЫ — ШАШКИ",
                    check_col,
                    vec![
                        if game.capture_forward_only {
                            "Простые шашки идут только вперёд и бьют только вперёд.".to_string()
                        } else {
                            "Простые шашки идут только вперёд, бьют в любую сторону.".to_string()
                        },
                        match (game.mandatory_capture, game.max_chain) {
                            (true, true) => {
                                "Взятие обязательно; брать можно только самую длинную серию."
                                    .to_string()
                            }
                            (true, false) => {
                                "Взятие обязательно; достаточно любой серии.".to_string()
                            }
                            (false, _) => "Взятие не обязательно.".to_string(),
                        },
                        "Превращение в бою завершает ход: дошла до последнего ряда — стала дамкой."
                            .to_string(),
                        if game.no_move_loss {
                            "Нет хода — поражение; остальные ничьи — по каноническим правилам."
                        } else {
                            "Нет хода — ничья; остальные ничьи — по каноническим правилам."
                        }
                        .to_string(),
                    ],
                    vec![
                        "15 полных ходов (30 полуходов) только дамками без взятий — ничья."
                            .to_string(),
                        "Три дамки против одной и дамка против дамки: после 15 полных ходов без взятий — ничья."
                            .to_string(),
                        "Троекратное повторение позиции — ничья.".to_string(),
                    ],
                )
            };
        push_line(
            &mut job,
            &format!("{}\n", i18n::tr_owned(heading.to_string())),
            14.5,
            col,
        );
        for line in &lines {
            push_line(
                &mut job,
                &format!("• {}\n", i18n::tr_owned(line.clone())),
                12.0,
                body,
            );
        }
        push_line(&mut job, "\n\n", 13.5, body);
        push_line(
            &mut job,
            &format!("{}\n", i18n::tr_owned("НИЧЬИ".to_string())),
            14.5,
            draw_col,
        );
        for line in &draw_lines {
            push_line(
                &mut job,
                &format!("• {}\n", i18n::tr_owned(line.clone())),
                12.0,
                body,
            );
        }
        return job;
    }
    push_line(
        &mut job,
        &format!("{}\n", i18n::tr_owned("КОГДА ФИГУРЫ — ШАХМАТЫ".to_string())),
        14.5,
        chess_col,
    );
    for line in chess_rules {
        push_line(
            &mut job,
            &format!("• {}\n", i18n::tr_owned(line.to_string())),
            13.5,
            body,
        );
    }
    push_line(&mut job, "\n\n", 13.5, body);
    push_line(
        &mut job,
        &format!("{}\n", i18n::tr_owned("КОГДА ФИГУРЫ — ШАШКИ".to_string())),
        14.5,
        check_col,
    );
    for line in checkers_rules {
        push_line(
            &mut job,
            &format!("• {}\n", i18n::tr_owned(line.to_string())),
            13.5,
            body,
        );
    }
    if game.go_traps && game.nature == Nature::Hybrid {
        let mine_rule = match game.mine_mode {
            crate::game::MineMode::All => "Два своих камня на диагонали клетки ловят вышедшую со старта фигуру противника вместе с камнями; король вне ловушек.",
            crate::game::MineMode::AntiDamka => "Два своих камня на диагонали клетки ловят вышедшую со старта фигуру противника: простая шашка гибнет, дамка становится простой шашкой, а король теряет дамку и ходит как обычная шашка.",
            crate::game::MineMode::Detain => "Два своих камня на диагонали клетки — ловушка-задержание: вражеская фигура замирает на заминированной клетке до смены фаз (шашки → шахматы), а камни остаются и ловят всякого, кто попадёт на зону.",
        };
        let go_rules = [
            "Ловушки: камни даёт только обычное взятие — владельцу срубленной фигуры: пешка или шашка — 1, сильная фигура (конь, слон, ладья, ферзь, дамка) — 2. Король и фигура, снятая миной, камней не дают.",
            "Камень ставится в шашечной фазе вместо хода — на свободное пересечение, где вокруг не больше одной фигуры, и только если к точке есть открытый проход от своего края доски (не за стеной фигур соперника).",
            "Стена фигур: сплошной ряд фигур соперника отрезает тыл — за стеной камень не поставить, пока в стене нет щели (пустой клетки). Пример: чёрные пешки стоят на a7–c7 и e7–h7, а d7 пусто (ушла d7–d5) — это стена с щелью d7: белые могут поставить камень на d7 и e7, а через щель — на d8 и e8. За пешками b7/c7 без щели (b8, c8) — нельзя; если бы пешки стояли сплошь a7–h7, нельзя было бы и d8, e8.",
            mine_rule,
        ];
        for line in go_rules {
            push_line(
                &mut job,
                &format!("• {}\n", i18n::tr_owned(line.to_string())),
                12.0,
                body,
            );
        }
    }
    push_line(&mut job, "\n\n", 13.5, body);
    push_line(
        &mut job,
        &format!("{}\n", i18n::tr_owned("СУМЕРКИ".to_string())),
        14.5,
        shared_col,
    );
    for line in shared {
        push_line(
            &mut job,
            &format!("• {}\n", i18n::tr_owned(line.to_string())),
            13.5,
            body,
        );
    }
    push_line(&mut job, "\n\n", 13.5, body);
    push_line(
        &mut job,
        &format!("{}\n", i18n::tr_owned("НИЧЬИ".to_string())),
        14.5,
        draw_col,
    );
    for line in draw_rules {
        push_line(
            &mut job,
            &format!("• {}\n", i18n::tr_owned(line.to_string())),
            13.5,
            body,
        );
    }

    job
}

#[derive(Clone, Copy)]
struct GuideDemo {
    from: Square,
    to: Square,
    victim: Option<Square>,
    t: f32,
}

/// Всё состояние приложения.
///
/// Полей много, но они сгруппированы по смыслу, и это деление важно
/// для чтения кода:
/// - партия и отрисовка: `game`, `piece_tex`, `icon_tex`, `pulse_on`;
/// - экраны и окна: `settings`, `rules`, `journal`, `logs_window`, `guide`,
///   `review`, `final_ply` — активность задаётся флагами, а не переходами;
/// - режим и ИИ: `mode`, `difficulty`, `ai_*`, демонстрационные `demo_*`;
/// - настройки, которые переживают перезапуск: паки, пресеты, шрифт;
/// - служебное: производительность, размеры окна, флаги записи логов.
///
/// Структура не сериализуется целиком: на диск уходят только выбранные
/// паки и пресеты, а партия сохраняется логом и снимком состояния.
pub struct App {
    game: Game,
    time: f32,
    settings: bool,
    settings_rect: Rect,
    piece_tex: PieceTextures,
    /// Иконки фигур для шашек — всегда из стандартного набора,
    /// чтобы смена пресета не меняла шахматные обозначения на шашках.
    icon_tex: PieceTextures,
    /// Пульсация фигур ходящей стороны (по умолчанию включена).
    pulse_on: bool,
    /// Как показывать срубленные фигуры по бокам доски.
    captured_view: CapturedView,
    /// Свой адрес в локальной сети — показываем в окне сети для подключения.
    local_ip: Option<String>,
    /// Сколько кадров уже пробовали подогнать окно под экран.
    fit_tries: u8,
    /// Последний сохранённый снимок настроек: по нему видно, что нужно
    /// записать файл `settings.cfg` (пишем только при изменении).
    settings_last: String,
    /// Сообщение в окне «Логи партий» (например, что лог не открылся).
    logs_msg: String,
    /// Подтверждение копирования в окне журнала: текст и до какого времени
    /// его показывать (в секундах игрового времени).
    journal_msg: String,
    journal_msg_until: f32,
    /// Последний код правил, отправленный в маяк discovery: обновляем,
    /// когда игрок меняет настройки партии, чтобы список «игроки рядом»
    /// у соперника показывал актуальные правила.
    beacon_code: String,
    /// Измеренная высота содержимого сетевого окна: карточка подгоняется
    /// по ней, чтобы низ не обрезался при любом наборе строк.
    net_content_h: f32,
    /// Лёгкий режим: минимум эффектов и ограничение частоты кадров.
    /// Включается сам на программном рендере или принудительно SHATMAT_LITE=1.
    lite: bool,
    /// Замер частоты кадров: один раз пишем в logs/startup.log, чтобы видеть
    /// скорость на слабых машинах (программный рендер и т.п.).
    perf_start: web_time::Instant,
    perf_frames: u32,
    perf_logged: bool,
    /// Выбранный набор фигур (папка в pieces/ или пак) и список доступных.
    piece_preset: Option<String>,
    piece_presets: Vec<(String, String)>,
    /// Паки (фигуры/звуки/музыка) и выбранные наборы звука и музыки.
    packs: Vec<PackInfo>,
    sound_pack: Option<String>,
    music_pack: Option<String>,
    /// Звук победы играет один раз за партию.
    win_sound_played: bool,
    mode: Mode,
    difficulty: Difficulty,
    /// Какой стороной игрок играет против компьютера (чип «Вы играете»):
    /// по умолчанию белыми; компьютер — противоположной (`ai_side`).
    computer_side: Side,
    ai_wait: f32,
    ai_seed: u64,
    ai_preview: Option<Move>,
    ai_preview_phase: Option<Phase>,
    /// Когда запущен фоновый поиск: по нему видно, сколько он уже занял,
    /// чтобы не ждать «поиск + полную паузу», а уложиться в общий бюджет.
    ai_started: Option<web_time::Instant>,
    /// true — сумерки уже были: компьютер ждёт дольше перед ходом.
    ai_after_twilight: bool,
    /// Канал фонового поиска хода: (ход, зерно, отпечаток позиции, код
    /// правил, сложность). Поиск идёт в отдельном потоке, чтобы окно и
    /// анимация не замирали на время расчёта.
    ai_rx: Option<
        std::sync::mpsc::Receiver<(Option<Move>, u64, u64, String, u8)>,
    >,
    /// Пауза после ответа «ходов нет», чтобы не запускать поиск каждый кадр.
    ai_retry: f32,
    /// Демонстрационная партия ИИ против ИИ на стартовом экране.
    demo: Game,
    /// Имя демо-режима из `--demo` (None — обычный запуск): нужно, чтобы
    /// демо-снимки стартового экрана (`lobby`, `lobby_end`) пересобирались
    /// под новые правила, не теряя своей позиции/результата.
    demo_name: Option<String>,
    demo_seed: u64,
    demo_wait: f32,
    demo_rx: Option<std::sync::mpsc::Receiver<Option<Move>>>,
    /// Момент запуска поиска хода демо: из паузы вычитается время поиска
    /// (как `ai_started` в игре), чтобы «сложно» думало дольше, а темп не плыл.
    demo_think_start: Option<web_time::Instant>,
    demo_end_pause: f32,
    /// Пауза перед стартом демонстрации: даём развернуть окно.
    demo_delay: f32,
    /// Повтор финального хода демонстрации после конца партии.
    demo_replay: f32,
    /// Время начала демо-партии, её начальное зерно и признак «лог записан».
    demo_start: Option<String>,
    demo_seed0: u64,
    demo_logged: bool,
    shot: Option<Shot>,
    /// Запуск без игрока (демо, снимки, покадровая съёмка): настройки не
    /// пишем, чтобы прогон скриншотов не оставлял рядом с exe свой
    /// `settings.cfg` — иначе следующие снимки снимаются с чужими правилами.
    scripted: bool,
    frames: u32,
    /// Покадровая съёмка для сайта: `--frames <папка>`.
    frames_dir: Option<PathBuf>,
    frames_want: usize,
    frames_saved: usize,
    frames_busy: bool,
    twilight_sounded: bool,
    replay: f32,
    logging_allowed: bool,
    log_enabled: bool,
    show_checker_icons: bool,
    mate_lines: bool,
    mate_escape: bool,
    /// Карточка «Правила партии» в панели: сводка раскрыта. Сама не
    /// сворачивается — состояние меняет только игрок ссылкой «показать/скрыть».
    rules_open: bool,
    /// Заметки-события (тайм-аут, возврат хода после смены фаз): сколько уже
    /// показано и текст плашки под часами с моментом, до которого она видна.
    note_seen: usize,
    note_flash: String,
    note_flash_until: f32,
    font_faces: Vec<fonts::FontFace>,
    font_index: usize,
    game_start: Option<String>,
    log_written: bool,
    /// Черновик автосохранения идущей партии (путь) и число полуходов,
    /// для которого он уже записан: файл не переписывается каждый кадр.
    log_autosave: Option<PathBuf>,
    log_autosave_ply: Option<usize>,
    last_log: Option<PathBuf>,
    journal: bool,
    journal_rect: Rect,
    journal_text: String,
    /// Введённый код правил (поле в настройках).
    rules_code_input: String,
    /// Сообщение после применения кода: «Применено: …» или «Неверный код».
    rules_code_msg: String,
    review: bool,
    review_saved: Option<Game>,
    /// Сторона каждого полухода в списке просмотра: белые/чёрные.
    review_sides: Vec<Option<Side>>,
    /// Вторая строка статистики: сколько взяли белые и чёрные.
    review_side_stats: String,
    review_ply: usize,
    /// Прокрутка журнала ходов в панели (0 — верх).
    panel_scroll: f32,
    /// Высота области журнала на прошлом кадре: при её изменении (окно
    /// подогналось, карточка правил свернулась) журнал докручивается в конец.
    panel_view_h: f32,
    /// Прокрутка памятки правил в карточке (когда строк больше, чем влезает).
    rules_scroll: f32,
    /// Сколько ходов было на прошлом кадре: новый ход прокручивает к концу.
    panel_seen_moves: usize,
    /// Клик по ходу после партии: полуход, с которого открыть разбор.
    panel_jump: Option<usize>,
    /// Итоговая партия, сохранённая для листания прямо в панели.
    final_saved: Option<Game>,
    /// Полуход, который сейчас показан в листании финальной панели.
    final_ply: Option<usize>,
    /// Единый просмотр уже открыт автоматически в этой партии (после конца
    /// партии); после «Закрыть» повторно сам не открывается.
    /// Окно «Логи партий»: список файлов из папки logs.
    logs_window: bool,
    logs_list: Vec<(PathBuf, String)>,
    logs_scroll: f32,
    logs_rect: Rect,
    /// Партия, к которой вернуться после просмотра чужого лога.
    review_return: Option<Game>,
    /// Сводка по открытому логу: ходы, взятия, смены фаз.
    review_stats: String,
    /// Список ходов для панели просмотра («1.1 e2-e4 · шахматы»).
    review_lines: Vec<String>,
    /// Какие строки — первые ходы новой природы (для подсветки).
    review_switch: Vec<bool>,
    /// Природа каждой строки списка (None — начальная позиция).
    review_phases: Vec<Option<Phase>>,
    /// Показывать в окне логов ещё и демонстрационные партии.
    logs_demo: bool,
    /// Окно «Сообщить о проблеме».
    report_open: bool,
    report_rect: Rect,
    report_text: String,
    report_email: String,
    report_logs: Vec<(PathBuf, String)>,
    /// Индекс выбранного лога в report_logs; None — отправлять без лога.
    report_log: Option<usize>,
    report_consent: bool,
    report_status: String,
    report_scroll: f32,
    /// Текст, который нужно положить в буфер на следующем кадре: при откате
    /// на браузер там оказывается лог — его вставляют в поле «Лог».
    report_copy_pending: Option<String>,
    /// Время, до которого кнопка «Скопировать отчёт» показывает «Скопировано».
    report_copied_until: f32,
    /// Фоновый поток отправки отчёта: код ответа HTTP или ошибка.
    report_send: Option<std::sync::mpsc::Receiver<Result<u32, String>>>,
    /// Идёт отправка: кнопка «Отправить» не срабатывает повторно.
    report_sending: bool,
    /// Заголовок панели в просмотре: итог партии или название лога.
    review_result: String,
    /// Причина окончания партии под заголовком: «мат», «король взят» и т.п.
    review_reason: String,
    guide: bool,
    guide_kind: Kind,
    guide_rect: Rect,
    guide_demo: Option<GuideDemo>,
    guide_checkers: bool,
    guide_damka: bool,
    /// Гид показывает правила, а не отдельные фигуры.
    guide_rules: bool,
    /// Раздел гида: 0 — правила текстом, 1 — шахматы, 2 — шашки, 3 — демо.
    guide_section: usize,
    /// Прогресс демонстрации на странице правил (0..1).
    rule_t: f32,
    /// Какой вариант демонстрации показан на странице.
    rule_variant: usize,
    /// Демонстрация сейчас проигрывается.
    rule_playing: bool,
    /// Страница правил в гиде.
    guide_page: usize,
    started: bool,
    /// Сетевой контекст: обнаружение, активный сеанс, события.
    net: Option<net::Net>,
    /// Запрос на поднятие сети из интерфейса (выполняется в update()).
    net_open_requested: bool,
    /// Автовход в комнату из ссылки `?room=CODE` (только wasm).
    net_auto_join: Option<String>,
    /// Нет связи с сервером игры (Cloudflare): показываем спокойное уведомление.
    net_offline: bool,
    /// Открыто ли окно сети.
    net_window: bool,
    net_rect: Rect,
    /// Ввод адреса или ID соперника.
    net_addr_input: String,
    /// Приветствие — единственное сообщение до начала партии.
    net_greeting: String,
    /// Сообщения чата: (текст, наше, время). Живут 60 секунд, в логи не пишутся.
    net_chat: Vec<(String, bool, web_time::Instant)>,
    net_chat_input: String,
    /// Прокрутка содержимого сетевого окна, когда оно не влезает.
    net_scroll: f32,
    /// Прокрутка и высота содержимого окна настроек (для скроллбара).
    settings_scroll: f32,
    /// Аудит раскладки: доля прокрутки 0..1 (SHATMAT_AUDIT_SCROLL).
    /// Так проверяются нижние части прокручиваемых окон.
    audit_scroll: Option<f32>,
    settings_content_h: f32,
    /// Отображаемый код приглашения (выделяемое поле).
    net_code_view: String,
    /// Реконнект: адрес соперника, признак ожидания продолжения и таймер повтора.
    net_last_addr: Option<std::net::SocketAddr>,
    net_resume: bool,
    net_retry: f32,
    /// Проверка обновлений: фоновый запрос и его состояние.
    update_check: Option<std::sync::mpsc::Receiver<updater::CheckResult>>,
    update_state: updater::UpdateState,
    /// Наша сторона в сетевой партии.
    net_side: Option<Side>,
    /// Мы хост (ждём соперника), а не подключившийся.
    net_is_host: bool,
    /// Хост играет чёрными: по умолчанию хост — белые.
    net_host_black: bool,
    /// Ход, применённый локально, но ещё не отправленный (ждёт превращения).
    net_pending_move: Option<Move>,
    /// Ход соперника, пришедший во время сумерек: применяется после смены фазы.
    net_pending_apply: Option<(Move, Option<Kind>)>,
    /// Правила хоста, применяемые при старте сетевой партии.
    net_rules: Option<rulecode::Rules>,
    /// Обратный отсчёт после потери связи, с.
    net_wait: f32,
    /// Последнее сообщение о состоянии сети в окне.
    net_status: String,
    /// Последнее взятие в сетевой партии: (клетка взявшей фигуры, клетка жертвы).
    net_flash: Option<(Square, Square)>,
    net_flash_t: f32,
    /// Кто поставил паузу — для подписи на доске и в панели.
    pause_side: Option<Side>,
    /// Соперник вышел из игры: партия остановлена, ждать нечего.
    net_left: bool,
    /// Сколько секунд сетевой соперник не делает ход: страховка от зависания.
    net_idle: f32,
    /// Выбранная фигура соперника (он «взял» её в руку) — только отметка, без хода.
    peer_picked: Option<Square>,
    /// Что мы последний раз отправили сопернику как выбор.
    net_pick_sent: Option<Square>,
    /// Галка «Отображение чата в окне Пауза» (сетевой режим).
    net_chat_in_pause: bool,
    /// Фокус в поле чата на паузе — чтобы Space не снимал паузу во время набора.
    pause_chat_focused: bool,
    /// Прокрутка ленты чата на паузе: от низа (0) вверх.
    pause_chat_scroll: f32,
    /// Кеш фоновой текстуры плашки паузы: ключ цветов + сама текстура.
    pause_grad: Option<(u64, egui::TextureHandle)>,
    /// Отсчёт до отправки часов хоста гостю, с.
    net_clock_t: f32,
    /// Демонстрация: прокрутить настройки к низу (для скриншотов).
    demo_scroll_bottom: bool,
    /// Хеш соперника, пришедший раньше отложенного сумерками хода.
    net_pending_hash: Option<u64>,
    /// Режим «по сети» включён в настройках — до этого чип скрыт.
    net_enabled: bool,
    /// Онбординг первого запуска (#15): подсказки уже показаны/закрыты.
    /// false — при следующем запуске в лобби появятся «Первые шаги».
    hints_done: bool,
    /// Сетевые соглашения P1.1: ничья (предложили мы / предлагают нам).
    net_draw_pending: bool,
    net_draw_offer: bool,
    /// Реванш: предложили мы / предлагают нам; смена цвета в предложении.
    net_rematch_pending: bool,
    net_rematch_offer: bool,
    net_rematch_swap: bool,
}

/// Сторона компьютера по стороне игрока: всегда противоположная.
fn ai_side_for(player: Side) -> Side {
    player.other()
}

/// Сторона игрока в сетевой партии: её задаёт хост — по умолчанию он играет
/// белыми, но может уступить белые сопернику. Белые всегда ходят первыми,
/// поэтому при «хост играет чёрными» первый ход делает гость.
fn net_side_for(role: net::Role, host_black: bool) -> Side {
    match (role, host_black) {
        (net::Role::Host, false) | (net::Role::Joiner, true) => Side::White,
        _ => Side::Black,
    }
}

/// Должен ли сейчас ходить компьютер: режим «с компьютером», партия идёт и
/// очередь стороны ИИ (противоположной выбранной игроком).
fn ai_to_move(mode: Mode, started: bool, turn: Side, player: Side) -> bool {
    mode == Mode::Computer && started && turn == ai_side_for(player)
}

impl App {
    /// Создаёт приложение: определяет рендер, грузит ресурсы и состояние.
    ///
    /// Здесь же решается, включать ли лёгкий режим: строка `GL: ...`
    /// пишется в журнал, и если рендерер программный (llvmpipe/swiftshader),
    /// эффекты урезаются, а частота кадров ограничивается. Состояние
    /// остальных подсистем (паки, шрифты, сеть, звук) собирается тут же,
    /// чтобы в `update` не было ленивых инициализаций.
    fn new(
        cc: &eframe::CreationContext<'_>,
        shot: Option<PathBuf>,
        demo: Option<String>,
        frames: Option<(PathBuf, usize)>,
    ) -> Self {
        if let Some(gl) = cc.gl.as_ref() {
            unsafe {
                use eframe::glow::{self, HasContext};
                let version = gl.get_parameter_string(glow::VERSION);
                let renderer = gl.get_parameter_string(glow::RENDERER);
                logging::startup(&format!("GL: {version} / {renderer}"));
                // Программный OpenGL (Mesa llvmpipe, swiftshader) — тоже
                // медленный, ему нужен лёгкий режим.
                let low = renderer.to_ascii_lowercase();
                if ["llvmpipe", "softpipe", "swiftshader", "basic render"]
                    .iter()
                    .any(|m| low.contains(m))
                {
                    SOFTWARE_RENDER.store(true, std::sync::atomic::Ordering::SeqCst);
                }
            }
        }
        let mut style = (*cc.egui_ctx.style()).clone();
        style.animation_time = 0.16;
        style.visuals = egui::Visuals::dark();
        cc.egui_ctx.set_style(style);

        let mut game = initial_game();
        let demo_game = if demo.as_deref() == Some("journal") {
            Some("win")
        } else {
            demo.as_deref()
        };
        apply_demo(&mut game, demo_game);
        // Демо-партия — по текущим правилам игры (та же природа и правила):
        // лобби показывает игру с настройками, а не с заводскими правилами.
        let lobby_demo = if demo.as_deref() == Some("lobby") {
            lobby_demo_preset(&game, 16)
        } else {
            lobby_demo_game(&game)
        };
        let settings_open = matches!(
            demo.as_deref(),
            Some("settings") | Some("settings_times") | Some("settings_auto") | Some("settings_moves")
        );
        let packs = discover_packs();
        let piece_presets = all_piece_sets(&packs);
        let piece_preset = saved_preset().filter(|n| piece_presets.iter().any(|(d, _)| d == n));
        let sound_pack = saved_pack("sounds")
            .filter(|n| packs.iter().any(|p| p.name == *n && p.sounds().is_some()));
        let music_pack = saved_pack("music")
            .filter(|n| packs.iter().any(|p| p.name == *n && p.music().is_some()));
        // Первый запуск: фиксируем текущий выбор паков в `packs/current.txt`,
        // чтобы файл существовал и его можно было править руками.
        if !packs_dir().join("current.txt").exists() {
            save_pack("pieces", piece_preset.as_deref());
            save_pack("sounds", sound_pack.as_deref());
            save_pack("music", music_pack.as_deref());
        }
        if let Some(dir) = sound_pack
            .as_ref()
            .and_then(|n| packs.iter().find(|p| p.name == *n))
            .and_then(|p| p.sounds())
        {
            sound::set_sounds_root(Some(dir));
        }
        if let Some(dir) = music_pack
            .as_ref()
            .and_then(|n| packs.iter().find(|p| p.name == *n))
            .and_then(|p| p.music())
        {
            music::set_music_root(Some(dir));
        }
        let piece_tex = load_piece_textures(
            &cc.egui_ctx,
            &preset_dir_for(&packs, piece_preset.as_deref()),
            piece_preset.as_deref().unwrap_or("builtin"),
            512,
        );
        // Иконки на шашках берём из стандартного набора (пак standard),
        // чтобы они не зависели от выбранного пользователем набора.
        let icon_tex = load_piece_textures(
            &cc.egui_ctx,
            &standard_pieces_dir(&packs),
            "stdicons",
            128,
        );
        let font_faces = fonts::load();
        let font_index = 0;
        fonts::apply(&cc.egui_ctx, &font_faces, font_index);
        sound::prepare();
        // Музыка по умолчанию выключена; включается в настройках.
        let logging_allowed = shot.is_none() && demo.is_none();
        let game_start = None;
        let lite = software_render()
            || std::env::var("SHATMAT_LITE")
                .map(|v| v.trim() == "1")
                .unwrap_or(false);
        logging::startup(if lite {
            "лёгкий режим: включён (без тяжёлых эффектов)"
        } else {
            "лёгкий режим: выключен"
        });

        let mut app = App {
            game,
            time: 0.0,
            settings: settings_open,
            settings_rect: Rect::NOTHING,
            piece_tex,
            icon_tex,
            pulse_on: true,
            captured_view: CapturedView::BlackLeft,
            local_ip: net::local_ip().map(|ip| ip.to_string()),
            fit_tries: 0,
            settings_last: String::new(),
        logs_msg: String::new(),
        journal_msg: String::new(),
        journal_msg_until: 0.0,
        beacon_code: String::new(),
        net_content_h: 0.0,
            lite,
            perf_start: web_time::Instant::now(),
            perf_frames: 0,
            perf_logged: false,
            piece_preset,
            piece_presets,
            packs,
            sound_pack,
            music_pack,
            win_sound_played: false,
            // По умолчанию играем против компьютера; демо-сценарии
            // остаются за двумя людьми, чтобы не мешать показам.
            mode: if demo.is_some() {
                Mode::Hotseat
            } else {
                Mode::Computer
            },
            difficulty: Difficulty::Medium,
            computer_side: Side::White,
            ai_wait: 0.6,
            ai_seed: 0x9E37_79B9_7F4A_7C15,
            ai_preview: None,
            ai_preview_phase: None,
            ai_started: None,
            ai_after_twilight: false,
            ai_rx: None,
            ai_retry: 0.0,
            demo: lobby_demo,
            demo_seed: lobby_demo_seed(),
            demo_name: demo.clone(),
            demo_wait: 0.7,
            demo_rx: None,
            demo_think_start: None,
            demo_end_pause: 0.0,
            demo_delay: 3.0,
            demo_replay: 0.0,
            demo_start: None,
            demo_seed0: 0,
            demo_logged: false,
            scripted: shot.is_some() || demo.is_some() || frames.is_some(),
            shot: shot.map(|path| Shot {
                path,
                requested: false,
                saved: false,
            }),
            frames: 0,
            frames_dir: frames.as_ref().map(|f| f.0.clone()),
            frames_want: frames.as_ref().map(|f| f.1).unwrap_or(40),
            frames_saved: 0,
            frames_busy: false,
            twilight_sounded: false,
            replay: 0.0,
            logging_allowed,
            log_enabled: true,
            show_checker_icons: true,
            mate_lines: true,
            mate_escape: true,
            // В лобби памятка по умолчанию свёрнута: главное — журнал
            // демонстрации, часы и счётчик смены фаз; раскрыть — «показать».
            // В демо-снимках (кроме лобби) оставляем раскрытой, как было.
            rules_open: match demo.as_deref() {
                Some(d) if d.starts_with("lobby") => false,
                Some(_) => true,
                None => false,
            },
            note_seen: 0,
            note_flash: String::new(),
            note_flash_until: 0.0,
            font_faces,
            font_index,
            game_start,
            log_written: false,
            log_autosave: None,
            log_autosave_ply: None,
            last_log: None,
            journal: false,
            journal_rect: Rect::NOTHING,
            journal_text: String::new(),
            rules_code_input: String::new(),
            rules_code_msg: String::new(),
            review: false,
            review_saved: None,
            review_sides: Vec::new(),
            review_side_stats: String::new(),
            review_ply: 0,
            panel_scroll: 0.0,
            panel_view_h: 0.0,
            rules_scroll: 0.0,
            panel_seen_moves: 0,
            panel_jump: None,
            final_saved: None,
            final_ply: None,
            logs_window: false,
            logs_list: Vec::new(),
            logs_scroll: 0.0,
            logs_rect: Rect::NOTHING,
            review_return: None,
            review_stats: String::new(),
            review_lines: Vec::new(),
            review_switch: Vec::new(),
            review_phases: Vec::new(),
            logs_demo: false,
            report_open: false,
            report_rect: Rect::NOTHING,
            report_text: String::new(),
            report_email: String::new(),
            report_logs: Vec::new(),
            report_log: None,
            report_consent: false,
            report_status: String::new(),
            report_scroll: 0.0,
            report_copy_pending: None,
            report_copied_until: 0.0,
            report_send: None,
            report_sending: false,
            review_result: String::new(),
            review_reason: String::new(),
            guide: false,
            guide_kind: Kind::Pawn,
            guide_rect: Rect::NOTHING,
            guide_demo: None,
            guide_checkers: false,
            guide_damka: false,
            guide_rules: false,
            guide_section: 0,
            rule_t: 0.0,
            rule_variant: 0,
            rule_playing: false,
            guide_page: 0,
            // `hints` — та же лобби-сцена (с демонстрацией ИИ), только с
            // карточкой «Первые шаги» поверх (онбординг #15).
            started: demo.is_some()
                && !demo
                    .as_deref()
                    .map(|d| d.starts_with("lobby") || d == "hints")
                    .unwrap_or(false),
            // --- Сеть ---
            // Снимок окна сети требует живого сокета: в демо поднимаем сразу.
    net: if demo.as_deref() == Some("net") {
        net::Net::new()
    } else {
        None
    },
    net_open_requested: false,
            net_auto_join: None,
            net_offline: false,
            net_window: demo.as_deref() == Some("net"),
            net_rect: Rect::NOTHING,
            net_addr_input: String::new(),
            net_greeting: String::new(),
            net_chat: Vec::new(),
            net_chat_input: String::new(),
    net_scroll: 0.0,
    settings_scroll: 0.0,
    audit_scroll: std::env::var("SHATMAT_AUDIT_SCROLL")
        .ok()
        .and_then(|v| v.parse::<f32>().ok())
        .map(|v| v.clamp(0.0, 1.0)),
    settings_content_h: 0.0,
    net_code_view: String::new(),
    net_last_addr: None,
    net_resume: false,
    net_retry: 0.0,
    update_check: None,
    update_state: updater::UpdateState::Idle,
            net_side: None,
            net_is_host: false,
            net_host_black: false,
            net_pending_move: None,
            net_pending_apply: None,
            net_rules: None,
            net_wait: 0.0,
            net_status: String::new(),
            net_flash: None,
            net_flash_t: 0.0,
            pause_side: None,
            net_left: false,
        net_idle: 0.0,
            peer_picked: None,
            net_pick_sent: None,
            net_chat_in_pause: false,
            pause_chat_focused: false,
            pause_chat_scroll: 0.0,
            pause_grad: None,
            net_clock_t: 0.0,
            demo_scroll_bottom: false,
            net_pending_hash: None,
            net_enabled: matches!(demo.as_deref(), Some("net") | Some("lobby_net")),
            hints_done: false,
            net_draw_pending: false,
            net_draw_offer: false,
            net_rematch_pending: false,
            net_rematch_offer: false,
            net_rematch_swap: false,
        };
        // Демонстрация: запоминаем стартовое зерно — по нему партия
        // воспроизводится один в один.
        app.demo_seed0 = app.demo_seed;
        app.demo_start = Some(logging::now_string());
        if demo.as_deref() == Some("report") {
            // Скриншоты: окно отправки логов (форма отчёта о проблеме).
            app.report_open = true;
        }
        if demo.as_deref() == Some("journal") {
            app.journal_text = app.build_journal_text();
            app.journal = true;
        }
        if demo.as_deref() == Some("lobby_end") {
            // Демо-финал: проверка логов демонстрации и вида законченной партии.
            app.demo.status = game::Status::Win {
                side: Side::White,
                reason: "мат".into(),
            };
            app.demo_delay = 0.0;
        }
        if demo.as_deref() == Some("review") {
            app.start_review();
        }
        if matches!(demo.as_deref(), Some("guide") | Some("rules")) {
            app.guide = true;
            app.guide_kind = Kind::Pawn;
            app.guide_checkers = false;
            app.guide_damka = false;
            app.guide_demo = None;
        }
        if demo.as_deref() == Some("guide_chess") {
            // Скриншоты: гид сразу на вкладке «Шахматы» с доской.
            app.guide = true;
            app.guide_section = 2;
            app.guide_checkers = false;
            app.guide_kind = Kind::Pawn;
            app.guide_demo = None;
        }
        if demo.as_deref() == Some("guide_shashki") {
            app.guide = true;
            app.guide_section = 3;
            app.guide_checkers = true;
            app.guide_kind = Kind::Pawn;
            app.guide_demo = None;
        }
        if demo.as_deref() == Some("panelend") {
            // Скриншот: послеигровая панель с журналом ходов.
            app.started = true;
            for _ in 0..14 {
                if app.game.is_over() {
                    break;
                }
                if let Some(mv) = app.game.all_moves().first().copied() {
                    app.game.apply(mv);
                }
            }
            app.game.status = game::Status::Win {
                side: Side::Black,
                reason: "король взят".to_string(),
            };
        }
        if demo.as_deref() == Some("pause") {
            app.started = true;
            app.game.paused = true;
            app.pause_side = Some(Side::Black);
            app.mode = Mode::Network;
        }
        if demo.as_deref() == Some("left") {
            app.started = true;
            app.game.paused = true;
            app.net_left = true;
        }
        if demo.as_deref() == Some("pausechat") {
            app.started = true;
            app.mode = Mode::Network;
            app.net_chat_in_pause = true;
            app.game.paused = true;
            app.pause_side = Some(Side::Black);
            app.peer_picked = Some((2, 7));
            let now = web_time::Instant::now();
            app.net_chat = vec![
                ("отойду на минуту, поставь паузу".to_string(), false, now),
                ("ок, поставил".to_string(), true, now),
                (
                    "как думаешь, что лучше — развивать коня или сразу давить пешкой на ферзевом фланге?".to_string(),
                    false,
                    now,
                ),
                ("давай сначала коня, потом посмотрим".to_string(), true, now),
                ("хорошо".to_string(), false, now),
            ];
        }
        if matches!(
            demo.as_deref(),
            Some("settings_net") | Some("settings_net_bottom")
        ) {
            app.settings = true;
            app.net_enabled = true;
            app.net_chat_in_pause = true;
            app.demo_scroll_bottom = demo.as_deref() == Some("settings_net_bottom");
        }
        if demo.as_deref() == Some("traps_hidden") {
            // Кадр «Ловушки соперника: скрыты» — как в игре с компьютером:
            // человек играет белыми. `started` остаётся false (демо-позиция),
            // поэтому ИИ не ходит и доска показывает `demo`.
            app.mode = Mode::Computer;
            app.computer_side = Side::White;
        }
        if demo.as_deref() == Some("guide_inter") {
            // Скриншоты: интерактивный гид с демонстрацией смены природы.
            app.guide = true;
            app.guide_section = 1;
            app.guide_rules = false;
            app.guide_kind = Kind::Pawn;
            app.guide_demo = None;
        }
        if demo.as_deref() == Some("guide_checkers") {
            app.guide = true;
            app.guide_section = 3;
            app.guide_kind = Kind::Pawn;
            app.guide_checkers = true;
            app.guide_damka = false;
            app.guide_demo = None;
        }
        app
    }

    /// Горячие клавиши: пауза, новая партия, гид, настройки, просмотр.
    ///
    /// Обрабатывается раньше мыши, потому что клавиши должны работать и без
    /// наведения. Пока открыт отчёт или идёт набор текста, все игровые
    /// комбинации молчат: иначе буквы попадали бы в игру вместо поля.
    fn handle_keys(&mut self, ctx: &egui::Context) {
        // Пока открыт отчёт, клавиши игры молчат: иначе набор текста в форме
        // ставит игру на паузу и открывает окна.
        if self.report_open {
            return;
        }
        // Идёт набор текста (чат на паузе, поля окон): игровые горячие клавиши
        // молчат — иначе пробел снимал бы паузу, «R» начинал партию, «H» открывал
        // гид прямо во время набора.
        let typing = self.pause_chat_focused || ctx.wants_keyboard_input();
        // После партии стрелки и WASD листают её прямо в панели итога:
        // влево/вверх (A, W) — назад, вправо/вниз (D, S) — вперёд,
        // Home/End — к началу/концу, Esc — выйти из листания к итогу.
        // Проверяем это ДО `wants_keyboard_input()`: в панели итога нет
        // текстовых полей, а фокус, оставшийся на каком-нибудь виджете,
        // не должен глушить листание (жалоба: клавиши не работали).
        if self.game.is_over()
            && self.started
            && !self.review
            && !self.settings
            && !self.journal
            && !self.guide
            && !self.logs_window
            && !self.net_window
        {
            let back = ctx.input(|i| {
                i.key_pressed(egui::Key::ArrowLeft)
                    || i.key_pressed(egui::Key::A)
                    || i.key_pressed(egui::Key::ArrowUp)
                    || i.key_pressed(egui::Key::W)
            });
            let forward = ctx.input(|i| {
                i.key_pressed(egui::Key::ArrowRight)
                    || i.key_pressed(egui::Key::D)
                    || i.key_pressed(egui::Key::ArrowDown)
                    || i.key_pressed(egui::Key::S)
            });
            let home = ctx.input(|i| i.key_pressed(egui::Key::Home));
            let end = ctx.input(|i| i.key_pressed(egui::Key::End));
            let esc = ctx.input(|i| i.key_pressed(egui::Key::Escape));
            if esc && self.final_ply.is_some() {
                self.exit_final_view();
                return;
            }
            if back || forward || home || end {
                let max = if self.final_ply.is_some() {
                    self.final_max()
                } else {
                    self.game.snapshots.len().saturating_sub(1)
                };
                let cur_ply = self.final_ply.unwrap_or(max);
                let next = if home {
                    0
                } else if end {
                    max
                } else if back {
                    cur_ply.saturating_sub(1)
                } else {
                    (cur_ply + 1).min(max)
                };
                if next != cur_ply {
                    self.set_final_ply(next);
                }
                return;
            }
        }
        // Пока текст набирают в поле (чат, приветствие, код правил), горячие
        // клавиши игры молчат: иначе «h» открывает гид, «r» начинает партию,
        // а пробел ставит паузу прямо во время набора.
        if ctx.wants_keyboard_input() {
            return;
        }
        if self.review {
            // Стрелки листают партию: влево/вверх — назад, вправо/вниз —
            // вперёд; Home/End — к началу и к концу, Esc — закрыть.
            // Стрелки и WASD: влево/вверх (A, W) — назад,
            // вправо/вниз (D, S) — вперёд.
            let back = ctx.input(|i| {
                i.key_pressed(egui::Key::ArrowLeft)
                    || i.key_pressed(egui::Key::ArrowUp)
                    || i.key_pressed(egui::Key::A)
                    || i.key_pressed(egui::Key::W)
            });
            let forward = ctx.input(|i| {
                i.key_pressed(egui::Key::ArrowRight)
                    || i.key_pressed(egui::Key::ArrowDown)
                    || i.key_pressed(egui::Key::D)
                    || i.key_pressed(egui::Key::S)
            });
            let home = ctx.input(|i| i.key_pressed(egui::Key::Home));
            let end = ctx.input(|i| i.key_pressed(egui::Key::End));
            let esc = ctx.input(|i| i.key_pressed(egui::Key::Escape));
            let max_ply = self
                .review_saved
                .as_ref()
                .map(|g| g.snapshots.len().saturating_sub(1))
                .unwrap_or(0);
            if esc {
                self.exit_review();
                return;
            }
            if home && self.review_ply > 0 {
                self.set_review_ply(0);
            }
            if end && self.review_ply < max_ply {
                self.set_review_ply(max_ply);
            }
            if back && self.review_ply > 0 {
                self.set_review_ply(self.review_ply - 1);
            }
            if forward && self.review_ply < max_ply {
                self.set_review_ply(self.review_ply + 1);
            }
            return;
        }
        if self.guide {
            if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.guide = false;
            }
            return;
        }
        if !self.started {
            let (space, enter, h, esc) = ctx.input(|i| {
                (
                    i.key_pressed(egui::Key::Space),
                    i.key_pressed(egui::Key::Enter),
                    i.key_pressed(egui::Key::H) || i.key_pressed(egui::Key::Questionmark),
                    i.key_pressed(egui::Key::Escape),
                )
            });
            if esc {
                if self.journal {
                    self.journal = false;
                } else if self.net_window {
                    self.net_window = false;
                } else if self.settings {
                    self.settings = false;
                }
            }
            if !self.settings && !self.journal && !self.net_window && !typing {
                if space || enter {
                    self.start_game();
                    return;
                }
                if h {
                    // В лобби H открывает тот же гид, что и кнопка «Правила»
                    // (раньше здесь было отдельное текстовое окно правил).
                    self.guide = true;
                    self.guide_section = 0;
                    self.guide_rules = false;
                    self.guide_demo = None;
                }
            }
            return;
        }
        let (space, r, h, esc) = ctx.input(|i| {
            (
                i.key_pressed(egui::Key::Space),
                i.key_pressed(egui::Key::R),
                i.key_pressed(egui::Key::H) || i.key_pressed(egui::Key::Questionmark),
                i.key_pressed(egui::Key::Escape),
            )
        });
        if esc {
            if self.journal {
                self.journal = false;
            } else if self.net_window {
                self.net_window = false;
            } else if self.settings {
                self.settings = false;
            } else {
                self.game.deselect();
            }
        }
        let dialog_open = self.settings
            || self.journal
            || self.net_window
            || self.logs_window
            || self.report_open;
        if h && !dialog_open && !typing {
            if self.guide {
                self.guide = false;
            } else {
                self.guide = true;
                self.guide_section = 0;
                self.guide_rules = false;
                self.guide_demo = None;
            }
        }
        // Space не должен снимать паузу, пока печатают в чате на паузе.
        let typing_chat = self.game.paused
            && self.mode == Mode::Network
            && self.net_chat_in_pause
            && self.pause_chat_focused;
        if space && !typing_chat && !typing && !self.settings && !self.journal && !self.net_window {
            self.net_set_pause(!self.game.paused);
        }
        if r && !dialog_open && !typing {
            self.new_game();
        }
    }


    /// Автосохранение лога идущей партии: после каждого хода (и смены
    /// полухода) пишем черновик `logs/game-autosave-<начало>.txt` атомарно
    /// — tmp → rename. Так партия переживает аварийное закрытие: черновик
    /// остаётся на диске. При обычном конце `finalize_log` пишет полный лог
    /// и удаляет черновик. Файл один и тот же; переписываем только когда
    /// изменилось число полуходов (иначе — каждый кадр).
    fn autosave_log(&mut self) {
        if !self.started || self.review || !self.logging_allowed || !self.log_enabled {
            return;
        }
        if self.game.is_over() || self.log_written {
            return;
        }
        let Some(start) = self.game_start.clone() else {
            return;
        };
        let ply = self.game.history.len();
        if self.log_autosave_ply == Some(ply) {
            return;
        }
        let mode = self.mode_label();
        if let Some(path) = logging::write_autosave_log(&self.game, &start, &mode) {
            self.log_autosave = Some(path);
        }
        // Даже если запись не удалась (диск, права), не повторяем её каждый
        // кадр: следующая попытка — после очередного хода.
        self.log_autosave_ply = Some(ply);
    }

    /// Записывает лог партии один раз, если логирование включено.
    ///
    /// `interrupted` непустой означает «партия не доиграна»: так в лог
    /// попадает «прервана (новая партия)» вместо результата. Флаг
    /// `log_written` не даёт записать один и тот же лог дважды — функция
    /// вызывается и при завершении, и при выходе из приложения.
    fn finalize_log(&mut self, interrupted: &str) {
        // Черновик автосохранения больше не нужен: партия сейчас записана
        // полным логом (или запись выключена) — удаляем его в любом случае.
        if let Some(p) = self.log_autosave.take() {
            let _ = std::fs::remove_file(p);
        }
        self.log_autosave_ply = None;
        if !self.logging_allowed || !self.log_enabled || self.log_written {
            return;
        }
        let Some(start) = self.game_start.clone() else {
            return;
        };
        let result = if !interrupted.is_empty() {
            interrupted.to_string()
        } else {
            match &self.game.status {
                game::Status::Win { side, reason } => i18n::logf(
                    "победа {side} — {reason}",
                    &[("side", side.name_log_lower()), ("reason", &i18n::log_owned(reason.clone()))],
                ),
                game::Status::Draw { reason } => i18n::logf(
                    "ничья — {reason}",
                    &[("reason", &i18n::log_owned(reason.clone()))],
                ),
                _ => i18n::log("не завершена").to_string(),
            }
        };
        let mode = self.mode_label();
        if let Some(path) = logging::write_game_log(&self.game, &start, &mode, &result) {
            self.last_log = Some(path);
        }
        self.log_written = true;
        self.game_start = None;
    }

    /// Режим партии словами для журнала: «вдвоём», «с компьютером (средне)»,
    /// «по сети».
    fn mode_label(&self) -> String {
        match self.mode {
            Mode::Hotseat => i18n::log("вдвоём").to_string(),
            Mode::Computer => {
                // Цвет компьютера в шапке лога: сила белых и чёрных разная,
                // без цвета лог не разложить по сторонам.
                let side = if self.computer_side == Side::White {
                    i18n::log("белые")
                } else {
                    i18n::log("чёрные")
                };
                i18n::logf(
                    "с компьютером ({level}) · компьютер: {side}",
                    &[("level", self.difficulty.label_log()), ("side", side)],
                )
            }
            Mode::Network => i18n::log("по сети").to_string(),
        }
    }

    /// Имя файла для скачиваемого журнала (web).
    #[cfg(target_arch = "wasm32")]
    fn log_download_name(&self) -> String {
        if let Some(p) = &self.last_log {
            if let Some(n) = p.file_name() {
                return n.to_string_lossy().to_string();
            }
        }
        let stamp = logging::now_string().replace(' ', "-").replace(':', "-");
        format!("game-{stamp}.txt")
    }

    /// Скачать журнал партии в браузере (web).
    #[cfg(target_arch = "wasm32")]
    fn download_log(&mut self, text: &str) {
        download_text_file(&self.log_download_name(), text);
    }

    /// Текст журнала для окна «Логи партий».
    ///
    /// Если партия уже записана, читается файл с диска: так в окне видно
    /// ровно то, что уйдёт в отчёт. Иначе лог собирается в памяти тем же
    /// кодом, что и файл, — иначе окно и файл расходились бы.
    fn build_journal_text(&self) -> String {
        if let Some(path) = &self.last_log {
            if let Ok(text) = std::fs::read_to_string(path) {
                return text;
            }
        }
        let start = self
            .game_start
            .clone()
            .unwrap_or_else(|| "—".to_string());
        let end = logging::now_string();
        let result = match &self.game.status {
            game::Status::Win { side, reason } => i18n::logf(
                "победа {side} — {reason}",
                &[("side", side.name_log_lower()), ("reason", &i18n::log_owned(reason.clone()))],
            ),
            _ => i18n::log("не завершена").to_string(),
        };
        logging::format_game_log(
            &self.game,
            &start,
            &end,
            &self.mode_label(),
            &result,
            self.game.seed,
        )
    }

    /// Переход из лобби в партию.
    ///
    /// Сбрасывает флаг проигранного звука победы, снимает паузу и сворачивает
    /// памятку правил: в партии важнее журнал ходов. Отдельный метод, потому
    /// что старт бывает и по кнопке, и по клавише.
    fn start_game(&mut self) {
        if self.started {
            return;
        }
        self.win_sound_played = false;
        self.started = true;
        // Партия началась — подсказки первого запуска больше не нужны.
        self.hints_done = true;
        self.game.paused = false;
        // Памятку правил не сворачиваем: раскрыл её игрок — она остаётся
        // раскрытой и после старта партии (свернуть можно ссылкой «скрыть»).
        if self.logging_allowed && self.log_enabled && self.game_start.is_none() {
            self.game_start = Some(logging::now_string());
            self.log_written = false;
        }
    }

    /// Свежая демо-партия по текущим правилам игры — для стартового экрана.
    ///
    /// Правила и природа берутся из `self.game` (как и в «Новой партии»):
    /// поменяли настройки — лобби показывает игру с новыми правилами, а не с
    /// заводскими. Заодно сбрасываются зерно, лог и паузы демонстрации.
    fn fresh_demo(&mut self) {
        self.demo = lobby_demo_game(&self.game);
        self.demo.move_anim_secs = self.game.move_anim_secs;
        self.demo_seed = lobby_demo_seed();
        self.demo_seed0 = self.demo_seed;
        self.demo_start = Some(logging::now_string());
        self.demo_logged = false;
        self.demo_wait = 0.5;
        self.demo_rx = None;
        self.demo_think_start = None;
        self.demo_end_pause = 0.0;
        self.demo_replay = 0.0;
    }

    /// Догоняет демо-партию за настройками: если правила игры разошлись с
    /// правилами демонстрации, пересобирает её. Так лобби всегда показывает
    /// игру с текущими настройками — и после окна настроек, и после кода
    /// правил, и после смены природы.
    fn sync_demo(&mut self) {
        if !demo_rules_match(&self.demo, &self.game) {
            self.fresh_demo();
        }
    }

    /// Начинает новую партию с текущими настройками.
    ///
    /// В сетевой партии ничего не делает: состояние синхронно у обоих,
    /// и локальная пересборка развела бы стороны. Старая партия при этом
    /// сохраняется в лог как прерванная.
    fn new_game(&mut self) {
        // сетевая партия синхронна — пересоздавать её локально нельзя
        if self.net_active() {
            return;
        }
        self.exit_final_view();
        self.finalize_log("прервана (новая партия)");
        self.win_sound_played = false;
        let smooth = self.game.move_anim_secs;
        let chess_len = self.game.chess_len;
        let nature = self.game.nature;
        // Правила переносим целиком (`carry_rules`): «Новая партия» не сбрасывает
        // настройки. Раньше поля перечислялись поштучно, и длины фаз «по ходам»
        // (`chess_moves`/`checkers_moves`) терялись — партия начиналась с 6/4.
        let old = std::mem::replace(&mut self.game, Game::new_nature(chess_len, nature));
        carry_rules(&old, &mut self.game);
        self.game.seed_rng(random_seed());
        self.game.refresh_phase_timer();
        self.game.move_anim_secs = smooth;
        self.ai_wait = 0.6;
        // Памятку правил не трогаем: если она раскрыта, пусть остаётся
        // раскрытой и после «Новой партии».
        self.ai_preview = None;
        self.ai_preview_phase = None;
        self.ai_started = None;
        self.ai_after_twilight = false;
        self.ai_rx = None;
        self.ai_retry = 0.0;
        self.review = false;
        self.review_saved = None;
        self.review_return = None;
        self.review_ply = 0;
        self.twilight_sounded = false;
        self.replay = 0.0;
        self.note_seen = 0;
        self.note_flash.clear();
        self.note_flash_until = 0.0;
        self.game_start = if self.started && self.logging_allowed {
            Some(logging::now_string())
        } else {
            None
        };
        self.log_written = false;
        self.last_log = None;
        self.journal = false;
        self.journal_text.clear();
        // В лобби «Новая партия» перезапускает демонстрацию: иначе кнопка
        // выглядела бы «мёртвой» — партия ещё не начата, а демо идёт своим
        // чередом. В игре демо не видно, там это ничего не меняет.
        if !self.started {
            self.fresh_demo();
        }
    }

    /// Слепок «что звучало в прошлом кадре»: последний ход и счётчики
    /// взятий. Сравнением с новым слепком решается, какой звук играть,
    /// не заводя отдельного флага на каждое событие.
    fn sound_mark(&self) -> SoundMark {
        SoundMark {
            last_move: self.game.last_move,
            white: self.game.captured_by_white,
            black: self.game.captured_by_black,
        }
    }

    /// Звук подбираем по разнице состояния: взятие важнее обычного хода.
    fn play_sound_since(&self, mark: SoundMark) {
        if self.game.captured_by_white > mark.white || self.game.captured_by_black > mark.black {
            sound::capture();
        } else if self.game.last_move != mark.last_move {
            sound::piece_move();
        }
    }

    /// Демонстрация на стартовом экране: ИИ играет сам с собой, без звука.
    /// Мусор не считаем, пока окно не активно или открыт диалог.
    fn update_demo(&mut self, dt: f32, ctx: &egui::Context) {
        if self.started || self.review || self.guide {
            return;
        }
        // Настройки могли поменять (окно настроек, код правил, природа):
        // демонстрация должна идти по тем же правилам, что и будущая партия.
        self.sync_demo();
        // Первые секунды после запуска демонстрацию не крутим: окно часто
        // открывается не на весь экран, и его успевают развернуть.
        if self.demo_delay > 0.0 {
            self.demo_delay = (self.demo_delay - dt).max(0.0);
            return;
        }
        if self.settings || self.net_window || self.journal {
            return;
        }
        if !ctx.input(|i| i.focused) && self.shot.is_none() {
            return;
        }
        // Скорость демонстрации — та же настройка, что и в партии: один
        // ползунок управляет игрой, демо и разбором.
        self.demo.move_anim_secs = self.game.move_anim_secs;
        self.demo.tick(dt);
        // Демо — ИИ против ИИ: превращение пешки решается сразу ферзём (как
        // за компьютером в игре), иначе демо замерло бы на выборе фигуры.
        demo_auto_promote(&mut self.demo);
        if self.demo.is_over() {
            // Отдельный лог демо-партии: разбирать такие партии так же
            // удобно, как настоящие.
            if !self.demo_logged {
                self.demo_logged = true;
                let code = rulecode::encode(&rulecode::Rules::from_game(&self.demo));
                let start = self
                    .demo_start
                    .clone()
                    .unwrap_or_else(logging::now_string);
                logging::write_demo_log(
                    &self.demo,
                    &start,
                    &code,
                    self.demo_seed0,
                    self.difficulty,
                );
            }
            // Концовку показываем подробнее: последний ход проигрывается
            // дважды (цикл 4 с), и только потом начинается новая партия.
            self.demo_end_pause += dt;
            self.demo_replay += dt;
            if self.demo_end_pause > 8.8 {
                self.fresh_demo();
            }
            return;
        }
        // Пауза сумерек и сам переход: демонстрация, как и игра, ждёт смену
        // природы. Раньше ИИ–ИИ ходил прямо через `apply` (он не смотрит на
        // `twilight_pause`): каждый новый ход сбрасывал счётчик и `wait`
        // паузы, и смена природы могла не наступить вовсе.
        if self.demo.twilight_pause() || self.demo.trans > 0.0 {
            // Недосчитанный ход старой природы больше не годится.
            self.demo_rx = None;
            self.demo_think_start = None;
            self.demo_wait = 0.6;
            return;
        }
        if let Some(rx) = self.demo_rx.take() {
            match rx.try_recv() {
                Ok(mv) => {
                    if let Some(mv) = mv {
                        self.demo.apply(mv);
                        // Превращение пешки в демо решается сразу ферзём.
                        demo_auto_promote(&mut self.demo);
                    }
                    // Концовку (мало фигур) показываем быстрее, чтобы демо
                    // не вязло в мёртвых позициях; шахматная часть при полной
                    // доске — медленнее: позицию надо успеть разглядеть.
                    let pieces = self
                        .demo
                        .board
                        .iter()
                        .flatten()
                        .filter(|c| c.is_some())
                        .count();
                    let base = if pieces <= 6 {
                        0.7
                    } else if self.demo.phase == Phase::Chess {
                        2.4
                    } else {
                        1.1
                    };
                    // Как `App::ai_wait` в игре: из паузы вычитаем время
                    // поиска, но не меньше 0,5 с. Так «сложно» думает дольше,
                    // а темп демонстрации не плывёт (≈2–3 с на ход).
                    let spent = self
                        .demo_think_start
                        .take()
                        .map(|t| t.elapsed().as_secs_f32())
                        .unwrap_or(0.0);
                    self.demo_wait = (base - spent).max(0.5);
                    self.demo_end_pause = 0.0;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    self.demo_rx = Some(rx);
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.demo_wait = 0.4;
                    self.demo_think_start = None;
                }
            }
        }
        self.demo_wait -= dt;
        if self.demo_wait <= 0.0 && !self.demo.is_locked() && self.demo_rx.is_none() {
            let mut g = self.demo.clone();
            g.trim_for_search();
            let mut seed = self.demo_seed;
            self.demo_seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let (tx, rx) = std::sync::mpsc::channel();
            // Демонстрация играет на выбранной сложности — как и будущая
            // партия: «легко» — мелкий поиск и жребий среди разумных ходов,
            // «сложно» думает дольше (до 2,5 с), «эксперт» — ещё дольше
            // (до 6 с; пауза перед следующим ходом при этом сжимается).
            let difficulty = self.difficulty;
            #[cfg(target_arch = "wasm32")]
            {
                // В браузере ИИ считает Web Worker (docs/web/ai_worker.js):
                // кадр не замирает. Воркер не поднялся — считаем синхронно.
                let budget = ai::time_budget(difficulty);
                let tx_w = tx.clone();
                let sent = web_ai::dispatch(
                    g.export_state(),
                    difficulty as u8,
                    seed,
                    budget.as_millis() as u32,
                    Box::new(move |mv, _seed| {
                        let _ = tx_w.send(mv);
                    }),
                );
                if !sent {
                    let mut seed_sync = seed;
                    let mv = ai::best_move_budgeted(&g, difficulty, &mut seed_sync, budget);
                    let _ = tx.send(mv);
                }
            }
            #[cfg(not(target_arch = "wasm32"))]
            spawn_bg(move || {
                // Как в игре: со сроком, чтобы демо-партия не «зависала» на
                // шашечной фазе с десятками тихих ходов.
                let mv = ai::best_move_budgeted(
                    &g,
                    difficulty,
                    &mut seed,
                    ai::time_budget(difficulty),
                );
                let _ = tx.send(mv);
            });
            self.demo_rx = Some(rx);
            self.demo_think_start = Some(web_time::Instant::now());
        }
    }

    /// Компьютер играет чёрными: 2–3 секунды показывает цель, затем ходит.
    /// После сумерек пауза не меньше 3 секунд.
    ///
    /// Поиск хода идёт в отдельном потоке. На длинных шашечных позициях он
    /// занимает секунды; если считать его прямо в кадре, окно замирает —
    /// ход игрока «зависает» и анимация начинается только после расчёта.
    /// Сторона компьютера в партии с компьютером: противоположна стороне
    /// игрока, выбранной чипом «Вы играете» (по умолчанию игрок — белые).
    fn ai_side(&self) -> Side {
        ai_side_for(self.computer_side)
    }

    /// Сторона, от лица которой смотрит игрок (для «Ловушки соперника: скрыты»):
    /// «с компьютером» — сторона из чипа «Вы играете», по сети — своя сторона.
    /// В «вдвоём», лобби и разборе — None: там ловушки видны все.
    fn traps_viewer(&self) -> Option<Side> {
        if self.review || !self.started {
            return None;
        }
        match self.mode {
            Mode::Computer => Some(self.computer_side),
            Mode::Network => self.net_side,
            Mode::Hotseat => None,
        }
    }

    fn update_ai(&mut self, dt: f32) {
        // Пока листаем итоговую партию, компьютер не должен ходить.
        if self.final_ply.is_some() {
            return;
        }
        if !self.started {
            self.ai_stop_search();
            self.ai_preview = None;
            self.ai_preview_phase = None;
            self.ai_wait = 0.6;
            return;
        }
        if self.mode != Mode::Computer {
            self.ai_stop_search();
            self.ai_preview = None;
            self.ai_preview_phase = None;
            self.ai_wait = 0.6;
            return;
        }
        if self.game.trans > 0.0 {
            // Сумерки: прежний выбор компьютера больше не годится,
            // а на ход после смены игры ему нужно не меньше 3 секунд.
            self.ai_after_twilight = true;
            self.ai_stop_search();
            self.ai_preview = None;
            self.ai_preview_phase = None;
            self.ai_wait = 0.0;
        }
        if self.settings
            || self.game.paused
            || self.game.is_over()
            || self.game.trans > 0.0
            || self.game.twilight_pause()
            || self.game.pending_promotion.is_some()
        {
            return;
        }
        if !ai_to_move(self.mode, self.started, self.game.turn, self.computer_side) {
            self.ai_stop_search();
            self.ai_preview = None;
            self.ai_preview_phase = None;
            self.ai_wait = 0.6;
            return;
        }
        if self.ai_preview.is_some() && self.ai_preview_phase != Some(self.game.phase) {
            // Пока компьютер «думал», сумерки успели сменить фазу.
            // Старый ход по правилам другой игры больше не годится.
            self.ai_stop_search();
            self.ai_preview = None;
            self.ai_preview_phase = None;
            self.ai_wait = 0.35;
            return;
        }
        if self.ai_retry > 0.0 {
            // Поиск не нашёл хода (ходов нет): не запускаем его каждый кадр.
            self.ai_retry = (self.ai_retry - dt).max(0.0);
            return;
        }
        // Фоновый поиск: забираем готовый ход, когда поток его посчитал.
        if let Some(rx) = &self.ai_rx {
            match rx.try_recv() {
                Ok((mv, seed, pos_hash, rules_code, difficulty)) => {
                    self.ai_rx = None;
                    self.ai_seed = seed;
                    // Позиция или правила могли измениться, пока считали:
                    // такой ход уже не про эту партию — отбрасываем.
                    let fresh = difficulty == self.difficulty as u8
                        && pos_hash == net::position_hash(&self.game)
                        && rules_code
                            == rulecode::encode(&rulecode::Rules::from_game(&self.game));
                    if fresh {
                        if let Some(mv) = mv {
                            self.ai_preview = Some(mv);
                            self.ai_preview_phase = Some(self.game.phase);
                            let frac = (seed % 1000) as f32 / 1000.0;
                            // Поиск уже мог занять время: паузу сокращаем на
                            // него, чтобы ход укладывался в общий бюджет.
                            let spent = self
                                .ai_started
                                .take()
                                .map(|t| t.elapsed().as_secs_f32())
                                .unwrap_or(0.0);
                            let base = if self.ai_after_twilight {
                                // После сумерек — пауза подольше (показываем цель).
                                1.9 + frac
                            } else {
                                1.35 + frac
                            };
                            self.ai_wait = (base - spent).max(0.55);
                        } else {
                            self.ai_retry = 0.6;
                            return;
                        }
                    }
                    // Устаревший результат отброшен — ниже запустится новый поиск.
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    // Поток ещё считает: кадр не ждёт, анимация и часы идут.
                    return;
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.ai_rx = None;
                    self.ai_retry = 0.3;
                    return;
                }
            }
        }
        if self.ai_preview.is_none() {
            // Считаем в фоне, как демонстрация на стартовом экране: кадр
            // не замирает на время расчёта.
            let mut g = self.game.clone();
            g.trim_for_search();
            // «Ловушки соперника: скрыты»: ИИ не видит мин игрока — в копии
            // для поиска ловушки стороны игрока «не существуют» (камни при
            // этом остаются: по ним работают правила постановки). Поэтому он
            // не обходит скрытые мины и не считает их угрозой, а свои ловушки
            // по-прежнему использует.
            if g.traps_hidden {
                g.go_unseen[traps::side_idx(self.computer_side)] = true;
            }
            let mut seed = self.ai_seed;
            let difficulty = self.difficulty;
            let pos_hash = net::position_hash(&self.game);
            let rules_code = rulecode::encode(&rulecode::Rules::from_game(&self.game));
            let (tx, rx) = std::sync::mpsc::channel();
            let budget = ai::time_budget(difficulty);
            self.ai_started = Some(web_time::Instant::now());
            #[cfg(target_arch = "wasm32")]
            {
                // В браузере — Web Worker (docs/web/ai_worker.js); если он не
                // поднялся, считаем здесь же (кадр замрёт, но ход будет).
                let tx_w = tx.clone();
                let ph = pos_hash.clone();
                let rc = rules_code.clone();
                let diff_u8 = difficulty as u8;
                let sent = web_ai::dispatch(
                    g.export_state(),
                    diff_u8,
                    seed,
                    budget.as_millis() as u32,
                    Box::new(move |mv, seed_after| {
                        let _ = tx_w.send((mv, seed_after, ph, rc, diff_u8));
                    }),
                );
                if !sent {
                    let mut seed_sync = seed;
                    let mv = ai::best_move_budgeted(&g, difficulty, &mut seed_sync, budget);
                    let _ = tx.send((mv, seed_sync, pos_hash, rules_code, diff_u8));
                }
            }
            #[cfg(not(target_arch = "wasm32"))]
            spawn_bg(move || {
                let mv = ai::best_move_budgeted(&g, difficulty, &mut seed, budget);
                let _ = tx.send((mv, seed, pos_hash, rules_code, difficulty as u8));
            });
            self.ai_rx = Some(rx);
            return;
        }
        self.ai_wait -= dt;
        if self.ai_wait > 0.0 {
            return;
        }
        if let Some(mv) = self.ai_preview.take() {
            self.ai_preview_phase = None;
            let still_legal = self.game.all_moves().iter().any(|m| {
                m.from == mv.from && m.to == mv.to && m.captured == mv.captured
            });
            if still_legal {
                let mark = self.sound_mark();
                self.game.apply(mv);
                if self.game.pending_promotion.is_some() {
                    self.game.choose_promotion(Kind::Queen);
                }
                self.play_sound_since(mark);
                self.ai_wait = 0.6;
                self.ai_after_twilight = false;
            } else {
                self.ai_wait = 0.3;
            }
        } else {
            self.ai_wait = 0.6;
        }
    }

    /// Сбрасывает фоновый поиск хода компьютера.
    fn ai_stop_search(&mut self) {
        self.ai_rx = None;
        self.ai_started = None;
        self.ai_retry = 0.0;
    }

    // ------------------------- сеть -------------------------

    /// Сеанс сети, если он установлен.
    fn net_session(&self) -> Option<net::SessionInfo> {
        self.net.as_ref().and_then(|n| n.session())
    }

    /// Активен ли сетевой сеанс.
    fn net_active(&self) -> bool {
        self.net_session().is_some()
    }

    /// Флаги настроек для приветствия: чат в окне паузы, сторона хоста,
    /// «превращение в бою завершает ход» и «Ловушки соперника: скрыты».
    fn net_settings_flags(&self) -> u8 {
        let mut flags = 0u8;
        if self.net_chat_in_pause {
            flags |= 1;
        }
        if self.net_host_black {
            flags |= 2;
        }
        if self.game.promotion_ends_chain {
            flags |= 4;
        }
        if self.game.traps_hidden {
            flags |= 8;
        }
        flags
    }

    /// Отправляет сообщение сопернику; без сеанса — молча ничего.
    fn net_send(&self, msg: net::OutMsg) {
        if let Some(n) = &self.net {
            n.send(msg);
        }
    }

    /// Применить ход соперника: сумерки откладывают, превращение доводит.
    fn net_apply_move(&mut self, from: Square, to: Square, captured: Option<Square>, promo: Option<Kind>) {
        let mv = Move { from, to, captured };
        if self.game.trans > 0.0 {
            self.net_pending_apply = Some((mv, promo));
            return;
        }
        if let Some(cap) = mv.captured {
            self.net_flash = Some((mv.to, cap));
            self.net_flash_t = 2.2;
        }
        let mark = self.sound_mark();
        self.game.apply(mv);
        if let Some(kind) = promo {
            if self.game.pending_promotion.is_some() {
                self.game.choose_promotion(kind);
            }
        }
        self.play_sound_since(mark);
    }

    /// Пауза в сетевой партии: свой флаг и сообщение сопернику.
    fn net_set_pause(&mut self, on: bool) {
        self.game.paused = on;
        if !on {
            self.net_left = false;
        }
        self.pause_side = if on { self.net_side } else { None };
        if self.net_active() {
            self.net_send(net::OutMsg::Pause(on));
            if let Some(side) = self.pause_side {
                let side = side_word(side);
                self.net_status = if on {
                    i18n::trf("Вы поставили паузу · {side}", &[("side", &side)])
                } else {
                    i18n::trf("Вы сняли паузу · {side}", &[("side", &side)])
                };
            }
        }
    }

    /// Сверить позицию с соперником; расхождение останавливает партию.
    fn net_check_hash(&mut self, hash: u64) {
        let my_hash = net::position_hash(&self.game);
        if my_hash != hash {
            self.net_status =
                i18n::tr("Позиции разошлись — партия остановлена").to_string();
            self.game.paused = true;
            self.net_close("позиции разошлись");
            self.finalize_log("прервана (позиции разошлись)");
        }
    }

    /// Отправить ход и хеш позиции после него.
    fn net_send_move(&mut self, mv: Move, promo: Option<Kind>) {
        if !self.net_active() {
            return;
        }
        if let Some(cap) = mv.captured {
            self.net_flash = Some((mv.to, cap));
            self.net_flash_t = 2.2;
        }
        self.net_send(net::OutMsg::Move {
            from: mv.from,
            to: mv.to,
            captured: mv.captured,
            promo,
        });
        let hash = net::position_hash(&self.game);
        self.net_send(net::OutMsg::Hash { ply: self.game.ply, hash });
    }

    /// После локального клика: если применён ход — отправить его.
    /// `before` — позиция last_move до клика, чтобы не отправить старый ход.
    ///
    /// Сам ход берём из истории: `last_move` у серии взятий помнит начало
    /// серии (для подсветки), а по сети нужно отправить именно этот отрезок.
    fn net_after_local_move(&mut self, before: Option<(Square, Square)>) {
        if !self.net_active() || self.game.last_move == before {
            return;
        }
        let Some(rec) = self.game.history.last() else {
            return;
        };
        let (from, to) = (rec.from, rec.to);
        let captured = self.game.last_capture.map(|(sq, _)| sq);
        if self.game.pending_promotion.is_some() {
            // превращение ждёт выбора фигуры — ход уйдёт после выбора
            self.net_pending_move = Some(Move { from, to, captured });
            return;
        }
        // пешка дошла до последней горизонтали без диалога — это ферзь
        let promo = if rec.from != rec.to && rec.kind == Kind::Pawn {
            Some(Kind::Queen)
        } else {
            None
        };
        self.net_send_move(Move { from, to, captured }, promo);
    }

    /// Новая сетевая партия: правила хоста + seed.
    fn net_start_game(&mut self, seed: u64) {
        let smooth = self.game.move_anim_secs;
        // Природа хоста определяет и расстановку: в «только шашки» доска
        // должна быть шашечной, а не шахматной.
        let nature = self
            .net_rules
            .map(|r| r.nature)
            .unwrap_or(self.game.nature);
        let mut g = Game::new_nature(self.game.chess_len, nature);
        if let Some(rules) = self.net_rules.take() {
            rules.apply(&mut g);
        }
        // «Ловушки соперника: скрыты» — не в коде правил, переносим отдельно
        // (хост задал своей настройкой, гость получил бит 3 приветствия).
        g.traps_hidden = self.game.traps_hidden;
        g.seed_rng(seed);
        g.refresh_phase_timer();
        g.move_anim_secs = smooth;
        self.game = g;
        self.started = true;
        self.game.paused = false;
        self.net_pending_move = None;
        self.net_pending_apply = None;
        self.net_left = false;
        self.pause_side = None;
        self.twilight_sounded = false;
        self.replay = 0.0;
        self.net_draw_offer = false;
        self.net_draw_pending = false;
        // Сетевая партия тоже пишется в лог: отсчёт с нового seed.
        if self.logging_allowed && self.log_enabled && self.game_start.is_none() {
            self.game_start = Some(logging::now_string());
            self.log_written = false;
        }
        self.net_status = i18n::tr("Партия началась").to_string();
    }

    /// Закрыть сеанс: прощание, сброс сетевого состояния, возврат в «вдвоём».
    fn net_close(&mut self, reason: &str) {
        if let Some(net) = &mut self.net {
            net.close_session(reason);
        }
        self.net_side = None;
        self.net_is_host = false;
        self.net_pending_move = None;
        self.net_pending_apply = None;
        self.net_pending_hash = None;
        self.net_rules = None;
        self.net_wait = 0.0;
        self.mode = Mode::Hotseat;
        self.game.paused = false;
        self.pause_side = None;
        self.net_left = false;
        self.peer_picked = None;
        self.net_pick_sent = None;
        self.net_draw_pending = false;
        self.net_draw_offer = false;
        self.net_rematch_pending = false;
        self.net_rematch_offer = false;
        self.net_rematch_swap = false;
    }

    /// Предложить ничью (или принять встречное предложение).
    fn net_offer_draw(&mut self) {
        if self.mode != Mode::Network || !self.net_active() || self.game.is_over() {
            return;
        }
        if self.net_draw_offer {
            self.net_accept_draw();
            return;
        }
        if self.net_draw_pending {
            return;
        }
        self.net_draw_pending = true;
        self.net_send(net::OutMsg::DrawOffer);
    }

    /// Принять предложение ничьей соперника.
    fn net_accept_draw(&mut self) {
        if !self.net_draw_offer || self.game.is_over() {
            return;
        }
        self.net_draw_offer = false;
        self.net_draw_pending = false;
        self.game.agree_draw();
        self.net_send(net::OutMsg::DrawAccept);
    }

    /// Отклонить предложение ничьей.
    fn net_decline_draw(&mut self) {
        self.net_draw_offer = false;
        self.net_send(net::OutMsg::DrawDecline);
    }

    /// Сдаться в сетевой партии: победа сопернику.
    fn net_resign(&mut self) {
        if self.mode != Mode::Network || !self.net_active() || self.game.is_over() {
            return;
        }
        let Some(me) = self.net_side else { return };
        self.net_draw_offer = false;
        self.net_draw_pending = false;
        self.game.resign(me);
        self.net_send(net::OutMsg::Resign);
    }

    /// Предложить реванш (со сменой цвета, если включён чип).
    fn net_propose_rematch(&mut self) {
        if self.mode != Mode::Network || !self.net_active() || !self.game.is_over() {
            return;
        }
        if self.net_rematch_pending || self.net_rematch_offer {
            return;
        }
        self.net_rematch_pending = true;
        let swap = self.net_rematch_swap;
        self.net_send(net::OutMsg::Rematch { swap });
    }

    /// Принять предложение реванша: хост начинает сразу, гость просит старт.
    fn net_accept_rematch(&mut self) {
        if !self.net_rematch_offer || !self.game.is_over() {
            return;
        }
        let swap = self.net_rematch_swap;
        self.net_rematch_offer = false;
        if self.net_is_host {
            self.net_start_rematch(swap);
        } else {
            self.net_rematch_pending = true;
            self.net_send(net::OutMsg::RematchAccept { swap });
        }
    }

    /// Отклонить предложение реванша.
    fn net_decline_rematch(&mut self) {
        self.net_rematch_offer = false;
        self.net_send(net::OutMsg::RematchDecline);
    }

    /// Хост начинает реванш: новый seed, цвета — по `swap` к прошлой партии.
    fn net_start_rematch(&mut self, swap: bool) {
        if !self.net_is_host || !self.net_active() {
            return;
        }
        let host_black = self.net_host_black ^ swap;
        let seed = random_seed();
        self.net_rematch_pending = false;
        self.net_rematch_offer = false;
        self.net_rematch_swap = false;
        self.net_send(net::OutMsg::RematchStart { seed, host_black });
        self.net_rematch_begin(seed, host_black);
    }

    /// Обе стороны начинают реванш: сторона, seed и сброс партии и лога.
    fn net_rematch_begin(&mut self, seed: u64, host_black: bool) {
        self.net_host_black = host_black;
        let role = if self.net_is_host {
            net::Role::Host
        } else {
            net::Role::Joiner
        };
        self.net_side = Some(net_side_for(role, host_black));
        self.net_rematch_pending = false;
        self.net_rematch_offer = false;
        self.net_rematch_swap = false;
        self.net_draw_offer = false;
        self.net_draw_pending = false;
        // Закрываем разбор/листание прошлой партии: реванш — новая партия.
        self.exit_final_view();
        self.review = false;
        self.review_saved = None;
        self.review_return = None;
        self.review_ply = 0;
        self.journal = false;
        self.journal_text.clear();
        self.win_sound_played = false;
        self.twilight_sounded = false;
        self.replay = 0.0;
        self.net_start_game(seed);
        // Новый лог на реванш: прошлая партия уже записана в finalize_log.
        self.game_start = Some(logging::now_string());
        self.log_written = false;
        self.log_autosave = None;
        self.log_autosave_ply = None;
        self.last_log = None;
    }

    /// События сети за кадр.
    fn net_poll(&mut self) {
        let Some(net) = &self.net else { return };
        let events = net.poll();
        for ev in events {
            match ev {
                net::NetEvent::Connected {
                    role,
                    peer_id,
                    rules,
                    text,
                    peer_settings,
                } => {
                    let rules_code = rulecode::encode(&rules);
                    self.net_status = i18n::trf(
                        "Соединение установлено: {id} · правила {rules}",
                        &[
                            ("id", &net::display_id(&peer_id)),
                            ("rules", rules_code.as_str()),
                        ],
                    );
                    // Хост задаёт сторону: по умолчанию он белые, но может
                    // уступить белые сопернику. Гость наследует это решение.
                    let host_black = if role == net::Role::Host {
                        self.net_host_black
                    } else {
                        peer_settings & 2 != 0
                    };
                    self.net_host_black = host_black;
        self.game.promotion_ends_chain = peer_settings & 4 != 0;
                    self.net_is_host = role == net::Role::Host;
                    let my_side = net_side_for(role, host_black);
                    self.net_side = Some(my_side);
                    self.mode = Mode::Network;
                    self.started = true;
                    self.game.paused = false;
                    self.net_rules = Some(rules);
                    // Гость наследует настройки хоста: иначе у одного чат на
                    // паузе включён, у другого нет — и окна выглядят по-разному.
                    if role == net::Role::Joiner {
                        let inherited = peer_settings & 1 != 0;
                        if self.net_chat_in_pause != inherited {
                            self.net_chat_in_pause = inherited;
                        }
                        crate::logging::startup(&crate::i18n::logf(
                            "сеть: настройки хоста — чат в окне паузы {state}",
                            &[(
                                "state",
                                crate::i18n::tr(if inherited { "включён" } else { "выключен" }),
                            )],
                        ));
                        // «Ловушки соперника: скрыты» — тоже настройка хоста
                        // (бит 3 флагов приветствия), гость её наследует.
                        self.game.traps_hidden = peer_settings & 8 != 0;
                    }
                    self.net_clock_t = 0.0;
                    if !text.is_empty() {
                        self.net_chat.push((text, false, web_time::Instant::now()));
                    }
                    if role == net::Role::Host {
                        if self.net_resume {
                            // Реконнект: хост пересылает состояние — партия
                            // продолжается с того же места.
                            self.net_resume = false;
                            let data = self.game.export_state();
                            self.net_send(net::OutMsg::Sync(data));
                            self.game.paused = false;
                            self.net_wait = 0.0;
                            self.net_status =
                                i18n::tr("Соперник вернулся — партия продолжается").to_string();
                        } else {
                            let seed = random_seed();
                            self.net_send(net::OutMsg::Seed(seed));
                            self.net_start_game(seed);
                        }
                    } else if self.net_resume {
                        // Гость ждёт состояние от хоста; обычный старт
                        // придёт сообщением Seed.
                        self.game.paused = true;
                    }
                }
                net::NetEvent::Seed(seed) => {
                    if self.mode == Mode::Network {
                        self.net_resume = false;
                        self.net_wait = 0.0;
                        self.net_start_game(seed);
                    }
                }
                net::NetEvent::Sync(data) => {
                    if self.mode == Mode::Network {
                        if self.game.import_state(&data) {
                            self.net_resume = false;
                            self.net_wait = 0.0;
                            self.game.paused = false;
                            self.twilight_sounded = false;
                            self.net_status =
                                i18n::tr("Соперник вернулся — партия продолжается").to_string();
                        } else {
                            self.net_status =
                                i18n::tr("Не удалось продолжить партию").to_string();
                        }
                    }
                }
                net::NetEvent::Ping => {
                    // внутренний пинг: живость связи проверяет session_loop
                }
                net::NetEvent::Move { from, to, captured, promo } => {
                    if self.mode == Mode::Network {
                        self.net_apply_move(from, to, captured, promo);
                    }
                }
                net::NetEvent::Hash { hash } => {
                    if self.mode == Mode::Network {
                        if self.net_pending_apply.is_some() {
                            // ход ещё в очереди сумерек — сравним после его применения
                            self.net_pending_hash = Some(hash);
                        } else {
                            self.net_check_hash(hash);
                        }
                    }
                }
                net::NetEvent::Clock {
                    phase,
                    phase_left,
                    move_left,
                } => {
                    // Гость не спорит с хостом: подтягиваем таймеры к его.
                    // Условие по роли, а не по цвету: хост может играть
                    // чёрными, и тогда гость-белые тоже принимает часы хоста.
                    if self.mode == Mode::Network && !self.net_is_host {
                        let host_phase = if phase == 0 { Phase::Chess } else { Phase::Checkers };
                        if host_phase == self.game.phase {
                            self.game.phase_left = phase_left as f32 / 10.0;
                            self.game.move_left = move_left as f32 / 10.0;
                        }
                    }
                }
                net::NetEvent::Resign => {
                    if self.mode == Mode::Network && !self.game.is_over() {
                        if let Some(me) = self.net_side {
                            // Соперник сдался: партия — наша победа.
                            self.game.resign(me.other());
                            self.net_draw_offer = false;
                            self.net_draw_pending = false;
                            self.net_status = i18n::tr("Соперник сдался").to_string();
                        }
                    }
                }
                net::NetEvent::DrawOffer => {
                    if self.mode == Mode::Network && !self.game.is_over() {
                        if self.net_draw_pending {
                            // Встречные предложения — оба хотим ничью.
                            self.net_draw_pending = false;
                            self.game.agree_draw();
                            self.net_send(net::OutMsg::DrawAccept);
                        } else {
                            self.net_draw_offer = true;
                        }
                    }
                }
                net::NetEvent::DrawAccept => {
                    if self.mode == Mode::Network
                        && self.net_draw_pending
                        && !self.game.is_over()
                    {
                        self.net_draw_pending = false;
                        self.game.agree_draw();
                    }
                }
                net::NetEvent::DrawDecline => {
                    if self.mode == Mode::Network {
                        self.net_draw_pending = false;
                        if !self.game.is_over() {
                            self.net_status = i18n::tr("Соперник отклонил ничью").to_string();
                        }
                    }
                }
                net::NetEvent::Rematch { swap } => {
                    if self.mode == Mode::Network && self.net_active() && self.game.is_over() {
                        if self.net_rematch_pending {
                            // Оба предложили реванш — считаем, что согласны.
                            let swap = self.net_rematch_swap || swap;
                            self.net_rematch_pending = false;
                            if self.net_is_host {
                                self.net_start_rematch(swap);
                            } else {
                                self.net_send(net::OutMsg::RematchAccept { swap });
                            }
                        } else {
                            self.net_rematch_offer = true;
                            self.net_rematch_swap = swap;
                        }
                    }
                }
                net::NetEvent::RematchAccept { swap } => {
                    if self.mode == Mode::Network && self.net_is_host && self.net_rematch_pending
                    {
                        self.net_rematch_pending = false;
                        self.net_start_rematch(swap);
                    }
                }
                net::NetEvent::RematchDecline => {
                    if self.mode == Mode::Network {
                        self.net_rematch_pending = false;
                        self.net_rematch_offer = false;
                    }
                }
                net::NetEvent::RematchStart { seed, host_black } => {
                    if self.mode == Mode::Network && !self.net_is_host {
                        self.net_rematch_begin(seed, host_black);
                    }
                }
                net::NetEvent::Picked(sq) => {
                    if self.mode == Mode::Network {
                        self.peer_picked = sq;
                    }
                }
                net::NetEvent::Pause(on) => {
                    if self.mode == Mode::Network {
                        self.game.paused = on;
                        let opponent = match self.net_side {
                            Some(Side::White) => Side::Black,
                            Some(Side::Black) => Side::White,
                            None => self.game.turn.other(),
                        };
                        self.pause_side = if on { Some(opponent) } else { None };
                        let side = side_word(opponent);
                        self.net_status = if on {
                            i18n::trf("Соперник поставил паузу · {side}", &[("side", &side)])
                        } else {
                            i18n::trf("Соперник снял паузу · {side}", &[("side", &side)])
                        };
                        crate::logging::startup(&crate::i18n::logf(
                            "сеть: соперник {what} паузу ({side})",
                            &[
                                ("what", crate::i18n::tr(if on { "поставил" } else { "снял" })),
                                ("side", &side),
                            ],
                        ));
                    }
                }
                net::NetEvent::Chat(text) => {
                    if self.mode == Mode::Network {
                        self.net_chat.push((text, false, web_time::Instant::now()));
                    }
                }
                net::NetEvent::Bye(reason) => {
                    if self.mode == Mode::Network {
                        crate::logging::startup(&format!(
                            "сеть: соперник вышел из игры ({reason})"
                        ));
                        self.net_status = i18n::tr("Соперник вышел из игры").to_string();
                        self.net_close("");
                        self.game.paused = true;
                        self.net_left = true;
                        self.finalize_log("прервана (соперник вышел из игры)");
                    }
                }
                net::NetEvent::ChainEnd => {
                    if self.mode == Mode::Network {
                        self.game.end_chain();
                    }
                }
                net::NetEvent::PromoFree { sq, kind } => {
                    if self.mode == Mode::Network && self.game.pending_promotion == Some(sq) {
                        self.game.choose_promotion(kind);
                    }
                }
                net::NetEvent::Disconnected(reason) => {
                    if self.mode == Mode::Network {
                        self.net_last_addr = self.net_session().map(|s| s.peer_addr);
                        if let Some(n) = self.net.as_mut() {
                            n.mark_dropped();
                        }
                        self.net_status = i18n::trf(
                            "Связь потеряна: {reason}",
                            &[("reason", &reason)],
                        );
                        self.net_resume = true;
                        self.net_retry = 3.0;
                        // Ждём не дольше 25 с: если соперник закрыл игру,
                        // бесконечно «восстанавливать связь» незачем.
                        self.net_wait = 25.0;
                        self.game.paused = true;
                        self.finalize_log("прервана (связь потеряна)");
                    }
                }
                net::NetEvent::Failed(msg) => {
                    self.net_status = if self.net_resume && self.net_wait > 0.0 {
                        i18n::tr("Пытаемся восстановить связь…").to_string()
                    } else {
                        msg
                    };
                }
            }
        }
    }

    /// Вход в разбор сыгранной партии.
    ///
    /// Копия партии откладывается в `review_saved` — по её снимкам идёт
    /// листание. Текущая партия заменяется просмотровой копией со статусом
    /// «идёт», чтобы доска не считала партию законченной; куда вернуться,
    /// запоминается в `review_return`.
    fn start_review(&mut self) {
        self.exit_final_view();
        if self.game.snapshots.len() < 2 {
            return;
        }
        let saved = self.game.clone();
        // Куда вернуться после просмотра: к той же партии в прежнем состоянии.
        // Раньше возврат не запоминался, и на доске оставалась просмотровая
        // копия со статусом «идёт» — завершённую партию можно было двигать.
        if self.review_return.is_none() {
            self.review_return = Some(saved.clone());
        }
        let mut view = saved.clone();
        view.status = game::Status::Playing;
        view.selected = None;
        view.legal.clear();
        view.chain = None;
        view.trans = 0.0;
        view.paused = false;
        view.pending_promotion = None;
        let (lines, switches, phases, sides) = Self::build_review_lines(&saved);
        self.review_lines = lines;
        self.review_switch = switches;
        self.review_phases = phases;
        self.review_sides = sides;
        let (stats, side_stats) = Self::review_stats_for(&saved);
        self.review_stats = stats;
        self.review_side_stats = side_stats;
        // Итог партии в шапке разбора: кто победил и почему.
        let (title, reason) = match &saved.status {
            game::Status::Win { side, reason } => (
                i18n::trf("ПОБЕДА {side}", &[("side", &side.name_ru().to_uppercase())]),
                i18n::tr_owned(reason.clone()),
            ),
            game::Status::Draw { reason } => (
                i18n::tr("НИЧЬЯ").to_string(),
                i18n::tr_owned(reason.clone()),
            ),
            _ => (i18n::tr("ПРОСМОТР ПАРТИИ").to_string(), String::new()),
        };
        self.review_result = title;
        self.review_reason = reason;
        self.review_saved = Some(saved);
        self.review = true;
        self.game = view;
        self.review_ply = 0;
        self.ai_preview = None;
        self.journal = false;
        self.settings = false;
        self.set_review_ply(0);
    }

    /// Выход из разбора: возвращает партию в то состояние, из которого
    /// в него вошли.
    fn exit_review(&mut self) {
        self.review_saved.take();
        if let Some(back) = self.review_return.take() {
            // Возвращаемся к партии в том состоянии, в котором её оставили:
            // завершённая остаётся завершённой, живая — продолжается.
            self.game = back;
        }
        self.review = false;
        self.review_ply = 0;
    }

    /// Ссылка на Google-форму отчётов. Пустая — форма ещё не настроена,
    /// кнопка «Открыть форму» будет недоступна, останутся копирование и файл.
    const REPORT_FORM_HOST: &'static str = "docs.google.com";
    const REPORT_FORM_URL: &'static str = "https://docs.google.com/forms/d/e/1FAIpQLScdyN0JKMaIuG904NNoQaUXzM2jdYz1Pki7na1eJ6pXqS3TuA/viewform";
    /// ID полей формы (entry.XXXXXXXX) из «Ссылки с предзаполненными ответами».
    const REPORT_FIELD_MESSAGE: &'static str = "104432352";
    const REPORT_FIELD_LOG: &'static str = "298242670";
    const REPORT_FIELD_EMAIL: &'static str = "1736527743";
    const REPORT_FIELD_META: &'static str = "677615932";
    /// Предел длины ссылки: длинный лог в URL не влезает, тогда он уходит
    /// в буфер обмена, а в форме его вставляют вручную.
    const REPORT_URL_LIMIT: usize = 7000;

    /// Открыть окно «Сообщить о проблеме»: подтянуть список логов.
    fn open_report(&mut self) {
        self.report_logs = replay::list_logs(self.logs_demo);
        self.report_log = if self.report_logs.is_empty() { None } else { Some(0) };
        self.report_text.clear();
        self.report_email.clear();
        self.report_consent = false;
        self.report_status.clear();
        self.report_open = true;
    }

    /// Текст отчёта: шапка с версией, ОС, режимом и правилами плюс сам лог.
    fn report_body(&self) -> String {
        let mut out = String::new();
        out.push_str(&i18n::trf("Версия игры: {v}", &[("v", &version_label())]));
        out.push('\n');
        out.push_str(&i18n::trf(
            "Система: {os}",
            &[("os", std::env::consts::OS), ("", "")],
        ));
        out.push('\n');
        out.push_str(&i18n::trf("Режим: {mode}", &[("mode", &self.mode_label())]));
        out.push('\n');
        let rules_code = rulecode::encode(&rulecode::Rules::from_game(&self.game));
        out.push_str(&i18n::trf("Код правил: {code}", &[("code", rules_code.as_str())]));
        out.push('\n');
        out.push_str(&i18n::trf("Язык: {lang}", &[("lang", i18n::current().code())]));
        out.push('\n');
        if !self.report_email.trim().is_empty() {
            out.push_str(&i18n::trf(
                "Почта для ответа: {mail}",
                &[("mail", self.report_email.trim())],
            ));
            out.push('\n');
        }
        out.push_str(&i18n::tr("Что случилось:"));
        out.push('\n');
        out.push_str(self.report_text.trim());
        out.push_str("\n\n");
        if let Some(path) = self.report_log.and_then(|i| self.report_logs.get(i)) {
            out.push_str(&i18n::trf("Лог: {path}", &[("path", &path.0.display().to_string())]));
            out.push_str("\n");
            if let Ok(text) = std::fs::read_to_string(&path.0) {
                out.push_str(&text);
            }
        } else {
            out.push_str(&i18n::tr("Лог не приложен."));
            out.push('\n');
        }
        out
    }


    /// Текст выбранного лога: только сам файл, без шапки отчёта.
    fn report_log_text(&self) -> Option<String> {
        let path = self.report_log.and_then(|i| self.report_logs.get(i))?;
        std::fs::read_to_string(&path.0).ok()
    }

    /// Тело POST-запроса: поля формы из констант и текущего состояния.
    fn report_body_for_form(&self) -> String {
        let meta = format!(
            "{} · {} · {}",
            version_label(),
            rulecode::encode(&rulecode::Rules::from_game(&self.game)),
            i18n::current().code()
        );
        let log = self.report_log_text();
        report_form_body(
            Self::REPORT_FIELD_MESSAGE,
            Self::REPORT_FIELD_LOG,
            Self::REPORT_FIELD_EMAIL,
            Self::REPORT_FIELD_META,
            self.report_text.trim(),
            log.as_deref(),
            self.report_email.trim(),
            &meta,
        )
    }

    /// Отправить отчёт в форму в фоне: интерфейс не замирает на время сети.
    fn report_submit(&mut self) {
        // В браузере нет WinINet: прямой POST не отправить, поэтому сразу
        // открываем форму с заполненными полями (лог — в буфере для вставки).
        #[cfg(target_arch = "wasm32")]
        {
            if let Some(log) = self.report_log_text() {
                self.report_copy_pending = Some(log);
            }
            match self.open_report_form() {
                Some(_) => {
                    self.report_status =
                        i18n::tr("Форма открыта в новой вкладке — отправьте её там").to_string();
                }
                None => {
                    self.report_status =
                        i18n::tr("Форма не настроена — сохраните отчёт в файл").to_string();
                }
            }
            return;
        }
        if self.report_send.is_some() {
            return;
        }
        let Some(action) = self.report_form_action() else {
            self.report_status = i18n::tr("Форма не настроена — сохраните отчёт в файл").to_string();
            return;
        };
        let body = self.report_body_for_form();
        let (tx, rx) = std::sync::mpsc::channel::<Result<u32, String>>();
        self.report_send = Some(rx);
        self.report_sending = true;
        self.report_status = i18n::tr("Отправляю…").to_string();
        spawn_bg(move || {
            let _ = tx.send(updater::post_form(App::REPORT_FORM_HOST, &action, &body));
        });
    }

    /// Забрать результат фоновой отправки, если он уже готов.
    fn report_poll(&mut self) {
        let Some(rx) = &self.report_send else {
            return;
        };
        match rx.try_recv() {
            Ok(Ok(code)) => {
                let ok = (200..400).contains(&code);
                self.report_status = if ok {
                    i18n::tr("Отчёт отправлен — спасибо!").to_string()
                } else {
                    i18n::trf("Форма ответила кодом {code}", &[("code", &code.to_string())])
                };
                self.report_sending = false;
                self.report_send = None;
            }
            Ok(Err(reason)) => {
                self.report_status =
                    i18n::trf("Не удалось отправить: {reason}", &[("reason", &reason)]);
                // Мягкий откат: форма открывается в браузере с заполненными
                // полями, а лог кладём в буфер — останется вставить его.
                if let Some(log) = self.report_log_text() {
                    self.report_copy_pending = Some(log);
                }
                if self.open_report_form().is_some() {
                    self.report_status = i18n::trf(
                        "Не удалось отправить: {reason}. Форма открыта — лог в буфере (Ctrl+V)",
                        &[("reason", &reason)],
                    );
                }
                self.report_sending = false;
                self.report_send = None;
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.report_status = i18n::tr("Не удалось отправить отчёт").to_string();
                self.report_sending = false;
                self.report_send = None;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
        }
    }

    /// Путь `formResponse` от адреса формы (для POST).
    fn report_form_action(&self) -> Option<String> {
        if Self::REPORT_FORM_URL.is_empty() {
            return None;
        }
        let path = Self::REPORT_FORM_URL
            .split("docs.google.com")
            .nth(1)?
            .replace("/viewform", "/formResponse");
        Some(path)
    }

    /// Ссылка на форму с предзаполненными полями.
    /// Возвращает (ссылка, вошёл ли лог в ссылку).
    fn report_form_url(&self) -> Option<(String, bool)> {
        let meta = format!(
            "{} · {} · {}",
            version_label(),
            rulecode::encode(&rulecode::Rules::from_game(&self.game)),
            i18n::current().code()
        );
        let log = self.report_log_text();
        report_form_url(
            Self::REPORT_FORM_URL,
            Self::REPORT_FIELD_MESSAGE,
            Self::REPORT_FIELD_LOG,
            Self::REPORT_FIELD_EMAIL,
            Self::REPORT_FIELD_META,
            self.report_text.trim(),
            self.report_email.trim(),
            &meta,
            log.as_deref(),
            Self::REPORT_URL_LIMIT,
        )
    }

    /// Открыть форму отчётов в браузере. Some(true) — лог уже в ссылке,
    /// Some(false) — лог надо положить в буфер и вставить в форму вручную,
    /// None — форма не настроена.
    fn open_report_form(&self) -> Option<bool> {
        let (url, log_included) = self.report_form_url()?;
        // ShellExecuteW открывает браузер напрямую: без окна консоли и без
        // разбора ссылки оболочкой (cmd режет URL по `&`).
        updater::open_url(&url);
        Some(log_included)
    }

    /// Открыть список логов из папки logs.
    fn open_logs(&mut self) {
        self.logs_list = replay::list_logs(self.logs_demo);
        self.logs_msg.clear();
        self.logs_window = true;
        self.logs_scroll = 0.0;
    }

    /// Открыть лог в режиме просмотра — как разбор своей партии.
    fn open_log_file(&mut self, path: PathBuf) {
        let Some(mut view) = replay::load_game(&path) else {
            // Молча ничего не делать нельзя: окно выглядит «мёртвым», и
            // непонятно, что лог не открылся.
            self.logs_msg = i18n::tr("Не удалось открыть лог").to_string();
            return;
        };
        self.logs_msg.clear();
        // Плавность — из настроек: иначе разбор чужого лога играет со
        // скоростью, записанной в том логе, и кажется «другой игрой».
        view.move_anim_secs = self.game.move_anim_secs;
        if self.review {
            self.exit_review();
        }
        self.review_return = Some(self.game.clone());
        view.status = game::Status::Playing;
        view.selected = None;
        view.trans = 0.0;
        view.paused = false;
        let mut chess_plies = 0usize;
        let mut check_plies = 0usize;
        let mut caps_chess = 0usize;
        let mut caps_check = 0usize;
        let mut flips = 0usize;
        let mut prev: Option<Phase> = None;
        for r in &view.history {
            if r.phase == Phase::Chess {
                chess_plies += 1;
            } else {
                check_plies += 1;
            }
            if r.captured.is_some() {
                if r.phase == Phase::Chess {
                    caps_chess += 1;
                } else {
                    caps_check += 1;
                }
            }
            if prev.is_some() && prev != Some(r.phase) {
                flips += 1;
            }
            prev = Some(r.phase);
        }
        self.review_stats = i18n::trf(
            "ходов {n} · шахматы {c}, шашки {k} · взятия {cc}/{ck} · смен {f}",
            &[
                ("n", &view.history.len().to_string()),
                ("c", &chess_plies.to_string()),
                ("k", &check_plies.to_string()),
                ("cc", &caps_chess.to_string()),
                ("ck", &caps_check.to_string()),
                ("f", &flips.to_string()),
            ],
        );
        let (lines, switches, phases, sides) = Self::build_review_lines(&view);
        self.review_lines = lines;
        self.review_switch = switches;
        self.review_phases = phases;
        self.review_sides = sides;
        let (stats, side_stats) = Self::review_stats_for(&view);
        self.review_stats = stats;
        self.review_side_stats = side_stats;
        self.review_result = i18n::tr("ПРОСМОТР ЛОГА").to_string();
        self.review_reason = String::new();
        self.review_saved = Some(view.clone());
        self.review = true;
        self.game = view;
        self.review_ply = 0;
        self.logs_window = false;
        // Лог открывается в просмотре — окна настроек и журнала больше
        // не нужны, иначе они закрывают область разбора.
        self.settings = false;
        self.journal = false;
        self.net_window = false;
        self.ai_preview = None;
        self.set_review_ply(0);
    }

    /// Переходит к полуходу `ply` в разборе: подставляет доску из снимка.
    ///
    /// Снимки — единственный источник позиций в разборе: сама партия уже
    /// отыграна, и «откатить» её можно только восстановлением доски из
    /// сохранённой копии.
    fn set_review_ply(&mut self, ply: usize) {
        let snap = match &self.review_saved {
            Some(saved) => saved.snapshots.get(ply).copied(),
            None => None,
        };
        let Some(snap) = snap else {
            return;
        };
        self.game.board = snap.board;
        self.game.turn = snap.turn;
        self.game.phase = snap.phase;
        self.game.last_move = snap.last_move;
        self.game.last_capture = snap.last_capture;
        self.game.go_stones = snap.go_stones;
        self.game.go_pool = snap.go_pool;
        self.game.go_traps = snap.go_traps;
        self.game.move_anim = 0.0;
        self.game.zone_anim = 1.0;
        self.game.zone_anim_cells = 0;
        self.game.zone_anim_stones = [0, 0];
        self.game.status = game::Status::Playing;
        self.game.selected = None;
        self.game.legal.clear();
        self.game.chain = None;
        self.game.trans = 0.0;
        self.game.paused = false;
        self.game.pending_promotion = None;
        self.review_ply = ply;
    }

    /// Показать полуход прямо в финальной панели, не уходя в «Просмотр».
    fn set_final_ply(&mut self, ply: usize) {
        if self.final_saved.is_none() {
            if !self.game.is_over() {
                return;
            }
            self.final_saved = Some(self.game.clone());
        }
        let snap = match self
            .final_saved
            .as_ref()
            .and_then(|g| g.snapshots.get(ply).copied())
        {
            Some(s) => s,
            None => return,
        };
        self.game.board = snap.board;
        self.game.turn = snap.turn;
        self.game.phase = snap.phase;
        self.game.last_move = snap.last_move;
        self.game.last_capture = snap.last_capture;
        self.game.go_stones = snap.go_stones;
        self.game.go_pool = snap.go_pool;
        self.game.go_traps = snap.go_traps;
        self.game.move_anim = 0.0;
        self.game.zone_anim = 1.0;
        self.game.zone_anim_cells = 0;
        self.game.zone_anim_stones = [0, 0];
        self.game.selected = None;
        self.game.legal.clear();
        self.game.chain = None;
        self.game.trans = 0.0;
        self.game.paused = false;
        self.game.pending_promotion = None;
        self.final_ply = Some(ply);
    }

    /// Вернуться к итоговой позиции и закрыть листание.
    fn exit_final_view(&mut self) {
        if let Some(saved) = self.final_saved.take() {
            self.game = saved;
        }
        self.final_ply = None;
    }

    /// Максимальный полуход листания финальной панели.
    fn final_max(&self) -> usize {
        self.final_saved
            .as_ref()
            .map(|g| g.snapshots.len().saturating_sub(1))
            .unwrap_or(0)
    }

    /// Максимальный полуход в просмотре.
    fn review_max(&self) -> usize {
        self.review_saved
            .as_ref()
            .map(|g| g.snapshots.len().saturating_sub(1))
            .unwrap_or(0)
    }

    /// Строки ходов для панели просмотра: «полуход.ход» впереди, чтобы
    /// различать ход и полуход, и природа хода — как в файле лога:
    /// «1.1 e2-e4 · шахматы», «7.4 h2-g3 · шашки». Ход, сменивший природу,
    /// помечается стрелкой.
    fn build_review_lines(
        saved: &Game,
    ) -> (Vec<String>, Vec<bool>, Vec<Option<Phase>>, Vec<Option<Side>>) {
        let mut out = Vec::with_capacity(saved.history.len() + 1);
        let mut switches = Vec::with_capacity(saved.history.len() + 1);
        let mut phases = Vec::with_capacity(saved.history.len() + 1);
        let mut sides = Vec::with_capacity(saved.history.len() + 1);
        out.push(i18n::tr("0. Начальная позиция").to_string());
        switches.push(false);
        phases.push(None);
        sides.push(None);
        let mut full_move = 0usize;
        let mut prev_phase: Option<Phase> = None;
        // Продолжение серии взятий: та же сторона и фаза, шашка бьёт дальше
        // с клетки, куда только что встала. Серия — один ход, поэтому в
        // списке такое продолжение помечаем стрелкой «↳», чтобы не
        // читалось как два хода подряд.
        let mut prev: Option<&game::MoveRecord> = None;
        for (i, r) in saved.history.iter().enumerate() {
            let continues = prev.map_or(false, |p| {
                p.side == r.side
                    && p.phase == r.phase
                    && p.captured.is_some()
                    && p.to == r.from
            });
            let mv = if r.from == r.to {
                // Ход-камень «Ловушек»: «камень d5».
                format!("{} {}", i18n::tr("камень"), game::sq_name(r.from))
            } else {
                let sep = if r.captured.is_some() { "x" } else { "-" };
                format!(
                    "{}{}{}",
                    game::sq_name(r.from),
                    sep,
                    game::sq_name(r.to)
                )
            };
            if r.side == Side::White {
                full_move += 1;
            }
            let ply = i + 1;
            let switched = prev_phase.is_some() && prev_phase != Some(r.phase);
            // «↳» — продолжение серии взятий (один ход по правилам).
            let mv = if continues { format!("↳ {mv}") } else { mv };
            out.push(format!("{ply}.{full_move} {mv}"));
            switches.push(switched);
            phases.push(Some(r.phase));
            sides.push(Some(r.side));
            prev_phase = Some(r.phase);
            prev = Some(r);
        }
        (out, switches, phases, sides)
    }

    /// Статистика партии для панели просмотра: целом и по сторонам.
    fn review_stats_for(view: &Game) -> (String, String) {
        let mut chess_plies = 0usize;
        let mut check_plies = 0usize;
        let mut caps_chess = 0usize;
        let mut caps_check = 0usize;
        let mut flips = 0usize;
        let mut prev: Option<Phase> = None;
        for r in &view.history {
            if r.phase == Phase::Chess {
                chess_plies += 1;
            } else {
                check_plies += 1;
            }
            if r.captured.is_some() {
                if r.phase == Phase::Chess {
                    caps_chess += 1;
                } else {
                    caps_check += 1;
                }
            }
            if prev.is_some() && prev != Some(r.phase) {
                flips += 1;
            }
            prev = Some(r.phase);
        }
        let stats = i18n::trf(
            "ходов {n} · шахматы {c}, шашки {k} · взятия {cc}/{ck} · смен {f}",
            &[
                ("n", &view.history.len().to_string()),
                ("c", &chess_plies.to_string()),
                ("k", &check_plies.to_string()),
                ("cc", &caps_chess.to_string()),
                ("ck", &caps_check.to_string()),
                ("f", &flips.to_string()),
            ],
        );
        let sides = i18n::trf(
            "взяли: белые {w}, чёрные {b}",
            &[
                ("w", &view.captured_by_white.to_string()),
                ("b", &view.captured_by_black.to_string()),
            ],
        );
        (stats, sides)
    }

    /// Мышь: клики по доске, панели и кнопкам.
    ///
    /// В разборе и листании финальной партии доска только для чтения:
    /// ход здесь применился бы к чужой позиции. Клик по кнопке обрабатывается
    /// раньше клика по доске, иначе кнопка «проваливалась» бы в фигуру.
    fn handle_pointer(&mut self, ctx: &egui::Context, layout: &Layout) {
        // В листании финальной партии и в просмотре доска — только чтение:
        // иначе можно выбрать фигуру и применить ход к чужой позиции.
        if self.final_ply.is_some() && !self.game.is_over() {
            // Страховка: партия идёт, а режим листания остался от прошлой
            // — иначе доска навсегда становится «мёртвой».
            self.exit_final_view();
        }
        if self.review || self.final_ply.is_some() {
            return;
        }
        if self.review {
            return;
        }
        // Онбординг (#15): пока карточка «Первые шаги» открыта, клики по
        // доске/панели не запускают партию — закрывает только «Понятно»
        // (кнопка обрабатывается в paint_hints).
        if self.hints_visible() {
            return;
        }
        if self.guide {
            if ctx.input(|i| i.pointer.primary_clicked()) {
                if let Some(pos) = ctx.input(|i| i.pointer.interact_pos()) {
                    if !self.guide_rect.contains(pos) {
                        self.guide = false;
                    }
                }
            }
            return;
        }
        let clicked = ctx.input(|i| i.pointer.primary_clicked());
        if !clicked {
            return;
        }
        let pos = match ctx.input(|i| i.pointer.interact_pos()) {
            Some(p) => p,
            None => return,
        };
        if self.journal {
            if !self.journal_rect.contains(pos) {
                self.journal = false;
            }
            return;
        }
        if self.logs_window {
            if !self.logs_rect.contains(pos) {
                self.logs_window = false;
            }
            return;
        }
        if self.report_open {
            if !self.report_rect.contains(pos) {
                self.report_open = false;
            }
            return;
        }
        if self.settings {
            if !self.settings_rect.contains(pos) {
                self.settings = false;
            }
            return;
        }
        if self.net_window {
            if !self.net_rect.contains(pos) {
                self.net_window = false;
            }
            return;
        }
        if self.game.pending_promotion.is_some() {
            return;
        }
        if !self.started {
            // «Партия ещё не начата»: клик по полю — тот же старт, что «Играть».
            if layout.board.contains(pos) {
                self.start_game();
            }
            return;
        }
        if self.game.paused {
            // Размер плашки должен совпадать с той, что рисуется на доске.
            let chat_here = self.mode == Mode::Network && self.net_chat_in_pause;
            let pill = Rect::from_center_size(
                layout.board.center(),
                if chat_here {
                    Vec2::new(520.0, 160.0)
                } else if self.net_left {
                    Vec2::new(380.0, 74.0)
                } else {
                    Vec2::new(380.0, 92.0)
                },
            );
            if pill.contains(pos) {
                // При чате в окне паузы клики по полю ввода и кнопке
                // «Отправить» не должны снимать паузу: иначе окно чата
                // исчезает в момент, когда в него собираются писать.
                let chat_controls = chat_here
                    && Rect::from_min_max(
                        Pos2::new(pill.left() + 16.0, pill.bottom() - 40.0),
                        Pos2::new(pill.right() - 16.0, pill.bottom() - 12.0),
                    )
                    .contains(pos);
                if !chat_controls {
                    self.net_set_pause(false);
                }
            }
            return;
        }
        if self.game.is_over() {
            return;
        }
        if self.mode == Mode::Computer && self.game.turn == self.ai_side() {
            return;
        }
        // в сетевой партии ходит только своя сторона
        if self.mode == Mode::Network && self.net_side != Some(self.game.turn) {
            return;
        }
        // «Ловушки»: клик по пересечению ставит камень. Если выбрана
        // фигура и клик пришёлся на клетку-цель её хода — это ход, как
        // обычно; иначе клик у пересечения — камень (постановка камня
        // фигуру не «трогает» и выбор снимает).
        if self.game.can_place_stone() {
            let legal_target = self
                .game
                .selected
                .map(|sel| {
                    layout
                        .square_at(pos)
                        .map(|sq| self.game.legal.iter().any(|m| m.from == sel && m.to == sq))
                        .unwrap_or(false)
                })
                .unwrap_or(false);
            if !legal_target {
                if let Some(v) = layout.go_vertex_at(pos) {
                    if traps::stone_placeable(
                        &self.game.board,
                        &self.game.go_stones,
                        self.game.turn,
                        v,
                    ) {
                        let before = self.game.last_move;
                        let mark = self.sound_mark();
                        let sq = traps::vertex_sq(v);
                        self.game.apply(Move {
                            from: sq,
                            to: sq,
                            captured: None,
                        });
                        self.play_sound_since(mark);
                        self.net_after_local_move(before);
                        return;
                    }
                }
            }
        }
        if let Some(sq) = layout.square_at(pos) {
            let before = self.game.last_move;
            let mark = self.sound_mark();
            self.game.click(sq);
            self.play_sound_since(mark);
            self.net_after_local_move(before);
        }
    }

    /// Отрисовка кадра: фон, доска, панель и модальные окна.
    ///
    /// Порядок слоёв важен: модальное окно рисуется последним и перекрывает
    /// игру. При этом клик вне окна закрывает его и не должен попадать
    /// ни в панель, ни на доску — иначе одно нажатие и закрывало бы окно,
    /// и открывало его заново.
    fn draw(&mut self, ctx: &egui::Context, layout: &Layout) {
        // Модальное окно перекрывает игру: клик вне окна закрывает его
        // (handle_pointer), но не должен попадать ни в панель, ни на доску —
        // иначе тот же клик заново открывает настройки или двигает фигуру.
        let modal = self.guide
            || self.journal
            || self.logs_window
            || self.report_open
            || self.settings
            || self.net_window;
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(Color32::from_rgb(8, 8, 13)))
            .show(ctx, |ui| {
                let painter = ui.painter().clone();
                ui.scope(|ui| {
                    if modal {
                        ui.disable();
                    }
                    self.paint_background(ctx, &painter, layout);
                    self.paint_header(ui, &painter, layout);
                    self.paint_board(ctx, ui, &painter, layout);
                    self.paint_captured(&painter, layout);
                    self.paint_demo_label(ui, &painter, layout);
                    self.paint_panel(ui, &painter, layout);
                    self.paint_promotion(ui, &painter, layout);
                    self.paint_hints(ui, &painter, layout);
                });
                if self.settings {
                    self.paint_settings(ui, &painter, layout);
                }
                if self.net_window {
                    self.paint_net(ui, &painter, layout);
                }
                if self.journal {
                    self.paint_journal(ui, &painter, layout);
                }
                if self.logs_window {
                    self.paint_logs(ui, &painter, layout);
                }
                if self.report_open {
                    self.paint_report(ui, &painter, layout);
                }
                if self.guide {
                    self.paint_guide(ui, &painter, layout);
                }
            });
    }

    // ------------------------- фон -------------------------

    /// Фон окна: градиент и палитра, смешанная по прогрессу сумерек.
    ///
    /// До старта фон берётся из демонстрационной партии, а не из основной:
    /// лобби показывает, что будет в игре, и небо должно жить вместе с ним.
    fn paint_background(&self, ctx: &egui::Context, painter: &egui::Painter, layout: &Layout) {
        // Фон подстраивается под то, что на доске: до старта — под демонстрацию.
        let (phase, trans) = if self.started || self.review {
            (self.game.phase, self.game.trans)
        } else {
            (self.demo.phase, self.demo.trans)
        };
        let pal = Palette::for_phase(phase);
        let next = Palette::for_phase(phase.other());
        let m = smooth(trans);
        let mixed = blend(pal, next, m * 0.7);

        if self.lite {
            // 48 полос градиента на программном рендере стоят дорого:
            // один ровный цвет читается почти так же.
            painter.rect_filled(
                layout.full,
                0.0,
                mix(mixed.bg_top, mixed.bg_bottom, 0.5),
            );
        } else {
            gradient(painter, layout.full, mixed.bg_top, mixed.bg_bottom);
        }
        if self.lite {
            // Каждый большой полупрозрачный круг на программном рендере стоит
            // миллисекунды: оставляем фон и редкие звёзды без анимации.
            for i in 0..14u32 {
                let h1 = hash(i as f32 * 1.31);
                let h2 = hash(i as f32 * 7.77 + 3.3);
                painter.circle_filled(
                    Pos2::new(
                        layout.full.left() + h1 * layout.full.width(),
                        layout.full.top() + h2 * layout.full.height(),
                    ),
                    0.8,
                    alpha(Color32::from_rgb(230, 220, 240), 0.16),
                );
            }
            return;
        }

        // мягкие цветные пятна
        let t = self.time;
        radial(
            painter,
            Pos2::new(
                layout.full.left() + layout.full.width() * 0.24 + (t * 0.10).sin() * 24.0,
                layout.full.top() + layout.full.height() * 0.30,
            ),
            460.0,
            mixed.accent,
            0.055,
        );
        radial(
            painter,
            Pos2::new(
                layout.full.right() - 160.0,
                layout.full.bottom() - 120.0 + (t * 0.13).cos() * 18.0,
            ),
            420.0,
            mix(mixed.accent, Color32::from_rgb(120, 90, 200), 0.55),
            0.05,
        );
        radial(
            painter,
            Pos2::new(layout.full.center().x, layout.full.top()+40.0),
            520.0,
            Color32::from_rgb(70, 60, 120),
            0.035,
        );

        // звёздная пыль
        for i in 0..90u32 {
            let h1 = hash(i as f32 * 1.31);
            let h2 = hash(i as f32 * 7.77 + 3.3);
            let drift = (t * (0.004 + h2 * 0.006)) % 1.0;
            let x = layout.full.left() + ((h1 + drift * 0.35) % 1.0) * layout.full.width();
            let y = layout.full.top()
                + ((h2 + drift) % 1.0) * layout.full.height();
            let tw = 0.30 + 0.70 * (0.5 + 0.5 * (t * 0.9 + h1 * 6.28).sin());
            let r = 0.6 + h2 * 1.1;
            painter.circle_filled(
                Pos2::new(x, y),
                r,
                alpha(Color32::from_rgb(230, 220, 240), 0.09 + 0.16 * tw),
            );
        }

        // виньетка
        for i in 0..10 {
            let f = i as f32 / 10.0;
            let r = layout.full.expand(40.0 - f * 40.0);
            painter.rect_stroke(
                r,
                0.0,
                Stroke::new(6.0_f32, Color32::from_black_alpha(6)),
                egui::StrokeKind::Middle,
            );
        }

        let _ = ctx;
    }

    // ------------------------- шапка -------------------------

    /// Шапка окна: название, версия, режим и кнопки настроек/правил.
    fn paint_header(&self, ui: &mut egui::Ui, painter: &egui::Painter, layout: &Layout) {
        // В лобби шапка красится по фазе демонстрации, как и вся панель.
        let phase = if self.started || self.review {
            self.game.phase
        } else {
            self.demo.phase
        };
        let pal = Palette::for_phase(phase);
        let x = layout.header.left();
        let title_w = spaced_text(
            painter,
            Pos2::new(x, layout.header.top() + 22.0),
            "ShatMat",
            28.0,
            pal.text,
            3.5,
        );
        // Название — ссылка на сайт игры: курсор-рука и подсказка «Перейти на
        // главную страницу», клик открывает сайт в этом же окне. Под
        // модальными окнами ссылка молчит (ui.disable() их отключает).
        let link = Rect::from_min_size(
            Pos2::new(x - 6.0, layout.header.top() + 14.0),
            Vec2::new(title_w + 12.0, 42.0),
        );
        let resp = ui.interact(link, ui.id().with("title_link"), Sense::click());
        if resp.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        if resp.clicked() {
            updater::open_url_same(SITE_URL);
        }
        let _ = resp.on_hover_text("Перейти на главную страницу");
        text(
            painter,
            Pos2::new(x + 1.0, layout.header.top() + 57.0),
            Align2::LEFT_TOP,
            "фигуры меняют природу",
            12.0,
            alpha(pal.text_dim, 0.95),
        );
    }

    // ------------------------- доска -------------------------

    /// Активная анимация хода: (откуда, куда, прогресс 0..1).
    fn active_move_anim(&self, g: &Game) -> Option<(Square, Square, f32)> {
        let (from, to) = g.last_move?;
        if from == to {
            // Ход-камень: фигура не двигается, анимации хода нет (координаты
            // from/to — точка пересечения, а не клетки).
            return None;
        }
        // У серии взятий `last_move` — начало серии → итог (для подсветки),
        // а анимация идёт по шагам: от предыдущей клетки к новой. В разборе и
        // листании `history` — вся партия, а `last_move` из снимка, поэтому
        // там оставляем `last_move.0` (как раньше).
        let from = if self.review || self.final_ply.is_some() {
            from
        } else {
            anim_segment_from(&g.history, (from, to))
        };
        if g.is_over() {
            let t = if self.started { self.replay } else { self.demo_replay };
            let p = ((t % 4.0) / 2.8).clamp(0.0, 1.0);
            if p >= 1.0 {
                return None;
            }
            Some((from, to, art::ease_out(p)))
        } else if g.move_anim < 1.0 {
            Some((from, to, art::ease_out(g.move_anim)))
        } else {
            None
        }
    }

    /// Фон плашки паузы: диагональный градиент (левый верх → правый низ)
    /// с мягкими скруглёнными углами. Рисуется в маленькую текстуру и
    /// кешируется: так нет швов между полосами и работает прозрачность.
    fn pause_gradient(
        ctx: &egui::Context,
        cache: &mut Option<(u64, egui::TextureHandle)>,
        top: Color32,
        bottom: Color32,
        opacity: f32,
        size: Vec2,
        radius: f32,
    ) -> egui::TextureHandle {
        let pack = |c: Color32| u32::from_le_bytes(c.to_array()) as u64;
        let key = (pack(top) << 32)
            ^ pack(bottom)
            ^ ((opacity * 1000.0) as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
            ^ ((size.x.round() as u64) << 20)
            ^ ((size.y.round() as u64) << 8)
            ^ ((radius * 10.0) as u64);
        if let Some((k, tex)) = cache {
            if *k == key {
                return tex.clone();
            }
        }
        const W: usize = 256;
        const H: usize = 80;
        // Радиусы в пикселях текстуры считаем из реального размера плашки:
        // иначе при растяжении углы не совпадают с рамкой и выглядят «квадратнее».
        let (wf, hf) = (W as f32, H as f32);
        let rx = (radius / size.x * wf).clamp(0.5, wf * 0.5);
        let ry = (radius / size.y * hf).clamp(0.5, hf * 0.5);
        let mut pixels = Vec::with_capacity(W * H);
        for y in 0..H {
            for x in 0..W {
                let u = x as f32 + 0.5;
                let v = y as f32 + 0.5;
                // расстояние до скруглённого прямоугольника (эллиптические углы)
                let cx = u.clamp(rx, wf - rx);
                let cy = v.clamp(ry, hf - ry);
                let e = (((u - cx) / rx).powi(2) + ((v - cy) / ry).powi(2)).sqrt();
                let d = (e - 1.0) * rx.min(ry);
                let coverage = (0.5 - d).clamp(0.0, 1.0);
                // диагональ: от левого верхнего угла к правому нижнему
                let t = ((u / wf) * 0.45 + (v / hf) * 0.55).clamp(0.0, 1.0);
                let c = mix(top, bottom, t);
                let a = opacity * coverage;
                pixels.push(Color32::from_rgba_unmultiplied(
                    c.r(),
                    c.g(),
                    c.b(),
                    (a * 255.0).round() as u8,
                ));
            }
        }
        let image = egui::ColorImage {
            size: [W, H],
            pixels,
        };
        let tex = ctx.load_texture("pause_gradient", image, egui::TextureOptions::LINEAR);
        *cache = Some((key, tex.clone()));
        tex
    }

    /// Камни «Ловушек»: зоны мин (тонкий контур клетки цвета владельца),
    /// видимые камни-полумины, кольца угроз и точки постановки. Полная мина —
    /// уже не камни, а контур: камни её пары растворяются в него (`zone_anim`),
    /// поэтому «опасная зона» остаётся, а камней не видно. Точки показываются,
    /// только когда камень сейчас — законный ход (шашечная фаза, пул не пуст,
    /// бой не обязателен) и никакая фигура не выбрана: при выбранной фигуре
    /// клики по клеткам — ходы.
    ///
    /// В шахматной фазе камни спят и не показываются вовсе: ни камней, ни
    /// контуров, ни колец — только фигуры. Зоны видны только в сумерках.
    fn paint_go(
        &self,
        ctx: &egui::Context,
        painter: &egui::Painter,
        layout: &Layout,
        g: &Game,
        pal: &Palette,
    ) {
        if !g.traps_active() {
            return;
        }
        // «Ловушки соперника: скрыты»: чужие камни остаются видны (по ним
        // видно, что камни есть, и можно предполагать ловушку), но чужие
        // зоны, кольца угроз и растворение пар в контур не рисуются. Свои
        // ловушки показываем как обычно.
        let hidden_side: Option<Side> = if g.traps_hidden {
            self.traps_viewer().map(|v| v.other())
        } else {
            None
        };
        let hidden_idx = hidden_side.map(traps::side_idx);
        let cell = layout.cell;
        let vpos = |v: usize| -> Pos2 {
            let (i, j) = traps::vertex_sq(v);
            Pos2::new(
                layout.board.left() + i as f32 * cell,
                layout.board.bottom() - j as f32 * cell,
            )
        };
        // Анимация «камни → контур»: zone_t 0→1; вне её всё статично (1.0).
        let animating = g.zone_anim < 1.0;
        let zone_t = if animating { smooth(g.zone_anim) } else { 1.0 };
        // Что сейчас камни, а что растворено в минах: камни новой пары
        // (`zone_anim_stones`) ещё видны и тают; камни старых мин скрыты.
        let mut hidden_old: [u64; 2] = [0, 0];
        let mut fading: [u64; 2] = [0, 0];
        for (f, r) in traps::trappable_cells() {
            let anim_cell =
                animating && g.zone_anim_cells & (1u64 << (r * 8 + f)) != 0;
            for side in [Side::White, Side::Black] {
                let idx = traps::side_idx(side);
                // Скрытая сторона: её камни не растворяются в зону — все
                // остаются видимыми камнями, как и полумины.
                if hidden_idx == Some(idx) {
                    continue;
                }
                for pair in traps::mines_on(&g.go_stones, side, (f, r)) {
                    let bits = (1u64 << pair[0]) | (1u64 << pair[1]);
                    let new_pair =
                        anim_cell && bits & g.zone_anim_stones[idx] == bits;
                    if new_pair {
                        fading[idx] |= bits;
                    } else {
                        hidden_old[idx] |= bits;
                    }
                }
            }
        }
        let fading = [
            fading[0] & !hidden_old[0],
            fading[1] & !hidden_old[1],
        ];
        let visible = [
            g.go_stones[0] & !(hidden_old[0] | fading[0]),
            g.go_stones[1] & !(hidden_old[1] | fading[1]),
        ];

        // 1) Зоны: тонкий контур клетки цвета владельца мины, только контур —
        // фон не меняется. Новая мина: контур проявляется (zone_t), пока
        // камни её пары медленно тают.
        for (f, r) in traps::trappable_cells() {
            let white = hidden_side != Some(Side::White)
                && !traps::mines_on(&g.go_stones, Side::White, (f, r)).is_empty();
            let black = hidden_side != Some(Side::Black)
                && !traps::mines_on(&g.go_stones, Side::Black, (f, r)).is_empty();
            if !white && !black {
                continue;
            }
            let a = if animating && g.zone_anim_cells & (1u64 << (r * 8 + f)) != 0
            {
                zone_t
            } else {
                1.0
            };
            let rect = layout.square_rect((f, r)).shrink(cell * 0.075);
            if white {
                paint_zone_outline(painter, rect, true, a);
            }
            if black {
                // Мины обеих сторон на одной клетке: чёрный контур чуть внутри.
                let r2 = if white { rect.shrink(4.0) } else { rect };
                paint_zone_outline(painter, r2, false, a);
            }
        }

        // 2) Видимые камни — маленькие шашки по цвету: белые и чёрные.
        // Камни, составляющие полную мину, не рисуются — они стали контуром.
        for idx in 0..2 {
            let side = if idx == 0 { Side::White } else { Side::Black };
            for v in 0..traps::VERTICES {
                if visible[idx] & (1u64 << v) != 0 {
                    paint_go_stone(painter, vpos(v), side, cell, 1.0);
                }
            }
            // Тающие камни новой пары: медленно исчезают вместе с контуром.
            if animating {
                let a = 1.0 - zone_t;
                for v in 0..traps::VERTICES {
                    if fading[idx] & (1u64 << v) != 0 {
                        paint_go_stone(painter, vpos(v), side, cell, a);
                    }
                }
            }
        }

        // 2b) Последний ход-камень: мягкое кольцо на точке, куда его поставили.
        // У камня нет клетки «откуда/куда» — клетку не подсвечиваем. Если
        // мина сработала (камня нет) — кольца нет; если камень растворился в
        // контуре — кольцо тает вместе с ним; видимый камень — кольцо горит.
        if let Some((a, b)) = g.last_move {
            if a == b {
                if let Some(v) = traps::vertex_of_sq(a) {
                    if let Some(side) = traps::stone_owner(&g.go_stones, v) {
                        let idx = traps::side_idx(side);
                        let bit = 1u64 << v;
                        let op = if visible[idx] & bit != 0 {
                            1.0
                        } else if fading[idx] & bit != 0 {
                            1.0 - zone_t
                        } else {
                            0.0
                        };
                        if op > 0.01 {
                            let c = vpos(v);
                            painter.circle_filled(
                                c,
                                cell * 0.24,
                                alpha(pal.accent, 0.14 * op),
                            );
                            painter.circle_stroke(
                                c,
                                cell * 0.24,
                                Stroke::new(2.0_f32, alpha(pal.accent, 0.90 * op)),
                            );
                        }
                    }
                }
            }
        }
        // 3) Угрозы: у фигуры есть полумина врага (камень на углу,
        // противоположный угол свободен) и у врага есть камень в руке —
        // янтарное кольцо.
        for r in 0..8 {
            for f in 0..8 {
                let Some(p) = g.board[r][f] else { continue };
                if p.kind == Kind::King {
                    continue;
                }
                let enemy = p.side.other();
                // От скрытых ловушек соперника подсказки-угрозы не показываем.
                if hidden_side == Some(enemy) {
                    continue;
                }
                // Угроза реальна, если мину можно замкнуть (угол не в толпе
                // и с открытым проходом) и фигура уже выходила со старта.
                let threat = g.go_pool[traps::side_idx(enemy)] > 0
                    && !g.is_fresh(p.side, (f, r))
                    && traps::completing_vertex(&g.board, &g.go_stones, enemy, (f, r))
                        .is_some();
                if threat {
                    let c = layout.square_rect((f, r)).center();
                    let t = 0.5 + 0.5 * (self.time * 3.6).sin();
                    let col = Color32::from_rgb(255, 196, 92);
                    painter.circle_stroke(
                        c,
                        cell * 0.44,
                        Stroke::new(1.8_f32, alpha(col, 0.35 + 0.35 * t)),
                    );
                }
            }
        }
        // 4) Точки постановки: свободные пересечения — когда камень сейчас
        // законный ход и ничего не выбрано.
        if g.can_place_stone() && g.selected.is_none() {
            let hover_pos = ctx.input(|i| i.pointer.hover_pos());
            let hover_v = hover_pos
                .and_then(|p| layout.go_vertex_at(p))
                .filter(|v| traps::stone_placeable(&g.board, &g.go_stones, g.turn, *v));
            let occ = traps::occupied(&g.go_stones);
            for v in 0..traps::VERTICES {
                if occ & (1u64 << v) != 0 {
                    continue;
                }
                // Камень ставится не в толпе и с открытым проходом от своего края.
                if !traps::stone_placeable(&g.board, &g.go_stones, g.turn, v) {
                    continue;
                }
                let c = vpos(v);
                let hot = hover_v == Some(v);
                painter.circle_filled(
                    c,
                    if hot { cell * 0.14 } else { cell * 0.055 },
                    alpha(pal.accent, if hot { 0.80 } else { 0.38 }),
                );
                if hot {
                    painter.circle_stroke(
                        c,
                        cell * 0.18,
                        Stroke::new(1.6_f32, alpha(pal.accent, 0.9)),
                    );
                    ctx.set_cursor_icon(CursorIcon::PointingHand);
                }
            }
        }
    }

    /// Доска: клетки, подсветка, фигуры, анимация хода.
    ///
    /// В лобби рисуется демонстрационная партия, в разборе — разбираемая:
    /// это одна и та же функция с разными источниками `Game`, поэтому
    /// подсветка и анимации ведут себя одинаково в обоих режимах.
    fn paint_board(
        &mut self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
        painter: &egui::Painter,
        layout: &Layout,
    ) {
        // До старта на доске идёт демонстрационная партия ИИ против ИИ.
        // В просмотре показываем разбираемую партию, а не демонстрацию.
        let g = if self.started || self.review {
            &self.game
        } else {
            &self.demo
        };
        let phase = g.phase;
        let pal = Palette::for_phase(phase);
        let next = Palette::for_phase(phase.other());
        let m = smooth(g.trans);
        let board_diag = layout.board.width() * 1.4142;

        // тень и рамка
        for i in 0..if self.lite { 0 } else { 6 } {
            let e = 6.0 + i as f32 * 3.0;
            painter.rect_filled(
                layout.frame.expand(e),
                26.0 + e * 0.4,
                Color32::from_black_alpha(12),
            );
        }
        rr(
            painter,
            layout.frame,
            24.0,
            alpha(pal.frame, 0.94),
            Stroke::new(1.0_f32, alpha(Color32::WHITE, 0.07)),
        );
        rr(
            painter,
            layout.board.expand(4.0),
            14.0,
            alpha(Color32::BLACK, 0.25),
            Stroke::NONE,
        );

        // клетки: волна сумерек идёт от центра к краям
        let ring = m * 1.25;
        for r in 0..8usize {
            for f in 0..8usize {
                let rect = layout.square_rect((f, r));
                let light = (f + r) % 2 == 1;
                let old_c = if light { pal.square_light } else { pal.square_dark };
                let new_c = if light {
                    next.square_light
                } else {
                    next.square_dark
                };
                let local = if g.trans > 0.0 {
                    let dn = (rect.center() - layout.board.center()).length() / (board_diag * 0.5);
                    smooth(((ring - dn) / 0.12).clamp(0.0, 1.0))
                } else {
                    0.0
                };
                let c = mix(old_c, new_c, local);
                let radius = if self.lite { 0.0 } else { 5.0 };
                painter.rect_filled(rect.shrink(1.0), radius, c);

                // координаты
                let dark_text = luminance(c) > 0.45;
                let cc = if dark_text {
                    alpha(Color32::from_rgb(40, 32, 26), 0.42)
                } else {
                    alpha(Color32::WHITE, 0.36)
                };
                if r == 0 {
                    text(
                        painter,
                        rect.right_bottom() + Vec2::new(-6.0, -4.0),
                        Align2::RIGHT_BOTTOM,
                        ((b'a' + f as u8) as char).to_string(),
                        10.0,
                        cc,
                    );
                }
                if f == 0 {
                    text(
                        painter,
                        rect.left_top() + Vec2::new(5.0, 4.0),
                        Align2::LEFT_TOP,
                        (r + 1).to_string(),
                        10.0,
                        cc,
                    );
                }
            }
        }

        // Последний ход: обе клетки — одна и та же заметная бирюзовая заливка
        // в обеих фазах. Раньше брали accent фазы: в шашках бирюзовый читался
        // хорошо, а в шахматах золотистый почти сливался с песочной и
        // коричневой клеткой — особенно на переходе светлая↔тёмная не было
        // видно, откуда пошла фигура. Цвет шашечного accent (111,217,229)
        // контрастирует и со светлой, и с тёмной шахматной клеткой.
        // Горит до следующего хода. У серии взятий `from` — начало серии,
        // `to` — итоговая клетка. Камень (`from == to`) — точка на пересечении,
        // её рисует `paint_go`.
        if let Some((from, to)) = g.last_move {
            if from != to {
                let hl = Palette::checkers().accent;
                painter.rect_filled(
                    layout.square_rect(from).shrink(1.0),
                    5.0,
                    alpha(hl, 0.30),
                );
                painter.rect_filled(
                    layout.square_rect(to).shrink(1.0),
                    5.0,
                    alpha(hl, 0.30),
                );
            }
        }

        // рамка внутри доски
        painter.rect_stroke(
            layout.board.expand(1.5),
            12.0,
            Stroke::new(1.0_f32, alpha(Color32::WHITE, 0.10)),
            egui::StrokeKind::Inside,
        );

        // выделение
        if let Some(sel) = g.selected {
            let rect = layout.square_rect(sel);
            painter.rect_filled(rect.shrink(1.0), 5.0, alpha(pal.accent, 0.14));
            painter.rect_stroke(
                rect.shrink(2.0),
                5.0,
                Stroke::new(2.0_f32, alpha(pal.accent, 0.85)),
                egui::StrokeKind::Inside,
            );
        }

        // Взятие в цепочке: клетка фигуры, которая продолжает бой. Рисуется
        // до фигур, как и остальные подсветки полей: иначе рамка ложится
        // поверх шашки, когда та ещё едет в эту клетку (анимация хода).
        if let Some(chain) = g.chain {
            let rect = layout.square_rect(chain);
            let t = 0.5 + 0.5 * (self.time * 5.0).sin();
            painter.rect_stroke(
                rect.shrink(2.0),
                5.0,
                Stroke::new(2.5_f32, alpha(pal.accent, 0.6 + 0.4 * t)),
                egui::StrokeKind::Inside,
            );
        }

        // наведение
        let hover_sq = ctx
            .input(|i| i.pointer.hover_pos())
            .and_then(|p| layout.square_at(p));
        if let Some(h) = hover_sq {
            if !g.is_locked() && !g.twilight_pause() {
                let target = g.legal.iter().any(|mv| mv.to == h);
                let own = g
                    .piece_at(h)
                    .map(|p| p.side == g.turn)
                    .unwrap_or(false);
                if target || own {
                    painter.rect_stroke(
                        layout.square_rect(h).shrink(1.5),
                        5.0,
                        Stroke::new(1.5_f32, alpha(pal.text, 0.35)),
                        egui::StrokeKind::Inside,
                    );
                    ctx.set_cursor_icon(CursorIcon::PointingHand);
                }
            }
        }

        // сумеречная дымка — под фигурами; без надписи, переход виден по анимации
        if g.trans > 0.0 {
            let a = bell(g.trans);
            painter.rect_filled(
                layout.board,
                8.0,
                alpha(Color32::from_rgb(48, 30, 62), 0.10 * a),
            );
        }

        // Все тонированные клетки-зоны рисуем ПОД фигурами: заливка помечает
        // клетку и не должна накрывать стоящую на ней фигуру. Обводки, кольца
        // и точки-подсказки остаются сверху — они не закрывают силуэт.
        if self.mode == Mode::Network && g.trans == 0.0 {
            if let Some((from, _)) = self.net_flash {
                painter.rect_filled(
                    layout.square_rect(from).shrink(1.0),
                    5.0,
                    alpha(pal.accent, 0.18),
                );
            }
        }
        for mv in &g.legal {
            if mv.captured.is_some() {
                painter.rect_filled(
                    layout.square_rect(mv.to).shrink(1.0),
                    5.0,
                    alpha(pal.danger, 0.16),
                );
            }
        }
        if let Some(k) = g.check_square() {
            let t = 0.5 + 0.5 * (self.time * 4.0).sin();
            painter.rect_filled(
                layout.square_rect(k).shrink(1.0),
                5.0,
                alpha(pal.danger, 0.14 + 0.10 * t),
            );
        }

        // фигуры
        let anim = self.active_move_anim(g);
        for r in 0..8usize {
            for f in 0..8usize {
                let sq = (f, r);
                let seed = f as f32 * 0.83 + r as f32 * 1.71;
                let base_size = layout.cell * 1.08;
                if let Some(piece) = g.piece_at(sq) {
                    // Задержанная миной фигура приглушена (под замком).
                    let piece_a = if piece.held { 0.55 } else { 1.0 };
                    let mut center = layout.square_rect(sq).center();
                    let mut size = base_size;
                    if let Some((from, to, t)) = anim {
                        if sq == to {
                            center = lerp_pos(
                                layout.square_rect(from).center(),
                                layout.square_rect(to).center(),
                                t,
                            );
                            size *= 1.0 + 0.06 * (std::f32::consts::PI * t).sin();
                        }
                    }
                    if g.selected == Some(sq) && g.trans == 0.0 {
                        center.y -= layout.cell * 0.035;
                    }
                    if g.selected == Some(sq) {
                        glow_dot(
                            painter,
                            center,
                            layout.cell * 0.42,
                            pal.accent,
                            0.55,
                        );
                    }
                    if self.pulse_on
                        && piece.side == g.turn
                        && g.trans == 0.0
                        && !g.is_over()
                        && g.pending_promotion.is_none()
                        && !g.moves_for(sq).is_empty()
                    {
                        let pulse = 0.5 + 0.5 * (self.time * 3.6 + seed * 0.35).sin();
                        if phase == Phase::Checkers {
                            let glow = if piece.side == Side::White {
                                Color32::from_rgb(255, 248, 236)
                            } else {
                                Color32::from_rgb(104, 108, 118)
                            };
                            art::draw_piece_glow(
                                painter,
                                center,
                                size,
                                piece.kind,
                                piece.side,
                                true,
                                glow,
                                0.18 + 0.28 * pulse,
                            );
                        } else if let Some(art) = self.piece_tex.get(piece.side, piece.kind) {
                            // «Дым» вокруг фигуры того, кто ходит: маска крупнее
                            // силуэта, привязанная к низу фигуры. Без привязки
                            // к низу ореол вылезает под фигурой светлым пятном.
                            let uv = Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0));
                            let base = center.y + size * 0.5;
                            let (col, a1, a2) = if piece.side == Side::White {
                                (
                                    Color32::from_rgb(255, 249, 238),
                                    0.14 + 0.22 * pulse,
                                    0.07 + 0.12 * pulse,
                                )
                            } else {
                                (
                                    Color32::from_rgb(74, 78, 90),
                                    0.16 + 0.22 * pulse,
                                    0.08 + 0.12 * pulse,
                                )
                            };
                            // Тень в пределах клетки: чуть больше силуэта, не больше.
                            for (scale, al) in [(1.05_f32, a2), (1.015_f32, a1)] {
                                let h = size * scale;
                                let r = Rect::from_min_max(
                                    Pos2::new(center.x - h * 0.5, base - h),
                                    Pos2::new(center.x + h * 0.5, base),
                                );
                                painter.image(art.mask.id(), r, uv, alpha(col, al));
                            }
                        }
                    }
                    if g.trans > 0.0 {
                        let dn = (center - layout.board.center()).length() / (board_diag * 0.5);
                        let local = smooth(((ring - dn) / 0.14).clamp(0.0, 1.0));
                        let near = (1.0 - ((ring - dn).abs() / 0.14)).clamp(0.0, 1.0);
                        let c = center + Vec2::new(0.0, -layout.cell * 0.05 * near);
                        let old_a = 1.0 - local;
                        let new_a = local;
                        let old_scale = 1.0 - 0.10 * local;
                        let new_scale = 0.90 + 0.10 * local;
                        glow_dot(
                            painter,
                            c,
                            layout.cell * 0.30,
                            Color32::from_rgb(255, 238, 206),
                            0.55 * near,
                        );
                        if near > 0.35 {
                            for k in 0..3u32 {
                                let ang = 1.7 * k as f32 + 0.9;
                                let rad = layout.cell * (0.18 + 0.10 * hash(k as f32 + sq.0 as f32));
                                sparkle(
                                    painter,
                                    c + Vec2::angled(ang) * rad,
                                    2.2,
                                    Color32::from_rgb(255, 226, 178),
                                    near * 0.6,
                                );
                            }
                        }
                        self.paint_piece(
                            painter,
                            c,
                            size * old_scale,
                            piece.kind,
                            piece.is_damka(),
                            piece.side,
                            &pal,
                            old_a * piece_a,
                            phase == Phase::Checkers,
                            None,
                            piece.bounded,
                        );
                        self.paint_piece(
                            painter,
                            c,
                            size * new_scale,
                            piece.kind,
                            piece.is_damka(),
                            piece.side,
                            &next,
                            new_a * piece_a,
                            phase.other() == Phase::Checkers,
                            None,
                            piece.bounded,
                        );
                    } else {
                        self.paint_piece(
                            painter,
                            center,
                            size,
                            piece.kind,
                            piece.is_damka(),
                            piece.side,
                            &pal,
                            piece_a,
                            phase == Phase::Checkers,
                            None,
                            piece.bounded,
                        );
                    }

                    // Король в шашках: красное пульсирующее кольцо поверх шашки —
                    // его можно взять, и это сразу поражение.
                    if piece.kind == Kind::King && !g.is_over() && g.trans == 0.0 {
                        if phase == Phase::Checkers {
                            // Тревожное кольцо — только когда короля реально
                            // бьют следующим ходом; иначе едва заметное.
                            let a = if g.king_under_attack(piece.side) {
                                1.0
                            } else {
                                0.30
                            };
                            art::draw_king_ring(painter, center, size, a, self.time);
                        } else if g.king_danger_after_flip(piece.side) {
                            // Шахматы, но смена фаз вот-вот: король окажется
                            // под боем — предупреждаем заранее.
                            art::draw_king_ring(painter, center, size, 0.9, self.time);
                        }
                    }
                    if let Some((csq, t)) = g.crowned_flash {
                        if csq == sq {
                            let rr = layout.cell * (0.5 + (1.0 - t) * 0.7);
                            painter.circle_stroke(
                                center,
                                rr,
                                Stroke::new(2.0_f32, alpha(pal.accent, t * 0.8)),
                            );
                        }
                    }
                }
            }
        }

        // «Ловушки»: камни, мины, кольца угроз и точки постановки —
        // поверх фигур: камни маленькие и лежат на углах клеток, силуэты
        // фигур не закрывают.
        if g.go_traps && g.nature == Nature::Hybrid {
            self.paint_go(ctx, painter, layout, g, &pal);
        }

        // «Ловушки»: задержанные миной фигуры — под замком: они не ходят до
        // смены фаз (шашки → шахматы). Замок рисуем после `paint_go` — поверх
        // контура зоны (иначе рамка перекрывает замок).
        if phase == Phase::Checkers {
            for r in 0..8usize {
                for f in 0..8usize {
                    if let Some(p) = g.piece_at((f, r)) {
                        if p.held {
                            draw_held_lock(
                                painter,
                                layout.square_rect((f, r)).center(),
                                layout.cell,
                                &pal,
                            );
                        }
                    }
                }
            }
        }

        // Сеть: отметка выбранной фигуры соперника. Как за доской — видно,
        // какой фигурой он взялся ходить, но не куда.
        if self.mode == Mode::Network && g.trans == 0.0 {
            if let Some(sq) = self.peer_picked {
                if let Some(piece) = g.piece_at(sq) {
                    let center = layout.square_rect(sq).center();
                    let size = layout.cell * 1.08;
                    glow_dot(painter, center, layout.cell * 0.46, pal.accent, 0.26);
                    if phase == Phase::Chess {
                        if let Some(art) = self.piece_tex.get(piece.side, piece.kind) {
                            let rect = Rect::from_center_size(center, Vec2::splat(size * 0.82));
                            let uv = Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0));
                            painter.image(
                                art.mask.id(),
                                rect,
                                uv,
                                // Тёмно-серый оттенок: фигура заметно «взята
                                // в руку», но не выглядит выбеленной.
                                alpha(Color32::from_rgb(122, 126, 138), 0.34),
                            );
                        }
                    } else {
                        painter.circle_filled(
                            center,
                            layout.cell * 0.40,
                            alpha(Color32::WHITE, 0.16),
                        );
                    }
                }
            }
        }

        // Срубленные фигуры плавно тают. В шахматах клетка взятия совпадает
        // с клеткой назначения, поэтому призрак рисуем поверх фигур:
        // атакующий постепенно проявляется сквозь исчезающего противника.
        // В «Ловушках» так же тают фигуры, снятые миной: у камня нет хода
        // (`anim` = None), но идёт `move_anim`; а жертвы мин, сработавших при
        // смене фаз, — отдельной анимацией `flip_anim`. Кого именно сняли
        // последним действием, знает `capture_log` (вид, дамка, сторона, клетка).
        let use_log = !self.review && self.final_ply.is_none();
        let last_ply = g.history.len();
        let move_ghost_t = match anim {
            Some((_, _, t)) => Some(t),
            None if g.move_anim < 1.0 => Some(art::ease_out(g.move_anim)),
            None => None,
        };
        let mut ghost_drawn = false;
        if let Some(t) = move_ghost_t {
            let ghost = (1.0 - t).powf(0.65);
            if use_log {
                for (i, n) in g.capture_log.iter().enumerate() {
                    // Записи последнего полухода; жертвы «вспышки» мин при
                    // смене фаз рисует отдельный цикл ниже (flip_anim).
                    if n.ply != last_ply || (g.flip_anim < 1.0 && i >= g.flip_anim_from) {
                        continue;
                    }
                    ghost_drawn = true;
                    self.paint_capture_ghost(
                        painter, layout, &pal, n.sq, n.kind, n.damka, n.side, t, ghost, g.phase,
                    );
                }
            }
            if !ghost_drawn {
                // Разбор/листание и старые логи без `capture_log` — как раньше,
                // по одному `last_capture` из снимка.
                if let Some((cap, victim)) = g.last_capture {
                    self.paint_capture_ghost(
                        painter,
                        layout,
                        &pal,
                        cap,
                        victim.kind,
                        victim.is_damka(),
                        victim.side,
                        t,
                        ghost,
                        g.phase,
                    );
                }
            }
        }
        if use_log && g.flip_anim < 1.0 {
            let t = art::ease_out(g.flip_anim);
            let ghost = (1.0 - t).powf(0.65);
            for n in g.capture_log.iter().skip(g.flip_anim_from) {
                self.paint_capture_ghost(
                    painter, layout, &pal, n.sq, n.kind, n.damka, n.side, t, ghost, g.phase,
                );
            }
        }

        // Обязательное взятие: красная пульсация на шашке, которая должна бить.
        let forced = g.forced_capture_squares();
        if !forced.is_empty() {
            let pulse = 0.5 + 0.5 * (self.time * 4.6).sin();
            let red = Color32::from_rgb(255, 76, 76);
            for sq in forced {
                let center = layout.square_rect(sq).center();
                painter.circle_filled(
                    center,
                    layout.cell * 0.50,
                    alpha(red, 0.035 + 0.045 * pulse),
                );
                painter.circle_stroke(
                    center,
                    layout.cell * 0.47,
                    Stroke::new(3.0_f32, alpha(red, 0.45 + 0.42 * pulse)),
                );
                painter.circle_stroke(
                    center,
                    layout.cell * 0.38,
                    Stroke::new(1.5_f32, alpha(red, 0.30 + 0.35 * pulse)),
                );
            }
        }

        // Сеть: показываем последнее взятие так же наглядно, как компьютер
        // показывает свою жертву — кольцо на взятой клетке и линия от фигуры.
        if self.mode == Mode::Network && g.trans == 0.0 {
            if let Some((from, cap)) = self.net_flash {
                let from_rect = layout.square_rect(from);
                let cap_rect = layout.square_rect(cap);
                let pulse = 0.5 + 0.5 * (self.time * 5.0).sin();
                if cap != from {
                    painter.line_segment(
                        [from_rect.center(), cap_rect.center()],
                        Stroke::new(2.0_f32, alpha(pal.danger, 0.30 + 0.25 * pulse)),
                    );
                    painter.circle_stroke(
                        cap_rect.center(),
                        layout.cell * 0.46,
                        Stroke::new(2.0_f32, alpha(pal.danger, 0.35 + 0.35 * pulse)),
                    );
                    painter.circle_stroke(
                        cap_rect.center(),
                        layout.cell * 0.38,
                        Stroke::new(1.5_f32, alpha(pal.danger, 0.25 + 0.30 * pulse)),
                    );
                }
            }
        }

        // Компьютер выбрал ход: пунктирные рамки убрали — они дублировали
        // заливку, которую клетки получат после хода. Остаётся красная
        // отметка жертвы: кольца на клетке и линия от фигуры.
        if let Some(mv) = self.ai_preview {
            if self.mode == Mode::Computer && g.turn == self.ai_side() && !g.is_over() {
                let pulse = 0.5 + 0.5 * (self.time * 5.0).sin();
                if mv.from == mv.to {
                    // Камень: кольцо на точке постановки; если мина кого-то
                    // снимает — красное кольцо на жертве и линия к ней.
                    if let Some(v) = traps::vertex_of_sq(mv.from) {
                        let (i, j) = traps::vertex_sq(v);
                        let c = Pos2::new(
                            layout.board.left() + i as f32 * layout.cell,
                            layout.board.bottom() - j as f32 * layout.cell,
                        );
                        painter.circle_stroke(
                            c,
                            layout.cell * 0.25,
                            Stroke::new(2.0_f32, alpha(pal.accent, 0.90)),
                        );
                        if let Some(victim) = stone_victim(g, v) {
                            let rect = layout.square_rect(victim);
                            painter.line_segment(
                                [c, rect.center()],
                                Stroke::new(2.0_f32, alpha(pal.danger, 0.30 + 0.25 * pulse)),
                            );
                            painter.circle_stroke(
                                rect.center(),
                                layout.cell * 0.46,
                                Stroke::new(2.0_f32, alpha(pal.danger, 0.35 + 0.35 * pulse)),
                            );
                            painter.circle_stroke(
                                rect.center(),
                                layout.cell * 0.38,
                                Stroke::new(1.5_f32, alpha(pal.danger, 0.25 + 0.30 * pulse)),
                            );
                        }
                    }
                } else {
                    let from_rect = layout.square_rect(mv.from);
                    if let Some(cap) = mv.captured {
                        let rect = layout.square_rect(cap);
                        painter.line_segment(
                            [from_rect.center(), rect.center()],
                            Stroke::new(2.0_f32, alpha(pal.danger, 0.30 + 0.25 * pulse)),
                        );
                        painter.circle_stroke(
                            rect.center(),
                            layout.cell * 0.46,
                            Stroke::new(2.0_f32, alpha(pal.danger, 0.35 + 0.35 * pulse)),
                        );
                        painter.circle_stroke(
                            rect.center(),
                            layout.cell * 0.38,
                            Stroke::new(1.5_f32, alpha(pal.danger, 0.25 + 0.30 * pulse)),
                        );
                    }
                }
            }
        }

        // Финальная демонстрация мата: красные линии атак и жёлтые линии
        // окружения включаются независимо.
        if (self.mate_lines || self.mate_escape) && g.is_over() && g.phase == Phase::Chess {
            if let game::Status::Win { side, reason } = &g.status {
                if reason.contains("мат") {
                    if let Some(king) = g.king_sq(side.other()) {
                        let kc = layout.square_rect(king).center();
                        let attackers = g.attackers_to(king, *side);
                        let pulse = 0.5 + 0.5 * (self.time * 3.2).sin();
                        if self.mate_lines {
                        painter.circle_stroke(
                            kc,
                            layout.cell * (0.48 + 0.04 * pulse),
                            Stroke::new(2.5_f32, alpha(pal.danger, 0.65)),
                        );
                        painter.circle_stroke(
                            kc,
                            layout.cell * 0.36,
                            Stroke::new(1.5_f32, alpha(pal.danger, 0.45)),
                        );
                        for (from, kind) in &attackers {
                            let from = *from;
                            let kind = *kind;
                            let fc = layout.square_rect(from).center();
                            // Отступаем от центра к краю силуэта: линия выходит
                            // из-под фигуры, а не протыкает её насквозь.
                            let start_dir = (kc - fc).normalized();
                            let fs = fc + start_dir * layout.cell * 0.30;
                            // Конец — у края короля: пунктир не должен просвечивать
                            // сквозь его силуэт.
                            let ke = kc - start_dir * layout.cell * 0.30;
                            let path: Vec<Pos2> = if kind == Kind::Knight {
                                let corner = if (from.0 as i32 - king.0 as i32).abs() == 1 {
                                    (king.0, from.1)
                                } else {
                                    (from.0, king.1)
                                };
                                vec![fs, layout.square_rect(corner).center(), ke]
                            } else {
                                vec![fs, ke]
                            };
                            for pair in path.windows(2) {
                                // Пунктир: тёмная подложка для контраста и цветной штрих.
                                let seg = [pair[0], pair[1]];
                                painter.extend(egui::Shape::dashed_line(
                                    &seg,
                                    Stroke::new(6.0_f32, Color32::from_black_alpha(70)),
                                    9.0,
                                    6.0,
                                ));
                                painter.extend(egui::Shape::dashed_line(
                                    &seg,
                                    Stroke::new(2.6_f32, alpha(pal.danger, 0.40 + 0.25 * pulse)),
                                    9.0,
                                    6.0,
                                ));
                            }
                            painter.circle_stroke(
                                fc,
                                layout.cell * 0.36,
                                Stroke::new(1.6_f32, alpha(pal.danger, 0.70)),
                            );
                            let dir = (kc - fc).normalized();
                            let perp = Vec2::new(-dir.y, dir.x);
                            let tip = kc - dir * layout.cell * 0.34;
                            let base = tip - dir * layout.cell * 0.26;
                            painter.add(egui::Shape::convex_polygon(
                                vec![
                                    tip,
                                    base + perp * layout.cell * 0.16,
                                    base - perp * layout.cell * 0.16,
                                ],
                                alpha(pal.danger, 0.85),
                                Stroke::NONE,
                            ));
                        }
                        }

                        // Жёлтые линии: другие фигуры победившей стороны держат
                        // клетки вокруг короля — видно, что ему некуда идти.
                        if self.mate_escape {
                        let yellow = Color32::from_rgb(240, 205, 100);
                        let mut escape_lines: Vec<(Square, Square)> = Vec::new();
                        for dx in -1i32..=1 {
                            for dy in -1i32..=1 {
                                if dx == 0 && dy == 0 {
                                    continue;
                                }
                                let nx = king.0 as i32 + dx;
                                let ny = king.1 as i32 + dy;
                                if !(0..8).contains(&nx) || !(0..8).contains(&ny) {
                                    continue;
                                }
                                let sq = (nx as usize, ny as usize);
                                if g.piece_at(sq).is_some() {
                                    continue;
                                }
                                for (from, _) in g.attackers_to(sq, *side) {
                                    if from == king {
                                        continue;
                                    }
                                    if attackers.iter().any(|(f, _)| *f == from) {
                                        continue;
                                    }
                                    escape_lines.push((from, sq));
                                }
                            }
                        }
                        for (from, sq) in escape_lines {
                            let fc = layout.square_rect(from).center();
                            let sc = layout.square_rect(sq).center();
                            let dir = (sc - fc).normalized();
                            let fs = fc + dir * layout.cell * 0.28;
                            let seg = [fs, sc];
                            painter.extend(egui::Shape::dashed_line(
                                &seg,
                                Stroke::new(5.0_f32, Color32::from_black_alpha(60)),
                                7.0,
                                5.0,
                            ));
                            painter.extend(egui::Shape::dashed_line(
                                &seg,
                                Stroke::new(2.0_f32, alpha(yellow, 0.55 + 0.25 * pulse)),
                                7.0,
                                5.0,
                            ));
                            painter.circle_stroke(
                                sc,
                                layout.cell * 0.18,
                                Stroke::new(1.4_f32, alpha(yellow, 0.65)),
                            );
                        }
                        }
                    }
                }
            }
        }

        // подсказки ходов
        for mv in &g.legal {
            let rect = layout.square_rect(mv.to);
            if mv.captured.is_some() {
                painter.rect_stroke(
                    rect.shrink(4.0),
                    5.0,
                    Stroke::new(2.0_f32, alpha(pal.danger, 0.8)),
                    egui::StrokeKind::Inside,
                );
            } else {
                let c = rect.center();
                let r = layout.cell * 0.10;
                painter.circle_filled(c, r, alpha(pal.accent, 0.55));
                painter.circle_stroke(c, r, Stroke::new(1.0_f32, alpha(pal.accent, 0.8)));
            }
        }

        // шах
        if let Some(k) = g.check_square() {
            let rect = layout.square_rect(k);
            let t = 0.5 + 0.5 * (self.time * 4.0).sin();
            painter.rect_stroke(
                rect.shrink(2.0),
                5.0,
                Stroke::new(2.0_f32, alpha(pal.danger, 0.55 + 0.35 * t)),
                egui::StrokeKind::Inside,
            );
        }

        // пауза
        if g.paused && !g.is_over() {
            // В сети с включённой галкой на паузе доступен чат: 5 строк.
            let chat = self.mode == Mode::Network && self.net_chat_in_pause;
            // Как в предигровом режиме: лёгкая вуаль, а не плотная заливка.
            painter.rect_filled(
                layout.board,
                10.0,
                Color32::from_black_alpha(if chat {
                    PAUSE_CHAT_VEIL_ALPHA
                } else {
                    PAUSE_VEIL_ALPHA
                }),
            );
            let panel = if chat {
                // Половина прежней высоты: заголовок, несколько строк чата
                // и поле ввода. Всё, что не влезло, листается бегунком.
                Rect::from_center_size(layout.board.center(), Vec2::new(520.0, 160.0))
            } else if self.net_left {
                // Одна строка без подписи: плашка ниже и с равными отступами.
                Rect::from_center_size(layout.board.center(), Vec2::new(380.0, 74.0))
            } else {
                Rect::from_center_size(layout.board.center(), Vec2::new(380.0, 92.0))
            };
            // Плашка как в предигровом режиме: мягкая тень под ней.
            painter.rect_filled(
                panel.translate(Vec2::new(0.0, 10.0)),
                20.0,
                Color32::from_black_alpha(48),
            );
            // Фон — тот же градиент, что у фона игры: во время сумерек цвета
            // фаз смешиваются точно так же, как фон за доской.
            let next_pal = Palette::for_phase(g.phase.other());
            let mixed = blend(pal, next_pal, smooth(g.trans) * 0.7);
            let tex = Self::pause_gradient(
                ctx,
                &mut self.pause_grad,
                mixed.bg_top,
                mixed.bg_bottom,
                if chat {
                    PAUSE_CHAT_ALPHA
                } else {
                    PAUSE_PLAQUE_ALPHA
                },
                panel.size(),
                20.0,
            );
            painter.image(
                tex.id(),
                panel,
                Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0)),
                Color32::WHITE,
            );
            painter.rect_stroke(
                panel,
                20.0,
                Stroke::new(1.0_f32, alpha(pal.accent, 0.34)),
                egui::StrokeKind::Inside,
            );
            // Заголовок — того же кегля и с той же тенью, что у предигровой плашки.
            // Если соперник вышел, плашка и есть это сообщение.
            let title = if self.net_left {
                i18n::tr("Соперник вышел из игры")
            } else {
                "Пауза"
            };
            let title_pos = Pos2::new(
                panel.center().x,
                if chat {
                    panel.top() + 24.0
                } else if self.net_left {
                    panel.center().y
                } else {
                    panel.center().y - 14.0
                },
            );
            painter.text(
                title_pos + Vec2::new(0.0, 1.4),
                Align2::CENTER_CENTER,
                title,
                FontId::proportional(22.0),
                Color32::from_black_alpha(150),
            );
            painter.text(
                title_pos,
                Align2::CENTER_CENTER,
                title,
                FontId::proportional(22.0),
                Color32::from_rgb(246, 243, 252),
            );
            if chat {
                // Лента сообщений: переносим по словам и прокручиваем,
                // а не сжимаем шрифт под ширину панели.
                let msg_rect = Rect::from_min_max(
                    Pos2::new(panel.left() + 16.0, panel.top() + 44.0),
                    Pos2::new(panel.right() - 26.0, panel.bottom() - 46.0),
                );
                let font = FontId::proportional(11.5);
                let mut galleys = Vec::new();
                let mut total_h = 0.0f32;
                for (msg, mine, _) in &self.net_chat {
                    let prefix = if *mine {
                        i18n::tr("вы").to_string()
                    } else {
                        i18n::tr("соперник").to_string()
                    };
                    let line = format!("{}: {}", prefix, msg);
                    let color = if *mine { pal.accent } else { pal.text };
                    let galley = painter.layout(line, font.clone(), color, msg_rect.width());
                    total_h += galley.size().y + 4.0;
                    galleys.push(galley);
                }
                let max_scroll = (total_h - msg_rect.height()).max(0.0);
                // Колесо над лентой листает историю.
                if max_scroll > 0.5 {
                    let hovered = ui
                        .input(|i| i.pointer.latest_pos())
                        .map(|pos| msg_rect.contains(pos))
                        .unwrap_or(false);
                    if hovered {
                        let wheel = ui.input(|i| i.raw_scroll_delta.y);
                        if wheel.abs() > 0.1 {
                            self.pause_chat_scroll =
                                (self.pause_chat_scroll - wheel * 0.6).clamp(0.0, max_scroll);
                        }
                    }
                }
                self.pause_chat_scroll = self.pause_chat_scroll.clamp(0.0, max_scroll);
                let clip = painter.with_clip_rect(msg_rect);
                // Снизу вверх: свежие сообщения всегда у нижнего края.
                let mut cy = msg_rect.bottom() + self.pause_chat_scroll;
                for galley in galleys.iter().rev() {
                    let h = galley.size().y;
                    cy -= h;
                    if cy + h > msg_rect.top() - 6.0 && cy < msg_rect.bottom() + 6.0 {
                        clip.galley(Pos2::new(msg_rect.left(), cy), galley.clone(), pal.text);
                    }
                    cy -= 4.0;
                }
                // Бегунок, когда история не влезает.
                if max_scroll > 0.5 {
                    let track = Rect::from_min_max(
                        Pos2::new(panel.right() - 20.0, msg_rect.top()),
                        Pos2::new(panel.right() - 16.0, msg_rect.bottom()),
                    );
                    painter.rect_filled(track, 2.0, alpha(Color32::WHITE, 0.08));
                    let thumb_h = (msg_rect.height() / total_h * track.height()).max(20.0);
                    let thumb_y = track.top()
                        + (self.pause_chat_scroll / max_scroll) * (track.height() - thumb_h);
                    painter.rect_filled(
                        Rect::from_min_size(
                            Pos2::new(track.left(), thumb_y),
                            Vec2::new(track.width(), thumb_h),
                        ),
                        2.0,
                        alpha(pal.accent, 0.55),
                    );
                }
                // ввод: поле и кнопка
                let input = Rect::from_min_size(
                    Pos2::new(panel.left() + 16.0, panel.bottom() - 40.0),
                    Vec2::new(panel.width() - 32.0 - 92.0, 28.0),
                );
                rr(
                    painter,
                    input,
                    8.0,
                    alpha(Color32::WHITE, 0.05),
                    Stroke::new(1.0_f32, alpha(Color32::WHITE, 0.10)),
                );
                let field = egui::TextEdit::singleline(&mut self.net_chat_input)
                    .font(FontId::proportional(12.5))
                    .text_color(pal.text)
                    .frame(false);
                let resp = ui.put(input.shrink2(Vec2::new(8.0, 0.0)), field);
                // Подсказку рисуем сами: штатная подсказка TextEdit сидит
                // у верхнего края поля и выглядит съехавшей.
                if self.net_chat_input.is_empty() {
                    text(
                        painter,
                        Pos2::new(input.left() + 10.0, input.center().y),
                        Align2::LEFT_CENTER,
                        "сообщение…",
                        11.5,
                        alpha(pal.text_dim, 0.75),
                    );
                }
                let send = Rect::from_min_size(
                    Pos2::new(input.right() + 8.0, input.top()),
                    Vec2::new(84.0, 28.0),
                );
                let enter = ui.input(|i| i.key_pressed(egui::Key::Enter))
                    && self.pause_chat_focused;
                let clicked = button(ui, send, "Отправить", false, &pal, 11.0);
                self.pause_chat_focused = resp.has_focus();
                if clicked || enter {
                    // Отправляем вручную: &self.game занят ниже по функции,
                    // поэтому вызов net_chat_send() здесь не проходит по заимствованиям.
                    let text = self.net_chat_input.trim().to_string();
                    if !text.is_empty() {
                        self.net_chat_input.clear();
                        self.net_chat
                            .push((text.clone(), true, web_time::Instant::now()));
                        self.net_send(net::OutMsg::Chat(text));
                    }
                }
            } else if !self.net_left {
                let hint = match self.pause_side {
                    Some(side) if self.mode == Mode::Network => i18n::trf(
                        "Пауза · {side} · Нажмите пробел, чтобы продолжить",
                        &[("side", &side_word(side))],
                    ),
                    _ => i18n::tr("Нажмите пробел, чтобы продолжить").to_string(),
                };
                painter.text(
                    Pos2::new(panel.center().x, panel.center().y + 20.0),
                    Align2::CENTER_CENTER,
                    &hint,
                    FontId::proportional(12.0),
                    Color32::from_rgb(226, 222, 240),
                );
            }
        }

        // сумеречный переход: волна от центра
        if g.trans > 0.0 {
            let t = g.trans;
            let center = layout.board.center();
            let ring_r = (m * 1.25 * (board_diag * 0.5)).min(board_diag * 0.54);
            let a = bell(t);
            let warm = Color32::from_rgb(248, 226, 186);
            let clip = painter.with_clip_rect(layout.board);

            for i in 0..3 {
                let rr = (ring_r - i as f32 * 9.0).max(6.0);
                clip.circle_stroke(
                    center,
                    rr,
                    Stroke::new(
                        2.2 - i as f32 * 0.5,
                        alpha(warm, a * (0.55 - i as f32 * 0.13)),
                    ),
                );
            }
            clip.circle_stroke(
                center,
                ring_r,
                Stroke::new(12.0_f32, alpha(warm, a * 0.10)),
            );

            for i in 0..30u32 {
                let ang = i as f32 * 0.2417 + t * 0.8;
                let rad = ring_r * (0.94 + 0.09 * hash(i as f32 * 3.1));
                let p = center + Vec2::angled(ang) * rad;
                if layout.board.contains(p) {
                    sparkle(&clip, p, 2.0 + hash(i as f32) * 2.5, warm, a * 0.8);
                }
            }

            let veil = alpha(Color32::from_rgb(255, 232, 196), 0.03 * a);
            painter.rect_filled(layout.board, 6.0, veil);
        }

        // подпись под доской не нужна — всё в шапке
        let _ = painter;
    }

    /// Срубленные фигуры по бокам доски: белые слева, чёрные справа.
    /// Природа совпадает с текущей фазой: в шахматах — фигуры, в шашках —
    /// шашки с шахматными метками.
    fn paint_captured(&self, painter: &egui::Painter, layout: &Layout) {
        if self.captured_view == CapturedView::Hidden {
            return;
        }
        // В партии — история игрока, в лобби — демонстрация: «Срублено»
        // включено по умолчанию, значит и в attract-режиме должно быть видно,
        // кто кого съел.
        let src = if self.started { &self.game } else { &self.demo };
        let total = src.history.len();
        let limit = if self.review {
            self.review_ply.min(total)
        } else if let Some(ply) = self.final_ply {
            ply.min(total)
        } else {
            total
        };
        let (white_lost, black_lost) = captured_views(src, limit);
        if white_lost.is_empty() && black_lost.is_empty() {
            return;
        }
        // Вариант показа из настроек: какая сторона слева, а какая справа.
        let (left_list, left_side, right_list, right_side) = match self.captured_view {
            CapturedView::WhiteLeft => (&white_lost, Side::White, &black_lost, Side::Black),
            CapturedView::BlackLeft => (&black_lost, Side::Black, &white_lost, Side::White),
            CapturedView::Hidden => return,
        };
        let pal = Palette::for_phase(src.phase);
        let checkers = src.phase == Phase::Checkers;
        // Значки камней у срубленных — только в шашечной фазе (в шахматной
        // камни спят: в панели и у срубленных их нет, на поле — только камни).
        let traps_on = src.go_traps && src.nature == Nature::Hybrid && src.phase == Phase::Checkers;
        // Такой же размер, как фигуры на доске; если места мало — уменьшаем.
        let board_size = layout.cell * 1.08;
        let frame = layout.frame;
        let left_area = Rect::from_min_max(
            Pos2::new(layout.full.left() + 4.0, frame.top()),
            Pos2::new(frame.left() - 8.0, frame.bottom()),
        );
        let right_area = Rect::from_min_max(
            Pos2::new(frame.right() + 8.0, frame.top()),
            Pos2::new(layout.panel.left() - 10.0, frame.bottom()),
        );
        // Размер общий для обеих сторон. В столбике не больше восьми
        // фигур (как ряд на доске), остальные уходят в следующий столбик:
        // так порядок по весу читается сверху вниз и фигуры не мельчают.
        let rows_cap = 8.0_f32;
        let mut size = board_size.max(12.0);
        for (area, list) in [(&left_area, left_list), (&right_area, right_list)] {
            if list.is_empty() {
                continue;
            }
            // Столько столбцов займёт раскладка (с перераспределением
            // «пешки | сильные»), по ширине на них и делим место.
            let cols = capture_columns(list, rows_cap as usize).len().max(1) as f32;
            let by_width = ((area.width() / cols) - 6.0).max(12.0);
            let by_height = ((area.height() / rows_cap) / 1.15).max(12.0);
            size = size.min(by_width).min(by_height);
        }
        self.paint_capture_side(
            painter, left_list, left_side, left_area, true, size, &pal, checkers, traps_on,
        );
        self.paint_capture_side(
            painter, right_list, right_side, right_area, false, size, &pal, checkers, traps_on,
        );
    }

    /// Срубленные фигуры одной стороны вдоль края доски.
    ///
    /// Ряд выравнивается к нужному краю и центрируется по вертикали: список
    /// не должен «прилипать» к верху, даже если фигур мало. В шашечной фазе
    /// «Ловушек» у каждой фигуры — значок камней: 1–2 камешка за обычное
    /// взятие или перечёркнутый камешек за снятую миной (камней не дала);
    /// в шахматной фазе значков нет (камни спят).
    #[allow(clippy::too_many_arguments)]
    fn paint_capture_side(
        &self,
        painter: &egui::Painter,
        list: &[CapturedItem],
        side: Side,
        area: Rect,
        align_right: bool,
        size: f32,
        pal: &Palette,
        checkers: bool,
        traps_on: bool,
    ) {
        if list.is_empty() || area.width() < 14.0 || area.height() < 28.0 {
            return;
        }
        let step = size * 1.15;
        let rows = ((area.height() / step).floor() as usize).max(1).min(8);
        // Раскладка: один столбец, пока влезает; если столбец заполнен
        // доверху — два: пешки в первом, сильные во втором (по убыванию
        // ценности). Каждый столбец центрируется по высоте отдельно.
        let cols = capture_columns(list, rows);
        for (c, col) in cols.iter().enumerate() {
            let top = area.center().y - col.len() as f32 * step * 0.5 + (step - size) * 0.5;
            let cx = if align_right {
                area.right() - size * 0.5 - c as f32 * step
            } else {
                area.left() + size * 0.5 + c as f32 * step
            };
            for (r, &i) in col.iter().enumerate() {
                let item = &list[i];
                let cy = top + size * 0.5 + r as f32 * step;
                // Тёмные шахматные фигуры на тёмном фоне теряются — обводим
                // светлым. Шашки и так читаются, их не трогаем.
                if side == Side::Black && !checkers {
                    self.paint_capture_outline(painter, item.kind, Pos2::new(cx, cy), size, false);
                }
                // Слегка приглушены: это память о бое, а не фигуры на доске.
                self.paint_piece(
                    painter,
                    Pos2::new(cx, cy),
                    size,
                    item.kind,
                    item.damka,
                    side,
                    pal,
                    0.9,
                    checkers,
                    None,
                false,
            );
                if traps_on {
                    self.paint_capture_stone_badge(
                        painter,
                        Pos2::new(cx, cy),
                        size,
                        side,
                        item.stones,
                        item.mine,
                        pal,
                        checkers,
                    );
                }
            }
        }
    }

    /// Значок камней у срубленной фигуры: камешек за каждый камень, который
    /// она дала владельцу (1 — простая, 2 — сильная), или перечёркнутый
    /// камешек, если фигура снята миной и камней не дала. Стоит **по центру
    /// нижнего края** фигуры. В шашечной фазе — на тёмной подложке-капсуле
    /// (круглая шашка), в шахматной — только камешки, без подложки.
    #[allow(clippy::too_many_arguments)]
    fn paint_capture_stone_badge(
        &self,
        painter: &egui::Painter,
        center: Pos2,
        size: f32,
        side: Side,
        stones: u8,
        mine: bool,
        pal: &Palette,
        checkers: bool,
    ) {
        if !mine && stones == 0 {
            return;
        }
        let r = (size * 0.105).clamp(3.0, 6.0);
        let gap = r * 0.55;
        let pad = (r * 0.42).max(1.6);
        let n = stones.min(2) as f32;
        let w = if mine {
            2.0 * r + 2.0 * pad
        } else {
            n * 2.0 * r + (n - 1.0) * gap + 2.0 * pad
        };
        let h = 2.0 * r + 2.0 * pad;
        // По центру нижнего края: у шашки край — окружность радиуса size/2,
        // у шахматной фигуры картинка 0.82 от размера (низ — 0.41).
        let anchor = Pos2::new(
            center.x,
            center.y + size * if checkers { 0.50 } else { 0.42 },
        );
        let pill = Rect::from_center_size(anchor, Vec2::new(w, h));
        if checkers {
            painter.rect_filled(pill, h * 0.5, Color32::from_black_alpha(150));
            painter.rect_stroke(
                pill,
                h * 0.5,
                Stroke::new(1.0_f32, alpha(Color32::WHITE, 0.16)),
                egui::StrokeKind::Inside,
            );
        }
        if mine {
            // Перечёркнутый камешек: фигура снята миной — камней не дала.
            let c = anchor;
            let col = alpha(pal.danger, 0.95);
            painter.circle_stroke(c, r * 0.82, Stroke::new((r * 0.22).max(1.1), col));
            let d = r * 0.52;
            painter.line_segment(
                [c + Vec2::new(-d, -d), c + Vec2::new(d, d)],
                Stroke::new((r * 0.26).max(1.2), col),
            );
            return;
        }
        let total = n * 2.0 * r + (n - 1.0) * gap;
        let mut cx = anchor.x - total * 0.5 + r;
        for _ in 0..stones.min(2) {
            paint_stone_gem(painter, Pos2::new(cx, anchor.y), r, side);
            cx += 2.0 * r + gap;
        }
    }

    /// Призрак срубленной фигуры: тает и чуть уменьшается — одинаково для
    /// обычного взятия и для жертв мин (камешков-мин). `t` — прогресс 0..1,
    /// `ghost` — остаток прозрачности `(1 − t)^0.65`.
    #[allow(clippy::too_many_arguments)]
    fn paint_capture_ghost(
        &self,
        painter: &egui::Painter,
        layout: &Layout,
        pal: &Palette,
        sq: Square,
        kind: Kind,
        damka: bool,
        side: Side,
        t: f32,
        ghost: f32,
        phase: Phase,
    ) {
        let center = layout.square_rect(sq).center();
        glow_dot(painter, center, layout.cell * 0.32, pal.danger, 0.30 * ghost);
        self.paint_piece(
            painter,
            center,
            layout.cell * 1.08 * (1.0 - 0.25 * t),
            kind,
            damka,
            side,
            pal,
            ghost * 0.9,
            phase == Phase::Checkers,
            None,
        false,
            );
    }

    /// Светлый ободок вокруг срубленной чёрной фигуры: на тёмном фоне
    /// силуэт иначе сливается. Маска фигуры рисуется чуть крупнее и цветная
    /// фигура закрывает её изнутри, оставляя ровный контур.
    fn paint_capture_outline(
        &self,
        painter: &egui::Painter,
        kind: Kind,
        center: Pos2,
        size: f32,
        checkers: bool,
    ) {
        let show_icon = self.show_checker_icons && kind != Kind::Pawn;
        let royal = kind == Kind::King && !show_icon;
        let art = if checkers {
            self.piece_tex.checker_art(Side::Black, false, royal)
        } else {
            self.piece_tex.get(Side::Black, kind)
        };
        let Some(art) = art else {
            return;
        };
        let uv = Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0));
        // Фигуры рисуются с коэффициентом 0.82, шашки — в полный размер.
        let base = if checkers { size } else { size * 0.82 };
        // Контур «толщиной в пиксель»: маска несколько раз сдвигается вокруг
        // силуэта. Один увеличенный слой давал неровный ободок — на тонких
        // деталях он толще, на широких тоньше.
        let d = (base * 0.030).clamp(0.7, 2.0);
        let rim = alpha(Color32::from_rgb(204, 204, 204), 0.95);
        let outline = [
            (1.0, 0.0),
            (-1.0, 0.0),
            (0.0, 1.0),
            (0.0, -1.0),
            (0.7, 0.7),
            (0.7, -0.7),
            (-0.7, 0.7),
            (-0.7, -0.7),
        ];
        for (dx, dy) in outline {
            let c = center + Vec2::new(dx * d, dy * d);
            painter.image(
                art.mask.id(),
                Rect::from_center_size(c, Vec2::splat(base)),
                uv,
                rim,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    /// Рисует одну фигуру: текстура из пака, иначе векторный набор `art`.
    ///
    /// Приоритет у текстуры: пак — это пользовательская замена, и она должна
    /// перекрывать встроенный вид. Метки (корона дамки, кольцо короля)
    /// дорисовываются поверх любого варианта, чтобы обозначения не терялись.
    fn paint_piece(
        &self,
        painter: &egui::Painter,
        center: Pos2,
        size: f32,
        kind: Kind,
        damka: bool,
        side: Side,
        pal: &Palette,
        a: f32,
        checkers_form: bool,
        _hole: Option<Color32>,
        bounded: bool,
    ) {
        if a <= 0.01 {
            return;
        }
        if !checkers_form {
            if let Some(art) = self.piece_tex.get(side, kind) {
                // Пропорции фигур заложены в самих SVG (пешка меньше),
                // здесь — общий масштаб, чтобы фигуры не упирались в клетку.
                let s = size * 0.82;
                let rect = Rect::from_center_size(center, Vec2::splat(s));
                let uv = Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0));
                painter.image(art.color.id(), rect, uv, alpha(Color32::WHITE, a));
                return;
            }
        }
        if checkers_form {
            let show_icon = self.show_checker_icons && kind != Kind::Pawn;
            let is_king = kind == Kind::King;
            // Король отмечается красным кругом, а не короной дамки.
            let damka_mark = damka && !is_king;
            // Разжалованный миной король (bounded) потерял дамку: кольца-короны
            // нет — вместо него маленькая королевская точка.
            let royal = is_king && !show_icon && !bounded;
            // Иконка-силуэт фигуры: маска из того же SVG — сплошная заливка,
            // ровно по центру шашки, меньше диаметра, без артефактов.
            let draw_icon = |painter: &egui::Painter| {
                if !show_icon {
                    return;
                }
                if let Some(ico) = self.icon_tex.get(side, kind) {
                    let uv = Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0));
                    let tint = if side == Side::White {
                        alpha(Color32::from_rgb(46, 34, 22), a * 0.92)
                    } else {
                        alpha(Color32::from_rgb(240, 231, 209), a * 0.92)
                    };
                    painter.image(
                        ico.mask.id(),
                        Rect::from_center_size(center, Vec2::splat(size * 0.34)),
                        uv,
                        tint,
                    );
                } else {
                    art::draw_checker_icon(painter, center, size, kind, side, a);
                }
            };
            if let Some(art) = self.piece_tex.checker_art(side, damka_mark, royal) {
                let rect = Rect::from_center_size(center, Vec2::splat(size));
                let uv = Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0));
                painter.image(art.color.id(), rect, uv, alpha(Color32::WHITE, a));
            } else {
                // Корона и метка рисуются отдельно, поверх иконки фигуры.
                draw_checker(painter, center, size, damka_mark, false, side, pal, a);
            }
            // Иконка фигуры — вписывается в круг дамки.
            draw_icon(painter);
            // Корона дамки — поверх фигуры.
            if damka_mark && !self.piece_tex.has_damka(side) {
                art::draw_damka_crown(painter, center, size, side, a);
            }
            if is_king && bounded {
                art::draw_royal_dot(painter, center, size, side, a);
            } else if is_king && !self.piece_tex.has_royal(side) {
                art::draw_king_circle(painter, center, size, side, a);
            }
            return;
        } else {
            draw_chess_piece(painter, center, size, kind, side, pal, a);
        }
    }

    // ------------------------- панель -------------------------

    /// Показывать ли подсказки первого запуска (#15).
    ///
    /// Один раз в лобби (флаг `hints_done` в settings.cfg), а также в
    /// `--demo hints` для скриншота. В партии, окнах и скриптовых прогонах
    /// (кроме демо) — нет.
    fn hints_visible(&self) -> bool {
        if self.started || self.review {
            return false;
        }
        if self.guide || self.settings || self.journal || self.logs_window || self.report_open
            || self.net_window
        {
            return false;
        }
        if self.demo_name.as_deref() == Some("hints") {
            return true;
        }
        !self.hints_done && !self.scripted
    }

    /// Онбординг первого запуска (#15): карточка «Первые шаги» поверх лобби.
    ///
    /// Три короткие подсказки: как начать партию («Играть»), почему фигуры
    /// меняют природу и что показывает счётчик «смена через N х.». Закрывается
    /// «Понятно» (или стартом партии); флаг `hints_done` запоминается в
    /// settings.cfg, поэтому второй раз карточка не появляется.
    fn paint_hints(&mut self, ui: &mut egui::Ui, painter: &egui::Painter, layout: &Layout) {
        if !self.hints_visible() {
            return;
        }
        let pal = Palette::for_phase(self.demo.phase);
        // Затемняем доску (подсказки о ней), панель и шапка остаются видны.
        painter.rect_filled(layout.board, 10.0, Color32::from_black_alpha(140));
        let card = Rect::from_center_size(layout.board.center(), Vec2::new(610.0, 214.0));
        painter.rect_filled(
            card.translate(Vec2::new(0.0, 8.0)),
            20.0,
            Color32::from_black_alpha(70),
        );
        painter.rect_filled(card, 20.0, Color32::from_rgb(22, 22, 34));
        painter.rect_stroke(
            card,
            20.0,
            Stroke::new(1.2_f32, alpha(pal.accent, 0.55)),
            egui::StrokeKind::Inside,
        );
        let x = card.left() + 30.0;
        let w = card.width() - 60.0;
        let mut y = card.top() + 18.0;
        // Заголовок — по центру карточки.
        text(
            painter,
            Pos2::new(card.center().x, y),
            Align2::CENTER_TOP,
            "Первые шаги",
            20.0,
            pal.text,
        );
        y += 34.0;
        let hints = [
            "Нажмите «Играть» или кликните по доске — начнётся ваша партия.",
            "Фигуры меняют природу: шахматы и шашки сменяются по ходу партии.",
            "Счётчик «смена через N х.» показывает, когда сменится природа.",
        ];
        for (i, h) in hints.iter().enumerate() {
            painter.circle_filled(Pos2::new(x + 13.0, y + 11.0), 13.0, alpha(pal.accent, 0.22));
            painter.text(
                Pos2::new(x + 13.0, y + 11.0),
                Align2::CENTER_CENTER,
                format!("{}", i + 1),
                FontId::proportional(13.0),
                pal.accent,
            );
            let hh = wrapped_text(
                painter,
                Pos2::new(x + 38.0, y),
                w - 38.0,
                h,
                14.0,
                pal.text,
            );
            y += hh.max(24.0) + 8.0;
        }
        // Кнопка — как нижние кнопки сайдбара: 166×28 (половина внутренней
        // ширины панели), шрифт 12, по центру карточки.
        let btn = Rect::from_min_size(
            Pos2::new(card.center().x - 83.0, card.bottom() - 18.0 - 28.0),
            Vec2::new(166.0, 28.0),
        );
        if button(ui, btn, "Понятно", true, &pal, 12.0) {
            self.hints_done = true;
        }
    }

    /// Лобби: компактный ярлык демонстрации в шапке над доской.
    ///
    /// Заменяет прежнюю матовую вуаль с центральной плашкой «ПАРТИЯ ЕЩЁ НЕ
    /// НАЧАТА»: доска видна целиком — с подсветкой хода и камнями, — а о том,
    /// что на ней идёт демо-партия ИИ–ИИ, говорит этот ярлык. В конце демо он
    /// показывает результат. Клик по ярлыку (как и по доске, «Играть» и Space)
    /// начинает партию игрока.
    fn paint_demo_label(&mut self, ui: &mut egui::Ui, painter: &egui::Painter, layout: &Layout) {
        if self.started || self.review {
            return;
        }
        let pal = Palette::for_phase(self.demo.phase);
        let demo_over = self.demo.is_over();
        let label = if demo_over {
            let result = match &self.demo.status {
                game::Status::Win { side, reason } => i18n::trf(
                    "победа {side} — {reason}",
                    &[
                        (
                            "side",
                            i18n::tr(match side {
                                Side::White => "белых",
                                Side::Black => "чёрных",
                            }),
                        ),
                        ("reason", &i18n::tr_owned(reason.clone())),
                    ],
                ),
                game::Status::Draw { reason } => i18n::trf(
                    "ничья — {reason}",
                    &[("reason", &i18n::tr_owned(reason.clone()))],
                ),
                _ => String::new(),
            };
            format!("{} · {}", i18n::tr("Демонстрация окончена"), result)
        } else {
            i18n::tr("Демонстрация: компьютер играет сам с собой").to_string()
        };
        let font = FontId::proportional(13.0);
        let galley = painter.layout_no_wrap(label.clone(), font.clone(), pal.text);
        let tw = galley.size().x;
        let pad_x = 13.0;
        let dot = 7.0;
        let gap = 7.0;
        let w = pad_x * 2.0 + dot + gap + tw;
        let h = 28.0;
        // Справа по краю доски, по центру высоты шапки; слева не залезаем на
        // «ShatMat» с подзаголовком.
        let x = (layout.board.right() - w).max(layout.header.left() + 210.0);
        let rect = Rect::from_min_size(
            Pos2::new(x, layout.header.center().y - h * 0.5),
            Vec2::new(w, h),
        );
        // Мягкая «пилюля» в цветах фазы: ярлык не спорит с доской.
        painter.rect_filled(rect, 14.0, alpha(pal.accent, 0.10));
        painter.rect_stroke(
            rect,
            14.0,
            Stroke::new(1.0_f32, alpha(pal.accent, 0.32)),
            egui::StrokeKind::Inside,
        );
        let cy = rect.center().y;
        painter.circle_filled(
            Pos2::new(rect.left() + pad_x + dot * 0.5, cy),
            dot * 0.5,
            pal.accent,
        );
        painter.text(
            Pos2::new(rect.left() + pad_x + dot + gap, cy),
            Align2::LEFT_CENTER,
            label.as_str(),
            font,
            pal.text,
        );
        let resp = ui.interact(rect, ui.id().with("demo_label"), Sense::click());
        if resp.clicked() {
            self.start_game();
            return;
        }
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if !demo_over {
            resp.on_hover_text_at_pointer(i18n::tr("Запуск игры"));
        }
    }

    /// Правая панель: статус, часы, журнал ходов, кнопки.
    ///
    /// Цвета берутся из палитры, смешанной по прогрессу сумерек: панель
    /// должна перекрашиваться вместе с доской, иначе переход выглядит
    /// разорванным.
    fn paint_panel(&mut self, ui: &mut egui::Ui, painter: &egui::Painter, layout: &Layout) {
        // В лобби (партия ещё не начата) панель показывает демонстрацию — те
        // же ходы, часы, счётчик смены фаз, счёт и «Ловушки», что и в игре, по
        // текущим настройкам. В партии и в разборе — саму партию.
        let lobby = !self.started && !self.review;
        let g = if self.started || self.review {
            &self.game
        } else {
            &self.demo
        };
        let forced_now = g.forced_capture_squares();
        let mut end_chain_clicked = false;
        let pal = Palette::for_phase(g.phase);
        let next = Palette::for_phase(g.phase.other());
        let m = smooth(g.trans);
        let blended = blend(pal, next, m);
        let accent = if g.trans > 0.55 {
            next.accent
        } else {
            pal.accent
        };
        let cur = Palette { accent, ..blended };
        let rect = layout.panel;

        rr(
            painter,
            rect,
            24.0,
            alpha(Color32::WHITE, 0.045),
            Stroke::new(1.0_f32, alpha(Color32::WHITE, 0.075)),
        );
        // тонкая подсветка сверху
        painter.rect_filled(
            Rect::from_min_size(rect.min + Vec2::new(18.0, 0.0), Vec2::new(rect.width() - 36.0, 1.0)),
            0.0,
            alpha(cur.accent, 0.35),
        );

        if self.review {
            self.paint_panel_review(ui, painter, layout);
            return;
        }

        let p = rect.shrink(22.0);
        let x = p.left();
        let w = p.width();
        let mut y = p.top();

        // Версия — в правом верхнем углу панели, без строки «прототип».
        text(
            painter,
            Pos2::new(p.right(), p.top()),
            Align2::RIGHT_TOP,
            version_label(),9.0,
            alpha(cur.text_dim, 0.9),
        );

        // Партия окончена — или мы листаем её прямо в панели.
        let over = g.is_over() || self.final_ply.is_some();
        let status = self
            .final_saved
            .as_ref()
            .map(|s| &s.status)
            .unwrap_or(&g.status);
        // Прямоугольник кликабельной подписи «поменяться цветами» (реванш):
        // заполняется в блоке `if over`, а читается в блоке кнопок ниже.
        let mut swap_rect = Rect::NOTHING;
        if over {
            // Итог партии — наверху панели, как заголовок: кто победил,
            // почему и что было последним ходом.
            let (title, reason, color) = match status {
                game::Status::Win { side, reason } => (
                    i18n::trf("ПОБЕДА {side}", &[("side", &side.name_ru().to_uppercase())]),
                    i18n::tr_owned(reason.clone()),
                    cur.accent,
                ),
                game::Status::Draw { reason } => (
                    i18n::tr("НИЧЬЯ").to_string(),
                    i18n::tr_owned(reason.clone()),
                    cur.text,
                ),
                _ => ("ПАРТИЯ".to_string(), String::new(), cur.text),
            };
            spaced_text(painter, Pos2::new(x, y), &title, 23.0, color, 2.2);
            y += 34.0;
            if !reason.is_empty() {
                text_fit(
                    painter,
                    Pos2::new(x, y),
                    &reason,
                    w,11.0,
                    alpha(cur.text_dim, 0.95),
                );
                y += 26.0;
            }
            // Строка повтора: кто кого срубил и в каком режиме. У хода-камня
            // (`from == to`) `to` — точка пересечения, а не клетка: строку по
            // взятию для него не строим.
            let replay_line = if let Some((from, to)) = g.last_move {
                if from == to {
                    String::new()
                } else if let (Some(attacker), Some((_, victim))) =
                    (g.piece_at(to), g.last_capture)
                {
                    let phase = if g.phase == Phase::Checkers {
                        i18n::tr("шашки")
                    } else {
                        i18n::tr("шахматы")
                    };
                    let side_ru = |s: Side| {
                        if s == Side::White {
                            i18n::tr("белые")
                        } else {
                            i18n::tr("чёрные")
                        }
                    };
                    let (att, vic) = if g.phase == Phase::Checkers {
                        (
                            if attacker.is_damka() {
                                i18n::tr("дамка")
                            } else {
                                i18n::tr("шашка")
                            },
                            if victim.kind == Kind::King {
                                i18n::tr("король")
                            } else {
                                i18n::tr("шашка")
                            },
                        )
                    } else {
                        (piece_ru(attacker.kind), piece_ru(victim.kind))
                    };
                    i18n::trf(
                        "Повтор: {att_side} — {att}, {vic_side} — {vic} · {phase}",
                        &[
                            ("att_side", side_ru(attacker.side)),
                            ("att", att),
                            ("vic_side", side_ru(victim.side)),
                            ("vic", vic),
                            ("phase", phase),
                        ],
                    )
                } else {
                    "Повтор последнего хода".to_string()
                }
            } else {
                String::new()
            };
            if !replay_line.is_empty() {
                let galley = painter.layout(
                    replay_line,
                    FontId::proportional(11.5),
                    alpha(cur.text, 0.9),
                    w,
                );
                let h = galley.size().y;
                painter.galley(Pos2::new(x, y), galley, Color32::WHITE);
                y += h + 6.0;
            }
            // Матующие фигуры — если победа матом.
            if self.mate_lines && g.phase == Phase::Chess {
                if let game::Status::Win { side, reason } = &g.status {
                    if reason.contains("мат") {
                        if let Some(king) = g.king_sq(side.other()) {
                            let attackers = g.attackers_to(king, *side);
                            if !attackers.is_empty() {
                                let names = attackers
                                    .iter()
                                    .map(|(sq, kind)| {
                                        format!("{} {}", piece_ru(*kind), game::sq_name(*sq))
                                    })
                                    .collect::<Vec<_>>()
                                    .join(" · ");
                                let line =
                                    i18n::trf("Мат ставят: {names}", &[("names", &names)]);
                                let galley = painter.layout(
                                    line,
                                    FontId::proportional(10.5),
                                    alpha(cur.danger, 0.95),
                                    w,
                                );
                                let h = galley.size().y;
                                painter.galley(Pos2::new(x, y), galley, Color32::WHITE);
                                y += h + 6.0;
                            }
                        }
                    }
                }
            }
            text_fit(
                painter,
                Pos2::new(x, y),
                &i18n::trf("Ходов: {n}", &[("n", &g.history.len().to_string())]),
                w,11.0,
                alpha(cur.text_dim, 0.72),
            );
            y += 24.0;
        } else {
        let display_phase = if g.trans > 0.55 { g.phase.other() } else { g.phase };
        let display_pal = Palette::for_phase(display_phase);
        spaced_text(
            painter,
            Pos2::new(x, y),
            display_phase.label_ru(),
            23.0,
            display_pal.accent,
            2.2,
        );
        y += 34.0;

        let countdown_text = if !g.twilight_on() && g.move_timer && !g.is_over() {
            let secs = g.move_left.max(0.0).ceil() as i32;
            format!("{}:{:02}", secs / 60, secs % 60)
        } else if !g.twilight_on() {
            // Природа зафиксирована, таймер выключен: отсчитывать нечего.
            String::new()
        } else if g.trans > 0.0 {
            "···".to_string()
        } else if g.hide_switch_hint && !g.twilight_by_moves {
            // Правило «без подсказки»: сколько секунд до случайной смены —
            // не показываем, иначе это подсказка для выбора удобного режима.
            "—:—".to_string()
        } else if g.twilight_by_moves {
            let secs = g.move_left.max(0.0).ceil() as i32;
            format!("{}:{:02}", secs / 60, secs % 60)
        } else {
            let secs = g.phase_left.max(0.0).ceil() as i32;
            format!("{}:{:02}", secs / 60, secs % 60)
        };
        let urgent = !g.is_over()
            && !g.paused
            && if g.twilight_on() {
                g.trans == 0.0
                    && if g.twilight_by_moves {
                        g.move_left <= 5.0
                    } else {
                        g.phase_left <= 5.0
                    }
            } else {
                g.move_timer && g.move_left <= 5.0
            };
        let countdown_color = if urgent {
            mix(
                cur.text,
                cur.danger,
                0.45 + 0.45 * (self.time * 5.0).sin(),
            )
        } else {
            cur.text
        };
        if g.twilight_on() || (g.move_timer && !g.is_over()) {
            text(
                painter,
                Pos2::new(x, y),
                Align2::LEFT_TOP,
                countdown_text,
                if g.twilight_on() && !g.twilight_by_moves { 44.0 } else { 36.0 },
                countdown_color,
            );
        } else {
            // Вместо часов — пояснение, что природа не меняется.
            text_fit(
                painter,
                Pos2::new(x, y + 2.0),
                // В одной игре природа не меняется — оставляем только режим.
            g.nature.one_ru(),
                w,
                16.0,
                alpha(cur.accent, 0.95),
            );
        }
        // Фиксированная длина фазы: рядом с часами виден срок до смены природы.
        if g.twilight_on()
            && g.twilight_by_moves
            && !g.is_over()
            && g.trans == 0.0
            && !g.hide_switch_hint
        {
            let left = g.full_moves_to_switch();
            let label = i18n::trf("смена через {n} х.", &[("n", &left.to_string())]);
            text(
                painter,
                Pos2::new(x + w, y + 8.0),
                Align2::RIGHT_TOP,
                &label,11.0,
                alpha(cur.accent, 0.95),
            );
        }
        let sub = if g.trans > 0.0 {
            // Во время сумерек подпись не нужна: переход виден по анимации.
            String::new()
        } else if self.net_draw_offer {
            i18n::tr("Соперник предлагает ничью").to_string()
        } else if self.net_rematch_offer {
            i18n::tr(if self.net_rematch_swap {
                "Соперник предлагает реванш · поменяться цветами"
            } else {
                "Соперник предлагает реванш"
            })
            .to_string()
        } else if self.net_draw_pending {
            i18n::tr("Вы предложили ничью — ждём ответа").to_string()
        } else if self.net_rematch_pending {
            i18n::tr("Ждём ответа на реванш…").to_string()
        } else if self.started
            && self.mode == Mode::Network
            && self.net_active()
            && over
            && !lobby
        {
            i18n::trf(
                "Поменяться цветами: {state}",
                &[(
                    "state",
                    i18n::tr(if self.net_rematch_swap { "вкл" } else { "выкл" }),
                )],
            )
        } else if self.started && self.net_left {
            i18n::tr("Соперник вышел из игры").to_string()
        } else if self.started
            && self.mode == Mode::Network
            && self.net_idle >= NET_IDLE_LIMIT_SECS
        {
            i18n::tr("соперник не ходит — можно завершить партию").to_string()
        } else if g.paused {
            match self.pause_side {
                Some(side) if self.mode == Mode::Network => {
                    i18n::trf("пауза · {side}", &[("side", &side_word(side))])
                }
                _ => "пауза".to_string(),
            }
        } else if g.grace_hold() {
            // Последние 5 секунд: фигура в руке — таймер ждёт её хода.
            i18n::tr("таймер ждёт вашего хода").to_string()
        } else if !g.twilight_on() && std::env::var_os("SHATMAT_DIAG").is_some() {
            // Диагностика режимов без сумерек: сколько ходов и что блокирует ввод.
            // Скрыта по умолчанию; включается переменной SHATMAT_DIAG=1.
            i18n::trf(
                "ходов: {n} · s{st} p{pa} o{ov} f{fp} r{rv} ch{ch} pp{pp} mtp{mtp}",
                &[
                    ("n", &g.all_moves().len().to_string()),
                    ("st", if self.started { "1" } else { "0" }),
                    ("pa", if g.paused { "1" } else { "0" }),
                    ("ov", if g.is_over() { "1" } else { "0" }),
                    ("fp", if self.final_ply.is_some() { "1" } else { "0" }),
                    ("rv", if self.review { "1" } else { "0" }),
                    ("ch", if g.chain.is_some() { "1" } else { "0" }),
                    ("pp", if g.pending_promotion.is_some() { "1" } else { "0" }),
                    ("mtp", if g.move_twilight_pending { "1" } else { "0" }),
                ],
            )
        } else if !g.twilight_on() && g.move_timer {
            // Таймер в классическом режиме: под часами та же подпись,
            // что в сумерках по ходам.
            i18n::tr("ход перейдёт противнику").to_string()
        } else if !g.twilight_on() {
            String::new()
        } else if g.twilight_by_moves {
            // Обратный отсчёт уже показан крупным таймером выше —
            // подпись только называет событие, без дублирования времени.
            i18n::tr("ход перейдёт противнику").to_string()
        } else if g.twilight_pending() {
            "переход ждёт конца взятия".to_string()
        } else if g.passes >= 2 {
            "нет ходов — сумерки выводят из тупика".to_string()
        } else if !lobby && self.mode == Mode::Computer && g.turn == self.ai_side() {
            "компьютер думает…".to_string()
        } else {
            i18n::trf(
                "до превращения в {phase}",
                &[("phase", g.phase.other().one_ru())],
            )
        };
        // Свежая заметка-событие (тайм-аут, возврат хода после смены фаз)
        // важнее обычной подписи — показываем её плашкой под часами.
        let note_on = self.time < self.note_flash_until && !self.note_flash.is_empty();
        let sub = if note_on { self.note_flash.clone() } else { sub };
        text_fit(
            painter,
            Pos2::new(x + 4.0, y + 50.0),
            &sub,
            w - 4.0,11.0,
            if note_on { cur.accent } else { alpha(cur.text_dim, 0.95) },
        );
        if self.started
            && self.mode == Mode::Network
            && self.net_active()
            && over
            && !lobby
            && !self.net_rematch_pending
            && !self.net_rematch_offer
        {
            swap_rect = Rect::from_min_size(Pos2::new(x, y + 44.0), Vec2::new(w, 26.0));
        }
        y += 72.0;

        let frac = if !g.twilight_on() {
            0.0
        } else if g.trans > 0.0 {
            1.0 - g.trans
        } else if g.twilight_by_moves {
            (g.move_left / g.move_time_limit.max(0.1)).clamp(0.0, 1.0)
        } else {
            (g.phase_left / g.phase_total.max(0.1)).clamp(0.0, 1.0)
        };
        // В автосмене полоса показывает, сколько осталось до смены: при
        // скрытой подсказке её тоже убираем.
        let hide_bar = g.hide_switch_hint && g.twilight_on() && !g.twilight_by_moves;
        if !hide_bar {
            let bar = Rect::from_min_size(Pos2::new(x, y), Vec2::new(w, 4.0));
            painter.rect_filled(bar, 2.0, alpha(Color32::WHITE, 0.07));
            let fill_w = (w * frac).max(2.0);
            painter.rect_filled(
                Rect::from_min_size(bar.min, Vec2::new(fill_w, 4.0)),
                2.0,
                cur.accent,
            );
        }
        y += 18.0;
        // Лобби: на доске — демо ИИ–ИИ, а чипы ниже настраивают будущую
        // партию игрока. Подпись, чтобы «Соперник» не читался как настройка
        // демонстрации.
        if lobby {
            text_fit(
                painter,
                Pos2::new(x, y),
                "На экране — демо ИИ–ИИ; чипы ниже настроят вашу партию",
                w,
                10.5,
                alpha(cur.text_dim, 0.85),
            );
            // Отступ под подписью-предупреждением: 16 px оставляли её почти
            // вплотную к чипам «Соперник» (текст ~14 px высотой). 26 px дают
            // заметный зазор.
            y += 26.0;
        }

        // соперник
        let label_w = 66.0;
        // 28 px — как кнопки в настройках («Готово»): верхние чипы сайдбара
        // («Соперник», «Сложность», «Вы играете») были на 8 px выше и
        // выглядели тяжелее, чем кнопки в карточке настроек.
        let chip_h = 28.0;
        let gap = 8.0;
        let chips_x = x + label_w;
        let chips_w = w - label_w;
        // Подпись по центру высоты кнопок, а не по верхнему краю.
        text(
            painter,
            Pos2::new(x, y + chip_h * 0.5),
            Align2::LEFT_CENTER,
            "СОПЕРНИК",9.0,
            alpha(cur.text_dim, 0.75),
        );
        // «по сети» появляется только после включения в настройках
        let net_count = if self.net_enabled { 3 } else { 2 };
        let mut mode_labels: Vec<&str> = vec!["вдвоём", "с компьютером"];
        if self.net_enabled {
            mode_labels.push("по сети");
        }
        // Ширина кнопок считается по тексту: «с компьютером» длиннее соседей
        // и в немецком («gegen den Computer») не влезает в равную треть.
        // Свободное место делим поровну, чтобы кнопки не «прыгали» между
        // языками, а тесное — ужимаем пропорционально.
        let mut widths: Vec<f32> = mode_labels
            .iter()
            .map(|label| {
                let galley = painter.layout_no_wrap(
                    i18n::tr_owned(label.to_string()),
                    FontId::proportional(12.0),
                    cur.text,
                );
                galley.size().x + 16.0
            })
            .collect();
        let total = (chips_w - gap * (net_count - 1) as f32).max(1.0);
        let sum: f32 = widths.iter().sum();
        if sum < total {
            let extra = (total - sum) / net_count as f32;
            for w in widths.iter_mut() {
                *w += extra;
            }
        } else {
            let k = total / sum;
            for w in widths.iter_mut() {
                *w *= k;
            }
        }
        let hot = Rect::from_min_size(Pos2::new(chips_x, y), Vec2::new(widths[0], chip_h));
        let comp = Rect::from_min_size(
            Pos2::new(chips_x + widths[0] + gap, y),
            Vec2::new(widths[1], chip_h),
        );
        if chip(ui, hot, "вдвоём", self.mode == Mode::Hotseat, &cur) {
            self.mode = Mode::Hotseat;
            self.ai_rx = None;
            self.ai_started = None;
            self.ai_retry = 0.0;
            self.ai_preview = None;
            self.ai_preview_phase = None;
        }
        if chip(ui, comp, "с компьютером", self.mode == Mode::Computer, &cur) {
            self.mode = Mode::Computer;
            self.ai_wait = 0.5;
            self.ai_rx = None;
            self.ai_started = None;
            self.ai_retry = 0.0;
            self.ai_preview = None;
            self.ai_preview_phase = None;
        }
        if self.net_enabled {
            let net_chip = Rect::from_min_size(
                Pos2::new(chips_x + widths[0] + widths[1] + gap * 2.0, y),
                Vec2::new(widths[2], chip_h),
            );
            if chip(ui, net_chip, "по сети", self.mode == Mode::Network, &cur) {
                // Сеть поднимается в update(): сокеты не открываются до этого
                // момента, поэтому ОС не спрашивает доступ к сети при запуске.
                self.net_open_requested = true;
                self.mode = Mode::Network;
                if !self.net_active() {
                    self.net_window = true;
                }
            }
        }
        y += chip_h + 8.0;
        #[cfg(target_arch = "wasm32")]
        if self.net_offline {
            text_fit(
                painter,
                Pos2::new(chips_x, y),
                &i18n::tr("Онлайн-игра недоступна: нет связи с сервером (Cloudflare)").to_string(),
                chips_w,
                10.0,
                alpha(cur.text_dim, 0.72),
            );
            y += 14.0;
        }
        if self.mode == Mode::Computer {
            text(
                painter,
                Pos2::new(x, y + chip_h * 0.5),
                Align2::LEFT_CENTER,
                "СЛОЖНОСТЬ",9.0,
                alpha(cur.text_dim, 0.75),
            );
            // Четыре уровня: «легко», «средне», «сложно», «эксперт».
            let cw = (chips_w - 8.0 * (ALL_DIFFICULTIES.len() - 1) as f32)
                / ALL_DIFFICULTIES.len() as f32;
            for (i, d) in ALL_DIFFICULTIES.iter().enumerate() {
                let r = Rect::from_min_size(
                    Pos2::new(chips_x + i as f32 * (cw + 8.0), y),
                    Vec2::new(cw, chip_h),
                );
                if chip(ui, r, d.label_ru(), self.difficulty == *d, &cur) {
                    self.difficulty = *d;
                }
            }
            y += chip_h + 8.0;
            // «Вы играете»: сторону выбирают до начала партии (в лобби или
            // после её конца, перед «Новой партией»). В идущей партии чип не
            // показываем: иначе компьютер на лету менял бы сторону.
            if !self.started || self.game.is_over() {
                text(
                    painter,
                    Pos2::new(x, y + chip_h * 0.5),
                    Align2::LEFT_CENTER,
                    "ВЫ ИГРАЕТЕ",
                    9.0,
                    alpha(cur.text_dim, 0.75),
                );
                let sw = (chips_w - 8.0) / 2.0;
                for (i, (side, label)) in [Side::White, Side::Black]
                    .into_iter()
                    .zip(["белыми", "чёрными"])
                    .enumerate()
                {
                    let r = Rect::from_min_size(
                        Pos2::new(chips_x + i as f32 * (sw + 8.0), y),
                        Vec2::new(sw, chip_h),
                    );
                    if chip(ui, r, label, self.computer_side == side, &cur) {
                        self.computer_side = side;
                        self.ai_rx = None;
                        self.ai_started = None;
                        self.ai_retry = 0.0;
                        self.ai_preview = None;
                        self.ai_preview_phase = None;
                        self.ai_wait = 0.5;
                    }
                }
                y += chip_h + 8.0;
            }
        }

        divider(painter, x, y, w, cur.text_dim);
        y += 20.0;

        // ход
        // Индикатор стороны: диаметр по высоте строчных букв (14 px при
        // кегле 19), между кружком и текстом — заметный отступ.
        let dot_r = 7.0;
        let dot = Pos2::new(x + dot_r, y + 12.0);
        let side_color = match g.turn {
            Side::White => Color32::from_rgb(244, 232, 210),
            Side::Black => Color32::from_rgb(70, 82, 110),
        };
        painter.circle_filled(dot, dot_r, side_color);
        painter.circle_stroke(dot, dot_r, Stroke::new(1.0_f32, alpha(cur.text_dim, 0.6)));
        let text_x = x + dot_r * 2.0 + 10.0;
        text_fit(
            painter,
            Pos2::new(text_x, y),
            &i18n::trf("Ход {side}", &[("side", g.turn.gen_ru())]),
            w - (text_x - x),
            19.0,
            cur.text,
        );
        let king_danger = if g.phase == Phase::Checkers {
            g.king_under_attack(g.turn)
        } else {
            g.king_danger_after_flip(g.turn)
        };
        if king_danger {
            // Король под боем — важнее любых других подсказок.
            let label = if g.phase == Phase::Checkers {
                "КОРОЛЬ ПОД БОЕМ"
            } else {
                "КОРОЛЬ ПОД УДАРОМ"
            };
            badge(painter, Pos2::new(x + w, y - 2.0), label, cur.danger, true, 11.0);
        } else if let game::Status::Check(_) = &g.status {
            badge(painter, Pos2::new(x + w, y - 2.0), "ШАХ", cur.danger, true, 11.0);
        } else if g.chain.is_some() {
            // «Закончить» — действие игрока; в лобби серию ведёт ИИ, кнопки нет.
            if !g.mandatory_capture && !self.settings && !lobby {
                let r = Rect::from_min_size(
                    Pos2::new(x + w - 120.0, y - 2.0),
                    Vec2::new(120.0, 28.0),
                );
                if button(ui, r, "Закончить", false, &cur,12.0) {
                    end_chain_clicked = true;
                }
            } else {
                badge(painter, Pos2::new(x + w, y - 2.0), "ВЗЯТИЕ", cur.accent, true, 11.0);
            }
        } else if !forced_now.is_empty() {
            badge(painter, Pos2::new(x + w, y - 2.0), "БОЙ", cur.danger, true, 11.0);
        }
        y += 34.0;

        // материал
        let diff = g.material_diff();
        let material = match diff {
            0 => i18n::tr("счёт равный").to_string(),
            d if d > 0 => i18n::trf("белые впереди на {n}", &[("n", &d.to_string())]),
            d => i18n::trf("чёрные впереди на {n}", &[("n", &(-d).to_string())]),
        };
        text_fit(
            painter,
            Pos2::new(x, y),
            &material,
            w,11.0,
            alpha(cur.text_dim, 0.95),
        );
        y += 24.0;
        // «Ловушки»: камни. В руке — сколько можно потратить сейчас; получено —
        // весь вес срубленных фигур (пешка/шашка — 1, сильная — 2, мина и
        // король — 0); потрачено — уже поставленные/сработавшие камни. У
        // срубленных фигур у доски — камешки за вес и перечёркнутый за мину.
        // Блок — только в шашечной фазе (когда камни в игре); в шахматной
        // фазе камни спят: в панели их не показываем, на поле остаются только
        // сами камни и мины.
        if g.go_traps && g.nature == Nature::Hybrid && g.phase == Phase::Checkers {
            text(
                painter,
                Pos2::new(x, y),
                Align2::LEFT_TOP,
                "КАМНИ",
                9.0,
                alpha(cur.text_dim, 0.75),
            );
            y += 14.5;
            for (side, msgid) in [
                (
                    Side::White,
                    "белые: {held} в руке · получено {earned} · потрачено {spent}",
                ),
                (
                    Side::Black,
                    "чёрные: {held} в руке · получено {earned} · потрачено {spent}",
                ),
            ] {
                let held = g.stone_pool(side) as u32;
                // «Потрачено» — поставленные (стоят на доске) и сработавшие
                // камни; `go_spent` помнит только сработавшие.
                let spent = g.go_spent[traps::side_idx(side)]
                    + g.go_stones[traps::side_idx(side)].count_ones();
                let earned = held + spent;
                let row = i18n::trf(
                    msgid,
                    &[
                        ("held", &held.to_string()),
                        ("earned", &earned.to_string()),
                        ("spent", &spent.to_string()),
                    ],
                );
                text_fit(
                    painter,
                    Pos2::new(x, y),
                    &row,
                    w,
                    11.0,
                    alpha(cur.text_dim, 0.95),
                );
                y += 18.0;
            }
            y += 2.0;
        }
        }

        divider(painter, x, y, w, cur.text_dim);
        y += 16.0;

        // Журнал ходов — и в игре, и в панели итога: после партии сайдбар
        // не должен оставаться пустым (раньше список прятали, отдавая всё
        // единому просмотру; на деле это выглядело как «пустота»).
        {
            text(
                painter,
                Pos2::new(x, y),
                Align2::LEFT_TOP,
                "ХОДЫ",9.0,
                alpha(cur.text_dim, 0.85),
            );
            y += 18.0;
        }

        // нижние элементы: Играть/Пауза (с заливкой) и Новая партия рядом.
        // В идущей сетевой партии внизу три кнопки: Пауза · Ничья · Сдаться.
        let net_ingame = self.started
            && self.mode == Mode::Network
            && self.net_active()
            && !over;
        let gap = 8.0;
        let half = (w - gap) * 0.5;
        // Высота как у кнопок в настройках («Готово» — 28 px): один ритм по
        // всей панели и с карточкой настроек.
        let bottom_y = p.bottom() - 28.0;
        let (play_btn, new_btn, draw_btn);
        if net_ingame {
            let third = (w - gap * 2.0) / 3.0;
            play_btn = Rect::from_min_size(Pos2::new(x, bottom_y), Vec2::new(third, 28.0));
            draw_btn = Rect::from_min_size(
                Pos2::new(x + third + gap, bottom_y),
                Vec2::new(third, 28.0),
            );
            new_btn = Rect::from_min_size(
                Pos2::new(x + (third + gap) * 2.0, bottom_y),
                Vec2::new(third, 28.0),
            );
        } else {
            play_btn = Rect::from_min_size(Pos2::new(x, bottom_y), Vec2::new(half, 28.0));
            new_btn = Rect::from_min_size(
                Pos2::new(x + half + gap, bottom_y),
                Vec2::new(half, 28.0),
            );
            draw_btn = Rect::NOTHING;
        }
        let row_y = bottom_y - 10.0 - 28.0;
        let rules_btn = Rect::from_min_size(Pos2::new(x, row_y), Vec2::new(half, 28.0));
        let settings_btn = Rect::from_min_size(
            Pos2::new(x + half + gap, row_y),
            Vec2::new(half, 28.0),
        );
        // Карточка смены фаз: поля совпадают с общими отступами панели.
        let setup_pad = 12.0;
        let setup_w = w - setup_pad * 2.0;
        // Высота по содержимому: в «по ходам» — памятка правил (сворачивается
        // ссылкой), в остальных режимах — ряд чипов/вторая строка. Низ карточки
        // держим в 10 px над кнопками, журнал подрезаем по её верхнему краю.
        let rules_open = self.rules_open;
        // Карточка живёт только там, где есть что показать: памятка правил
        // («по ходам») или диапазон автосмены. Ряд «ритм текущей фазы» убран:
        // он дублировал настройки и позволял бесконечно откладывать сумерки,
        // перезапуская отсчёт кликом.
        // Упрощённые шахматы живут без фаз и сумерек, поэтому карточка
        // правил у них своя.
        let classic_mode = g.nature != Nature::Hybrid;
        // Карточка правил классических режимов: строки переносятся, поэтому
        // текст живой и зависит от включённых опций.
        let classic_lines: Vec<String> = if classic_mode {
            match g.nature {
                Nature::Chess => vec![
                    "Мат завершает партию, пат — ничья.".to_string(),
                    if g.promotion_choice {
                        "Превращение пешки: игрок сам выбирает фигуру.".to_string()
                    } else {
                        "Превращение пешки: всегда в ферзя.".to_string()
                    },
                    "Рокировки и взятия на проходе нет — это упрощённые правила XV века."
                        .to_string(),
                    "Ничьих по ФИДЕ нет: только мёртвые позиции.".to_string(),
                ],
                _ => vec![
                    if g.capture_forward_only {
                        "Простые шашки идут только вперёд и бьют только вперёд.".to_string()
                    } else {
                        "Простые шашки идут только вперёд, бьют в любую сторону.".to_string()
                    },
                    match (g.mandatory_capture, g.max_chain) {
                        (true, true) => {
                            "Взятие обязательно; брать можно только самую длинную серию.".to_string()
                        }
                        (true, false) => "Взятие обязательно; достаточно любой серии.".to_string(),
                        (false, _) => "Взятие не обязательно.".to_string(),
                    },
                    "Превращение в бою завершает ход: дошла до последнего ряда — стала дамкой."
                        .to_string(),
                    if g.no_move_loss {
                "Нет хода — поражение; остальные ничьи — по каноническим правилам."
            } else {
                "Нет хода — ничья; остальные ничьи — по каноническим правилам."
            }
            .to_string(),
                ],
            }
        } else {
            Vec::new()
        };
        // Памятка правил сумерек: строки переносятся по словам, поэтому
        // высоту карточки считаем по измерению, а не фиксируем числом.
        let hybrid_rules: Vec<String> = if classic_mode {
            Vec::new()
        } else {
            let mut lines: Vec<&str> = vec![
                if g.mandatory_capture {
                    "Бить обязательно; серию нужно продолжать."
                } else {
                    "Можно без взятия; серию можно закончить."
                },
                if g.max_chain {
                    "Брать можно только самую длинную серию взятий."
                } else {
                    "Достаточно любого взятия, длина серии не важна."
                },
                if g.crown_non_pawns {
                    "Дамками становятся все фигуры, а не только пешки."
                } else {
                    "Дамками становятся только пешки."
                },
                if g.king_escape {
                    "Король под боем может уйти тихим ходом, даже когда есть обязательное взятие другой шашкой."
                } else {
                    "Если бьёт другая шашка, король под боем обязан участвовать в общем бою (но сам бить не обязан)."
                },
                if g.capture_forward_only {
                    "Простые шашки бьют только вперёд."
                } else {
                    "Простые шашки бьют и вперёд, и назад."
                },
                if g.damka_pawn_queen {
                    "Пешка, ставшая дамкой, при переходе в шахматы становится ферзём."
                } else {
                    "Пешка-дамка возвращается в пешки; ферзь — только на последнем ряду."
                },
            ];
            if g.promotion_choice {
                lines.push("При переходе в шахматы выбор фигуры (если он включён) предлагается только одной пешке — стороны, чей ход; остальные, в том числе дамка, только что прошедшая цепочкой взятий, сразу становятся ферзями.");
            }
            if g.starter_ends {
                lines.push("«Фазу заканчивает начинающий»: фаза по ходам длится 2N−1 полуходов — начинающий делает N ходов, второй N−1 (6/4: шахматы — белые 6, чёрные 5; шашки — чёрные 4, белые 3).");
            }
            if g.go_traps {
                lines.push("Ловушки: камни даёт только обычное взятие — владельцу срубленной фигуры: пешка или шашка — 1, сильная фигура (конь, слон, ладья, ферзь, дамка) — 2. Король и фигура, снятая миной, камней не дают.");
                lines.push("Камень ставится в шашечной фазе вместо хода — на свободное пересечение, где вокруг не больше одной фигуры, и только если к точке есть открытый проход от своего края доски (не за стеной фигур соперника).");
                lines.push("Два своих камня на диагонали клетки ловят вышедшую со старта фигуру противника вместе с камнями; король вне ловушек.");
            }
            lines.iter().map(|l| i18n::tr(l).to_string()).collect()
        };
        // Строка «Полных ходов в фазе: …» для сумерек по ходам. Она длинная
        // (особенно с «фазу заканчивает начинающий») — переносим по словам, а не
        // ужимаем до 8 px: иначе вылезала за карточку. Высота нужна, чтобы
        // сдвинуть вниз памятку правил.
        let phase_line: Option<String> = if !classic_mode && g.twilight_by_moves {
            let mut s = i18n::trf(
                "Полных ходов в фазе: шахматы — {c}, шашки — {s}.",
                &[
                    ("c", &g.chess_moves.to_string()),
                    ("s", &g.checkers_moves.to_string()),
                ],
            );
            if g.starter_ends {
                s.push_str(i18n::tr(" · фазу заканчивает начинающий"));
            }
            Some(s)
        } else {
            None
        };
        let phase_h = phase_line
            .as_ref()
            .map(|s| wrapped_height(painter, setup_w, s, 11.0))
            .unwrap_or(0.0);
        // Отступ от верха карточки до памятки правил: 66 px — как было для
        // короткой строки; если строка перенеслась — ниже.
        let rules_top_rel = if phase_line.is_some() {
            (34.0 + phase_h + 8.0).max(66.0)
        } else {
            66.0
        };
        // Памятка правил: компактный кегль и ограниченная высота с прокруткой,
        // чтобы раскрытая карточка не съедала место у подсказок и журнала.
        const RULES_FONT: f32 = 10.0;
        const RULES_GAP: f32 = 1.5;
        const RULES_CAP: f32 = 84.0;
        let hybrid_rules_full_h = if rules_open && !classic_mode {
            hybrid_rules
                .iter()
                .map(|line| wrapped_height(painter, setup_w, line, RULES_FONT) + RULES_GAP)
                .sum::<f32>()
        } else {
            0.0
        };
        let hybrid_rules_h = hybrid_rules_full_h.min(RULES_CAP);
        let setup_h = if classic_mode {
            if rules_open {
                // Высота с запасом на перенос строк: шрифт не сжимаем.
                186.0
            } else {
                28.0
            }
        } else {
            // В сумерках памятка правил есть всегда, независимо от того, как
            // меняется природа: по ходам, случайно или по фиксированному
            // таймеру. Раньше в двух последних режимах карточки не было.
            if rules_open {
                rules_top_rel + hybrid_rules_h + 8.0
            } else {
                // Свёрнутая карточка — 28 px, как кнопки в настройках.
                28.0
            }
        };
        // Кнопки есть всегда, поэтому карточка правил всегда стоит над ними —
        // и в игре, и когда поверх панели открыто окно. В панели итога
        // (0.26.4) кнопки только в нижнем ряду — якорим карточку по bottom_y,
        // иначе между «ПРАВИЛА ПАРТИИ» и кнопками зияет пустой ряд.
        let over_net = over && self.mode == Mode::Network && self.net_active();
        let anchor_y = if over && !lobby && !over_net { bottom_y } else { row_y };
        let setup_top = anchor_y - 10.0 - setup_h;
        let mut toggle_rules = false;
        // Журнал ходов: все строки, колесо мыши прокручивает, а после
        // партии клик по ходу открывает разбор с этой позиции.
        let log_top = y;
        let log_bottom = setup_top - 10.0;
        // Строки выше и обрезка ровно по строке: иначе последняя строка
        // липнет к карточке правил половиной высоты.
        let line_h = 20.0;
        let rows_fit = (((log_bottom - log_top) / line_h).floor()).max(0.0);
        let view_h = rows_fit * line_h;
        if view_h >= line_h && !g.history.is_empty() {
            // Тот же вид, что в просмотре лога: «полуход.ход» и природа хода.
            let (all_lines, _switched, all_phases, all_sides) = Self::build_review_lines(g);
            let lines = &all_lines[1..];
            let phases = &all_phases[1..];
            let sides = &all_sides[1..];
            let content_h = lines.len() as f32 * line_h;
            let max_off = (content_h - view_h).max(0.0);
            // Новый ход — прокручиваем к концу, как в чате. Высота области
            // тоже меняется (окно подогналось после старта, карточка правил
            // свернулась/раскрылась) — тогда тоже держим конец, иначе
            // последние ходы оставались бы за кадром.
            let height_changed = (self.panel_view_h - view_h).abs() > 0.5;
            self.panel_view_h = view_h;
            if self.panel_seen_moves != g.history.len() || height_changed {
                self.panel_seen_moves = g.history.len();
                self.panel_scroll = max_off;
            }
            let list_rect =
                Rect::from_min_max(Pos2::new(x, log_top), Pos2::new(x + w, log_top + view_h));
            if let Some(m) = ui.input(|i| i.pointer.latest_pos()) {
                if list_rect.contains(m) && max_off > 0.5 {
                    let wheel = ui.input(|i| i.raw_scroll_delta.y);
                    self.panel_scroll = (self.panel_scroll - wheel).clamp(0.0, max_off);
                }
            }
            self.panel_scroll = self.panel_scroll.clamp(0.0, max_off);
            let clip = painter.with_clip_rect(list_rect);
            let font = FontId::proportional(12.0);
            for idx in 0..lines.len() {
                let ry = log_top + idx as f32 * line_h - self.panel_scroll;
                if ry + line_h < log_top || ry > log_bottom {
                    continue;
                }
                let row = Rect::from_min_size(Pos2::new(x, ry), Vec2::new(w, line_h));
                let is_current = self.final_ply == Some(idx + 1);
                let is_last = idx + 1 == lines.len();
                // Полоса выделения шире текста: слева запас, чтобы номер хода
                // не вылезал за скругление.
                let band = Rect::from_min_size(
                    Pos2::new(x - 6.0, ry + 2.0),
                    Vec2::new(w + 6.0, line_h - 4.0),
                );
                let resp = ui.interact(row, ui.id().with(("panel_move", idx)), Sense::click());
                // Подсветка только там, где клик действительно что-то делает.
                if resp.hovered() && over && !lobby && !is_current {
                    clip.rect_filled(band, 5.0, alpha(cur.accent, 0.10));
                }
                if is_current {
                    clip.rect_filled(band, 5.0, alpha(cur.accent, 0.20));
                }
                let base = if is_last || is_current {
                    alpha(cur.text, 0.95)
                } else {
                    alpha(cur.text_dim, 0.8)
                };
                let mut job = egui::text::LayoutJob::default();
                job.wrap.max_width = w;
                job.append(
                    &lines[idx],
                    0.0,
                    egui::TextFormat {
                        font_id: font.clone(),
                        color: base,
                        ..Default::default()
                    },
                );
                // Чья это фигура: как в разборе лога — « · белые · шахматы».
                if let Some(side) = sides.get(idx).copied().flatten() {
                    let side_name = side_word(side);
                    let side_color = if side == Side::White {
                        Color32::from_rgb(238, 234, 224)
                    } else {
                        Color32::from_rgb(156, 160, 170)
                    };
                    job.append(
                        " · ",
                        0.0,
                        egui::TextFormat {
                            font_id: font.clone(),
                            color: alpha(cur.text_dim, 0.6),
                            ..Default::default()
                        },
                    );
                    job.append(
                        &side_name,
                        0.0,
                        egui::TextFormat {
                            font_id: font.clone(),
                            color: side_color,
                            ..Default::default()
                        },
                    );
                }
                if let Some(ph) = phases.get(idx).copied().flatten() {
                    let ph_pal = Palette::for_phase(ph);
                    job.append(
                        " · ",
                        0.0,
                        egui::TextFormat {
                            font_id: font.clone(),
                            color: alpha(cur.text_dim, 0.6),
                            ..Default::default()
                        },
                    );
                    let word = if ph == Phase::Checkers {
                        i18n::tr("шашки")
                    } else {
                        i18n::tr("шахматы")
                    };
                    job.append(
                        word,
                        0.0,
                        egui::TextFormat {
                            font_id: font.clone(),
                            color: ph_pal.accent,
                            ..Default::default()
                        },
                    );
                }
                let galley = painter.layout_job(job);
                let text_dy = ((line_h - galley.size().y) * 0.5).max(0.0);
                clip.galley(Pos2::new(x + 2.0, ry + text_dy), galley, Color32::WHITE);
                if resp.clicked() && over && !lobby {
                    self.panel_jump = Some(idx + 1);
                }
            }
            // Тонкий ползунок: видно, что список длиннее области.
            if max_off > 0.5 {
                let bar = Rect::from_min_size(
                    Pos2::new(list_rect.right() - 3.0, log_top),
                    Vec2::new(3.0, view_h),
                );
                painter.rect_filled(bar, 1.5, alpha(Color32::WHITE, 0.06));
                let frac = (view_h / content_h).clamp(0.08, 1.0);
                let top = log_top + (self.panel_scroll / max_off) * (view_h * (1.0 - frac));
                let knob = Rect::from_min_size(
                    Pos2::new(bar.left(), top),
                    Vec2::new(3.0, view_h * frac),
                );
                painter.rect_filled(knob, 1.5, alpha(Color32::WHITE, 0.28));
            }
        } else if view_h >= line_h {
            // Подсказки не рисуем, если под них нет места: раскрытая сводка
            // правил съедает высоту журнала, и строки наезжали друг на друга.
            let hint_h = 17.0;
            if log_top + hint_h <= log_bottom {
                // В лобби ход делает демонстрация, а не игрок.
                let hint = if lobby {
                    "Демонстрация: компьютер играет сам с собой"
                } else {
                    "пока тихо — сделайте первый ход"
                };
                text_fit(
                    painter,
                    Pos2::new(x, log_top),
                    hint,
                    w,11.0,
                    alpha(cur.text_dim, 0.78),
                );
            }
            // Совет про шашечную фазу нужен только в сумерках: в одной игре
            // фазы не меняются.
            let tip = if g.nature == Nature::Hybrid {
                i18n::tr_owned(
                    "Совет: в шашечной фазе король превращается в дамку — съешьте его и победите."
                        .to_string(),
                )
            } else {
                String::new()
            };
            let galley = painter.layout(
                tip,
                FontId::proportional(11.5),
                alpha(cur.text_dim, 0.72),
                w,
            );
            let tip_y = log_top + hint_h + 4.0;
            if tip_y + galley.size().y <= log_bottom {
                painter.galley(Pos2::new(x, tip_y), galley, Color32::WHITE);
            }
        }

        // Предварительные настройки игры: компактная карточка с единым
        // стилем, чтобы блок читался так же, как остальные строки панели.
        let setup_bg = Rect::from_min_size(Pos2::new(x, setup_top), Vec2::new(w, setup_h));
        // Непрозрачная подложка: иначе строки журнала просвечивают сквозь
        // карточку и наезжают на текст правил. Цвет берём из той же палитры,
        // что и фон окна: в лобби это демонстрация, в партии — текущая фаза,
        // иначе карточка выбивается из окружения на смене природы.
        let (scr_phase, scr_trans) = if self.started {
            (g.phase, g.trans)
        } else {
            (self.demo.phase, self.demo.trans)
        };
        let scr_pal = blend(
            Palette::for_phase(scr_phase),
            Palette::for_phase(scr_phase.other()),
            smooth(scr_trans) * 0.7,
        );
        let ground = {
            let t = ((setup_bg.center().y - layout.full.top())
                / layout.full.height().max(1.0))
                .clamp(0.0, 1.0);
            mix(scr_pal.bg_top, scr_pal.bg_bottom, t)
        };
        if setup_h > 0.0 {
        // Скругление — как у кнопок сайдбара (9 px): 12 казалось слишком овальным.
        rr(
            painter,
            setup_bg,
            9.0,
            mix(ground, Color32::WHITE, 0.08),
            Stroke::new(1.0_f32, alpha(Color32::WHITE, 0.07)),
        );
        let head_dy = if rules_open { 12.0 } else { 8.0 };
        text(
            painter,
            Pos2::new(x + setup_pad, setup_top + head_dy),
            Align2::LEFT_TOP,
            if classic_mode || g.nature == Nature::Hybrid {
                "ПРАВИЛА ПАРТИИ"
            } else {
                "АВТОСМЕНА СУМЕРЕК"
            },9.0,
            alpha(cur.text_dim, 0.9),
        );
        if classic_mode || g.nature == Nature::Hybrid {
            // Ссылка «скрыть/показать» рядом с заголовком карточки.
            let link_label = if rules_open { "скрыть" } else { "показать" };
            let link_txt = i18n::tr_owned(link_label.to_string());
            let header_w = painter
                .layout_no_wrap(
                    i18n::tr_owned("ПРАВИЛА ПАРТИИ".to_string()),
                    FontId::proportional(9.5),
                    Color32::WHITE,
                )
                .size()
                .x;
            let link_w = painter
                .layout_no_wrap(
                    link_txt.clone(),
                    FontId::proportional(9.5),
                    Color32::WHITE,
                )
                .size()
                .x;
            let link_rect = Rect::from_min_size(
                Pos2::new(x + setup_pad + header_w + 10.0, setup_top + head_dy - 1.0),
                Vec2::new(link_w + 2.0, 12.0),
            );
            let link_resp =
                ui.interact(link_rect, ui.id().with("rules_toggle"), Sense::click());
            if link_resp.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
            if link_resp.clicked() {
                toggle_rules = true;
            }
            painter.text(
                Pos2::new(link_rect.left(), setup_top + head_dy),
                Align2::LEFT_TOP,
                &link_txt,
                FontId::proportional(9.5),
                if link_resp.hovered() {
                    cur.accent
                } else {
                    alpha(cur.accent, 0.8)
                },
            );
            if rules_open {
                if classic_mode {
                    // Переносим строки, а не ужимаем шрифт: читаемость важнее
                    // того, чтобы всё влезло в одну строку.
                    let mut ly = setup_top + 38.0;
                    for line in &classic_lines {
                        let h = wrapped_text(
                            painter,
                            Pos2::new(x + setup_pad, ly),
                            setup_w,
                            line,11.0,
                            alpha(cur.text_dim, 0.9),
                        );
                        ly += h + 4.0;
                    }
                } else {
                    // Что означает смена природы в этой партии.
                    if g.twilight_by_moves {
                        if let Some(pl) = &phase_line {
                            // Перенос по словам, а не ужимание шрифта: длинная
                            // строка с «фазу заканчивает начинающий» вылезала за
                            // границы карточки на узкой панели.
                            let _ = wrapped_text(
                                painter,
                                Pos2::new(x + setup_pad, setup_top + 34.0),
                                setup_w,
                                pl,
                                11.0,
                                alpha(cur.text_dim, 0.9),
                            );
                        }
                    } else if g.auto_phase {
                        // Автосмена: интервал случайный, длину ходов знать нельзя.
                        text_fit(
                            painter,
                            Pos2::new(x + setup_pad, setup_top + 34.0),
                            &i18n::trf(
                                "Случайно: 10–{max} с",
                                &[("max", &format!("{:.0}", g.auto_max))],
                            ),
                            setup_w,11.0,
                            cur.accent,
                        );
                        text_fit(
                            painter,
                            Pos2::new(x + setup_pad, setup_top + 48.0),
                            "Следующий интервал будет другим",
                            setup_w,11.0,
                            alpha(cur.text_dim, 0.85),
                        );
                    } else {
                        // Фиксированное время: длины фаз из настроек.
                        text_fit(
                            painter,
                            Pos2::new(x + setup_pad, setup_top + 34.0),
                            &i18n::trf(
                                "Сейчас: шахматы {chess} с · шашки {checkers} с",
                                &[
                                    ("chess", &format!("{:.0}", g.chess_len)),
                                    ("checkers", &format!("{:.0}", g.checkers_len)),
                                ],
                            ),
                            setup_w,11.0,
                            cur.accent,
                        );
                        text_fit(
                            painter,
                            Pos2::new(x + setup_pad, setup_top + 48.0),
                            "Смена фазы по общему таймеру.",
                            setup_w,11.0,
                            alpha(cur.text_dim, 0.85),
                        );
                    }
                    // Подробная памятка: компактно, с переносом по словам и
                    // прокруткой, если строк больше, чем помещается.
                    let rules_top = setup_top + rules_top_rel;
                    let rules_rect = Rect::from_min_size(
                        Pos2::new(x + setup_pad, rules_top),
                        Vec2::new(setup_w, hybrid_rules_h),
                    );
                    let max_off = (hybrid_rules_full_h - hybrid_rules_h).max(0.0);
                    if let Some(m) = ui.input(|i| i.pointer.latest_pos()) {
                        if rules_rect.contains(m) && max_off > 0.5 {
                            let wheel = ui.input(|i| i.raw_scroll_delta.y);
                            self.rules_scroll = (self.rules_scroll - wheel).clamp(0.0, max_off);
                        }
                    }
                    self.rules_scroll = self.rules_scroll.clamp(0.0, max_off);
                    let clip = painter.with_clip_rect(rules_rect);
                    let mut ly = rules_top - self.rules_scroll;
                    for line in &hybrid_rules {
                        let h = wrapped_text(
                            &clip,
                            Pos2::new(x + setup_pad, ly),
                            setup_w,
                            line, RULES_FONT,
                            alpha(cur.text_dim, 0.9),
                        );
                        ly += h + RULES_GAP;
                    }
                    // Тонкий ползунок: видно, что памятка длиннее карточки.
                    if max_off > 0.5 {
                        let bar = Rect::from_min_size(
                            Pos2::new(x + setup_pad + setup_w - 3.0, rules_top),
                            Vec2::new(3.0, hybrid_rules_h),
                        );
                        painter.rect_filled(bar, 1.5, alpha(Color32::WHITE, 0.06));
                        let frac = (hybrid_rules_h / hybrid_rules_full_h).clamp(0.08, 1.0);
                        let top = rules_top
                            + (self.rules_scroll / max_off) * (hybrid_rules_h * (1.0 - frac));
                        let knob = Rect::from_min_size(
                            Pos2::new(bar.left(), top),
                            Vec2::new(3.0, hybrid_rules_h * frac),
                        );
                        painter.rect_filled(knob, 1.5, alpha(Color32::WHITE, 0.28));
                    }
                }
            }
        }
        } // setup_h > 0
        if toggle_rules {
            self.rules_open = !self.rules_open;
            self.rules_scroll = 0.0;
        }
        // Сводка правил не сворачивается сама: ни по новому ходу, ни по
        // «Новой партии», ни при старте из лобби (в игре и в attract-режиме).
        // Раскрыл игрок — остаётся раскрытой, пока не нажмёт «скрыть».
        // --- взаимодействие ---
        // Окна поверх панели не прячут её нижние кнопки: сайдбар выглядит так
        // же, как в игре. Клики по ним перехватывает щит окна — он регистрируется
        // позже, поэтому оказывается сверху.
        if over && !lobby {
            // Финальные кнопки: внизу один ряд — «Новая партия» и «Настройки»
            // (в сетевой ветке — реванш, а «Настройки» отдельной строкой).
            // «Журнал», «Просмотр» и «К концу» убраны: после партии одно
            // отображение — панель итога со списком ходов; листание — кликом,
            // стрелками/WASD, назад из листания — Esc.
            // В сети после партии — реванш: принять предложение соперника
            // или предложить самому (со сменой цвета — подпись под часами).
            if self.mode == Mode::Network && self.net_active() {
                let settings_full = Rect::from_min_size(Pos2::new(x, row_y), Vec2::new(w, 28.0));
                if button_gear(ui, settings_full, "Настройки", false, &cur, 11.5) {
                    self.settings = true;
                }
                if self.net_rematch_offer {
                    if button(ui, play_btn, "Принять", true, &cur,12.0) {
                        self.net_accept_rematch();
                    }
                    if button(ui, new_btn, "Отклонить", false, &cur,12.0) {
                        self.net_decline_rematch();
                    }
                } else {
                    if button(ui, play_btn, "Реванш", true, &cur,12.0) {
                        self.net_propose_rematch();
                    }
                    if self.final_ply.is_some() {
                        // Листаем прямо здесь: кнопка возвращает к итоговой позиции.
                        if button(ui, new_btn, "К концу", true, &cur,12.0) {
                            self.exit_final_view();
                        }
                    }
                    // Чип «поменяться цветами» — кликабельная подпись под часами.
                    if !self.net_rematch_pending {
                        let r = ui.interact(
                            swap_rect,
                            ui.id().with("net_rematch_swap"),
                            Sense::click(),
                        );
                        if r.hovered() {
                            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                        }
                        if r.clicked() {
                            self.net_rematch_swap = !self.net_rematch_swap;
                        }
                        r.on_hover_text_at_pointer(i18n::tr("Поменяться цветами в реванше"));
                    }
                }
            } else {
                // «Новая партия» и «Настройки» — в одном ряду (и в листании
                // тоже): назад из листания — Esc (или клик по последнему ходу).
                if button(ui, play_btn, "Новая партия", true, &cur,12.0) {
                    self.new_game();
                }
                if button_gear(ui, new_btn, "Настройки", false, &cur, 11.5) {
                    self.settings = true;
                }
            }
            return;
        }
        if g.pending_promotion.is_some() {
            return;
        }
        // «Правила» и «Новая партия» поменяны местами: в обычной партии
        // «Правила» — в нижнем правом слоте (где была «Новая партия»), а
        // «Новая партия» — в верхнем левом (где были «Правила»). В сетевой
        // партии нижний правый слот занят «Сдаться» — там «Правила» наверху.
        let rules_slot = if net_ingame { rules_btn } else { new_btn };
        if button_resp(ui, rules_slot, "Правила", false, &cur, 12.0, i18n::tr("H — правила")).clicked() {
            self.guide = true;
            self.guide_section = 0;
            self.guide_rules = false;
            self.guide_demo = None;
        }
        if button_gear(ui, settings_btn, "Настройки", false, &cur, 11.5) {
            self.settings = true;
        }
        let net_stalled =
            self.mode == Mode::Network && self.net_idle >= NET_IDLE_LIMIT_SECS && self.started;
        let pause_label = if net_stalled {
            "Завершить"
        } else if !self.started {
            "Играть"
        } else if self.game.paused {
            "Играть"
        } else {
            "Пауза"
        };
        if net_ingame {
            // Сетевая партия идёт: внизу три кнопки — Пауза · Ничья · Сдаться.
            // Пока соперник предлагает ничью, вместо паузы — «Принять».
            if self.net_draw_offer {
                if button(ui, play_btn, "Принять", true, &cur, 13.5) {
                    self.net_accept_draw();
                }
                if button(ui, draw_btn, "Отклонить", false, &cur, 13.5) {
                    self.net_decline_draw();
                }
            } else {
                if button_resp(
                    ui,
                    play_btn,
                    pause_label,
                    true,
                    &cur,
                    12.0,
                    i18n::tr("Space — игра/пауза"),
                ).clicked() {
                    if net_stalled {
                        self.net_close(i18n::tr("соперник не отвечал"));
                        self.finalize_log("прервана (соперник не отвечал)");
                        self.net_idle = 0.0;
                    } else {
                        self.net_set_pause(!self.game.paused);
                    }
                }
                let draw_label = if self.net_draw_pending { "Ждём…" } else { "Ничья" };
                if button_resp(
                    ui,
                    draw_btn,
                    draw_label,
                    false,
                    &cur,
                    12.0,
                    i18n::tr("Предложить ничью"),
                ).clicked() {
                    self.net_offer_draw();
                }
            }
            if button_resp(
                ui,
                new_btn,
                "Сдаться",
                false,
                &cur,
                12.0,
                i18n::tr("Сдаться — партия сразу заканчивается"),
            ).clicked() {
                self.net_resign();
            }
        } else {
            if button_resp(
                ui,
                play_btn,
                pause_label,
                true,
                &cur,
                12.0,
                i18n::tr("Space — игра/пауза"),
            ).clicked() {
                if net_stalled {
                    // Соперник молчит слишком долго: завершаем партию, как при
                    // выходе соперника, и пишем это в журнал.
                    self.net_close(i18n::tr("соперник не отвечал"));
                    self.finalize_log("прервана (соперник не отвечал)");
                    self.net_idle = 0.0;
                } else if !self.started {
                    self.start_game();
                } else {
                    self.net_set_pause(!self.game.paused);
                }
            }
            if button_resp(
                ui,
                rules_btn,
                "Новая партия",
                false,
                &cur,
                12.0,
                i18n::tr("R — новая партия"),
            ).clicked() {
                self.new_game();
            }
        }
        if end_chain_clicked && !lobby {
            self.game.end_chain();
            if self.net_active() {
                self.net_send(net::OutMsg::ChainEnd);
            }
        }
    }

    // ------------------------- сохранение настроек -------------------------

    /// Файл настроек рядом с игрой: `settings.cfg`.
    ///
    /// Формат — плоский `ключ=значение`, как у `packs/current.txt`: его можно
    /// прочитать и поправить руками, а отсутствие файла означает «как с завода».
    /// Ключи сети лежат отдельно (`keys.bin`) — там приватный ключ, и переписывать
    /// его ради настроек нельзя.
    fn settings_path() -> PathBuf {
        std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.to_path_buf()))
            .unwrap_or_else(|| PathBuf::from("."))
            .join("settings.cfg")
    }

    /// Текущие настройки одной строкой — для файла и для сравнения.
    fn settings_snapshot(&self) -> String {
        let g = &self.game;
        let on = |v: bool| if v { "1" } else { "0" };
        let mode = match self.mode {
            Mode::Hotseat => "hotseat",
            Mode::Computer => "computer",
            Mode::Network => "network",
        };
        let diff = match self.difficulty {
            Difficulty::Easy => "easy",
            Difficulty::Medium => "medium",
            Difficulty::Hard => "hard",
            Difficulty::Expert => "expert",
        };
        let comp_side = match self.computer_side {
            Side::White => "white",
            Side::Black => "black",
        };
        let captured = match self.captured_view {
            CapturedView::WhiteLeft => "white_left",
            CapturedView::BlackLeft => "black_left",
            CapturedView::Hidden => "hidden",
        };
        let phase_mode = if g.twilight_by_moves {
            "by_moves"
        } else if g.auto_phase {
            "auto"
        } else {
            "time"
        };
        let nature = match g.nature {
            Nature::Hybrid => "hybrid",
            Nature::Chess => "chess",
            Nature::Checkers => "checkers",
        };
        // Версия 3 (web): музыка появилась и по умолчанию ВЫКЛЮЧЕНА; старые
        // cookies с music_volume=0 (заглушка) больше не глушат её (12%), а
        // случайно сохранённое music=1 при обновлении сбрасывается в «выкл».
        #[cfg(target_arch = "wasm32")]
        let ver = 3;
        #[cfg(not(target_arch = "wasm32"))]
        let ver = 1;
        format!(
            "version={ver}
\
mode={mode}
\
nature={nature}
\
difficulty={diff}
\
computer_side={comp_side}
\
phase_mode={phase_mode}
\
chess_len={}
\
checkers_len={}
\
auto_max={}
\
move_time={}
\
chess_moves={}
\
checkers_moves={}
\
promotion={}
\
mandatory_capture={}
\
crown_non_pawns={}
\
damka_pawn_queen={}
\
max_chain={}
\
king_escape={}
\
starter_ends={}
\
capture_forward={}
\
promotion_ends={}
\
sound_volume={}
\
no_move_loss={}
\
hide_switch_hint={}
\
go_traps={}
\
traps_hidden={}
\
mine_mode={}
\
music_volume={}
\
move_timer={}
\
anim={}
\
pulse={}
\
captured={captured}
\
font_index={}
\
piece_preset={}
\
sound={}
\
music={}
\
log_enabled={}
\
checker_icons={}
\
mate_lines={}
\
mate_escape={}
\
net_enabled={}
\
net_chat_in_pause={}
\
net_host_black={}
hints_done={}
",
            g.chess_len,
            g.checkers_len,
            g.auto_max,
            g.move_time_limit,
            g.chess_moves,
            g.checkers_moves,
            on(g.promotion_choice),
            on(g.mandatory_capture),
            on(g.crown_non_pawns),
            on(g.damka_pawn_queen),
            on(g.max_chain),
            on(g.king_escape),
            on(g.starter_ends),
            on(g.capture_forward_only),
            on(g.promotion_ends_chain),
        sound::volume(),
        on(g.no_move_loss),
        on(g.hide_switch_hint),
        on(g.go_traps),
        on(g.traps_hidden),
        g.mine_mode.key(),
        music::volume(),
        on(g.move_timer),
            g.move_anim_secs,
            on(self.pulse_on),
            self.font_index,
            self.piece_preset.clone().unwrap_or_default(),
            on(sound::enabled()),
            on(music::enabled()),
            on(self.log_enabled),
            on(self.show_checker_icons),
            on(self.mate_lines),
            on(self.mate_escape),
            on(self.net_enabled),
            on(self.net_chat_in_pause),
            on(self.net_host_black),
            on(self.hints_done),
        )
    }

    /// Записывает настройки, если они изменились с прошлого кадра.
    fn save_settings_if_changed(&mut self) {
        // Демо, снимки и покадровая съёмка — не игра пользователя: настройки не
        // пишем. Иначе прогон скриншотов оставляет рядом с exe свой settings.cfg,
        // и следующие снимки (например, «Ловушки») снимаются уже с чужими
        // правилами — без камней и мин.
        if self.scripted {
            return;
        }
        let snap = self.settings_snapshot();
        if snap == self.settings_last {
            return;
        }
        self.settings_last = snap.clone();
        // Сбой записи не должен мешать игре: настройки — удобство, не данные.
        // На десктопе это settings.cfg, в браузере — localStorage.
        let _ = settings_write(&snap);
    }

    /// Применяет настройки с прошлого запуска. Нет файла — остаются заводские.
    fn apply_saved_settings(&mut self) {
        let Some(text) = settings_read() else {
            return;
        };
        let mut map = std::collections::HashMap::new();
        for line in text.lines() {
            if let Some((k, v)) = line.split_once('=') {
                map.insert(k.trim().to_string(), v.trim().to_string());
            }
        }
        let get = |k: &str| map.get(k).map(|s| s.as_str());
        let flag = |k: &str, def: bool| get(k).map(|v| v == "1").unwrap_or(def);
        let num = |k: &str, def: f32| {
            get(k)
                .and_then(|v| v.parse::<f32>().ok())
                .filter(|v| v.is_finite())
                .unwrap_or(def)
        };
        // Правила: собираем структурой, чтобы не дублировать проверки диапазонов.
        let mut rules = rulecode::Rules::from_game(&self.game);
        rules.nature = match get("nature").unwrap_or("") {
            "chess" => Nature::Chess,
            "checkers" => Nature::Checkers,
            "hybrid" => Nature::Hybrid,
            _ => rules.nature,
        };
        if let Some(v) = get("phase_mode") {
            rules.twilight_by_moves = v == "by_moves";
            rules.auto_phase = v == "auto";
        }
        rules.chess_len = num("chess_len", rules.chess_len);
        rules.checkers_len = num("checkers_len", rules.checkers_len);
        rules.auto_max = num("auto_max", rules.auto_max);
        rules.move_time_limit = num("move_time", rules.move_time_limit);
        rules.chess_moves = num("chess_moves", rules.chess_moves as f32) as u8;
        rules.checkers_moves = num("checkers_moves", rules.checkers_moves as f32) as u8;
        rules.promotion_choice = flag("promotion", rules.promotion_choice);
        rules.mandatory_capture = flag("mandatory_capture", rules.mandatory_capture);
        rules.crown_non_pawns = flag("crown_non_pawns", rules.crown_non_pawns);
        rules.damka_pawn_queen = flag("damka_pawn_queen", rules.damka_pawn_queen);
        rules.max_chain = flag("max_chain", rules.max_chain);
        rules.king_escape = flag("king_escape", rules.king_escape);
        rules.starter_ends = flag("starter_ends", rules.starter_ends);
        rules.capture_forward_only = flag("capture_forward", rules.capture_forward_only);
        self.game.promotion_ends_chain = flag("promotion_ends", self.game.promotion_ends_chain);
        self.game.move_timer = flag("move_timer", self.game.move_timer);
        sound::set_volume(num("sound_volume", sound::volume() as f32) as u32);
        // Эти два правила входят в `Rules` — задаём их до `apply`, иначе
        // `apply` перезаписал бы их значениями `from_game` (и ключи
        // `no_move_loss`/`hide_switch_hint` из settings.cfg терялись).
        rules.no_move_loss = flag("no_move_loss", rules.no_move_loss);
        rules.hide_switch_hint = flag("hide_switch_hint", rules.hide_switch_hint);
        // web: в прежних версиях музыка была заглушкой и music_volume=0
        // сохранялся как «0%»; для старых настроек (version<2) ставим 12%.
        let saved_ver = num("version", 1.0) as u32;
        let music_vol = num("music_volume", music::volume() as f32) as u32;
        #[cfg(target_arch = "wasm32")]
        let music_vol = if saved_ver < 2 { 12 } else { music_vol };
        music::set_volume(music_vol);
        rules.apply(&mut self.game);
        // 0.26.3: «Ловушки» убраны из игры — старые settings.cfg с go_traps=1
        // и код правил с битом 41 их не включают.
        self.game.go_traps = false;
        self.game.traps_hidden = false;
        // Демо-партия — по тем же правилам, что и игра (а не по заводским).
        // Демо-снимки стартового экрана сохраняют свою позицию: `lobby` —
        // «в разгаре» по новым правилам, `lobby_end` — конец демо-партии.
        match self.demo_name.as_deref() {
            Some("lobby") => {
                self.demo = lobby_demo_preset(&self.game, 16);
                self.demo.move_anim_secs = self.game.move_anim_secs;
                // Как при обычном старте: 3 с демонстрация стоит (окно
                // успевает развернуться, снимок — детерминированный), потом
                // играет дальше.
                self.demo_delay = 3.0;
            }
            Some("lobby_end") => {
                self.fresh_demo();
                self.demo.status = game::Status::Win {
                    side: Side::White,
                    reason: "мат".into(),
                };
                self.demo_delay = 0.0;
            }
            _ => self.fresh_demo(),
        }
        self.game.move_anim_secs = num("anim", self.game.move_anim_secs);
        self.pulse_on = flag("pulse", self.pulse_on);
        self.captured_view = match get("captured").unwrap_or("") {
            "white_left" => CapturedView::WhiteLeft,
            "hidden" => CapturedView::Hidden,
            "black_left" => CapturedView::BlackLeft,
            _ => self.captured_view,
        };
        if let Some(v) = get("mode") {
            self.mode = match v {
                "computer" => Mode::Computer,
                "network" => Mode::Network,
                _ => Mode::Hotseat,
            };
        }
        // «По сети» без живого контекста сети показывать нечего.
        if self.mode == Mode::Network && !self.net_enabled {
            self.mode = Mode::Hotseat;
        }
        self.difficulty = match get("difficulty").unwrap_or("") {
            "easy" => Difficulty::Easy,
            "hard" => Difficulty::Hard,
            "expert" => Difficulty::Expert,
            _ => self.difficulty,
        };
        if let Some(v) = get("computer_side") {
            self.computer_side = if v == "black" { Side::Black } else { Side::White };
        }
        self.log_enabled = flag("log_enabled", self.log_enabled);
        self.show_checker_icons = flag("checker_icons", self.show_checker_icons);
        self.mate_lines = flag("mate_lines", self.mate_lines);
        self.mate_escape = flag("mate_escape", self.mate_escape);
        self.net_chat_in_pause = flag("net_chat_in_pause", self.net_chat_in_pause);
        self.net_host_black = flag("net_host_black", self.net_host_black);
        self.hints_done = flag("hints_done", self.hints_done);
        sound::set_enabled(flag("sound", sound::enabled()));
        // web: музыка по умолчанию выключена. При обновлении старых настроек
        // (version<3) сбрасываем в «выкл» — включить можно только вручную.
        let music_on = flag("music", music::enabled());
        #[cfg(target_arch = "wasm32")]
        let music_on = music_on && saved_ver >= 3;
        music::set_enabled(music_on);
        let fi = num("font_index", self.font_index as f32) as usize;
        if fi < self.font_faces.len() && fi != self.font_index {
            self.font_index = fi;
        }
    }

    /// Поднять сетевой контекст при первом обращении к сети.
    /// Сокеты (UDP-обнаружение и приём TCP) открываются только здесь, поэтому
    /// запрос доступа брандмауэра Windows появляется лишь при включении режима.
    fn net_ensure(&mut self) -> bool {
        if self.net.is_none() {
            self.net = net::Net::new();
        }
        self.net.is_some()
    }

    /// Запустить проверку обновлений в фоне.
    fn update_check_start(&mut self) {
        if self.update_check.is_some() {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel::<updater::CheckResult>();
        self.update_check = Some(rx);
        self.update_state = updater::UpdateState::Checking;
        spawn_bg(move || {
            let _ = tx.send(updater::check_latest());
        });
    }

    /// Забрать результат фоновой проверки, если он уже готов.
    fn update_check_poll(&mut self) {
        let Some(rx) = &self.update_check else {
            return;
        };
        match rx.try_recv() {
            Ok(Ok(ver)) => {
                self.update_state = if updater::is_newer(&ver, updater::VERSION) {
                    updater::UpdateState::Available(ver)
                } else {
                    updater::UpdateState::UpToDate
                };
                self.update_check = None;
            }
            Ok(Err(reason)) => {
                // Причина уходит в журнал — по нему видно, что именно не так
                // (нет сети, блокировка, прокси).
                self.game.log.push(format!(
                    "{}: {reason}",
                    i18n::tr("Проверка обновлений не удалась")
                ));
                if self.game.log.len() > 240 {
                    self.game.log.remove(0);
                }
                self.update_state = updater::UpdateState::Failed;
                self.update_check = None;
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.update_state = updater::UpdateState::Failed;
                self.update_check = None;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
        }
    }

    // ------------------------- настройки -------------------------

    /// Окно настроек: режим, сложность, правила, звук, тема.
    fn paint_settings(&mut self, ui: &mut egui::Ui, painter: &egui::Painter, layout: &Layout) {
        painter.rect_filled(layout.full, 0.0, Color32::from_black_alpha(165));
        // Чуть шире, чем раньше: длинные переводы (es/de/fr/tr) в правой
        // колонке должны помещаться целиком, без обрезки.
        // Высота — по окну: с группами настроек контент стал выше,
        // фиксированные 660 px обрезали нижние блоки.
        let card_h = (layout.full.height() - 40.0).clamp(560.0, 1180.0);
        let card = Rect::from_center_size(layout.full.center(), Vec2::new(760.0, card_h));
        self.settings_rect = card;
        let pal = Palette::for_phase(self.game.phase);
    // Сумерки — смешение стилей: акцент берём у шашек (голубой),
    // а не золотой шахматный. В одной игре цвета остаются родные.
    // Вариант E: смысловые акценты, только в сумерках. Цвет говорит, чей это
    // параметр: золото — шахматы, бирюза — шашки, смешанный — общее.
    let mut pal = pal;
    // В сумерках общие настройки — светло-серые, а шахматные остаются
    // золотыми и шашечные — бирюзовыми: цвет по-прежнему говорит, чей это
    // параметр. В режимах одной игры палитра не меняется.
    let light = self.game.nature == Nature::Hybrid;
    let chess_acc = Palette::chess().accent;
    let check_acc = Palette::checkers().accent;
    let shared_acc = if light {
        LIGHT_ACCENT
    } else {
        art::mix(chess_acc, check_acc, 0.5)
    };
    if light {
        pal.accent = shared_acc;
    } else if self.game.nature == Nature::Hybrid {
        pal.accent = shared_acc;
    }
        rr(
            painter,
            card,
            24.0,
            Color32::from_rgb(22, 20, 30),
            Stroke::new(1.0_f32, alpha(pal.accent, 0.35)),
        );
        let pad = 28.0;
        let x = card.left() + pad;
        let w = card.width() - pad * 2.0;
        let left_w = 300.0;
        let right_x = x + left_w + 24.0;
        let right_w = w - left_w - 24.0;
        let mut y = card.top() + 26.0;

        spaced_text(painter, Pos2::new(x, y), i18n::tr("НАСТРОЙКИ"), 22.0, pal.text, 2.4);
        text(
            painter,
            Pos2::new(card.right() - pad, card.top() + 30.0),
            Align2::RIGHT_TOP,
            version_label(),
            10.0,
            alpha(pal.text_dim, 0.9),
        );
        // язык интерфейса
        let n = i18n::Lang::ALL.len() as f32;
        let lw = 34.0;
        let lgap = 5.0;
        let total = n * lw + (n - 1.0) * lgap;
        let lx = card.right() - pad - total;
        for (i, lang) in i18n::Lang::ALL.iter().enumerate() {
            let r = Rect::from_min_size(
                Pos2::new(lx + i as f32 * (lw + lgap), card.top() + 48.0),
                Vec2::new(lw, 20.0),
            );
            if chip(ui, r, lang.label(), i18n::current() == *lang, &pal) {
                i18n::set_lang(*lang);
            }
        }
        text(
            painter,
            Pos2::new(lx - 8.0, card.top() + 51.0),
            Align2::RIGHT_TOP,
            i18n::tr("ЯЗЫК"),9.0,
            alpha(pal.text_dim, 0.75),
        );
        // Больше воздуха под строкой языков, чтобы она не липла к параметрам.
        y += 62.0;
        let top = y;

        // левая колонка: звук и музыка
        // Колонки прокручиваются, если содержимое не влезает: сдвиг,
        // обрезка и полупрозрачный скроллбар справа — как в окне сети.
        // Низ списка — выше подвала со сводкой и кнопками, иначе
        // прокручиваемое содержимое рисуется под текстом сводки.
        let bottom_limit = card.bottom() - 140.0;
        let view_h = (bottom_limit - top).max(120.0);
        let max_off = (self.settings_content_h - view_h).max(0.0);
        let wheel = ui.input(|i| i.raw_scroll_delta.y);
        if let Some(m) = ui.input(|i| i.pointer.latest_pos()) {
            let zone = Rect::from_min_max(
                Pos2::new(card.left() + 10.0, top),
                Pos2::new(card.right() - 10.0, bottom_limit),
            );
            // Модальные окна перекрывают настройки: колесо не должно
            // прокручивать карточку под ними.
            let modal = self.report_open || self.journal || self.logs_window || self.net_window;
            if zone.contains(m) && max_off > 0.5 && !modal {
                self.settings_scroll = (self.settings_scroll - wheel * 0.5).clamp(0.0, max_off);
            }
        }
        self.settings_scroll = self.settings_scroll.clamp(0.0, max_off);
        let off = self.settings_scroll;
        let clip_area = Rect::from_min_max(
            Pos2::new(card.left() + 8.0, top),
            Pos2::new(card.right() - 8.0, bottom_limit),
        );
        let mut columns_end = top;
        let _ = ui.scope_builder(egui::UiBuilder::new().max_rect(clip_area), |ui| {
            ui.set_clip_rect(clip_area);
            let painter = &ui.painter().clone();
            let mut ly = top - off;
// В web журнала партий нет — заголовок короче, остаются звук и отчёт.
        #[cfg(target_arch = "wasm32")]
        let sound_group = i18n::tr("Звук и отчёт");
        #[cfg(not(target_arch = "wasm32"))]
        let sound_group = i18n::tr("Звук и журнал");
        group_title(painter, x, ly, sound_group, pal.accent);
        ly += 21.0;
        let sound_on = sound::enabled();
        let sound_btn = Rect::from_min_size(Pos2::new(x, ly), Vec2::new(left_w, 28.0));
        if button(
            ui,
            sound_btn,
            if sound_on {
                i18n::tr("Звуки: включены")
            } else {
                i18n::tr("Звуки: выключены")
            },
            sound_on,
            &pal,12.0,
        ) {
            sound::set_enabled(!sound_on);
        }
        ly += 34.0;

        #[cfg(not(target_arch = "wasm32"))]
        {
            text(
                painter,
                Pos2::new(x, ly),
                Align2::LEFT_TOP,
                i18n::tr("ИСТОЧНИК"),
                9.0,
                alpha(pal.text_dim, 0.75),
            );
            ly += 15.0;
            let chip_w = (left_w - 8.0) * 0.5;
            let builtin = Rect::from_min_size(Pos2::new(x, ly), Vec2::new(chip_w, 28.0));
            let custom = Rect::from_min_size(Pos2::new(x + chip_w + 8.0, ly), Vec2::new(chip_w, 28.0));
            if chip(ui, builtin, i18n::tr("Встроенные"), !sound::use_files(), &pal) {
                sound::set_use_files(false);
            }
            if chip(ui, custom, i18n::tr("Из папки sounds"), sound::use_files(), &pal) {
                sound::set_use_files(true);
            }
            ly += 36.0;

        }

            text(
                painter,
                Pos2::new(x, ly),
                Align2::LEFT_TOP,
                i18n::tr("МУЗЫКА"),
                9.0,
                alpha(pal.text_dim, 0.75),
            );
            ly += 15.0;
            let music_avail = music::available();
            let music_on = music::enabled();
            let mut music_btn = Rect::from_min_size(Pos2::new(x, ly), Vec2::new(left_w, 28.0));
            let label = if !music_avail {
                i18n::tr("Музыка: нет music/theme.wav")
            } else if music_on {
                i18n::tr("Музыка: включена")
            } else {
                i18n::tr("Музыка: выключена")
            };
            let next_btn_w = 44.0;
            let repeat_btn_w = 44.0;
            let gap = 8.0;
            let show_next = music_avail && music_on && music::track_count() > 1;
            let show_repeat = music_avail && music_on;
            // Справа от кнопки музыки — «следующий трек», ещё правее «повтор».
            let buttons_w = (if show_next { next_btn_w + gap } else { 0.0 })
                + if show_repeat { repeat_btn_w + gap } else { 0.0 };
            if buttons_w > 0.0 {
                music_btn.max.x = x + left_w - buttons_w;
            }
            if button(ui, music_btn, label, music_on && music_avail, &pal,12.0) && music_avail {
                music::set_enabled(!music_on);
            }
            let mut cursor = x + left_w;
            if show_repeat {
                cursor -= repeat_btn_w;
                let repeat_btn = Rect::from_min_size(Pos2::new(cursor, ly), Vec2::new(repeat_btn_w, 28.0));
                let repeat_active = music::is_repeat_one();
                if button(ui, repeat_btn, "", repeat_active, &pal, 0.0) {
                    music::set_repeat_one(!repeat_active);
                }
                let icon_color = if repeat_active {
                    Color32::from_rgb(22, 18, 26)
                } else {
                    // Неактивная кнопка приглушена, как в макете: видно, что
                    // повтор выключен, но кнопка доступна.
                    alpha(pal.text, 0.45)
                };
                repeat_one_icon(painter, repeat_btn, icon_color);
                cursor -= gap;
            }
            if show_next {
                cursor -= next_btn_w;
                let next_btn = Rect::from_min_size(Pos2::new(cursor, ly), Vec2::new(next_btn_w, 28.0));
                if button(ui, next_btn, "⏭", false, &pal, 14.0) {
                    music::next();
                }
            }
            ly += 32.0;
            // Плейлист: сколько треков и что играет сейчас.
            if music_avail {
                let n = music::track_count();
                // Счётчик и разделитель стоят на месте — прокручивается только
                // название трека, чтобы число треков всегда было видно.
                let mut prefix = i18n::trf("В плейлисте: {n}", &[("n", &n.to_string())]);
                let name = if music_on { music::current_label() } else { None };
                if name.is_some() {
                    prefix.push_str(" · ");
                }
                let color = alpha(pal.text_dim, 0.9);
                let prefix_galley = painter.layout_no_wrap(
                    prefix.clone(),
                    FontId::proportional(10.5),
                    color,
                );
                let prefix_w = prefix_galley.size().x;
                painter.galley(Pos2::new(x, ly), prefix_galley, color);
                if let Some(name) = name {
                    marquee_text(
                        ui,
                        painter,
                        Pos2::new(x + prefix_w, ly),
                        (left_w - prefix_w).max(1.0),
                        &name,
                        10.5,
                        color,
                    );
                }
                ly += 20.0;
            }
            text(
                painter,
                Pos2::new(x, ly),
                Align2::LEFT_TOP,
                i18n::tr("ГРОМКОСТЬ МУЗЫКИ"),
                9.0,
                alpha(pal.text_dim, 0.75),
            );
            ly += 18.0;
            if let Some(v) = volume_slider(
                ui,
                painter,
                x,
                ly,
                left_w,
                music::volume() as f32,
                &pal,
                "music_volume",
            ) {
                music::set_volume(v as u32);
            }
            ly += 30.0;

        text(
            painter,
            Pos2::new(x, ly),
            Align2::LEFT_TOP,
            i18n::tr("ГРОМКОСТЬ ЗВУКОВ"),
            9.0,
            alpha(pal.text_dim, 0.75),
        );
        ly += 18.0;
        if let Some(v) = volume_slider(
            ui,
            painter,
            x,
            ly,
            left_w,
            sound::volume() as f32,
            &pal,
            "sound_volume",
        ) {
            sound::set_volume(v as u32);
        }
        ly += 30.0;
        ly += 4.0;

        // наборы звука и музыки: одна компактная строка с двумя кнопками-циклами
        let sound_items: Vec<(Option<String>, String)> = std::iter::once((
            None,
            i18n::tr(i18n::tr("Встроенные")).to_string(),
        ))
        .chain(
            self.packs
                .iter()
                .filter(|p| p.sounds().is_some())
                .map(|p| (Some(p.name.clone()), p.label.clone())),
        )
        .collect();
        let music_items: Vec<(Option<String>, String)> = std::iter::once((
            None,
            i18n::tr(i18n::tr("Встроенная")).to_string(),
        ))
        .chain(
            self.packs
                .iter()
                .filter(|p| p.music().is_some())
                .map(|p| (Some(p.name.clone()), p.label.clone())),
        )
        .collect();
        if sound_items.len() > 1 || music_items.len() > 1 {
            ly += 4.0;
            let cw = (left_w - 8.0) * 0.5;
            let cur_sound = sound_items
                .iter()
                .find(|(n, _)| n.as_deref() == self.sound_pack.as_deref())
                .map(|(_, l)| l.clone())
                .unwrap_or_else(|| i18n::tr(i18n::tr("Встроенные")).to_string());
            let cur_music = music_items
                .iter()
                .find(|(n, _)| n.as_deref() == self.music_pack.as_deref())
                .map(|(_, l)| l.clone())
                .unwrap_or_else(|| i18n::tr(i18n::tr("Встроенная")).to_string());
            let sound_btn = Rect::from_min_size(Pos2::new(x, ly), Vec2::new(cw, 28.0));
            let music_btn = Rect::from_min_size(
                Pos2::new(x + cw + 8.0, ly),
                Vec2::new(cw, 28.0),
            );
            let sound_label = i18n::trf("Звуки: {name}", &[("name", &cur_sound)]);
            if chip(ui, sound_btn, &sound_label, false, &pal)
                && sound_items.len() > 1
            {
                let pos = sound_items
                    .iter()
                    .position(|(n, _)| n.as_deref() == self.sound_pack.as_deref())
                    .unwrap_or(0);
                let (next_name, _) = &sound_items[(pos + 1) % sound_items.len()];
                save_pack("sounds", next_name.as_deref());
                self.sound_pack = next_name.clone();
                let dir = next_name
                    .as_ref()
                    .and_then(|n| self.packs.iter().find(|p| p.name == *n))
                    .and_then(|p| p.sounds());
                sound::set_sounds_root(dir);
            }
            let music_label = i18n::trf("Музыка: {name}", &[("name", &cur_music)]);
            if chip(ui, music_btn, &music_label, false, &pal)
                && music_items.len() > 1
            {
                let pos = music_items
                    .iter()
                    .position(|(n, _)| n.as_deref() == self.music_pack.as_deref())
                    .unwrap_or(0);
                let (next_name, _) = &music_items[(pos + 1) % music_items.len()];
                save_pack("music", next_name.as_deref());
                self.music_pack = next_name.clone();
                let dir = next_name
                    .as_ref()
                    .and_then(|n| self.packs.iter().find(|p| p.name == *n))
                    .and_then(|p| p.music());
                music::set_music_root(dir);
            }
            ly += 34.0;
        }

        

        #[cfg(not(target_arch = "wasm32"))]
        {
            text(
                painter,
                Pos2::new(x, ly),
                Align2::LEFT_TOP,
                i18n::tr("ЛОГИ ПАРТИЙ"),
                9.0,
                alpha(pal.text_dim, 0.75),
            );
            ly += 15.0;
            // Две кнопки в один ряд: включение логов и список партий.
            let log_on = self.log_enabled;
            let log_w = (left_w - 8.0) * 0.5;
            let log_btn = Rect::from_min_size(Pos2::new(x, ly), Vec2::new(log_w, 28.0));
            if chip(
                ui,
                log_btn,
                if log_on {
                    i18n::tr("Логи: включены")
                } else {
                    i18n::tr("Логи: выключены")
                },
                log_on,
                &pal,
            ) {
                self.log_enabled = !log_on;
                if !self.log_enabled {
                    // Запись выключили посреди партии — черновик тоже убираем.
                    if let Some(p) = self.log_autosave.take() {
                        let _ = std::fs::remove_file(p);
                    }
                    self.log_autosave_ply = None;
                }
                if self.log_enabled && self.logging_allowed && self.game_start.is_none() {
                    self.game_start = Some(logging::now_string());
                    self.log_written = false;
                }
            }
            let open_logs_btn =
                Rect::from_min_size(Pos2::new(x + log_w + 8.0, ly), Vec2::new(log_w, 28.0));
            if chip(ui, open_logs_btn, i18n::tr("Открыть логи"), false, &pal) {
                self.open_logs();
            }
            ly += 38.0;
        }
        #[cfg(target_arch = "wasm32")]
        {
            // Логи в браузере: файлы на диск не пишутся (нет ФС), журнал
            // собирается из памяти. Можно посмотреть, скопировать и скачать .txt.
            text(
                painter,
                Pos2::new(x, ly),
                Align2::LEFT_TOP,
                i18n::tr("ЛОГИ ПАРТИЙ"),
                9.0,
                alpha(pal.text_dim, 0.75),
            );
            ly += 15.0;
            let log_w = (left_w - 8.0) * 0.5;
            let view_btn = Rect::from_min_size(Pos2::new(x, ly), Vec2::new(log_w, 28.0));
            if chip(ui, view_btn, i18n::tr("Показать журнал"), false, &pal) {
                self.journal_text = self.build_journal_text();
                self.journal_msg.clear();
                self.journal = true;
            }
            let dl_btn =
                Rect::from_min_size(Pos2::new(x + log_w + 8.0, ly), Vec2::new(log_w, 28.0));
            if chip(ui, dl_btn, i18n::tr("Скачать .txt"), false, &pal) {
                let text = self.build_journal_text();
                self.download_log(&text);
            }
            ly += 36.0;
            let hint = i18n::tr_owned(
                "Журнал хранится в памяти до конца сессии: его можно посмотреть, скопировать или скачать .txt.".to_string(),
            );
            let h = wrapped_text(
                painter,
                Pos2::new(x, ly),
                left_w,
                &hint,
                11.0,
                alpha(pal.text_dim, 0.95),
            );
            ly += h + 8.0;
        }
        let report_btn = Rect::from_min_size(Pos2::new(x, ly), Vec2::new(left_w, 28.0));
        if chip(ui, report_btn, i18n::tr("Сообщить о проблеме"), false, &pal) {
            self.open_report();
        }
        ly += 36.0;
        #[cfg(not(target_arch = "wasm32"))]
        {
            text_fit(
                painter,
                Pos2::new(x, ly),
                i18n::tr("Файлы — в папке logs рядом с игрой."),
                left_w,
                11.0,
                alpha(pal.text_dim, 0.95),
            );
            ly += 20.0;

        }
        // Ссылка на сайт игры (в вебе открывается в новой вкладке).
        let site_btn = Rect::from_min_size(Pos2::new(x, ly), Vec2::new(left_w, 24.0));
        if chip(ui, site_btn, "Сайт игры: aleandr1tester.github.io/shatmat", false, &pal) {
            updater::open_url(SITE_URL);
        }
        ly += 30.0;

        ly += 6.0;
        divider(painter, x, ly, left_w, pal.text_dim);
        ly += 16.0;
group_title(painter, x, ly, i18n::tr("Оформление"), pal.accent);
        // Пульсация — такой же компактной галкой, как «Взятие: да»
        // и прочие переключатели в правой колонке.
        ly += 23.0;
        let pulse_btn = Rect::from_min_size(Pos2::new(x, ly), Vec2::new(left_w, 28.0));
        if chip(
            ui,
            pulse_btn,
            if self.pulse_on {
                i18n::tr("Пульсация: да")
            } else {
                i18n::tr("Пульсация: нет")
            },
            self.pulse_on,
            &pal,
        ) {
            self.pulse_on = !self.pulse_on;
        }
        // В web после «Пульсации» сразу разделитель и «Вид» (шрифт и наборы
        // фигур скрыты): отступ как у других разделов перед divider (30+6).
        #[cfg(target_arch = "wasm32")]
        let pulse_gap = 30.0;
        #[cfg(not(target_arch = "wasm32"))]
        let pulse_gap = 38.0;
        ly += pulse_gap;
        #[cfg(not(target_arch = "wasm32"))]
        {
            text(
                painter,
                Pos2::new(x, ly),
                Align2::LEFT_TOP,
                i18n::tr("ШРИФТ"),
                9.0,
                alpha(pal.text_dim, 0.75),
            );
            ly += 15.0;
            let mut font_name = self
                .font_faces
                .get(self.font_index)
                .map(|f| f.name.clone())
                .unwrap_or_else(|| "Noto Sans".to_string());
            if font_name.chars().count() > 28 {
                font_name = font_name.chars().take(27).collect::<String>() + "…";
            }
            let font_btn = Rect::from_min_size(Pos2::new(x, ly), Vec2::new(left_w, 28.0));
            let font_label = i18n::trf("Шрифт: {name}", &[("name", &font_name)]);
            if button(
                ui,
                font_btn,
                &font_label,
                false,
                &pal,12.0,
            ) {
                if !self.font_faces.is_empty() {
                    self.font_index = (self.font_index + 1) % self.font_faces.len();
                    fonts::apply(ui.ctx(), &self.font_faces, self.font_index);
                }
            }
            ly += 34.0;
            text_fit(
                painter,
                Pos2::new(x, ly),
                i18n::tr("Свои .ttf/.otf — в папке fonts рядом с игрой."),
                left_w,
                11.0,
                alpha(pal.text_dim, 0.92),
            );
            ly += 20.0;
        }

        // код правил: текущий код + ввод чужого кода
        // набор фигур: «Встроенный» (пак standard) + паки и папки-пресеты
        #[cfg(not(target_arch = "wasm32"))]
        {
            text(
                painter,
                Pos2::new(x, ly),
                Align2::LEFT_TOP,
                i18n::tr("НАБОР ФИГУР"),
                9.0,
                alpha(pal.text_dim, 0.75),
            );
            ly += 15.0;
            {
                // (папка, подпись): у встроенного папки нет.
                let names: Vec<(Option<String>, String)> = std::iter::once((
                    None,
                    i18n::tr(i18n::tr("Встроенный")).to_string(),
                ))
                .chain(
                    self.piece_presets
                        .iter()
                        .map(|(dir, label)| (Some(dir.clone()), label.clone())),
                )
                .collect();
                let chip_w = (left_w - 8.0) * 0.5;
                for (i, name) in names.iter().enumerate() {
                    let row = (i / 2) as f32;
                    let col = (i % 2) as f32;
                    let r = Rect::from_min_size(
                        Pos2::new(x + (chip_w + 8.0) * col, ly + 32.0 * row),
                        Vec2::new(chip_w, 28.0),
                    );
                    let (folder, label) = name;
                    let on = self.piece_preset.as_deref() == folder.as_deref();
                    if chip(ui, r, label, on, &pal) && !on {
                        save_preset(folder.as_deref());
                        self.piece_preset = folder.clone();
                        self.piece_tex = load_piece_textures(
                            ui.ctx(),
                            &preset_dir_for(&self.packs, folder.as_deref()),
                            folder.as_deref().unwrap_or("builtin"),
                            512,
                        );
                    }
                }
                let rows = ((names.len() + 1) / 2) as f32;
                ly += 32.0 * rows + 6.0;
            }
            ly += 6.0;
        }

        {
        ly += 6.0;
        divider(painter, x, ly, left_w, pal.text_dim);
        ly += 16.0;
group_title(painter, x, ly, i18n::tr("Вид"), pal.accent);
        ly += 20.0;
        text(
            painter,
            Pos2::new(x, ly),
            Align2::LEFT_TOP,
            i18n::tr("ПЛАВНОСТЬ ХОДА"),
            9.0,
            alpha(pal.text_dim, 0.75),
        );
        // Заголовок — на 18 px выше дорожки: значение встанет на его строку
        // справа, а кружок ползунка не накроет ни заголовок, ни число.
        ly += 18.0;
        let label = |f: f32| {
            i18n::trf("{n} с", &[("n", &format!("{:.2}", 0.05 + f * 0.85))])
        };
        if let Some(f) = draw_slider(
            ui,
            painter,
            x,
            ly,
            left_w,
            ((self.game.move_anim_secs - 0.05) / 0.85).clamp(0.0, 1.0),
            &label,
            &pal,
            "smooth",
        ) {
            self.game.move_anim_secs = 0.05 + f * 0.85;
        }
        ly += 30.0;

        text(
            painter,
            Pos2::new(x, ly),
            Align2::LEFT_TOP,
            i18n::tr("МАТ · ТРАЕКТОРИИ"),
            9.0,
            alpha(pal.text_dim, 0.75),
        );
        ly += 15.0;
        let half = (left_w - 8.0) * 0.5;
        let mate_chip = Rect::from_min_size(Pos2::new(x, ly), Vec2::new(half, 28.0));
        if self.game.nature == Nature::Hybrid {
            pal.accent = chess_acc;
        }
        if chip(
            ui,
            mate_chip,
            if self.mate_lines {
                i18n::tr("Атака: да")
            } else {
                i18n::tr("Атака: нет")
            },
            self.mate_lines,
            &pal,
        ) {
            self.mate_lines = !self.mate_lines;
        }
        let escape_chip = Rect::from_min_size(
            Pos2::new(x + half + 8.0, ly),
            Vec2::new(half, 28.0),
        );
        if chip(
            ui,
            escape_chip,
            if self.mate_escape {
                i18n::tr("Окружение: да")
            } else {
                i18n::tr("Окружение: нет")
            },
            self.mate_escape,
            &pal,
        ) {
            self.mate_escape = !self.mate_escape;
        }
        ly += 32.0;
        // Иконки в шашках — шашечная настройка, в сумерках бирюзовая.
        if self.game.nature == Nature::Hybrid {
            pal.accent = check_acc;
        }
        let icons_chip = Rect::from_min_size(Pos2::new(x, ly), Vec2::new(left_w, 28.0));
        if chip(
            ui,
            icons_chip,
            if self.show_checker_icons {
                i18n::tr("Иконки в шашках: да")
            } else {
                i18n::tr("Иконки в шашках: нет")
            },
            self.show_checker_icons,
            &pal,
        ) {
            self.show_checker_icons = !self.show_checker_icons;
        }
        ly += 36.0;
        // Срубленные фигуры: своя подпись и отступы, чтобы строка читалась
        // отдельно от траекторий мата.
        ly += 14.0;
        if self.game.nature == Nature::Hybrid {
            pal.accent = shared_acc;
        }
        text(
            painter,
            Pos2::new(x, ly),
            Align2::LEFT_TOP,
            i18n::tr("СРУБЛЕННЫЕ ФИГУРЫ"),
            9.0,
            alpha(pal.text_dim, 0.75),
        );
        ly += 16.0;
        let capt_label = match self.captured_view {
            CapturedView::WhiteLeft => i18n::tr("Срублено: белые слева"),
            CapturedView::BlackLeft => i18n::tr("Срублено: чёрные слева"),
            CapturedView::Hidden => i18n::tr("Срублено: нет"),
        };
        let capt_chip = Rect::from_min_size(Pos2::new(x, ly), Vec2::new(left_w, 28.0));
        if chip(
            ui,
            capt_chip,
            capt_label,
            self.captured_view != CapturedView::Hidden,
            &pal,
        ) {
            self.captured_view = match self.captured_view {
                CapturedView::WhiteLeft => CapturedView::BlackLeft,
                CapturedView::BlackLeft => CapturedView::Hidden,
                CapturedView::Hidden => CapturedView::WhiteLeft,
            };
        }
        ly += 54.0;
        }


        // правая колонка: режим игры, правила партии и их код для обмена
        let mut ry = top - off;
        // Режим игры: гибрид (сумерки) или одна классическая игра.
        // Три кнопки в один ряд — переключение одним нажатием.
group_title(painter, right_x, ry, i18n::tr("Режим игры"), pal.accent);
        ry += 21.0;
        let nature_w = (right_w - 2.0 * 6.0) / 3.0;
        for (i, nature) in [Nature::Hybrid, Nature::Chess, Nature::Checkers]
            .iter()
            .enumerate()
        {
            let rect = Rect::from_min_size(
                Pos2::new(right_x + i as f32 * (nature_w + 6.0), ry),
                Vec2::new(nature_w, 28.0),
            );
            let label = match nature {
                Nature::Hybrid => i18n::tr("Сумерки"),
                Nature::Chess => i18n::tr("Шахматы"),
                Nature::Checkers => i18n::tr("Шашки"),
            };
            // В сумерках подписи режимов окрашены по смыслу: золото у шахмат,
            // бирюза у шашек, смешанный у сумерек.
            let mut chip_pal = pal;
            if self.game.nature == Nature::Hybrid {
                chip_pal.accent = match nature {
                    Nature::Hybrid => shared_acc,
                    Nature::Chess => chess_acc,
                    Nature::Checkers => check_acc,
                };
            }
            if chip(ui, rect, label, self.game.nature == *nature, &chip_pal)
                && self.game.nature != *nature
            {
                // Смена режима меняет и расстановку: классические шашки
                // начинаются с шашечной позиции, поэтому партия перезапускается.
                self.game.set_nature(*nature);
                self.new_game();
                self.fresh_demo();
            }
        }
        ry += 36.0;
        let nature_hint = match self.game.nature {
            Nature::Hybrid => i18n::tr("Сумерки (гибрид): природа фигур меняется по ходу партии, у режима свои правила."),
            Nature::Chess => i18n::tr("без смены природы, без рокировки и взятия на проходе."),
            Nature::Checkers => {
                i18n::tr("простые идут вперёд, бьют в любую сторону, дамки летают.")
            }
        };
        text_fit(
            painter,
            Pos2::new(right_x, ry),
            nature_hint,
            right_w,11.0,
            alpha(pal.text_dim, 0.95),
        );
        ry += 26.0;
group_title(painter, right_x, ry, i18n::tr("Правила партии"), pal.accent);
        ry += 21.0;
        // Что применимо в выбранном режиме: превращение — шахматам, правила
        // шашек — шашкам, смена фаз — только гибриду.
        let nature = self.game.nature;
        let phase_ok = nature == Nature::Hybrid;
        let chess_ok = nature != Nature::Checkers;
        let checkers_ok = nature != Nature::Chess;
        if self.game.nature == Nature::Hybrid {
            pal.accent = chess_acc;
        }
        text(
            painter,
            Pos2::new(right_x, ry),
            Align2::LEFT_TOP,
            i18n::tr("ПРЕВРАЩЕНИЕ"),
            9.0,
            alpha(pal.text_dim, 0.75),
        );
        ry += 15.0;
        // Два чипа в ряд: циклер «Пешка → Всегда ферзь / Пешка → Выбор
        // фигуры» и «Пешка-дамка → ферзь». Первый — про шахматное
        // превращение (золотой), второй — про переход шашки → шахматы,
        // поэтому в шашечных тонах (бирюзовый).
        let promo_gap = 8.0;
        let promo_w = (right_w - promo_gap) * 0.535;
        let promo_chip = Rect::from_min_size(Pos2::new(right_x, ry), Vec2::new(promo_w, 28.0));
        let promo_label = if self.game.promotion_choice {
            i18n::tr("Пешка → Выбор фигуры")
        } else {
            i18n::tr("Пешка → Всегда ферзь")
        };
        let damka_w = right_w - promo_w - promo_gap;
        let damka_chip = Rect::from_min_size(
            Pos2::new(right_x + promo_w + promo_gap, ry),
            Vec2::new(damka_w, 28.0),
        );
        let mut check_pal = pal;
        check_pal.accent = check_acc;
        let damka_label = if self.game.damka_pawn_queen {
            i18n::tr("Пешка-дамка → ферзь")
        } else {
            i18n::tr("Пешка-дамка → пешка")
        };
        // Циклер превращения: клик переключает «Всегда ферзь» ↔ «Выбор
        // фигуры»; подсвечен, когда включён выбор фигуры, — как остальные
        // циклеры-чипы («Цепочка: …», «Дамки: …»).
        if chess_ok {
            if chip(ui, promo_chip, promo_label, self.game.promotion_choice, &pal) {
                self.game.promotion_choice = !self.game.promotion_choice;
            }
        } else {
            chip_off(painter, promo_chip, promo_label, &pal);
        }
        // Чип действует только в сумерках: в одной игре переворота нет.
        if phase_ok {
            if chip(ui, damka_chip, damka_label, self.game.damka_pawn_queen, &check_pal) {
                self.game.damka_pawn_queen = !self.game.damka_pawn_queen;
            }
        } else {
            chip_off(painter, damka_chip, damka_label, &pal);
        }
        ry += 36.0;
        if self.game.nature == Nature::Hybrid {
            pal.accent = shared_acc;
        }
        text(
            painter,
            Pos2::new(right_x, ry),
            Align2::LEFT_TOP,
            if phase_ok {
                i18n::tr("СМЕНА ФАЗ")
            } else {
                i18n::tr("ТАЙМЕР ХОДА")
            },
            9.0,
            alpha(pal.text_dim, 0.75),
        );
        ry += 15.0;
        // Классические режимы: смены фаз нет, но таймер хода есть — и он
        // не должен зависеть от того, стоит ли гибрид «по времени» или
        // «по ходам» (раньше чип прятался внутри ветки «по ходам»).
        if !phase_ok {
            let timer_chip = Rect::from_min_size(Pos2::new(right_x, ry), Vec2::new(right_w, 28.0));
            let timer_label = if self.game.move_timer {
                i18n::tr("Таймер хода: да")
            } else {
                i18n::tr("Таймер хода: нет")
            };
            if chip(ui, timer_chip, timer_label, self.game.move_timer, &pal) {
                self.game.move_timer = !self.game.move_timer;
                self.game.move_left = self.game.move_time_limit;
            }
            ry += 36.0;
            text(
                painter,
                Pos2::new(right_x, ry),
                Align2::LEFT_TOP,
                i18n::tr("ВРЕМЯ ХОДА"),
                9.0,
                alpha(pal.text_dim, 0.75),
            );
            ry += 18.0;
            if self.game.move_timer {
                if let Some(secs) = time_slider(
                    ui,
                    painter,
                    right_x,
                    ry,
                    right_w,
                    self.game.move_time_limit,
                    &pal,
                    "move_time",
                    game::MIN_MOVE_SECS,
                    game::MAX_MOVE_SECS,
                ) {
                    self.game.set_move_time_limit(secs);
                }
            } else {
                rr(
                    painter,
                    Rect::from_min_size(Pos2::new(right_x, ry), Vec2::new(right_w, 6.0)),
                    3.0,
                    alpha(Color32::WHITE, 0.05),
                    Stroke::NONE,
                );
            }
            ry += 30.0;
            text_fit(
                painter,
                Pos2::new(right_x, ry),
                i18n::tr("По истечении ход переходит противнику."),
                right_w,
                11.0,
                alpha(pal.text_dim, 0.95),
            );
            ry += 24.0;
        }
        if phase_ok {
        let mode_w = (right_w - 8.0) * 0.5;
        let by_time_chip = Rect::from_min_size(Pos2::new(right_x, ry), Vec2::new(mode_w, 28.0));
        let by_moves_chip = Rect::from_min_size(
            Pos2::new(right_x + mode_w + 8.0, ry),
            Vec2::new(mode_w, 28.0),
        );
        if phase_ok {
            if chip(ui, by_time_chip, i18n::tr("По времени"), !self.game.twilight_by_moves, &pal) {
                self.game.set_twilight_by_moves(false);
            }
            if chip(ui, by_moves_chip, i18n::tr("По ходам"), self.game.twilight_by_moves, &pal) {
                self.game.set_twilight_by_moves(true);
            }
        } else {
            chip_off(painter, by_time_chip, i18n::tr("По времени"), &pal);
            chip_off(painter, by_moves_chip, i18n::tr("По ходам"), &pal);
        }
        ry += 36.0;

        if self.game.twilight_by_moves {
            text_fit(
                painter,
                Pos2::new(right_x, ry),
                i18n::tr("Фаза меняется после полных ходов — по ходу на каждого."),
                right_w,
                11.0,
                alpha(pal.text, 0.95),
            );
            ry += 15.0;
            text_fit(
                painter,
                Pos2::new(right_x, ry),
                i18n::tr("Оба знают, сколько ходов осталось до смены природы."),
                right_w,
                11.0,
                alpha(pal.text_dim, 0.95),
            );
            ry += 22.0;
            text(
                painter,
                Pos2::new(right_x, ry),
                Align2::LEFT_TOP,
                i18n::tr("ДЛИНА ФАЗЫ · ПОЛНЫХ ХОДОВ"),
                9.0,
                alpha(pal.text_dim, 0.75),
            );
            ry += 15.0;
            // Длина фазы — отдельно для шахмат и шашек: на короткой фазе
            // не успеваешь перестроить фигуры под следующий режим.
            for (phase_label, phase) in [("шахматы", Phase::Chess), ("шашки", Phase::Checkers)] {
                if self.game.nature == Nature::Hybrid {
                    pal.accent = match phase {
                        Phase::Chess => chess_acc,
                        Phase::Checkers => check_acc,
                    };
                }
                text_fit(
                    painter,
                    Pos2::new(right_x, ry),
                    phase_label,
                    right_w,11.0,
                    alpha(pal.text, 0.9),
                );
                let fw = (right_w - 6.0 * 6.0) / 7.0;
                let current = self.game.phase_len(phase);
                // Подпись фазы отодвинута от своего ряда чисел, как заголовок
                // «СМЕНЫ ФАЗ» от кнопок: 19 px вместо 15 — подпись не липнет
                // к кнопкам, а между блоками «шахматы»/«шашки» остаётся воздух.
                for (k, n) in [2u8, 3, 4, 5, 6, 7, 8].iter().enumerate() {
                    let chip_rect = Rect::from_min_size(
                        Pos2::new(right_x + (fw + 6.0) * k as f32, ry + 19.0),
                        Vec2::new(fw, 28.0),
                    );
                    let label = format!("{n}");
                    if phase_ok {
                        if chip(ui, chip_rect, &label, current == *n, &pal) {
                            self.game.set_phase_len(phase, *n);
                        }
                    } else {
                        chip_off(painter, chip_rect, &label, &pal);
                    }
                }
                ry += 19.0 + 26.0 + 10.0;
            }
            // Правило «фазу заканчивает начинающий»: нечётный порог — фаза
            // длится 2N−1 полуходов (начинающий делает N ходов, второй N−1).
            // В 6/4: шахматы — белые 6 / чёрные 5, шашки — чёрные 4 / белые 3.
            let starter_chip =
                Rect::from_min_size(Pos2::new(right_x, ry), Vec2::new(right_w, 28.0));
            let starter_label = if self.game.starter_ends {
                i18n::tr("Фазу заканчивает начинающий: да")
            } else {
                i18n::tr("Фазу заканчивает начинающий: нет")
            };
            if chip(ui, starter_chip, starter_label, self.game.starter_ends, &pal) {
                self.game.starter_ends = !self.game.starter_ends;
            }
            ry += 34.0;
            wrapped_note(
                painter,
                right_x,
                &mut ry,
                right_w,
                if self.game.starter_ends {
                    i18n::tr("Начинающий делает на ход больше: в 6/4 шахматы — белые 6, чёрные 5; шашки — чёрные 4, белые 3. Оба цвета получают первый и последний ход в своей фазе.")
                } else {
                    i18n::tr("По N ходов каждому; последний ход перед сменой всегда за чёрными.")
                },
                alpha(pal.text_dim, 0.95),
            );
            ry += 10.0;
            if self.game.nature == Nature::Hybrid {
                pal.accent = shared_acc;
            }
            if !phase_ok {
            // Одни шахматы или одни шашки: таймер можно включить.
            // По умолчанию выключен — без часов партия идёт спокойнее.
            let timer_chip = Rect::from_min_size(Pos2::new(right_x, ry), Vec2::new(right_w, 28.0));
            let timer_label = if self.game.move_timer {
                i18n::tr("Таймер хода: да")
            } else {
                i18n::tr("Таймер хода: нет")
            };
            if chip(ui, timer_chip, timer_label, self.game.move_timer, &pal) {
                self.game.move_timer = !self.game.move_timer;
                self.game.move_left = self.game.move_time_limit;
            }
            ry += 34.0;
        }
            text(
                painter,
                Pos2::new(right_x, ry),
                Align2::LEFT_TOP,
                i18n::tr("ВРЕМЯ ХОДА"),
                9.0,
                alpha(pal.text_dim, 0.75),
            );
            ry += 18.0;
            // Время хода: в сумерках по ходам или в классических режимах с таймером.
            if phase_ok || self.game.move_timer {
                if let Some(secs) = time_slider(
                    ui,
                    painter,
                    right_x,
                    ry,
                    right_w,
                    self.game.move_time_limit,
                    &pal,
                    "move_time",
                    game::MIN_MOVE_SECS,
                    game::MAX_MOVE_SECS,
                ) {
                    self.game.set_move_time_limit(secs);
                }
            } else {
                rr(
                    painter,
                    Rect::from_min_size(Pos2::new(right_x, ry), Vec2::new(right_w, 6.0)),
                    3.0,
                    alpha(Color32::WHITE, 0.05),
                    Stroke::NONE,
                );
            }
            ry += 30.0;
            text_fit(
                painter,
                Pos2::new(right_x, ry),
                i18n::tr("По истечении ход переходит противнику."),
                right_w,
                11.0,
                alpha(pal.text_dim, 0.95),
            );
            ry += 24.0;
        } else {
            text(
                painter,
                Pos2::new(right_x, ry),
                Align2::LEFT_TOP,
                "АВТОСМЕНА СУМЕРЕК",
                9.0,
                alpha(pal.text_dim, 0.75),
            );
            ry += 15.0;
            let auto_w = (right_w - 8.0) * 0.5;
            let random_chip = Rect::from_min_size(Pos2::new(right_x, ry), Vec2::new(auto_w, 28.0));
            let fixed_chip = Rect::from_min_size(
                Pos2::new(right_x + auto_w + 8.0, ry),
                Vec2::new(auto_w, 28.0),
            );
            if phase_ok {
                if chip(ui, random_chip, "Случайно", self.game.auto_phase, &pal) {
                    self.game.set_auto(true);
                }
                if chip(ui, fixed_chip, "Фиксированно", !self.game.auto_phase, &pal) {
                    self.game.set_auto(false);
                }
            } else {
                chip_off(painter, random_chip, "Случайно", &pal);
                chip_off(painter, fixed_chip, "Фиксированно", &pal);
            }
            ry += 36.0;

            if self.game.auto_phase {
                text(
                    painter,
                    Pos2::new(right_x, ry),
                    Align2::LEFT_TOP,
                    "МАКСИМУМ ИНТЕРВАЛА",
                    9.0,
                    alpha(pal.text_dim, 0.75),
                );
                ry += 18.0;
                if let Some(secs) = time_slider(
                    ui,
                    painter,
                    right_x,
                    ry,
                    right_w,
                    self.game.auto_max,
                    &pal,
                    "auto_max",
                    game::MIN_AUTO_SECS,
                    game::MAX_PHASE,
                ) {
                    self.game.set_auto_max(secs);
                }
                ry += 28.0;
                text_fit(
                    painter,
                    Pos2::new(right_x, ry),
                    "Каждая смена случайна; следующий интервал отличается.",
                    right_w,11.0,
                    alpha(pal.text_dim, 0.88),
                );
                ry += 25.0;
            } else {
                text(
                    painter,
                    Pos2::new(right_x, ry),
                    Align2::LEFT_TOP,
                    "ВРЕМЯ · ШАХМАТЫ",
                    9.0,
                    alpha(pal.text_dim, 0.75),
                );
                ry += 18.0;
                if phase_ok {
                    if let Some(secs) = time_slider(
                        ui,
                        painter,
                        right_x,
                        ry,
                        right_w,
                        self.game.chess_len,
                        &Palette {
                            accent: chess_acc,
                            ..pal
                        },
                        "chess_time",
                        game::MIN_PHASE,
                        game::MAX_PHASE,
                    ) {
                        self.game.set_len(Phase::Chess, secs);
                    }
                } else {
                    rr(
                        painter,
                        Rect::from_min_size(Pos2::new(right_x, ry), Vec2::new(right_w, 6.0)),
                        3.0,
                        alpha(Color32::WHITE, 0.05),
                        Stroke::NONE,
                    );
                }
                ry += 30.0;

                text(
                    painter,
                    Pos2::new(right_x, ry),
                    Align2::LEFT_TOP,
                    "ВРЕМЯ · ШАШКИ",
                    9.0,
                    alpha(pal.text_dim, 0.75),
                );
                ry += 18.0;
                if phase_ok {
                    if let Some(secs) = time_slider(
                        ui,
                        painter,
                        right_x,
                        ry,
                        right_w,
                        self.game.checkers_len,
                        &Palette {
                            accent: check_acc,
                            ..pal
                        },
                        "checkers_time",
                        game::MIN_PHASE,
                        game::MAX_PHASE,
                    ) {
                        self.game.set_len(Phase::Checkers, secs);
                    }
                } else {
                    rr(
                        painter,
                        Rect::from_min_size(Pos2::new(right_x, ry), Vec2::new(right_w, 6.0)),
                        3.0,
                        alpha(Color32::WHITE, 0.05),
                        Stroke::NONE,
                    );
                }
                ry += 30.0;
            }
        }
        }

        // Правило сумерек: скрывать время и число ходов до смены природы.
        if self.game.nature == Nature::Hybrid {
            pal.accent = shared_acc;
        }
        let hint_chip = Rect::from_min_size(
            Pos2::new(right_x, ry),
            Vec2::new(right_w, 28.0),
        );
        let hint_label = if self.game.hide_switch_hint {
            i18n::tr("Подсказка до смены: скрыта")
        } else {
            i18n::tr("Подсказка до смены: видна")
        };
        if phase_ok {
            if chip(
                ui,
                hint_chip,
                hint_label,
                self.game.hide_switch_hint,
                &pal,
            ) {
                self.game.hide_switch_hint = !self.game.hide_switch_hint;
            }
        } else {
            chip_off(painter, hint_chip, hint_label, &pal);
        }
        ry += 34.0;

        if self.game.nature == Nature::Hybrid {
            pal.accent = check_acc;
        }
        text(
            painter,
            Pos2::new(right_x, ry),
            Align2::LEFT_TOP,
            "ШАШКИ",
            9.0,
            alpha(pal.text_dim, 0.75),
        );
        ry += 15.0;
        let mandatory = self.game.mandatory_capture;
        let crown = self.game.crown_non_pawns;
        let capture_chip = Rect::from_min_size(
            Pos2::new(right_x, ry),
            Vec2::new((right_w - 8.0) * 0.5, 28.0),
        );
        let crown_chip = Rect::from_min_size(
            Pos2::new(right_x + (right_w - 8.0) * 0.5 + 8.0, ry),
            Vec2::new((right_w - 8.0) * 0.5, 28.0),
        );
        let chain_chip = Rect::from_min_size(
            Pos2::new(right_x, ry + 34.0),
            Vec2::new((right_w - 8.0) * 0.5, 28.0),
        );
        let escape_chip = Rect::from_min_size(
            Pos2::new(right_x + (right_w - 8.0) * 0.5 + 8.0, ry + 34.0),
            Vec2::new((right_w - 8.0) * 0.5, 28.0),
        );
        if checkers_ok {
            if chip(
                ui,
                capture_chip,
                if mandatory {
                    i18n::tr("Взятие: да")
                } else {
                    i18n::tr("Взятие: нет")
                },
                mandatory,
                &pal,
            ) {
                self.game.mandatory_capture = !mandatory;
            }
        } else {
            chip_off(
                painter,
                capture_chip,
                if mandatory { i18n::tr("Взятие: да") } else { i18n::tr("Взятие: нет") },
                &pal,
            );
        }
        // Сумеречное правило: в классических режимах переворота нет.
        if phase_ok {
            if chip(
                ui,
                crown_chip,
                if crown {
                    i18n::tr("Дамки: все")
                } else {
                    i18n::tr("Дамки: пешки")
                },
                crown,
                &pal,
            ) {
                self.game.crown_non_pawns = !crown;
            }
        } else {
            chip_off(
                painter,
                crown_chip,
                if crown { i18n::tr("Дамки: все") } else { i18n::tr("Дамки: пешки") },
                &pal,
            );
        }
        if checkers_ok {
            if chip(
                ui,
                chain_chip,
                if self.game.max_chain {
                    i18n::tr("Цепочка: максимум")
                } else {
                    i18n::tr("Цепочка: любая")
                },
                self.game.max_chain,
                &pal,
            ) {
                self.game.max_chain = !self.game.max_chain;
            }
        } else {
            chip_off(
                painter,
                chain_chip,
                if self.game.max_chain {
                    i18n::tr("Цепочка: максимум")
                } else {
                    i18n::tr("Цепочка: любая")
                },
                &pal,
            );
        }
        if nature == Nature::Hybrid {
            if chip(
                ui,
                escape_chip,
                if self.game.king_escape {
                    i18n::tr("Король уходит: да")
                } else {
                    i18n::tr("Король уходит: нет")
                },
                self.game.king_escape,
                &pal,
            ) {
                self.game.king_escape = !self.game.king_escape;
            }
        } else {
            chip_off(
                painter,
                escape_chip,
                if self.game.king_escape {
                    i18n::tr("Король уходит: да")
                } else {
                    i18n::tr("Король уходит: нет")
                },
                &pal,
            );
        }
        // Третья строка настроек шашек: опция про направление взятия.
        let forward_chip = Rect::from_min_size(
            Pos2::new(right_x, ry + 68.0),
            Vec2::new(right_w, 28.0),
        );
        let forward_label = if self.game.capture_forward_only {
            i18n::tr("Бить только вперёд: да")
        } else {
            i18n::tr("Бить только вперёд: нет")
        };
        if checkers_ok {
            if chip(
                ui,
                forward_chip,
                forward_label,
                self.game.capture_forward_only,
                &pal,
            ) {
                self.game.capture_forward_only = !self.game.capture_forward_only;
            }
        } else {
            chip_off(painter, forward_chip, forward_label, &pal);
        }
        // Четвёртая строка: что делать, если у стороны нет ходов.
        let nomove_chip = Rect::from_min_size(
            Pos2::new(right_x, ry + 102.0),
            Vec2::new(right_w, 28.0),
        );
        let nomove_label = if self.game.no_move_loss {
            i18n::tr("Нет хода: поражение")
        } else {
            i18n::tr("Нет хода: ничья")
        };
        // «Нет хода — поражение/ничья» — правило классических шашек: в
        // сумерках нечем ходить — это пропуск хода, а не поражение.
        if self.game.nature == Nature::Checkers {
            if chip(
                ui,
                nomove_chip,
                nomove_label,
                self.game.no_move_loss,
                &pal,
            ) {
                self.game.no_move_loss = !self.game.no_move_loss;
            }
        } else {
            chip_off(painter, nomove_chip, nomove_label, &pal);
        }
        ry += 138.0;
        // Пояснения показываем только там, где опции действуют: в шахматах
        // серые переключатели шашек не должны объяснять сами себя.
        let dim = alpha(pal.text_dim, 0.95);
        if checkers_ok {
            // Длинные пояснения переносятся по словам и сдвигают курсор на
            // свою высоту: раньше они рисовались одной строкой, шрифт жался
            // до 8 px, а конец строки обрезался о край колонки.
            wrapped_note(
                painter,
                right_x,
                &mut ry,
                right_w,
                if mandatory {
                    i18n::tr("Бить обязательно; серию нужно продолжать.")
                } else {
                    i18n::tr("Можно без взятия; серию можно закончить.")
                },
                dim,
            );
            wrapped_note(
                painter,
                right_x,
                &mut ry,
                right_w,
                if self.game.max_chain {
                    i18n::tr("Брать можно только самую длинную серию взятий.")
                } else {
                    i18n::tr("Достаточно любого взятия, длина серии не важна.")
                },
                dim,
            );
            if self.game.nature == Nature::Checkers {
                wrapped_note(
                    painter,
                    right_x,
                    &mut ry,
                    right_w,
                    if self.game.no_move_loss {
                        i18n::tr("Нет хода — поражение.")
                    } else {
                        i18n::tr("Нет хода — ничья.")
                    },
                    dim,
                );
            }
            if phase_ok {
                wrapped_note(
                    painter,
                    right_x,
                    &mut ry,
                    right_w,
                    if self.game.crown_non_pawns {
                        "Дамками становятся все фигуры на последнем ряду, а не только пешки."
                    } else {
                        "Дамками становятся только пешки."
                    },
                    dim,
                );
            }
            if phase_ok {
                wrapped_note(
                    painter,
                    right_x,
                    &mut ry,
                    right_w,
                    if self.game.king_escape {
                        "Король под боем может уйти тихим ходом, даже когда есть обязательное взятие другой шашкой."
                    } else {
                        "Если бьёт другая шашка, король под боем обязан участвовать в общем бою (но сам бить не обязан)."
                    },
                    dim,
                );
            }
            if phase_ok {
                wrapped_note(
                    painter,
                    right_x,
                    &mut ry,
                    right_w,
                    if self.game.damka_pawn_queen {
                        "Пешка, ставшая дамкой, при переходе в шахматы становится ферзём."
                    } else {
                        "Пешка-дамка возвращается в пешки; ферзь — только на последнем ряду."
                    },
                    dim,
                );
            }
            wrapped_note(
                painter,
                right_x,
                &mut ry,
                right_w,
                if self.game.capture_forward_only {
                    "Простые шашки бьют только вперёд — вариант классических шашек."
                } else {
                    "Простые шашки бьют и вперёд, и назад — как в русских шашках."
                },
                dim,
            );
            // Почему «Нет хода» в сумерках серое: там это не поражение.
            if self.game.nature == Nature::Hybrid {
                wrapped_note(
                    painter,
                    right_x,
                    &mut ry,
                    right_w,
                    i18n::tr("В сумерках нечем ходить — пропуск хода; застряли оба — сумерки сразу выводят в шахматы. «Нет хода — поражение» действует только в классических шашках."),
                    dim,
                );
            }
            // «Ловушки» — что это, если включены.
            if self.game.nature == Nature::Hybrid && self.game.go_traps {
                wrapped_note(
                    painter,
                    right_x,
                    &mut ry,
                    right_w,
                    i18n::tr("Ловушки: камни даёт только обычное взятие — пешка и шашка дают 1 камень, сильные фигуры — 2; король и фигура, снятая миной, камней не дают. Камень ставится в шашечной фазе вместо хода (если бой не обязателен) — на свободное пересечение, где вокруг не больше одной фигуры, и только если к нему есть открытый проход от своего края доски (за стеной фигур соперника без щели ставить нельзя); два своих камня на диагонали клетки ловят вышедшую со старта фигуру противника вместе с камнями. Что именно мина делает с попавшейся фигурой — по чипу «Мина»."),
                    dim,
                );
                wrapped_note(
                    painter,
                    right_x,
                    &mut ry,
                    right_w,
                    i18n::tr(match self.game.mine_mode {
                        game::MineMode::All => "Мина «для всех»: всякая фигура, кроме короля, попавшая под мину, гибнет вместе с камнями; зона после срабатывания деактивируется.",
                        game::MineMode::AntiDamka => "Мина «антидамка»: простая шашка гибнет, дамка становится простой шашкой, король теряет дамку и ходит как обычная шашка; зона после срабатывания деактивируется.",
                        game::MineMode::Detain => "Мина «задержание»: камни остаются, а вражеская фигура замирает на заминированной клетке до смены фаз (шашки → шахматы); ловит всякого, кто попадёт на зону, пока идут шашки.",
                    }),
                    dim,
                );
            }
        } else {
            wrapped_note(
                painter,
                right_x,
                &mut ry,
                right_w,
                i18n::tr("Правила шашек относятся к режиму «Шашки» и не действуют в шахматах."),
                dim,
            );
            wrapped_note(
                painter,
                right_x,
                &mut ry,
                right_w,
                i18n::tr("В шахматах нечем ходить — пат (ничья), а не поражение."),
                dim,
            );
        }


        {
        ry += 6.0;
        divider(painter, right_x, ry, right_w, pal.text_dim);
        ry += 16.0;
        // Код правил и сеть — общие настройки: в сумерках нейтральный цвет.
        if self.game.nature == Nature::Hybrid {
            pal.accent = shared_acc;
        }
        group_title(painter, right_x, ry, "Код правил партии", pal.accent);
        ry += 22.0;
        // Код правил один и полный: всегда 9 символов `XXXX-XXXXX` (45 бит),
        // с чипом «Пешка-дамка → ферзь» и без. Тот же код пишется в логи,
        // а правила для соседа едут в маяке и рукопожатии, поэтому настройки
        // восстанавливаются бит в бит.
        let code = rulecode::encode(&rulecode::Rules::from_game(&self.game));
        // Одна строка, как в сетевом окне: код с копированием, поле ввода
        // и «Применить» — все одной высоты и в одном ритме. Если места мало,
        // кнопка уезжает под поля.
        let row_gap = 8.0;
        let box_h = 28.0;
        let apply_label = i18n::tr(i18n::tr("Применить"));
        let apply_w = (painter
            .layout_no_wrap(apply_label.to_string(), FontId::proportional(12.0), pal.text)
            .size()
            .x
            + 30.0)
            .clamp(96.0, 140.0);
        let code_box_w = (painter
            .layout_no_wrap(code.clone(), FontId::proportional(14.0), pal.accent)
            .size()
            .x
            + 46.0)
            .clamp(120.0, right_w * 0.42);
        let inline = right_w - code_box_w - apply_w - row_gap * 2.0 >= 120.0;
        let input_w = if inline {
            right_w - code_box_w - apply_w - row_gap * 2.0
        } else {
            right_w - code_box_w - row_gap
        };
        // Левое поле: сам код с иконкой копирования внутри.
        let code_box = Rect::from_min_size(Pos2::new(right_x, ry), Vec2::new(code_box_w, box_h));
        rr(
            painter,
            code_box,
            8.0,
            alpha(pal.text, 0.06),
            Stroke::new(1.0_f32, alpha(pal.text, 0.18)),
        );
        text(
            painter,
            Pos2::new(code_box.left() + 10.0, code_box.center().y),
            Align2::LEFT_CENTER,
            &code,
            14.0,
            pal.accent,
        );
        let copy_btn = Rect::from_min_size(
            Pos2::new(code_box.right() - 26.0, code_box.top() + 2.0),
            Vec2::new(24.0, 24.0),
        );
        let copy_resp = ui.interact(
            copy_btn,
            ui.id().with(("copy_code", copy_btn.top() as i32)),
            Sense::click(),
        );
        draw_copy_icon(ui, copy_btn, &pal, copy_resp.hovered());
        if copy_resp.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        if copy_resp.on_hover_text(i18n::tr("Копировать")).clicked() {
            ui.ctx().copy_text(code);
            self.rules_code_msg = i18n::tr("Код скопирован").to_string();
        }
        // Поле ввода — сразу за кодом.
        let input_rect = Rect::from_min_size(
            Pos2::new(code_box.right() + row_gap, ry),
            Vec2::new(input_w, box_h),
        );
        rr(
            painter,
            input_rect,
            8.0,
            alpha(pal.text, 0.06),
            Stroke::new(1.0_f32, alpha(pal.text, 0.18)),
        );
        let code_field = egui::TextEdit::singleline(&mut self.rules_code_input)
            .font(FontId::proportional(12.0))
            .text_color(pal.text)
            .frame(false)
            .hint_text("XXXX-XXXXX");
        ui.put(input_rect.shrink2(Vec2::new(8.0, 0.0)), code_field);
        // «Применить» — нейтральная кнопка: без жёлтой заливки, но на всю
        // высоту ряда.
        let apply_rect = if inline {
            Rect::from_min_size(
                Pos2::new(input_rect.right() + row_gap, ry),
                Vec2::new(apply_w, box_h),
            )
        } else {
            Rect::from_min_size(
                Pos2::new(right_x + right_w - apply_w, ry + box_h + row_gap),
                Vec2::new(apply_w, box_h),
            )
        };
        if button(ui, apply_rect, i18n::tr("Применить"), false, &pal,12.0) {
            match rulecode::decode(&self.rules_code_input) {
                Some(rules) => {
                    // Переход в «только шашки» меняет расстановку, поэтому
                    // партия начинается заново; в остальных случаях правила
                    // применяются к текущей позиции.
                    let restart =
                        rules.nature == Nature::Checkers && self.game.nature != Nature::Checkers;
                    rules.apply(&mut self.game);
                    if restart {
                        self.new_game();
                        rules.apply(&mut self.game);
                    }
                    self.rules_code_msg = rules.summary();
                }
                None => {
                    // Старый 7-символьный код (до 0.25.0) или код прежней
                    // сборки 0.25.0: подсказываем обновить версию.
                    self.rules_code_msg = if rulecode::is_old_format(&self.rules_code_input) {
                        i18n::tr("Неверный код. Обновите версию").to_string()
                    } else {
                        i18n::tr("Неверный код").to_string()
                    };
                }
            }
        }
        ry += box_h + if inline { 0.0 } else { box_h + row_gap } + 8.0;
        if !self.rules_code_msg.is_empty() {
            text_fit(
                painter,
                Pos2::new(right_x, ry),
                &self.rules_code_msg,
                right_w,
                11.0,
                alpha(pal.text_dim, 0.95),
            );
            ry += 16.0;
        }
                // Сеть: режим «по сети» скрыт, пока не включён здесь. Блок живёт
        // в правой колонке, под кодом правил — там же, где остальные данные
        // для обмена с соперником.
        divider(painter, right_x, ry, right_w, pal.text_dim);
        ry += 16.0;
group_title(painter, right_x, ry, "Сеть", pal.accent);
        ry += 22.0;
        #[cfg(not(target_arch = "wasm32"))]
        {
            let net_btn = Rect::from_min_size(Pos2::new(right_x, ry), Vec2::new(right_w, 28.0));
            let net_label = if self.net_enabled {
                "Сетевая игра: включена"
            } else {
                "Сетевая игра: выключена"
            };
            if button(ui, net_btn, net_label, self.net_enabled, &pal,12.0) {
                self.net_enabled = !self.net_enabled;
                if self.net_enabled {
                    // Сеть поднимается по требованию — здесь же ОС спросит
                    // разрешение на доступ к частным сетям.
                    if !self.net_ensure() {
                        self.net_enabled = false;
                        self.net_status = i18n::tr("Сеть недоступна").to_string();
                    }
                } else {
                    if self.net_active() {
                        self.net_close("сетевой режим выключен");
                    }
                    if let Some(mut n) = self.net.take() {
                        n.shutdown();
                    }
                    self.mode = Mode::Hotseat;
                }
            }
            ry += 34.0;
        }
        if self.net_enabled {
            // Две настройки в один ряд: по половине ширины колонки.
            let half_chip = (right_w - 8.0) * 0.5;
            let chat_chip = Rect::from_min_size(Pos2::new(right_x, ry), Vec2::new(half_chip, 28.0));
            let side_chip = Rect::from_min_size(
                Pos2::new(right_x + half_chip + 8.0, ry),
                Vec2::new(half_chip, 28.0),
            );
            let label = if self.net_chat_in_pause {
                "Чат в окне паузы: да"
            } else {
                "Чат в окне паузы: нет"
            };
            if chip(ui, chat_chip, label, self.net_chat_in_pause, &pal) {
                self.net_chat_in_pause = !self.net_chat_in_pause;
            }
            let side_label = if self.net_host_black {
                "Хост играет: чёрными"
            } else {
                "Хост играет: белыми"
            };
            // Гость в активном сеансе сторону не выбирает: её задал хост.
            let can_choose_side = self.net_is_host || !self.net_active();
            if chip(ui, side_chip, side_label, self.net_host_black, &pal) && can_choose_side {
                self.net_host_black = !self.net_host_black;
            }
            ry += 34.0;
            // Подсказки одним кеглем, с переносом строк: так читается ровнее,
            // чем сжатый до ширины колонки мелкий текст.
            if self.net_chat_in_pause {
                let h = wrapped_text(
                    painter,
                    Pos2::new(right_x, ry),
                    right_w,
                    &i18n::tr_owned("Наследуется от хоста: у соперника будет так же.".to_string()),
                    11.0,
                    alpha(pal.accent, 0.9),
                );
                ry += h + 5.0;
            }
            let h = wrapped_text(
                painter,
                Pos2::new(right_x, ry),
                right_w,
                &i18n::tr_owned(
                    "«Ждать соперника» — это хост: он задаёт правила, часы, сторону и настройки партии."
                        .to_string(),
                ),
                11.0,
                alpha(pal.text_dim, 0.95),
            );
            ry += h + 3.0;
            let h = wrapped_text(
                painter,
                Pos2::new(right_x, ry),
                right_w,
                &i18n::tr_owned("Подключившийся игрок их наследует.".to_string()),
                11.0,
                alpha(pal.text_dim, 0.95),
            );
            ry += h + 3.0;
            // Белые всегда ходят первыми — поэтому выбор «хост чёрными»
            // означает, что первый ход делает гость (он играет белыми).
            let h = wrapped_text(
                painter,
                Pos2::new(right_x, ry),
                right_w,
                &i18n::tr_owned(
                    "Белые всегда ходят первыми. Если хост выбрал чёрных, первый ход делает гость."
                        .to_string(),
                ),
                11.0,
                alpha(pal.text_dim, 0.95),
            );
            ry += h + 10.0;
        }
        if !self.net_enabled {
            text_fit(
                painter,
                Pos2::new(right_x, ry),
                "Соперники рядом — без сервера. Включите, чтобы появился режим «по сети».",
                right_w,
                11.0,
                alpha(pal.text_dim, 0.95),
            );
            ry += 26.0;
        }
        }

            columns_end = ly.max(ry);
        });
        // Реальная высота содержимого — для бегунка со следующего кадра.
        let content_h = (columns_end - top + off).max(0.0);
        self.settings_content_h = content_h;
        let actual_max = (content_h - view_h).max(0.0);
        if let Some(f) = self.audit_scroll {
            self.settings_scroll = actual_max * f;
        }
        self.settings_scroll = self.settings_scroll.clamp(0.0, actual_max);
        let summary_y = if actual_max > 0.5 {
            card.bottom() - 132.0
        } else {
            (columns_end + 16.0).max(card.bottom() - 132.0)
        };
        if self.game.nature == Nature::Hybrid {
            pal.accent = shared_acc;
        }
        let summary = if self.game.nature != Nature::Hybrid {
            // В классических режимах ни фаз, ни часов хода нет: пишем о режиме.
            match self.game.nature {
                Nature::Chess => {
                    if self.game.promotion_choice {
                        i18n::tr("Сейчас: упрощённые шахматы XV века · превращение с выбором фигуры").to_string()
                    } else {
                        i18n::tr("Сейчас: упрощённые шахматы XV века · превращение всегда в ферзя").to_string()
                    }
                }
                _ => {
                    let forward = if self.game.capture_forward_only {
                        i18n::tr("бить только вперёд")
                    } else {
                        i18n::tr("бить в любую сторону")
                    };
                    i18n::trf(i18n::tr("Сейчас: русские шашки 8×8 · {forward}"), &[("forward", forward)])
                }
            }
        } else if self.game.twilight_by_moves {
            let mut s = i18n::trf(
                i18n::tr("Сейчас: полных ходов в фазе — шахматы {c}, шашки {s}; время хода {secs} с"),
                &[
                    ("c", &self.game.chess_moves.to_string()),
                    ("s", &self.game.checkers_moves.to_string()),
                    ("secs", &format!("{:.0}", self.game.move_time_limit)),
                ],
            );
            if self.game.starter_ends {
                s.push_str(i18n::tr(" · фазу заканчивает начинающий"));
            }
            s
        } else if self.game.auto_phase {
            if self.game.hide_switch_hint {
                // Подсказку скрыли — не выдаём и текущую длительность фазы.
                i18n::trf(
                    i18n::tr("Сейчас: автосмена, 20–{max} с"),
                    &[("max", &format!("{:.0}", self.game.auto_max))],
                )
            } else {
                i18n::trf(
                    i18n::tr("Сейчас: автосмена, 20–{max} с (текущая фаза {phase} с)"),
                    &[
                        ("max", &format!("{:.0}", self.game.auto_max)),
                        ("phase", &format!("{:.0}", self.game.phase_left)),
                    ],
                )
            }
        } else {
            i18n::trf(
                i18n::tr("Сейчас: шахматы {chess} с · шашки {checkers} с"),
                &[
                    ("chess", &format!("{:.0}", self.game.chess_len)),
                    ("checkers", &format!("{:.0}", self.game.checkers_len)),
                ],
            )
        };
        text_fit(
            painter,
            Pos2::new(x, summary_y),
            &summary,
            w,11.0,
            alpha(pal.text, 0.92),
        );
        #[cfg(not(target_arch = "wasm32"))]
        {
            text_fit(
                painter,
                Pos2::new(x, summary_y + 26.0),
                i18n::tr("Свои звуки — sounds (WAV/MP3), музыка — music/theme.wav, фигуры — паки в packs/."),
                w,
                11.0,
                alpha(pal.text_dim, 0.95),
            );


        }
        self.update_check_poll();
        self.report_poll();
        // Обновления — только у десктопа: в браузере версия всегда свежая
        // (страница перезагружается с сайта), а проверка идёт через WinINet.
        #[cfg(not(target_arch = "wasm32"))]
        {
            // кнопка обновлений: проверка версии на GitHub, при наличии —
            // открытие страницы релизов (скачивание делает сам пользователь)
            let upd_state = self.update_state.clone();
            let upd_label: String = match &upd_state {
                updater::UpdateState::Idle => i18n::tr("Обновления").to_string(),
                updater::UpdateState::Checking => i18n::tr("Проверка…").to_string(),
                updater::UpdateState::UpToDate => i18n::tr("Обновлений нет").to_string(),
                updater::UpdateState::Available(ver) => {
                    i18n::trf("Скачать {ver}", &[("ver", ver)])
                }
                updater::UpdateState::Failed => i18n::tr("Сеть недоступна").to_string(),
            };
            let upd_btn = Rect::from_min_size(
                Pos2::new(
                    card.right() - pad - 160.0 - 8.0 - 168.0,
                    card.bottom() - pad - 28.0,
                ),
                Vec2::new(168.0, 28.0),
            );
            if button(
                ui,
                upd_btn,
                &upd_label,
                matches!(upd_state, updater::UpdateState::Available(_)),
                &pal,12.0,
            ) {
                match self.update_state {
                    updater::UpdateState::Available(_) => updater::open_downloads(),
                    updater::UpdateState::Checking => {}
                    _ => self.update_check_start(),
                }
            }
        }

        let close = Rect::from_min_size(
            Pos2::new(card.right() - pad - 160.0, card.bottom() - pad - 28.0),
            Vec2::new(160.0, 28.0),
        );
        if button(ui, close, "Готово", true, &pal,12.0) {
            self.settings = false;
        }

        // скроллбар настроек: полупрозрачная дорожка и бегунок
        if actual_max > 0.5 {
            let track = Rect::from_min_max(
                Pos2::new(card.right() - 12.0, top + 2.0),
                Pos2::new(card.right() - 6.0, bottom_limit - 2.0),
            );
            painter.rect_filled(track, 3.0, alpha(Color32::WHITE, 0.08));
            let thumb_h = (view_h / content_h * track.height()).clamp(28.0, track.height());
            let thumb_y = track.top()
                + self.settings_scroll / actual_max * (track.height() - thumb_h).max(0.0);
            let thumb = Rect::from_min_size(
                Pos2::new(track.left(), thumb_y),
                Vec2::new(track.width(), thumb_h),
            );
            painter.rect_filled(thumb, 3.0, alpha(Color32::WHITE, 0.30));
            let resp = ui.interact(thumb, ui.id().with("settings_scrollbar"), Sense::drag());
            if resp.dragged() {
                let factor = actual_max / (track.height() - thumb_h).max(1.0);
                self.settings_scroll =
                    (self.settings_scroll + resp.drag_delta().y * factor).clamp(0.0, actual_max);
            }
            if resp.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::Grab);
            }
        }
    }

    // ------------------------- сетевое окно -------------------------

    /// Подключение по введённому адресу: разбирает строку и запускает коннект.
    fn net_connect_addr(&mut self, addr: std::net::SocketAddr) {
        self.net_left = false;
        let flags = self.net_settings_flags();
        if let Some(net) = self.net.as_mut() {
            net.set_settings(flags);
            net.connect(addr);
            self.net_status = i18n::trf(
                "Подключение к {addr}…",
                &[("addr", &addr.to_string())],
            );
        }
    }

    /// Разобрать поле подключения: адрес, ID или код приглашения.
    /// Последний октет своего адреса: «185» для 192.168.10.185.
    fn short_last_octet(&self) -> Option<u8> {
        let own: std::net::Ipv4Addr = self.local_ip.as_deref()?.parse().ok()?;
        Some(own.octets()[3])
    }

    /// Короткий адрес для своей сети: «185» → 192.168.10.185:47771.
    ///
    /// Берём три октета своего адреса и подставляем введённый последний —
    /// так работает при маске 255.255.255.0, то есть почти во всех домашних
    /// сетях. При другой маске прямое подключение не удастся, и игрок просто
    /// введёт полный адрес или код приглашения.
    fn short_addr(&self, raw: &str) -> Option<std::net::SocketAddr> {
        if raw.is_empty() || raw.len() > 3 || !raw.chars().all(|c| c.is_ascii_digit()) {
            return None;
        }
        let last: u8 = raw.parse().ok()?;
        let own: std::net::Ipv4Addr = self.local_ip.as_deref()?.parse().ok()?;
        let o = own.octets();
        Some(std::net::SocketAddr::from((
            std::net::Ipv4Addr::new(o[0], o[1], o[2], last),
            net::TCP_PORT,
        )))
    }

    fn net_route_connect(&mut self) {
        #[cfg(target_arch = "wasm32")]
        {
            self.web_join_room();
            return;
        }
        let raw = self.net_addr_input.trim().to_string();
        if raw.is_empty() {
            return;
        }
        // «185» вместо полного адреса — короткий путь для своей сети.
        if let Some(addr) = self.short_addr(&raw) {
            self.net_connect_addr(addr);
            return;
        }
        let Some(code) = normalize_code(&raw) else {
            // Точка/двоеточие или иные символы — это адрес.
            self.net_connect_input();
            return;
        };
        let id8 = match code.chars().count() {
            // Код приглашения — только ID: 8 символов.
            8 => code,
            _ => {
                self.net_status = i18n::tr("Неверный код").to_string();
                return;
            }
        };
        let id = format!("{}-{}", &id8[..4], &id8[4..]);
        if !net::valid_id(&id) {
            self.net_status = i18n::tr("Неверный код").to_string();
            return;
        }
        // Соперник уже виден в локальной сети — подключаемся по его адресу.
        // Правила берём из его маяка: то, что показывал список «игроки рядом».
        let peer = self.net.as_ref().and_then(|n| {
            n.peers()
                .iter()
                .find(|p| strip_code(&p.id) == id8)
                .cloned()
        });
        if let Some(p) = peer {
            self.net_connect_addr(p.addr);
            if let Some(code) = &p.rules {
                if let Some(rules) = rulecode::decode(code) {
                    self.net_status = i18n::trf(
                        "Подключение к {addr}: {summary}",
                        &[("addr", &p.addr.to_string()), ("summary", &rules.summary())],
                    );
                }
            }
            return;
        }
        self.net_status = i18n::tr("Соперник не найден в этой сети").to_string();
    }

    /// Разобрать адрес из поля: «192.168.1.5» или «192.168.1.5:47771».
    fn net_connect_input(&mut self) {
        let raw = self.net_addr_input.trim().to_string();
        if raw.is_empty() {
            return;
        }
        let (ip, port) = match raw.rsplit_once(':') {
            Some((ip, port)) => (ip.to_string(), port.to_string()),
            None => (raw.clone(), net::TCP_PORT.to_string()),
        };
        match format!("{}:{}", ip, port).parse::<std::net::SocketAddr>() {
            Ok(addr) => self.net_connect_addr(addr),
            Err(_) => {
                self.net_status = i18n::tr("Неверный адрес").to_string();
            }
        }
    }

    /// Отправка строки чата: пустую строку не шлём, ввод очищается.
    fn net_chat_send(&mut self) {
        let text = self.net_chat_input.trim().to_string();
        if text.is_empty() {
            return;
        }
        self.net_chat_input.clear();
        self.net_chat.push((text.clone(), true, web_time::Instant::now()));
        self.net_send(net::OutMsg::Chat(text));
    }

    /// Окно сетевой игры: свой адрес, список игроков рядом, чат.
    fn paint_net(&mut self, ui: &mut egui::Ui, painter: &egui::Painter, layout: &Layout) {
        #[cfg(target_arch = "wasm32")]
        {
            if self.net.is_some() {
                self.paint_net_web(ui, painter, layout);
                return;
            }
        }
        let pal = Palette::for_phase(self.game.phase);
        let next = Palette::for_phase(self.game.phase.other());
        let cur = blend(pal, next, smooth(self.game.trans));
        painter.rect_filled(layout.full, 0.0, Color32::from_black_alpha(175));

        // Единый ритм окна: поле 22 по кругу, заголовок 26, зазор 12,
        // внизу справа текстовая кнопка «Закрыть» (как «Понятно» в правилах).
        // Высота карточки подгоняется под содержимое, лишних пустот нет;
        // если содержимое не влезает — справа полупрозрачный скроллбар.
        let pad = 22.0;
        let title_h = 26.0;
        let gap = 12.0;
        let card_w = 560.0;
        let session = self.net_active();
        let Some(net) = self.net.as_ref() else {
            let card = Rect::from_center_size(layout.board.center(), Vec2::new(card_w, 150.0));
            self.net_rect = card;
            rr(
                painter,
                card,
                22.0,
                Color32::from_rgb(22, 20, 30),
                Stroke::new(1.0_f32, alpha(cur.accent, 0.25)),
            );
            text_fit(
                painter,
                Pos2::new(card.left() + pad, card.center().y - 8.0),
                "Сеть недоступна в этой сборке.",
                card_w - pad * 2.0,11.0,
                cur.text_dim,
            );
            let close = Rect::from_min_size(
                Pos2::new(card.right() - pad - 96.0, card.top() + 14.0),
                Vec2::new(96.0, 28.0),
            );
            if button(ui, close, "Закрыть", false, &cur,12.0) {
                self.net_window = false;
            }
            return;
        };
        let id = net.my_id();
        let hosting = net.hosting();
        let peers = net.peers();
        let peers_n = peers.len().min(5);
        // Первый кадр — оценка по фактическим отступам отрисовки,
        // дальше берём измеренную высоту (см. конец функции).
        let estimate_h = if session {
            26.0 + 28.0 + 20.0 + 160.0 + 42.0 + 42.0
        } else {
            let mut h = 16.0 + 42.0 + 30.0 + 74.0 + 16.0;
            h += if peers_n == 0 {
                78.0
            } else {
                peers_n as f32 * 36.0 + 8.0
            };
            h += 16.0 + 42.0 + if self.net_status.is_empty() { 0.0 } else { 18.0 };
            h
        };
        let content_h = if self.net_content_h > 1.0 {
            self.net_content_h
        } else {
            estimate_h
        };
        let view_max = (layout.full.height() - 200.0).max(200.0);
        let view_h = content_h.min(view_max);
        let max_off = (content_h - view_h).max(0.0);
        // Нижнего ряда под «Закрыть» больше нет: кнопка ушла в шапку.
        // Нижнее поле чуть больше `pad`: у заголовка сверху есть вынос шрифта,
        // и без этой добавки низ выглядел поджатым относительно верха.
        let card_h = pad + title_h + gap + view_h + pad + 5.0;
        let half = card_h * 0.5;
        let mut cy = layout.board.center().y;
        let lo = layout.full.top() + 20.0 + half;
        let hi = layout.full.bottom() - 20.0 - half;
        cy = if lo <= hi {
            cy.clamp(lo, hi)
        } else {
            layout.full.center().y
        };
        let card = Rect::from_center_size(Pos2::new(layout.board.center().x, cy), Vec2::new(card_w, card_h));
        self.net_rect = card;
        rr(
            painter,
            card,
            22.0,
            Color32::from_rgb(22, 20, 30),
            Stroke::new(1.0_f32, alpha(cur.accent, 0.25)),
        );
        // Заголовок: поднимаем на высоту верхнего выноса шрифта, чтобы
        // визуальный отступ сверху совпадал с отступом снизу (pad).
        text(
            painter,
            Pos2::new(card.left() + pad, card.top() + pad - 7.0),
            Align2::LEFT_TOP,
            "СЕТЕВАЯ ИГРА",
            15.0,
            cur.accent,
        );
        // Закрытие — в правом верхнем углу, как в окне «Сообщить о проблеме».
        let close = Rect::from_min_size(
            Pos2::new(card.right() - pad - 96.0, card.top() + 14.0),
            Vec2::new(96.0, 28.0),
        );
        if button(ui, close, "Закрыть", false, &cur,12.0) {
            self.net_window = false;
        }

        let inner = Rect::from_min_max(
            Pos2::new(card.left() + pad, card.top() + pad + title_h + gap),
            Pos2::new(card.right() - pad, card.bottom() - pad),
        );
        let sb_w = if max_off > 0.5 { 12.0 } else { 0.0 };
        let view = Rect::from_min_max(
            inner.left_top(),
            Pos2::new(inner.right() - sb_w, inner.bottom()),
        );
        let w = view.width();

        let wheel = ui.input(|i| i.raw_scroll_delta.y);
        if let Some(m) = ui.input(|i| i.pointer.latest_pos()) {
            if inner.contains(m) && max_off > 0.5 {
                self.net_scroll = (self.net_scroll - wheel * 0.5).clamp(0.0, max_off);
            }
        }
        self.net_scroll = self.net_scroll.clamp(0.0, max_off);
        let off = self.net_scroll;

        let mut measured_h = 0.0f32;
        let _ = ui.scope_builder(egui::UiBuilder::new().max_rect(view), |ui| {
            ui.set_clip_rect(view);
            let cp = &ui.painter().clone();
            let vy = |yy: f32| view.top() + yy - off;
            let mut y = 0.0;

            if session {
                // --- активный сеанс: соперник, чат, закрытие ---
                let sess = self.net_session().unwrap();
                let side_label = match self.net_side {
                    Some(Side::White) => i18n::tr("вы играете белыми").to_string(),
                    Some(Side::Black) => i18n::tr("вы играете чёрными").to_string(),
                    None => String::new(),
                };
                text_fit(
                    cp,
                    Pos2::new(card.left() + pad, vy(y)),
                    &format!(
                        "{} · {} · {}",
                        i18n::trf("Соперник {id}", &[("id", &net::display_id(&sess.peer_id))]),
                        side_label,
                        sess.peer_addr
                    ),
                    w,11.0,
                    cur.text,
                );
                y += 18.0 + 8.0;
                text_fit(
                    cp,
                    Pos2::new(card.left() + pad, vy(y)),
                    &self.net_status,
                    w,11.0,
                    cur.accent,
                );
                y += 16.0 + 12.0;

                // чат: сообщения живут 60 секунд, в логи не пишутся
                text(
                    cp,
                    Pos2::new(card.left() + pad, vy(y)),
                    Align2::LEFT_TOP,
                    "ЧАТ",
                    9.0,
                    alpha(cur.text_dim, 0.75),
                );
                y += 16.0 + 4.0;
                let chat_top = y;
                let chat_bottom = y + 150.0;
                let mut cyy = chat_bottom - 16.0;
                for (msg, mine, _) in self.net_chat.iter().rev() {
                    if cyy < chat_top {
                        break;
                    }
                    let prefix = if *mine {
                        i18n::tr("вы").to_string()
                    } else {
                        i18n::tr("соперник").to_string()
                    };
                    let line = format!("{}: {}", prefix, msg);
                    let color = if *mine { cur.accent } else { cur.text };
                    text_fit(cp, Pos2::new(card.left() + pad, vy(cyy)), &line, w,11.0, color);
                    cyy -= 17.0;
                }
                y = chat_bottom + 10.0;

                // ввод чата: поле слева, кнопка — у правого края
                let input_w = w - 100.0;
                let input_rect =
                    Rect::from_min_size(Pos2::new(card.left() + pad, vy(y)), Vec2::new(input_w, 28.0));
                rr(
                    cp,
                    input_rect,
                    8.0,
                    alpha(Color32::WHITE, 0.05),
                    Stroke::new(1.0_f32, alpha(Color32::WHITE, 0.10)),
                );
                let field = egui::TextEdit::singleline(&mut self.net_chat_input)
                    .font(FontId::proportional(12.5))
                    .text_color(cur.text)
                    .frame(false)
                    .hint_text(i18n::tr("сообщение…"));
                ui.put(input_rect.shrink2(Vec2::new(6.0, 0.0)), field);
                let send = Rect::from_min_size(
                    Pos2::new(view.right() - 92.0, vy(y) + 1.0),
                    Vec2::new(92.0, 28.0),
                );
                // Enter проверяем без has_focus(): singleline-поле отдаёт
                // фокус в момент нажатия, и проверка фокуса давала false.
                let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
                if button(ui, send, "Отправить", false, &cur,12.0) || enter {
                    self.net_chat_send();
                }
                y += 30.0 + 12.0;

                let close_btn =
                    Rect::from_min_size(Pos2::new(card.left() + pad, vy(y)), Vec2::new(w, 36.0));
                if button(ui, close_btn, "Закрыть сеанс", true, &cur,12.0) {
                    self.net_close("закрыт вами");
                }
            } else {
                // --- поиск соперника ---
                // Код приглашения — только сетевой ID: правила теперь едут
                // в маяке и видны в списке «игроки рядом», а точные приходят
                // при соединении. Поле выделяемое мышью — код можно
                // скопировать и без кнопки.
                let invite = id.clone();
                let beacon_rules = rulecode::encode(&rulecode::Rules::from_game(&self.game));
                if let Some(n) = self.net.as_ref() {
                    n.set_beacon_rules(&beacon_rules);
                }
                text(
                    cp,
                    Pos2::new(card.left() + pad, vy(y)),
                    Align2::LEFT_TOP,
                    "ID ИГРОКА",
                    9.0,
                    alpha(cur.text_dim, 0.75),
                );
                y += 16.0;
                // Два поля в один ряд: слева код игрока (с копированием),
                // справа поле подключения. Ширины равные, тексты не обрезаются:
                // оба поля начинаются на общей левой линии контента.
                let row_gap = 8.0;
                let half_w = (w - row_gap) * 0.5;
                let stacked = half_w < 150.0;
                let box_h = 30.0;
                let box_w = if stacked { w } else { half_w };
                let id_box = Rect::from_min_size(
                    Pos2::new(card.left() + pad, vy(y)),
                    Vec2::new(box_w, box_h),
                );
                rr(
                    cp,
                    id_box,
                    8.0,
                    alpha(Color32::WHITE, 0.05),
                    Stroke::new(1.0_f32, alpha(Color32::WHITE, 0.10)),
                );
                self.net_code_view = invite.clone();
                let code_field = egui::TextEdit::singleline(&mut self.net_code_view)
                    .font(FontId::proportional(14.0))
                    .text_color(cur.text)
                    .frame(false);
                let code_rect = Rect::from_min_max(
                    Pos2::new(id_box.left() + 8.0, id_box.top() + 2.0),
                    Pos2::new(id_box.right() - 30.0, id_box.bottom() - 2.0),
                );
                ui.put(code_rect, code_field);
                // Иконка копирования — внутри поля, у правого края.
                let copy = Rect::from_min_size(
                    Pos2::new(id_box.right() - 28.0, id_box.top() + 2.0),
                    Vec2::new(26.0, 28.0),
                );
                let copy_resp = ui.interact(
                    copy,
                    ui.id().with(("net_copy", copy.top() as i32)),
                    Sense::click(),
                );
                draw_copy_icon(ui, copy, &cur, copy_resp.hovered());
                if copy_resp.hovered() {
                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                }
                if copy_resp.on_hover_text(i18n::tr("Копировать")).clicked() {
                    ui.ctx().copy_text(invite);
                    self.net_status = i18n::tr("Код скопирован").to_string();
                }
                let addr_rect = Rect::from_min_size(
                    Pos2::new(
                        if stacked {
                            card.left() + pad
                        } else {
                            card.left() + pad + box_w + row_gap
                        },
                        vy(y) + if stacked { box_h + row_gap } else { 0.0 },
                    ),
                    Vec2::new(box_w, box_h),
                );
                rr(
                    cp,
                    addr_rect,
                    8.0,
                    alpha(Color32::WHITE, 0.05),
                    Stroke::new(1.0_f32, alpha(Color32::WHITE, 0.10)),
                );
                let addr_field = egui::TextEdit::singleline(&mut self.net_addr_input)
                    .font(FontId::proportional(12.5))
                    .text_color(cur.text)
                    .frame(false)
                    .hint_text(i18n::tr("IP или код"));
                ui.put(addr_rect.shrink2(Vec2::new(8.0, 0.0)), addr_field);
                y += box_h + if stacked { box_h + row_gap } else { 0.0 } + 10.0;

                // Уведомление — сразу под полем кода, а не внизу окна.
                if !self.net_status.is_empty() {
                    text_fit(
                        cp,
                        Pos2::new(card.left() + pad, vy(y)),
                        &self.net_status,
                        w,11.0,
                        cur.accent,
                    );
                    y += 17.0;
                }
                // Свой адрес: его достаточно ввести на втором компьютере,
                // если автоматический поиск не сработал.
                let addr_text = match &self.local_ip {
                    Some(ip) => i18n::trf("IP-адрес в локальной сети: {ip}", &[("ip", ip)]),
                    None => i18n::tr("IP-адрес в локальной сети: не определён").to_string(),
                };
                text_fit(
                    cp,
                    Pos2::new(card.left() + pad, vy(y)),
                    &addr_text,
                    w,11.0,
                    alpha(cur.text_dim, 0.9),
                );
                y += 16.0;
                // Домашняя сеть обычно /24: тогда хватает последнего октета.
                if let Some(last) = self.short_last_octet() {
                    let hint = i18n::trf(
                        "Вместо адреса можно ввести «{last}» — если маска 255.255.255.0",
                        &[("last", &last.to_string())],
                    );
                    text_fit(
                        cp,
                        Pos2::new(card.left() + pad, vy(y)),
                        &hint,
                        w - 30.0,11.0,
                        alpha(cur.text_dim, 0.75),
                    );
                    y += 15.0;
                }
                y += 14.0;

                // подключение: адрес, ID или код приглашения — и ожидание
                // соперника в одном ряду, кнопки — у правого края
                text(
                    cp,
                    Pos2::new(card.left() + pad, vy(y)),
                    Align2::LEFT_TOP,
                    "ПОДКЛЮЧЕНИЕ",
                    9.0,
                    alpha(cur.text_dim, 0.75),
                );
                y += 16.0;
                // Кнопки под свои подписи целиком: поле ввода отдаёт им ширину,
                // его самого хватает на адрес или код приглашения.
                let btn_gap = 8.0;
                let btn_w = (w - btn_gap) * 0.5;
                let go = Rect::from_min_size(
                    Pos2::new(card.left() + pad, vy(y) + 1.0),
                    Vec2::new(btn_w, 28.0),
                );
                if button(ui, go, "Подключиться к хосту", false, &cur,12.0) {
                    self.net_route_connect();
                }
                let wait_btn = Rect::from_min_size(
                    Pos2::new(card.left() + pad + btn_w + btn_gap, vy(y) + 1.0),
                    Vec2::new(btn_w, 28.0),
                );
                if hosting {
                    if button(ui, wait_btn, "Отменить ожидание", true, &cur,12.0) {
                        if let Some(n) = self.net.as_mut() {
                            n.cancel_hosting();
                        }
                        self.net_status.clear();
                    }
                } else if button(ui, wait_btn, "Я хост. Ждать соперника", true, &cur,12.0) {
                    self.net_left = false;
                    let flags = self.net_settings_flags();
                    if let Some(n) = self.net.as_mut() {
                        n.set_settings(flags);
                        n.host();
                    }
                    self.net_status = match &self.local_ip {
                        Some(ip) => i18n::trf(
                            "Ждём соперника: {ip} — пусть введёт этот адрес",
                            &[("ip", ip)],
                        ),
                        None => i18n::tr("Ждём соперника…").to_string(),
                    };
                }
                y += 30.0 + 6.0;

                // игроки рядом
                text(
                    cp,
                    Pos2::new(card.left() + pad, vy(y)),
                    Align2::LEFT_TOP,
                    "ИГРОКИ РЯДОМ",
                    9.0,
                    alpha(cur.text_dim, 0.75),
                );
                y += 16.0;
                if peers.is_empty() {
                    // Подсказки того же кегля, что и «Адрес в сети» выше.
                    text_fit(
                        cp,
                        Pos2::new(card.left() + pad, vy(y)),
                        &i18n::tr("Пока никого. Откройте игру на другом компьютере.").to_string(),
                        w,11.0,
                        alpha(cur.text_dim, 0.9),
                    );
                    y += 17.0;
                    text_fit(
                        cp,
                        Pos2::new(card.left() + pad, vy(y)),
                        "Нужны обе игры в одной сети и профиль сети «частная».",
                        w,11.0,
                        alpha(cur.text_dim, 0.9),
                    );
                    y += 17.0;
                    text_fit(
                        cp,
                        Pos2::new(card.left() + pad, vy(y)),
                        "Разрешение в брандмауэре: UDP 47772, TCP 47771.",
                        w,
                        11.0,
                        alpha(cur.text_dim, 0.9),
                    );
                    y += 17.0;
                    if let Some(ip) = &self.local_ip {
                        text_fit(
                            cp,
                            Pos2::new(card.left() + pad, vy(y)),
                            &i18n::trf(
                                "Не видит автоматически — введите на другом компьютере адрес {ip}.",
                                &[("ip", ip)],
                            ),
                            w,11.0,
                            alpha(cur.accent, 0.9),
                        );
                        y += 17.0;
                    }
                    y += 10.0;
                } else {
                    for peer in peers.iter().take(5) {
                        let row =
                            Rect::from_min_size(Pos2::new(card.left() + pad, vy(y)), Vec2::new(w, 28.0));
                        rr(cp, row, 8.0, alpha(Color32::WHITE, 0.04), Stroke::NONE);
                        let peer_line = match &peer.rules {
                            Some(code) => format!(
                                "{} · {} · {}",
                                net::display_id(&peer.id),
                                peer.addr,
                                code
                            ),
                            None => format!("{} · {}", net::display_id(&peer.id), peer.addr),
                        };
                        text_fit(
                            cp,
                            Pos2::new(card.left() + pad + 10.0, vy(y) + 8.0),
                            &peer_line,
                            w - 130.0,11.0,
                            cur.text,
                        );
                        let btn = Rect::from_min_size(
                            Pos2::new(view.right() - 116.0, vy(y) + 2.0),
                            Vec2::new(110.0, 28.0),
                        );
                        if button(ui, btn, "Подключиться", false, &cur,12.0) {
                            self.net_connect_addr(peer.addr);
                        }
                        y += 36.0;
                    }
                    y += 8.0;
                }

                // приветствие — единственное сообщение до начала партии
                text(
                    cp,
                    Pos2::new(card.left() + pad, vy(y)),
                    Align2::LEFT_TOP,
                    "ПРИВЕТСТВИЕ",
                    9.0,
                    alpha(cur.text_dim, 0.75),
                );
                y += 16.0;
                let greet_rect =
                    Rect::from_min_size(Pos2::new(card.left() + pad, vy(y)), Vec2::new(w, 60.0));
                rr(
                    cp,
                    greet_rect,
                    8.0,
                    alpha(Color32::WHITE, 0.05),
                    Stroke::new(1.0_f32, alpha(Color32::WHITE, 0.10)),
                );
                let greet = egui::TextEdit::singleline(&mut self.net_greeting)
                    .font(FontId::proportional(12.5))
                    .text_color(cur.text)
                    .frame(false)
                    .hint_text(i18n::tr("короткое сообщение сопернику"));
                ui.put(greet_rect.shrink(6.0), greet);
                // Без хвостового отступа: нижнее поле карточки равно верхнему,
                // его даёт `pad` при расчёте высоты карточки.
                y += 60.0;
            }
            // Высота карточки на следующий кадр: ровно столько, сколько заняли.
            measured_h = y;
        });
        if measured_h > 1.0 {
            self.net_content_h = measured_h;
        }

        // скроллбар: полупрозрачная дорожка и бегунок, колесо и перетаскивание
        if max_off > 0.5 {
            let track = Rect::from_min_max(
                Pos2::new(inner.right() - 9.0, inner.top() + 2.0),
                Pos2::new(inner.right() - 3.0, inner.bottom() - 2.0),
            );
            painter.rect_filled(track, 3.0, alpha(Color32::WHITE, 0.08));
            let thumb_h = (view_h / content_h * track.height()).clamp(28.0, track.height());
            let thumb_y =
                track.top() + off / max_off * (track.height() - thumb_h).max(0.0);
            let thumb = Rect::from_min_size(
                Pos2::new(track.left(), thumb_y),
                Vec2::new(track.width(), thumb_h),
            );
            painter.rect_filled(thumb, 3.0, alpha(Color32::WHITE, 0.30));
            let resp = ui.interact(thumb, ui.id().with("net_scrollbar"), Sense::drag());
            if resp.dragged() {
                let factor = max_off / (track.height() - thumb_h).max(1.0);
                self.net_scroll =
                    (self.net_scroll + resp.drag_delta().y * factor).clamp(0.0, max_off);
            }
            if resp.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::Grab);
            }
        }
    }

    // ------------------------- сеть в браузере (комната по коду) -------------------------

    /// Поднять сеть в wasm и войти в комнату из ссылки `?room=CODE`.
    #[cfg(target_arch = "wasm32")]
    fn web_init_net(&mut self) {
        // В браузере сеть доступна всегда: отдельного разрешения ОС не нужно.
        self.net_enabled = true;
        net::relay_probe_start();
        if let Some(room) = net::query_room() {
            self.net_addr_input = room.clone();
            self.net_open_requested = true;
            self.net_window = true;
            self.net_auto_join = Some(room);
            self.mode = Mode::Network;
        }
    }

    /// Создать комнату: код генерируется, релей ждёт второго игрока.
    #[cfg(target_arch = "wasm32")]
    fn web_host_room(&mut self) {
        if !self.net_ensure() {
            return;
        }
        self.net_left = false;
        let flags = self.net_settings_flags();
        if let Some(net) = self.net.as_mut() {
            net.set_settings(flags);
            net.host();
            let code = net.room_code();
            self.net_code_view = code.clone();
            self.net_status = if code.is_empty() {
                i18n::tr("Создаём комнату…").to_string()
            } else {
                i18n::trf("Комната создана: {code} — ждём соперника", &[("code", &code)])
            };
        }
        self.mode = Mode::Network;
    }

    /// Войти по коду комнаты (код — в поле net_addr_input).
    #[cfg(target_arch = "wasm32")]
    fn web_join_room(&mut self) {
        let raw = self.net_addr_input.trim().to_string();
        let Some(code) = net::normalize_room(&raw) else {
            self.net_status = i18n::tr("Неверный код комнаты").to_string();
            return;
        };
        if !self.net_ensure() {
            return;
        }
        self.net_left = false;
        let flags = self.net_settings_flags();
        if let Some(net) = self.net.as_mut() {
            net.set_settings(flags);
            net.set_room(&code);
            net.connect(std::net::SocketAddr::from((std::net::Ipv4Addr::UNSPECIFIED, 0)));
        }
        self.net_addr_input = code.clone();
        self.net_status = i18n::trf("Подключение к комнате {code}…", &[("code", &code)]);
        self.mode = Mode::Network;
    }

    /// Окно сетевой игры в браузере: комната по коду вместо LAN-адресов.
    #[cfg(target_arch = "wasm32")]
    fn paint_net_web(&mut self, ui: &mut egui::Ui, painter: &egui::Painter, layout: &Layout) {
        let pal = Palette::for_phase(self.game.phase);
        let next = Palette::for_phase(self.game.phase.other());
        let cur = blend(pal, next, smooth(self.game.trans));
        painter.rect_filled(layout.full, 0.0, Color32::from_black_alpha(175));

        let pad = 22.0;
        let title_h = 26.0;
        let gap = 12.0;
        let card_w = 560.0;
        let session = self.net_active();
        let (code, link, hosting) = match self.net.as_ref() {
            Some(n) => (n.room_code(), n.room_link(), n.hosting()),
            None => (String::new(), String::new(), false),
        };
        let content_h = if session {
            26.0 + 28.0 + 20.0 + 160.0 + 42.0 + 38.0
        } else if hosting {
            20.0 + 46.0 + 20.0 + 38.0 + 24.0 + 20.0 + 62.0 + 36.0 + 16.0
        } else {
            20.0 + 34.0 + 8.0 + 34.0 + 24.0 + 20.0 + 62.0 + 38.0 + 16.0
        };
        let card_h = pad + title_h + gap + content_h + pad + 5.0;
        let half = card_h * 0.5;
        let mut cy = layout.board.center().y;
        let lo = layout.full.top() + 20.0 + half;
        let hi = layout.full.bottom() - 20.0 - half;
        cy = if lo <= hi {
            cy.clamp(lo, hi)
        } else {
            layout.full.center().y
        };
        let card = Rect::from_center_size(Pos2::new(layout.board.center().x, cy), Vec2::new(card_w, card_h));
        self.net_rect = card;
        rr(
            painter,
            card,
            22.0,
            Color32::from_rgb(22, 20, 30),
            Stroke::new(1.0_f32, alpha(cur.accent, 0.25)),
        );
        text(
            painter,
            Pos2::new(card.left() + pad, card.top() + pad - 7.0),
            Align2::LEFT_TOP,
            "СЕТЕВАЯ ИГРА",
            15.0,
            cur.accent,
        );
        let close = Rect::from_min_size(
            Pos2::new(card.right() - pad - 96.0, card.top() + 14.0),
            Vec2::new(96.0, 28.0),
        );
        if button(ui, close, "Закрыть", false, &cur, 12.0) {
            self.net_window = false;
        }

        let inner = Rect::from_min_max(
            Pos2::new(card.left() + pad, card.top() + pad + title_h + gap),
            Pos2::new(card.right() - pad, card.bottom() - pad),
        );
        let w = inner.width();
        let _ = ui.scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
            ui.set_clip_rect(inner);
            let cp = &ui.painter().clone();
            let py = |yy: f32| inner.top() + yy;
            let mut y = 0.0f32;

            if session {
                // --- активный сеанс: соперник, чат, закрытие ---
                let sess = self.net_session().unwrap();
                let side_label = match self.net_side {
                    Some(Side::White) => i18n::tr("вы играете белыми").to_string(),
                    Some(Side::Black) => i18n::tr("вы играете чёрными").to_string(),
                    None => String::new(),
                };
                let peer_label = i18n::trf("Соперник {id}", &[("id", &net::display_id(&sess.peer_id))]);
                let line = if code.is_empty() {
                    format!("{} · {}", peer_label, side_label)
                } else {
                    format!(
                        "{} · {} · {}",
                        peer_label,
                        side_label,
                        i18n::trf("комната {code}", &[("code", &code)])
                    )
                };
                text_fit(cp, Pos2::new(inner.left(), py(y)), &line, w, 11.0, cur.text);
                y += 26.0;
                text_fit(cp, Pos2::new(inner.left(), py(y)), &self.net_status, w, 11.0, cur.accent);
                y += 28.0;

                text(
                    cp,
                    Pos2::new(inner.left(), py(y)),
                    Align2::LEFT_TOP,
                    "ЧАТ",
                    9.0,
                    alpha(cur.text_dim, 0.75),
                );
                y += 20.0;
                let chat_top = y;
                let chat_bottom = y + 150.0;
                let mut chy = chat_bottom - 16.0;
                for (msg, mine, _) in self.net_chat.iter().rev() {
                    if chy < chat_top {
                        break;
                    }
                    let prefix = if *mine {
                        i18n::tr("вы").to_string()
                    } else {
                        i18n::tr("соперник").to_string()
                    };
                    let line = format!("{}: {}", prefix, msg);
                    let color = if *mine { cur.accent } else { cur.text };
                    text_fit(cp, Pos2::new(inner.left(), py(chy)), &line, w, 11.0, color);
                    chy -= 17.0;
                }
                y = chat_bottom + 10.0;
                let input_w = w - 100.0;
                let input_rect =
                    Rect::from_min_size(Pos2::new(inner.left(), py(y)), Vec2::new(input_w, 28.0));
                rr(
                    cp,
                    input_rect,
                    8.0,
                    alpha(Color32::WHITE, 0.05),
                    Stroke::new(1.0_f32, alpha(Color32::WHITE, 0.10)),
                );
                let field = egui::TextEdit::singleline(&mut self.net_chat_input)
                    .font(FontId::proportional(12.5))
                    .text_color(cur.text)
                    .frame(false)
                    .hint_text(i18n::tr("сообщение…"));
                ui.put(input_rect.shrink2(Vec2::new(6.0, 0.0)), field);
                let send = Rect::from_min_size(
                    Pos2::new(inner.right() - 92.0, py(y) + 1.0),
                    Vec2::new(92.0, 28.0),
                );
                let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
                if button(ui, send, "Отправить", false, &cur, 12.0) || enter {
                    self.net_chat_send();
                }
                y += 42.0;
                let close_btn =
                    Rect::from_min_size(Pos2::new(inner.left(), py(y)), Vec2::new(w, 36.0));
                if button(ui, close_btn, "Закрыть сеанс", true, &cur, 12.0) {
                    self.net_close("закрыт вами");
                }
            } else if hosting {
                // --- ждём соперника: код комнаты и ссылка ---
                text(
                    cp,
                    Pos2::new(inner.left(), py(y)),
                    Align2::LEFT_TOP,
                    "КОД КОМНАТЫ",
                    9.0,
                    alpha(cur.text_dim, 0.75),
                );
                y += 20.0;
                let code_box = Rect::from_min_size(Pos2::new(inner.left(), py(y)), Vec2::new(w, 38.0));
                rr(
                    cp,
                    code_box,
                    8.0,
                    alpha(Color32::WHITE, 0.05),
                    Stroke::new(1.0_f32, alpha(cur.accent, 0.35)),
                );
                text(
                    cp,
                    Pos2::new(code_box.left() + 14.0, code_box.center().y - 1.0),
                    Align2::LEFT_CENTER,
                    &code,
                    22.0,
                    cur.accent,
                );
                let copy = Rect::from_min_size(
                    Pos2::new(code_box.right() - 34.0, code_box.top() + 4.0),
                    Vec2::new(28.0, 30.0),
                );
                let copy_resp = ui.interact(copy, ui.id().with("web_net_copy_code"), Sense::click());
                draw_copy_icon(ui, copy, &cur, copy_resp.hovered());
                if copy_resp.hovered() {
                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                }
                if copy_resp.clicked() {
                    ui.ctx().copy_text(code.clone());
                    self.net_status = i18n::tr("Код скопирован").to_string();
                }
                y += 46.0;

                text(
                    cp,
                    Pos2::new(inner.left(), py(y)),
                    Align2::LEFT_TOP,
                    "ССЫЛКА-ПРИГЛАШЕНИЕ",
                    9.0,
                    alpha(cur.text_dim, 0.75),
                );
                y += 20.0;
                let link_box = Rect::from_min_size(Pos2::new(inner.left(), py(y)), Vec2::new(w, 30.0));
                rr(
                    cp,
                    link_box,
                    8.0,
                    alpha(Color32::WHITE, 0.05),
                    Stroke::new(1.0_f32, alpha(Color32::WHITE, 0.10)),
                );
                text_fit(
                    cp,
                    Pos2::new(link_box.left() + 8.0, link_box.top() + 9.0),
                    &link,
                    w - 50.0,
                    11.0,
                    cur.text,
                );
                let link_copy = Rect::from_min_size(
                    Pos2::new(link_box.right() - 34.0, link_box.top() + 1.0),
                    Vec2::new(28.0, 28.0),
                );
                let lresp = ui.interact(link_copy, ui.id().with("web_net_copy_link"), Sense::click());
                draw_copy_icon(ui, link_copy, &cur, lresp.hovered());
                if lresp.hovered() {
                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                }
                if lresp.clicked() {
                    ui.ctx().copy_text(link.clone());
                    self.net_status = i18n::tr("Ссылка скопирована").to_string();
                }
                y += 38.0;

                y += 7.0;
                if !self.net_status.is_empty() {
                    text_fit(cp, Pos2::new(inner.left(), py(y)), &self.net_status, w, 11.0, cur.accent);
                }
                y += 17.0;

                text(
                    cp,
                    Pos2::new(inner.left(), py(y)),
                    Align2::LEFT_TOP,
                    "ПРИВЕТСТВИЕ",
                    9.0,
                    alpha(cur.text_dim, 0.75),
                );
                y += 20.0;
                let greet_rect = Rect::from_min_size(Pos2::new(inner.left(), py(y)), Vec2::new(w, 60.0));
                rr(
                    cp,
                    greet_rect,
                    8.0,
                    alpha(Color32::WHITE, 0.05),
                    Stroke::new(1.0_f32, alpha(Color32::WHITE, 0.10)),
                );
                let greet = egui::TextEdit::singleline(&mut self.net_greeting)
                    .font(FontId::proportional(12.5))
                    .text_color(cur.text)
                    .frame(false)
                    .hint_text(i18n::tr("короткое сообщение сопернику"));
                ui.put(greet_rect.shrink(6.0), greet);
                y += 62.0;
                let cancel_btn =
                    Rect::from_min_size(Pos2::new(inner.left(), py(y)), Vec2::new(w, 36.0));
                if button(ui, cancel_btn, "Отменить ожидание", true, &cur, 12.0) {
                    if let Some(n) = self.net.as_mut() {
                        n.cancel_hosting();
                    }
                    self.net_status.clear();
                    self.mode = Mode::Hotseat;
                }
                y += 2.0;
                let note = if self.net_offline {
                    i18n::tr("Нет связи с сервером игры (Cloudflare) — онлайн-функции временно недоступны.").to_string()
                } else {
                    i18n::tr("Онлайн-игра работает через сервер Cloudflare.").to_string()
                };
                text_fit(
                    cp,
                    Pos2::new(inner.left(), py(y)),
                    &note,
                    w,
                    10.0,
                    if self.net_offline {
                        alpha(cur.accent, 0.78)
                    } else {
                        alpha(cur.text_dim, 0.55)
                    },
                );
                y += 14.0;
            } else {
                // --- вход: код комнаты или создание новой ---
                text(
                    cp,
                    Pos2::new(inner.left(), py(y)),
                    Align2::LEFT_TOP,
                    "КОД КОМНАТЫ",
                    9.0,
                    alpha(cur.text_dim, 0.75),
                );
                y += 20.0;
                let input_rect = Rect::from_min_size(Pos2::new(inner.left(), py(y)), Vec2::new(w, 34.0));
                rr(
                    cp,
                    input_rect,
                    8.0,
                    alpha(Color32::WHITE, 0.05),
                    Stroke::new(1.0_f32, alpha(Color32::WHITE, 0.10)),
                );
                let field = egui::TextEdit::singleline(&mut self.net_addr_input)
                    .font(FontId::proportional(15.0))
                    .text_color(cur.text)
                    .frame(false)
                    .hint_text(i18n::tr("например, ABC234"));
                ui.put(input_rect.shrink2(Vec2::new(8.0, 0.0)), field);
                y += 34.0 + 8.0;
                let btn_gap = 8.0;
                let btn_w = (w - btn_gap) * 0.5;
                let join_btn = Rect::from_min_size(Pos2::new(inner.left(), py(y) + 1.0), Vec2::new(btn_w, 32.0));
                if button(ui, join_btn, "Войти по коду", true, &cur, 12.0) {
                    self.web_join_room();
                }
                let host_btn = Rect::from_min_size(
                    Pos2::new(inner.left() + btn_w + btn_gap, py(y) + 1.0),
                    Vec2::new(btn_w, 32.0),
                );
                if button(ui, host_btn, "Создать комнату", false, &cur, 12.0) {
                    self.web_host_room();
                }
                y += 34.0;

                y += 7.0;
                if !self.net_status.is_empty() {
                    text_fit(cp, Pos2::new(inner.left(), py(y)), &self.net_status, w, 11.0, cur.accent);
                }
                y += 17.0;

                text(
                    cp,
                    Pos2::new(inner.left(), py(y)),
                    Align2::LEFT_TOP,
                    "ПРИВЕТСТВИЕ",
                    9.0,
                    alpha(cur.text_dim, 0.75),
                );
                y += 20.0;
                let greet_rect = Rect::from_min_size(Pos2::new(inner.left(), py(y)), Vec2::new(w, 60.0));
                rr(
                    cp,
                    greet_rect,
                    8.0,
                    alpha(Color32::WHITE, 0.05),
                    Stroke::new(1.0_f32, alpha(Color32::WHITE, 0.10)),
                );
                let greet = egui::TextEdit::singleline(&mut self.net_greeting)
                    .font(FontId::proportional(12.5))
                    .text_color(cur.text)
                    .frame(false)
                    .hint_text(i18n::tr("короткое сообщение сопернику"));
                ui.put(greet_rect.shrink(6.0), greet);
                y += 62.0;

                text_fit(
                    cp,
                    Pos2::new(inner.left(), py(y)),
                    &i18n::tr("Правила партии задаёт хост — гость получает их при подключении.").to_string(),
                    w,
                    11.0,
                    alpha(cur.text_dim, 0.9),
                );
                y += 17.0;
                text_fit(
                    cp,
                    Pos2::new(inner.left(), py(y)),
                    &i18n::tr("Соперник открывает ту же страницу и вводит код (или сразу ссылку).").to_string(),
                    w,
                    11.0,
                    alpha(cur.text_dim, 0.9),
                );
                y += 17.0;
                y += 2.0;
                let note = if self.net_offline {
                    i18n::tr("Нет связи с сервером игры (Cloudflare) — онлайн-функции временно недоступны.").to_string()
                } else {
                    i18n::tr("Онлайн-игра работает через сервер Cloudflare.").to_string()
                };
                text_fit(
                    cp,
                    Pos2::new(inner.left(), py(y)),
                    &note,
                    w,
                    10.0,
                    if self.net_offline {
                        alpha(cur.accent, 0.78)
                    } else {
                        alpha(cur.text_dim, 0.55)
                    },
                );
                y += 14.0;
            }
        });
    }

    // ------------------------- превращение пешки -------------------------

    /// Выбор фигуры при превращении пешки.
    fn paint_promotion(&mut self, ui: &mut egui::Ui, painter: &egui::Painter, layout: &Layout) {
        if self.game.pending_promotion.is_none() {
            return;
        }
        let pal = Palette::for_phase(self.game.phase);
        let next = Palette::for_phase(self.game.phase.other());
        let cur = blend(pal, next, smooth(self.game.trans));
        painter.rect_filled(layout.full, 0.0, Color32::from_black_alpha(170));

        let card = Rect::from_center_size(layout.board.center(), Vec2::new(440.0, 240.0));
        rr(
            painter,
            card,
            22.0,
            Color32::from_rgb(24, 21, 32),
            Stroke::new(1.0_f32, alpha(Color32::WHITE, 0.12)),
        );

        text(
            painter,
            Pos2::new(card.center().x, card.top() + 28.0),
            Align2::CENTER_CENTER,
            "ПРЕВРАЩЕНИЕ ПЕШКИ",
            19.0,
            Color32::from_rgb(240, 231, 217),
        );
        text(
            painter,
            Pos2::new(card.center().x, card.top() + 52.0),
            Align2::CENTER_CENTER,
            "Пешка на последнем ряду — выберите новую фигуру",
            12.0,
            alpha(cur.text_dim, 0.95),
        );

        let choices = [
            (Kind::Queen, "Ферзь"),
            (Kind::Rook, "Ладья"),
            (Kind::Bishop, "Слон"),
            (Kind::Knight, "Конь"),
        ];
        let bw = 88.0;
        let bh = 112.0;
        let gap = 12.0;
        let total = 4.0 * bw + 3.0 * gap;
        let start = card.center().x - total * 0.5;
        let top = card.top() + 74.0;
        for (i, (kind, label)) in choices.iter().enumerate() {
            let r = Rect::from_min_size(
                Pos2::new(start + i as f32 * (bw + gap), top),
                Vec2::new(bw, bh),
            );
            let resp = ui.interact(r, ui.id().with(("promo", i)), Sense::click());
            let hover = resp.hovered();
            let bg = if hover {
                Color32::from_rgb(56, 47, 72)
            } else {
                Color32::from_rgb(36, 31, 48)
            };
            rr(
                painter,
                r,
                12.0,
                bg,
                Stroke::new(
                    1.0_f32,
                    alpha(
                        if hover { cur.accent } else { Color32::WHITE },
                        if hover { 0.55 } else { 0.08 },
                    ),
                ),
            );
            let icon = Pos2::new(r.center().x, r.top() + 40.0);
            self.paint_piece(painter, icon, 56.0, *kind, false, self.game.turn, &cur, 1.0, false, None, false);
            text(
                painter,
                Pos2::new(r.center().x, r.bottom() - 18.0),
                Align2::CENTER_CENTER,
                *label,
                12.5,
                alpha(cur.text, 0.95),
            );
            if hover {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
            if resp.clicked() {
                let kind = *kind;
                let free = self.game.promotion_free;
                let promo_sq = self.game.pending_promotion;
                self.game.choose_promotion(kind);
                if self.net_active() {
                    if free {
                        // свободное превращение после сумерек — без хода
                        if let Some(sq) = promo_sq {
                            self.net_send(net::OutMsg::PromoFree { sq, kind });
                        }
                    } else if let Some(mv) = self.net_pending_move.take() {
                        self.net_send_move(mv, Some(kind));
                    }
                }
            }
        }
    }

    // ------------------------- журнал партии -------------------------

    /// Окно журнала партии: полный текст лога с прокруткой.
    fn paint_journal(&mut self, ui: &mut egui::Ui, painter: &egui::Painter, layout: &Layout) {
        painter.rect_filled(layout.full, 0.0, Color32::from_black_alpha(170));
        let card = Rect::from_center_size(
            layout.full.center(),
            Vec2::new(
                (layout.full.width() * 0.54).clamp(620.0, 760.0),
                (layout.full.height() * 0.68).clamp(380.0, 640.0),
            ),
        );
        self.journal_rect = card;
        let pal = Palette::for_phase(self.game.phase);
        rr(
            painter,
            card,
            22.0,
            Color32::from_rgb(22, 20, 30),
            Stroke::new(1.0_f32, alpha(pal.accent, 0.35)),
        );
        let pad = 22.0;
        let x = card.left() + pad;

        text(
            painter,
            Pos2::new(x, card.top() + 20.0),
            Align2::LEFT_TOP,
            "ЖУРНАЛ ПАРТИИ",
            20.0,
            pal.text,
        );
        #[cfg(target_arch = "wasm32")]
        let saved =
            i18n::tr("Журнал собран в памяти — можно скопировать или скачать .txt.").to_string();
        #[cfg(not(target_arch = "wasm32"))]
        let saved = if let Some(path) = &self.last_log {
            i18n::trf("Файл: {path}", &[("path", &path.display().to_string())])
        } else {
            "Файл не сохранён — журнал показан из памяти.".to_string()
        };
        text(
            painter,
            Pos2::new(x, card.top() + 48.0),
            Align2::LEFT_TOP,
            saved,9.0,
            alpha(pal.text_dim, 0.8),
        );

        let close = Rect::from_min_size(
            Pos2::new(card.right() - pad - 140.0, card.bottom() - pad - 36.0),
            Vec2::new(140.0, 36.0),
        );
        let copy = Rect::from_min_size(
            Pos2::new(x, card.bottom() - pad - 36.0),
            Vec2::new(160.0, 36.0),
        );
        let copy_path = Rect::from_min_size(
            Pos2::new(copy.right() + 10.0, card.bottom() - pad - 36.0),
            Vec2::new(180.0, 36.0),
        );
        let text_rect = Rect::from_min_max(
            Pos2::new(x, card.top() + 70.0),
            Pos2::new(card.right() - pad, close.top() - 10.0),
        );
        let journal_text = self.journal_text.clone();
        let _ = ui.scope_builder(
            egui::UiBuilder::new().max_rect(text_rect),
            |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("journal_scroll")
                    .auto_shrink([false, false])
                    .scroll_bar_visibility(
                        egui::scroll_area::ScrollBarVisibility::AlwaysVisible,
                    )
                    .max_height(text_rect.height())
                    .show(ui, |ui| {
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(journal_text)
                                    .size(12.0)
                                    .color(Color32::from_rgb(214, 208, 222)),
                            )
                            .selectable(true)
                            .wrap(),
                        );
                    });
            },
        );

        if button(ui, copy, "Копировать", false, &pal,12.0) {
            ui.ctx().copy_text(self.journal_text.clone());
            self.journal_msg = i18n::tr("Журнал скопирован").to_string();
            self.journal_msg_until = self.time + 2.5;
        }
        #[cfg(target_arch = "wasm32")]
        {
            if button(ui, copy_path, "Скачать .txt", false, &pal, 12.0) {
                let text = self.journal_text.clone();
                self.download_log(&text);
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            if button(ui, copy_path, "Копировать путь", false, &pal, 12.0) {
                let has_path = self.last_log.is_some();
                if let Some(path) = &self.last_log {
                    ui.ctx().copy_text(path.display().to_string());
                }
                self.journal_msg = if has_path {
                    i18n::tr("Путь к логу скопирован").to_string()
                } else {
                    i18n::tr("Файл не сохранён").to_string()
                };
                self.journal_msg_until = self.time + 2.5;
            }
        }
        // Подтверждение — между кнопками и «Закрыть», чтобы не искать глазами.
        if !self.journal_msg.is_empty() && self.time < self.journal_msg_until {
            let msg_rect = Rect::from_min_max(
                Pos2::new(copy_path.right() + 14.0, copy_path.top()),
                Pos2::new(close.left() - 12.0, copy_path.bottom()),
            );
            if msg_rect.width() > 40.0 {
                painter.text(
                    msg_rect.center(),
                    Align2::CENTER_CENTER,
                    &self.journal_msg,
                    FontId::proportional(11.5),
                    pal.accent,
                );
            }
        }
        if button(ui, close, "Закрыть", true, &pal,12.0) {
            self.journal = false;
        }
    }

    // ------------------------- результат -------------------------

    /// Окно отчёта о проблеме: форма с предзаполненными полями.
    fn paint_report(&mut self, ui: &mut egui::Ui, painter: &egui::Painter, layout: &Layout) {
        painter.rect_filled(layout.full, 0.0, Color32::from_black_alpha(175));
        // Модальное окно: перехватываем клики по всему экрану. Без этого
        // нажатие на текст диалога попадало в кнопки настроек под ним
        // (например, в переключатель шрифта). Щит регистрируется раньше
        // кнопок диалога, поэтому сами кнопки остаются рабочими.
        ui.interact(layout.full, ui.id().with("report_shield"), Sense::click());
        if let Some(text) = self.report_copy_pending.take() {
            ui.ctx().copy_text(text);
        }
        // Высота по содержимому: шапка, поле проблемы, список логов, почта,
        // согласие, строка статуса и подсказка, кнопки — без пустоты снизу.
        let card = Rect::from_center_size(layout.full.center(), Vec2::new(560.0, 502.0));
        self.report_rect = card;
        let pal = Palette::for_phase(self.game.phase);
        rr(
            painter,
            card,
            24.0,
            Color32::from_rgb(22, 20, 30),
            Stroke::new(1.0_f32, alpha(pal.accent, 0.40)),
        );
        let pad = 26.0;
        let x = card.left() + pad;
        let w = card.width() - pad * 2.0;
        text(
            painter,
            Pos2::new(x, card.top() + 20.0),
            Align2::LEFT_TOP,
            i18n::tr("СООБЩИТЬ О ПРОБЛЕМЕ"),
            19.0,
            pal.text,
        );
        let close = Rect::from_min_size(
            Pos2::new(card.right() - pad - 96.0, card.top() + 16.0),
            Vec2::new(96.0, 28.0),
        );
        if button(ui, close, "Закрыть", false, &pal,12.0) {
            self.report_open = false;
        }
        let mut y = card.top() + 62.0;

        text(
            painter,
            Pos2::new(x, y),
            Align2::LEFT_TOP,
            i18n::tr("Что случилось"),9.0,
            alpha(pal.text_dim, 0.85),
        );
        y += 16.0;
        let msg_rect = Rect::from_min_size(Pos2::new(x, y), Vec2::new(w, 96.0));
        rr(
            painter,
            msg_rect,
            10.0,
            alpha(Color32::WHITE, 0.05),
            Stroke::new(1.0_f32, alpha(pal.text, 0.16)),
        );
        let msg_field = egui::TextEdit::multiline(&mut self.report_text)
            .font(FontId::proportional(12.5))
            .text_color(pal.text)
            .frame(false)
            .hint_text(i18n::tr("опишите, что пошло не так"));
        ui.put(msg_rect.shrink(8.0), msg_field);
        y += 106.0;

        text(
            painter,
            Pos2::new(x, y),
            Align2::LEFT_TOP,
            i18n::tr("Приложить лог"),9.0,
            alpha(pal.text_dim, 0.85),
        );
        y += 16.0;
        // Ровно четыре строки списка: половина пятой смотрелась как обрез.
        let list_h = 100.0;
        let list_rect = Rect::from_min_size(Pos2::new(x, y), Vec2::new(w, list_h));
        rr(
            painter,
            list_rect,
            10.0,
            alpha(Color32::WHITE, 0.04),
            Stroke::new(1.0_f32, alpha(pal.text, 0.12)),
        );
        let row_h = 24.0;
        let rows = self.report_logs.len() + 1;
        let content_h = rows as f32 * row_h;
        let max_off = (content_h - list_h + 8.0).max(0.0);
        if let Some(m) = ui.input(|i| i.pointer.latest_pos()) {
            if list_rect.contains(m) && max_off > 0.5 {
                let wheel = ui.input(|i| i.raw_scroll_delta.y);
                self.report_scroll = (self.report_scroll - wheel * 0.5).clamp(0.0, max_off);
            }
        }
        self.report_scroll = self.report_scroll.clamp(0.0, max_off);
        let clip = painter.with_clip_rect(list_rect.shrink(4.0));
        let mut pick: Option<Option<usize>> = None;
        for idx in 0..rows {
            let ry = list_rect.top() + 4.0 - self.report_scroll + idx as f32 * row_h;
            let row = Rect::from_min_size(
                Pos2::new(list_rect.left() + 4.0, ry),
                Vec2::new(list_rect.width() - 8.0, row_h - 2.0),
            );
            if row.bottom() < list_rect.top() || row.top() > list_rect.bottom() {
                continue;
            }
            let selected = if idx == 0 {
                self.report_log.is_none()
            } else {
                self.report_log == Some(idx - 1)
            };
            let resp = ui.interact(row, ui.id().with(("report_log_row", idx)), Sense::click());
            if selected {
                clip.rect_filled(row, 6.0, alpha(pal.accent, 0.14));
            } else if resp.hovered() {
                clip.rect_filled(row, 6.0, alpha(pal.accent, 0.07));
            }
            let label = if idx == 0 {
                i18n::tr("без лога").to_string()
            } else {
                self.report_logs[idx - 1].1.clone()
            };
            clip.text(
                Pos2::new(row.left() + 8.0, row.center().y),
                Align2::LEFT_CENTER,
                label,
                FontId::proportional(11.0),
                alpha(pal.text, if selected { 0.98 } else { 0.9 }),
            );
            if resp.clicked() {
                pick = Some(if idx == 0 { None } else { Some(idx - 1) });
            }
        }
        if let Some(p) = pick {
            self.report_log = p;
        }
        y += list_h + 8.0;

        // Галка «показывать демо-партии» — как в окне логов: квадратик и
        // подпись вместе образуют одну кликабельную зону.
        let demo_check = Rect::from_min_size(Pos2::new(x, y), Vec2::new(18.0, 18.0));
        let demo_label = i18n::tr("показывать демо-партии");
        let demo_galley = painter.layout_no_wrap(
            demo_label.to_string(),
            FontId::proportional(11.0),
            Color32::WHITE,
        );
        let demo_hit = Rect::from_min_max(
            Pos2::new(demo_check.left() - 2.0, demo_check.top() - 6.0),
            Pos2::new(
                demo_check.right() + 10.0 + demo_galley.size().x + 8.0,
                demo_check.bottom() + 6.0,
            ),
        );
        let demo_resp = ui.interact(demo_hit, ui.id().with("report_demo_check"), Sense::click());
        painter.rect_stroke(
            demo_check,
            4.0,
            Stroke::new(1.2_f32, alpha(pal.text_dim, 0.75)),
            egui::StrokeKind::Inside,
        );
        if self.logs_demo {
            painter.rect_filled(demo_check.shrink(4.0), 2.0, pal.accent);
        }
        if demo_resp.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        painter.galley(
            Pos2::new(
                demo_check.right() + 10.0,
                demo_check.center().y - demo_galley.size().y * 0.5,
            ),
            demo_galley,
            alpha(pal.text, 0.92),
        );
        if demo_resp.clicked() {
            self.logs_demo = !self.logs_demo;
            self.report_logs = replay::list_logs(self.logs_demo);
            self.report_log = None;
            self.report_scroll = 0.0;
        }
        y += 28.0;

        text(
            painter,
            Pos2::new(x, y),
            Align2::LEFT_TOP,
            i18n::tr("Ваша почта для ответа (необязательно)"),9.0,
            alpha(pal.text_dim, 0.85),
        );
        y += 16.0;
        let mail_rect = Rect::from_min_size(Pos2::new(x, y), Vec2::new(w * 0.5, 28.0));
        rr(
            painter,
            mail_rect,
            8.0,
            alpha(Color32::WHITE, 0.05),
            Stroke::new(1.0_f32, alpha(pal.text, 0.16)),
        );
        let mail_field = egui::TextEdit::singleline(&mut self.report_email)
            .font(FontId::proportional(12.5))
            .text_color(pal.text)
            .frame(false)
            .hint_text("you@example.com");
        ui.put(mail_rect.shrink2(Vec2::new(8.0, 4.0)), mail_field);
        y += 42.0;

        let check = Rect::from_min_size(Pos2::new(x, y), Vec2::new(18.0, 18.0));
        // Кликабельна вся строка согласия: по тексту попасть проще, чем по квадратику.
        let consent_label = i18n::tr("Согласен отправить версию, правила и выбранный лог в Google-форму");
        let consent_w = painter
            .layout_no_wrap(
                consent_label.to_string(),
                FontId::proportional(11.0),
                pal.text,
            )
            .size()
            .x;
        let consent_row = Rect::from_min_size(
            Pos2::new(x, y - 4.0),
            Vec2::new(consent_w + 36.0, 28.0),
        );
        let check_hit = ui.interact(
            consent_row,
            ui.id().with("report_consent"),
            Sense::click(),
        );
        painter.rect_stroke(
            check,
            4.0,
            Stroke::new(1.2_f32, alpha(pal.text_dim, 0.75)),
            egui::StrokeKind::Inside,
        );
        if self.report_consent {
            painter.rect_filled(check.shrink(4.0), 2.0, pal.accent);
        }
        if check_hit.clicked() {
            self.report_consent = !self.report_consent;
        }
        text(
            painter,
            Pos2::new(check.right() + 10.0, check.center().y),
            Align2::LEFT_CENTER,
            consent_label,11.0,
            alpha(pal.text, 0.92),
        );
        y += 30.0;

        if !self.report_status.is_empty() {
            text_fit(
                painter,
                Pos2::new(x, y),
                &self.report_status,
                w,11.0,
                pal.accent,
            );
        }

        let btn_y = card.bottom() - 48.0;
        let gap = 8.0;
        let bw = (w - gap) / 2.0;
        let send = Rect::from_min_size(Pos2::new(x, btn_y), Vec2::new(bw, 36.0));
        let copy = Rect::from_min_size(Pos2::new(x + bw + gap, btn_y), Vec2::new(bw, 36.0));
        let can_send = !self.report_sending;
        let send_label = if self.report_sending {
            i18n::tr("Отправляю…")
        } else {
            i18n::tr("Отправить")
        };
        // «Отправить» — главная кнопка: всегда акцентная.
        if button(ui, send, send_label, true, &pal,12.0) && can_send {
            if !self.report_consent {
                self.report_status = i18n::tr("Отметьте согласие перед отправкой").to_string();
            } else {
                self.report_submit();
            }
        }
        // Подсказка на самой кнопке: после нажатия она на пару секунд
        // показывает «Скопировано», чтобы не смотреть в строку статуса.
        let copied = self.time < self.report_copied_until;
        let copy_label = if copied {
            i18n::tr("Скопировано")
        } else {
            i18n::tr("Скопировать отчёт")
        };
        if button(ui, copy, copy_label, copied, &pal,12.0) {
            let body = self.report_body();
            ui.ctx().copy_text(body);
            self.report_copied_until = self.time + 2.0;
            self.report_status = i18n::tr("Отчёт скопирован в буфер").to_string();
        }
    }

    /// Окно «Логи партий»: список файлов из `logs` и `logs/demo`.
    fn paint_logs(&mut self, ui: &mut egui::Ui, painter: &egui::Painter, layout: &Layout) {
        painter.rect_filled(layout.full, 0.0, Color32::from_black_alpha(170));
        // Модальный щит: без него клики проходили сквозь окно в настройки под ним.
        ui.interact(layout.full, ui.id().with("logs_shield"), Sense::click());
        // Высота подобрана под 10 строк списка: остальное прокручивается.
        let card = Rect::from_center_size(layout.full.center(), Vec2::new(560.0, 430.0));
        self.logs_rect = card;
        let pal = Palette::for_phase(self.game.phase);
        rr(
            painter,
            card,
            24.0,
            Color32::from_rgb(22, 20, 30),
            Stroke::new(1.0_f32, alpha(pal.accent, 0.40)),
        );
        let pad = 26.0;
        text(
            painter,
            Pos2::new(card.left() + pad, card.top() + 20.0),
            Align2::LEFT_TOP,
            "ЛОГИ ПАРТИЙ",
            19.0,
            pal.text,
        );
        text_fit(
            painter,
            Pos2::new(card.left() + pad, card.top() + 48.0),
            "Выберите партию — откроется просмотр с доской и ходами.",
            card.width() - pad * 2.0 - 100.0,11.0,
            alpha(pal.text_dim, 0.95),
        );
        // Диагностика списка: где игра ищет логи и сколько нашла.
        let logs_hint = format!(
            "{} · {}",
            crate::logging::logs_dir().display(),
            i18n::trf(
                "файлов: {n}",
                &[("n", &self.logs_list.len().to_string())],
            )
        );
        text_fit(
            painter,
            Pos2::new(card.left() + pad, card.top() + 64.0),
            &logs_hint,
            card.width() - pad * 2.0 - 100.0,11.0,
            alpha(pal.text_dim, 0.8),
        );
        // Закрытие — компактной кнопкой в правом верхнем углу.
        let close = Rect::from_min_size(
            Pos2::new(card.right() - pad - 88.0, card.top() + 18.0),
            Vec2::new(88.0, 28.0),
        );
        if button(ui, close, "Закрыть", false, &pal,12.0) {
            self.logs_window = false;
        }
        // Отступ от строки с путём до списка: иначе они слипаются.
        let list_top = card.top() + 96.0;
        let list_bottom = card.bottom() - 60.0;
        let track = Rect::from_min_max(
            Pos2::new(card.left() + pad, list_top),
            Pos2::new(card.right() - pad - 8.0, list_bottom),
        );
        // Плотнее строки: список читается как таблица, а не как абзацы.
        let row_h = 26.0;
        let content_h = self.logs_list.len() as f32 * row_h;
        let max_off = (content_h - track.height()).max(0.0);
        if let Some(m) = ui.input(|i| i.pointer.latest_pos()) {
            if track.contains(m) && max_off > 0.5 {
                let wheel = ui.input(|i| i.raw_scroll_delta.y);
                self.logs_scroll = (self.logs_scroll - wheel * 0.5).clamp(0.0, max_off);
            }
        }
        if let Some(f) = self.audit_scroll {
            self.logs_scroll = max_off * f;
        }
        self.logs_scroll = self.logs_scroll.clamp(0.0, max_off);
        let clip = painter.with_clip_rect(track);
        if self.logs_list.is_empty() {
            clip.text(
                track.center(),
                Align2::CENTER_CENTER,
                i18n::tr("Логов пока нет"),
                FontId::proportional(13.0),
                alpha(pal.text_dim, 0.9),
            );
        }
        let mut open: Option<PathBuf> = None;
        for (i, (path, caption)) in self.logs_list.iter().enumerate() {
            let y = list_top - self.logs_scroll + i as f32 * row_h;
            let row = Rect::from_min_size(
                Pos2::new(track.left(), y),
                Vec2::new(track.width(), row_h - 4.0),
            );
            if row.bottom() < list_top || row.top() > list_bottom {
                continue;
            }
            let resp = ui.interact(row, ui.id().with(("log_row", i)), Sense::click());
            if resp.hovered() {
                clip.rect_filled(row, 8.0, alpha(pal.accent, 0.10));
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
            // Строки выровнены по левой колонке окна (как заголовок и путь).
            clip.text(
                Pos2::new(row.left(), row.center().y),
                Align2::LEFT_CENTER,
                caption,
                FontId::proportional(11.5),
                alpha(pal.text, 0.95),
            );
            if resp.clicked() {
                open = Some(path.clone());
            }
        }
        if max_off > 0.5 {
            let bar = Rect::from_min_max(
                Pos2::new(card.right() - pad - 4.0, list_top),
                Pos2::new(card.right() - pad, list_bottom),
            );
            painter.rect_filled(bar, 3.0, alpha(Color32::WHITE, 0.08));
            let thumb_h =
                (track.height() / content_h * bar.height()).clamp(28.0, bar.height());
            let thumb_y =
                bar.top() + self.logs_scroll / max_off * (bar.height() - thumb_h).max(0.0);
            painter.rect_filled(
                Rect::from_min_size(
                    Pos2::new(bar.left(), thumb_y),
                    Vec2::new(bar.width(), thumb_h),
                ),
                3.0,
                alpha(pal.accent, 0.55),
            );
        }
        // Галка «показывать демо-партии» слева от кнопки закрытия.
        let check = Rect::from_min_size(
            Pos2::new(card.left() + pad, card.bottom() - 42.0),
            Vec2::new(18.0, 18.0),
        );
        // Галка и подпись — одна кликабельная зона: попасть по тексту так же
        // естественно, как по квадратику. Раньше работал только квадратик.
        let demo_label = i18n::tr("показывать демо-партии");
        let demo_galley = painter.layout_no_wrap(
            demo_label.to_string(),
            FontId::proportional(11.0),
            Color32::WHITE,
        );
        let demo_hit = Rect::from_min_max(
            Pos2::new(check.left() - 2.0, check.top() - 6.0),
            Pos2::new(
                check.right() + 10.0 + demo_galley.size().x + 8.0,
                check.bottom() + 6.0,
            ),
        );
        let check_hit = ui.interact(demo_hit, ui.id().with("logs_demo_check"), Sense::click());
        painter.rect_stroke(
            check,
            4.0,
            Stroke::new(1.2_f32, alpha(pal.text_dim, 0.75)),
            egui::StrokeKind::Inside,
        );
        if self.logs_demo {
            painter.rect_filled(check.shrink(4.0), 2.0, pal.accent);
        }
        if check_hit.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        painter.galley(
            Pos2::new(check.right() + 10.0, check.center().y - demo_galley.size().y * 0.5),
            demo_galley,
            alpha(pal.text, 0.92),
        );
        if check_hit.clicked() {
            self.logs_demo = !self.logs_demo;
            self.logs_list = replay::list_logs(self.logs_demo);
            self.logs_scroll = 0.0;
        }
        // Сообщение об ошибке — под списком, над галочкой демо-логов.
        if !self.logs_msg.is_empty() {
            text_fit(
                painter,
                Pos2::new(card.left() + pad, card.bottom() - 78.0),
                &self.logs_msg,
                card.width() - pad * 2.0,11.0,
                pal.danger,
            );
        }
        if let Some(p) = open {
            self.open_log_file(p);
        }
    }

    /// Окно подсказок: как ходит выбранная фигура, с анимированным примером.
    fn paint_guide(&mut self, ui: &mut egui::Ui, painter: &egui::Painter, layout: &Layout) {
        painter.rect_filled(layout.full, 0.0, Color32::from_black_alpha(180));
        // Модальное окно гида: клики под ним не должны доходить до настроек.
        ui.interact(layout.full, ui.id().with("guide_shield"), Sense::click());
        let card = Rect::from_center_size(
            layout.full.center(),
            Vec2::new(860.0, if self.guide_rules { 540.0 } else { 570.0 }),
        );
        self.guide_rect = card;
        let pal = Palette::for_phase(if self.guide_checkers {
            Phase::Checkers
        } else {
            Phase::Chess
        });
        rr(
            painter,
            card,
            26.0,
            Color32::from_rgb(22, 20, 30),
            Stroke::new(1.0_f32, alpha(pal.accent, 0.40)),
        );
        let pad = 30.0;
        let left_x = card.left() + pad;

        // Одна строка разделов: правила, сумерки, шахматы, шашки, гид.
        let row_y = card.top() + 24.0;
        let close = Rect::from_min_size(
            Pos2::new(card.right() - pad - 82.0, row_y),
            Vec2::new(82.0, 28.0),
        );
        let gap = 8.0;
        let widths = [146.0, 156.0, 166.0, 146.0];
        let mut cx = left_x;
        let rules_chip = Rect::from_min_size(Pos2::new(cx, row_y), Vec2::new(widths[0], 28.0));
        cx += widths[0] + gap;
        let twilight_chip = Rect::from_min_size(Pos2::new(cx, row_y), Vec2::new(widths[1], 28.0));
        cx += widths[1] + gap;
        let chess_chip = Rect::from_min_size(Pos2::new(cx, row_y), Vec2::new(widths[2], 28.0));
        cx += widths[2] + gap;
        let check_chip = Rect::from_min_size(Pos2::new(cx, row_y), Vec2::new(widths[3], 28.0));

        if chip(ui, rules_chip, "ПРАВИЛА", self.guide_section == 0, &pal) {
            self.guide_section = 0;
            self.guide_rules = false;
        }
        if chip(ui, twilight_chip, "СУМЕРКИ", self.guide_section == 1, &pal) {
            // Сумерки — это и правила природы, и их демонстрации.
            self.guide_section = 1;
            self.guide_rules = false;
            self.guide_page = 0;
            self.rule_t = 0.0;
            self.rule_playing = false;
            self.guide_demo = None;
        }
        if chip(ui, chess_chip, "ШАХМАТЫ", self.guide_section == 2, &pal) {
            self.guide_section = 2;
            self.guide_rules = false;
            self.guide_checkers = false;
            self.guide_kind = Kind::Pawn;
            self.guide_damka = false;
            self.guide_demo = None;
        }
        if chip(ui, check_chip, "ШАШКИ", self.guide_section == 3, &pal) {
            // Шашки — правила шашек и их демонстрации (взятие, коронация).
            self.guide_section = 3;
            self.guide_rules = false;
            self.guide_page = 0;
            self.rule_t = 0.0;
            self.rule_playing = false;
            self.guide_demo = None;
        }
        if button(ui, close, "Закрыть", false, &pal,12.0) {
            self.guide = false;
        }
        if self.guide_section == 0 {
            self.paint_guide_text(ui, painter, card, &pal);
            return;
        }
        if self.guide_section != 2 {
            // Сумерки и шашки показывают страницы демонстраций своего раздела.
            self.paint_guide_rules(ui, painter, card, &pal);
            return;
        }


        let tab_gap = 8.0;
        if self.guide_checkers {
            // Король — правило сумерек, поэтому в разделе «Шашки» его нет.
            let options: Vec<(&str, Kind, bool)> = if self.guide_section == 1 {
                vec![("Пешка-король", Kind::King, false)]
            } else {
                vec![("Пешки", Kind::Pawn, false), ("Дамка", Kind::Pawn, true)]
            };
            let tab_w =
                (card.width() - pad * 2.0 - tab_gap * (options.len() as f32 - 1.0))
                    / options.len() as f32;
            for (i, (label, kind, damka)) in options.iter().enumerate() {
                let r = Rect::from_min_size(
                    Pos2::new(left_x + i as f32 * (tab_w + tab_gap), card.top() + 72.0),
                    Vec2::new(tab_w, 28.0),
                );
                let selected = self.guide_kind == *kind && self.guide_damka == *damka;
                if chip(ui, r, label, selected, &pal) {
                    self.guide_kind = *kind;
                    self.guide_damka = *damka;
                    self.guide_demo = None;
                }
            }
        } else {
            let kinds = [
                Kind::Pawn,
                Kind::Knight,
                Kind::Bishop,
                Kind::Rook,
                Kind::Queen,
                Kind::King,
            ];
            let tab_w = (card.width() - pad * 2.0 - tab_gap * 5.0) / 6.0;
            for (i, kind) in kinds.iter().enumerate() {
                let r = Rect::from_min_size(
                    Pos2::new(left_x + i as f32 * (tab_w + tab_gap), card.top() + 72.0),
                    Vec2::new(tab_w, 28.0),
                );
                if chip(
                    ui,
                    r,
                    piece_title_ru(*kind),
                    self.guide_kind == *kind,
                    &pal,
                ) {
                    self.guide_kind = *kind;
                    self.guide_damka = false;
                    self.guide_demo = None;
                }
            }
        }

        // Демонстрация — крупно, на половину ширины окна: так видно фигуру.
        let board_size = (card.width() * 0.5 - 46.0).min(card.height() - 180.0);
        let board = Rect::from_min_size(
            Pos2::new(left_x, card.top() + 150.0),
            Vec2::splat(board_size),
        );
        text(
            painter,
            Pos2::new(left_x, card.top() + 124.0),
            Align2::LEFT_TOP,
            if self.guide_checkers {
                "ФИГУРА В ШАШКАХ"
            } else {
                "ФИГУРА В ШАХМАТАХ"
            },11.0,
            alpha(pal.text_dim, 0.85),
        );
        self.paint_guide_board(painter, board, &pal);

        // Справа: сначала сама фигура, под ней — текст.
        let right_x = board.right() + 26.0;
        let right_w = card.right() - pad - right_x;
        self.paint_piece(
            painter,
            Pos2::new(right_x + right_w * 0.5, card.top() + 196.0),
            150.0,
            self.guide_kind,
            self.guide_damka,
            Side::White,
            &pal,
            1.0,
            self.guide_checkers,
            None,
        false,
            );
        let (move_text, capture_text) = if self.guide_checkers {
            guide_checkers_text(self.guide_kind, self.guide_damka)
        } else {
            guide_text(self.guide_kind, false)
        };
        let mut y = card.top() + 286.0;
        text(
            painter,
            Pos2::new(right_x, y),
            Align2::LEFT_TOP,
            if self.guide_checkers {
                if self.guide_damka {
                    "Дамка"
                } else if self.guide_kind == Kind::King {
                    "Пешка-король"
                } else {
                    "Пешки"
                }
            } else {
                piece_title_ru(self.guide_kind)
            },
            24.0,
            pal.text,
        );
        y += 34.0;
        text(
            painter,
            Pos2::new(right_x, y),
            Align2::LEFT_TOP,
            "КАК ХОДИТ",
            9.0,
            pal.accent,
        );
        y += 18.0;
        let h = wrapped_text(painter, Pos2::new(right_x, y), right_w, &i18n::tr_owned(move_text.to_string()),11.0, pal.text);
        y += h + 16.0;
        text(
            painter,
            Pos2::new(right_x, y),
            Align2::LEFT_TOP,
            "КАК БЬЁТ",
            9.0,
            pal.accent,
        );
        y += 18.0;
        let cap_h = wrapped_text(painter, Pos2::new(right_x, y), right_w, &i18n::tr_owned(capture_text.to_string()),11.0, pal.text);

        // Кнопки демонстрации — в правой колонке, под текстом.
        let btn_y = y + cap_h + 20.0;
        let bw = (right_w - 10.0) * 0.5;
        let demo_move = Rect::from_min_size(Pos2::new(right_x, btn_y), Vec2::new(bw, 36.0));
        let demo_capture = Rect::from_min_size(
            Pos2::new(right_x + bw + 10.0, btn_y),
            Vec2::new(bw, 36.0),
        );
        if button(
            ui,
            demo_move,
            "Демо хода",
            self.guide_demo.map(|d| d.victim.is_none()) == Some(true),
            &pal,12.0,
        ) {
            let (start, dests) = guide_squares(
                self.guide_kind,
                self.guide_checkers,
                self.guide_damka,
            );
            if let Some(dest) = dests.first() {
                self.guide_demo = Some(GuideDemo {
                    from: start,
                    to: *dest,
                    victim: None,
                    t: 0.0,
                });
            }
        }
        if button(
            ui,
            demo_capture,
            "Демо взятия",
            self.guide_demo.map(|d| d.victim.is_some()) == Some(true),
            &pal,12.0,
        ) {
            let (from, victim, to) =
                guide_capture(self.guide_kind, self.guide_checkers, self.guide_damka);
            self.guide_demo = Some(GuideDemo {
                from,
                to,
                victim: Some(victim),
                t: 0.0,
            });
        }
    }

    /// Раздел «Правила» в гиде: тот же текст, что в окне правил, с прокруткой.
    fn paint_guide_text(
        &mut self,
        ui: &mut egui::Ui,
        painter: &egui::Painter,
        card: Rect,
        _pal: &Palette,
    ) {
        let pad = 30.0;
        // Отступ сверху как между абзацами карточки, чтобы заголовок
        // не прилипал к строке разделов.
        let text_rect = Rect::from_min_max(
            Pos2::new(card.left() + pad, card.top() + 92.0),
            Pos2::new(card.right() - pad, card.bottom() - pad),
        );
        let job = rules_job(text_rect.width(), &self.game);
        let _ = painter;
        let _ = ui.scope_builder(egui::UiBuilder::new().max_rect(text_rect), |ui| {
            egui::ScrollArea::vertical()
                .id_salt("guide_rules_scroll")
                .auto_shrink([false, false])
                .max_height(text_rect.height())
                .show(ui, |ui| {
                    ui.add(egui::Label::new(job).selectable(true).wrap());
                });
        });
    }

    /// Гид: страницы правил с примером на маленькой доске.
    /// Индекс страницы демонстраций для текущего раздела гида.
    fn rule_page_index(&self) -> usize {
        let pages: Vec<usize> = RULE_DEMOS
            .iter()
            .enumerate()
            .filter(|(_, p)| p.section as usize == self.guide_section)
            .map(|(i, _)| i)
            .collect();
        if pages.is_empty() {
            return 0;
        }
        pages[self.guide_page.min(pages.len() - 1)]
    }

    /// Сколько демонстраций в текущем разделе.
    fn rule_page_count(&self) -> usize {
        RULE_DEMOS
            .iter()
            .filter(|p| p.section as usize == self.guide_section)
            .count()
            .max(1)
    }

    fn paint_guide_rules(
        &mut self,
        ui: &mut egui::Ui,
        painter: &egui::Painter,
        card: Rect,
        pal: &Palette,
    ) {
        let pad = 30.0;
        let left_x = card.left() + pad;
        let page = &RULE_DEMOS[self.rule_page_index()];
        let variants = page.variants;
        let v_idx = if variants.is_empty() {
            0
        } else {
            self.rule_variant.min(variants.len() - 1)
        };
        let variant = variants.get(v_idx);
        let scene = match variant {
            Some(v) => RuleScene {
                pieces: v.pieces,
                sources: v.sources,
                targets: v.targets,
                victims: v.victims,
                forced: v.forced,
                blocked: v.blocked,
                promote: v.promote,
                allow_dots: v.allow_dots,
                deny_dots: v.deny_dots,
                action: v.action,
            },
            None => RuleScene {
                pieces: page.pieces,
                sources: page.sources,
                targets: page.targets,
                victims: page.victims,
                forced: page.forced,
                blocked: &[],
                promote: page.promote,
                allow_dots: page.allow_dots,
                deny_dots: page.deny_dots,
                action: page.action,
            },
        };
        // Демо-зона — половина ширины окна, как в разборе фигур.
        let board_size = (card.width() * 0.5 - 46.0).min(card.height() - 150.0);
        let board = Rect::from_min_size(
            Pos2::new(left_x, card.top() + 124.0),
            Vec2::splat(board_size),
        );
        text(
            painter,
            Pos2::new(left_x, card.top() + 104.0),
            Align2::LEFT_TOP,
            "ДЕМОНСТРАЦИЯ",11.0,
            alpha(pal.text_dim, 0.85),
        );
        // На обратном проходе цикла время убывает: формы возвращаются
        // от шашек к шахматам.
        let draw_t = if matches!(scene.action, RuleAction::Flip) && self.rule_t > 1.0 {
            2.0 - self.rule_t
        } else {
            self.rule_t.min(1.0)
        };
        self.paint_rule_board(painter, board, pal, scene, draw_t);
        let right_x = board.right() + 26.0;
        let right_w = card.right() - pad - right_x;
        text(
            painter,
            Pos2::new(right_x, card.top() + 124.0),
            Align2::LEFT_TOP,
            i18n::tr(page.title),
            23.0,
            pal.text,
        );
        let last = self.rule_page_count() - 1;
        text(
            painter,
            Pos2::new(card.right() - pad, card.top() + 132.0),
            Align2::RIGHT_TOP,
            format!("{} / {}", self.guide_page.min(last) + 1, self.rule_page_count()),11.0,
            alpha(pal.text_dim, 0.9),
        );
        let text_h = wrapped_text(
            painter,
            Pos2::new(right_x, card.top() + 166.0),
            right_w,
            i18n::tr(page.text),11.0,
            pal.text,
        );
        let mut y = card.top() + 166.0 + text_h + 10.0;
        if let Some(v) = variant {
            let cap_h = wrapped_text(
                painter,
                Pos2::new(right_x, y),
                right_w,
                i18n::tr(v.text),11.0,
                alpha(pal.accent, 0.95),
            );
            y += cap_h + 12.0;
        }
        if variants.len() > 1 {
            let cw = (right_w - 12.0) / 3.0;
            for (i, v) in variants.iter().enumerate() {
                let r = Rect::from_min_size(
                    Pos2::new(right_x + i as f32 * (cw + 6.0), y),
                    Vec2::new(cw, 28.0),
                );
                if chip(ui, r, i18n::tr(v.label), i == v_idx, pal) {
                    self.rule_variant = i;
                    self.rule_t = 0.0;
                    self.rule_playing = false;
                }
            }
            y += 36.0;
        }
        if !matches!(scene.action, RuleAction::None) {
            let play = Rect::from_min_size(Pos2::new(right_x, y), Vec2::new(right_w, 36.0));
            if button(ui, play, "Показать", self.rule_playing, pal,12.0) {
                self.rule_t = 0.0;
                self.rule_playing = true;
            }
        }
        let bw = (right_w - 10.0) * 0.5;
        let nav_y = card.bottom() - 52.0;
        let prev = Rect::from_min_size(Pos2::new(right_x, nav_y), Vec2::new(bw, 36.0));
        let next = Rect::from_min_size(
            Pos2::new(right_x + bw + 10.0, nav_y),
            Vec2::new(bw, 36.0),
        );
        if button(ui, prev, "◀ Назад", false, pal,12.0) && self.guide_page > 0 {
            self.guide_page -= 1;
            self.rule_variant = 0;
            self.rule_t = 0.0;
            self.rule_playing = false;
        }
        if button(ui, next, "Вперёд ▶", false, pal,12.0) && self.guide_page < last {
            self.guide_page += 1;
            self.rule_variant = 0;
            self.rule_t = 0.0;
            self.rule_playing = false;
        }
    }

    /// Маленькая доска для страницы правил: позиция, обводка источника,
    /// точки целей и кружки сбитых фигур.
    fn paint_rule_board(
        &self,
        painter: &egui::Painter,
        rect: Rect,
        pal: &Palette,
        scene: RuleScene,
        t: f32,
    ) {
        let cell = rect.width() / 8.0;
        // Как на игровой доске: первый ряд внизу, восьмой вверху.
        let sq_rect = |sq: Square| {
            Rect::from_min_size(
                Pos2::new(
                    rect.left() + sq.0 as f32 * cell,
                    rect.bottom() - (sq.1 as f32 + 1.0) * cell,
                ),
                Vec2::splat(cell),
            )
        };
        for y in 0..8 {
            for x in 0..8 {
                // Как на игровой доске: y считается снизу, a1 — тёмная.
                let light = (x + y) % 2 == 1;
                let fill = if light {
                    Color32::from_rgb(205, 195, 214)
                } else {
                    Color32::from_rgb(84, 100, 142)
                };
                painter.rect_filled(sq_rect((x, y)), 0.0, fill);
            }
        }
        // Точки-примеры «Ловушек»: зелёная — камень встать может, красный
        // крестик — нельзя (стена фигур без щели). Координаты (i,j) — точки
        // пересечений 1..7, как в самой игре.
        for &(i, j) in scene.allow_dots {
            let c = Pos2::new(
                rect.left() + i as f32 * cell,
                rect.bottom() - j as f32 * cell,
            );
            painter.circle_filled(c, cell * 0.10, alpha(pal.accent, 0.80));
            painter.circle_stroke(
                c,
                cell * 0.19,
                Stroke::new(1.0_f32, alpha(pal.accent, 0.35)),
            );
        }
        for &(i, j) in scene.deny_dots {
            let c = Pos2::new(
                rect.left() + i as f32 * cell,
                rect.bottom() - j as f32 * cell,
            );
            let col = alpha(Color32::from_rgb(226, 96, 96), 0.9);
            let d = cell * 0.13;
            painter.line_segment(
                [Pos2::new(c.x - d, c.y - d), Pos2::new(c.x + d, c.y + d)],
                Stroke::new(2.0_f32, col),
            );
            painter.line_segment(
                [Pos2::new(c.x + d, c.y - d), Pos2::new(c.x - d, c.y + d)],
                Stroke::new(2.0_f32, col),
            );
        }
        // Перечёркнутые поля: сюда ход запрещён (занято приземление).
        // Рисуем раньше фигур, чтобы крестик не закрывал стоящую фигуру.
        for sq in scene.blocked {
            let r = sq_rect(*sq).shrink(cell * 0.14);
            let col = alpha(Color32::from_rgb(226, 96, 96), 0.85);
            painter.line_segment([r.left_top(), r.right_bottom()], Stroke::new(2.0_f32, col));
            painter.line_segment([r.right_top(), r.left_bottom()], Stroke::new(2.0_f32, col));
        }
        for sq in scene.sources {
            painter.rect_stroke(
                sq_rect(*sq).shrink(1.0),
                3.0,
                Stroke::new(2.0_f32, alpha(pal.accent, 0.9)),
                egui::StrokeKind::Inside,
            );
        }
        for sq in scene.targets {
            let c = sq_rect(*sq).center();
            painter.circle_filled(c, cell * 0.10, alpha(pal.accent, 0.80));
            painter.circle_stroke(
                c,
                cell * 0.19,
                Stroke::new(1.0_f32, alpha(pal.accent, 0.35)),
            );
        }
        let ease = |x: f32| {
            let x = x.clamp(0.0, 1.0);
            x * x * (3.0 - 2.0 * x)
        };
        // Куда едет фигура и кто уже сбит — для одиночного хода и для серии.
        let mut mover_pos: Option<Pos2> = None;
        let mut mover_start: Option<Square> = None;
        let mut gone: Vec<Square> = Vec::new();
        let mut fading: Option<(Square, f32)> = None;
        match scene.action {
            RuleAction::Move(from, to, victim) => {
                mover_start = Some(from);
                if t > 0.0 {
                    let a = sq_rect(from).center();
                    let b = sq_rect(to).center();
                    let e = ease(t);
                    mover_pos = Some(Pos2::new(a.x + (b.x - a.x) * e, a.y + (b.y - a.y) * e));
                    if let Some(v) = victim {
                        if t >= 1.0 {
                            gone.push(v);
                        } else {
                            fading = Some((v, 1.0 - t));
                        }
                    }
                }
            }
            RuleAction::Chain(steps) if !steps.is_empty() => {
                mover_start = Some(steps[0].from);
                if t > 0.0 {
                    let n = steps.len();
                    let k = ((t * n as f32) as usize).min(n - 1);
                    let local = (t * n as f32 - k as f32).clamp(0.0, 1.0);
                    for s in steps.iter().take(k) {
                        gone.push(s.victim);
                    }
                    let a = sq_rect(steps[k].from).center();
                    let b = sq_rect(steps[k].to).center();
                    let e = ease(local);
                    mover_pos = Some(Pos2::new(a.x + (b.x - a.x) * e, a.y + (b.y - a.y) * e));
                    if t >= 1.0 {
                        gone.push(steps[k].victim);
                    } else {
                        fading = Some((steps[k].victim, 1.0 - local));
                    }
                }
            }
            _ => {}
        }

        for sq in scene.victims {
            if gone.contains(sq) {
                continue;
            }
            let fade = match fading {
                Some((v, a)) if v == *sq => a,
                _ => 1.0,
            };
            if fade <= 0.02 {
                continue;
            }
            let c = sq_rect(*sq).center();
            painter.circle_stroke(
                c,
                cell * 0.32,
                Stroke::new(1.6_f32, alpha(Color32::from_rgb(226, 96, 96), 0.85 * fade)),
            );
        }
        for (sq, side, kind, damka, checkers_form) in scene.pieces {
            if gone.contains(sq) {
                continue;
            }
            // Фигура, которая едет в демо, рисуется отдельно.
            if mover_pos.is_some() && mover_start == Some(*sq) {
                continue;
            }
            // Смена природы: формы перетекают на середине демонстрации.
            let form = if matches!(scene.action, RuleAction::Flip) {
                if t > 0.5 {
                    !*checkers_form
                } else {
                    *checkers_form
                }
            } else {
                *checkers_form
            };
            self.paint_piece(
                painter,
                sq_rect(*sq).center(),
                cell * 1.02,
                *kind,
                *damka,
                *side,
                pal,
                1.0,
                form,
                None,
            false,
            );
        }
        if let (Some(start_sq), Some(pos)) = (mover_start, mover_pos) {
            if let Some((_, side, kind, damka, checkers_form)) =
                scene.pieces.iter().find(|p| p.0 == start_sq)
            {
                // Дошла до последнего ряда — стала дамкой.
                let damka_now = *damka || (scene.promote && t >= 1.0);
                self.paint_piece(
                    painter,
                    pos,
                    cell * 1.02,
                    *kind,
                    damka_now,
                    *side,
                    pal,
                    1.0,
                    *checkers_form,
                    None,
                false,
            );
            }
        }
        // Красная пульсация: кто обязан бить серию (как в самой игре).
        let pulse = 0.5 + 0.5 * (self.time * 4.5).sin();
        for sq in scene.forced {
            let c = if let (Some(s), Some(pos)) = (mover_start, mover_pos) {
                if s == *sq {
                    pos
                } else {
                    sq_rect(*sq).center()
                }
            } else {
                sq_rect(*sq).center()
            };
            painter.circle_stroke(
                c,
                cell * 0.44,
                Stroke::new(2.6_f32, alpha(Color32::from_rgb(236, 72, 72), 0.35 + 0.45 * pulse)),
            );
        }
    }

    /// Демонстрационная доска в окне подсказок: стартовая клетка, доступные
    /// ходы и фигура на своём месте — без участия настоящей партии.
    fn paint_guide_board(&self, painter: &egui::Painter, rect: Rect, pal: &Palette) {
        let cell = rect.width() / 8.0;
        let checkers = self.guide_checkers;
        let (start, dests) = guide_squares(self.guide_kind, checkers, self.guide_damka);
        // Координаты фигур — как в партии: первый ряд снизу, восьмой сверху.
        let sq_rect = |(x, y): Square| {
            Rect::from_min_size(
                Pos2::new(
                    rect.left() + x as f32 * cell,
                    rect.bottom() - (y as f32 + 1.0) * cell,
                ),
                Vec2::splat(cell),
            )
        };
        for y in 0..8 {
            for x in 0..8 {
                let light = (x + y) % 2 == 1;
                let fill = if light {
                    Color32::from_rgb(205, 195, 214)
                } else {
                    Color32::from_rgb(84, 100, 142)
                };
                painter.rect_filled(sq_rect((x, y)), 0.0, fill);
            }
        }
        painter.rect_stroke(
            sq_rect(start).shrink(1.0),
            3.0,
            Stroke::new(2.0_f32, alpha(pal.accent, 0.9)),
            egui::StrokeKind::Inside,
        );
        for dest in &dests {
            let c = sq_rect(*dest).center();
            painter.circle_filled(c, cell * 0.10, alpha(pal.accent, 0.80));
            painter.circle_stroke(
                c,
                cell * 0.19,
                Stroke::new(1.0_f32, alpha(pal.accent, 0.35)),
            );
        }
        let (from, to, t, victim) = match self.guide_demo {
            Some(d) => (d.from, d.to, d.t, d.victim),
            None => (
                start,
                dests.first().copied().unwrap_or(start),
                0.0,
                None,
            ),
        };
        let from_c = sq_rect(from).center();
        let to_c = sq_rect(to).center();
        if t > 0.0 {
            painter.line_segment(
                [from_c, to_c],
                Stroke::new(2.0_f32, alpha(pal.accent, 0.35)),
            );
        }
        if let Some(v) = victim {
            let fade = (1.0 - t).clamp(0.0, 1.0);
            self.paint_piece(
                painter,
                sq_rect(v).center(),
                cell * 0.82,
                Kind::Pawn,
                false,
                Side::Black,
                pal,
                fade,
                checkers,
                None,
            false,
            );
        }
        let c = lerp_pos(from_c, to_c, t);
        self.paint_piece(
            painter,
            c,
            cell * 0.86,
            self.guide_kind,
            self.guide_damka,
            Side::White,
            pal,
            1.0,
            checkers,
            None,
        false,
            );
    }

    /// Панель в просмотре: тот же сайдбар, но вместо ходов партии —
    /// кликабельный список с навигацией по полуходам.
    fn paint_panel_review(&mut self, ui: &mut egui::Ui, painter: &egui::Painter, layout: &Layout) {
        let g = &self.game;
        let pal = Palette::for_phase(g.phase);
        let cur = pal;
        let rect = layout.panel;
        let p = rect.shrink(22.0);
        let x = p.left();
        let w = p.width();
        let mut y = p.top();

        text(
            painter,
            Pos2::new(p.right(), p.top()),
            Align2::RIGHT_TOP,
            version_label(),11.0,
            alpha(cur.text_dim, 0.55),
        );
        text_fit(
            painter,
            Pos2::new(x, y),
            &self.review_result,
            w - 60.0,
            15.0,
            cur.accent,
        );
        y += 24.0;
        if !self.review_reason.is_empty() {
            text_fit(
                painter,
                Pos2::new(x, y),
                &self.review_reason,
                w - 60.0,11.0,
                alpha(cur.text_dim, 0.95),
            );
            y += 20.0;
        }
        let total = self.review_max();
        let full_move = (self.review_ply + 1) / 2;
        let total_full = (total + 1) / 2;
        text(
            painter,
            Pos2::new(x, y),
            Align2::LEFT_TOP,
            i18n::trf(
                "Ход {full} из {full_total} · полуход {ply} из {ply_total}",
                &[
                    ("full", &full_move.to_string()),
                    ("full_total", &total_full.to_string()),
                    ("ply", &self.review_ply.to_string()),
                    ("ply_total", &total.to_string()),
                ],
            ),11.0,
            alpha(cur.text_dim, 0.85),
        );
        y += 16.0;
        if !self.review_stats.is_empty() {
            text_fit(
                painter,
                Pos2::new(x, y),
                &self.review_stats,
                w,11.0,
                alpha(cur.accent, 0.85),
            );
            y += 14.0;
        }
        if !self.review_side_stats.is_empty() {
            text_fit(
                painter,
                Pos2::new(x, y),
                &self.review_side_stats,
                w,11.0,
                alpha(cur.text_dim, 0.95),
            );
            y += 14.0;
        }
        y += 4.0;
        divider(painter, x, y, w, cur.text_dim);
        y += 10.0;
        text(
            painter,
            Pos2::new(x, y),
            Align2::LEFT_TOP,
            "ХОДЫ",9.0,
            alpha(cur.text_dim, 0.85),
        );
        y += 18.0;

        // Кнопки — внизу панели, как у обычной партии.
        // Те же 36 px, что у остальных кнопок сайдера.
        // 28 px — как кнопки сайдбара и настройки (было 36).
        let second_y = p.bottom() - 28.0;
        let first_y = second_y - 28.0 - 8.0;
        let gap = 8.0;
        let half = (w - gap) * 0.5;
        let back_btn = Rect::from_min_size(Pos2::new(x, first_y), Vec2::new(half, 28.0));
        let fwd_btn = Rect::from_min_size(Pos2::new(x + half + gap, first_y), Vec2::new(half, 28.0));
        let start_btn = Rect::from_min_size(Pos2::new(x, second_y), Vec2::new(half, 28.0));
        let close_btn = Rect::from_min_size(Pos2::new(x + half + gap, second_y), Vec2::new(half, 28.0));

        let list_rect = Rect::from_min_max(
            Pos2::new(x, y),
            Pos2::new(p.right(), first_y - 10.0),
        );
        let labels = self.review_lines.clone();
        let current = self.review_ply;
        let mut clicked = None;
        let _ = ui.scope_builder(egui::UiBuilder::new().max_rect(list_rect), |ui| {
            egui::ScrollArea::vertical()
                .id_salt("review_scroll")
                .auto_shrink([false, false])
                .max_height(list_rect.height())
                .show(ui, |ui| {
                    ui.set_width(w);
                    for (i, label) in labels.iter().enumerate() {
                        let selected = i == current;
                        let switched = self
                            .review_switch
                            .get(i)
                            .copied()
                            .unwrap_or(false);
                        let font = FontId::proportional(11.0);
                        let mut job = egui::text::LayoutJob::default();
                        let text = if selected {
                            format!("▶ {label}")
                        } else {
                            label.clone()
                        };
                        job.append(
                            &text,
                            0.0,
                            egui::TextFormat {
                                font_id: font.clone(),
                                color: if selected || switched {
                                    cur.accent
                                } else {
                                    alpha(cur.text, 0.92)
                                },
                                ..Default::default()
                            },
                        );
                        if let Some(side) = self.review_sides.get(i).copied().flatten() {
                            let side_name = side_word(side);
                            let side_color = if side == Side::White {
                                Color32::from_rgb(238, 234, 224)
                            } else {
                                Color32::from_rgb(156, 160, 170)
                            };
                            job.append(
                                " · ",
                                0.0,
                                egui::TextFormat {
                                    font_id: font.clone(),
                                    color: alpha(cur.text_dim, 0.8),
                                    ..Default::default()
                                },
                            );
                            job.append(
                                &side_name,
                                0.0,
                                egui::TextFormat {
                                    font_id: font.clone(),
                                    color: side_color,
                                    ..Default::default()
                                },
                            );
                        }
                        if let Some(ph) = self.review_phases.get(i).copied().flatten() {
                            let ph_pal = Palette::for_phase(ph);
                            job.append(
                                " · ",
                                0.0,
                                egui::TextFormat {
                                    font_id: font.clone(),
                                    color: alpha(cur.text_dim, 0.8),
                                    ..Default::default()
                                },
                            );
                            let word = if ph == Phase::Checkers {
                                i18n::tr("шашки")
                            } else {
                                i18n::tr("шахматы")
                            };
                            let word = if switched {
                                word.to_uppercase()
                            } else {
                                word.to_string()
                            };
                            job.append(
                                &word,
                                0.0,
                                egui::TextFormat {
                                    font_id: font.clone(),
                                    color: ph_pal.accent,
                                    ..Default::default()
                                },
                            );
                        }
                        let resp = ui.add(
                            egui::Button::new(job)
                                .frame(false)
                                .fill(if selected {
                                    alpha(cur.accent, 0.10)
                                } else {
                                    Color32::TRANSPARENT
                                }),
                        );
                        if resp.clicked() {
                            clicked = Some(i);
                        }
                    }
                });
        });
        if let Some(i) = clicked {
            self.set_review_ply(i);
        }
        if button(ui, back_btn, "◀ Назад", false, &cur,12.0) && self.review_ply > 0 {
            self.set_review_ply(self.review_ply - 1);
        }
        if button(ui, fwd_btn, "Вперёд ▶", false, &cur,12.0) && self.review_ply < total {
            self.set_review_ply(self.review_ply + 1);
        }
        if button(ui, start_btn, "К началу", false, &cur,12.0) {
            self.set_review_ply(0);
        }
        if button(ui, close_btn, "Закрыть", true, &cur,12.0) {
            self.exit_review();
        }
    }

    /// Стартует партию и сумерки перед покадровой съёмкой.
    fn begin_frames_capture(&mut self) {
        if self.frames_dir.is_some() && self.frames == 5 {
            self.start_game();
            self.game.trans = 0.0001;
        }
    }

    /// Покадровая съёмка сумерек: пишет кадры в папку `--frames`.
    fn handle_frames(&mut self, ctx: &egui::Context) {
        let Some(dir) = self.frames_dir.clone() else {
            return;
        };
        self.begin_frames_capture();
        self.frames += 1;
        if self.frames % 2 == 0 && !self.frames_busy {
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
            self.frames_busy = true;
        }
        let image = ctx.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        if let Some(img) = image {
            self.frames_busy = false;
            let _ = std::fs::create_dir_all(&dir);
            let path = dir.join(format!("f{:04}.png", self.frames_saved));
            let mut bytes = Vec::with_capacity(img.pixels.len() * 4);
            for p in &img.pixels {
                bytes.push(p.r());
                bytes.push(p.g());
                bytes.push(p.b());
                bytes.push(p.a());
            }
            let _ = image::save_buffer(
                &path,
                &bytes,
                img.size[0] as u32,
                img.size[1] as u32,
                image::ColorType::Rgba8,
            );
            self.frames_saved += 1;
            if self.frames_saved >= self.frames_want || self.frames > 900 {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }

    /// Снимок для `--screenshot`: сохраняет кадр в PNG и закрывает окно.
    /// Сохраняет найденные проблемы раскладки: наложения и невлезший текст.
    fn dump_audit(&self, tag: &str) {
        let Ok(dir) = std::env::var("SHATMAT_AUDIT_DIR") else {
            return;
        };
        let msgs = audit_dump();
        let _ = std::fs::create_dir_all(&dir);
        let path = std::path::Path::new(&dir).join(format!("audit-{tag}.txt"));
        let body = if msgs.is_empty() {
            String::new()
        } else {
            msgs.join("\n") + "\n"
        };
        let _ = std::fs::write(path, body);
    }

    fn handle_shot(&mut self, ctx: &egui::Context) {
        let Some(shot) = &mut self.shot else {
            return;
        };
        if shot.saved {
            return;
        }
        self.frames += 1;

        if self.frames == 100 {
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
            shot.requested = true;
        }
        if self.frames == 170 {
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
        }
        if self.frames > 500 {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }

        let image = ctx.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        if let Some(img) = image {
            if let Some(dir) = shot.path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let mut bytes = Vec::with_capacity(img.pixels.len() * 4);
            for p in &img.pixels {
                bytes.push(p.r());
                bytes.push(p.g());
                bytes.push(p.b());
                bytes.push(p.a());
            }
            match image::save_buffer(
                &shot.path,
                &bytes,
                img.size[0] as u32,
                img.size[1] as u32,
                image::ColorType::Rgba8,
            ) {
                Ok(()) => {}
                Err(_) => {
                    // без консоли ошибку писать некуда — просто закрываемся
                }
            }
            shot.saved = true;
            let tag = self
                .shot
                .as_ref()
                .and_then(|s| s.path.file_stem().map(|x| x.to_string_lossy().into_owned()))
                .unwrap_or_else(|| "shot".into());
            self.dump_audit(&tag);
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}

impl eframe::App for App {
    /// Кадр приложения: здесь сходятся время, ввод и отрисовка.
    ///
    /// Порядок важен и повторяется каждый кадр:
    /// 1. подгонка окна под экран на первых кадрах;
    /// 2. продвижение времени и замер частоты кадров (один раз в лог);
    /// 3. `music::tick` — перезапуск трека, если он закончился;
    /// 4. ветки экранов: просмотр, подсказки, обычная партия. Каждая ветка
    ///    сама обрабатывает ввод, рисует и делает `return`, поэтому ниже
    ///    код доходит только в «игровом» состоянии.
    ///
    /// В просмотре и подсказках `request_repaint` вызывается всегда: там
    /// идут анимации, и ждать ввода бессмысленно.
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Тёмная шапка окна — в цвет шахматного фона. Один раз, когда окно
        // уже создано (до этого FindWindowW его не найдёт).
        #[cfg(windows)]
        {
            static CAPTION_DONE: std::sync::atomic::AtomicBool =
                std::sync::atomic::AtomicBool::new(false);
            if !CAPTION_DONE.load(std::sync::atomic::Ordering::Relaxed) && style_window_caption() {
                CAPTION_DONE.store(true, std::sync::atomic::Ordering::Relaxed);
            }
        }
        audit_begin_frame();
        audit_set_paused(
            self.settings
                || self.guide
                || self.review
                || self.logs_window
                || self.journal
                || self.report_open
                || self.net_window,
        );
        // Настройки пишутся в `settings.cfg`, только когда что-то поменялось:
        // в скриншот-режиме и демо — не пишутся вовсе.
        if self.logging_allowed {
            self.save_settings_if_changed();
        }
        // Код правил в маяке: обновляем только когда он меняется — соседи
        // видят актуальные правила ещё до подключения.
        if self.net_enabled {
            if let Some(net) = self.net.as_ref() {
                let code = rulecode::encode(&rulecode::Rules::from_game(&self.game));
                if code != self.beacon_code {
                    self.beacon_code = code.clone();
                    net.set_beacon_rules(&code);
                }
            }
        }
        // Первые кадры: если окно выше/шире экрана (ноутбук 1366x768),
        // уменьшаем его, иначе низ модальных окон уезжает за край.
        if self.fit_tries < 12 {
            self.fit_tries += 1;
            if let Some(monitor) = ctx.input(|i| i.viewport().monitor_size) {
                let max_w = (monitor.x - 60.0).max(900.0);
                let max_h = (monitor.y - 110.0).max(620.0);
                let cur = ctx.screen_rect().size();
                if cur.x > max_w || cur.y > max_h {
                    ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::Vec2::new(
                        cur.x.min(max_w),
                        cur.y.min(max_h),
                    )));
                }
                self.fit_tries = 12;
            }
        }
        let dt = ctx.input(|i| i.stable_dt).min(0.1);
        if self.demo_scroll_bottom && self.settings {
            self.settings_scroll = self.settings_content_h;
        }
        self.time += dt;
        if !self.perf_logged {
            self.perf_frames += 1;
            let elapsed = self.perf_start.elapsed().as_secs_f32();
            if self.perf_frames >= 180 && elapsed > 0.5 {
                logging::startup(&i18n::trf(
            "скорость: {fps} кадров в секунду",
            &[("fps", &format!("{:.0}", self.perf_frames as f32 / elapsed))],
        ));
                self.perf_logged = true;
            }
        }
        music::tick();
        if self.review {
            self.game.move_anim = (self.game.move_anim
                + dt / self.game.move_anim_secs.max(0.03))
            .min(1.0);
            // Клавиши (стрелки, Home/End, Esc) обрабатываются здесь же:
            // до общего handle_keys управление в просмотре не доходило.
            self.handle_keys(ctx);
            ctx.request_repaint();
            let layout = Layout::new(ctx);
            // Колесо над доской листает партию, как ленту.
            let (wheel, ptr) = ctx.input(|i| (i.raw_scroll_delta.y, i.pointer.latest_pos()));
            if wheel.abs() > 0.5 && ptr.map(|p| layout.board.contains(p)).unwrap_or(false) {
                let max = self.review_max();
                if wheel > 0.0 && self.review_ply > 0 {
                    self.set_review_ply(self.review_ply - 1);
                } else if wheel < 0.0 && self.review_ply < max {
                    self.set_review_ply(self.review_ply + 1);
                }
            }
            self.draw(ctx, &layout);
            self.handle_shot(ctx);
        self.handle_frames(ctx);
            return;
        }
        if let Some(ply) = self.panel_jump.take() {
            if self.game.is_over() || self.final_ply.is_some() {
                self.set_final_ply(ply);
            } else {
                self.start_review();
                self.set_review_ply(ply);
            }
        }
        if self.guide {
            if let Some(demo) = &mut self.guide_demo {
                demo.t = (demo.t + dt / 1.1).min(1.0);
            }
            if self.rule_playing {
                // У смены природы демонстрация двусторонняя: дошла до шашек —
                // возвращается к шахматам, чтобы показывать цикл, а не тупик.
                let flip = RULE_DEMOS
                    .get(self.rule_page_index())
                    .map(|p| matches!(p.action, RuleAction::Flip))
                    .unwrap_or(false);
                self.rule_t += dt / 1.2;
                if flip {
                    if self.rule_t >= 2.0 {
                        self.rule_t = 2.0;
                        self.rule_playing = false;
                    }
                } else if self.rule_t >= 1.0 {
                    self.rule_t = 1.0;
                    self.rule_playing = false;
                }
            }
            if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.guide = false;
            }
            ctx.request_repaint();
            let layout = Layout::new(ctx);
            self.handle_pointer(ctx, &layout);
            self.draw(ctx, &layout);
            self.handle_shot(ctx);
        self.handle_frames(ctx);
            return;
        }
        if self.started && !self.settings && self.final_ply.is_none() {
            self.game.phase_hold = self.mode == Mode::Computer
                && self.game.turn == self.ai_side()
                && !self.game.is_over();
            self.game.tick(dt);
            // Новые заметки-события (истёк ход, возврат хода после смены фаз):
            // показываем плашкой под часами несколько секунд — иначе игрок
            // не понимает, почему ход ушёл сопернику без его действия.
            if self.game.notes.len() > self.note_seen {
                self.note_seen = self.game.notes.len();
                if let Some((_, text)) = self.game.notes.last() {
                    self.note_flash = text.clone();
                    self.note_flash_until = self.time + 5.0;
                }
            }
            // Страховка от зависшей сетевой партии: считаем, сколько соперник
            // молчит. На своём ходу счётчик сбрасывается.
            if self.net_active() && !self.game.is_over() && !self.game.paused {
                if self.net_side == Some(self.game.turn) {
                    self.net_idle = 0.0;
                } else {
                    self.net_idle += dt;
                }
            } else {
                self.net_idle = 0.0;
            }
        // Фанфара в конце партии — один раз.
        if matches!(self.game.status, game::Status::Win { .. }) && !self.win_sound_played {
            self.win_sound_played = true;
            sound::win();
        }
        }
        // сеть: события, отложенные сумерками ходы, ожидание связи
        if self.net_open_requested {
            self.net_open_requested = false;
            if self.net.is_none() {
                self.net = net::Net::new();
            }
            if self.net.is_none() {
                self.net_enabled = false;
                self.mode = Mode::Hotseat;
                self.net_status = i18n::tr("Сеть недоступна").to_string();
            }
        }
        // wasm: автовход в комнату по ссылке ?room=CODE
        #[cfg(target_arch = "wasm32")]
        if let Some(room) = self.net_auto_join.take() {
            let flags = self.net_settings_flags();
            if let Some(net) = self.net.as_mut() {
                net.set_settings(flags);
                net.set_room(&room);
                net.connect(std::net::SocketAddr::from((std::net::Ipv4Addr::UNSPECIFIED, 0)));
                self.net_status = i18n::trf("Подключение к комнате {code}…", &[("code", &room)]);
                self.net_left = false;
                self.mode = Mode::Network;
            }
        }
        self.net_poll();
        #[cfg(target_arch = "wasm32")]
        {
            self.net_offline = net::relay_ok() == Some(false);
        }
        // Сопернику видно, какую фигуру мы взяли в руку (без траектории хода).
        if self.mode == Mode::Network && self.net_active() {
            let cur = self.game.selected;
            if cur != self.net_pick_sent {
                self.net_pick_sent = cur;
                self.net_send(net::OutMsg::Picked(cur));
            }
        }
        // Хост — источник времени в партии: дважды в секунду отдаёт гостю
        // свои таймеры, чтобы у обоих часы и смена природы совпадали.
        if self.mode == Mode::Network && self.net_active() && self.net_is_host {
            self.net_clock_t -= dt;
            if self.net_clock_t <= 0.0 {
                self.net_clock_t = 0.5;
                let phase = if self.game.phase == Phase::Chess { 0u8 } else { 1u8 };
                let ds = |v: f32| (v.max(0.0) * 10.0).round().min(65000.0) as u16;
                self.net_send(net::OutMsg::Clock {
                    phase,
                    phase_left: ds(self.game.phase_left),
                    move_left: ds(self.game.move_left),
                });
            }
        }
        if self.net_wait > 0.0 {
            self.net_wait -= dt;
            // автоматическое восстановление: гость долбится сам,
            // хост сам снова слушает порт — вручную ничего нажимать не надо
            if self.net_resume && self.net_retry > 0.0 {
                self.net_retry -= dt;
                if self.net_retry <= 0.0 {
                    self.net_retry = 4.0;
                    let joiner = !self.net_is_host;
                    let host = self.net_is_host;
                    let addr = self.net_last_addr;
                    if let Some(net) = self.net.as_mut() {
                        if joiner && net.session().is_none() {
                            if let Some(a) = addr {
                                net.connect(a);
                            }
                        } else if host && !net.hosting() && net.session().is_none() {
                            net.host();
                        }
                    }
                    if joiner && addr.is_some() {
                        self.net_status =
                            i18n::tr("Пытаемся восстановить связь…").to_string();
                    }
                }
            }
            if self.net_wait <= 0.0 {
                self.net_resume = false;
                self.net_last_addr = None;
                crate::logging::startup("сеть: соперник не вернулся — сеанс закрыт");
                self.net_status = i18n::tr("Соперник вышел из игры").to_string();
                self.net_close("связь не восстановилась");
                self.game.paused = true;
                self.net_left = true;
                self.finalize_log("прервана (соперник не вернулся)");
            }
        }
        if self.mode == Mode::Network && self.game.trans == 0.0 {
            if let Some((mv, promo)) = self.net_pending_apply.take() {
                let mark = self.sound_mark();
                self.game.apply(mv);
                if let Some(kind) = promo {
                    if self.game.pending_promotion.is_some() {
                        self.game.choose_promotion(kind);
                    }
                }
                self.play_sound_since(mark);
                if let Some(hash) = self.net_pending_hash.take() {
                    self.net_check_hash(hash);
                }
            }
        }
        // правила и приветствие всегда отражают текущее состояние
        if let Some(net) = &self.net {
            net.set_rules(rulecode::Rules::from_game(&self.game));
            net.set_greeting(self.net_greeting.clone());
        }
        // подсветка последнего взятия гаснет через пару секунд
        if self.net_flash_t > 0.0 {
            self.net_flash_t -= dt;
            if self.net_flash_t <= 0.0 {
                self.net_flash = None;
            }
        }
        // чат живёт в памяти 60 секунд
        let now = web_time::Instant::now();
        self.net_chat.retain(|(_, _, at)| {
            now.duration_since(*at).as_secs() < net::CHAT_TTL_SECS
        });
        if self.game.trans > 0.0 {
            if !self.twilight_sounded {
                sound::twilight();
                self.twilight_sounded = true;
            }
        } else {
            self.twilight_sounded = false;
        }
        if !self.settings
            && self.mode == Mode::Computer
            && self.game.turn == self.ai_side()
            && self.game.pending_promotion.is_some()
        {
            self.game.choose_promotion(Kind::Queen);
        }
        if self.game.is_over() {
            self.replay += dt;
        } else {
            self.replay = 0.0;
        }
        self.update_demo(dt, ctx);
        self.update_ai(dt);
        if self.game.is_over() {
            // Соглашения о ничьей к законченной партии не относятся.
            self.net_draw_offer = false;
            self.net_draw_pending = false;
        }
        if self.game.is_over() && !self.log_written {
            self.finalize_log("");
        }
        // После партии — панель итога со списком ходов: одно отображение.
        // Авто-просмотра и экрана «Просмотр» для своей партии больше нет;
        // клик по ходу листает партию прямо в панели (`set_final_ply`).
        // Автосохранение лога: партия не должна теряться при аварийном выходе.
        self.autosave_log();
        if self.lite {
            // 20 кадров в секунду: клики обрабатываются сразу, процессор
            // не занят на 100%, анимация остаётся плавной настолько, насколько
            // позволяет программный рендер.
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        } else {
            ctx.request_repaint();
        }

        let layout = Layout::new(ctx);
        self.handle_keys(ctx);
        // После партии колесо над доской листает ходы прямо в панели итога
        // (как и клик/стрелки/WASD); колесо над списком прокручивает сам список.
        let mut wheel_stepped = false;
        if self.game.is_over()
            && self.started
            && !self.review
            && !self.settings
            && !self.journal
            && !self.logs_window
            && !self.net_window
            && !self.guide
            && !self.report_open
        {
            let (wheel, ptr) = ctx.input(|i| (i.raw_scroll_delta.y, i.pointer.latest_pos()));
            if wheel.abs() > 0.5 && ptr.map(|p| layout.board.contains(p)).unwrap_or(false) {
                let max = if self.final_ply.is_some() {
                    self.final_max()
                } else {
                    self.game.snapshots.len().saturating_sub(1)
                };
                let cur_ply = self.final_ply.unwrap_or(max);
                let next = if wheel > 0.0 {
                    cur_ply.saturating_sub(1)
                } else {
                    (cur_ply + 1).min(max)
                };
                if next != cur_ply {
                    self.set_final_ply(next);
                    wheel_stepped = true;
                }
            }
        }
        if !wheel_stepped {
            self.handle_pointer(ctx, &layout);
        }
        self.draw(ctx, &layout);
        self.handle_shot(ctx);
        self.handle_frames(ctx);
    }
}

impl Drop for App {
    /// При закрытии окна партия сохраняется в лог как прерванная.
    ///
    /// Отдельный `Drop`, а не код в `update`: окно может закрыться без
    /// последнего кадра, и тогда лог потерялся бы.
    fn drop(&mut self) {
        self.finalize_log("прервана (приложение закрыто)");
    }
}

// ---------------------------------------------------------------------------
// Мелкие помощники
// ---------------------------------------------------------------------------

/// Псевдослучайное число 0..1 из аргумента — детерминированный «шум».
///
/// Одна и та же координата всегда даёт одно и то же значение, поэтому
/// мерцание звёзд и частиц не пересчитывается по кадрам, а считается
/// из позиции: при перерисовке картинка не «прыгает».
fn hash(v: f32) -> f32 {
    let x = (v * 12.9898).sin() * 43758.5453;
    x - x.floor()
}

/// Линейная интерполяция точки: `t = 0` — `a`, `t = 1` — `b`.
fn lerp_pos(a: Pos2, b: Pos2, t: f32) -> Pos2 {
    Pos2::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t)
}

/// Значок «задержана миной»: маленький замок в правом верхнем углу фигуры.
/// Задержанная фигура не ходит до смены фаз (шашки → шахматы).
fn draw_held_lock(painter: &egui::Painter, center: Pos2, cell: f32, pal: &Palette) {
    let c = center + Vec2::new(cell * 0.26, -cell * 0.26);
    let w = cell * 0.24;
    let h = cell * 0.18;
    let body = Rect::from_center_size(c, Vec2::new(w, h));
    // Дужка замка: кольцо, нижнюю половину которого закроет корпус.
    painter.circle_stroke(
        c - Vec2::new(0.0, h * 0.38),
        w * 0.30,
        Stroke::new((cell * 0.050).max(1.5), alpha(Color32::from_rgb(12, 16, 26), 0.95)),
    );
    painter.circle_stroke(
        c - Vec2::new(0.0, h * 0.38),
        w * 0.30,
        Stroke::new((cell * 0.028).max(1.0), alpha(pal.accent, 0.95)),
    );
    // Тёмная обводка и корпус-«замок» акцентом.
    painter.rect_filled(body.expand(1.8), 3.5, Color32::from_rgba_unmultiplied(10, 14, 22, 225));
    painter.rect_filled(body, 2.5, alpha(pal.accent, 0.95));
    // Скважина.
    painter.circle_filled(
        c,
        w * 0.14,
        alpha(Color32::from_rgb(14, 20, 28), 0.95),
    );
}

/// Контур заминированной клетки («зона»): тонкая рамка цвета владельца,
/// только контур — без заливки фона. Белый — со слабой тёмной подложкой,
/// чтобы читался на светлой клетке; чёрный — тёмный, как чёрные камни.
/// `a` — прозрачность: контур проявляется, пока камни пары тают (zone_anim).
fn paint_zone_outline(painter: &egui::Painter, rect: Rect, white: bool, a: f32) {
    let a = a.clamp(0.0, 1.0);
    if a <= 0.01 {
        return;
    }
    let radius = rect.width() * 0.085;
    if white {
        painter.rect_stroke(
            rect,
            radius,
            Stroke::new(3.6_f32, alpha(Color32::from_rgb(30, 34, 52), 0.32 * a)),
            egui::StrokeKind::Inside,
        );
        painter.rect_stroke(
            rect.shrink(1.0),
            (radius - 1.0).max(0.0),
            Stroke::new(1.9_f32, alpha(Color32::from_rgb(250, 245, 232), 0.96 * a)),
            egui::StrokeKind::Inside,
        );
    } else {
        painter.rect_stroke(
            rect,
            radius,
            Stroke::new(2.2_f32, alpha(Color32::from_rgb(26, 22, 40), 0.92 * a)),
            egui::StrokeKind::Inside,
        );
    }
}

/// Маленький камень «Ловушек» на пересечении: `a` — прозрачность (медленно
/// тает, когда пара камней превращается в контур зоны).
fn paint_go_stone(painter: &egui::Painter, c: Pos2, side: Side, cell: f32, a: f32) {
    let a = a.clamp(0.0, 1.0);
    if a <= 0.01 {
        return;
    }
    let rr = cell * 0.16;
    painter.circle_filled(
        c + Vec2::new(0.0, rr * 0.35),
        rr * 1.05,
        Color32::from_black_alpha((64.0 * a).round() as u8),
    );
    match side {
        Side::White => {
            painter.circle_filled(c, rr, alpha(Color32::from_rgb(242, 236, 224), a));
            painter.circle_stroke(
                c,
                rr,
                Stroke::new(1.2_f32, alpha(Color32::from_rgb(50, 44, 58), a)),
            );
            painter.circle_filled(
                c + Vec2::new(-rr * 0.30, -rr * 0.30),
                rr * 0.34,
                alpha(Color32::WHITE, 0.55 * a),
            );
        }
        Side::Black => {
            painter.circle_filled(c, rr, alpha(Color32::from_rgb(38, 34, 50), a));
            painter.circle_stroke(
                c,
                rr,
                Stroke::new(1.2_f32, alpha(Color32::from_rgb(206, 198, 212), a)),
            );
            painter.circle_filled(
                c + Vec2::new(-rr * 0.30, -rr * 0.30),
                rr * 0.30,
                alpha(Color32::WHITE, 0.16 * a),
            );
        }
    }
}

/// Пунктирная рамка по периметру прямоугольника — «план» хода компьютера.
///
/// Сейчас не вызывается: штрихи предпросмотра убрали по просьбе — они
/// дублировали заливку, которую клетки получают после хода. Оставлена на
/// случай, если штрихи захочется вернуть.
#[allow(dead_code)]
fn dashed_square(painter: &egui::Painter, rect: Rect, stroke: Stroke, dash: f32, gap: f32) {
    let r = rect.shrink(2.0);
    let pts = [
        r.left_top(),
        r.right_top(),
        r.right_bottom(),
        r.left_bottom(),
        r.left_top(),
    ];
    for seg in pts.windows(2) {
        painter.extend(egui::Shape::dashed_line(seg, stroke, dash, gap));
    }
}

/// Кого снимет мина, если сторона, которая сейчас ходит, поставит камень в
/// точке `v` (для предпросмотра хода компьютера): первая чужая фигура, не
/// король и не недвинутая на старте, оказавшаяся под полной миной.
fn stone_victim(g: &Game, v: usize) -> Option<Square> {
    let me = g.turn;
    let enemy = me.other();
    let new = traps::with_stone(&g.go_stones, me, v);
    for r in 0..8 {
        for f in 0..8 {
            let Some(p) = g.board[r][f] else { continue };
            if p.side != enemy || g.is_fresh(p.side, (f, r)) {
                continue;
            }
            // Кого эта мина именно снимет: в «антидамке» дамка и король не
            // гибнут, а в «задержании» не гибнет никто — красная отметка
            // жертвы не нужна.
            let killed = match g.mine_mode {
                game::MineMode::All => p.kind != Kind::King,
                game::MineMode::AntiDamka => p.kind != Kind::King && !p.is_damka(),
                game::MineMode::Detain => false,
            };
            if !killed {
                continue;
            }
            if !traps::mines_on(&new, me, (f, r)).is_empty() {
                return Some((f, r));
            }
        }
    }
    None
}

// Аудит раскладки для `tools/check_all.py`: ловит наложения кнопок друг на
// друга и текст, который не влез даже минимальным шрифтом. Включается, когда
// задан SHATMAT_AUDIT_DIR, иначе ничего не стоит.
thread_local! {
    static AUDIT: std::cell::RefCell<(Vec<(String, Rect)>, Vec<String>)> =
        std::cell::RefCell::new((Vec::new(), Vec::new()));
}

fn audit_rect(name: &str, r: Rect) {
    AUDIT.with(|a| {
        let mut a = a.borrow_mut();
        let overlaps: Vec<String> = a
            .0
            .iter()
            .filter(|(_, q)| {
                let inter = r.intersect(*q);
                inter.width() > 1.0 && inter.height() > 1.0
            })
            .map(|(n, _)| format!("наложение: «{name}» и «{n}»"))
            .collect();
        a.1.extend(overlaps);
        a.0.push((name.to_string(), r));
    });
}

fn audit_text(s: &str, need_w: f32, max_w: f32) {
    if need_w > max_w + 0.5 {
        AUDIT.with(|a| a.borrow_mut().1.push(format!("текст не влез: «{s}»")));
    }
}

thread_local! {
    static AUDIT_LAST: std::cell::RefCell<Vec<String>> = std::cell::RefCell::new(Vec::new());
    static AUDIT_PAUSED: std::cell::Cell<bool> = std::cell::Cell::new(false);
}

/// Пока открыто модальное окно, под ним рисуется фон: его кнопки наложений
/// не считают, иначе аудит ругается на «наложение» панели под окном.
fn audit_set_paused(p: bool) {
    AUDIT_PAUSED.with(|c| c.set(p));
}

fn audit_on() -> bool {
    std::env::var_os("SHATMAT_AUDIT_DIR").is_some() && !AUDIT_PAUSED.with(|c| c.get())
}

/// Начало кадра: проблемы прошлой рамки откладываются, кнопки чистятся.
fn audit_begin_frame() {
    AUDIT.with(|a| {
        let mut a = a.borrow_mut();
        AUDIT_LAST.with(|l| *l.borrow_mut() = std::mem::take(&mut a.1));
        a.0.clear();
    });
}

fn audit_dump() -> Vec<String> {
    AUDIT_LAST.with(|l| l.borrow().clone())
}

/// Бегущая строка в пределах видимой ширины: длинный текст прокручивается,
/// короткий рисуется на месте. Нужна для названия трека в настройках.
fn marquee_text(
    ui: &mut egui::Ui,
    painter: &egui::Painter,
    pos: Pos2,
    w: f32,
    text: &str,
    size: f32,
    color: Color32,
) {
    let font = FontId::proportional(size);
    let galley = painter.layout_no_wrap(text.to_string(), font.clone(), color);
    if galley.size().x <= w {
        painter.galley(pos, galley, color);
        return;
    }
    let gap = 48.0;
    let span = galley.size().x + gap;
    let now = ui.input(|i| i.time) as f32;
    let off = (now * 32.0) % span;
    let clip = Rect::from_min_size(pos, Vec2::new(w, galley.size().y.max(size + 2.0)));
    let clipped = painter.with_clip_rect(clip);
    for k in 0..2 {
        let g = painter.layout_no_wrap(text.to_string(), font.clone(), color);
        let x = pos.x - off + k as f32 * span;
        if x < pos.x + w && x + g.size().x > pos.x {
            clipped.galley(Pos2::new(x, pos.y), g, color);
        }
    }
    ui.ctx()
        .request_repaint_after(std::time::Duration::from_millis(33));
}

/// Иконка «повтор одного трека»: круговая стрелка и цифра 1 внутри.
///
/// Рисуется вручную: в шрифте нет эмодзи-глифа 🔂, а юникодный «↻» читается
/// как «обновить», а не «повторять этот трек».
fn repeat_one_icon(painter: &egui::Painter, rect: Rect, color: Color32) {
    let c = rect.center();
    let r = rect.width().min(rect.height()) * 0.21;
    let stroke = Stroke::new(1.7_f32, color);
    // Дуга почти полного круга с разрывом справа сверху.
    let start = -0.70_f32;
    let end = std::f32::consts::TAU - 0.95;
    let steps = 34;
    let mut pts = Vec::with_capacity(steps + 1);
    for i in 0..=steps {
        let a = start + (end - start) * i as f32 / steps as f32;
        pts.push(c + Vec2::new(a.cos(), a.sin()) * r);
    }
    painter.add(egui::Shape::line(pts, stroke));
    // Наконечник стрелки на конце дуги (по касательной).
    let p_end = c + Vec2::new(end.cos(), end.sin()) * r;
    let tangent = Vec2::new(-end.sin(), end.cos());
    let normal = Vec2::new(end.cos(), end.sin());
    let arrow = r * 0.62;
    let tip = p_end + tangent * arrow;
    painter.line_segment([p_end, tip], stroke);
    painter.line_segment([tip, tip - tangent * arrow + normal * arrow * 0.55], stroke);
    painter.line_segment([tip, tip - tangent * arrow - normal * arrow * 0.55], stroke);
    // Цифра 1 в центре.
    painter.text(
        c,
        Align2::CENTER_CENTER,
        "1",
        FontId::proportional(r * 1.15),
        color,
    );
}

/// Высота текста при переносе по словам в заданную ширину (без отрисовки).
fn wrapped_height(painter: &egui::Painter, w: f32, text: &str, size: f32) -> f32 {
    painter
        .layout(
            text.to_string(),
            FontId::proportional(size),
            Color32::WHITE,
            w.max(1.0),
        )
        .size()
        .y
}

/// Текст с переносом по ширине; возвращает высоту, чтобы вызывающий код
/// мог сдвинуть следующий блок.
fn wrapped_text(
    painter: &egui::Painter,
    pos: Pos2,
    width: f32,
    s: &str,
    size: f32,
    color: Color32,
) -> f32 {
    let galley = painter.layout(
        i18n::tr_owned(s.to_string()),
        FontId::proportional(size),
        color,
        width,
    );
    let h = galley.size().y;
    painter.galley(pos, galley, color);
    h
}

/// Пояснение с переносом по словам: рисует и сдвигает курсор `y` на высоту
/// строки. Нужно для длинных подсказок в настройках: `text_fit` жал шрифт до
/// 8 px и обрезал конец строки о край колонки.
fn wrapped_note(
    painter: &egui::Painter,
    x: f32,
    y: &mut f32,
    width: f32,
    s: &str,
    color: Color32,
) {
    let h = wrapped_text(painter, Pos2::new(x, *y), width, s, 11.0, color);
    *y += h + 3.0;
}

/// Текст в одну строку с автоподжатием под ширину: длинные переводы
/// уменьшаются, но не выходят за границу.
/// Текст, уменьшающий шрифт, если не влезает в `max_w` (но не мельче 8 px).
fn text_fit(painter: &egui::Painter, pos: Pos2, s: &str, max_w: f32, size: f32, color: Color32) {
    let s = i18n::tr_owned(s.to_string());
    let mut galley = painter.layout_no_wrap(s.clone(), FontId::proportional(size), color);
    if galley.size().x > max_w && max_w > 1.0 {
        let scaled = (size * max_w / galley.size().x).max(8.0);
        galley = painter.layout_no_wrap(s.clone(), FontId::proportional(scaled), color);
        // Брак вёрстки — только когда строка не влезла даже минимальным кеглем:
        // обычное ужатие шрифта это легальный механизм.
        if audit_on()
            && scaled <= 8.01
            && galley.size().x > max_w + 0.5
        {
            audit_text(&s, galley.size().x, max_w);
        }
    }
    painter.galley(pos, galley, color);
}

/// Как `text_fit`, но текст прижат правым краем к `pos.x`.
fn text_fit_right(
    painter: &egui::Painter,
    pos: Pos2,
    s: &str,
    max_w: f32,
    size: f32,
    color: Color32,
) {
    let s = i18n::tr_owned(s.to_string());
    let mut galley = painter.layout_no_wrap(s.clone(), FontId::proportional(size), color);
    if galley.size().x > max_w && max_w > 1.0 {
        let scaled = (size * max_w / galley.size().x).max(8.0);
        galley = painter.layout_no_wrap(s, FontId::proportional(scaled), color);
    }
    let w = galley.size().x;
    painter.galley(pos - Vec2::new(w, 0.0), galley, color);
}

/// Название фигуры в нижнем регистре для фраз («съедена пешка»).
fn piece_ru(kind: Kind) -> &'static str {
    match kind {
        Kind::Pawn => i18n::tr("пешка"),
        Kind::Knight => i18n::tr("конь"),
        Kind::Bishop => i18n::tr("слон"),
        Kind::Rook => i18n::tr("ладья"),
        Kind::Queen => i18n::tr("ферзь"),
        Kind::King => i18n::tr("король"),
    }
}

/// Название фигуры с заглавной — для заголовков окон подсказок.
fn piece_title_ru(kind: Kind) -> &'static str {
    match kind {
        Kind::Pawn => "Пешка",
        Kind::Knight => "Конь",
        Kind::Bishop => "Слон",
        Kind::Rook => "Ладья",
        Kind::Queen => "Ферзь",
        Kind::King => "Король",
    }
}

/// Текст подсказки для шашечной фазы: (как ходит, как бьёт).
///
/// Дамка и король описываются отдельно: у них полёт по диагонали, и общее
/// описание пешки было бы неверным.
fn guide_checkers_text(kind: Kind, damka: bool) -> (&'static str, &'static str) {
    if damka {
        return (
            "Дамка летит по диагонали на любое расстояние, пока путь свободен.",
            "Бьёт через одну вражескую фигуру на любой дистанции, вставая на свободную клетку за ней. Серия взятий продолжается, пока есть цель.",
        );
    }
    if kind == Kind::King {
        return (
            "Пешка-король с кружком: выглядит как шашка, но ходит как дамка — по диагонали на любое расстояние, пока путь свободен. Потеря короля — сразу поражение, следите за ним особенно внимательно.",
            "Бьёт как дамка: сбивает фигуру на диагонали и встаёт за ней на любое свободное поле. Короля соперника берёт наступлением на его клетку — всегда, не только на краю, — или прыжком, если за королём есть свободное поле.",
        );
    }
    (
        "Все пешки в шашках — обычные шашки: по диагонали на одну клетку вперёд и назад. На последнем ряду пешка становится дамкой и остаётся ею в следующих шашечных фазах; при переходе в шахматы пешка-дамка становится ферзём.",
        "Бьёт через соседнюю вражескую шашку на свободную клетку за ней; серия продолжается. Иконки коня, слона, ладьи и ферзя — только шахматные метки, особых прав не дают; их можно скрыть в настройках.",
    )
}

/// Текст подсказки для выбранной природы фигур: (как ходит, как бьёт).
fn guide_text(kind: Kind, checkers: bool) -> (&'static str, &'static str) {
    if checkers {
        return match kind {
            Kind::Pawn => (
                "Обычная шашка ходит по диагонали на одну клетку вперёд и назад. На последнем ряду становится дамкой, которая летит по диагонали на любое расстояние; корона сохраняется и в следующих шашечных фазах.",
                "Бьёт через соседнюю вражескую шашку, вставая на свободную клетку за ней. Серия взятий продолжается, пока есть цель. Обязательный бой можно отключить в настройках.",
            ),
            Kind::King => (
                "Король в шашечной фазе — шашка с короной, которая ходит как дамка: по всей диагонали на любое расстояние. Это его главная опасность и главное преимущество.",
                "Бьёт как дамка — через фигуру на любое свободное поле за ней. Его самого можно взять прыжком или наступлением на его клетку (дамка и король могут так всегда) — это сразу поражение.",
            ),
            _ => (
                "Иконка показывает вид фигуры, но правила шашечные: по диагонали на одну клетку вперёд и назад. Дамка летит по диагонали на любое расстояние.",
                "Бьёт через соседнюю вражескую фигуру, вставая на свободную клетку за ней; серия продолжается. Может стать дамкой, если включено «Дамки: все».",
            ),
        };
    }
    match kind {
        Kind::Pawn => (
            "Идёт на одну клетку вперёд; с начальной позиции — на две, если путь свободен.",
            "Бьёт по диагонали на одну клетку вперёд. Взятия на проходе в этой версии нет. На последнем ряду превращается в ферзя или выбранную фигуру. Пешка, ставшая в шашках дамкой, возвращается в шахматы ферзём — где бы она ни стояла.",
        ),
        Kind::Knight => (
            "Ходит буквой Г: две клетки по одной оси и одна по другой. Перепрыгивает фигуры.",
            "Бьёт прыжком на вражескую фигуру в точке приземления; свои фигуры на пути не мешают.",
        ),
        Kind::Bishop => (
            "Ходит по диагонали на любое расстояние, пока путь свободен.",
            "Бьёт по диагонали: путь до вражеской фигуры должен быть свободен.",
        ),
        Kind::Rook => (
            "Ходит по вертикали и горизонтали на любое расстояние, пока путь свободен.",
            "Бьёт по вертикали или горизонтали: путь до вражеской фигуры должен быть свободен.",
        ),
        Kind::Queen => (
            "Ходит как ладья и слон: по вертикали, горизонтали и диагонали на любое расстояние.",
            "Бьёт по любой из этих линий, если путь до вражеской фигуры свободен.",
        ),
        Kind::King => (
            "Ходит на одну клетку в любом направлении.",
            "Бьёт на одну клетку в любом направлении. Под бой оставлять нельзя: шах и мат.",
        ),
    }
}

/// (откуда, где стоит жертва, куда встаёт атакующий)
fn guide_capture(kind: Kind, checkers: bool, damka: bool) -> (Square, Square, Square) {
    if checkers {
        if damka {
            return ((2, 3), (4, 5), (6, 7));
        }
        return ((2, 3), (3, 4), (4, 5));
    }
    match kind {
        Kind::Knight => ((3, 3), (4, 5), (4, 5)),
        Kind::Rook => ((3, 3), (3, 5), (3, 5)),
        _ => ((3, 3), (4, 4), (4, 4)),
    }
}

/// Клетки для демонстрации: откуда и куда может пойти фигура.
///
/// Повторяет правила ходов, а не берёт их из `Game`: в подсказке показывается
/// идеальная доска без фигур, и строить для неё партию было бы избыточно.
fn guide_squares(kind: Kind, checkers: bool, damka: bool) -> (Square, Vec<Square>) {
    let mut out = Vec::new();
    if checkers {
        let start = (4, 4);
        // Король в шашках — летающая фигура, как дамка.
        if damka || kind == Kind::King {
            for (dx, dy) in [(-1, -1), (1, -1), (-1, 1), (1, 1)] {
                let mut x = start.0 as i32 + dx;
                let mut y = start.1 as i32 + dy;
                while (0..8).contains(&x) && (0..8).contains(&y) {
                    out.push((x as usize, y as usize));
                    x += dx;
                    y += dy;
                }
            }
            return (start, out);
        }
        for (dx, dy) in [(-1, -1), (1, -1), (-1, 1), (1, 1)] {
            let x = start.0 as i32 + dx;
            let y = start.1 as i32 + dy;
            if (0..8).contains(&x) && (0..8).contains(&y) {
                out.push((x as usize, y as usize));
            }
            let x2 = start.0 as i32 + dx * 2;
            let y2 = start.1 as i32 + dy * 2;
            if (0..8).contains(&x2) && (0..8).contains(&y2) {
                out.push((x2 as usize, y2 as usize));
            }
        }
        return (start, out);
    }
    let start = if kind == Kind::Pawn { (4, 1) } else { (4, 4) };
    let mut add = |x: i32, y: i32| {
        if (0..8).contains(&x) && (0..8).contains(&y) {
            out.push((x as usize, y as usize));
        }
    };
    match kind {
        Kind::Pawn => {
            add(4, 2);
            add(4, 3);
            add(3, 2);
            add(5, 2);
        }
        Kind::Knight => {
            for (dx, dy) in [
                (1, 2),
                (2, 1),
                (2, -1),
                (1, -2),
                (-1, -2),
                (-2, -1),
                (-2, 1),
                (-1, 2),
            ] {
                add(start.0 as i32 + dx, start.1 as i32 + dy);
            }
        }
        Kind::King => {
            for dx in -1..=1 {
                for dy in -1..=1 {
                    if dx != 0 || dy != 0 {
                        add(start.0 as i32 + dx, start.1 as i32 + dy);
                    }
                }
            }
        }
        Kind::Bishop | Kind::Rook | Kind::Queen => {
            let dirs: &[(i32, i32)] = match kind {
                Kind::Bishop => &[(-1, -1), (-1, 1), (1, -1), (1, 1)],
                Kind::Rook => &[(-1, 0), (1, 0), (0, -1), (0, 1)],
                _ => &[
                    (-1, -1),
                    (-1, 1),
                    (1, -1),
                    (1, 1),
                    (-1, 0),
                    (1, 0),
                    (0, -1),
                    (0, 1),
                ],
            };
            for (dx, dy) in dirs {
                let mut x = start.0 as i32 + dx;
                let mut y = start.1 as i32 + dy;
                while (0..8).contains(&x) && (0..8).contains(&y) {
                    out.push((x as usize, y as usize));
                    x += dx;
                    y += dy;
                }
            }
        }
    }
    (start, out)
}

/// Партия начинается в шахматной фазе.
/// Начальная партия для стартового экрана: 20 секунд шахмат, 10 шашек.
///
/// Значения отличаются от турнирных: на витрине важно, чтобы смена фаз
/// наступала быстро и посетитель увидел механику, не дожидаясь минуты.
fn initial_game() -> Game {
    let mut game = Game::new(20.0);
    game.checkers_len = 10.0;
    game.phase_left = 20.0;
    game.phase_total = 20.0;
    game.seed_rng(random_seed());
    game
}

/// Переносит правила из прошлой партии в новую: «Новая партия» не сбрасывает
/// настройки — ни чипы, ни длины фаз, ни «ловушки го».
///
/// Список полей должен совпадать со всеми правилами `Game`; новое правило,
/// добавленное в `Game`, добавляйте и сюда (и в тест `carry_rules_keeps_rules`).
fn carry_rules(from: &Game, to: &mut Game) {
    to.hide_switch_hint = from.hide_switch_hint;
    to.chess_len = from.chess_len;
    to.checkers_len = from.checkers_len;
    to.auto_phase = from.auto_phase;
    to.auto_max = from.auto_max;
    to.twilight_by_moves = from.twilight_by_moves;
    to.chess_moves = from.chess_moves;
    to.checkers_moves = from.checkers_moves;
    to.move_time_limit = from.move_time_limit;
    to.move_left = from.move_time_limit;
    to.move_timer = from.move_timer;
    to.promotion_choice = from.promotion_choice;
    to.mandatory_capture = from.mandatory_capture;
    to.crown_non_pawns = from.crown_non_pawns;
    to.damka_pawn_queen = from.damka_pawn_queen;
    to.max_chain = from.max_chain;
    to.king_escape = from.king_escape;
    to.capture_forward_only = from.capture_forward_only;
    to.no_move_loss = from.no_move_loss;
    to.promotion_ends_chain = from.promotion_ends_chain;
    to.go_traps = from.go_traps;
    to.traps_hidden = from.traps_hidden;
    to.starter_ends = from.starter_ends;
    to.mine_mode = from.mine_mode;
}

/// Зерно генератора из системного времени.
///
/// Если часы недоступны, берётся золотое сечение: главное — не ноль,
/// потому что нулевое состояние xorshift вырождается.
fn random_seed() -> u64 {
    web_time::SystemTime::now()
        .duration_since(web_time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0x9E37_79B9_7F4A_7C15)
}

/// Демо-позиции, которые идут по сохранённым настройкам: лобби (`lobby`,
/// `lobby_end`) и экраны настроек. Остальные `--demo …` — фиксированные
/// позиции: после `apply_saved_settings` их переприменяют заново.
fn demo_follows_settings(name: &str) -> bool {
    matches!(
        name,
        "lobby"
            | "lobby_end"
            | "settings"
            | "settings_rules"
            | "settings_times"
            | "settings_auto"
            | "settings_moves"
    )
}

/// Отрезок для анимации последнего хода.
///
/// У серии взятий `last_move` хранит `(начало серии, итоговая клетка)` — для
/// подсветки. А летит шашка по шагам: от предыдущей клетки серии к новой.
/// Берём `from` последней записи `history`, если её `to` совпадает с
/// `last_move.1`; иначе (разбор/листание: `history` — вся партия, а
/// `last_move` из снимка) остаётся `last_move.0`.
fn anim_segment_from(history: &[game::MoveRecord], last_move: (Square, Square)) -> Square {
    let (from, to) = last_move;
    history
        .last()
        .filter(|r| r.to == to && r.from != r.to)
        .map(|r| r.from)
        .unwrap_or(from)
}

/// Демо-позиции для скриншотов и ручной проверки.
fn apply_demo(game: &mut Game, demo: Option<&str>) {
    // Демо-позиции статичны: уже стоящие мины — сразу зоны, без анимации.
    game.zone_anim = 1.0;
    game.zone_anim_cells = 0;
    game.zone_anim_stones = [0, 0];
    match demo {
        Some("checkers") => {
            game.phase = Phase::Checkers;
            game.phase_left = 25.0;
            game.board = [[None; 8]; 8];
            game.board[3][3] = Some(Piece::new(Side::White, Kind::King)); // d4
            game.board[5][2] = Some(Piece::new(Side::Black, Kind::King)); // c6
            game.board[2][5] = Some(Piece::new(Side::White, Kind::Bishop)); // f3
            game.board[6][6] = Some(Piece::new(Side::Black, Kind::Bishop)); // g7
            game.board[1][1] = Some(Piece::new(Side::White, Kind::Pawn)); // b2
            game.board[6][1] = Some(Piece::new(Side::Black, Kind::Pawn)); // b7
            game.turn = Side::White;
            game.log.push("демо: шашечная фаза".into());
        }
        Some("promotion") => {
            game.board = [[None; 8]; 8];
            game.board[0][4] = Some(Piece::new(Side::White, Kind::King)); // e1
            game.board[7][7] = Some(Piece::new(Side::Black, Kind::King)); // h8
            game.board[7][0] = Some(Piece::new(Side::White, Kind::Pawn)); // a8
            game.turn = Side::White;
            game.pending_promotion = Some((0, 7));
            game.log.push("демо: превращение пешки".into());
        }
        Some("icons") => {
            // Предпросмотр иконок шашек: по одной фигуре каждого вида
            // с обеих сторон, режим «Иконки: да».
            game.board = [[None; 8]; 8];
            game.phase = Phase::Checkers;
            game.mandatory_capture = false;
            game.turn = Side::White;
            let row_white = [
                (0usize, Kind::Queen),
                (1, Kind::Rook),
                (2, Kind::Bishop),
                (3, Kind::Knight),
                (4, Kind::King),
            ];
            for (f, k) in row_white {
                game.board[4][f] = Some(Piece::new(Side::White, k));
            }
            let row_black = [
                (3usize, Kind::Queen),
                (4, Kind::Rook),
                (5, Kind::Bishop),
                (6, Kind::Knight),
                (7, Kind::King),
            ];
            for (f, k) in row_black {
                game.board[3][f] = Some(Piece::new(Side::Black, k));
            }
            // Пешка-дамка у обеих сторон: корона на пешке. Конь-дамка:
            // метка фигуры вместе с короной.
            let mut white_pawn_d = Piece::new(Side::White, Kind::Pawn);
            white_pawn_d.crowned = true;
            game.board[4][5] = Some(white_pawn_d); // f5
            let mut white_knight_d = Piece::new(Side::White, Kind::Knight);
            white_knight_d.crowned = true;
            game.board[5][2] = Some(white_knight_d); // c6
            let mut black_pawn_d = Piece::new(Side::Black, Kind::Pawn);
            black_pawn_d.crowned = true;
            game.board[2][2] = Some(black_pawn_d); // c7
            game.log.push("демо: иконки шашек".into());
        }
        Some("settings_times") => {
            game.auto_phase = false;
            game.chess_len = 25.0;
            game.checkers_len = 10.0;
            game.phase_left = 25.0;
            game.phase_total = 25.0;
            game.log.push("демо: шахматы 25 с, шашки 10 с".into());
        }
        Some("settings_auto") => {
            game.auto_phase = true;
            game.auto_max = 60.0;
            game.seed_rng(0x51A7_4C0D_9B2E_7711);
            game.refresh_phase_timer();
            game.log.push("демо: автосмена сумерек".into());
        }
        Some("settings_moves") => {
            game.twilight_by_moves = true;
            game.log.push("демо: смена фаз по ходам".into());
        }
        Some("moves") => {
            game.twilight_by_moves = true;
            game.log.push("демо: по ходам".into());
        }
        Some("force") => {
            game.board = [[None; 8]; 8];
            game.phase = Phase::Checkers;
            game.board[3][2] = Some(game::Piece::new(Side::White, Kind::Pawn)); // c4
            game.board[4][3] = Some(game::Piece::new(Side::Black, Kind::Pawn)); // d5
            game.turn = Side::White;
            game.log.push("демо: обязательное взятие".into());
        }
        Some("mate") => {
            // Мат ладьёй по линии h: ферзевый фланг держат ладья g1 и конь f6,
            // поэтому у короля h8 нет ни одного поля для отхода.
            game.board = [[None; 8]; 8];
            game.phase = Phase::Chess;
            game.board[7][7] = Some(Piece::new(Side::Black, Kind::King)); // h8
            game.board[0][7] = Some(Piece::new(Side::White, Kind::Rook)); // h1
            game.board[0][6] = Some(Piece::new(Side::White, Kind::Rook)); // g1
            game.board[5][5] = Some(Piece::new(Side::White, Kind::Knight)); // f6
            game.board[0][4] = Some(Piece::new(Side::White, Kind::King)); // e1
            game.turn = Side::Black;
            game.status = game::Status::Win {
                side: Side::White,
                reason: "мат".into(),
            };
            game.log.push("демо: мат с окружением".into());
        }
        Some("draw") => {
            // Король против короля: оба сходили пусто — ничья.
            game.board = [[None; 8]; 8];
            game.phase = Phase::Chess;
            game.board[0][0] = Some(Piece::new(Side::White, Kind::King)); // a1
            game.board[7][7] = Some(Piece::new(Side::Black, Kind::King)); // h8
            game.turn = Side::White;
            game.apply(game::Move {
                from: (0, 0),
                to: (0, 1),
                captured: None,
            });
            game.apply(game::Move {
                from: (7, 7),
                to: (7, 6),
                captured: None,
            });
            game.log.push("демо: ничья «король против короля»".into());
        }
        Some("pause") => {
            game.paused = true;
            game.log.push("демо: пауза".into());
        }
        Some("review") => {
            for mv in [
                game::Move {
                    from: (4, 1),
                    to: (4, 3),
                    captured: None,
                },
                game::Move {
                    from: (4, 6),
                    to: (4, 4),
                    captured: None,
                },
                game::Move {
                    from: (6, 0),
                    to: (5, 2),
                    captured: None,
                },
                game::Move {
                    from: (1, 7),
                    to: (2, 5),
                    captured: None,
                },
                game::Move {
                    from: (5, 0),
                    to: (1, 4),
                    captured: None,
                },
                game::Move {
                    from: (0, 6),
                    to: (0, 5),
                    captured: None,
                },
            ] {
                game.apply(mv);
            }
            game.log.push("демо: просмотр партии".into());
        }
        Some("flip_promo") => {
            game.phase = Phase::Checkers;
            game.board = [[None; 8]; 8];
            game.board[0][4] = Some(Piece::new(Side::White, Kind::King)); // e1
            game.board[0][7] = Some(Piece::new(Side::Black, Kind::King)); // a8
            let mut e8 = Piece::new(Side::White, Kind::Pawn);
            e8.crowned = true;
            let mut h8 = Piece::new(Side::White, Kind::Pawn);
            h8.crowned = true;
            game.board[7][4] = Some(e8); // e8
            game.board[7][7] = Some(h8); // h8
            game.turn = Side::White;
            game.trans = 0.9995;
            game.promotion_choice = true;
            game.log.push("демо: две пешки на последнем ряду".into());
        }
        Some("chess_capture") => {
            game.board = [[None; 8]; 8];
            game.board[0][4] = Some(Piece::new(Side::White, Kind::King)); // e1
            game.board[7][7] = Some(Piece::new(Side::Black, Kind::King)); // h8
            game.board[6][5] = Some(Piece::new(Side::White, Kind::Knight)); // f7
            game.turn = Side::White;
            game.apply(Move {
                from: (5, 6),
                to: (7, 7),
                captured: Some((7, 7)),
            });
            game.log.push("демо: взятие короля в шахматах".into());
        }
        Some("win") => {
            game.phase = Phase::Checkers;
            game.board = [[None; 8]; 8];
            let mut damka = Piece::new(Side::White, Kind::Rook);
            damka.crowned = true;
            game.board[3][3] = Some(damka); // d4
            game.board[4][4] = Some(Piece::new(Side::Black, Kind::King)); // e5
            game.turn = Side::White;
            game.apply(Move {
                from: (3, 3),
                to: (5, 5),
                captured: Some((4, 4)),
            });
            game.log.push("демо: победа по королю".into());
        }
        _ => {}
    }
}

/// Полуволна синуса на отрезке 0..1: плавный «колокол» без рывков.
///
/// Используется как огибающая для вспышек и пульсаций: в нуле и в единице
/// равна нулю, в середине — максимум, производная на краях тоже нулевая.
fn bell(t: f32) -> f32 {
    (std::f32::consts::PI * t).sin()
}

/// Яркость цвета по стандарту Rec.709 (0..1).
///
/// Нужна, чтобы выбрать контрастный цвет текста поверх плашки: тёмный
/// на светлом фоне и светлый на тёмном.
fn luminance(c: Color32) -> f32 {
    0.2126 * c.r() as f32 / 255.0 + 0.7152 * c.g() as f32 / 255.0 + 0.0722 * c.b() as f32 / 255.0
}

/// Мягкое радиальное свечение из 14 концентрических кругов.
///
/// Тот же приём, что в `art::glow_dot`, но с большим радиусом: размытия
/// в egui нет, а градиентные круги дают почти такой же вид за копейки.
fn radial(painter: &egui::Painter, center: Pos2, radius: f32, color: Color32, strength: f32) {
    let steps = 14;
    for i in 0..steps {
        let t = i as f32 / steps as f32;
        let r = radius * (1.0 - t * 0.72);
        let a = strength * (1.0 - t) * 0.45;
        painter.circle_filled(center, r, alpha(color, a));
    }
}

/// Заголовок группы настроек: крупнее подзаголовков («ПРЕВРАЩЕНИЕ» и
/// прочие — 9 px), прописными и акцентным цветом. Разрядка не нужна:
/// верхний регистр и кегль 11,5 уже отличают группу от подзаголовка.
fn group_title(painter: &egui::Painter, x: f32, y: f32, text: &str, c: Color32) {
    let s = crate::i18n::tr_owned(text.to_string()).to_uppercase();
    painter.text(
        Pos2::new(x, y),
        Align2::LEFT_TOP,
        s,
        FontId::proportional(11.5),
        alpha(c, 0.9),
    );
}

/// Тонкая горизонтальная линия-разделитель с прозрачностью 14%.
fn divider(painter: &egui::Painter, x: f32, y: f32, w: f32, c: Color32) {
    painter.line_segment(
        [Pos2::new(x, y), Pos2::new(x + w, y)],
        Stroke::new(1.0_f32, alpha(c, 0.14)),
    );
}

/// Слово для стороны: «белые» / «чёрные».
fn side_word(side: Side) -> String {
    match side {
        Side::White => i18n::tr("белые").to_string(),
        Side::Black => i18n::tr("чёрные").to_string(),
    }
}

/// Нормализует введённый код: верхний регистр, O→0, I/L→1, разделители вон.
///
/// None — есть посторонние символы (точка, двоеточие и т.п.): значит,
/// в поле ввели адрес, а не код, и разбирать его как код нельзя.
fn normalize_code(raw: &str) -> Option<String> {
    let mut out = String::new();
    for ch in raw.chars() {
        let up = ch.to_ascii_uppercase();
        let up = match up {
            'O' => '0',
            'I' | 'L' => '1',
            other => other,
        };
        match up {
            '-' | '+' | ' ' | '_' => continue,
            '0'..='9' | 'A'..='Z' => out.push(up),
            _ => return None,
        }
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

/// Убирает дефисы из ID или кода — для сравнения.
/// Убирает дефисы из кода: `XXXX-XXXX` → `XXXXXXXX`.
///
/// Нужна для сравнения с сетевым видом кода, где разделитель — плюс.
fn strip_code(s: &str) -> String {
    s.chars().filter(|c| *c != '-').collect()
}

/// Кнопка: рисует и возвращает true, если по ней кликнули в этом кадре.
fn button(
    ui: &mut egui::Ui,
    rect: Rect,
    label: &str,
    accent: bool,
    pal: &Palette,
    font: f32,
) -> bool {
    button_resp(ui, rect, label, accent, pal, font, "").clicked()
}

/// Светло-серый акцент общих настроек сумерек: подпись на нём почти чёрная.
const LIGHT_ACCENT: Color32 = Color32::from_rgb(214, 214, 214);

/// Кнопка с подсказкой при наведении (как у ссылки в браузере).
fn button_resp(
    ui: &mut egui::Ui,
    rect: Rect,
    label: &str,
    accent: bool,
    pal: &Palette,
    font: f32,
    tip: &str,
) -> egui::Response {
    let id = ui.id().with(("button", label, rect.left() as i32, rect.top() as i32));
    let resp = ui.interact(rect, id, Sense::click());
    let hovered = resp.hovered();
    let (bg, fg, stroke) = if accent {
        (
            if hovered {
                mix(pal.accent, Color32::WHITE, 0.14)
            } else {
                pal.accent
            },
            Color32::from_rgb(22, 18, 26),
            Stroke::NONE,
        )
    } else {
        (
            alpha(Color32::WHITE, if hovered { 0.13 } else { 0.07 }),
            pal.text,
            Stroke::new(1.0_f32, alpha(Color32::WHITE, if hovered { 0.16 } else { 0.13 })),
        )
    };
    rr(ui.painter(), rect, 9.0, bg, stroke);
    // Длинные переводы (немецкий, турецкий) поджимаем, чтобы текст не
    // выходил за кнопку.
    let label = i18n::tr_owned(label.to_string());
    let mut galley = ui
        .painter()
        .layout_no_wrap(label.clone(), FontId::proportional(font), fg);
    let max_w = rect.width() - 14.0;
    if galley.size().x > max_w && max_w > 1.0 {
        let scaled = (font * max_w / galley.size().x).max(8.0);
        galley = ui
            .painter()
            .layout_no_wrap(label, FontId::proportional(scaled), fg);
    }
    ui.painter()
        .galley(rect.center() - galley.size() * 0.5, galley, fg);
    if hovered {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if tip.is_empty() {
        resp
    } else {
        resp.on_hover_text(tip)
    }
}

/// Маленькая векторная шестерёнка для кнопки «Настройки».
fn draw_gear(painter: &egui::Painter, center: Pos2, r: f32, color: Color32) {
    let stroke = Stroke::new(1.4_f32, color);
    painter.circle_stroke(center, r * 0.60, stroke);
    painter.circle_stroke(center, r * 0.23, stroke);
    for i in 0..6 {
        let a = std::f32::consts::TAU * i as f32 / 6.0;
        let dir = Vec2::new(a.cos(), a.sin());
        painter.line_segment(
            [center + dir * r * 0.58, center + dir * r],
            Stroke::new(2.0_f32, color),
        );
    }
}

/// Кнопка с шестерёнкой слева от подписи: значок и текст центрируются
/// вместе, как в обычных настройках.
fn button_gear(
    ui: &mut egui::Ui,
    rect: Rect,
    label: &str,
    accent: bool,
    pal: &Palette,
    font: f32,
) -> bool {
    let id = ui
        .id()
        .with(("button_gear", label, rect.left() as i32, rect.top() as i32));
    let resp = ui.interact(rect, id, Sense::click());
    let hovered = resp.hovered();
    let (bg, fg, stroke) = if accent {
        (
            if hovered {
                mix(pal.accent, Color32::WHITE, 0.14)
            } else {
                pal.accent
            },
            Color32::from_rgb(22, 18, 26),
            Stroke::NONE,
        )
    } else {
        (
            alpha(Color32::WHITE, if hovered { 0.13 } else { 0.07 }),
            pal.text,
            Stroke::new(1.0_f32, alpha(Color32::WHITE, if hovered { 0.16 } else { 0.13 })),
        )
    };
    rr(ui.painter(), rect, 9.0, bg, stroke);
    let label = i18n::tr_owned(label.to_string());
    let mut font = font;
    let icon_r = 7.0;
    let gap = 8.0;
    let mut galley = ui
        .painter()
        .layout_no_wrap(label.clone(), FontId::proportional(font), fg);
    let max_w = rect.width() - 12.0;
    let icon_w = icon_r * 2.0 + gap;
    if icon_w + galley.size().x > max_w && max_w > icon_w + 1.0 {
        font = (font * (max_w - icon_w) / galley.size().x).max(8.0);
        galley = ui
            .painter()
            .layout_no_wrap(label, FontId::proportional(font), fg);
    }
    let total = icon_w + galley.size().x;
    let start = rect.center().x - total * 0.5;
    let cy = rect.center().y;
    draw_gear(ui.painter(), Pos2::new(start + icon_r, cy), icon_r, fg);
    ui.painter().galley(
        Pos2::new(start + icon_r * 2.0 + gap, cy - galley.size().y * 0.5),
        galley,
        fg,
    );
    if hovered {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    resp.clicked()
}

/// Общая отрисовка ползунка: дорожка на всю ширину колонки (с отступом на
/// радиус кружка, чтобы кружок в крайних положениях не вылезал за колонку),
/// а значение — справа на строке заголовка, над дорожкой: так кружок на
/// правом конце не может накрыть текст. Заголовок вызывающий код рисует на
/// 18 px выше дорожки (`y - 18.0` — та же строка).
///
/// Возвращает долю 0..1, если игрок потянул или кликнул ползунок.
fn draw_slider(
    ui: &mut egui::Ui,
    painter: &egui::Painter,
    x: f32,
    y: f32,
    w: f32,
    frac: f32,
    label: &dyn Fn(f32) -> String,
    pal: &Palette,
    id: &str,
) -> Option<f32> {
    // Радиус кружка. На столько же дорожка короче колонки с каждого края,
    // чтобы кружок в крайних положениях оставался внутри колонки и не
    // заезжал на соседние подписи.
    const R: f32 = 8.0;
    let track = Rect::from_min_size(
        Pos2::new(x + R, y),
        Vec2::new((w - 2.0 * R).max(1.0), 6.0),
    );
    // Кликабельная область — вся колонка по ширине: кружок выступает за
    // дорожку на R, а по высоте хватает запаса на сам кружок.
    let resp = ui.interact(
        track.expand2(Vec2::new(R, 7.0)),
        ui.id().with(("slider", id)),
        Sense::click_and_drag(),
    );
    let mut picked = None;
    if resp.dragged() || resp.clicked() {
        if let Some(p) = resp.interact_pointer_pos() {
            picked = Some(((p.x - track.left()) / track.width()).clamp(0.0, 1.0));
        }
    }
    let frac = picked.unwrap_or(frac.clamp(0.0, 1.0));
    painter.rect_filled(track, 3.0, alpha(Color32::WHITE, 0.10));
    painter.rect_filled(
        Rect::from_min_size(track.min, Vec2::new(track.width() * frac, 6.0)),
        3.0,
        pal.accent,
    );
    painter.circle_filled(
        Pos2::new(track.left() + track.width() * frac, track.center().y),
        R,
        pal.accent,
    );
    // Значение — на строке заголовка, вплотную к правому краю колонки.
    // Сверху от дорожки: кружок (R = 8) заканчивается выше, чем начинается
    // текст, поэтому накрыть его не может.
    text(
        painter,
        Pos2::new(x + w, y - 18.0),
        Align2::RIGHT_TOP,
        label(frac),
        11.5,
        alpha(pal.text, 0.95),
    );
    picked
}

/// Ползунок длительности: тянется мышью и возвращает новое значение.
fn time_slider(
    ui: &mut egui::Ui,
    painter: &egui::Painter,
    x: f32,
    y: f32,
    w: f32,
    current: f32,
    pal: &Palette,
    id: &str,
    min: f32,
    max: f32,
) -> Option<f32> {
    let value = current.clamp(min, max);
    let frac = ((value - min) / (max - min).max(0.001)).clamp(0.0, 1.0);
    let label = |f: f32| {
        i18n::trf(
            "{n} с",
            &[("n", &format!("{:.0}", min + f * (max - min)))],
        )
    };
    let picked = draw_slider(ui, painter, x, y, w, frac, &label, pal, id)?;
    Some((min + picked * (max - min)).round())
}

/// Ползунок громкости в процентах: тот же вид, что у времени, но с «%».
fn volume_slider(
    ui: &mut egui::Ui,
    painter: &egui::Painter,
    x: f32,
    y: f32,
    w: f32,
    current: f32,
    pal: &Palette,
    id: &str,
) -> Option<f32> {
    let frac = (current / 100.0).clamp(0.0, 1.0);
    let label = |f: f32| format!("{:.0}%", f * 100.0);
    let picked = draw_slider(ui, painter, x, y, w, frac, &label, pal, id)?;
    Some((picked * 100.0).round())
}

/// Маленькая иконка «копировать»: два наложенных листа.
fn draw_copy_icon(ui: &mut egui::Ui, rect: Rect, pal: &Palette, hovered: bool) {
    let painter = ui.painter();
    let color = if hovered {
        pal.accent
    } else {
        alpha(pal.text, 0.75)
    };
    let back = Rect::from_min_size(rect.min + Vec2::new(5.0, 4.0), Vec2::new(10.0, 13.0));
    let front = Rect::from_min_size(rect.min + Vec2::new(9.0, 8.0), Vec2::new(10.0, 13.0));
    // Заливаем передний лист фоном, чтобы линии не просвечивали.
    painter.rect_filled(front, 2.0, pal.frame);
    painter.rect_stroke(
        back,
        2.0,
        Stroke::new(1.3_f32, color),
        egui::StrokeKind::Inside,
    );
    painter.rect_stroke(
        front,
        2.0,
        Stroke::new(1.3_f32, color),
        egui::StrokeKind::Inside,
    );
}

/// Переключатель-«чип»: выбран/не выбран, возвращает true при клике.
fn chip(ui: &mut egui::Ui, rect: Rect, label: &str, selected: bool, pal: &Palette) -> bool {
    if audit_on() {
        audit_rect(label, rect);
    }
    // В ID входит и X, и Y: иначе одинаковые подписи в разных строках
    // (например, один пак в списках звуков и музыки) конфликтуют.
    let id = ui.id().with(("chip", label, rect.left() as i32, rect.top() as i32));
    let resp = ui.interact(rect, id, Sense::click());
    let hovered = resp.hovered();
    let (bg, fg, stroke) = if selected {
        (alpha(pal.accent, 0.16), pal.accent, Stroke::new(1.0_f32, alpha(pal.accent, 0.6)))
    } else if hovered {
        (alpha(Color32::WHITE, 0.08), pal.text, Stroke::new(1.0_f32, alpha(Color32::WHITE, 0.10)))
    } else {
        (alpha(Color32::WHITE, 0.03), alpha(pal.text_dim, 0.9), Stroke::new(1.0_f32, alpha(Color32::WHITE, 0.06)))
    };
    rr(ui.painter(), rect, 9.0, bg, stroke);
    let label = i18n::tr_owned(label.to_string());
    let mut galley = ui
        .painter()
        .layout_no_wrap(label.clone(), FontId::proportional(12.0), fg);
    let max_w = rect.width() - 10.0;
    if galley.size().x > max_w && max_w > 1.0 {
        let scaled = (12.0 * max_w / galley.size().x).max(8.0);
        galley = ui
            .painter()
            .layout_no_wrap(label, FontId::proportional(scaled), fg);
    }
    // Подпись — на 1 px выше геометрического центра: у Noto Sans строка
    // (с нижним выносным элементом) визуально сидит чуть ниже середины,
    // и текст казался прижатым к низу чипа.
    ui.painter().galley(
        rect.center() - galley.size() * 0.5 - Vec2::new(0.0, 1.0),
        galley,
        fg,
    );
    if hovered {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    resp.clicked()
}

/// Неактивный чип: тот же вид, но приглушённый и без нажатия.
///
/// Нужен для настроек, которые в выбранном режиме ничего не значат: пункт
/// остаётся на виду (чтобы было понятно, что он есть в гибриде), но нажать
/// его нельзя, а значение сохраняется и вернётся при смене режима.
fn chip_off(painter: &egui::Painter, rect: Rect, label: &str, pal: &Palette) {
    rr(
        painter,
        rect,
        9.0,
        alpha(Color32::WHITE, 0.02),
        Stroke::new(1.0_f32, alpha(Color32::WHITE, 0.05)),
    );
    let label = i18n::tr_owned(label.to_string());
    let color = alpha(pal.text_dim, 0.45);
    let mut galley = painter.layout_no_wrap(label.clone(), FontId::proportional(12.0), color);
    let max_w = rect.width() - 10.0;
    if galley.size().x > max_w && max_w > 1.0 {
        let scaled = (12.0 * max_w / galley.size().x).max(8.0);
        galley = painter.layout_no_wrap(label, FontId::proportional(scaled), color);
    }
    // Тот же сдвиг на 1 px вверх, что и у chip(): подпись по центру по высоте.
    painter.galley(
        rect.center() - galley.size() * 0.5 - Vec2::new(0.0, 1.0),
        galley,
        color,
    );
}

/// Маленькая плашка-метка у правого верхнего края (например, «сеть»).
fn badge(painter: &egui::Painter, right_top: Pos2, label: &str, color: Color32, active: bool, size: f32) {
    let label = i18n::tr_owned(label.to_string());
    let galley = painter.layout_no_wrap(label.clone(), FontId::proportional(size), Color32::WHITE);
    let pad = Vec2::new(9.0, 4.0);
    let rect = Rect::from_min_size(
        Pos2::new(right_top.x - galley.size().x - pad.x * 2.0, right_top.y),
        galley.size() + pad * 2.0,
    );
    if active {
        rr(painter, rect, 7.0, alpha(color, 0.18), Stroke::new(1.0_f32, alpha(color, 0.55)));
        text(
            painter,
            rect.center(),
            Align2::CENTER_CENTER,
            label,
            size,
            color,
        );
    } else {
        rr(painter, rect, 7.0, alpha(Color32::WHITE, 0.05), Stroke::NONE);
        text(
            painter,
            rect.center(),
            Align2::CENTER_CENTER,
            label,
            size,
            alpha(color, 0.5),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Срубленные для показа: из журнала снятий берём вес (камни), мину и
    /// дамку; лимит разбора/листания отсекает более поздние записи.
    #[test]
    fn captured_views_take_stones_and_mines_from_log() {
        let mut g = game::Game::new(60.0);
        g.go_traps = true;
        g.nature = Nature::Hybrid;
        g.capture_log = vec![
            game::CaptureNote { side: Side::White, kind: Kind::Pawn, damka: false, stones: 1, mine: false, ply: 1, sq: (0, 0) },
            game::CaptureNote { side: Side::White, kind: Kind::Knight, damka: false, stones: 2, mine: false, ply: 2, sq: (0, 0) },
            game::CaptureNote { side: Side::White, kind: Kind::Pawn, damka: false, stones: 0, mine: true, ply: 3, sq: (0, 0) },
            game::CaptureNote { side: Side::White, kind: Kind::Pawn, damka: true, stones: 2, mine: false, ply: 4, sq: (0, 0) },
            game::CaptureNote { side: Side::Black, kind: Kind::Rook, damka: false, stones: 2, mine: false, ply: 2, sq: (0, 0) },
        ];
        let (w, b) = captured_views(&g, 4);
        assert_eq!(w.len(), 4);
        assert_eq!(b.len(), 1);
        // Сперва пешки (среди них и снятая миной, и дамка), потом конь.
        assert_eq!((w[0].kind, w[0].stones, w[0].mine), (Kind::Pawn, 1, false));
        assert_eq!((w[1].kind, w[1].stones, w[1].mine), (Kind::Pawn, 0, true));
        assert!(w[2].damka && w[2].stones == 2, "дамка — 2 камня");
        assert_eq!((w[3].kind, w[3].stones), (Kind::Knight, 2));
        assert_eq!((b[0].kind, b[0].stones), (Kind::Rook, 2));
        // На двух полуходах видно только первые две записи (и чёрную ладью):
        // запись о снятой миной (ply=3) в лимит 2 не попадает.
        let (w2, b2) = captured_views(&g, 2);
        assert_eq!(w2.len(), 2);
        assert_eq!(b2.len(), 1);
        assert!(!w2.iter().any(|v| v.mine));
    }

    /// Раскладка срубленных: пока влезает — один столбец; заполнен доверху —
    /// два: пешки в первом, сильные во втором по убыванию ценности.
    #[test]
    fn capture_columns_split_pawns_and_strong_when_full() {
        let item = |kind: Kind| CapturedItem {
            kind,
            damka: false,
            stones: 0,
            mine: false,
        };
        // 8 фигур = полный столбец: 3 пешки, конь, слон, конь, 2 ладьи.
        let list = vec![
            item(Kind::Pawn),
            item(Kind::Pawn),
            item(Kind::Pawn),
            item(Kind::Knight),
            item(Kind::Bishop),
            item(Kind::Knight),
            item(Kind::Rook),
            item(Kind::Rook),
        ];
        let cols = capture_columns(&list, 8);
        assert_eq!(cols.len(), 2, "заполненный столбец делится на два");
        assert_eq!(cols[0], vec![0, 1, 2], "первый — только пешки");
        let strong: Vec<Kind> = cols[1].iter().map(|&i| list[i].kind).collect();
        assert_eq!(
            strong,
            vec![Kind::Rook, Kind::Rook, Kind::Knight, Kind::Bishop, Kind::Knight],
            "сильные — по убыванию ценности; равные — в порядке взятия"
        );
        // Пока фигур меньше полного столбца — всё в одном столбце, как раньше.
        let one = capture_columns(&list[..7], 8);
        assert_eq!(one.len(), 1);
        assert_eq!(one[0], (0..7).collect::<Vec<_>>());
        // Одни пешки и одни сильные не теряются при разбиении.
        let only_pawns = vec![item(Kind::Pawn); 9];
        let cp = capture_columns(&only_pawns, 8);
        assert_eq!(cp.iter().map(|c| c.len()).collect::<Vec<_>>(), vec![8, 1]);
        let mut all: Vec<usize> = cp.iter().flatten().copied().collect();
        all.sort_unstable();
        assert_eq!(all, (0..9).collect::<Vec<_>>());
    }

    /// Без журнала снятий (разбор старого лога через `raw_apply`) срубленные
    /// восстанавливаются по `history`: мина — ход-камень `from == to`, вес —
    /// по виду фигуры; камней мина не даёт.
    #[test]
    fn captured_views_fall_back_to_history() {
        let mut g = game::Game::new(60.0);
        g.go_traps = true;
        g.nature = Nature::Hybrid;
        let rec = |side: Side,
                   from: (usize, usize),
                   to: (usize, usize),
                   captured: Option<(Side, Kind)>| game::MoveRecord {
            side,
            kind: Kind::Pawn,
            damka: false,
            from,
            to,
            captured,
            phase: Phase::Checkers,
            promo: None,
        };
        g.history = vec![
            rec(Side::White, (1, 0), (2, 2), Some((Side::Black, Kind::Rook))),
            rec(Side::Black, (3, 3), (3, 3), Some((Side::White, Kind::Pawn))),
        ];
        let (w, b) = captured_views(&g, 2);
        assert_eq!(w.len(), 1);
        assert_eq!(b.len(), 1);
        assert_eq!((b[0].kind, b[0].stones, b[0].mine), (Kind::Rook, 2, false));
        assert_eq!((w[0].kind, w[0].stones, w[0].mine), (Kind::Pawn, 0, true));
        assert!(!w[0].damka, "дамку по истории не отличить от пешки");
        // Без «Ловушек» камней нет вовсе — значки не рисуются.
        g.go_traps = false;
        let (w, b) = captured_views(&g, 2);
        assert!(w.iter().chain(b.iter()).all(|v| v.stones == 0));
    }


    /// Анимация серии взятий — по шагам: `last_move` помнит начало серии
    /// (подсветка), а летит шашка с предыдущей клетки серии.
    #[test]
    fn anim_segment_follows_capture_series_step_by_step() {
        let rec = |side: Side, from: (usize, usize), to: (usize, usize)| game::MoveRecord {
            side,
            kind: Kind::Pawn,
            damka: false,
            from,
            to,
            captured: Some((side.other(), Kind::Pawn)),
            phase: Phase::Checkers,
            promo: None,
        };
        // Серия из двух взятий: последняя запись — второй прыжок, а last_move
        // для подсветки — начало серии → итог.
        let series = vec![rec(Side::White, (1, 1), (3, 3)), rec(Side::White, (3, 3), (5, 5))];
        assert_eq!(
            anim_segment_from(&series, ((1, 1), (5, 5))),
            (3, 3),
            "второй прыжок летит с промежуточной клетки, а не с начала серии"
        );
        // Первый прыжок серии — с исходной клетки.
        assert_eq!(anim_segment_from(&series[..1], ((1, 1), (3, 3))), (1, 1));
        // Обычный ход: отрезок совпадает с last_move.
        let quiet = vec![rec(Side::Black, (5, 5), (4, 4))];
        assert_eq!(anim_segment_from(&quiet, ((5, 5), (4, 4))), (5, 5));
        // Разбор/листание: history — вся партия, last_move — из снимка;
        // последняя запись не сходится → остаётся last_move.0.
        assert_eq!(anim_segment_from(&series, ((2, 2), (4, 4))), (2, 2));
    }

    /// По сохранённым настройкам идут только лобби и экраны настроек; все
    /// прочие `--demo …` — фиксированные позиции (их переприменяют после
    /// `apply_saved_settings`, иначе `--demo traps` при `go_traps=0` терял камни).
    #[test]
    fn demo_follows_settings_only_for_lobby_and_settings_screens() {
        for name in ["lobby", "lobby_end", "settings", "settings_rules", "settings_times", "settings_auto", "settings_moves"] {
            assert!(demo_follows_settings(name), "{name} идёт по настройкам");
        }
        for name in ["board", "review", "win", "journal", "net", "rules", "guide", "checkers"] {
            assert!(!demo_follows_settings(name), "{name} — фиксированная позиция");
        }
    }


    /// Стандартный набор живёт в папке packs/standard, а не в корне pieces/.
    #[test]
    fn default_piece_set_comes_from_standard_pack() {
        let packs = discover_packs();
        assert!(
            packs.iter().any(|p| p.name == DEFAULT_PACK && p.pieces().is_some()),
            "пак standard с фигурами не найден"
        );
        let dir = preset_dir_for(&packs, None);
        assert!(
            dir.ends_with("pieces"),
            "каталог стандартного набора: {}",
            dir.display()
        );
        assert!(
            dir.join("white_king.svg").is_file() || dir.join("white_king.png").is_file(),
            "в стандартном наборе нет короля: {}",
            dir.display()
        );
        // Стандартный пак не должен появляться в списке наборов отдельным пунктом.
        assert!(
            !all_piece_sets(&packs).iter().any(|(d, _)| d == DEFAULT_PACK),
            "standard попал в список наборов"
        );
    }


    /// Затемнение фигуры не должно трогать альфу: полупрозрачные пиксели
    /// остаются полупрозрачными, иначе силуэт на доске «обрезался» бы.
    #[test]
    fn darken_keeps_alpha_and_dims_bright_pixels() {
        let mut px = vec![200u8, 210, 90, 255, 40, 40, 40, 128];
        darken_rgba(&mut px);
        assert!(
            px[0] < 200 && px[1] < 210 && px[2] < 90,
            "яркие участки темнеют"
        );
        assert_eq!(px[3], 255, "альфа не меняется");
        assert!(px[4] < 40 && px[5] < 40 && px[6] < 40, "тёмные тоже темнеют");
        assert_eq!(px[7], 128, "альфа не меняется у полупрозрачных");
    }

    /// Короткий лог целиком уезжает в ссылку: всё, что можно передать
    /// без обрезки, передаётся предзаполненной формой.
    #[test]
    fn report_form_url_keeps_short_log_inside_link() {
        let (url, log_in) = report_form_url(
            "https://example.org/form",
            "111",
            "222",
            "333",
            "444",
            "король встал в угол",
            "test@test.ru",
            "0.22.1 · 0/21/1 · ru",
            Some("ход 1 e2-e4\nход 2 e7-e5"),
            7000,
        )
        .expect("форма задана");
        assert!(log_in, "короткий лог должен войти в ссылку");
        assert!(url.starts_with("https://example.org/form?usp=pp_url"));
        assert!(url.contains("&entry.111="), "поле проблемы");
        assert!(url.contains("&entry.222="), "поле лога");
        assert!(url.contains("&entry.333=test%40test.ru"), "поле почты");
        assert!(url.contains("&entry.444="), "поле версии");
        assert!(!url.contains(' '), "в ссылке не должно быть пробелов");
    }

    /// Длинный лог выбрасывается из ссылки, но остальные поля остаются:
    /// браузеры режут URL около 8 КБ, и обрезанная ссылка хуже, чем форма
    /// без лога (его приложат вручную).
    #[test]
    fn report_form_url_drops_long_log_and_keeps_other_fields() {
        let long_log = "x".repeat(9000);
        let (url, log_in) = report_form_url(
            "https://example.org/form",
            "111",
            "222",
            "333",
            "444",
            "проблема",
            "",
            "meta",
            Some(&long_log),
            7000,
        )
        .expect("форма задана");
        assert!(!log_in, "длинный лог не влезает в ссылку");
        assert!(!url.contains("&entry.222="), "лог вынесен из ссылки");
        assert!(url.contains("&entry.111="), "остальные поля на месте");
        assert!(url.len() <= 7000, "ссылка уложилась в предел");
    }

    /// Без заданной формы отчёт некуда отправлять — ссылки нет.
    #[test]
    fn report_form_url_without_form_returns_none() {
        assert!(report_form_url("", "1", "2", "3", "4", "x", "", "", None, 7000).is_none());
    }

    /// Кодирование как в формах: `&` обязан стать `%26`, иначе он разрежет
    /// параметр на два поля, а пробел — `%20`, а не `+`.
    #[test]
    fn url_encode_escapes_ampersand_and_space() {
        assert_eq!(url_encode("a b&c"), "a%20b%26c");
        assert_eq!(url_encode("привет"), "%D0%BF%D1%80%D0%B8%D0%B2%D0%B5%D1%82");
    }


    /// Тело POST кодируется так же, как ссылка, а пустые поля не отправляются
    /// вовсе: форма не должна получать пустую почту вместо «не указана».
    #[test]
    fn report_form_body_encodes_fields_and_skips_empty() {
        let body = report_form_body(
            "111",
            "222",
            "333",
            "444",
            "король встал в угол",
            Some("ход 1 e2-e4"),
            "",
            "0.22.1 · 0/21/1 · ru",
        );
        assert!(body.contains("entry.111=%D0%BA%D0%BE%D1%80%D0%BE%D0%BB%D1%8C"), "поле проблемы закодировано");
        assert!(body.contains("entry.222="), "поле лога");
        assert!(!body.contains("entry.333="), "пустую почту не отправляем");
        assert!(body.contains("entry.444="), "поле версии");
        assert!(body.ends_with("fvv=1&pageHistory=0"), "служебные поля формы");
    }

    /// «Новая партия» переносит все правила, включая длины фаз «по ходам»:
    /// раньше `chess_moves`/`checkers_moves` терялись, и партия начиналась
    /// с заводских 6/4, даже если игрок выбрал другие.
    #[test]
    fn carry_rules_keeps_every_rule() {
        let mut from = Game::new(20.0);
        from.twilight_by_moves = true;
        from.auto_phase = false;
        from.auto_max = 35.0;
        from.chess_len = 45.0;
        from.checkers_len = 25.0;
        from.chess_moves = 8;
        from.checkers_moves = 7;
        from.move_time_limit = 95.0;
        from.move_left = 95.0;
        from.move_timer = true;
        from.promotion_choice = true;
        from.mandatory_capture = false;
        from.crown_non_pawns = false;
        from.damka_pawn_queen = false;
        from.max_chain = true;
        from.king_escape = false;
        from.capture_forward_only = true;
        from.no_move_loss = false;
        from.promotion_ends_chain = false;
        from.hide_switch_hint = true;
        from.go_traps = true;
        from.starter_ends = true;

        let mut to = Game::new_nature(20.0, from.nature);
        carry_rules(&from, &mut to);

        assert_eq!(to.chess_moves, 8, "длина шахматной фазы «по ходам»");
        assert_eq!(to.checkers_moves, 7, "длина шашечной фазы «по ходам»");
        assert!(to.twilight_by_moves);
        assert!(!to.auto_phase);
        assert_eq!(to.auto_max, 35.0);
        assert_eq!(to.chess_len, 45.0);
        assert_eq!(to.checkers_len, 25.0);
        assert_eq!(to.move_time_limit, 95.0);
        assert_eq!(to.move_left, 95.0);
        assert!(to.move_timer);
        assert!(to.promotion_choice);
        assert!(!to.mandatory_capture);
        assert!(!to.crown_non_pawns);
        assert!(!to.damka_pawn_queen);
        assert!(to.max_chain);
        assert!(!to.king_escape);
        assert!(to.capture_forward_only);
        assert!(!to.no_move_loss);
        assert!(!to.promotion_ends_chain);
        assert!(to.hide_switch_hint);
        assert!(to.go_traps);
        assert!(to.starter_ends, "«фазу заканчивает начинающий» переносится");
    }

    /// Предпросмотр хода-камня: `stone_victim` находит, кого снимет мина,
    /// если компьютер поставит камень в точку; недвинутые на старте не в счёт.
    #[test]
    fn stone_victim_finds_mine_target_for_preview() {
        use crate::game::{Kind, Phase, Piece, Side};
        let mut g = Game::new(20.0);
        g.phase = Phase::Checkers;
        g.go_traps = true;
        g.mandatory_capture = false;
        g.board = [[None; 8]; 8];
        g.board[0][0] = Some(Piece::new(Side::White, Kind::King)); // a1
        g.board[7][0] = Some(Piece::new(Side::Black, Kind::King)); // a8
        g.board[3][4] = Some(Piece::new(Side::White, Kind::Pawn)); // e4
        let v = |i: usize, j: usize| 1u64 << crate::traps::vertex(i, j).unwrap();
        g.go_stones[1] = v(4, 3); // чёрный камень на углу e4 — полумина
        g.go_pool = [0, 2];
        g.turn = Side::Black;
        let target = crate::traps::vertex(5, 4).unwrap(); // второй угол e4
        assert_eq!(
            stone_victim(&g, target),
            Some((4, 3)),
            "мина на e4 снимает белую шашку"
        );
        // Без камня на первом углу мины не выйдет — жертвы нет.
        g.go_stones[1] = 0;
        assert_eq!(stone_victim(&g, target), None);
        // Недвинутая фигура на старте миной не ловится.
        g.board[3][4] = None;
        g.board[1][2] = Some(Piece::new(Side::White, Kind::Pawn)); // c2 — свежая
        g.go_stones[1] = v(2, 1); // угол c2; второй угол — (3,2)
        let target = crate::traps::vertex(3, 2).unwrap();
        assert_eq!(
            stone_victim(&g, target),
            None,
            "свежая шашка на старте не минируется"
        );
        g.clear_fresh(Side::White, (2, 1));
        assert_eq!(
            stone_victim(&g, target),
            Some((2, 1)),
            "вышедшая со старта — ловится"
        );
    }


    /// Демо-партия стартового экрана идёт по правилам игры: те же длины фаз,
    /// режим смены, правила шашек, «Ловушки» и таймер хода — «видеть игру со
    /// всеми результатами настроек». `sync_demo` сравнивает именно это.
    #[test]
    fn lobby_demo_follows_game_rules() {
        use crate::game::{Nature, Phase};
        let mut g = Game::new(20.0);
        g.set_twilight_by_moves(true);
        g.set_phase_len(Phase::Chess, 2);
        g.set_phase_len(Phase::Checkers, 8);
        g.move_time_limit = 45.0;
        g.move_left = 45.0;
        g.move_timer = true;
        g.mandatory_capture = false;
        g.max_chain = true;
        g.go_traps = true;
        g.promotion_ends_chain = false;
        g.checkers_len = 10.0;
        g.refresh_phase_timer();

        let d = lobby_demo_game(&g);
        assert!(demo_rules_match(&d, &g), "правила демо совпадают с игрой");
        assert_eq!(d.nature, Nature::Hybrid);
        assert_eq!(d.chess_moves, 2, "длина шахматной фазы «по ходам»");
        assert_eq!(d.checkers_moves, 8, "длина шашечной фазы «по ходам»");
        assert!(!d.mandatory_capture);
        assert!(d.max_chain);
        assert!(d.go_traps, "ловушки включены и в демо");
        assert!(d.move_timer);
        assert_eq!(d.move_time_limit, 45.0);
        assert_eq!(d.move_left, 45.0, "таймер хода стартует с полного лимита");
        assert!(!d.promotion_ends_chain);
        assert_eq!(d.checkers_len, 10.0);
        assert_eq!(d.phase_left, d.chess_len, "таймер фазы — по правилам игры");
        assert!(d.history.is_empty(), "демо начинается с начала партии");
        // Та же стартовая расстановка (Piece не PartialEq — сравниваем по полям).
        let board_key = |b: &[[Option<game::Piece>; 8]; 8]| -> Vec<Option<(Side, Kind, bool)>> {
            b.iter()
                .flatten()
                .map(|p| p.map(|p| (p.side, p.kind, p.crowned)))
                .collect()
        };
        assert_eq!(
            board_key(&d.board),
            board_key(&g.board),
            "та же стартовая расстановка"
        );

        // Поменяли настройку — sync_demo увидит расхождение и пересоберёт демо.
        let mut g2 = g.clone();
        g2.set_phase_len(Phase::Chess, 3);
        assert!(!demo_rules_match(&d, &g2), "другая длина фазы — не совпадает");
        let mut g3 = g.clone();
        g3.move_timer = false;
        assert!(!demo_rules_match(&d, &g3), "таймер хода вне кода правил");
        let mut g4 = g.clone();
        g4.set_nature(Nature::Chess);
        assert!(!demo_rules_match(&d, &g4), "другая природа — не совпадает");

        // Классические шашки: демо — шашечная расстановка, без сумерек.
        let mut c = Game::new(20.0);
        c.set_nature(Nature::Checkers);
        c.set_phase_len(Phase::Checkers, 8);
        let dc = lobby_demo_game(&c);
        assert_eq!(dc.nature, Nature::Checkers);
        assert_eq!(dc.phase, Phase::Checkers);
        assert!(!dc.twilight_on());
        assert_eq!(dc.checkers_moves, 8);
        assert!(demo_rules_match(&dc, &c));
    }

    /// Превращение пешки в демо решается сразу ферзём: диалог выбора — только
    /// для игрока, а демо не должно замирать на `pending_promotion`.
    #[test]
    fn demo_auto_promote_makes_queen() {
        use crate::game::{Kind, Phase, Piece, Side};
        let mut g = Game::new(20.0);
        g.phase = Phase::Chess;
        g.board = [[None; 8]; 8];
        g.board[0][0] = Some(Piece::new(Side::White, Kind::King)); // a1
        g.board[7][7] = Some(Piece::new(Side::Black, Kind::King)); // h8
        g.board[6][0] = Some(Piece::new(Side::White, Kind::Pawn)); // a7
        g.turn = Side::White;
        assert!(g.promotion_choice, "по умолчанию выбор фигуры включён");
        g.apply(game::Move {
            from: (0, 6),
            to: (0, 7),
            captured: None,
        });
        assert_eq!(g.pending_promotion, Some((0, 7)), "ход ждёт выбора фигуры");
        demo_auto_promote(&mut g);
        assert!(g.pending_promotion.is_none(), "демо не ждёт выбора");
        let p = g.piece_at((0, 7)).expect("пешка на a8");
        assert_eq!(p.kind, Kind::Queen, "превращение в ферзя");
        assert_eq!(g.turn, Side::Black, "ход перешёл сопернику");
    }

    /// Живая проверка: реальный POST в Google-форму. Не входит в обычный
    /// прогон (нужна сеть); запуск:
    /// `cargo test --offline real_form_submit -- --ignored --nocapture`
    #[test]
    #[ignore = "нужна сеть: отправляет тестовый ответ в форму"]
    fn real_form_submit_reaches_google() {
        let url = "https://docs.google.com/forms/d/e/1FAIpQLScdyN0JKMaIuG904NNoQaUXzM2jdYz1Pki7na1eJ6pXqS3TuA/viewform";
        let path = url
            .split("docs.google.com")
            .nth(1)
            .expect("путь формы")
            .replace("/viewform", "/formResponse");
        let body = report_form_body(
            "104432352",
            "298242670",
            "1736527743",
            "677615932",
            "тест отправки из ShatMat (можно удалить)",
            Some("проверка POST-отправки, лог не приложен"),
            "test@test.ru",
            "0.22.1-test",
        );
        let code = updater::post_form("docs.google.com", &path, &body).expect("запрос ушёл");
        assert!((200..400).contains(&code), "форма ответила кодом {code}");
    }

    /// «Вы играете»: компьютер всегда играет противоположной стороной;
    /// по умолчанию игрок — белые (компьютер — чёрные), как и было раньше.
    #[test]
    fn computer_side_and_ai_side_are_opposite() {
        assert_eq!(ai_side_for(Side::White), Side::Black);
        assert_eq!(ai_side_for(Side::Black), Side::White);
    }

    /// Если игрок выбрал чёрных, компьютер (белые) ходит первым — и наоборот,
    /// при белых игрока первым ходит игрок. В «вдвоём» и до старта ИИ молчит.
    #[test]
    fn ai_moves_first_when_player_picks_black() {
        assert!(ai_to_move(Mode::Computer, true, Side::White, Side::Black));
        assert!(!ai_to_move(Mode::Computer, true, Side::Black, Side::Black));
        assert!(!ai_to_move(Mode::Computer, true, Side::White, Side::White));
        assert!(ai_to_move(Mode::Computer, true, Side::Black, Side::White));
        assert!(!ai_to_move(Mode::Hotseat, true, Side::White, Side::Black));
        // До старта партии ИИ молчит (третий аргумент — started).
        assert!(!ai_to_move(Mode::Computer, false, Side::White, Side::Black));
    }

    /// Сеть: сторону задаёт хост (по умолчанию он белые). Белые всегда ходят
    /// первыми, поэтому при «хост играет чёрными» первый ход — за гостем.
    #[test]
    fn net_side_follows_host_choice_and_white_moves_first() {
        assert_eq!(net_side_for(net::Role::Host, false), Side::White);
        assert_eq!(net_side_for(net::Role::Joiner, false), Side::Black);
        assert_eq!(net_side_for(net::Role::Host, true), Side::Black);
        let guest = net_side_for(net::Role::Joiner, true);
        assert_eq!(guest, Side::White, "хост чёрными — первый ход у гостя (белые)");
    }
}

#[cfg(test)]
mod web_lang_tests {
    use super::*;

    #[test]
    fn web_language_by_country_is_strict_five_then_english() {
        use i18n::Lang;
        assert_eq!(web_lang_for_country("RU"), Lang::Ru);
        assert_eq!(web_lang_for_country("ES"), Lang::Es);
        assert_eq!(web_lang_for_country("DE"), Lang::De);
        assert_eq!(web_lang_for_country("FR"), Lang::Fr);
        assert_eq!(web_lang_for_country("TR"), Lang::Tr);
        // «Остальные → en»: включая соседние немецко/франкоязычные страны.
        for c in ["US", "GB", "IT", "AT", "CH", "BE", "MC", "LU", "BY", "KZ", "JP", "", "XX"] {
            assert_eq!(web_lang_for_country(c), Lang::En, "страна {c}");
        }
    }

    #[test]
    fn geo_json_country_is_parsed() {
        assert_eq!(geo_country_from_json(r#"{"country":"ES"}"#).as_deref(), Some("ES"));
        assert_eq!(geo_country_from_json(r#"{"country":"RU"}"#).as_deref(), Some("RU"));
        assert_eq!(geo_country_from_json(r#"{"country":""}"#), None);
        assert_eq!(geo_country_from_json("not json"), None);
        assert_eq!(geo_country_from_json(r#"{"country":"es"}"#), None);
    }
}
