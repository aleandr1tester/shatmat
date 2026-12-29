//! Короткие звуки игры.
//!
//! Два источника звука:
//! - **встроенные (по умолчанию)** — вшиты в бинарник: ход и взятие — новые
//!   записи CC0 (`sounds/builtin/{move,capture}.wav`, JJTaynos/Freesound),
//!   сумерки и победа синтезируются кодом (`src/sound.rs`);
//! - **из папки `sounds`** — старые звуки по умолчанию (синтезированные) и
//!   любые пользовательские `move`, `capture`, `twilight`, `win` (WAV/MP3):
//!   играют, когда в настройках выбран источник «Из папки sounds» (или такой
//!   файл подложен в папку выбранного пака).
//!
//! Два движка намеренно разделены:
//! - короткие звуки (ход, взятие, победа) — через `PlaySound`, асинхронно,
//!   без канала: они не должны мешать друг другу;
//! - сумерки — через отдельный MCI-канал, потому что звук длинный и его
//!   нельзя обрывать коротким «тыком».
//!
//! Встроенные сумерки/победа синтезируются в PCM 16 бит / моно / 22,05 кГц —
//! тот же формат, в который приводится любой пользовательский файл (включая
//! MP3). Благодаря этому `PlaySound` играет всё одинаково и не зависит от
//! кодеков системы.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

/// Выключены ли эффекты. Атомарный флаг, потому что читается из потока
/// отрисовки, а переключается из настроек.
static ENABLED: AtomicBool = AtomicBool::new(true);
/// Разрешено ли играть файлы из `sounds` вместо встроенных звуков.
/// По умолчанию **false** — играют встроенные (новые CC0-записи хода/взятия);
/// «Из папки sounds» включает игрок в настройках.
static USE_FILES: AtomicBool = AtomicBool::new(false);
/// Громкость эффектов, проценты 0..100 (100 — как раньше).
static VOLUME: AtomicU32 = AtomicU32::new(21);

/// Громкость эффектов в процентах (0..100).
pub fn volume() -> u32 {
    VOLUME.load(Ordering::Relaxed)
}

/// Задаёт громкость эффектов; действует сразу, без перезапуска файлов.
pub fn set_volume(percent: u32) {
    VOLUME.store(percent.min(100), Ordering::Relaxed);
}

/// Включает или выключает звуковые эффекты (музыка управляется отдельно).
pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
    if !on {
        stop();
    }
}

/// Включены ли звуковые эффекты.
pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// true — сначала пробовать файлы из `sounds`, false — только встроенные.
pub fn set_use_files(on: bool) {
    USE_FILES.store(on, Ordering::Relaxed);
}

/// Используются ли пользовательские файлы из `sounds`.
pub fn use_files() -> bool {
    USE_FILES.load(Ordering::Relaxed)
}

/// Останавливает всё, что звучит: общий канал PlaySound и канал сумерек.
fn stop() {
    #[cfg(windows)]
    imp::stop();
    #[cfg(target_arch = "wasm32")]
    imp_wasm::stop();
}

#[cfg(windows)]
mod imp {
    use std::collections::HashMap;
    use std::os::windows::ffi::OsStrExt;
    use std::path::{Path, PathBuf};
    use std::sync::{Mutex, OnceLock};
    use std::time::Duration;
use web_time::Instant;

    #[link(name = "winmm")]
    extern "system" {
        fn PlaySoundW(sound: *const u16, module: *mut core::ffi::c_void, flags: u32) -> i32;
        fn mciSendStringW(
            cmd: *const u16,
            ret: *mut u16,
            ret_len: u32,
            hwnd: *mut core::ffi::c_void,
        ) -> u32;
    }

    const SND_ASYNC: u32 = 0x0001;
    const SND_NODEFAULT: u32 = 0x0002;
    const SND_MEMORY: u32 = 0x0004;
    const SND_FILENAME: u32 = 0x0008;
    // SND_LOOP намеренно не используем: каждый звук играет один раз.

    /// Частота дискретизации всех звуков: встроенных и приведённых
    /// пользовательских. Одна на всех — чтобы микширование не расходилось.
    const RATE: u32 = 22_050;
    /// Длительность встроенного звука сумерек, секунды.
    const TWILIGHT_SECS: f32 = 1.6;
    /// Имена пользовательских звуков: сначала ищется `.wav`, затем `.mp3`.
    const MOVE_FILE: &str = "move";
    const CAPTURE_FILE: &str = "capture";
    const TWILIGHT_FILE: &str = "twilight";
    const WIN_FILE: &str = "win";

    static MOVE_WAV: OnceLock<Vec<u8>> = OnceLock::new();
    static CAPTURE_WAV: OnceLock<Vec<u8>> = OnceLock::new();
    static TWILIGHT_WAV: OnceLock<Vec<u8>> = OnceLock::new();
    static TWILIGHT_LAST: OnceLock<Mutex<Option<(Instant, Duration)>>> = OnceLock::new();
    static FILE_WAVS: OnceLock<Mutex<HashMap<String, Vec<u8>>>> = OnceLock::new();
    static WIN_WAV: OnceLock<Vec<u8>> = OnceLock::new();
    /// Каталог звуков выбранного пака (None — стандартная папка sounds).
    static SOUNDS_ROOT: OnceLock<Mutex<Option<PathBuf>>> = OnceLock::new();

