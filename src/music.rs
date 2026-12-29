//! Фоновая музыка.
//!
//! Играет через MCI отдельным каналом, поэтому короткие звуки ходов её не
//! останавливают. Треки берутся из `music` рядом с программой (папка пака
//! подменяется через `set_music_root`): `theme.wav` — системная тема, всегда
//! первая, затем пользовательские файлы по возрастанию номера в имени
//! (`1.…`, `2.…`, `10.…`), остальные — по естественному порядку.
//! Выключенные треки — с `0` или `-` в начале имени: системная тема
//! поставляется как `-theme.wav`; переименуйте в `theme.wav` — заиграет первой.
//!
//! Все команды MCI выполняет отдельный поток: открытие MP3 у MCI может
//! занимать секунды (DirectShow строит граф), и если делать это в кадре,
//! игра выглядит зависшей. Кадр только ставит задачу и опрашивает статус.
//!
//! Важно: waveaudio-драйвер MCI не понимает `play ... repeat` — команда
//! возвращает ошибку 259 и музыка вообще не стартует. Поэтому включаем
//! обычный `play`, а когда трек заканчивается, `tick` ставит следующий.
//!
//! Все вызовы WinMM обёрнуты в `imp`: на не-Windows остаются заглушки,
//! чтобы остальной код не обрастал `cfg`.

#[cfg(windows)]
mod imp {
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::mpsc::{channel, Sender};
    use std::sync::{Mutex, OnceLock};
    use std::time::Duration;
use web_time::Instant;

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
    /// Очередь в поток музыки: кадр не должен ждать MCI.
    static JOBS: OnceLock<Mutex<Sender<Job>>> = OnceLock::new();
    /// Когда MCI не смог открыть ни одного трека: не спамим его каждые 400 мс.
    static FAILED_AT: OnceLock<Mutex<Option<Instant>>> = OnceLock::new();
    /// Громкость музыки, проценты 0..100 (MCI ждёт 0..1000).
/// Повторять один и тот же трек по кругу (кнопка «повтор» в настройках).
static REPEAT_ONE: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

    static VOLUME: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(12);
    /// Имя текущего трека для подписи в настройках.
    static CURRENT: OnceLock<Mutex<Option<String>>> = OnceLock::new();
    /// Сколько треков в плейлисте (кэш, чтобы не сканировать папку каждый кадр).
    static COUNT: AtomicUsize = AtomicUsize::new(0);

    enum Job {
        Play(usize),
        Stop,
        Volume(u32),
    }

