//! Hippocompass Rune desktop client.
//!
//! Architecture:
//! - [`core`]: pure functional core — state types, reducer, formatting, Plex
//!   geometry. No I/O, no Rune UI types, deterministic and unit tested.
//! - [`shell`]: imperative shell — Rune rendering, background network/SSE/Voice
//!   runtime, effect execution, and draft editing.

#![forbid(unsafe_code)]

mod core;
mod shell;

fn main() {
    shell::app::run();
}