    /// Алиас отдельного MCI-канала для сумерек. Он не пересекается с PlaySound,
    /// поэтому звук хода или взятия не обрывает длинную «музыку» перехода.
    const TWILIGHT_ALIAS: &str = "shatmat_twilight";

    /// Строка команды MCI в UTF-16 с завершающим нулём.
    fn wide(cmd: &str) -> Vec<u16> {
        cmd.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// Отправляет команду MCI без запроса ответа. Возвращает код ошибки.
    fn mci(cmd: &str) -> u32 {
        let cmd = wide(cmd);
        unsafe { mciSendStringW(cmd.as_ptr(), std::ptr::null_mut(), 0, std::ptr::null_mut()) }
    }

    /// Переключить каталог звуков на пак. None — обычная папка sounds.
    pub fn set_sounds_root(dir: Option<PathBuf>) {
        let cell = SOUNDS_ROOT.get_or_init(|| Mutex::new(None));
        if let Ok(mut guard) = cell.lock() {
            *guard = dir;
        }
        // Кэш декодированных файлов привязан к путям — сбрасываем.
        if let Some(cache) = FILE_WAVS.get() {
            if let Ok(mut guard) = cache.lock() {
                guard.clear();
            }
        }
    }

    /// Короткий одиночный «тык» — фигуру поставили (встроенная запись CC0).
    pub fn piece_move() {
        play(MOVE_FILE, &MOVE_WAV, builtin_move_wav);
    }

    /// Низкий удар при взятии (встроенная запись CC0).
    pub fn capture() {
        play(CAPTURE_FILE, &CAPTURE_WAV, builtin_capture_wav);
    }

    /// Короткая фанфара в конце партии.
    pub fn win() {
        play(WIN_FILE, &WIN_WAV, || wav_bytes(&win_samples()));
    }

    /// Долгий шум-волна при сумерках.
    pub fn twilight() {
        // Не перезапускаем длинный звук, пока он ещё играет: иначе при
        // быстрой смене фаз он звучал бы повторно.
        let duration = match user_sound_path(&sounds_dir(), TWILIGHT_FILE) {
            Some((path, is_mp3)) => {
                prepare_user_sound(&path, is_mp3).unwrap_or_else(|| Duration::from_secs(2))
            }
            None => Duration::from_secs_f32(TWILIGHT_SECS),
        };
        let last = TWILIGHT_LAST.get_or_init(|| Mutex::new(None));
        let mut guard = last.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((at, d)) = *guard {
            if at.elapsed() < d {
                return;
            }
        }
        *guard = Some((Instant::now(), duration));
        drop(guard);
        // Сумерки играют на своём MCI-канале, а ход/взятие — через PlaySound:
        // так короткий звук не обрывает длинную музыку перехода.
        if !play_twilight_channel() {
            play(TWILIGHT_FILE, &TWILIGHT_WAV, || wav_bytes(&twilight_samples()));
        }
    }

    /// Пробует проиграть сумерки отдельным каналом. Возвращает false, если
    /// MCI не смог открыть файл — тогда вызывающий сыграет встроенный звук.
    fn play_twilight_channel() -> bool {
        let Some((path, is_mp3)) = user_sound_path(&sounds_dir(), TWILIGHT_FILE) else {
            return false;
        };
        let play_path = if is_mp3 {
            // MP3 MCI играет напрямую устройством mpegvideo.
            path
        } else {
            // WAV: убираем loop-метаданные (smpl/inst); если файл уже чистый,
            // играем его как есть.
            let Ok(raw) = std::fs::read(&path) else {
                return false;
            };
            let Some(clean) = sanitize_wav(&raw) else {
                return false;
            };
            if clean.len() == raw.len() && clean == raw {
                path
            } else {
                let temp = std::env::temp_dir().join("shatmat_twilight_play.wav");
                if std::fs::write(&temp, &clean).is_err() {
                    return false;
                }
                temp
            }
        };
        let kind = if is_mp3 { "mpegvideo" } else { "waveaudio" };
        let _ = mci(&format!("close {TWILIGHT_ALIAS}"));
        let cmd = format!(
            "open \"{}\" type {} alias {}",
            play_path.to_string_lossy().replace('"', ""),
            kind,
            TWILIGHT_ALIAS
        );
        if mci(&cmd) != 0 {
            return false;
        }
        let _ = mci(&format!(
            "setaudio {TWILIGHT_ALIAS} volume to {}",
            super::volume() * 10
        ));
        if mci(&format!("play {TWILIGHT_ALIAS} from 0")) != 0 {
            let _ = mci(&format!("close {TWILIGHT_ALIAS}"));
            return false;
        }
        true
    }

    /// Декодирует пользовательский звук один раз и кладёт в кэш.
    /// Возвращает длительность готового WAV.
    fn prepare_user_sound(path: &Path, is_mp3: bool) -> Option<Duration> {
        let key = path.to_string_lossy().to_string();
        let files = FILE_WAVS.get_or_init(|| Mutex::new(HashMap::new()));
        {
            let guard = files.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(bytes) = guard.get(&key) {
                return wav_duration(bytes);
            }
        }
        let raw = std::fs::read(path).ok()?;
        let clean = if is_mp3 {
            mp3_to_wav(&raw)
        } else {
            sanitize_wav(&raw)
        }?;
        let duration = wav_duration(&clean);
        let mut guard = files.lock().unwrap_or_else(|e| e.into_inner());
        guard.insert(key, clean);
        duration
    }

    /// Проигрывает звук: пользовательский файл, если он есть, иначе встроенный.
    ///
    /// Порядок решений:
    /// 1. Звук выключен — молчим.
    /// 2. Разрешены файлы и в `sounds` есть подходящий — играем его из памяти.
    ///    Из памяти, а не по имени, специально: так `PlaySound` не может
    ///    зациклить файл по метаданным smpl/inst.
    /// 3. Файл не разобрался как WAV — один раз пробуем отдать его системе
    ///    как есть (вдруг это не RIFF, а что-то, что Windows понимает).
    /// 4. Ничего не вышло — играем встроенный звук, синтезированный один раз
    ///    и закэшированный в `cache`.
    fn play(file: &str, cache: &'static OnceLock<Vec<u8>>, builtin: fn() -> Vec<u8>) {
        if !super::enabled() {
            return;
        }
        if super::use_files() {
            if let Some((path, is_mp3)) = user_sound_path(&sounds_dir(), file) {
                let key = path.to_string_lossy().to_string();
                let files = FILE_WAVS.get_or_init(|| Mutex::new(HashMap::new()));
                {
                    let guard = files.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(bytes) = guard.get(&key) {
                        play_memory(bytes);
                        return;
                    }
                }
                // Играем пользовательский файл из памяти, а не по имени: так
                // PlaySound не может зациклить файл по loop-метаданным WAV.
                if let Ok(raw) = std::fs::read(&path) {
                    let wav = if is_mp3 {
                        // MP3 декодируется в WAV в памяти: PlaySound играет
                        // только PCM, зато формат файла не важен пользователю.
                        mp3_to_wav(&raw)
                    } else {
                        sanitize_wav(&raw)
                    };
                    if let Some(clean) = wav {
                        let mut guard = files.lock().unwrap_or_else(|e| e.into_inner());
                        guard.insert(key.clone(), clean);
                        if let Some(bytes) = guard.get(&key) {
                            play_memory(bytes);
                        }
                        return;
                    }
                }
                if !is_mp3 {
                    // Если это не RIFF/WAV, всё равно пробуем как файл — один раз.
                    let wide: Vec<u16> = path
                        .as_os_str()
                        .encode_wide()
                        .chain(std::iter::once(0))
                        .collect();
                    unsafe {
                        PlaySoundW(
                            wide.as_ptr(),
                            core::ptr::null_mut(),
                            SND_FILENAME | SND_ASYNC | SND_NODEFAULT,
                        );
                    }
                    return;
                }
                // MP3 не декодировался — ниже сыграем встроенный звук.
            }
        }
        let wav = cache.get_or_init(builtin);
        play_memory(wav);
    }

    /// Встроенные (по умолчанию) звуки хода и взятия — новые записи CC0
    /// (JJTaynos / Freesound «Chess Pieces Move (Close)»), вшиты в бинарник.
    /// Старые звуки по умолчанию лежат в папке `sounds/` и играют при выборе
    /// источника «Из папки sounds».
    fn builtin_move_wav() -> Vec<u8> {
        include_bytes!("../sounds/builtin/move.wav").to_vec()
    }
    fn builtin_capture_wav() -> Vec<u8> {
        include_bytes!("../sounds/builtin/capture.wav").to_vec()
    }

    /// Играет PCM прямо из памяти — без файла и без его метаданных.
    ///
    /// Громкость применяется здесь: масштабируем сэмплы в копии WAV. Звуки
    /// короткие (до 1,6 с), поэтому копия дешевле пересборки кэшей на каждый
    /// сдвиг ползунка.
    fn play_memory(bytes: &[u8]) {
        let vol = super::volume();
        if vol >= 100 {
            unsafe {
                PlaySoundW(
                    bytes.as_ptr() as *const u16,
                    core::ptr::null_mut(),
                    SND_MEMORY | SND_ASYNC | SND_NODEFAULT,
                );
            }
            return;
        }
        let Some(scaled) = scaled_wav(bytes, vol) else {
            return;
        };
        unsafe {
            PlaySoundW(
                scaled.as_ptr() as *const u16,
                core::ptr::null_mut(),
                SND_MEMORY | SND_ASYNC | SND_NODEFAULT,
            );
        }
    }

    /// Копия WAV с уменьшенной громкостью: находим `data`, масштабируем i16.
    fn scaled_wav(bytes: &[u8], percent: u32) -> Option<Vec<u8>> {
        if bytes.len() < 44 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
            return None;
        }
        let mut pos = 12;
        let mut data_at = None;
        let mut data_len = 0usize;
        while pos + 8 <= bytes.len() {
            let id = &bytes[pos..pos + 4];
            let size = u32::from_le_bytes(bytes[pos + 4..pos + 8].try_into().ok()?) as usize;
            if id == b"data" {
                data_at = Some(pos + 8);
                data_len = size.min(bytes.len() - (pos + 8));
                break;
            }
            pos += 8 + size + (size & 1);
        }
        let start = data_at?;
        let gain = (percent as f32 / 100.0).clamp(0.0, 1.0);
        let mut out = bytes.to_vec();
        let mut i = start;
        while i + 2 <= start + data_len {
            let s = i16::from_le_bytes([out[i], out[i + 1]]) as f32 * gain;
            let v = s.clamp(i16::MIN as f32, i16::MAX as f32) as i16;
            out[i..i + 2].copy_from_slice(&v.to_le_bytes());
            i += 2;
        }
        Some(out)
    }