    /// Строка команды в UTF-16 с завершающим нулём — формат WinAPI.
    fn wide(cmd: &str) -> Vec<u16> {
        cmd.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// Отправляет команду MCI, не запрашивая ответ. Возвращает код ошибки.
    fn send_rc(cmd: &str) -> u32 {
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

    fn send(cmd: &str) {
        let _ = send_rc(cmd);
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

    /// Трек выключен: имя начинается с нуля (`0.тема.mp3`, `0 трек.mp3`) или
    /// с дефиса (`-theme.wav`). Так можно убрать трек из плейлиста, не удаляя
    /// файл. Системная `theme.wav` поставляется именно как `-theme.wav`: чтобы
    /// включить тему, достаточно переименовать её в `theme.wav` — она заиграет
    /// первой (или в `1.theme.wav` — тогда пойдёт по номеру).
    pub(super) fn is_disabled_track(path: &Path) -> bool {
        path.file_name()
            .map(|n| {
                let n = n.to_string_lossy();
                n.starts_with('0') || n.starts_with('-')
            })
            .unwrap_or(false)
    }

    /// Имя системной темы — `theme.wav` (в любом регистре).
    fn is_system_theme(path: &Path) -> bool {
        path.file_name()
            .map(|n| n.to_string_lossy().eq_ignore_ascii_case("theme.wav"))
            .unwrap_or(false)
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

    /// Порядок плейлиста: системная `theme.wav` — первой (если включена),
    /// затем пользовательские файлы по возрастанию номера в имени
    /// (`1.…`, `2.…`, `10.…`), остальные — по естественному порядку.
    pub(super) fn order_tracks(mut tracks: Vec<PathBuf>) -> Vec<PathBuf> {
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
        if let Some(pos) = tracks.iter().position(|p| is_system_theme(p)) {
            let theme = tracks.remove(pos);
            tracks.insert(0, theme);
        }
        tracks
    }

    /// Плейлист: все треки папки, кроме выключенных (`0…`, `-…`), в порядке
    /// `order_tracks` (`theme.wav` — первой).
    fn build_playlist() -> Vec<PathBuf> {
        let Some(dir) = music_dir() else {
            return Vec::new();
        };
        let tracks: Vec<PathBuf> = std::fs::read_dir(&dir)
            .map(|rd| {
                rd.flatten()
                    .map(|e| e.path())
                    .filter(|p| p.is_file() && is_track(p) && !is_disabled_track(p))
                    .collect()
            })
            .unwrap_or_default();
        order_tracks(tracks)
    }

    fn playlist() -> &'static Mutex<Vec<PathBuf>> {
        PLAYLIST.get_or_init(|| Mutex::new(Vec::new()))
    }

    /// Готовит трек к воспроизведению.
    ///
    /// MCI не открывает MP3 со встроенной обложкой (ID3v2 APIC): возвращает
    /// ошибку 277 «проблема при инициализации MCI». Поэтому тег ID3v2
    /// срезается в копию рядом с игрой (`music-cache`), и играет уже она.
    /// Копия переиспользуется: имя зависит от пути, размера и времени файла.
    fn prepared_track(path: &Path) -> PathBuf {
        let is_mp3 = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("mp3"))
            .unwrap_or(false);
        if !is_mp3 {
            return path.to_path_buf();
        }
        let Ok(mut file) = std::fs::File::open(path) else {
            return path.to_path_buf();
        };
        use std::io::{Read, Seek, SeekFrom, Write};
        let mut head = [0u8; 10];
        if file.read_exact(&mut head).is_err() || &head[0..3] != b"ID3" {
            return path.to_path_buf();
        }
        let len = ((head[6] as u32 & 0x7F) << 21)
            | ((head[7] as u32 & 0x7F) << 14)
            | ((head[8] as u32 & 0x7F) << 7)
            | (head[9] as u32 & 0x7F);
        let mut skip = (10 + len) as u64;
        if head[5] & 0x10 != 0 {
            skip += 10; // футер ID3v2.4
        }
        let Ok(meta) = std::fs::metadata(path) else {
            return path.to_path_buf();
        };
        if meta.len() <= skip {
            return path.to_path_buf();
        }
        // Кэш лежит рядом с треками: `music/cache`. Так всё, что относится
        // к музыке, собрано в одной папке и не мусорит рядом с exe.
        let cache_dir = path
            .parent()
            .map(|d| d.join("cache"))
            .unwrap_or_else(|| PathBuf::from("cache"));
        let _ = std::fs::create_dir_all(&cache_dir);
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        path.hash(&mut h);
        meta.len().hash(&mut h);
        if let Ok(modified) = meta.modified() {
            if let Ok(d) = modified.duration_since(web_time::UNIX_EPOCH) {
                d.as_secs().hash(&mut h);
            }
        }
        let name = format!("{:016x}.mp3", h.finish());
        let cache = cache_dir.join(name);
        let cache_ok = std::fs::metadata(&cache)
            .map(|m| m.len() == meta.len() - skip)
            .unwrap_or(false);
        if cache_ok {
            return cache;
        }
        if file.seek(SeekFrom::Start(skip)).is_err() {
            return path.to_path_buf();
        }
        let Ok(mut out) = std::fs::File::create(&cache) else {
            return path.to_path_buf();
        };
        let mut buf = [0u8; 64 * 1024];
        loop {
            match file.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    if out.write_all(&buf[..n]).is_err() {
                        let _ = std::fs::remove_file(&cache);
                        return path.to_path_buf();
                    }
                }
                Err(_) => {
                    let _ = std::fs::remove_file(&cache);
                    return path.to_path_buf();
                }
            }
        }
        cache
    }

    /// Открывает и запускает трек по номеру. Расширение подсказывает MCI
    /// устройство: wav — waveaudio, mp3 — mpegvideo.
    ///
    /// Вызывается только из потока музыки: открытие MP3 у MCI может занять
    /// секунды (DirectShow строит граф), и на кадре это выглядело бы как
    /// зависание игры. Возвращает false, если устройство трек не приняло.
    fn play_track(index: usize) -> bool {
        let path = {
            let Ok(list) = playlist().lock() else {
                return false;
            };
            match list.get(index) {
                Some(p) => p.clone(),
                None => return false,
            }
        };
        let path = prepared_track(&path);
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
        let open_rc = send_rc(&format!(
            "open \"{}\" type {} alias shatmat_music",
            path, device
        ));
        if open_rc != 0 {
            return false;
        }
        send(&format!(
            "setaudio shatmat_music volume to {}",
            VOLUME.load(Ordering::Relaxed) * 10
        ));
        // Без repeat: waveaudio не поддерживает этот параметр.
        send("play shatmat_music from 0");
        let last = LAST_TICK.get_or_init(|| Mutex::new(Instant::now()));
        if let Ok(mut t) = last.lock() {
            *t = Instant::now();
        }
        true
    }

