//! Файловые логи партий: время, режим, ходы и итоги.
//!
//! Логи пишутся в два места: `logs/` рядом с исполняемым файлом (обычные
//! партии и `startup.log`) и `logs/demo/` (демонстрационные партии ИИ).
//!
//! Формат намеренно текстовый и построчный: шапка с параметрами партии,
//! затем таблица ходов с табуляцией в качестве разделителя. Такой файл
//! читается глазами, открывается в блокноте и разбирается обратно
//! (см. `replay.rs`), поэтому формат — внешний контракт: порядок строк
//! и разделители нельзя менять без нужды.
//!
//! Язык строк задаёт локализация: для русского это исходные строки, для
//! остальных — английский каталог (см. `i18n::log`). Ключи журнала ищутся
//! в каталоге вместе с завершающим `\n`, поэтому в переводе он обязан быть
//! в ключе: иначе поиск не найдёт строку и подставится русский вариант.

use std::path::PathBuf;

use crate::game::{sq_name, Game, Kind, MoveRecord, Phase, Side};

/// Локальное время в формате `ГГГГ-ММ-ДД ЧЧ:ММ:СС`.
///
/// На Windows время берётся через `GetLocalTime` напрямую: ради одной
/// функции тянуть `chrono` незачем, а лишняя зависимость в игре, которую
/// носят на флешке, только увеличивает бинарник.
///
/// В браузере (wasm) локальное время даёт JS `Date`; на остальных не-Windows
/// платформах формат другой (`unix-<секунды>`): лог не должен падать из-за
/// отсутствия соответствующего API.
pub fn now_string() -> String {
    #[cfg(windows)]
    {
        // SYSTEMTIME из WinAPI: поля идут строго в этом порядке, поэтому
        // структура объявлена вручную — ради неё одной подключать windows-sys
        // не стоит.
        #[repr(C)]
        struct SystemTime {
            year: u16,
            month: u16,
            day_of_week: u16,
            day: u16,
            hour: u16,
            minute: u16,
            second: u16,
            milliseconds: u16,
        }
        extern "system" {
            fn GetLocalTime(st: *mut SystemTime);
        }
        let mut st = SystemTime {
            year: 0,
            month: 0,
            day_of_week: 0,
            day: 0,
            hour: 0,
            minute: 0,
            second: 0,
            milliseconds: 0,
        };
        unsafe {
            GetLocalTime(&mut st);
        }
        format!(
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
            st.year, st.month, st.day, st.hour, st.minute, st.second
        )
    }
    #[cfg(target_arch = "wasm32")]
    {
        // В браузере локальное время даёт JS Date (без chrono).
        let d = js_sys::Date::new_0();
        format!(
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
            d.get_full_year() as i32,
            d.get_month() as u32 + 1,
            d.get_date(),
            d.get_hours(),
            d.get_minutes(),
            d.get_seconds()
        )
    }
    #[cfg(all(not(windows), not(target_arch = "wasm32")))]
    {
        let secs = web_time::SystemTime::now()
            .duration_since(web_time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        format!("unix-{secs}")
    }
}

/// Диагностика запуска: если игра не стартует, причина пишется сюда.
///
/// `logs/startup.log` только дописывается, поэтому в нём остаётся история
/// запусков: по ней видно, какой из них оказался последним и на чём
/// оборвался. Ошибки записи игнорируются осознанно — диагностика не
/// должна мешать запуску игры.
pub fn startup(msg: &str) {
    let dir = logs_dir();
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("startup.log");
    let line = format!("{} {}\n", now_string(), msg);
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = f.write_all(line.as_bytes());
    }
}

/// Каталог логов рядом с исполняемым файлом.
///
/// Именно рядом, а не в `AppData`: игру носят на флешке и запускают без
/// установки, поэтому логи должны лежать там же, где сама игра. Если
/// путь к `exe` определить не удалось, используется относительный `logs`.
pub fn logs_dir() -> PathBuf {
    if let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|p| p.to_path_buf()))
    {
        return dir.join("logs");
    }
    PathBuf::from("logs")
}

