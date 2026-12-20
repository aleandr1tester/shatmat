//! Проигрывание партии из лога текущими правилами.
//!
//! Регрессия правил: если после правок движка записанная партия перестала
//! воспроизводиться (ход стал нелегальным или результат другим) — здесь это
//! всплывёт. Запуск: `shatmat --replay <файл|папка>`.
//!
//! Два режима работы:
//! - проверка (`run`): каждый лог проигрывается заново, ходы сверяются
//!   с легальными, итог сравнивается с записанным;
//! - просмотр (`load_game`): партия восстанавливается по логу без проверки
//!   правил, чтобы открыть её в обычном разборе.
//!
//! Формат лога описан в `logging.rs`. Разбор здесь намеренно терпимый:
//! понимает и новый заголовок (длины фаз по отдельности), и старый (одна
//! длина на обе фазы), чтобы можно было проверять архивные партии.

use std::path::{Path, PathBuf};

use crate::game::{Game, Kind, Phase, Piece, Side, Square, Status};

/// Один ход из таблицы лога.
///
/// Хранится только то, что нужно для воспроизведения: сторону и фазу можно
/// было бы вывести из доски, но в логе они записаны явно, и проверять их
/// надёжнее по записи, чем угадывать.
struct MoveRow {
    side: Side,
    from: (usize, usize),
    to: (usize, usize),
    capture: bool,
    phase: Phase,
    /// Ход-камень «Ловушек»: `from == to` — точка пересечения.
    stone: bool,
    /// Фигура, выбранная при превращении (суффикс `=Ф`/`=К`… в координатах);
    /// `None` — старое превращение в ферзя (или превращения не было).
    promo: Option<Kind>,
}

/// Разобранный лог: настройки из заголовка и список ходов.
///
/// Настройки нужны, чтобы собрать `Game` в том же состоянии, в котором
/// партия игралась: без них легальность ходов и итог могут разойтись.
struct Logged {
    /// Длины фаз в полных ходах (если режим «по ходам» и он детерминирован).
    lengths: Option<(u8, u8)>,
    /// Длительности фаз в секундах: режим «по времени».
    time_lens: Option<(f32, f32)>,
    /// Максимум случайной длительности (режим автосмены).
    auto_max: f32,
    auto_phase: bool,
    time_mode: bool,
    /// Природа партии из шапки: гибрид, только шахматы, только шашки.
    nature: crate::game::Nature,
    /// Простые шашки бьют только вперёд.
    capture_forward_only: bool,
    move_time: f32,
    mandatory_capture: bool,
    crown_non_pawns: bool,
    king_escape: bool,
    /// «Брать только самую длинную серию» (max_chain) — из кода правил партии
    /// в шапке лога (бит 5). В старых логах кода нет — false.
    max_chain: bool,
    /// Чип «Пешка-дамка → ферзь» из шапки лога. В старых логах строки нет —
    /// тогда чип выключен (партия игралась по старому правилу).
    damka_pawn_queen: bool,
    /// «Ловушки» из шапки лога; в старых логах строки нет — выключено.
    go_traps: bool,
    /// Режим мин из шапки лога; в старых логах строки нет — «для всех».
    mine_mode: crate::game::MineMode,
    result: String,
    moves: Vec<MoveRow>,
}

/// Проверяет все логи по пути и печатает сводку.
///
/// Счётчики разделены по причинам: `shifted` — партии, где ход сделан
/// во время паузы сумерек (это не ошибка правил, а особенность ввода),
/// `skipped` — режимы, которые нельзя воспроизвести детерминированно.
/// Код возврата не выставляется: команда диагностическая, её результат
/// читают глазами.
pub fn run(path: &Path) {
    let files = collect(path);
    if files.is_empty() {
        println!("логов не найдено: {}", path.display());
        return;
    }
    let mut ok = 0usize;
    let mut bad = 0usize;
    let mut skipped = 0usize;
    let mut shifted = 0usize;
    for f in &files {
        match check(f) {
            Ok(Outcome::Ok) => ok += 1,
            Ok(Outcome::Skip(why)) => {
                skipped += 1;
                println!("{}: пропущено — {why}", f.display());
            }
            Ok(Outcome::PhaseShift(why)) => {
                shifted += 1;
                println!("{}: сдвиг фазы — {why}", f.display());
            }
            Err(e) => {
                bad += 1;
                println!("{}: {e}", f.display());
            }
        }
    }
    println!(
        "\nлогов: {}, воспроизведено: {ok}, сдвиг фазы (ход во время паузы): {shifted}, расхождений: {bad}, пропущено: {skipped}",
        files.len()
    );
}

/// Итог проверки одного лога.
enum Outcome {
    Ok,
    /// Партия не воспроизводится один в один: игрок успел сходить во время
    /// паузы сумерек, и этот ход остался в старой фазе.
    PhaseShift(String),
    /// Лог нельзя проверить: режим не детерминирован или в заголовке нет
    /// длин фаз.
    Skip(String),
}

/// Собирает логи по пути: папку обходит рекурсивно, отдельный файл берёт
/// как есть. Порядок файлов не важен, но для папки он стабильный.
fn collect(path: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if path.is_dir() {
        collect_dir(path, &mut out);
        out.sort();
    } else if path.is_file() {
        out.push(path.to_path_buf());
    }
    out
}

/// Рекурсивный обход папки с логами.
///
/// Берутся только `.txt`; `README` и подобные файлы пропускаются, иначе
/// проверка спотыкалась бы на документации, лежащей рядом с логами.
fn collect_dir(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let p = entry.path();
        if p.is_dir() {
            collect_dir(&p, out);
        } else if p.extension().map(|e| e == "txt").unwrap_or(false) {
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if !name.to_uppercase().starts_with("README") {
                out.push(p);
            }
        }
    }
}