    /// Лениво поднимает поток музыки и возвращает очередь к нему.
    ///
    /// Все команды MCI выполняются здесь: драйверы MCI не рассчитаны на
    /// вызовы из разных потоков, поэтому и открытие, и опрос статуса живут
    /// в одном месте, а кадр только кладёт задачи в очередь.
    fn ensure_worker() -> Option<Sender<Job>> {
        if let Some(cell) = JOBS.get() {
            if let Ok(guard) = cell.lock() {
                return Some(guard.clone());
            }
        }
        let (tx, rx) = channel::<Job>();
        let spawned = std::thread::Builder::new()
            .name("shatmat-music".into())
            .spawn(move || {
                let mut current: Option<usize> = None;
                loop {
                    match rx.recv_timeout(Duration::from_millis(500)) {
                        Ok(Job::Play(start)) => {
                            current = play_from(start);
                        }
                        Ok(Job::Stop) => {
                            send("stop shatmat_music");
                            send("close shatmat_music");
                            current = None;
                        }
                        Ok(Job::Volume(pct)) => {
                            VOLUME.store(pct.min(100), Ordering::Relaxed);
                            let _ = send_rc(&format!(
                                "setaudio shatmat_music volume to {}",
                                pct.min(100) * 10
                            ));
                        }
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                            if !ENABLED.load(Ordering::Relaxed) {
                                continue;
                            }
                            if let Some(i) = current {
                                let mode = query("status shatmat_music mode");
                                if mode == "stopped" || mode.is_empty() {
                                    // «Повтор» включён — тот же трек с начала.
                                    let next = if REPEAT_ONE.load(Ordering::Relaxed) {
                                        i
                                    } else {
                                        i + 1
                                    };
                                    current = play_from(next);
                                }
                            } else if let Some(slot) =
                                FAILED_AT.get_or_init(|| Mutex::new(None)).lock().ok()
                            {
                                let retry = match *slot {
                                    Some(at) => at.elapsed() >= Duration::from_secs(5),
                                    None => true,
                                };
                                drop(slot);
                                if retry {
                                    current = play_from(0);
                                }
                            }
                        }
                        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                    }
                }
            });
        if spawned.is_err() {
            return None;
        }
        let cell = JOBS.get_or_init(|| Mutex::new(tx.clone()));
        if let Ok(mut guard) = cell.lock() {
            *guard = tx.clone();
        }
        Some(tx)
    }

    /// Пытается открыть треки начиная с `start`, по кругу. Возвращает номер
    /// удавшегося трека или None, если MCI не принял ни один.
    fn play_from(start: usize) -> Option<usize> {
        let len = playlist().lock().map(|l| l.len()).unwrap_or(0);
        if len == 0 {
            return None;
        }
        let mut idx = start % len;
        for _ in 0..len {
            if play_track(idx) {
                TRACK.store(idx, Ordering::Relaxed);
                if let Ok(mut slot) = CURRENT.get_or_init(|| Mutex::new(None)).lock() {
                    *slot = playlist()
                        .lock()
                        .ok()
                        .and_then(|l| l.get(idx).cloned())
                        .and_then(|p| p.file_stem().map(|n| n.to_string_lossy().into_owned()));
                }
                if let Ok(mut slot) = FAILED_AT.get_or_init(|| Mutex::new(None)).lock() {
                    *slot = None;
                }
                return Some(idx);
            }
            idx = (idx + 1) % len;
        }
        if let Ok(mut slot) = FAILED_AT.get_or_init(|| Mutex::new(None)).lock() {
            *slot = Some(Instant::now());
        }
        None
    }

    /// Ставит трек в поток музыки.
    fn queue(job: Job) {
        let Some(tx) = ensure_worker() else {
            return;
        };
        let _ = tx.send(job);
    }

    /// Есть ли вообще музыка: если нет, кнопка в настройках не нужна.
    pub fn available() -> bool {
        music_dir().is_some()
    }

    /// Громкость музыки в процентах (0..100).
    pub fn volume() -> u32 {
        VOLUME.load(Ordering::Relaxed)
    }

    /// Задаёт громкость музыки: действует сразу и запоминается для новых треков.
    pub fn set_volume(percent: u32) {
        let pct = percent.min(100);
        VOLUME.store(pct, Ordering::Relaxed);
        queue(Job::Volume(pct));
    }

    /// Переключает на следующий трек плейлиста.
    pub fn next() {
        let n = track_count();
        if n == 0 {
            return;
        }
        let cur = TRACK.load(Ordering::Relaxed);
        let next = (cur + 1) % n;
        TRACK.store(next, Ordering::Relaxed);
        queue(Job::Play(next));
    }

    /// Включён ли повтор текущего трека.
    pub fn is_repeat_one() -> bool {
        REPEAT_ONE.load(Ordering::Relaxed)
    }

    /// Включает или выключает повтор текущего трека.
    ///
    /// Трек не перезапускается: он доигрывает и начинается заново, пока
    /// повтор включён. Выключили — после него пойдёт следующий по плейлисту.
    pub fn set_repeat_one(on: bool) {
        REPEAT_ONE.store(on, Ordering::Relaxed);
    }

    /// Сколько треков в плейлисте (с кэшем: папку каждый кадр не сканируем).
    pub fn track_count() -> usize {
        let n = COUNT.load(Ordering::Relaxed);
        if n > 0 {
            return n;
        }
        let tracks = build_playlist().len();
        COUNT.store(tracks, Ordering::Relaxed);
        tracks
    }

    /// Имя трека, который играет сейчас (None — музыка выключена).
    pub fn current_label() -> Option<String> {
        CURRENT.get().and_then(|m| {
            m.lock()
                .ok()
                .and_then(|g| g.as_ref().cloned())
        })
    }

    /// Переключить музыку на пак. None — обычная папка music.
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
        if !on {
            queue(Job::Stop);
            return;
        }
        let tracks = build_playlist();
        COUNT.store(tracks.len(), Ordering::Relaxed);
        if tracks.is_empty() {
            return;
        }
        if let Ok(mut list) = playlist().lock() {
            *list = tracks;
        }
        if let Ok(mut slot) = FAILED_AT.get_or_init(|| Mutex::new(None)).lock() {
            *slot = None;
        }
        if let Ok(mut cur) = CURRENT.get_or_init(|| Mutex::new(None)).lock() {
            *cur = None;
        }
        TRACK.store(0, Ordering::Relaxed);
        queue(Job::Play(0));
    }

    /// Раньше кадр опрашивал MCI и ставил следующий трек. Теперь это делает
    /// поток музыки сам, поэтому функция оставлена пустой: API не меняем,
    /// кадр просто не тратит время на WinAPI.
    pub fn tick() {}

}

