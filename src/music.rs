//! Фоновая музыка.
//!
//! Играет через MCI отдельным каналом, поэтому короткие звуки ходов её не
//! останавливают. Файл: `music/theme.wav` рядом с программой; для паков
//! каталог подменяется через `set_music_root`.
//!
//! Важно: waveaudio-драйвер MCI не понимает `play ... repeat` — команда
//! возвращает ошибку 259 и музыка вообще не стартует. Поэтому включаем
//! обычный `play`, а когда трек заканчивается, `tick` запускает его снова.
//!
//! Все вызовы WinMM обёрнуты в `imp`: на не-Windows остаются заглушки,
//! чтобы остальной код не обрастал `cfg`.

#[cfg(windows)]
mod imp {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Mutex, OnceLock};
    use std::time::{Duration, Instant};

    #[link(name = "winmm")]
    extern "system" {
        fn mciSendStringW(
            cmd: *const u16,
            ret: *mut u16,
            ret_len: u32,
            hwnd: *mut core::ffi::c_void,
        ) -> u32;
    }

    static ENABLED: AtomicBool = AtomicBool::new(false);
    /// Каталог музыки выбранного пака (None — стандартная папка music).
    static MUSIC_ROOT: OnceLock<Mutex<Option<PathBuf>>> = OnceLock::new();
    static LAST_TICK: OnceLock<Mutex<Instant>> = OnceLock::new();

    /// Строка команды в UTF-16 с завершающим нулём — формат WinAPI.
    fn wide(cmd: &str) -> Vec<u16> {
        cmd.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// Отправляет команду MCI, не запрашивая ответ. Возвращает код ошибки.
    fn send(cmd: &str) -> u32 {
        let cmd = wide(cmd);
        unsafe {
            mciSendStringW(
                cmd.as_ptr(),
                std::ptr::null_mut(),
                0,
                std::ptr::null_mut(),
            )
        }
    }

    /// Выполняет команду MCI и возвращает её текстовый ответ.
    ///
    /// Буфер фиксированный (128 символов), потому что запрашиваются короткие
    /// значения вроде `playing`/`stopped`. При ошибке возвращается пустая
    /// строка: вызывающий код трактует её как «состояние неизвестно» и
    /// ничего не перезапускает.
    fn query(cmd: &str) -> String {
        let cmd = wide(cmd);
        let mut buf = [0u16; 128];
        let rc = unsafe {
            mciSendStringW(
                cmd.as_ptr(),
                buf.as_mut_ptr(),
                buf.len() as u32,
                std::ptr::null_mut(),
            )
        };
        if rc != 0 {
            return String::new();
        }
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..len])
    }

    /// Каталоги, где ищется `theme.wav`, в порядке приоритета: каталог пака,
    /// папка рядом с exe, затем относительная `music` (запуск из каталога
    /// проекта при разработке).
    fn music_dirs() -> Vec<PathBuf> {
        let mut dirs = Vec::new();
        if let Some(cell) = MUSIC_ROOT.get() {
            if let Ok(guard) = cell.lock() {
                if let Some(dir) = guard.as_ref() {
                    dirs.push(dir.clone());
                }
            }
        }
        if let Some(dir) = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|p| p.to_path_buf()))
        {
            dirs.push(dir.join("music"));
        }
        dirs.push(PathBuf::from("music"));
        dirs
    }

    /// Первый существующий `theme.wav` из списка каталогов.
    fn music_path() -> Option<PathBuf> {
        music_dirs()
            .into_iter()
            .map(|d| d.join("theme.wav"))
            .find(|p| p.is_file())
    }

    /// Есть ли вообще файл музыки: если нет, кнопка в настройках не нужна.
    pub fn available() -> bool {
        music_path().is_some()
    }

    /// Переключить музыку на пак. None — обычная папка music.
    ///
    /// Если музыка играет, трек перезапускается из нового каталога: MCI
    /// не умеет менять файл у уже открытого псевдонима, поэтому канал
    /// закрывается и открывается заново.
    pub fn set_music_root(dir: Option<PathBuf>) {
        let cell = MUSIC_ROOT.get_or_init(|| Mutex::new(None));
        if let Ok(mut guard) = cell.lock() {
            *guard = dir;
        }
        if ENABLED.load(Ordering::Relaxed) {
            set_enabled(false);
            set_enabled(true);
        }
    }

    /// Включена ли музыка по настройке. Состояние хранится в памяти и не
    /// переживает перезапуск: настройка восстанавливается при старте.
    pub fn enabled() -> bool {
        ENABLED.load(Ordering::Relaxed)
    }

    /// Включает или выключает музыку.
    ///
    /// Канал MCI пересоздаётся при каждом включении: сначала `stop` и
    /// `close` (на случай, если играет), затем `open` под псевдонимом
    /// `shatmat_music`, громкость 260 и `play` с начала. Кавычки из пути
    /// убираются: MCI не умеет экранировать их внутри строки команды.
    pub fn set_enabled(on: bool) {
        ENABLED.store(on, Ordering::Relaxed);
        send("stop shatmat_music");
        send("close shatmat_music");
        if !on {
            return;
        }
        let Some(path) = music_path() else {
            return;
        };
        let path = path.to_string_lossy().replace('"', "");
        send(&format!(
            "open \"{}\" type waveaudio alias shatmat_music",
            path
        ));
        send("setaudio shatmat_music volume to 260");
        // Без repeat: waveaudio не поддерживает этот параметр.
        send("play shatmat_music from 0");
        let last = LAST_TICK.get_or_init(|| Mutex::new(Instant::now()));
        if let Ok(mut t) = last.lock() {
            *t = Instant::now();
        }
    }

    /// Вызывается из кадра: когда трек закончился, запускает его заново.
    ///
    /// Опрос состояния стоит вызова WinAPI, поэтому он ограничен: не чаще
    /// раза в 400 мс. Для трека длиной в минуты такая задержка на стыке
    /// незаметна, а нагрузка на кадр остаётся нулевой.
    pub fn tick() {
        if !ENABLED.load(Ordering::Relaxed) {
            return;
        }
        let last = LAST_TICK.get_or_init(|| Mutex::new(Instant::now() - Duration::from_secs(1)));
        let Ok(mut guard) = last.lock() else {
            return;
        };
        if guard.elapsed() < Duration::from_millis(400) {
            return;
        }
        *guard = Instant::now();
        let mode = query("status shatmat_music mode");
        if mode == "stopped" {
            send("play shatmat_music from 0");
        }
    }
}

#[cfg(windows)]
pub use imp::{available, enabled, set_enabled, set_music_root, tick};

/// Музыки нет: на не-Windows MCI недоступен.
#[cfg(not(windows))]
pub fn available() -> bool {
    false
}

/// Музыка всегда выключена на не-Windows.
#[cfg(not(windows))]
pub fn enabled() -> bool {
    false
}

/// Включение музыки ничего не делает на не-Windows.
#[cfg(not(windows))]
pub fn set_enabled(_on: bool) {}

/// Перезапуск трека не нужен: музыки нет.
#[cfg(not(windows))]
pub fn tick() {}