/// Название фигуры для журнала.
///
/// В шашках одна и та же `Kind` обозначает разные сущности: король остаётся
/// королём, а пешка бывает дамкой или обычной шашкой. Различить их можно
/// только по флагу `damka`, который приходит из записи хода. В шахматах
/// хватает самого `Kind`.
pub(crate) fn kind_name(kind: Kind, phase: Phase, damka: bool) -> &'static str {
    if phase == Phase::Checkers {
        if kind == Kind::King {
            crate::i18n::log("Король")
        } else if damka {
            crate::i18n::log("Дамка")
        } else {
            crate::i18n::log("Шашка")
        }
    } else {
        match kind {
            Kind::Pawn => crate::i18n::log("Пешка"),
            Kind::Knight => crate::i18n::log("Конь"),
            Kind::Bishop => crate::i18n::log("Слон"),
            Kind::Rook => crate::i18n::log("Ладья"),
            Kind::Queen => crate::i18n::log("Ферзь"),
            Kind::King => crate::i18n::log("Король"),
        }
    }
}

/// Название фазы для колонки «Фаза».
fn phase_name(phase: Phase) -> &'static str {
    match phase {
        Phase::Chess => crate::i18n::log("шахматы"),
        Phase::Checkers => crate::i18n::log("шашки"),
    }
}

/// Название стороны для колонок и итоговой строки.
fn side_log(side: Side) -> &'static str {
    match side {
        Side::White => crate::i18n::log("Белые"),
        Side::Black => crate::i18n::log("Чёрные"),
    }
}

/// Строка таблицы ходов: номер, сторона, фигура, ход, взятие, фаза.
///
/// Колонки разделены табуляцией: файл остаётся читаемым в блокноте и при
/// этом легко разбирается обратно. Взятие помечается `x` вместо `-`, а
/// если взятия не было, в колонке взятой фигуры стоит длинное тире.
fn move_record_line(index: usize, m: &MoveRecord) -> String {
    // Ход-камень: у обычного хода `from == to` не бывает. В колонке фигуры —
    // «Камень», в координатах — одна точка, во взятии — кого сняла мина.
    if m.from == m.to {
        let captured = m
            .captured
            .map(|(side, kind)| {
                format!(
                    "{} {}",
                    side_log(side),
                    kind_name(kind, m.phase, false)
                )
            })
            .unwrap_or_else(|| "—".to_string());
        return format!(
            "{index}\t{}\t{}\t{}\t{captured}\t{}",
            side_log(m.side),
            crate::i18n::log("Камень"),
            sq_name(m.from),
            phase_name(m.phase)
        );
    }
    let piece = kind_name(m.kind, m.phase, m.damka);
    // Выбранная при превращении фигура — суффиксом к координатам: `e7-e8=К`.
    // Лог старого образца без суффикса читается как «превращение в ферзя».
    let promo = m
        .promo
        .map(|k| format!("={}", k.letter_log()))
        .unwrap_or_default();
    let coords = format!(
        "{}{}{}{}",
        sq_name(m.from),
        if m.captured.is_some() { 'x' } else { '-' },
        sq_name(m.to),
        promo
    );
    let captured = m
        .captured
        .map(|(side, kind)| format!("{} {}", side_log(side), kind_name(kind, m.phase, false)))
        .unwrap_or_else(|| "—".to_string());
    format!(
        "{index}\t{}\t{piece}\t{coords}\t{captured}\t{}",
        side_log(m.side),
        phase_name(m.phase)
    )
}