#[cfg(windows)]
pub use imp::{
    available, current_label, enabled, is_repeat_one, next, set_enabled, set_music_root,
    set_repeat_one, set_volume,
    tick, track_count, volume,
};

// ---------------------------------------------------------------------------
// WebAudio: фоновая музыка в браузере
// ---------------------------------------------------------------------------

/// Встроенная тема `music/-theme.wav` (синтезирована для проекта, лицензия
/// проекта). На десктопе тема поставляется выключенной (`-theme.wav`), а в
/// web её включает сам игрок в настройках — поэтому файл просто вшит в wasm.
#[cfg(target_arch = "wasm32")]
mod imp_wasm {
    use std::cell::RefCell;
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

    use wasm_bindgen::JsCast;
    use wasm_bindgen_futures::JsFuture;

    const THEME: &[u8] = include_bytes!("../music/-theme.wav");

    static ENABLED: AtomicBool = AtomicBool::new(false);
    /// Громкость музыки, проценты 0..100 (как у MCI на десктопе).
    static VOLUME: AtomicU32 = AtomicU32::new(12);

    thread_local! {
        static CTX: RefCell<Option<web_sys::AudioContext>> = RefCell::new(None);
        static BUF: RefCell<Option<web_sys::AudioBuffer>> = RefCell::new(None);
        static GAIN: RefCell<Option<web_sys::GainNode>> = RefCell::new(None);
        static SOURCE: RefCell<Option<web_sys::AudioBufferSourceNode>> = RefCell::new(None);
        static DECODING: RefCell<bool> = RefCell::new(false);
    }

    fn ctx() -> Option<web_sys::AudioContext> {
        CTX.with(|c| {
            if c.borrow().is_none() {
                if let Ok(cx) = web_sys::AudioContext::new() {
                    *c.borrow_mut() = Some(cx);
                }
            }
            c.borrow().clone()
        })
    }

