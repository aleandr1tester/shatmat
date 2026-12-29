//! Ядро DOM-версии ShatMat (wasm): правила игры, код правил, лог, i18n.
//!
//! Отдельная сборка без egui/eframe (лёгкая, ~0.5 МБ): новый интерфейс
//! `docs/web/v2/` написан на HTML/CSS/JS и вызывает этот модуль через
//! wasm-bindgen. ИИ по-прежнему считается в Web Worker (`ai_worker`),
//! сеть — на JS по тому же протоколу релея, что и canvas-версия.
//!
//! `Core` хранит одну партию; JS раз в кадр зовёт `tick(dt)` и `state_json()`
//! и перерисовывает DOM по снимку. Скрытые/экспериментальные расширения
//! («Ловушки», мины) сюда не подключены — выключены, как и по умолчанию.
#![allow(dead_code, unused_imports)]

#[cfg(target_arch = "wasm32")]
#[path = "../i18n.rs"]
mod i18n;
#[cfg(target_arch = "wasm32")]
#[path = "../logging.rs"]
mod logging;
#[cfg(target_arch = "wasm32")]
#[path = "../net_min.rs"]
mod net;
#[cfg(target_arch = "wasm32")]
#[path = "../traps.rs"]
mod traps;
#[cfg(target_arch = "wasm32")]
#[path = "../rulecode.rs"]
mod rulecode;
#[cfg(target_arch = "wasm32")]
#[path = "../game.rs"]
mod game;
#[cfg(target_arch = "wasm32")]
#[path = "../ai.rs"]
mod ai;

#[cfg(target_arch = "wasm32")]
mod web {
    use std::fmt::Write as _;

    use wasm_bindgen::prelude::*;

    use crate::game::{Game, Kind, Move, Nature, Phase, Side, Square, Status};
    use crate::rulecode;

    fn jstr(s: &str) -> String {
        let mut o = String::with_capacity(s.len() + 2);
        o.push('"');
        for c in s.chars() {
            match c {
                '"' => o.push_str("\\\""),
                '\\' => o.push_str("\\\\"),
                '\n' => o.push_str("\\n"),
                '\r' => o.push_str("\\r"),
                '\t' => o.push_str("\\t"),
                c if (c as u32) < 0x20 => {
                    o.push_str(&format!("\\u{:04x}", c as u32));
                }
                c => o.push(c),
            }
        }
        o.push('"');
        o
    }