/// Собирает полный текст лога партии.
///
/// Порядок строк фиксирован и повторяет то, что читатель ищет первым делом:
/// версия, время, режим, настройки фаз, правила, итог, счётчики, таблица.
/// Настройки печатаются всегда, даже если включены по умолчанию: по логу
/// должно быть видно, с какими правилами шла партия, без сверки
/// с настройками игры.
///
/// `start` и `end` передаются снаружи, а не берутся из `now_string`: так
/// тесты получают предсказуемый результат, а демо-лог — те же отметки
/// времени, что и обычный лог.
pub fn format_game_log(
    game: &Game,
    start: &str,
    end: &str,
    mode: &str,
    result: &str,
    seed: u64,
) -> String {
    let white = game
        .history
        .iter()
        .filter(|m| m.side == Side::White)
        .count();
    let black = game
        .history
        .iter()
        .filter(|m| m.side == Side::Black)
        .count();
    let mut s = String::new();
    // Шапка: игра, версия, время и режим. Порядок важен — по этим строкам
    // партию ищут в архиве логов, и они же первыми попадают в глаза.
    s.push_str(&crate::i18n::logf("Партия «ShatMat»\n", &[]));
    s.push_str(&crate::i18n::logf(
        "Версия: {version}\n",
        &[("version", env!("CARGO_PKG_VERSION"))],
    ));
    // Код правил — сразу после версии: он связывает лог с настройками и
    // сетью; сам разбор читает строки правил ниже, поэтому старые логи
    // (с 7-символьным кодом) по-прежнему воспроизводятся. Код демо-партии
    // дописывает зерно в ту же строку — так в шапке нет двух одинаковых кодов.
    let rules_code = crate::rulecode::encode(&crate::rulecode::Rules::from_game(game));
    // Зерно пишется всегда: по нему партия воспроизводится бит в бит,
    // в том числе случайные интервалы автосмены сумерек.
    s.push_str(&crate::i18n::logf(
        "Код правил партии: {code} · зерно: {seed}\n",
        &[("code", &rules_code), ("seed", &format!("{seed:016X}"))],
    ));
    s.push_str(&crate::i18n::logf("Начало: {start}\n", &[("start", start)]));
    s.push_str(&crate::i18n::logf("Окончание: {end}\n", &[("end", end)]));
    s.push_str(&crate::i18n::logf("Режим: {mode}\n", &[("mode", mode)]));
    // Настройки фаз взаимоисключающие, поэтому печатается ровно одна строка.
    // Порядок проверок повторяет приоритет в самой игре: смена по ходам
    // перекрывает автосмену, автосмена — фиксированное время.
    if game.twilight_by_moves {
        s.push_str(&crate::i18n::logf(
            "Смена фаз: по ходам, шахматы {c}, шашки {s}, время хода {secs} с\n",
            &[
                ("c", &game.chess_moves.to_string()),
                ("s", &game.checkers_moves.to_string()),
                ("secs", &format!("{:.0}", game.move_time_limit)),
            ],
        ));
    } else if game.auto_phase {
        s.push_str(&crate::i18n::logf(
            "Автосмена сумерек: случайно 20–{secs} с\n",
            &[("secs", &format!("{:.0}", game.auto_max))],
        ));
    } else {
        s.push_str(&crate::i18n::logf(
            "Время фаз: шахматы {chess} с, шашки {checkers} с\n",
            &[
                ("chess", &format!("{:.0}", game.chess_len)),
                ("checkers", &format!("{:.0}", game.checkers_len)),
            ],
        ));
    }
    // Режим партии печатается всегда: по логу должно быть видно, играли ли
    // сумерки, шахматы или шашки, без догадок по ходам.
    s.push_str(&crate::i18n::logf(
        "Режим: {mode}\n",
        &[("mode", game.nature.one_ru())],
    ));
    // Скрыта ли подсказка до смены природы — часть правил сумерек.
    if game.nature == crate::game::Nature::Hybrid {
        s.push_str(&crate::i18n::logf(
            if game.hide_switch_hint {
                "Подсказка до смены: скрыта\n"
            } else {
                "Подсказка до смены: видна\n"
            },
            &[],
        ));
    }
    // Что делать при отсутствии ходов — правило классических шашек: в
    // сумерках нечем ходить — пропуск хода, а не поражение.
    if game.nature == crate::game::Nature::Checkers {
        s.push_str(&crate::i18n::logf(
            if game.no_move_loss {
                "Нет хода — поражение\n"
            } else {
                "Нет хода — ничья\n"
            },
            &[],
        ));
    }
    // «Ловушки» — расширение сумерек (прототип): строка всегда, чтобы
    // партия воспроизводилась; в старых логах её нет — значит, выключено.
    if game.nature == crate::game::Nature::Hybrid {
        s.push_str(&crate::i18n::logf(
            "Ловушки: {v}\n",
            &[(
                "v",
                crate::i18n::log(if game.go_traps { "вкл" } else { "выкл" }),
            )],
        ));
        // 0.26.1: «Ловушки соперника: видны / скрыты» — всегда, чтобы лог
        // помнил режим видимости (в коде правил его нет).
        s.push_str(&crate::i18n::logf(
            "Ловушки соперника: {v}\n",
            &[(
                "v",
                crate::i18n::log(if game.traps_hidden { "скрыты" } else { "видны" }),
            )],
        ));
    }
    // Циклер «Мина»: режим важен для воспроизведения, пока ловушки включены;
    // в старых логах строки нет — «для всех».
    if game.nature == crate::game::Nature::Hybrid && game.go_traps {
        s.push_str(crate::i18n::log(match game.mine_mode {
            crate::game::MineMode::All => "Мина: для всех\n",
            crate::game::MineMode::AntiDamka => "Мина: антидамка\n",
            crate::game::MineMode::Detain => "Мина: задержание\n",
        }));
    }
    // Направление боя в шашках: важно для воспроизведения партии.
    if game.nature != crate::game::Nature::Chess {
        s.push_str(&crate::i18n::logf(
            "Бить только вперёд: {v}\n",
            &[("v", if game.capture_forward_only { crate::i18n::log("вкл") } else { crate::i18n::log("выкл") })],
        ));
    }
    // Правила печатаются всегда, даже если включены по умолчанию: лог должен
    // быть самодостаточным. «вкл»/«выкл» переводятся так же, как остальные
    // строки журнала.
    s.push_str(&crate::i18n::logf(
        "Обязательное взятие: {value}\n",
        &[(
            "value",
            if game.mandatory_capture {
                crate::i18n::log("вкл")
            } else {
                crate::i18n::log("выкл")
            },
        )],
    ));
    s.push_str(&crate::i18n::logf(
        "Коронация не-пешек: {value}\n",
        &[(
            "value",
            if game.crown_non_pawns {
                crate::i18n::log("вкл")
            } else {
                crate::i18n::log("выкл")
            },
        )],
    ));
    // Чип «Пешка-дамка → ферзь» — сумеречное правило: в одной игре переворота
    // нет, поэтому и в логе его нет. Строка называется так же, как чип, и
    // сразу говорит, что с пешкой-дамкой в шахматах: ферзь или пешка.
    if game.nature == crate::game::Nature::Hybrid {
        s.push_str(&crate::i18n::logf(
            if game.damka_pawn_queen {
                "Пешка-дамка → ферзь\n"
            } else {
                "Пешка-дамка → пешка\n"
            },
            &[],
        ));
    }
    s.push_str(&crate::i18n::logf(
        "Король уходит от боя: {value}\n",
        &[(
            "value",
            if game.king_escape {
                crate::i18n::log("вкл")
            } else {
                crate::i18n::log("выкл")
            },
        )],
    ));
    s.push_str(&crate::i18n::logf(
        "Ничья без взятий: {n} полуходов (одинокий король)\n",
        &[("n", &crate::game::NO_CAPTURE_DRAW_PLIES.to_string())],
    ));
    // Итог и счётчики: результат словами плюс числа, по которым видно,
    // доиграна партия или лог оборвался.
    // «Ловушки»: отдельный учёт — сколько фигур поймано минами и сколько
    // камней истрачено (камни и фигура исчезают вместе, не восстанавливаются).
    if game.nature == crate::game::Nature::Hybrid && game.go_traps {
        s.push_str(&crate::i18n::logf(
            "Поймано минами: белые {w}, чёрные {b}; камней истрачено: {sw}/{sb}\n",
            &[
                ("w", &game.go_caught[0].to_string()),
                ("b", &game.go_caught[1].to_string()),
                ("sw", &game.go_spent[0].to_string()),
                ("sb", &game.go_spent[1].to_string()),
            ],
        ));
    }
    s.push_str(&crate::i18n::logf("Результат: {result}\n", &[("result", result)]));
    s.push_str(&crate::i18n::logf(
        "Всего ходов: {total} (белые: {white}, чёрные: {black})\n",
        &[
            ("total", &game.history.len().to_string()),
            ("white", &white.to_string()),
            ("black", &black.to_string()),
        ],
    ));
    s.push_str(&crate::i18n::logf(
        "Полных ходов: {value}\n",
        &[("value", &((game.history.len() + 1) / 2).to_string())],
    ));
    // Таблица ходов. Ведущий перевод строки оставляет пустую строку между
    // счётчиками и заголовком таблицы, чтобы блок не слипался.
    s.push_str(&crate::i18n::logf(
        "\n№\tСторона\tФигура\tХод\tВзятие\tФаза\n",
        &[],
    ));
    for (i, m) in game.history.iter().enumerate() {
        s.push_str(&move_record_line(i + 1, m));
        s.push('\n');
    }
    // Примечания — события, которые не являются ходами: истёкшее время хода,
    // возврат хода после смены фаз. Без них в логе «два хода подряд» выглядят
    // ошибкой, а `--replay` ломается на первом ходе после тайм-аута.
    // Номер — после какого хода (полухода) событие случилось.
    if !game.notes.is_empty() {
        s.push('\n');
        s.push_str(crate::i18n::log("Примечания:"));
        s.push('\n');
        for (ply, text) in &game.notes {
            if *ply > 0 {
                s.push_str(&format!("{ply}. {text}\n"));
            } else {
                s.push_str(&format!("{text}\n"));
            }
        }
    }
    s
}