/// Проверяет один лог: воспроизводит партию и сверяет итог.
///
/// Порядок важен. Сначала отбрасываются режимы, которые нельзя повторить
/// (смена фаз по времени или случайно): в них результат зависит от часов,
/// а не от правил. Затем `Game` собирается с теми же настройками, что
/// записаны в заголовке, и каждый ход проверяется по списку легальных.
///
/// Перед каждым ходом вызывается `settle`: движок может находиться
/// в середине анимации сумерек, и без прокрутки ход применился бы не в той
/// фазе. Если после прокрутки фаза всё равно не совпала с логом, это
/// `PhaseShift`, а не ошибка правил.
///
/// В конце сравнивается только итог (победа/ничья/не завершена), без
/// причины: формулировки причин менялись, и требовать их совпадения
/// значило бы ломать проверку на старых логах.
fn check(path: &Path) -> Result<Outcome, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("чтение: {e}"))?;
    let logged = parse(&text)?;
    if logged.time_mode || logged.auto_phase {
        return Ok(Outcome::Skip("смена фаз не детерминирована".to_string()));
    }
    let Some((chess_moves, checkers_moves)) = logged.lengths else {
        return Ok(Outcome::Skip("нет длин фаз в заголовке".to_string()));
    };
    // Природу партии берём из шапки: в классических режимах (только шахматы
    // или только шашки) своя расстановка, фаза и правила по умолчанию —
    // раньше здесь всегда собирался гибрид, и такие логи не воспроизводились.
    let mut g = Game::new_nature(60.0, logged.nature);
    g.set_twilight_by_moves(true);
    g.set_phase_len(Phase::Chess, chess_moves);
    g.set_phase_len(Phase::Checkers, checkers_moves);
    g.set_move_time_limit(logged.move_time);
    g.mandatory_capture = logged.mandatory_capture;
    g.crown_non_pawns = logged.crown_non_pawns;
    g.king_escape = logged.king_escape;
    g.max_chain = logged.max_chain;
    g.damka_pawn_queen = logged.damka_pawn_queen;
    g.go_traps = logged.go_traps;
    g.mine_mode = logged.mine_mode;
    g.capture_forward_only = logged.capture_forward_only;

    for (i, mv) in logged.moves.iter().enumerate() {
        settle(&mut g);
        if g.is_over() {
            return Err(format!("ход {}: партия уже окончена", i + 1));
        }
        if g.pending_promotion.is_some() {
            g.choose_promotion(mv.promo.unwrap_or(Kind::Queen));
        }
        if g.phase != mv.phase {
            // Ход во время паузы сумерек остаётся в старой фазе: движок
            // к этому моменту уже перевернул фазу. Это не ошибка правил,
            // а особенность ввода — помечаем и прекращаем разбор.
            settle(&mut g);
            if g.phase != mv.phase {
                return Ok(Outcome::PhaseShift(format!(
                    "ход {}: в логе {:?}, у движка {:?}",
                    i + 1,
                    mv.phase,
                    g.phase
                )));
            }
        }
        if g.turn != mv.side {
            // Ход записан за другой стороной: значит, у ходившего истекло
            // время хода и ход перешёл сопернику (в логе — «Примечания»).
            // Воспроизводим тайм-аут: иначе партия ломается на первом же
            // ходе после истечения часов.
            g.timeout_pass();
        }
        let legal = if mv.stone {
            // Камень: в all_moves, а не в ходах фигуры.
            g.all_moves()
                .into_iter()
                .find(|m| m.from == mv.from && m.to == mv.to)
        } else {
            g.moves_for(mv.from)
                .into_iter()
                .find(|m| m.to == mv.to && m.captured.is_some() == mv.capture)
        };
        let Some(found) = legal else {
            return Err(format!(
                "ход {}: {}->{} ({}) нелегален",
                i + 1,
                name(mv.from),
                name(mv.to),
                if mv.capture { "взятие" } else { "тихо" }
            ));
        };
        g.apply(found);
    }
    settle(&mut g);

    let want = logged.result.as_str();
    if want.starts_with("прервана") || want.is_empty() {
        return Ok(Outcome::Ok);
    }
    let got = match &g.status {
        Status::Win { side, .. } => format!("победа {}", side_ru(*side)),
        Status::Draw { .. } => "ничья".to_string(),
        _ => "не окончена".to_string(),
    };
    let want_kind = if want.starts_with("победа") {
        want.split('—').next().unwrap_or("").trim().to_string()
    } else if want.starts_with("ничья") {
        "ничья".to_string()
    } else {
        want.to_string()
    };
    if got != want_kind {
        return Err(format!("результат: в логе «{want_kind}», получилось «{got}»"));
    }
    Ok(Outcome::Ok)
}

/// Загружает партию из лога для просмотра: возвращает доску с историей
/// (снимки на каждый полуход), чтобы листать её как обычный разбор.
///
/// В отличие от `check`, здесь правила не перепроверяются: лог может быть
/// записан другой версией движка, и всё равно должен открыться. Поэтому
/// ходы применяются «сыро» (`raw_apply`), а служебные поля (`legal`,
/// `selected`, таймеры) сбрасываются, чтобы доска выглядела как партия,
/// которую только что закончили.
pub fn load_game(path: &Path) -> Option<Game> {
    let text = std::fs::read_to_string(path).ok()?;
    let logged = parse(&text).ok()?;
    let mut g = Game::new(60.0);
    // Природа партии влияет на разбор: в классических режимах нет сумерек,
    // а «бить только вперёд» меняет допустимые ходы.
    g.nature = logged.nature;
    g.capture_forward_only = logged.capture_forward_only;
    if let Some((chess_moves, checkers_moves)) = logged.lengths {
        g.set_twilight_by_moves(true);
        g.set_phase_len(Phase::Chess, chess_moves);
        g.set_phase_len(Phase::Checkers, checkers_moves);
        g.set_move_time_limit(logged.move_time);
    } else {
        // Партия шла «по времени» (или с автосменой): длины в ходах в логе
        // нет, но фазы каждого хода записаны, поэтому разбор всё равно
        // корректен — таймеры в просмотре не идут.
        g.set_twilight_by_moves(false);
        let (chess_len, checkers_len) = logged
            .time_lens
            .unwrap_or((g.chess_len, g.checkers_len));
        g.set_phase_len(Phase::Chess, chess_len.max(1.0) as u8);
        g.set_phase_len(Phase::Checkers, checkers_len.max(1.0) as u8);
        g.chess_len = chess_len;
        g.checkers_len = checkers_len;
        g.auto_phase = logged.auto_phase;
        g.auto_max = logged.auto_max;
    }
    g.mandatory_capture = logged.mandatory_capture;
    g.crown_non_pawns = logged.crown_non_pawns;
    g.king_escape = logged.king_escape;
    g.max_chain = logged.max_chain;
    g.damka_pawn_queen = logged.damka_pawn_queen;
    g.go_traps = logged.go_traps;
    g.mine_mode = logged.mine_mode;
    // Доска ведётся строго по логу: правила не перепроверяем, поэтому
    // откроется любая партия, даже если движок уже играет иначе.
    for row in &logged.moves {
        raw_apply(&mut g, row);
    }
    g.status = Status::Playing;
    g.selected = None;
    g.legal.clear();
    g.chain = None;
    g.trans = 0.0;
    g.paused = false;
    g.pending_promotion = None;
    g.move_twilight_pending = false;
    Some(g)
}

