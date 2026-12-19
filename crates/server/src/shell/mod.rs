//! Imperative shell for the Hippocompass server: all I/O lives here (SQLite,
//! filesystem, HTTP, SSE, subprocesses, clock/random state). Business decisions
//! are delegated to [`crate::core`].

pub mod auth;
pub mod db;
pub mod error;
pub mod opencode;
pub mod opencode_app;
pub mod preview;
pub mod repo;
pub mod routes;
pub mod scripting;
pub mod voice;
