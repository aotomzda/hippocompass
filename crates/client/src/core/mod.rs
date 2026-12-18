//! Pure functional core for the Rune client: state types, reducer decisions,
//! formatting helpers, and Plex geometry. No networking, threads, Rune UI types,
//! clock, or side effects live here.

pub mod chat;
pub mod plex;
pub mod state;
pub mod update;