    fn volume_level() -> f32 {
        (VOLUME.load(Ordering::Relaxed) as f32 / 100.0).clamp(0.0, 1.0)
    }

    /// Декодирует встроенную тему один раз (асинхронно; результат — в BUF).
    fn decode(cx: &web_sys::AudioContext) {
        if BUF.with(|b| b.borrow().is_some()) || DECODING.with(|d| *d.borrow()) {
            return;
        }
        DECODING.with(|d| *d.borrow_mut() = true);
        let arr = js_sys::Uint8Array::from(THEME);
        let ab = arr.buffer();
        if let Ok(promise) = cx.decode_audio_data(&ab) {
            wasm_bindgen_futures::spawn_local(async move {
                if let Ok(v) = JsFuture::from(promise).await {
                    if let Ok(buf) = v.dyn_into::<web_sys::AudioBuffer>() {
                        BUF.with(|b| *b.borrow_mut() = Some(buf));
                    }
                }
                DECODING.with(|d| *d.borrow_mut() = false);
            });
        } else {
            DECODING.with(|d| *d.borrow_mut() = false);
        }
    }

    fn stop_source() {
        SOURCE.with(|s| {
            if let Some(src) = s.borrow_mut().take() {
                let _ = src.stop();
                let _ = src.disconnect();
            }
        });
    }

    /// Запускает трек, если музыка включена, буфер уже декодирован и плеер
    /// ещё не играет. Тема играет по кругу (loop), как повтор на десктопе.
    fn start_if_ready() {
        if !ENABLED.load(Ordering::Relaxed) {
            return;
        }
        let Some(cx) = ctx() else {
            return;
        };
        let _ = cx.resume();
        decode(&cx);
        let Some(buf) = BUF.with(|b| b.borrow().clone()) else {
            return;
        };
        if SOURCE.with(|s| s.borrow().is_some()) {
            return;
        }
        let Ok(src) = cx.create_buffer_source() else {
            return;
        };
        src.set_buffer(Some(&buf));
        src.set_loop(true);
        if let Ok(gain) = cx.create_gain() {
            gain.gain().set_value(volume_level());
            let _ = src.connect_with_audio_node(gain.as_ref());
            let _ = gain.connect_with_audio_node(cx.destination().as_ref());
            GAIN.with(|g| *g.borrow_mut() = Some(gain));
        } else {
            let _ = src.connect_with_audio_node(cx.destination().as_ref());
        }
        let _ = src.start();
        SOURCE.with(|s| *s.borrow_mut() = Some(src));
    }

    pub fn available() -> bool {
        true
    }
    pub fn enabled() -> bool {
        ENABLED.load(Ordering::Relaxed)
    }
    pub fn set_enabled(on: bool) {
        ENABLED.store(on, Ordering::Relaxed);
        if on {
            start_if_ready();
        } else {
            stop_source();
        }
    }
    pub fn volume() -> u32 {
        VOLUME.load(Ordering::Relaxed)
    }
    pub fn set_volume(percent: u32) {
        VOLUME.store(percent.min(100), Ordering::Relaxed);
        let v = volume_level();
        GAIN.with(|g| {
            if let Some(gain) = g.borrow().as_ref() {
                gain.gain().set_value(v);
            }
        });
    }
    pub fn next() {}
    /// В web один трек, он всегда играет по кругу — кнопка «повтор» активна.
    pub fn is_repeat_one() -> bool {
        true
    }
    pub fn set_repeat_one(_on: bool) {}
    pub fn track_count() -> usize {
        1
    }
    pub fn current_label() -> Option<String> {
        if enabled() {
            Some(crate::i18n::tr("Тема ShatMat").to_string())
        } else {
            None
        }
    }
    pub fn set_music_root(_dir: Option<std::path::PathBuf>) {}
    /// Вызывается каждый кадр: после первого жеста пользователя браузер
    /// разрешает звук — будим контекст и запускаем трек, если он включён
    /// (например, настройка сохранилась с прошлого запуска).
    pub fn tick() {
        if !ENABLED.load(Ordering::Relaxed) {
            return;
        }
        if let Some(cx) = ctx() {
            if cx.state() == web_sys::AudioContextState::Suspended {
                let _ = cx.resume();
            } else {
                start_if_ready();
            }
        }
    }
}

#[cfg(target_arch = "wasm32")]
pub use imp_wasm::{
    available, current_label, enabled, is_repeat_one, next, set_enabled, set_music_root,
    set_repeat_one, set_volume, tick, track_count, volume,
};

