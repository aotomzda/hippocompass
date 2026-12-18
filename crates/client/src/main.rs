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
    if shell::updater::handle_cli() {
        return;
    }
    // Rune update handoff: tell a waiting `--apply-update` supervisor this new
    // process entered main (the first visible frame signals full readiness).
    rune::handoff::enter_if_not_yet_with_legacy(Some("HIPPOCOMPASS_UPDATE"));
    shell::app::run();
}