/// Провести ход из лога по доске без проверки правил.
///
/// Механика повторяет `Game::apply`, но без проверок: берём фигуру с
/// исходной клетки, при взятии убираем жертву, при необходимости повышаем
/// фигуру и записываем ход в историю со снимком. Снимок обязателен —
/// по нему работает листание разбора.
///
/// Взятие в шахматах — это всегда клетка приземления (`row.to`), а в
/// шашках — фигура между клетками, её ищет `checker_victim`.
fn raw_apply(g: &mut Game, row: &MoveRow) {
    // Серия взятий в логе — это несколько строк подряд с одной и той же
    // стороной и `from`, равным `to` предыдущей строки. Для подсветки
    // последнего хода помним начало серии (как `Game::apply` в игре).
    let continuation = row.capture
        && !row.stone
        && row.side != g.turn
        && g.last_move.map(|(_, t)| t == row.from).unwrap_or(false);
    let series_from = if continuation {
        g.last_move.map(|(f, _)| f).unwrap_or(row.from)
    } else {
        row.from
    };
    // Смена фазы по логу: при входе в шашечную фазу мины «просыпаются» —
    // так же, как в игре.
    if row.phase != g.phase {
        g.phase = row.phase;
        g.turn = row.side;
        if g.phase == Phase::Checkers {
            // Массовая коронация при входе в шашки (как в `start_phase`):
            // с «Дамки: все» коронуются все фигуры на последнем ряду, с
            // «Дамки: пешки» — только пешки. Без этого разбор показывал их
            // простыми и неверно считал дамочные ходы (BACKLOG #72).
            for r in 0..8 {
                for f in 0..8 {
                    let Some(p) = g.board[r][f] else {
                        continue;
                    };
                    let last = if p.side == Side::White { 7 } else { 0 };
                    if r == last
                        && !p.crowned
                        && (g.crown_non_pawns || p.kind == Kind::Pawn)
                    {
                        let mut d = p;
                        d.crowned = true;
                        g.board[r][f] = Some(d);
                    }
                }
            }
            if g.traps_enabled() {
                let _ = g.fire_all_mines();
            }
        }
        if g.phase == Phase::Chess {
            g.release_held();
            // Превращение пешек после переворота (как `promote_pawns_after_flip`):
            // пешка на последнем ряду — ферзь, а с чипом «Пешка-дамка → ферзь»
            // и коронованная пешка (дамка) на любой клетке. В разборе выбор
            // фигуры не спрашиваем: ставим ферзя.
            for r in 0..8 {
                for f in 0..8 {
                    let Some(p) = g.board[r][f] else {
                        continue;
                    };
                    if p.kind != Kind::Pawn {
                        continue;
                    }
                    let last = if p.side == Side::White { 7 } else { 0 };
                    if r == last || (g.damka_pawn_queen && p.crowned) {
                        let mut q = p;
                        q.kind = Kind::Queen;
                        g.board[r][f] = Some(q);
                    }
                }
            }
        }
    } else {
        g.turn = row.side;
    }
    // Ход-камень: ставим камень, снимаем сработавшие мины, пишем снимок.
    if row.stone {
        let Some(v) = crate::traps::vertex(row.from.0, row.from.1) else {
            return;
        };
        let idx = crate::traps::side_idx(row.side);
        g.go_stones[idx] |= 1u64 << v;
        g.go_pool[idx] = g.go_pool[idx].saturating_sub(1);
        let outcome = g.fire_mines_after_stone(row.side);
        let killed = outcome.killed;
        g.last_move = Some((row.from, row.from));
        g.last_capture = killed.last().map(|(sq, p)| (*sq, *p));
        g.history.push(crate::game::MoveRecord {
            side: row.side,
            kind: Kind::Pawn,
            damka: false,
            from: row.from,
            to: row.from,
            captured: killed.first().map(|(_, p)| (p.side, p.kind)),
            phase: row.phase,
            promo: None,
        });
        g.turn = row.side.other();
        g.snapshots.push(crate::game::Snapshot {
            board: g.board,
            turn: g.turn,
            phase: row.phase,
            last_move: g.last_move,
            last_capture: g.last_capture,
            go_traps: g.go_traps,
            go_stones: g.go_stones,
            go_pool: g.go_pool,
        });
        return;
    }
    let Some(piece) = g.board[row.from.1][row.from.0].take() else {
        return;
    };
    g.clear_fresh(piece.side, row.from);
    let mut captured: Option<(Square, Piece)> = None;
    if row.capture {
        let victim_sq = if row.phase == Phase::Chess {
            Some(row.to)
        } else {
            // Обычное шашечное взятие — чужая фигура МЕЖДУ клетками. Короля
            // же берут «наступлением»: ход встаёт прямо на его клетку, и
            // жертва стоит на клетке приземления (`checker_victim` такой шаг
            // не видит). Без этого взятие короля терялось, а вместе с ним и
            // ранний выход `apply` — король «короновался» (BACKLOG #72).
            checker_victim(g, row.from, row.to, piece.side).or_else(|| {
                let p = g.board[row.to.1][row.to.0]?;
                if p.side != piece.side && p.kind == Kind::King {
                    Some(row.to)
                } else {
                    None
                }
            })
        };
        if let Some(v) = victim_sq {
            if let Some(vp) = g.board[v.1][v.0].take() {
                g.clear_fresh(vp.side, v);
                // «Ловушки»: обычное взятие даёт владельцу срубленной
                // фигуры камни (пешка/шашка — 1, сильная — 2).
                if g.traps_enabled() {
                    let idx = crate::traps::side_idx(vp.side);
                    g.go_pool[idx] =
                        g.go_pool[idx].saturating_add(crate::traps::stone_value(&vp));
                }
                captured = Some((v, vp));
            }
        }
    }
    // Взятие короля заканчивает партию: `apply` в этом случае выходит
    // раньше коронации/превращения, поэтому и разбор не должен их делать
    // (иначе в просмотре король на последнем ряду «коронуется», BACKLOG #72).
    let took_king = captured.map(|(_, p)| p.kind == Kind::King).unwrap_or(false);
    let kind_before = piece.kind;
    let damka = piece.crowned;
    g.board[row.to.1][row.to.0] = Some(piece);
    // У серии взятий `from` — начало серии, `to` — итоговая клетка.
    g.last_move = Some((series_from, row.to));
    // «Ловушки»: фигура, вставшая на мину, гибнет вместе с камнями
    // (король — исключение); в шахматной фазе мины спят.
    let mover_died = if g.phase == Phase::Checkers && g.traps_enabled() {
        !g.fire_mine_on(row.to).killed.is_empty()
    } else {
        false
    };
    if mover_died && captured.is_none() {
        captured = Some((row.to, piece));
    }
    // Коронация/превращение — только если ход не закончил партию: в `apply`
    // ранний выход (взятие короля или гибель на мине) стоит раньше этих
    // правил (BACKLOG #72).
    if !mover_died && !took_king {
        if let Some(mut q) = g.board[row.to.1][row.to.0] {
            let mut changed = false;
            if row.phase == Phase::Checkers {
                let last = if q.side == Side::White { 7 } else { 0 };
                if row.to.1 == last && !q.crowned {
                    q.crowned = true;
                    changed = true;
                }
            } else if q.kind == Kind::Pawn {
                let last = if q.side == Side::White { 7 } else { 0 };
                if row.to.1 == last {
                    q.kind = row.promo.unwrap_or(Kind::Queen);
                    changed = true;
                }
            }
            if changed {
                g.board[row.to.1][row.to.0] = Some(q);
            }
        }
    }
    g.last_capture = captured.map(|(sq, p)| (sq, p));
    g.history.push(crate::game::MoveRecord {
        side: row.side,
        kind: kind_before,
        damka,
        from: row.from,
        to: row.to,
        captured: captured.map(|(_, p)| (p.side, p.kind)),
        phase: row.phase,
        promo: row.promo,
    });
    g.turn = row.side.other();
    g.snapshots.push(crate::game::Snapshot {
        board: g.board,
        turn: g.turn,
        phase: row.phase,
        last_move: g.last_move,
        last_capture: g.last_capture,
        go_traps: g.go_traps,
        go_stones: g.go_stones,
        go_pool: g.go_pool,
    });
}