/// Итог партии одной строкой — как в логе настоящей партии.
///
/// Сторона печатается в форме «белые»/«чёрные», потому что строка стоит
/// после слова «победа»: «победа белые — мат». Причина переводится
/// отдельно: в `Game` она хранится готовым русским текстом и служит
/// ключом каталога.
fn result_line(game: &Game) -> String {
    match &game.status {
        crate::game::Status::Win { side, reason } => crate::i18n::logf(
            "победа {side} — {reason}",
            &[
                ("side", side.name_log_lower()),
                ("reason", &crate::i18n::log_owned(reason.clone())),
            ],
        ),
        crate::game::Status::Draw { reason } => crate::i18n::logf(
            "ничья — {reason}",
            &[("reason", &crate::i18n::log_owned(reason.clone()))],
        ),
        _ => crate::i18n::log("не завершена").to_string(),
    }
}

/// Лог демонстрационной партии (ИИ против ИИ): тот же формат плюс код
/// партии и зерно, по которым её можно воспроизвести.
///
/// Код и зерно дописываются заменой строки «Режим: …» на две строки:
/// пересобирать всю шапку ради двух полей было бы дублированием. Если
/// маркер не найден (в норме этого не бывает), возвращается лог без кода —
/// лучше неполный лог, чем никакой.
pub fn format_demo_log(
    game: &Game,
    start: &str,
    end: &str,
    _code: &str,
    seed: u64,
    difficulty: crate::ai::Difficulty,
) -> String {
    // Уровень, на котором реально шла демонстрация. Раньше здесь было
    // зашито «(средне)» — лог любой демо-партии (и «сложно», и «эксперт»)
    // подписывался как средний, и по нему нельзя было понять, кто играл.
    let mode = crate::i18n::logf(
        "демонстрация ИИ ({v})",
        &[("v", difficulty.label_log())],
    );
    let result = result_line(game);
    format_game_log(game, start, end, &mode, &result, seed)
}

