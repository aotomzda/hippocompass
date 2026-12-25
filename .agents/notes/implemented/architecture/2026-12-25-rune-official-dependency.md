---
status: implemented
category: architecture
topic: use official Rune dev and drop authoritative frame-clock sync
scope:
  - "Cargo.toml"
  - "Cargo.lock"
  - "crates/host/src/node_runtime.rs"
  - "crates/host/tests/extensions.rs"
  - "crates/host/tests/fixtures/**"
  - "docs/architecture.md"
  - "docs/scripting.md"
  - "docs/changelog.md"
  - "AGENTS.md"
  - ".agents/notes/implemented/bug-fix/2026-12-25-rune-fork-authoritative-frame-clock.md"
decided: 2026-12-25
supersedes:
  - ".agents/notes/implemented/bug-fix/2026-12-25-rune-fork-authoritative-frame-clock.md"
superseded_by: []
---

# Use official Rune dev and drop authoritative frame-clock sync

## Problem

The user's literal request is for hippocompass to use official Rune instead of the temporary `aotomzda/rune` fork, targeting the official `dev` branch. Current `Cargo.toml` pins both `rune` and `rune-psychoscript` to the fork revision `e245bf978c86a4fd49fdd334ac92cc0a690d16c1`. The fork's only PsychoScript API addition beyond official `dev` is `Script::set_frame_clock`, which hippocompass uses in `crates/host/src/node_runtime.rs` to make node-VM virtual frame time authoritative in Rune's scheduler. Official `dev` (`fe9b5cfd5409a32d66958d3ecad4645197ae2c75`) has no equivalent API, so switching requires removing that sync and the behavior/docs/tests that depend on it. The user explicitly chose this over upstreaming the fork feature first or retaining the fork.

## Decision

Repoint both workspace dependencies to official Rune `dev` at `fe9b5cfd5409a32d66958d3ecad4645197ae2c75`, keeping the same feature sets and the lockstep rule that both crates move together. Remove all fork-specific authoritative frame-clock integration from the host: the `Script::set_frame_clock` call, `NodeVm::sync_frame_clock`, the `synced_clock`/`clock_offset`/`paused_at` tracking and helpers (`update_clock`, `add_paused_time`, `virtual_now`), and their call sites in sync and tick paths and before signal/config/render/UI entries. Node VMs then run on Rune's default wall-interpolated scheduler clock, with pause/frozen-timer behavior governed by the remaining host logic rather than an authoritative Rune clock. Regenerate `Cargo.lock`, update tests that assert authoritative/frozen-frame behavior to reflect official Rune behavior (without adding tests for broken behavior), and update `docs/architecture.md`, `docs/scripting.md`, `docs/changelog.md`, and `AGENTS.md` to remove fork/authoritative-clock claims and record the official lockstep pin. The fork frame-clock decision note is superseded by this note. Proof content and the `scripts/dev/fast-content-check.py` harness remain untouched.

## Alternatives considered

- **Upstream first, then switch** — strongest case: preserves pause/freeze timer behavior and all existing tests. Rejected by user choice: they want the official pin now rather than waiting on an external PR.
- **Keep the temporary fork** — strongest case: no behavior regression and no test/doc churn. Rejected by user choice: they want to leave the fork.
- **Switch pins but retain host mitigation/re-anchor code** — strongest case: partial defense against drift. Rejected: that mitigation was already removed in favor of the fork fix, and reintroducing it is out of this scope; doing so would be a separate decision.

## Consequences

- **Benefit:** removes the temporary fork dependency and its maintenance/push burden; aligns hippocompass with official Rune `dev`; simplifies `node_runtime.rs` by deleting the authoritative-clock machinery.
- **Cost / trade-off:** reopens the node-VM timer drift edge case for timers scheduled while another frozen timer is pending across a pause; frozen-timer/no-catch-up guarantees tied to `set_frame_clock` no longer hold; tests and docs must be adjusted; host and Rune crates require a full rebuild and `Cargo.lock` regeneration; the fork frame-clock note becomes superseded history.
- **Risk:** official `dev` may differ in other runtime behavior beyond compile-time APIs; verification relies on `cargo build -p hippocompass-host` and `cargo test -p hippocompass-host`, plus `git diff --check`.