/// Кого бьёт шашечный ход: первая чужая фигура между «откуда» и «куда»
/// (или прямо на клетке приземления, если короля берут наступлением).
///
/// Идём по диагонали шагами `(sx, sy)` и возвращаем первую встреченную
/// чужую фигуру; своя фигура на пути означает, что ход записан неверно,
/// и тогда жертвы нет. Шаг равен 1 — это обычный тихий ход, взятия нет.
fn checker_victim(g: &Game, from: Square, to: Square, side: Side) -> Option<Square> {
    let (df, dr) = (
        to.0 as i32 - from.0 as i32,
        to.1 as i32 - from.1 as i32,
    );
    let steps = df.abs().max(dr.abs());
    if steps <= 1 {
        return None;
    }
    let (sx, sy) = (df.signum(), dr.signum());
    for k in 1..steps {
        let f = from.0 as i32 + sx * k;
        let r = from.1 as i32 + sy * k;
        if !(0..8).contains(&f) || !(0..8).contains(&r) {
            return None;
        }
        if let Some(p) = g.board[r as usize][f as usize] {
            if p.side != side {
                return Some((f as usize, r as usize));
            }
            return None;
        }
    }
    None
}

/// Список логов: (путь, подпись). Свежие сверху; при `demo` — ещё и
/// демонстрационные партии из `logs/demo`.
///
/// Сортировка по пути, а не по времени файла: имя начинается с даты, так что
/// строковое сравнение даёт хронологию и не зависит от копирования файлов.
pub fn list_logs(demo: bool) -> Vec<(PathBuf, String)> {
    let mut items = list_dir(&crate::logging::logs_dir());
    if demo {
        items.extend(list_dir(&crate::logging::demo_logs_dir()));
    }
    items.sort_by(|a, b| b.0.cmp(&a.0));
    items
}

/// Логи из одной папки: только `.txt`, без `README`, с подписью.
fn list_dir(dir: &Path) -> Vec<(PathBuf, String)> {
    let mut items: Vec<(PathBuf, String)> = Vec::new();
    let Ok(rd) = std::fs::read_dir(dir) else {
        return items;
    };
    for entry in rd.flatten() {
        let p = entry.path();
        if !p.extension().map(|e| e == "txt").unwrap_or(false) {
            continue;
        }
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if name.to_uppercase().starts_with("README") {
            continue;
        }
        items.push((p.clone(), log_caption(&p)));
    }
    items
}

/// Короткая строка для списка логов: имя файла, режим и результат.
///
/// Читаются только первые 20 строк: нужные поля лежат в шапке, а целиком
/// разбирать файл ради подписи в списке слишком дорого. Если в логе нет
/// строки результата (партия прервана), остаётся одно имя файла.
pub fn log_caption(path: &Path) -> String {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .trim_end_matches(".txt")
        .to_string();
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let mut result = String::new();
    let mut mode = String::new();
    for line in text.lines().take(20) {
        if let Some(r) = line.strip_prefix("Результат: ") {
            result = r.trim().to_string();
        } else if let Some(m) = line.strip_prefix("Режим: ") {
            mode = m.trim().to_string();
        }
    }
    if result.is_empty() {
        name
    } else {
        format!("{name} · {mode} · {result}")
    }
}

/// Прокрутить переходы сумерек, чтобы следующий ход делался в новой фазе.
///
/// `tick` двигает анимации и таймеры: за один вызов фаза может не
/// переключиться, если идёт переход. Поэтому крутим «время» шагами по 0.1 с,
/// пока не останется незавершённых переходов. Ограничение `guard` страхует
/// от зацикливания, если состояние так и не успокоится: лучше сдвиг фазы
/// в отчёте, чем зависание проверки.
fn settle(g: &mut Game) {
    let mut guard = 0;
    while !g.is_over() && guard < 2000 {
        if g.pending_promotion.is_some() {
            g.choose_promotion(Kind::Queen);
        }
        if g.trans == 0.0 && !g.move_twilight_pending && g.pending_promotion.is_none() {
            break;
        }
        g.tick(0.1);
        guard += 1;
    }
}

/// Сторона по-русски для строки результата — как в логе.
fn side_ru(side: Side) -> &'static str {
    match side {
        Side::White => "белые",
        Side::Black => "чёрные",
    }
}

/// Клетка в шахматной нотации: `(0, 0)` → `a1`.
fn name(sq: (usize, usize)) -> String {
    format!("{}{}", (b'a' + sq.0 as u8) as char, sq.1 + 1)
}

