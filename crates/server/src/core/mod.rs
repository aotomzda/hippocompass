//! Pure functional core for the Hippocompass server.
//!
//! Everything in this module is deterministic and side-effect free: validation,
//! classification, token/decision rules, and translations between raw OpenCode
//! payloads and domain events. Shell modules perform all I/O, storage, HTTP,
//! process, and time access.

pub mod auth;
pub mod demo;
pub mod graph;
pub mod opencode;
pub mod speech;
pub mod voice;