    /// Убирает из WAV chunk'и smpl/inst с точками цикла, чтобы файл
    /// гарантированно играл один раз, как встроенный звук.
    fn sanitize_wav(bytes: &[u8]) -> Option<Vec<u8>> {
        if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
            return None;
        }
        let mut out = Vec::with_capacity(bytes.len());
        out.extend_from_slice(&bytes[0..12]);
        let mut pos = 12;
        while pos + 8 <= bytes.len() {
            let id = &bytes[pos..pos + 4];
            let size = u32::from_le_bytes(bytes[pos + 4..pos + 8].try_into().ok()?) as usize;
            let end = pos + 8 + size;
            if end > bytes.len() {
                break;
            }
            if id != b"smpl" && id != b"inst" {
                out.extend_from_slice(&bytes[pos..end]);
                if size & 1 == 1 && end < bytes.len() {
                    out.push(bytes[end]);
                }
            }
            pos = end + (size & 1);
        }
        if out.len() < 12 {
            return None;
        }
        let riff_size = (out.len() - 8) as u32;
        out[4..8].copy_from_slice(&riff_size.to_le_bytes());
        Some(out)
    }

    /// Ищет пользовательский звук: сначала `.mp3`, затем `.wav` с тем же именем.
    /// MP3 в приоритете, иначе стандартный `move.wav` всегда перекрывал бы
    /// пользовательский `move.mp3`.
    /// Возвращает путь и признак «это MP3».
    fn user_sound_path(dir: &Path, name: &str) -> Option<(PathBuf, bool)> {
        let mp3 = dir.join(format!("{name}.mp3"));
        if mp3.is_file() {
            return Some((mp3, true));
        }
        let wav = dir.join(format!("{name}.wav"));
        if wav.is_file() {
            return Some((wav, false));
        }
        None
    }

    /// Отрезает ID3v2-тег в начале и ID3v1-тег в конце файла.
    /// puremp3 ищет кадры с первого байта, а в тегах встречаются байты 0xFF,
    /// похожие на синхрослово, — из-за них декодер может «сломаться» на теге.
    fn strip_id3(raw: &[u8]) -> &[u8] {
        let mut start = 0usize;
        if raw.len() >= 10 && &raw[0..3] == b"ID3" {
            let size = ((raw[6] as usize & 0x7f) << 21)
                | ((raw[7] as usize & 0x7f) << 14)
                | ((raw[8] as usize & 0x7f) << 7)
                | (raw[9] as usize & 0x7f);
            let mut skip = 10 + size;
            if raw[5] & 0x10 != 0 {
                skip += 10; // футер ID3v2.4
            }
            start = skip.min(raw.len());
        }
        let mut end = raw.len();
        if end >= 128 && &raw[end - 128..end - 125] == b"TAG" {
            end -= 128;
        }
        if start < end {
            &raw[start..end]
        } else {
            raw
        }
    }

    /// Декодирует MP3 в WAV 16-бит/моно/22,05 кГц — тот же формат, что у
    /// встроенных звуков и у пользовательских WAV. Так PlaySound может играть
    /// любой пользовательский файл, независимо от исходного формата.
    fn mp3_to_wav(raw: &[u8]) -> Option<Vec<u8>> {
        let raw = strip_id3(raw);
        let (header, frames) = puremp3::read_mp3(raw).ok()?;
        let src_rate = header.sample_rate.hz().max(1) as f32;
        let step = src_rate / RATE as f32;
        let mut mono: Vec<f32> = Vec::new();
        for (l, r) in frames {
            mono.push((l + r) * 0.5);
        }
        if mono.is_empty() {
            return None;
        }
        let out_len = ((mono.len() as f32) / step).ceil() as usize;
        let mut out: Vec<i16> = Vec::with_capacity(out_len);
        for i in 0..out_len {
            let pos = i as f32 * step;
            let idx = pos.floor() as usize;
            let frac = pos - idx as f32;
            let a = mono.get(idx).copied().unwrap_or(0.0);
            let b = mono.get(idx + 1).copied().unwrap_or(a);
            let s = a + (b - a) * frac;
            out.push((s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16);
        }
        Some(wav_bytes(&out))
    }

    /// Останавливает текущий звук (при выключении эффектов).
    pub fn stop() {
        unsafe {
            PlaySoundW(core::ptr::null(), core::ptr::null_mut(), 0);
        }
        let _ = mci(&format!("close {TWILIGHT_ALIAS}"));
    }

    /// Создаёт папку `sounds` и недостающие стандартные файлы.
    ///
    /// Это **старые** звуки по умолчанию (синтезированные): они играют при
    /// выборе источника «Из папки sounds» и служат образцом для замены.
    /// Встроенные (новые CC0) лежат в бинарнике и не зависят от папки.
    /// Существующие файлы не трогаются — это может быть пользовательская замена.
    pub fn prepare() {
        let dir = sounds_dir();
        let _ = std::fs::create_dir_all(&dir);
        write_missing(&dir, MOVE_FILE, &move_samples());
        write_missing(&dir, CAPTURE_FILE, &capture_samples());
        write_missing(&dir, TWILIGHT_FILE, &twilight_samples());
        write_missing(&dir, WIN_FILE, &win_samples());
    }

    /// Записывает все стандартные звуки «из папки» (старые синтезированные,
    /// для сборки релиза).
    ///
    /// В отличие от `prepare`, перезаписывает файлы: при сборке дистрибутива
    /// нужны именно свежие версии.
    pub fn write_defaults(dir: &Path) {
        let _ = std::fs::create_dir_all(dir);
        let _ = std::fs::write(dir.join("move.wav"), wav_bytes(&move_samples()));
        let _ = std::fs::write(dir.join("capture.wav"), wav_bytes(&capture_samples()));
        let _ = std::fs::write(dir.join("twilight.wav"), wav_bytes(&twilight_samples()));
        let _ = std::fs::write(dir.join("win.wav"), wav_bytes(&win_samples()));
    }

    /// Пишет стандартный звук, только если его ещё нет.
    ///
    /// Если рядом лежит `name.mp3`, WAV не создаётся вовсе: иначе штатный
    /// файл перекрыл бы пользовательский MP3, потому что при равных именах
    /// MP3 проверяется первым.
    fn write_missing(dir: &Path, name: &str, samples: &[i16]) {
        // Если пользователь положил MP3 с тем же именем, стандартный WAV
        // не создаём: иначе он перекрыл бы пользовательский звук.
        if dir.join(format!("{name}.mp3")).exists() {
            return;
        }
        let path = dir.join(format!("{name}.wav"));
        if !path.exists() {
            let _ = std::fs::write(path, wav_bytes(samples));
        }
    }

    /// Каталог звуков: каталог пака, затем `sounds` рядом с exe,
    /// затем относительный `sounds`.
    ///
    /// Папка рядом с exe создаётся при первом обращении, поэтому `prepare`
    /// не обязателен — он нужен только чтобы сразу заполнить её файлами.
    fn sounds_dir() -> PathBuf {
        if let Some(cell) = SOUNDS_ROOT.get() {
            if let Ok(guard) = cell.lock() {
                if let Some(dir) = guard.as_ref() {
                    return dir.clone();
                }
            }
        }
        if let Some(dir) = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|p| p.to_path_buf()))
        {
            let p = dir.join("sounds");
            if p.is_dir() || std::fs::create_dir_all(&p).is_ok() {
                return p;
            }
        }
        PathBuf::from("sounds")
    }

    /// Длительность WAV по заголовку: `data` делим на `byte rate`.
    ///
    /// Читается вручную, без библиотек: нужны только два chunk'а — `fmt `
    /// с байтовой скоростью и `data` с длиной. Если `fmt ` идёт после
    /// `data` (так тоже бывает), функция вернёт None — такие файлы просто
    /// не участвуют в защите от повторного запуска сумерек.
    fn wav_duration(wav: &[u8]) -> Option<Duration> {
        if wav.len() < 12 || &wav[0..4] != b"RIFF" || &wav[8..12] != b"WAVE" {
            return None;
        }
        let mut pos = 12;
        let mut byte_rate = None;
        while pos + 8 <= wav.len() {
            let id = &wav[pos..pos + 4];
            let size = u32::from_le_bytes(wav[pos + 4..pos + 8].try_into().ok()?) as usize;
            let body = pos + 8;
            if id == b"fmt " && size >= 12 && body + 12 <= wav.len() {
                byte_rate = Some(u32::from_le_bytes(
                    wav[body + 8..body + 12].try_into().ok()?,
                ));
            } else if id == b"data" {
                if let Some(br) = byte_rate {
                    if br > 0 {
                        return Some(Duration::from_secs_f32(size as f32 / br as f32));
                    }
                }
                return None;
            }
            pos = body + size + (size & 1);
        }
        None
    }

    /// Собирает WAV-файл из сэмплов вручную: 44-байтная шапка PCM
    /// (RIFF/fmt /data) плюс сами сэмплы little-endian.
    ///
    /// Формат фиксирован: 16 бит, моно, `RATE`. Такой файл понимает
    /// `PlaySound` без каких-либо кодеков.
    fn wav_bytes(samples: &[i16]) -> Vec<u8> {
        let data_len = (samples.len() * 2) as u32;
        let mut out = Vec::with_capacity(44 + data_len as usize);
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&(36 + data_len).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes()); // PCM
        out.extend_from_slice(&1u16.to_le_bytes()); // mono
        out.extend_from_slice(&RATE.to_le_bytes());
        out.extend_from_slice(&(RATE * 2).to_le_bytes()); // byte rate
        out.extend_from_slice(&2u16.to_le_bytes()); // block align
        out.extend_from_slice(&16u16.to_le_bytes()); // bits
        out.extend_from_slice(b"data");
        out.extend_from_slice(&data_len.to_le_bytes());
        for s in samples {
            out.extend_from_slice(&s.to_le_bytes());
        }
        out
    }

    fn move_samples() -> Vec<i16> {
        // 32 мс: щелчок + короткий тон с быстрым затуханием.
        let dur = 0.032f32;
        let n = (RATE as f32 * dur) as usize;
        let mut v = Vec::with_capacity(n);
        for i in 0..n {
            let t = i as f32 / RATE as f32;
            let p = t / dur;
            let click = if p < 0.18 {
                let x = ((i * 1_103_515_245 + 12_345) & 0x7fff) as f32 / 32767.0;
                (x * 2.0 - 1.0) * (1.0 - p / 0.18) * 0.55
            } else {
                0.0
            };
            let tone = (t * 1_150.0 * std::f32::consts::TAU).sin() * (-t * 95.0).exp() * 0.38;
            v.push(((click + tone).clamp(-1.0, 1.0) * i16::MAX as f32) as i16);
        }
        v
    }

    fn capture_samples() -> Vec<i16> {
        let dur = 0.16f32;
        let n = (RATE as f32 * dur) as usize;
        let mut v = Vec::with_capacity(n);
        let mut noise = 0x1234_5678u32;
        for i in 0..n {
            let t = i as f32 / RATE as f32;
            let p = t / dur;
            let freq = 190.0 - 90.0 * p;
            let env = (1.0 - p).powf(1.5);
            let thud = (t * freq * std::f32::consts::TAU).sin() * env * 0.42;
            noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let nz = ((noise >> 16) as f32 / 32768.0) - 1.0;
            let click = if p < 0.08 {
                nz * (1.0 - p / 0.08) * 0.30
            } else {
                0.0
            };
            v.push(((thud + click).clamp(-1.0, 1.0) * i16::MAX as f32) as i16);
        }
        v
    }

    /// 0,5 с: два тона вверх — «партия закончена». Файл win.* важнее.
    fn win_samples() -> Vec<i16> {
        let dur = 0.5f32;
        let n = (RATE as f32 * dur) as usize;
        let mut v = Vec::with_capacity(n);
        let tau = std::f32::consts::TAU;
        for i in 0..n {
            let t = i as f32 / RATE as f32;
            let p = t / dur;
            let (f1, f2) = if p < 0.45 {
                (523.25, 659.25)
            } else {
                (783.99, 1046.50)
            };
            let env = (1.0 - p).powf(1.2);
            let tone = ((t * f1 * tau).sin() * 0.34 + (t * f2 * tau).sin() * 0.20) * env;
            v.push(((tone.clamp(-1.0, 1.0)) * i16::MAX as f32) as i16);
        }
        v
    }

    fn twilight_samples() -> Vec<i16> {
        // 1,6 с: нарастающая и стихающая шумовая волна с низким гулом.
        // Белый шум сглаживается однополюсным фильтром (lp += (white - lp)*0.025),
        // получается глухой «ветер»; огибающая — половина синуса, поэтому
        // звук плавно нарастает и уходит в тишину без щелчка.
        let dur = TWILIGHT_SECS;
        let n = (RATE as f32 * dur) as usize;
        let mut v = Vec::with_capacity(n);
        let mut noise = 0x9E37_79B9_7F4A_7C15u64;
        let mut lp = 0.0f32;
        for i in 0..n {
            let t = i as f32 / RATE as f32;
            let p = t / dur;
            noise = noise
                .wrapping_mul(636_413_622_384_679_3005)
                .wrapping_add(1_442_695_040_888_963_407);
            let white = ((noise >> 33) as f32 / 2_147_483_648.0) - 1.0;
            lp += (white - lp) * 0.025;
            let swell = (std::f32::consts::PI * p).sin().powf(1.3);
            let gust = 0.65 + 0.35 * (t * 2.1).sin();
            let low = (t * 65.0 * std::f32::consts::TAU).sin() * 0.14 * swell;
            let s = (lp * 2.6 * swell * gust + low) * 0.9;
            v.push((s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16);
        }
        v
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn mp3_decodes_to_playable_wav() {
            let Ok(raw) = std::fs::read("tests/vectors/mono_cbr192.mp3") else {
                return; // тестовый файл мог не попасть в архив исходников
            };
            let wav = mp3_to_wav(&raw).expect("MP3 декодируется");
            assert_eq!(&wav[0..4], b"RIFF", "на выходе WAV");
            assert_eq!(&wav[8..12], b"WAVE", "на выходе WAV");
            assert!(
                sanitize_wav(&wav).is_some(),
                "декодированный WAV проходит очистку"
            );
            let duration = wav_duration(&wav).expect("длительность читается");
            assert!(
                duration.as_secs_f32() > 1.0,
                "звук не пустой: {duration:?}"
            );
        }

        #[test]
        fn id3_tag_is_skipped_before_decoding() {
            let Ok(mp3) = std::fs::read("tests/vectors/mono_cbr192.mp3") else {
                return;
            };
            // Синтетический ID3v2.3 с UTF-16 BOM: байты 0xFF в теге
            // выглядят как синхрослово и раньше ломали декодер.
            let mut tagged = Vec::new();
            tagged.extend_from_slice(b"ID3");
            tagged.extend_from_slice(&[3, 0, 0]);
            let size = 64usize;
            tagged.extend_from_slice(&[
                ((size >> 21) & 0x7f) as u8,
                ((size >> 14) & 0x7f) as u8,
                ((size >> 7) & 0x7f) as u8,
                (size & 0x7f) as u8,
            ]);
            tagged.extend_from_slice(b"TIT2");
            tagged.extend_from_slice(&[0, 0, 0, 6]);
            tagged.extend_from_slice(&[0xFF, 0xFE, b'T', 0, b'x', 0]);
            tagged.resize(10 + size, 0);
            tagged.extend_from_slice(&mp3);
            let wav = mp3_to_wav(&tagged).expect("MP3 с ID3-тегом декодируется");
            assert_eq!(&wav[0..4], b"RIFF");
            assert!(wav_duration(&wav).is_some());
        }

        #[test]
        fn user_sound_path_prefers_mp3() {
            let dir = std::env::temp_dir().join("shatmat_sound_test");
            let _ = std::fs::create_dir_all(&dir);
            let wav = dir.join("move.wav");
            let mp3 = dir.join("move.mp3");
            let _ = std::fs::write(&wav, b"RIFF");
            let _ = std::fs::write(&mp3, b"ID3");
            let found = user_sound_path(&dir, "move").expect("файл найден");
            assert!(found.1, "MP3 в приоритете");
            assert_eq!(found.0.file_name().unwrap(), "move.mp3");
            let _ = std::fs::remove_file(&wav);
            let _ = std::fs::remove_file(&mp3);
        }

        #[test]
        fn sanitize_removes_loop_chunks() {
            let mut wav = wav_bytes(&[0i16; 100]);
            wav.extend_from_slice(b"smpl");
            wav.extend_from_slice(&4u32.to_le_bytes());
            wav.extend_from_slice(&[0u8; 4]);
            let size = (wav.len() - 8) as u32;
            wav[4..8].copy_from_slice(&size.to_le_bytes());
            assert!(wav.windows(4).any(|w| w == b"smpl"));
            let clean = sanitize_wav(&wav).expect("valid wav");
            assert!(!clean.windows(4).any(|w| w == b"smpl"));
            assert_eq!(
                u32::from_le_bytes(clean[4..8].try_into().unwrap()) as usize,
                clean.len() - 8
            );
        }
    }
}