/// Разбирает текст лога в настройки и список ходов.
///
/// Разбор построчный и терпимый к деталям: неизвестные строки пропускаются,
/// ошибки в них не считаются фатальными. Причины две: лог пишется разными
/// версиями игры, и в нём есть человекочитаемые строки, которые не обязаны
/// разбираться.
///
/// Заголовок «Смена фаз» имеет три формы: по времени, случайная автосмена
/// и по ходам. Для проверки важна только последняя, причём в двух видах —
/// новый (`шахматы C, шашки K`) и старый (`N полных хода` на обе фазы).
fn parse(text: &str) -> Result<Logged, String> {
    let mut logged = Logged {
        lengths: None,
        time_lens: None,
        auto_max: 60.0,
        auto_phase: false,
        time_mode: false,
        nature: crate::game::Nature::Hybrid,
        capture_forward_only: false,
        move_time: 60.0,
        mandatory_capture: true,
        crown_non_pawns: true,
        king_escape: true,
        max_chain: false,
        // Старые логи без строки «Пешка-дамка» игрались по старому правилу.
        damka_pawn_queen: false,
        go_traps: false,
        mine_mode: crate::game::MineMode::All,
        result: String::new(),
        moves: Vec::new(),
    };
    for line in text.lines() {
        let line = line.trim_end();
        if let Some(rest) = line.strip_prefix("Код правил партии: ") {
            // «Код правил партии: SVEN-AY2RG · зерно: …» — бит 5 (max_chain)
            // в отдельных строках шапки не пишется (BACKLOG #71).
            let code = rest.split_whitespace().next().unwrap_or("");
            if let Some(r) = crate::rulecode::decode(code) {
                logged.max_chain = r.max_chain;
            }
        } else if let Some(rest) = line.strip_prefix("Смена фаз: ") {
            if let Some(pos) = rest.find("время хода ") {
                let tail = &rest[pos + "время хода ".len()..];
                let num: String = tail.chars().take_while(|c| c.is_ascii_digit()).collect();
                if let Ok(v) = num.parse::<f32>() {
                    logged.move_time = v;
                }
            }
            if rest.starts_with("по времени") {
                logged.time_mode = true;
            } else if rest.contains("случайно") {
                logged.auto_phase = true;
            } else if let Some(pos) = rest.find("шахматы ") {
                // новый формат: шахматы C, шашки K
                let after = &rest[pos + "шахматы ".len()..];
                let c: String = after.chars().take_while(|ch| ch.is_ascii_digit()).collect();
                let k = after
                    .find("шашки ")
                    .map(|i| {
                        after[i + "шашки ".len()..]
                            .chars()
                            .take_while(|ch| ch.is_ascii_digit())
                            .collect::<String>()
                    })
                    .unwrap_or_default();
                if let (Ok(c), Ok(k)) = (c.parse::<u8>(), k.parse::<u8>()) {
                    logged.lengths = Some((c, k));
                }
            } else if let Some(pos) = rest.find("полных хода") {
                // старый формат: N полных хода для обеих фаз
                let before = rest[..pos].trim_end();
                let num: String = before
                    .chars()
                    .rev()
                    .take_while(|c| c.is_ascii_digit())
                    .collect::<String>()
                    .chars()
                    .rev()
                    .collect();
                if let Ok(n) = num.parse::<u8>() {
                    logged.lengths = Some((n, n));
                }
            }
        } else if let Some(rest) = line.strip_prefix("Время фаз: ") {
            // «Время фаз: шахматы 5 с, шашки 60 с» — режим по времени.
            let pick = |key: &str| {
                rest.find(key)
                    .and_then(|i| {
                        rest[i + key.len()..]
                            .split(|c: char| !c.is_ascii_digit() && c != '.')
                            .find(|s| !s.is_empty())
                            .and_then(|s| s.parse::<f32>().ok())
                    })
            };
            if let (Some(c), Some(k)) = (pick("шахматы "), pick("шашки ")) {
                logged.time_lens = Some((c, k));
            }
        } else if let Some(rest) = line.strip_prefix("Автосмена сумерек: ") {
            // «Автосмена сумерек: случайно 10–30 с».
            logged.auto_phase = true;
            let num: String = rest
                .chars()
                .skip_while(|c| !c.is_ascii_digit())
                .take_while(|c| c.is_ascii_digit())
                .collect();
            // В строке два числа: минимум 10 и максимум; максимум — после тире.
            let after = rest.rsplit('–').next().unwrap_or(rest);
            let max_num: String = after
                .chars()
                .skip_while(|c| !c.is_ascii_digit())
                .take_while(|c| c.is_ascii_digit())
                .collect();
            if let Ok(v) = max_num.parse::<f32>() {
                logged.auto_max = v;
            }
            let _ = num;
        } else if let Some(rest) = line.strip_prefix("Природа партии: ")
            .or_else(|| line.strip_prefix("Режим: "))
        {
            logged.nature = if rest.contains("шашки") {
                crate::game::Nature::Checkers
            } else if rest.contains("сумерки") {
                crate::game::Nature::Hybrid
            } else {
                crate::game::Nature::Chess
            };
        } else if let Some(rest) = line.strip_prefix("Бить только вперёд: ") {
            logged.capture_forward_only = rest.trim().starts_with("вкл");
        } else if line.starts_with("Обязательное взятие:") {
            logged.mandatory_capture = line.ends_with("вкл");
        } else if line.starts_with("Коронация не-пешек:") {
            logged.crown_non_pawns = line.ends_with("вкл");
        } else if line.starts_with("Король уходит от боя:") {
            logged.king_escape = line.ends_with("вкл");
        } else if let Some(rest) = line
            .strip_prefix("Ловушки: ")
            .or_else(|| line.strip_prefix("Ловушки го: "))
            .or_else(|| line.strip_prefix("Traps: "))
        {
            // «Ловушки: вкл/выкл»; в не-русских логах значение — on/off.
            // Старые логи (до переименования) — «Ловушки го: …».
            let v = rest.trim();
            logged.go_traps = v.starts_with("вкл") || v.starts_with("on");
        } else if let Some(rest) = line
            .strip_prefix("Мина: ")
            .or_else(|| line.strip_prefix("Mine: "))
        {
            // «Мина: для всех / антидамка / задержание» (en: for all / anti-damka / detention).
            let v = rest.trim();
            logged.mine_mode = if v.contains("антидамка") || v.contains("anti-damka") {
                crate::game::MineMode::AntiDamka
            } else if v.contains("задерж") || v.contains("detain") {
                crate::game::MineMode::Detain
            } else {
                crate::game::MineMode::All
            };
        } else if line.starts_with("Пешка-дамка") || line.starts_with("Crowned pawn") {
            // Русская и английская шапка (в не-русских локализациях строки
            // журнала пишутся по-английски). Строка лога повторяет чип:
            // «Пешка-дамка → ферзь» / «Пешка-дамка → пешка»; старые логи
            // с двоеточием после «Пешка-дамка» читаются так же — решает
            // последнее слово строки.
            let l = line.trim_end();
            logged.damka_pawn_queen = l.ends_with("ферзь") || l.ends_with("queen");
        } else if let Some(rest) = line.strip_prefix("Результат: ") {
            logged.result = rest.trim().to_string();
        }
        // ход: «1\tБелые\tПешка\th2-h4\t—\tшахматы»
        let parts: Vec<&str> = line.split('\t').collect();
        if parts.len() == 6 && parts[0].chars().all(|c| c.is_ascii_digit()) {
            let mv = parts[3].trim();
            let phase = match parts[5].trim() {
                "шашки" => Phase::Checkers,
                _ => Phase::Chess,
            };
            let side = if parts[1].trim() == "Белые" {
                Side::White
            } else {
                Side::Black
            };
            // Ход-камень: в колонке фигуры «Камень»/«Stone», в координатах —
            // одна точка (from == to).
            let is_stone = parts[2].trim() == "Камень" || parts[2].trim() == "Stone";
            if is_stone {
                let from = parse_sq(mv).ok_or_else(|| format!("точка «{mv}»"))?;
                logged.moves.push(MoveRow {
                    side,
                    from,
                    to: from,
                    capture: false,
                    phase,
                    stone: true,
                    promo: None,
                });
            } else {
                let from = parse_sq(&mv[..2]).ok_or_else(|| format!("клетка «{mv}»"))?;
                let to = parse_sq(&mv[3..5]).ok_or_else(|| format!("клетка «{mv}»"))?;
                // «x» в координатах — не всегда взятие: тихий ход, кончившийся
                // гибелью фигуры на мине, тоже пишется с «x», а в колонке
                // «Взятие» стоит она сама (сторона хода). Настоящее взятие —
                // когда снята фигура соперника; тогда сторона в колонке чужая.
                // Раньше такой ход искался как взятие и объявлялся нелегальным
                // (BACKLOG #66).
                let victim = parts[4].trim();
                let killed_self = victim
                    .split_whitespace()
                    .next()
                    .map(|w| w == parts[1].trim())
                    .unwrap_or(false);
                // Суффикс превращения: `e7-e8=К` (кириллица) или `e7-e8=N`
                // (латиница — в не-русских логах). Старый лог без суффикса —
                // превращение в ферзя, как и было.
                let promo = parse_promo(&mv[5..]);
                logged.moves.push(MoveRow {
                    side,
                    from,
                    to,
                    capture: mv.contains('x') && !killed_self,
                    phase,
                    stone: false,
                    promo,
                });
            }
        }
    }
    Ok(logged)
}

