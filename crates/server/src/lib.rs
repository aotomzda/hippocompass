//! Local Hippocompass app server.
//!
//! Owns the SQLite + sqlite-vec store, the event journal, domain logic, and
//! embedded Psychoscript execution. Clients (Rune desktop, web UI) only talk to
//! this server; it fans out to the OpenCode server (LLM conversations) and
//! Voxtype (speech-to-text), with Kokoro/EmbeddingGemma to come.

pub mod auth;
pub mod db;
pub mod demo;
pub mod error;
pub mod opencode;
pub mod routes;
pub mod scripting;
pub mod voice;

use std::sync::{Arc, Mutex};

use hippocompass_core::DomainEvent;
use rusqlite::Connection;
use tokio::sync::broadcast;

/// Shared state passed to axum handlers.
#[derive(Clone)]
pub struct AppState {
    pub db: Arc<Mutex<Connection>>,
    pub events: broadcast::Sender<DomainEvent>,
    pub auth: auth::AuthState,
    pub chat: opencode::ChatBridge,
}

impl AppState {
    pub fn new(conn: Connection, password: String) -> Self {
        let (events, _) = broadcast::channel(256);
        Self {
            db: Arc::new(Mutex::new(conn)),
            events,
            auth: auth::AuthState::new(password),
            chat: opencode::ChatBridge::new(),
        }
    }
}

pub use routes::router;