/// Каталог демонстрационных партий: `logs/demo`.
pub fn demo_logs_dir() -> PathBuf {
    logs_dir().join("demo")
}

/// Пишет лог демонстрационной партии в `logs/demo` и хранит последние 60.
///
/// Имя файла строится из времени окончания, а при совпадении добавляется
/// номер: две партии подряд в одну секунду не должны затирать друг друга.
/// Старые файлы удаляются в алфавитном порядке, который совпадает
/// с хронологическим благодаря формату имени `demo-ГГГГ-ММ-ДД-ЧЧ-ММ-СС`.
/// Возвращает путь к записанному файлу или `None`, если каталог либо файл
/// создать не удалось: вызывающая сторона тогда просто не показывает ссылку.
pub fn write_demo_log(
    game: &Game,
    start: &str,
    code: &str,
    seed: u64,
    difficulty: crate::ai::Difficulty,
) -> Option<PathBuf> {
    let dir = demo_logs_dir();
    if std::fs::create_dir_all(&dir).is_err() {
        return None;
    }
    let end = now_string();
    let text = format_demo_log(game, start, &end, code, seed, difficulty);
    // Пробелы и двоеточия в имени файла на Windows недопустимы, поэтому
    // «2026-01-01 10:00:00» превращается в «2026-01-01-10-00-00».
    let stamp = end.replace(' ', "-").replace(':', "-");
    let mut path = dir.join(format!("demo-{stamp}.txt"));
    // Две партии, законченные в одну секунду, не должны затирать друг друга:
    // второй файл получает суффикс «-2», третий — «-3» и так далее.
    let mut n = 2;
    while path.exists() {
        path = dir.join(format!("demo-{stamp}-{n}.txt"));
        n += 1;
    }
    std::fs::write(&path, text).ok()?;
    // Старые демонстрации не копим: держим последние 60 партий.
    if let Ok(entries) = std::fs::read_dir(&dir) {
        let mut files: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .map(|n| n.starts_with("demo-") && n.ends_with(".txt"))
                    .unwrap_or(false)
            })
            .collect();
        files.sort();
        // Имя начинается с даты, поэтому алфавитный порядок совпадает
        // с хронологическим и первые элементы — самые старые. while
        // (а не if) удаляет всё лишнее, если лимит уже был превышен.
        while files.len() > 60 {
            let old = files.remove(0);
            let _ = std::fs::remove_file(old);
        }
    }
    Some(path)
}