/// Клетка вида `e4` → `(4, 3)`.
///
/// Буква разбирается как цифра в 36-ричной системе: `'a'` даёт 10, `'h'` — 17,
/// поэтому вычитанием 10 получается номер вертикали. Проверка `checked_sub`
/// отсекает символы раньше `'a'`, а сравнение с 8 — всё, что правее `'h'`.
fn parse_sq(s: &str) -> Option<(usize, usize)> {
    let b = s.as_bytes();
    if b.len() != 2 {
        return None;
    }
    let f = (b[0] as char).to_digit(36)? as usize;
    let r = (b[1] as char).to_digit(10)? as usize;
    let file = f.checked_sub(10)?; // 'a'..'h' -> 0..7
    let rank = r.checked_sub(1)?;
    if file < 8 && rank < 8 {
        Some((file, rank))
    } else {
        None
    }
}

/// Суффикс превращения из координат хода: `=Ф`/`=Q`, `=К`/`=N`, `=С`/`=B`,
/// `=Л`/`=R`. Всё остальное (включая пустую строку) — `None`.
fn parse_promo(tail: &str) -> Option<Kind> {
    let t = tail.trim().strip_prefix('=')?;
    match t {
        "Ф" | "Q" => Some(Kind::Queen),
        "К" | "N" => Some(Kind::Knight),
        "С" | "B" => Some(Kind::Bishop),
        "Л" | "R" => Some(Kind::Rook),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Чип «Пешка-дамка → ферзь» читается из шапки лога; старый лог без
    /// строки — «чип выключен» (тогда партия игралась по прежнему правилу).
    #[test]
    fn load_game_reads_damka_pawn_queen_from_header() {
        let make = |chip_line: &str| {
            format!(
                "Партия «ShatMat»\n\
                 Версия: 0.25.0\n\
                 Режим: с компьютером (средне)\n\
                 Время фаз: шахматы 20 с, шашки 10 с\n\
                 Обязательное взятие: вкл\n\
                 {chip_line}\n\
                 Результат: победа белые — король взят\n\
                 \n\
                 1\tБелые\tПешка\ta2-a4\t—\tшахматы\n\
                 2\tЧёрные\tПешка\td7-d5\t—\tшахматы\n"
            )
        };
        let path = std::env::temp_dir().join("shatmat_damka_chip_log_test.txt");
        for (line, want) in [
            ("Пешка-дамка → ферзь", true),
            ("Пешка-дамка: ферзь", true),
            ("Пешка-дамка → пешка", false),
            ("Пешка-дамка: пешка", false),
            ("", false),
        ] {
            std::fs::write(&path, make(line)).expect("временный лог");
            let loaded = load_game(&path);
            let _ = std::fs::remove_file(&path);
            let game = loaded.expect("лог открывается");
            assert_eq!(game.damka_pawn_queen, want, "строка {line:?}");
        }
    }

    /// Лог партии «по времени» тоже должен открываться в просмотре:
    /// длин фаз в ходах там нет, но фазы каждого хода записаны.
    #[test]
    fn load_game_accepts_time_mode_log() {
        let text = concat!(
            "Партия «ShatMat»\n",
            "Версия: 0.22.5\n",
            "Режим: с компьютером (средне)\n",
            "Время фаз: шахматы 20 с, шашки 10 с\n",
            "Обязательное взятие: вкл\n",
            "Результат: победа белые — король взят\n",
            "\n",
            "1\tБелые\tПешка\ta2-a4\t—\tшахматы\n",
            "2\tЧёрные\tПешка\td7-d5\t—\tшахматы\n",
        );
        let path = std::env::temp_dir().join("shatmat_time_mode_log_test.txt");
        std::fs::write(&path, text).expect("временный лог");
        let loaded = load_game(&path);
        let _ = std::fs::remove_file(&path);
        let game = loaded.expect("лог «по времени» открывается");
        assert_eq!(game.history.len(), 2, "оба хода прочитаны");
    }

    /// Случайная партия тем же ГПСЧ, что и генератор эталонов.
    ///
    /// Вынесено из `generate_reference_logs`, чтобы регрессия #66 гоняла ровно
    /// те же партии, что попадают в эталоны, и не повторяла генератор.
    fn random_game(nature: crate::game::Nature, seed: u64, traps: bool) -> Game {
        let mut g = Game::new_nature(60.0, nature);
        if nature == crate::game::Nature::Hybrid {
            g.set_phase_len(Phase::Chess, 6);
            g.set_phase_len(Phase::Checkers, 4);
            g.set_twilight_by_moves(true);
            g.max_chain = true;
            g.king_escape = true;
        }
        g.go_traps = traps;
        g.mandatory_capture = true;
        g.crown_non_pawns = true;
        g.promotion_choice = false;
        g.draw_plies = 20;
        g.seed_rng(seed);
        let mut s = seed | 1;
        let mut plies = 0usize;
        while !g.is_over() && plies < 600 {
            let mut guard = 0;
            while !g.is_over() && guard < 600 {
                if g.pending_promotion.is_some() {
                    g.choose_promotion(Kind::Queen);
                }
                if g.trans == 0.0 && !g.move_twilight_pending && g.pending_promotion.is_none() {
                    break;
                }
                g.tick(0.1);
                guard += 1;
            }
            if g.is_over() {
                break;
            }
            let moves = g.all_moves();
            if moves.is_empty() {
                g.tick(0.1);
                continue;
            }
            s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let mv = moves[((s >> 33) as usize) % moves.len()];
            g.apply(mv);
            plies += 1;
        }
        g
    }

    /// Итог партии в том же виде, в каком его пишет лог.
    fn result_text(g: &Game) -> String {
        match &g.status {
            Status::Win { side, reason } => format!(
                "победа {} — {}",
                if *side == Side::White { "белые" } else { "чёрные" },
                reason
            ),
            Status::Draw { reason } => format!("ничья — {reason}"),
            _ => "не завершена".to_string(),
        }
    }

    /// Просмотр партии: у серии взятий подсветка последнего хода — от начала
    /// серии до итоговой клетки (как в игре), у камня — точка постановки.
    /// Генератор эталонных логов для регрессии (`tests/logs/*.txt`).
    ///
    /// Не входит в обычный прогон (`#[ignore]`): запускается вручную, когда
    /// нужно пересобрать эталоны после намеренного изменения правил:
    /// `cargo test --release generate_reference_logs -- --ignored --nocapture`.
    /// Играются случайные легальные партии (свой ГПСЧ на каждую): гибрид,
    /// шахматы, шашки и гибрид с «Ловушками».
    #[test]
    #[ignore]
    fn generate_reference_logs() {
        let dir = std::path::Path::new("tests/logs");
        std::fs::create_dir_all(dir).expect("каталог эталонов");
        let specs: [(&str, crate::game::Nature, u64, bool); 4] = [
            ("hybrid_random.txt", crate::game::Nature::Hybrid, 0x1111_2222_3333_4444, false),
            ("chess_random.txt", crate::game::Nature::Chess, 0x5555_6666_7777_8888, false),
            ("checkers_random.txt", crate::game::Nature::Checkers, 0x9999_AAAA_BBBB_CCCC, false),
            ("hybrid_traps_random.txt", crate::game::Nature::Hybrid, 0xABCD_0000_0001_0101, true),
        ];
        for (name, nature, seed, traps) in specs {
            let g = random_game(nature, seed, traps);
            let result = result_text(&g);
            let text = crate::logging::format_game_log(
                &g,
                "2026-12-18 12:00:00",
                "2026-12-18 12:05:00",
                "вдвоём",
                &result,
                seed,
            );
            println!("=== {name}: plies {}, result: {result}", g.history.len());
            std::fs::write(dir.join(name), text).expect("эталон записан");
        }
    }

    /// Регрессия правил по эталонным логам (`tests/logs/*.txt`) — в обычном
    /// `cargo test`, а не только руками через `--replay`.
    ///
    /// Эталоны: гибрид, только шахматы, только шашки и гибрид с «Ловушками».
    /// Каждый обязан воспроизвестись без расхождений: все ходы легальны и
    /// итог совпадает. Если после правки правил лог перестал идти — тест
    /// падает и показывает, на каком ходу. Пересобрать эталоны (после
    /// намеренного изменения правил): `cargo test --release
    /// generate_reference_logs -- --ignored --nocapture`.
    #[test]
    fn reference_logs_replay_cleanly() {
        let dir = std::path::Path::new("tests/logs");
        let mut files: Vec<std::path::PathBuf> = std::fs::read_dir(dir)
            .expect("каталог эталонных логов tests/logs")
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().map(|e| e == "txt").unwrap_or(false))
            .collect();
        files.sort();
        assert!(files.len() >= 4, "эталонных логов должно быть не меньше 4: {files:?}");
        let mut names = Vec::new();
        for f in &files {
            names.push(f.file_name().unwrap().to_string_lossy().to_string());
            match check(f) {
                Ok(Outcome::Ok) => {}
                Ok(Outcome::Skip(why)) => panic!("{}: эталон пропущен — {why}", f.display()),
                Ok(Outcome::PhaseShift(why)) => {
                    panic!("{}: сдвиг фазы в эталоне — {why}", f.display())
                }
                Err(e) => panic!("{}: эталон не воспроизвёлся — {e}", f.display()),
            }
        }
        assert!(names.iter().any(|n| n == "hybrid_random.txt"));
        assert!(names.iter().any(|n| n == "chess_random.txt"));
        assert!(names.iter().any(|n| n == "checkers_random.txt"));
        assert!(names.iter().any(|n| n == "hybrid_traps_random.txt"));
    }

    /// #71: «Брать только самую длинную серию» (max_chain) читается из кода
    /// правил партии в шапке лога — отдельной строки в логе нет. Раньше
    /// проверка шла с max_chain = false, и набор допустимых взятий был шире
    /// (строгая проверка «Цепочка: максимум» не выполнялась).
    #[test]
    fn check_reads_max_chain_from_rules_code() {
        let path = std::path::Path::new("tests/logs/hybrid_random.txt");
        let g = load_game(path).expect("эталонный лог открывается");
        assert!(g.max_chain, "hybrid_random.txt игрался с «самой длинной серией»");
        // А в шахматном эталоне max_chain не при чём — бит снят.
        let chess = load_game(std::path::Path::new("tests/logs/chess_random.txt"))
            .expect("шахматный эталон открывается");
        assert!(!chess.max_chain);
    }

    #[test]
    fn raw_apply_highlights_whole_capture_series() {
        let mut g = Game::new(20.0);
        g.phase = Phase::Checkers;
        g.mandatory_capture = false;
        g.board = [[None; 8]; 8];
        g.board[0][0] = Some(Piece::new(Side::White, Kind::King)); // a1
        g.board[7][0] = Some(Piece::new(Side::Black, Kind::King)); // a8
        let mut damka = Piece::new(Side::White, Kind::Pawn);
        damka.crowned = true;
        g.board[1][1] = Some(damka); // b2 — белая дамка
        g.board[2][2] = Some(Piece::new(Side::Black, Kind::Pawn)); // c3
        g.board[4][4] = Some(Piece::new(Side::Black, Kind::Pawn)); // e5
        g.board[6][0] = Some(Piece::new(Side::Black, Kind::Pawn)); // a7
        g.turn = Side::White;
        let row = |side, from, to, capture, stone| MoveRow {
            side,
            from,
            to,
            capture,
            phase: Phase::Checkers,
            stone,
            promo: None,
        };
        // b2×c3 → d4, затем d4×e5 → f6 — одна серия одного хода.
        raw_apply(&mut g, &row(Side::White, (1, 1), (3, 3), true, false));
        assert_eq!(g.last_move, Some(((1, 1), (3, 3))), "первый отрезок");
        raw_apply(&mut g, &row(Side::White, (3, 3), (5, 5), true, false));
        assert_eq!(
            g.last_move,
            Some(((1, 1), (5, 5))),
            "серия: подсветка от начала до итоговой клетки"
        );
        assert_eq!(
            g.snapshots.last().map(|s| s.last_move),
            Some(Some(((1, 1), (5, 5)))),
            "снимок для листания хранит то же"
        );
        // Ход соперника — подсветка переходит на него.
        raw_apply(&mut g, &row(Side::Black, (0, 6), (1, 5), false, false));
        assert_eq!(g.last_move, Some(((0, 6), (1, 5))));

        // Ход-камень: last_move — точка постановки (from == to).
        let mut t = Game::new(20.0);
        t.phase = Phase::Checkers;
        t.go_traps = true;
        t.mandatory_capture = false;
        t.board = [[None; 8]; 8];
        t.board[0][0] = Some(Piece::new(Side::White, Kind::King)); // a1
        t.board[7][0] = Some(Piece::new(Side::Black, Kind::King)); // a8
        t.go_pool = [1, 0];
        t.turn = Side::White;
        raw_apply(&mut t, &row(Side::White, (4, 4), (4, 4), false, true));
        assert_eq!(t.last_move, Some(((4, 4), (4, 4))));
        let v = crate::traps::vertex(4, 4).expect("точка (4,4)");
        assert!(t.go_stones[0] & (1u64 << v) != 0, "камень поставлен");
    }

    /// BACKLOG #66: «x» в таблице ходов — не всегда взятие.
    ///
    /// Тихий ход, кончившийся гибелью самой фигуры на мине, движок тоже
    /// записывает с `x`, а в колонке «Взятие» ставит погибшую фигуру — то
    /// есть сторону хода. `parse` обязан отличить это от настоящего взятия.
    #[test]
    fn parse_distinguishes_quiet_mine_death_from_capture() {
        let text = concat!(
            "1\tБелые\tШашка\td4xe5\tБелые Шашка\tшашки\n",
            "2\tБелые\tШашка\td4xf6\tЧёрные Шашка\tшашки\n",
        );
        let logged = parse(text).expect("лог разбирается");
        assert_eq!(logged.moves.len(), 2);
        assert!(
            !logged.moves[0].capture,
            "тихий ход на мину — не взятие, хотя в логе стоит x"
        );
        assert!(logged.moves[1].capture, "взятие чужой фигуры — взятие");
    }

    /// #73: выбранная при превращении фигура пишется в лог суффиксом
    /// (`e7-e8=К` / `=N`) и читается обратно; старый лог без суффикса —
    /// превращение в ферзя, как и было.
    #[test]
    fn parse_reads_promotion_choice_suffix() {
        let text = concat!(
            "1\tБелые\tПешка\te7-e8=К\t—\tшахматы\n",
            "2\tБелые\tПешка\ta7-a8=Q\t—\tшахматы\n",
            "3\tБелые\tПешка\tb7-b8=С\t—\tшахматы\n",
            "4\tБелые\tПешка\tc7-c8=Л\t—\tшахматы\n",
            "5\tБелые\tПешка\td7-d8\t—\tшахматы\n",
            "6\tБелые\tПешка\tb2xc3=R\t—\tшахматы\n",
        );
        let logged = parse(text).expect("лог разбирается");
        assert_eq!(logged.moves[0].promo, Some(Kind::Knight));
        assert_eq!(logged.moves[1].promo, Some(Kind::Queen));
        assert_eq!(logged.moves[2].promo, Some(Kind::Bishop));
        assert_eq!(logged.moves[3].promo, Some(Kind::Rook));
        assert_eq!(logged.moves[4].promo, None, "старый лог — ферзь");
        assert_eq!(logged.moves[5].promo, Some(Kind::Rook), "взятие с превращением");
    }

    /// BACKLOG #66: случайные партии с «Ловушками» должны воспроизводиться.
    ///
    /// До исправления `parse` тихий ход на мине считался взятием, и `check`
    /// искал для него взятие: «ход … (взятие) нелегален». Первые 14 сидов —
    /// та выборка, на которой расхождение и нашли (падали сиды 6 и 7);
    /// сиды около эталонного 0x…0101 — второй пример (0x…0126/0x…0127).
    /// Для каждого лога сверяется и `load_game`: доска, камни, пул и `go_fresh`
    /// обязаны совпасть с исходной партией.
    #[test]
    fn random_traps_games_replay_cleanly() {
        let dir = std::env::temp_dir().join(format!(
            "shatmat_replay66_traps_{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).expect("каталог для логов регрессии");
        let seeds: Vec<u64> = (0..14u64)
            .chain(0xABCD_0000_0001_0121..=0xABCD_0000_0001_0130)
            .collect();
        let mut failures = Vec::new();
        let mut covered = 0usize;
        for seed in seeds {
            let g = random_game(crate::game::Nature::Hybrid, seed, true);
            // Партия должна содержать тихий ход, кончившийся гибелью на мине,
            // — иначе регрессия #66 (разбор «x») этим сидом не проверяется.
            if g.history.iter().any(|m| {
                m.from != m.to && matches!(m.captured, Some((s, _)) if s == m.side)
            }) {
                covered += 1;
            }
            let text = crate::logging::format_game_log(
                &g,
                "2026-12-18 12:00:00",
                "2026-12-18 12:05:00",
                "вдвоём",
                &result_text(&g),
                seed,
            );
            let path = dir.join(format!("hybrid_traps_{seed:016X}.txt"));
            std::fs::write(&path, &text).expect("лог регрессии");
            match check(&path) {
                Ok(Outcome::Ok) => {}
                Ok(Outcome::Skip(why)) => failures.push(format!("{seed:016X}: пропуск — {why}")),
                Ok(Outcome::PhaseShift(why)) => {
                    failures.push(format!("{seed:016X}: сдвиг фазы — {why}"))
                }
                Err(e) => failures.push(format!("{seed:016X}: {e}")),
            }
            // Просмотр (`load_game`) тоже обязан восстановить доску и состояние
            // ловушек: камни, пул и «недвинутые» фигуры выводятся из ходов.
            // Флаги дамки/короля (и счётчики `go_*`) в логах с ловушками здесь
            // не сверяем: у старых логов с минами остаётся особый случай —
            // смена фазы после последнего хода без следующей строки в логе
            // (BACKLOG #72); обычные логи проверяет
            // `load_game_reproduces_flip_transformations`.
            let viewed = load_game(&path).expect("лог открывается в просмотре");
            for r in 0..8 {
                for f in 0..8 {
                    assert!(
                        g.board[r][f].is_some() == viewed.board[r][f].is_some(),
                        "{seed:016X}: load_game разошёлся на {}",
                        name((f, r))
                    );
                }
            }
            assert_eq!(viewed.go_stones, g.go_stones, "{seed:016X}: камни в load_game");
            assert_eq!(viewed.go_pool, g.go_pool, "{seed:016X}: пул камней в load_game");
            assert_eq!(viewed.go_fresh, g.go_fresh, "{seed:016X}: свежесть в load_game");
        }
        let _ = std::fs::remove_dir_all(&dir);
        assert!(
            covered > 0,
            "в выборке нет гибели на мине — регрессия #66 не покрыта"
        );
        assert!(
            failures.is_empty(),
            "логи с «Ловушками» не воспроизвелись: {failures:#?}"
        );
    }


    /// #72: `load_game`/`raw_apply` повторяет превращения при смене фаз:
    /// массовую коронацию при входе в шашки и превращение пешек после
    /// переворота. Раньше вид фигуры и `crowned` в разборе расходились с
    /// исходной партией (12 из 30 сидов).
    #[test]
    fn load_game_reproduces_flip_transformations() {
        let dir = std::env::temp_dir().join(format!(
            "shatmat_replay72_{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).expect("каталог для логов #72");
        for seed in 0..30u64 {
            let g = random_game(crate::game::Nature::Hybrid, seed, false);
            let text = crate::logging::format_game_log(
                &g,
                "2026-12-18 12:00:00",
                "2026-12-18 12:05:00",
                "вдвоём",
                &result_text(&g),
                seed,
            );
            let path = dir.join(format!("hybrid_{seed:016X}.txt"));
            std::fs::write(&path, &text).expect("лог #72");
            let viewed = load_game(&path).expect("лог открывается в просмотре");
            for r in 0..8 {
                for f in 0..8 {
                    assert_eq!(
                        viewed.board[r][f].map(|p| (p.kind, p.crowned)),
                        g.board[r][f].map(|p| (p.kind, p.crowned)),
                        "сид {seed:016X}: вид/корона в load_game на {}",
                        name((f, r))
                    );
                }
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

}
