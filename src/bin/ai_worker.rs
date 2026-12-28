//! Web Worker для ИИ (wasm): поиск хода в отдельном потоке, чтобы интерфейс
//! не замирал на «Эксперте» и длинных шашечных позициях.
//!
//! Отдельная wasm-сборка из тех же модулей ядра (`game`, `ai`, `rulecode`,
//! `traps`): `cargo build --target wasm32-unknown-unknown --release --bin ai_worker`
//! + `wasm-bindgen --target web --out-dir docs/web/pkg --out-name ai_worker ...`.
//!
//! Экспорт: `ai_move(state, difficulty, seed_lo, seed_hi, budget_ms) -> String`.
//! `state` — `Game::export_state()`, строка ответа: `fx,fy,tx,ty,cx,cy,seedLo,seedHi`
//! (cx,cy = -1,-1 — без взятия); пустая строка — хода нет.
//!
//! На десктопе этот бинарник не используется (там обычный поток); `main()`
//! нужен только для того, чтобы `cargo build` собирал пакет без ошибок.

#[cfg(target_arch = "wasm32")]
#[path = "../i18n.rs"]
mod i18n;
#[cfg(target_arch = "wasm32")]
#[path = "../logging.rs"]
mod logging;
#[cfg(target_arch = "wasm32")]
#[path = "../net_stub.rs"]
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
#[wasm_bindgen::prelude::wasm_bindgen]
pub fn ai_move(state: &[u8], difficulty: u8, seed_lo: u32, seed_hi: u32, budget_ms: u32) -> String {
    let mut g = game::Game::new(20.0);
    if !g.import_state(state) {
        return String::new();
    }
    let diff = match difficulty {
        0 => ai::Difficulty::Easy,
        1 => ai::Difficulty::Medium,
        2 => ai::Difficulty::Hard,
        _ => ai::Difficulty::Expert,
    };
    let mut seed = ((seed_hi as u64) << 32) | (seed_lo as u64);
    let mv = ai::best_move_budgeted(
        &g,
        diff,
        &mut seed,
        std::time::Duration::from_millis(budget_ms as u64),
    );
    match mv {
        None => String::new(),
        Some(m) => {
            let (cx, cy) = match m.captured {
                Some((x, y)) => (x as i32, y as i32),
                None => (-1, -1),
            };
            format!(
                "{},{},{},{},{},{},{},{}",
                m.from.0,
                m.from.1,
                m.to.0,
                m.to.1,
                cx,
                cy,
                seed & 0xffff_ffff,
                seed >> 32
            )
        }
    }
}

fn main() {}
