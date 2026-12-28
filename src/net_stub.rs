//! Заглушка сетевого модуля для wasm-сборки (MVP: браузер + ИИ + хотсит).
//!
//! Настоящий `net.rs` требует UDP/TCP-сокетов, потоков и шума Noise — в
//! браузере их нет. Здесь тот же набор типов и методов, но сеть недоступна:
//! `Net::new()` возвращает `None`, все вызовы — пустые. Позже этот модуль
//! заменит WebSocket-реализация (Durable Objects, см. docs/WEB_PLAN.md).
#![allow(dead_code, unused_variables)]

use std::net::{Ipv4Addr, SocketAddr};
use web_time::Instant;

use crate::game::{Kind, Square};
use crate::rulecode;

pub const TCP_PORT: u16 = 47771;
pub const UDP_PORT: u16 = 47772;
pub const CHAT_TTL_SECS: u64 = 60;
pub const MAX_TEXT: usize = 300;

/// Сведения об игроке рядом (в wasm список всегда пуст).
#[derive(Clone, Debug)]
pub struct PeerInfo {
    pub id: String,
    /// Код правил, которые игрок выставил в настройках: показывается в списке
    /// «игроки рядом», чтобы видеть условия партии ещё до подключения.
    pub rules: Option<String>,
    pub addr: SocketAddr,
    pub last_seen: Instant,
}

/// Роль в сеансе.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Host,
    Joiner,
}

/// Сообщение интерфейса → сеть (то же, что в net.rs).
#[derive(Clone, Debug)]
pub enum OutMsg {
    Seed(u64),
    Move {
        from: Square,
        to: Square,
        captured: Option<Square>,
        promo: Option<Kind>,
    },
    Hash {
        ply: u32,
        hash: u64,
    },
    Pause(bool),
    Chat(String),
    Bye(String),
    /// Завершить серию взятий без хода (когда взятие необязательно).
    ChainEnd,
    /// Свободное превращение после сумерек: игрок выбрал фигуру без хода.
    PromoFree { sq: Square, kind: Kind },
    /// Полное состояние партии: хост пересылает его гостю после реконнекта.
    Sync(Vec<u8>),
    /// Внутренний пинг: поддержание связи, в интерфейс не попадает.
    Ping,
    /// Выбранная (взятая в руку) фигура; None — ничего не выбрано.
    Picked(Option<Square>),
    /// Часы партии: хост присылает свои таймеры, гость по ним выравнивается.
    Clock {
        phase: u8,
        phase_left: u16,
        move_left: u16,
    },
    /// Реванш: предложение (любая сторона). `swap` — поменяться цветами.
    Rematch { swap: bool },
    /// Гость согласен на реванш; `swap` — смена цвета, на которую он согласен.
    RematchAccept { swap: bool },
    /// Отказ от реванша.
    RematchDecline,
    /// Хост начинает реванш: новый seed и кто играет белыми.
    RematchStart { seed: u64, host_black: bool },
    /// Сдача: победа присуждается сопернику.
    Resign,
    /// Предложение ничьей.
    DrawOffer,
    /// Согласие на ничью.
    DrawAccept,
    /// Отказ от ничьей.
    DrawDecline,
}

/// Событие сети → интерфейс (то же, что в net.rs).
#[derive(Clone, Debug)]
pub enum NetEvent {
    Connected {
        role: Role,
        peer_id: String,
        rules: rulecode::Rules,
        text: String,
        /// Флаги настроек соперника: гость наследует настройки хоста.
        peer_settings: u8,
    },
    Seed(u64),
    Move {
        from: Square,
        to: Square,
        captured: Option<Square>,
        promo: Option<Kind>,
    },
    Hash {
        /// Хеш позиции после хода. Номер полухода в событии не нужен:
        /// сверка идёт по хешу, а он и так однозначен для позиции.
        hash: u64,
    },
    Pause(bool),
    Chat(String),
    Bye(String),
    /// Завершить серию взятий без хода (когда взятие необязательно).
    ChainEnd,
    /// Свободное превращение после сумерек: игрок выбрал фигуру без хода.
    PromoFree { sq: Square, kind: Kind },
    /// Полное состояние партии: продолжение после переподключения.
    Sync(Vec<u8>),
    /// Внутренний пинг — признак живой связи; обрабатывается в session_loop.
    Ping,
    Disconnected(String),
    Failed(String),
    /// Соперник выбрал фигуру: видно, какой фигурой он собирается ходить.
    Picked(Option<Square>),
    /// Часы партии от хоста (в десятых долях секунды).
    Clock {
        phase: u8,
        phase_left: u16,
        move_left: u16,
    },
    /// Соперник предлагает реванш; `swap` — поменяться цветами.
    Rematch { swap: bool },
    /// Соперник согласен на реванш; `swap` — смена цвета, на которую он согласен.
    RematchAccept { swap: bool },
    /// Соперник отклонил реванш.
    RematchDecline,
    /// Хост начал реванш: новый seed и кто играет белыми.
    RematchStart { seed: u64, host_black: bool },
    /// Соперник сдался.
    Resign,
    /// Соперник предлагает ничью.
    DrawOffer,
    /// Соперник согласен на ничью.
    DrawAccept,
    /// Соперник отклонил ничью.
    DrawDecline,
}

/// Сведения об активном сеансе.
#[derive(Clone, Debug)]
pub struct SessionInfo {
    pub peer_id: String,
    pub peer_addr: SocketAddr,
}

/// Сетевой контекст-заглушка: сеть в wasm пока не реализована.
pub struct Net {
    _private: (),
}

impl Net {
    /// Сети нет.
    pub fn new() -> Option<Net> {
        None
    }
    pub fn set_beacon_rules(&self, code: &str) {}
    pub fn my_id(&self) -> String {
        String::new()
    }
    pub fn peers(&self) -> Vec<PeerInfo> {
        Vec::new()
    }
    pub fn set_greeting(&self, text: String) {}
    pub fn set_rules(&self, rules: crate::rulecode::Rules) {}
    pub fn set_settings(&self, flags: u8) {}
    pub fn session(&self) -> Option<SessionInfo> {
        None
    }
    pub fn host(&mut self) {}
    pub fn cancel_hosting(&mut self) {}
    pub fn hosting(&self) -> bool {
        false
    }
    pub fn connect(&mut self, addr: SocketAddr) {}
    pub fn send(&self, msg: OutMsg) {}
    pub fn poll(&self) -> Vec<NetEvent> {
        Vec::new()
    }
    pub fn close_session(&mut self, reason: &str) {}
    pub fn mark_dropped(&mut self) {}
    pub fn shutdown(&mut self) {}
}

/// Хеш позиции (в wasm сеть не используется — заглушка).
pub fn position_hash(_g: &crate::game::Game) -> u64 {
    0
}

/// `AAAAAAAA` → `AAAA-AAAA`.
pub fn display_id(id: &str) -> String {
    if id.len() == 8 {
        format!("{}-{}", &id[..4], &id[4..])
    } else {
        id.to_string()
    }
}

pub fn valid_id(id: &str) -> bool {
    crate::rulecode::decode_id(id).is_some()
}

pub fn local_ip() -> Option<Ipv4Addr> {
    None
}

pub fn id_from_public(_public: &[u8]) -> Option<String> {
    None
}
