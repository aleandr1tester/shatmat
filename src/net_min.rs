//! Минимальный «сетевой» модуль для wasm-воркера ИИ (`src/bin/ai_worker.rs`).
//!
//! Воркеру ИИ сеть не нужна, но `game.rs` (общий с основной игрой) вызывает
//! `crate::net::position_hash` — поэтому здесь только эта функция, байт-в-байт
//! как в `net.rs`/`net_wasm.rs`. Основной wasm-бинарник (`shatmat`) использует
//! полноценный `net_wasm.rs`, а не этот файл.
#![allow(dead_code)]

/// Хеш позиции: доска, очередь хода, фаза, полуход и состояние генератора.
pub fn position_hash(g: &crate::game::Game) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for row in &g.board {
        for cell in row {
            match cell {
                Some(p) => {
                    mix(&mut h, 1);
                    mix(&mut h, p.side as u64);
                    mix(&mut h, p.kind as u64);
                    mix(&mut h, p.crowned as u64);
                    if p.bounded {
                        mix(&mut h, 0xB0);
                    }
                    if p.held {
                        mix(&mut h, 0xE1);
                    }
                }
                None => mix(&mut h, 0),
            }
        }
    }
    mix(&mut h, g.turn as u64);
    mix(&mut h, g.phase as u64);
    mix(&mut h, g.ply as u64);
    mix(&mut h, g.rng_state);
    mix(&mut h, g.go_stones[0]);
    mix(&mut h, g.go_stones[1]);
    mix(&mut h, g.go_pool[0] as u64);
    mix(&mut h, g.go_pool[1] as u64);
    if g.mine_mode != crate::game::MineMode::All {
        mix(&mut h, 0x42);
        mix(&mut h, g.mine_mode.as_u8() as u64);
    }
    h
}

fn mix(h: &mut u64, v: u64) {
    *h ^= v.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    *h = h.rotate_left(27);
    *h = h.wrapping_mul(0x2545_F491_4F6C_DD1D);
}