    fn side_ch(s: Side) -> &'static str {
        match s {
            Side::White => "w",
            Side::Black => "b",
        }
    }

    fn kind_ch(k: Kind) -> &'static str {
        match k {
            Kind::Pawn => "p",
            Kind::Knight => "n",
            Kind::Bishop => "b",
            Kind::Rook => "r",
            Kind::Queen => "q",
            Kind::King => "k",
        }
    }

    fn kind_from(s: &str) -> Option<Kind> {
        match s {
            "p" | "pawn" => Some(Kind::Pawn),
            "n" | "knight" => Some(Kind::Knight),
            "b" | "bishop" => Some(Kind::Bishop),
            "r" | "rook" => Some(Kind::Rook),
            "q" | "queen" => Some(Kind::Queen),
            "k" | "king" => Some(Kind::King),
            _ => None,
        }
    }

    fn sq_json(sq: Option<Square>) -> String {
        match sq {
            Some((f, r)) => format!("[{f},{r}]"),
            None => "null".to_string(),
        }
    }

    fn get(obj: &JsValue, key: &str) -> Option<JsValue> {
        js_sys::Reflect::get(obj, &JsValue::from_str(key)).ok()
    }
    fn jb(obj: &JsValue, key: &str, def: bool) -> bool {
        get(obj, key).and_then(|v| v.as_bool()).unwrap_or(def)
    }
    fn jf(obj: &JsValue, key: &str, def: f32) -> f32 {
        get(obj, key)
            .and_then(|v| v.as_f64())
            .map(|v| v as f32)
            .filter(|v| v.is_finite())
            .unwrap_or(def)
    }
    fn js(obj: &JsValue, key: &str) -> Option<String> {
        get(obj, key).and_then(|v| v.as_string())
    }

    #[wasm_bindgen]
    pub struct Core {
        game: Game,
        rules: rulecode::Rules,
        promotion_ends_chain: bool,
        move_timer: bool,
    }

    #[wasm_bindgen]
    impl Core {
        #[wasm_bindgen(constructor)]
        pub fn new() -> Core {
            crate::i18n::init();
            let game = Game::new(60.0);
            let rules = rulecode::Rules::from_game(&game);
            Core {
                promotion_ends_chain: game.promotion_ends_chain,
                move_timer: game.move_timer,
                game,
                rules,
            }
        }

        /// Версия DOM-оболочки: `v0.0.1d_<версия ядра>` (вторая часть — из Cargo.toml).
        pub fn version_label(&self) -> String {
            format!("v0.0.1d_{}", env!("CARGO_PKG_VERSION"))
        }

        // ------------------------- язык / переводы -------------------------

        /// Текущий код языка (`ru`, `en`, …).
        pub fn lang(&self) -> String {
            crate::i18n::current().code().to_string()
        }

        /// Переключить язык интерфейса (сохраняется в cookie `shatmat.lang`).
        pub fn set_lang(&mut self, code: &str) -> bool {
            if let Some(lang) = crate::i18n::Lang::from_code(code) {
                crate::i18n::set_lang(lang);
                true
            } else {
                false
            }
        }

        /// Перевод строки-идентификатора (как в canvas-версии; неизвестные — как есть).
        pub fn tr(&self, s: &str) -> String {
            crate::i18n::tr_owned(s.to_string())
        }

        // ------------------------- правила -------------------------

        /// Применить правила из JS-объекта (поля — как в `rules` настроек v2).
        pub fn set_rules(&mut self, obj: JsValue) {
            let mut r = rulecode::Rules::from_game(&self.game);
            if let Some(v) = js(&obj, "nature") {
                r.nature = match v.as_str() {
                    "chess" => Nature::Chess,
                    "checkers" => Nature::Checkers,
                    _ => Nature::Hybrid,
                };
            }
            match js(&obj, "phaseMode").as_deref() {
                Some("time") => {
                    r.twilight_by_moves = false;
                    r.auto_phase = false;
                }
                Some("auto") => {
                    r.twilight_by_moves = false;
                    r.auto_phase = true;
                }
                Some("by_moves") => {
                    r.twilight_by_moves = true;
                    r.auto_phase = false;
                }
                _ => {}
            }
            r.chess_len = jf(&obj, "chessLen", r.chess_len).clamp(5.0, 60.0);
            r.checkers_len = jf(&obj, "checkersLen", r.checkers_len).clamp(5.0, 60.0);
            r.auto_max = jf(&obj, "autoMax", r.auto_max).clamp(10.0, 60.0);
            r.move_time_limit = jf(&obj, "moveTime", r.move_time_limit).clamp(10.0, 180.0);
            r.chess_moves = jf(&obj, "chessMoves", r.chess_moves as f32).round().clamp(1.0, 8.0) as u8;
            r.checkers_moves =
                jf(&obj, "checkersMoves", r.checkers_moves as f32).round().clamp(1.0, 8.0) as u8;
            r.promotion_choice = jb(&obj, "promotion", r.promotion_choice);
            r.mandatory_capture = jb(&obj, "mandatoryCapture", r.mandatory_capture);
            r.crown_non_pawns = jb(&obj, "crownNonPawns", r.crown_non_pawns);
            r.damka_pawn_queen = jb(&obj, "damkaPawnQueen", r.damka_pawn_queen);
            r.max_chain = jb(&obj, "maxChain", r.max_chain);
            r.king_escape = jb(&obj, "kingEscape", r.king_escape);
            r.starter_ends = jb(&obj, "starterEnds", r.starter_ends);
            r.capture_forward_only = jb(&obj, "captureForward", r.capture_forward_only);
            r.no_move_loss = jb(&obj, "noMoveLoss", r.no_move_loss);
            r.hide_switch_hint = jb(&obj, "hideSwitchHint", r.hide_switch_hint);
            // «Ловушки» в DOM-версии не поддерживаются — всегда выключены.
            r.go_traps = false;
            r.apply(&mut self.game);
            self.game.go_traps = false;
            self.game.traps_hidden = false;
            self.promotion_ends_chain = jb(&obj, "promotionEndsChain", self.promotion_ends_chain);
            self.move_timer = jb(&obj, "moveTimer", self.move_timer);
            self.game.promotion_ends_chain = self.promotion_ends_chain;
            self.game.move_timer = self.move_timer;
            self.rules = rulecode::Rules::from_game(&self.game);
        }

        /// Код правил текущей партии (`XXXX-XXXXX`).
        pub fn rules_code(&self) -> String {
            rulecode::encode(&rulecode::Rules::from_game(&self.game))
        }

        /// Краткое описание правил (как в настройках canvas-версии).
        pub fn rules_summary(&self) -> String {
            rulecode::Rules::from_game(&self.game).summary()
        }

        /// 6 байт правил для приветствия по сети.
        pub fn rule_bytes(&self) -> Vec<u8> {
            rulecode::to_bytes(&rulecode::Rules::from_game(&self.game)).to_vec()
        }

        /// Применить правила из 6 байт (гость получает их от хоста).
        pub fn apply_rule_bytes(&mut self, data: &[u8]) -> bool {
            let Some(r) = rulecode::from_bytes(data) else {
                return false;
            };
            r.apply(&mut self.game);
            self.rules = rulecode::Rules::from_game(&self.game);
            self.promotion_ends_chain = self.game.promotion_ends_chain;
            self.move_timer = self.game.move_timer;
            true
        }

        /// Применить код правил `XXXX-XXXXX`.
        pub fn apply_rule_code(&mut self, code: &str) -> bool {
            let Some(r) = rulecode::decode(code) else {
                return false;
            };
            r.apply(&mut self.game);
            self.rules = rulecode::Rules::from_game(&self.game);
            self.promotion_ends_chain = self.game.promotion_ends_chain;
            self.move_timer = self.game.move_timer;
            true
        }

        /// Начать новую партию с данным seed (две половины u64). Правила —
        /// текущие (`set_rules` / `apply_rule_bytes`).
        pub fn start_game(&mut self, seed_lo: u32, seed_hi: u32) {
            let seed = ((seed_hi as u64) << 32) | seed_lo as u64;
            let mut g = Game::new_nature(60.0, self.rules.nature);
            self.rules.apply(&mut g);
            g.promotion_ends_chain = self.promotion_ends_chain;
            g.move_timer = self.move_timer;
            g.seed_rng(seed);
            g.refresh_phase_timer();
            g.paused = false;
            self.game = g;
        }

        // ------------------------- ход игры -------------------------

        /// Тик таймеров/переходов (вызывать каждый кадр, dt в секундах).
        pub fn tick(&mut self, dt: f32) {
            self.game.tick(dt);
        }

        /// Клик по клетке (выбор фигуры / ход) — как `Game::click`.
        pub fn click(&mut self, f: usize, r: usize) {
            if f < 8 && r < 8 {
                self.game.click((f, r));
            }
        }

        /// Снять выбор (Esc).
        pub fn deselect(&mut self) {
            self.game.deselect();
        }

        /// Выбор фигуры превращения: `q`/`r`/`b`/`n`.
        pub fn choose_promotion(&mut self, kind: &str) {
            if let Some(k) = kind_from(kind) {
                if self.game.pending_promotion.is_some() {
                    self.game.choose_promotion(k);
                }
            }
        }

        fn find_move(&self, from: Square, to: Square) -> Option<Move> {
            if let Some(m) = self
                .game
                .legal
                .iter()
                .find(|m| m.from == from && m.to == to)
                .copied()
            {
                return Some(m);
            }
            self.game
                .all_moves()
                .into_iter()
                .find(|m| m.from == from && m.to == to)
        }

        /// Применить ход по координатам (ИИ / сеть). `promo` — "" или буква
        /// фигуры превращения (для обычного превращения; свободное — отдельно
        /// через `choose_promotion`). Возвращает true, если ход найден и применён.
        pub fn force_move(
            &mut self,
            ff: usize,
            fr: usize,
            tf: usize,
            tr: usize,
            promo: &str,
        ) -> bool {
            if ff > 7 || fr > 7 || tf > 7 || tr > 7 {
                return false;
            }
            let Some(m) = self.find_move((ff, fr), (tf, tr)) else {
                return false;
            };
            self.game.apply(m);
            if self.game.pending_promotion.is_some() {
                let k = if promo.is_empty() {
                    Kind::Queen
                } else {
                    kind_from(promo).unwrap_or(Kind::Queen)
                };
                self.game.choose_promotion(k);
            }
            true
        }

        /// Запасной ход ИИ (если Web Worker не ответил): случайный легальный ход.
        pub fn auto_move(&mut self, seed_lo: u32, seed_hi: u32) -> bool {
            let moves = self.game.all_moves();
            if moves.is_empty() {
                return false;
            }
            let mut s = ((seed_hi as u64) << 32) | seed_lo as u64;
            s = s
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let m = moves[(s >> 33) as usize % moves.len()];
            self.game.apply(m);
            if self.game.pending_promotion.is_some() {
                self.game.choose_promotion(Kind::Queen);
            }
            true
        }

        /// Свободное превращение после смены фаз (сеть: пришёл `PromoFree`).
        pub fn choose_free_promotion(&mut self, f: usize, r: usize, kind: &str) -> bool {
            if self.game.pending_promotion == Some((f, r)) {
                if let Some(k) = kind_from(kind) {
                    self.game.choose_promotion(k);
                    return true;
                }
            }
            false
        }

        /// Завершить серию взятий без хода (сеть: `ChainEnd`).
        pub fn end_chain(&mut self) {
            self.game.end_chain();
        }

        /// Хеш позиции десятичной строкой (для сверки партий по сети).
        pub fn position_hash(&self) -> String {
            crate::net::position_hash(&self.game).to_string()
        }

        /// Пауза (локальная/сетевая).
        pub fn set_paused(&mut self, on: bool) {
            self.game.paused = on;
        }

        /// Сдаться: `side` — кто сдался ("w"/"b").
        pub fn resign(&mut self, side: &str) {
            let s = if side == "b" { Side::Black } else { Side::White };
            self.game.resign(s);
        }

        /// Ничья по согласию.
        pub fn agree_draw(&mut self) {
            self.game.agree_draw();
        }

        /// Синхронизация часов от хоста (десятые доли секунды).
        pub fn clock_sync(&mut self, phase: u8, phase_left10: u16, move_left10: u16) {
            let host_phase = if phase == 0 {
                Phase::Chess
            } else {
                Phase::Checkers
            };
            if host_phase == self.game.phase {
                self.game.phase_left = phase_left10 as f32 / 10.0;
                self.game.move_left = move_left10 as f32 / 10.0;
            }
        }

        /// Состояние для сети (`Game::export_state`).
        pub fn export_state(&self) -> Vec<u8> {
            self.game.export_state()
        }

        /// Восстановить состояние из сети (`Sync`).
        pub fn import_state(&mut self, data: &[u8]) -> bool {
            if self.game.import_state(data) {
                self.rules = rulecode::Rules::from_game(&self.game);
                self.promotion_ends_chain = self.game.promotion_ends_chain;
                self.move_timer = self.game.move_timer;
                true
            } else {
                false
            }
        }

        // ------------------------- лог -------------------------

        /// Полный текст лога партии (формат как у desktop/web canvas).
        /// `interrupted` — причина, если партия прервана; иначе пусто.
        pub fn log_text(&self, start: &str, mode: &str, interrupted: &str) -> String {
            let result = if !interrupted.is_empty() {
                interrupted.to_string()
            } else {
                match &self.game.status {
                    Status::Win { side, reason } => crate::i18n::logf(
                        "победа {side} — {reason}",
                        &[
                            ("side", side.name_log_lower()),
                            ("reason", &crate::i18n::log_owned(reason.clone())),
                        ],
                    ),
                    Status::Draw { reason } => crate::i18n::logf(
                        "ничья — {reason}",
                        &[("reason", &crate::i18n::log_owned(reason.clone()))],
                    ),
                    _ => crate::i18n::log("не завершена").to_string(),
                }
            };
            crate::logging::format_game_log(
                &self.game,
                start,
                &crate::logging::now_string(),
                mode,
                &result,
                self.game.seed,
            )
        }

        // ------------------------- снимок для DOM -------------------------

        /// Полный снимок состояния в JSON (см. docs/web/v2/app.js).
        pub fn state_json(&self) -> String {
            let g = &self.game;
            let mut o = String::with_capacity(4096);
            o.push('{');
            let _ = write!(o, "\"turn\":\"{}\"", side_ch(g.turn));
            let _ = write!(
                o,
                ",\"phase\":\"{}\"",
                if g.phase == Phase::Chess { "chess" } else { "checkers" }
            );
            let _ = write!(
                o,
                ",\"nature\":\"{}\"",
                match g.nature {
                    Nature::Hybrid => "hybrid",
                    Nature::Chess => "chess",
                    Nature::Checkers => "checkers",
                }
            );
            let _ = write!(o, ",\"ply\":{}", g.ply);
            let _ = write!(o, ",\"phaseLeft\":{:.2}", g.phase_left.max(0.0));
            let _ = write!(o, ",\"phaseTotal\":{:.2}", g.phase_total.max(0.0));
            let _ = write!(o, ",\"moveLeft\":{:.2}", g.move_left.max(0.0));
            let _ = write!(o, ",\"moveLimit\":{:.2}", g.move_time_limit);
            let _ = write!(o, ",\"moveTimer\":{}", g.move_timer);
            let _ = write!(o, ",\"twilightByMoves\":{}", g.twilight_by_moves);
            let _ = write!(o, ",\"autoPhase\":{}", g.auto_phase);
            let _ = write!(o, ",\"chessLen\":{:.2}", g.chess_len);
            let _ = write!(o, ",\"checkersLen\":{:.2}", g.checkers_len);
            let _ = write!(o, ",\"autoMax\":{:.2}", g.auto_max);
            let _ = write!(o, ",\"chessMoves\":{}", g.chess_moves);
            let _ = write!(o, ",\"checkersMoves\":{}", g.checkers_moves);
            let _ = write!(o, ",\"pliesInPhase\":{}", g.plies_in_phase);
            let _ = write!(o, ",\"switchIn\":{}", g.full_moves_to_switch());
            let _ = write!(o, ",\"starterEnds\":{}", g.starter_ends);
            let _ = write!(o, ",\"hideSwitchHint\":{}", g.hide_switch_hint);
            let _ = write!(o, ",\"paused\":{}", g.paused);
            let _ = write!(o, ",\"trans\":{:.3}", g.trans);
            let _ = write!(o, ",\"pausedBeforeTwilight\":{}", g.move_twilight_pending);
            let _ = write!(o, ",\"selected\":{}", sq_json(g.selected));
            let _ = write!(o, ",\"chain\":{}", sq_json(g.chain));
            let _ = write!(o, ",\"pendingPromotion\":{}", sq_json(g.pending_promotion));
            let _ = write!(o, ",\"promotionFree\":{}", g.promotion_free);
            let _ = write!(o, ",\"promotionChoice\":{}", g.promotion_choice);
            let _ = write!(o, ",\"locked\":{}", g.is_locked());
            let _ = write!(o, ",\"finished\":{}", g.is_over());

            // Доска: индекс = f*8 + r (f=0 — файл «a», r=0 — первая горизонталь).
            o.push_str(",\"board\":[");
            for f in 0..8 {
                for r in 0..8 {
                    if f * 8 + r > 0 {
                        o.push(',');
                    }
                    // В Game доска — board[rank][file], а снимок отдаём f*8+r.
                    match g.board[r][f] {
                        Some(p) => {
                            let _ = write!(
                                o,
                                "{{\"s\":\"{}\",\"k\":\"{}\",\"damka\":{},\"crowned\":{}}}",
                                side_ch(p.side),
                                kind_ch(p.kind),
                                p.is_damka(),
                                p.crowned
                            );
                        }
                        None => o.push_str("null"),
                    }
                }
            }
            o.push(']');

            // Легальные ходы выбранной фигуры (или серии): [ff,fr,tf,tr,cap].
            o.push_str(",\"legal\":[");
            for (i, m) in g.legal.iter().enumerate() {
                if i > 0 {
                    o.push(',');
                }
                let _ = write!(
                    o,
                    "[{},{},{},{},{}]",
                    m.from.0,
                    m.from.1,
                    m.to.0,
                    m.to.1,
                    if m.captured.is_some() { 1 } else { 0 }
                );
            }
            o.push(']');

            // Последний ход и взятие — для подсветки.
            o.push_str(",\"lastMove\":");
            match g.last_move {
                Some((a, b)) => {
                    let _ = write!(o, "[{},{},{},{}]", a.0, a.1, b.0, b.1);
                }
                None => o.push_str("null"),
            }
            o.push_str(",\"lastCapture\":");
            match g.last_capture {
                Some((sq, _)) => {
                    let _ = write!(o, "[{},{}]", sq.0, sq.1);
                }
                None => o.push_str("null"),
            }

            // Шах/статус.
            let check = g.in_check(g.turn);
            let _ = write!(o, ",\"inCheck\":{}", check);
            let _ = write!(
                o,
                ",\"checkSq\":{}",
                if check { sq_json(g.king_sq(g.turn)) } else { "null".to_string() }
            );
            o.push_str(",\"status\":");
            match &g.status {
                Status::Playing => o.push_str("{\"kind\":\"playing\"}"),
                Status::Check(side) => {
                    let _ = write!(o, "{{\"kind\":\"check\",\"side\":\"{}\"}}", side_ch(*side));
                }
                Status::Win { side, reason } => {
                    let _ = write!(
                        o,
                        "{{\"kind\":\"win\",\"side\":\"{}\",\"reason\":{}}}",
                        side_ch(*side),
                        jstr(reason)
                    );
                }
                Status::Draw { reason } => {
                    let _ = write!(o, "{{\"kind\":\"draw\",\"reason\":{}}}", jstr(reason));
                }
            }

            // История ходов.
            o.push_str(",\"history\":[");
            for (i, rec) in g.history.iter().enumerate() {
                if i > 0 {
                    o.push(',');
                }
                let _ = write!(
                    o,
                    "{{\"s\":\"{}\",\"k\":\"{}\",\"damka\":{},\"from\":[{},{}],\"to\":[{},{}],\
                     \"fromName\":{},\"toName\":{},\"phase\":\"{}\",\"captured\":",
                    side_ch(rec.side),
                    kind_ch(rec.kind),
                    rec.damka,
                    rec.from.0,
                    rec.from.1,
                    rec.to.0,
                    rec.to.1,
                    jstr(&crate::game::sq_name(rec.from)),
                    jstr(&crate::game::sq_name(rec.to)),
                    if rec.phase == Phase::Chess { "chess" } else { "checkers" }
                );
                match rec.captured {
                    Some((s, k)) => {
                        let _ = write!(
                            o,
                            "{{\"s\":\"{}\",\"k\":\"{}\"}}",
                            side_ch(s),
                            kind_ch(k)
                        );
                    }
                    None => o.push_str("null"),
                }
                o.push_str(",\"promo\":");
                match rec.promo {
                    Some(k) => {
                        let _ = write!(o, "\"{}\"", kind_ch(k));
                    }
                    None => o.push_str("null"),
                }
                o.push('}');
            }
            o.push(']');

            // Срубленные (по журналу снятий): кем взяты.
            let mut by_white = String::new();
            let mut by_black = String::new();
            for note in &g.capture_log {
                let piece = format!(
                    "{{\"k\":\"{}\",\"damka\":{}}}",
                    kind_ch(note.kind),
                    note.damka
                );
                // note.side — владелец снятой фигуры.
                match note.side {
                    Side::Black => {
                        if !by_white.is_empty() {
                            by_white.push(',');
                        }
                        by_white.push_str(&piece);
                    }
                    Side::White => {
                        if !by_black.is_empty() {
                            by_black.push(',');
                        }
                        by_black.push_str(&piece);
                    }
                }
            }
            let _ = write!(
                o,
                ",\"captured\":{{\"byWhite\":[{}],\"byBlack\":[{}]}}",
                by_white, by_black
            );

            // Примечания (тайм-ауты и т.п.).
            o.push_str(",\"notes\":[");
            for (i, (ply, text)) in g.notes.iter().enumerate() {
                if i > 0 {
                    o.push(',');
                }
                let _ = write!(o, "{{\"ply\":{},\"text\":{}}}", ply, jstr(text));
            }
            o.push_str("]}");
            o
        }
    }
}

#[cfg(target_arch = "wasm32")]
pub use web::Core;

/// `main` нужен только чтобы `cargo build` собирал пакет без ошибок;
/// на нативке бинарь пустой — он используется лишь в wasm-сборке DOM-версии.
fn main() {}
