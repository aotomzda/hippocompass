//! Pure functional core for the Rune client: state types, reducer decisions,
//! formatting helpers, and Plex geometry. No networking, threads, Rune UI types,
//! clock, or side effects live here.

pub mod chat;
pub mod commands;
pub mod config;
pub mod keymap;
pub mod plex;
pub mod speech;
pub mod state;
pub mod update;
pub mod voice;
