//! Фоновая музыка.
//!
//! Играет через MCI отдельным каналом, поэтому короткие звуки ходов её не
//! останавливают. Треки берутся из `music` рядом с программой (папка пака
//! подменяется через `set_music_root`): проигрывается весь список по кругу,
//! порядок — по имени файла с учётом чисел, чтобы `1.…`, `2.…`, `10.…`
//! шли по возрастанию, а не по алфавиту.
//!
//! Важно: waveaudio-драйвер MCI не понимает `play ... repeat` — команда
//! возвращает ошибку 259 и музыка вообще не стартует. Поэтому включаем
//! обычный `play`, а когда трек заканчивается, `tick` открывает следующий.
//!
//! Все вызовы WinMM обёрнуты в `imp`: на не-Windows остаются заглушки,
//! чтобы остальной код не обрастал `cfg`.

#[cfg(windows)]
mod imp {
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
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
    /// Плейлист и номер текущего трека: список пересобирается при включении
    /// музыки и смене пака, номер просто идёт по кругу.
    static PLAYLIST: OnceLock<Mutex<Vec<PathBuf>>> = OnceLock::new();
    static TRACK: AtomicUsize = AtomicUsize::new(0);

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

    /// Каталоги, где ищется музыка, в порядке приоритета: каталог пака,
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

    /// Естественное сравнение имён: `2` идёт раньше `10`, а `1.автор` — раньше
    /// `2.автор`. Сравниваем кусками: числа — как числа, текст — без регистра.
    pub(crate) fn natural_key(a: &str) -> Vec<(u8, u64, String)> {
        let mut key = Vec::new();
        let mut chars = a.chars().peekable();
        while let Some(c) = chars.next() {
            if c.is_ascii_digit() {
                let mut n = c.to_digit(10).unwrap() as u64;
                while let Some(d) = chars.peek().and_then(|x| x.to_digit(10)) {
                    n = n.saturating_mul(10).saturating_add(d as u64);
                    chars.next();
                }
                key.push((0, n, String::new()));
            } else {
                let mut s = String::new();
                s.push(c.to_ascii_lowercase());
                while let Some(x) = chars.peek() {
                    if x.is_ascii_digit() {
                        break;
                    }
                    s.push(x.to_ascii_lowercase());
                    chars.next();
                }
                key.push((1, 0, s));
            }
        }
        key
    }

    fn is_track(path: &Path) -> bool {
        matches!(
            path.extension()
                .and_then(|e| e.to_str())
                .map(|e| e.to_ascii_lowercase())
                .as_deref(),
            Some("wav") | Some("mp3")
        )
    }

    /// Первый каталог, в котором вообще есть музыка.
    fn music_dir() -> Option<PathBuf> {
        music_dirs().into_iter().find(|d| {
            std::fs::read_dir(d)
                .map(|rd| rd.flatten().any(|e| is_track(&e.path())))
                .unwrap_or(false)
        })
    }

    /// Плейлист: `theme.wav` — системный трек, всегда первый; после него
    /// пользовательские файлы по возрастанию номера в имени (`1.…`, `2.…`,
    /// `10.…`), затем остальные по естественному порядку.
    fn build_playlist() -> Vec<PathBuf> {
        let Some(dir) = music_dir() else {
            return Vec::new();
        };
        let mut tracks: Vec<PathBuf> = std::fs::read_dir(&dir)
            .map(|rd| {
                rd.flatten()
                    .map(|e| e.path())
                    .filter(|p| p.is_file() && is_track(p))
                    .collect()
            })
            .unwrap_or_default();
        tracks.sort_by(|a, b| {
            let an = a
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            let bn = b
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            natural_key(&an).cmp(&natural_key(&bn))
        });
        // Системная тема всегда идёт первой, даже если у неё нет номера.
        if let Some(i) = tracks.iter().position(|p| {
            p.file_name()
                .map(|s| s.eq_ignore_ascii_case("theme.wav"))
                .unwrap_or(false)
        }) {
            let theme = tracks.remove(i);
            tracks.insert(0, theme);
        }
        tracks
    }

    fn playlist() -> &'static Mutex<Vec<PathBuf>> {
        PLAYLIST.get_or_init(|| Mutex::new(Vec::new()))
    }

    /// Открывает и запускает трек по номеру. Расширение подсказывает MCI
    /// устройство: wav — waveaudio, mp3 — mpegvideo.
    fn play_track(index: usize) {
        let path = {
            let Ok(list) = playlist().lock() else {
                return;
            };
            match list.get(index) {
                Some(p) => p.clone(),
                None => return,
            }
        };
        send("stop shatmat_music");
        send("close shatmat_music");
        let device = match path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .as_deref()
        {
            Some("mp3") => "mpegvideo",
            _ => "waveaudio",
        };
        let path = path.to_string_lossy().replace('"', "");
        send(&format!(
            "open \"{}\" type {} alias shatmat_music",
            path, device
        ));
        send("setaudio shatmat_music volume to 260");
        // Без repeat: waveaudio не поддерживает этот параметр.
        send("play shatmat_music from 0");
        let last = LAST_TICK.get_or_init(|| Mutex::new(Instant::now()));
        if let Ok(mut t) = last.lock() {
            *t = Instant::now();
        }
    }

    /// Есть ли вообще музыка: если нет, кнопка в настройках не нужна.
    pub fn available() -> bool {
        music_dir().is_some()
    }

    /// Переключить музыку на пак. None — обычная папка music.
    ///
    /// Если музыка играет, плейлист пересобирается и трек запускается из
    /// нового каталога: MCI не умеет менять файл у уже открытого псевдонима,
    /// поэтому канал закрывается и открывается заново.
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

    /// Включает или выключает музыку и запускает плейлист с первого трека.
    pub fn set_enabled(on: bool) {
        ENABLED.store(on, Ordering::Relaxed);
        send("stop shatmat_music");
        send("close shatmat_music");
        if !on {
            return;
        }
        let tracks = build_playlist();
        if tracks.is_empty() {
            return;
        }
        if let Ok(mut list) = playlist().lock() {
            *list = tracks;
        }
        TRACK.store(0, Ordering::Relaxed);
        play_track(0);
    }

    /// Вызывается из кадра: когда трек закончился, запускает следующий.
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
            let len = playlist().lock().map(|l| l.len()).unwrap_or(0);
            if len == 0 {
                return;
            }
            let next = (TRACK.load(Ordering::Relaxed) + 1) % len;
            TRACK.store(next, Ordering::Relaxed);
            play_track(next);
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

#[cfg(test)]
mod tests {
    /// Порядок файлов: числа сравниваются как числа, текст — без регистра.
    #[cfg(windows)]
    #[test]
    fn playlist_order_is_natural() {
        let mut names = vec![
            "10.автор-трек.mp3",
            "2.автор-трек.mp3",
            "1.автор-трек.mp3",
            "theme.wav",
        ];
        names.sort_by(|a, b| super::imp::natural_key(a).cmp(&super::imp::natural_key(b)));
        assert_eq!(
            names,
            vec![
                "1.автор-трек.mp3",
                "2.автор-трек.mp3",
                "10.автор-трек.mp3",
                "theme.wav",
            ]
        );
    }
}
