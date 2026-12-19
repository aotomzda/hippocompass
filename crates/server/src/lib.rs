//! Local Hippocompass app server.
//!
//! The crate is split into a pure functional core and an imperative shell:
//! - [`core`]: deterministic rules, validation, graph/action logic, OpenCode
//!   and Voxtype protocol translation. No I/O, database, clock, or randomness.
//! - [`shell`]: SQLite repository, HTTP/SSE handlers, auth storage, subprocesses,
//!   OpenCode/Voxtype adapters, and runtime services.

pub mod core;
pub mod shell;

use std::sync::{Arc, Mutex};

use hippocompass_core::DomainEvent;
use rusqlite::Connection;
use tokio::sync::broadcast;

pub use shell::auth;
pub use shell::routes::router;

/// Shared state passed to axum handlers (imperative shell runtime state).
#[derive(Clone)]
pub struct AppState {
    pub db: Arc<Mutex<Connection>>,
    pub events: broadcast::Sender<DomainEvent>,
    pub auth: shell::auth::AuthState,
    pub chat: shell::opencode::ChatBridge,
    pub preview: shell::preview::PreviewCache,
}

impl AppState {
    pub fn new(conn: Connection, password: String) -> Self {
        let (events, _) = broadcast::channel(256);
        Self {
            db: Arc::new(Mutex::new(conn)),
            events,
            auth: shell::auth::AuthState::new(password),
            chat: shell::opencode::ChatBridge::new(),
            preview: shell::preview::PreviewCache::new_memory(),
        }
    }
}