// ---------------------------------------------------------------------------
// wasm: звук через WebAudio (браузер)
// ---------------------------------------------------------------------------

/// Звуки в wasm проигрываются через WebAudio API.
///
/// Встроенные файлы (те же, что лежат в `sounds/`) зашиты в сборку и
/// декодируются один раз при старте (`prepare`); при первом ходе, взятии,
/// смене фаз или победе буфер играет через GainNode с громкостью из настроек.
/// Браузер разрешает звук только после первого действия игрока — `AudioContext`
/// создаётся лениво и будится `resume()` при каждом воспроизведении.
#[cfg(target_arch = "wasm32")]
mod imp_wasm {
    use std::cell::RefCell;

    use wasm_bindgen::JsCast;
    use wasm_bindgen_futures::JsFuture;

    // 0 — ход, 1 — взятие, 2 — сумерки, 3 — победа.
    // Встроенные (по умолчанию) звуки: ход и взятие — новые CC0-записи
    // (sounds/builtin), сумерки и победа — синтезированные файлы из sounds/.
    const SOUNDS: [&[u8]; 4] = [
        include_bytes!("../sounds/builtin/move.wav"),
        include_bytes!("../sounds/builtin/capture.wav"),
        include_bytes!("../sounds/twilight.mp3"),
        include_bytes!("../sounds/win.wav"),
    ];
    const MOVE: usize = 0;
    const CAPTURE: usize = 1;
    const TWILIGHT: usize = 2;
    const WIN: usize = 3;