/// Пишет лог обычной партии в `logs/` и возвращает путь к файлу.
///
/// В отличие от демо-логов, обычные не ротируются: это история игрока,
/// и удалять её автоматически нельзя. При совпадении времени в имени
/// появляется номер, поэтому старые файлы не перезаписываются.
pub fn write_game_log(
    game: &Game,
    start: &str,
    mode: &str,
    result: &str,
) -> Option<PathBuf> {
    let dir = logs_dir();
    if std::fs::create_dir_all(&dir).is_err() {
        return None;
    }
    let end = now_string();
    let text = format_game_log(game, start, &end, mode, result, game.seed);
    // См. `write_demo_log`: в именах файлов Windows не допускает пробелы
    // и двоеточия, поэтому отметка времени переводится в дефисы.
    let stamp = end.replace(' ', "-").replace(':', "-");
    let mut path = dir.join(format!("game-{stamp}.txt"));
    // Как и у демо-логов: одинаковое время окончания не должно перезаписывать
    // уже сохранённую партию.
    let mut n = 2;
    while path.exists() {
        path = dir.join(format!("game-{stamp}-{n}.txt"));
        n += 1;
    }
    std::fs::write(&path, text).ok()?;
    Some(path)
}

/// Путь черновика лога идущей партии: `logs/game-autosave-<начало>.txt`.
///
/// Имя привязано к началу партии, а не к текущему кадру: один и тот же файл
/// перезаписывается после каждого хода, а не плодит копии.
pub fn autosave_path(start: &str) -> PathBuf {
    let stamp = start.replace(' ', "-").replace(':', "-");
    logs_dir().join(format!("game-autosave-{stamp}.txt"))
}