/// Корень музыки на не-Windows не используется.
#[cfg(not(any(windows, target_arch = "wasm32")))]
pub fn set_music_root(_dir: Option<std::path::PathBuf>) {}

/// Музыки нет: на не-Windows MCI недоступен.
#[cfg(not(any(windows, target_arch = "wasm32")))]
pub fn available() -> bool {
    false
}

/// Музыка всегда выключена на не-Windows.
#[cfg(not(any(windows, target_arch = "wasm32")))]
pub fn enabled() -> bool {
    false
}

/// Включение музыки ничего не делает на не-Windows.
#[cfg(not(any(windows, target_arch = "wasm32")))]
pub fn set_enabled(_on: bool) {}


/// Музыки нет: громкость некуда применять.
#[cfg(not(any(windows, target_arch = "wasm32")))]
pub fn volume() -> u32 {
    0
}

/// Заглушка для не-Windows.
#[cfg(not(any(windows, target_arch = "wasm32")))]
pub fn set_volume(_percent: u32) {}

/// Заглушка для не-Windows.
#[cfg(not(any(windows, target_arch = "wasm32")))]
pub fn next() {}

/// Заглушка для не-Windows.
#[cfg(not(any(windows, target_arch = "wasm32")))]
pub fn is_repeat_one() -> bool {
    false
}

/// Заглушка для не-Windows.
#[cfg(not(any(windows, target_arch = "wasm32")))]
pub fn set_repeat_one(_on: bool) {}

/// Заглушка для не-Windows.
#[cfg(not(any(windows, target_arch = "wasm32")))]
pub fn track_count() -> usize {
    0
}

/// Заглушка для не-Windows.
#[cfg(not(any(windows, target_arch = "wasm32")))]
pub fn current_label() -> Option<String> {
    None
}

/// Перезапуск трека не нужен: музыки нет.
#[cfg(not(any(windows, target_arch = "wasm32")))]
pub fn tick() {}

#[cfg(test)]
mod tests {
    /// Порядок файлов: числа сравниваются как числа, текст — без регистра.
    #[cfg(windows)]
    #[test]
    fn zero_and_minus_prefixed_tracks_are_disabled() {
        use std::path::Path;
        use super::imp::is_disabled_track;
        assert!(is_disabled_track(Path::new("0.theme.wav")), "0.тема выключается");
        assert!(is_disabled_track(Path::new("0 трек.mp3")), "0 с пробелом тоже");
        assert!(is_disabled_track(Path::new("-theme.wav")), "тема поставляется выключенной");
        assert!(!is_disabled_track(Path::new("theme.wav")), "переименованная тема играет");
        assert!(!is_disabled_track(Path::new("1.Irezumi - Broken.mp3")), "дефис в середине имени не мешает");
        assert!(!is_disabled_track(Path::new("10.трек.mp3")));
        assert!(!is_disabled_track(Path::new("1.theme.wav")), "переименованная тема играет");
    }

    /// Включённая системная тема (`theme.wav`) встаёт первой, даже если
    /// пользовательские треки пронумерованы; без неё — обычный порядок.
    #[test]
    fn enabled_theme_plays_first() {
        use std::path::PathBuf;
        let ordered = super::imp::order_tracks(vec![
            PathBuf::from("music/1.Irezumi - Broken.mp3"),
            PathBuf::from("music/theme.wav"),
            PathBuf::from("music/2.Dead Melodies.mp3"),
        ]);
        assert_eq!(ordered[0], PathBuf::from("music/theme.wav"), "тема — первой");
        assert_eq!(ordered[1], PathBuf::from("music/1.Irezumi - Broken.mp3"));
        assert_eq!(ordered[2], PathBuf::from("music/2.Dead Melodies.mp3"));
        let plain = super::imp::order_tracks(vec![
            PathBuf::from("music/2.Dead Melodies.mp3"),
            PathBuf::from("music/1.Irezumi - Broken.mp3"),
        ]);
        assert_eq!(plain[0], PathBuf::from("music/1.Irezumi - Broken.mp3"));
    }

    #[test]
    fn playlist_order_is_natural() {
        let mut names = vec![
            "10.автор-трек.mp3",
            "2.автор-трек.mp3",
            "theme.wav",
            "1.автор-трек.mp3",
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

#[cfg(test)]
mod default_state_tests {
    #[test]
    fn music_is_disabled_by_default() {
        assert!(!super::enabled(), "музыка по умолчанию выключена");
    }
}