    thread_local! {
        static CTX: RefCell<Option<web_sys::AudioContext>> = RefCell::new(None);
        static BUFS: RefCell<[Option<web_sys::AudioBuffer>; 4]> =
            RefCell::new([None, None, None, None]);
        static ACTIVE: RefCell<Vec<web_sys::AudioBufferSourceNode>> = RefCell::new(Vec::new());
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

    fn decode_all(cx: &web_sys::AudioContext) {
        for (i, bytes) in SOUNDS.iter().enumerate() {
            if BUFS.with(|b| b.borrow()[i].is_some()) {
                continue;
            }
            let arr = js_sys::Uint8Array::from(*bytes);
            let ab = arr.buffer();
            if let Ok(promise) = cx.decode_audio_data(&ab) {
                wasm_bindgen_futures::spawn_local(async move {
                    if let Ok(v) = JsFuture::from(promise).await {
                        if let Ok(buf) = v.dyn_into::<web_sys::AudioBuffer>() {
                            BUFS.with(|b| b.borrow_mut()[i] = Some(buf));
                        }
                    }
                });
            }
        }
    }

    pub fn prepare() {
        if let Some(cx) = ctx() {
            let _ = cx.resume();
            decode_all(&cx);
        }
    }

    fn play(i: usize) {
        if !super::enabled() {
            return;
        }
        let Some(cx) = ctx() else { return };
        let _ = cx.resume();
        let buf = BUFS.with(|b| b.borrow()[i].clone());
        let Some(buf) = buf else {
            // Ещё не декодировано (первый вызов до prepare) — запускаем загрузку.
            decode_all(&cx);
            return;
        };
        let Ok(src) = cx.create_buffer_source() else {
            return;
        };
        src.set_buffer(Some(&buf));
        let vol = (super::volume() as f32 / 100.0).clamp(0.0, 1.0);
        if let Ok(gain) = cx.create_gain() {
            gain.gain().set_value(vol);
            let _ = src.connect_with_audio_node(gain.as_ref());
            let _ = gain.connect_with_audio_node(cx.destination().as_ref());
        } else {
            let _ = src.connect_with_audio_node(cx.destination().as_ref());
        }
        let _ = src.start();
        ACTIVE.with(|a| {
            let mut v = a.borrow_mut();
            if v.len() > 16 {
                v.clear();
            }
            v.push(src);
        });
    }

    pub fn piece_move() {
        play(MOVE);
    }
    pub fn capture() {
        play(CAPTURE);
    }
    pub fn twilight() {
        play(TWILIGHT);
    }
    pub fn win() {
        play(WIN);
    }
    pub fn set_sounds_root(_dir: Option<std::path::PathBuf>) {}
    pub fn write_defaults(_dir: &std::path::Path) {}
    pub fn stop() {
        ACTIVE.with(|a| {
            for s in a.borrow().iter() {
                let _ = s.stop();
            }
            a.borrow_mut().clear();
        });
    }
}

#[cfg(target_arch = "wasm32")]
pub use imp_wasm::{capture, piece_move, prepare, set_sounds_root, twilight, win, write_defaults};

#[cfg(windows)]
pub use imp::{capture, piece_move, prepare, set_sounds_root, twilight, win, write_defaults};

/// Заглушки для не-Windows: звук требует WinMM, поэтому все вызовы пустые.
#[cfg(not(any(windows, target_arch = "wasm32")))]
pub fn piece_move() {}

/// Заглушка для не-Windows.
#[cfg(not(any(windows, target_arch = "wasm32")))]
pub fn capture() {}

/// Заглушка для не-Windows.
#[cfg(not(any(windows, target_arch = "wasm32")))]
pub fn twilight() {}

/// Заглушка для не-Windows.
#[cfg(not(any(windows, target_arch = "wasm32")))]
pub fn win() {}

/// Заглушка для не-Windows.
#[cfg(not(any(windows, target_arch = "wasm32")))]
pub fn set_sounds_root(_dir: Option<std::path::PathBuf>) {}

/// Заглушка для не-Windows.
#[cfg(not(any(windows, target_arch = "wasm32")))]
pub fn prepare() {}

#[cfg(not(any(windows, target_arch = "wasm32")))]
pub fn write_defaults(_dir: &std::path::Path) {}

#[cfg(test)]
mod builtin_sound_tests {
    use super::*;

    #[test]
    fn builtin_move_and_capture_are_embedded_cc0_wav() {
        for b in [
            include_bytes!("../sounds/builtin/move.wav").as_slice(),
            include_bytes!("../sounds/builtin/capture.wav").as_slice(),
        ] {
            assert_eq!(&b[0..4], b"RIFF", "встроенный звук — WAV");
            assert_eq!(&b[8..12], b"WAVE", "встроенный звук — WAV");
        }
    }

    #[test]
    fn folder_defaults_differ_from_builtin() {
        let old = std::fs::read("sounds/move.wav").expect("sounds/move.wav в репозитории");
        assert_ne!(
            old.as_slice(),
            include_bytes!("../sounds/builtin/move.wav").as_slice(),
            "в папке — старые звуки по умолчанию, встроенные — новые CC0"
        );
    }

    #[test]
    fn builtin_sounds_play_by_default() {
        assert!(!use_files(), "по умолчанию играют встроенные звуки");
        assert!(enabled(), "звуки включены по умолчанию");
    }
}