/// Атомарная запись: сначала во временный файл, затем переименование поверх.
///
/// Так на диске не бывает половины лога: если игра оборвётся посреди записи,
/// останется прежний черновик целиком, а не обрезанный файл.
fn write_atomic(path: &std::path::Path, text: &str) -> Option<()> {
    let tmp = path.with_extension("txt.tmp");
    std::fs::write(&tmp, text).ok()?;
    std::fs::rename(&tmp, path).ok()?;
    Some(())
}

/// Черновик лога идущей партии — автосохранение после каждого хода.
///
/// Пишется в `logs/game-autosave-<начало>.txt` (см. `autosave_path`) атомарно.
/// Пока партия идёт, результат в шапке — «прервана (автосохранение)»: так
/// `--replay` проверит ходы, но не станет требовать итога у недоигранной
/// партии. При обычном конце `finalize_log` пишет полный лог и удаляет
/// черновик; если игру убили или она упала — черновик остаётся на диске.
pub fn write_autosave_log(game: &Game, start: &str, mode: &str) -> Option<PathBuf> {
    let dir = logs_dir();
    if std::fs::create_dir_all(&dir).is_err() {
        return None;
    }
    let path = autosave_path(start);
    let text = format_game_log(
        game,
        start,
        &now_string(),
        mode,
        "прервана (автосохранение)",
        game.seed,
    );
    write_atomic(&path, &text)?;
    Some(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::{Move, Phase};

    /// Чип «Пешка-дамка → ферзь» попадает в шапку лога в сумерках — в обоих
    /// состояниях; в классических режимах строки нет: правило там не действует.
    #[test]
    fn log_header_carries_damka_pawn_queen() {
        let mut g = Game::new(25.0);
        g.nature = crate::game::Nature::Hybrid;
        g.damka_pawn_queen = true;
        let text = format_game_log(&g, "s", "e", "с компьютером", "не завершена", 1);
        assert!(text.contains("Пешка-дамка → ферзь\n"), "вкл: {text}");
        g.damka_pawn_queen = false;
        let text = format_game_log(&g, "s", "e", "с компьютером", "не завершена", 1);
        assert!(text.contains("Пешка-дамка → пешка\n"), "выкл: {text}");
        g.nature = crate::game::Nature::Checkers;
        let text = format_game_log(&g, "s", "e", "с компьютером", "не завершена", 1);
        assert!(
            !text.contains("Пешка-дамка"),
            "в классических шашках строки нет: {text}"
        );
    }

    #[test]
    fn log_has_times_mode_counts_and_coordinates() {
        let mut g = Game::new(25.0);
        g.apply(Move {
            from: (4, 1),
            to: (4, 3),
            captured: None,
        });
        let text = format_game_log(
            &g,
            "2026-01-01 10:00:00",
            "2026-01-01 10:01:00",
            "вдвоём",
            "не завершена",
            0x0123_4567_89AB_CDEF,
        );
        assert!(text.contains("Начало: 2026-01-01 10:00:00"));
        assert!(text.contains("Окончание: 2026-01-01 10:01:00"));
        assert!(text.contains("Режим: вдвоём"));
        assert!(text.contains("Всего ходов: 1 (белые: 1, чёрные: 0)"));
        assert!(text.contains("e2-e4"));
        assert!(text.contains("Пешка"));
        assert!(text.contains("шахматы"));
    }

    #[test]
    fn demo_log_has_code_seed_and_moves() {
        let mut g = Game::new(25.0);
        g.apply(Move {
            from: (4, 1),
            to: (4, 3),
            captured: None,
        });
        let text = format_demo_log(
            &g,
            "2026-01-01 10:00:00",
            "2026-01-01 10:01:00",
            "AB12-CD34",
            0x0123_4567_89AB_CDEF,
            crate::ai::Difficulty::Medium,
        );
        assert!(text.contains("Код правил партии: "));
        assert!(text.contains("· зерно: 0123456789ABCDEF"));
        assert!(text.contains("0123456789ABCDEF"));
        assert!(text.contains("демонстрация ИИ (средне)"));
        assert!(text.contains("e2-e4"));
    }

    /// Лог демо-партии пишет тот уровень, на котором она шла: раньше
    /// «(средне)» было зашито и «сложно»/«эксперт» не отличались.
    #[test]
    fn demo_log_names_actual_difficulty() {
        let g = Game::new(25.0);
        for (d, want) in [
            (crate::ai::Difficulty::Easy, "демонстрация ИИ (легко)"),
            (crate::ai::Difficulty::Hard, "демонстрация ИИ (сложно)"),
            (crate::ai::Difficulty::Expert, "демонстрация ИИ (эксперт)"),
        ] {
            let text = format_demo_log(&g, "s", "e", "AB12-CD34", 1, d);
            assert!(text.contains(want), "{want}: {text}");
        }
    }

    #[test]
    fn log_marks_capture_and_checkers_phase() {
        let mut g = Game::new(25.0);
        g.board = [[None; 8]; 8];
        g.phase = Phase::Checkers;
        g.board[3][2] = Some(crate::game::Piece::new(Side::White, Kind::Pawn)); // c4
        g.board[4][3] = Some(crate::game::Piece::new(Side::Black, Kind::Pawn)); // d5
        g.turn = Side::White;
        g.apply(Move {
            from: (2, 3),
            to: (4, 5),
            captured: Some((3, 4)),
        });
        let text = format_game_log(&g, "s", "e", "вдвоём", "не завершена", 1);
        assert!(text.contains("c4xe6"));
        assert!(text.contains("Шашка"));
        assert!(text.contains("шашки"));
    }

    #[test]
    fn write_game_log_creates_file() {
        let g = Game::new(25.0);
        let path = write_game_log(&g, "start", "тест", "не завершена").expect("лог записан");
        assert!(path.exists());
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("Начало: start"));
        assert!(text.contains("Всего ходов: 0"));
        let _ = std::fs::remove_file(path);
    }

    /// Автосохранение: черновик идущей партии существует на диске после
    /// каждого хода (как будто игру убили, не доведя до конца), содержит
    /// сделанный ход и помечен как прерванный; временный `.tmp` не остаётся.
    #[test]
    fn autosave_draft_log_exists_after_crash() {
        let mut g = Game::new(25.0);
        g.apply(Move {
            from: (4, 1),
            to: (4, 3),
            captured: None,
        });
        // Уникальный «старт», чтобы не пересечься с другими тестами.
        let start = "2099-01-02 03:04:05 autosave-test";
        let path = write_autosave_log(&g, start, "вдвоём").expect("черновик записан");
        // Игру «убили»: finalize_log не вызывался. Файл должен остаться.
        assert!(path.exists(), "черновик пережил аварийное завершение");
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("e2-e4"), "ход в черновике: {text}");
        assert!(text.contains("прервана (автосохранение)"));
        assert!(!path.with_extension("txt.tmp").exists(), "временный файл убран");
        // Повторная запись после следующего хода перезаписывает тот же файл.
        g.apply(Move {
            from: (4, 6),
            to: (4, 4),
            captured: None,
        });
        let path2 = write_autosave_log(&g, start, "вдвоём").expect("черновик обновлён");
        assert_eq!(path, path2, "тот же путь, а не новый файл");
        let text = std::fs::read_to_string(&path2).unwrap();
        assert!(text.contains("e7-e5"), "второй ход в черновике");
        let _ = std::fs::remove_file(path2);
    }
}
