//! Imperative shell for the Rune desktop client: runtime state handles, network
//! threads, Rune rendering, and effect execution. Decisions live in `crate::core`.

pub mod app;
pub mod backend;
pub mod markdown;
pub mod theme;
pub mod updater;
pub mod view;
