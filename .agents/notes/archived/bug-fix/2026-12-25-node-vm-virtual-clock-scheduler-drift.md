---
status: archived
category: bug-fix
topic: node VM virtual clock scheduler drift
scope:
  - "crates/host/src/node_runtime.rs"
  - "crates/host/tests/extensions.rs"
  - "crates/host/tests/fixtures/**"
  - "docs/architecture.md"
  - "docs/scripting.md"
  - "docs/changelog.md"
  - "AGENTS.md"
decided: 2026-12-25
supersedes: []
superseded_by:
  - ".agents/notes/implemented/bug-fix/2026-12-25-rune-fork-authoritative-frame-clock.md"
---

# Mitigate node-VM virtual clock drift against Rune's wall-time scheduler

## Problem

The user reported that with the bottom proof card's background logic OFF (`pause: { mode: "full", timeoutMs: 0 }`), moving the card off-screen, stopping the stopwatch, bringing it back on screen, clicking Sync, and then clicking Start makes the bottom card's stopwatch start late / lag behind the original card. Investigation with a temporary 10 ms-tick proof copy under real-wall-time headless `--realtime` runs confirmed the root cause is **not** proof-script state and **not** `@app/signals` FIFO delivery latency (signal latency was observed at one host frame boundary: ≤ ~2 ms at 500 fps, bounded by ~16.7 ms at 60 fps). It is a clock-domain mismatch between the host node-VM virtual clock and Rune's internal `rune-psychoscript` scheduler:

- The host freezes a full-paused node VM by skipping `Script::poll` and later passing an offset virtual time (`virtual_now = now - clock_offset`) in `NodeVm::virtual_now`/`NodeVm::update_clock` (`crates/host/src/node_runtime.rs:136-154`, `node_runtime.rs:1476-1481`). The offset math is correct for already-registered timers.
- Rune's `Sched` computes scheduler time from real wall elapsed time: `Sched::now()`/`now_at()` return `clock + read_at.elapsed()` (`crates/rune-psychoscript/src/task.rs:104-118` at pinned revision `7ef18ef`), and `Sched::delay` stores timer deadlines from `self.now()` (`task.rs:134-150`).
- `Script::poll(now, tx)` sets `inner.clock = now` and `clock_dirty = true` but early-returns before `task::poll` when no timer/task is due (`crates/rune-psychoscript/src/script.rs:706-727`), so a stopped/timerless VM never rebases the `Sched` clock.
- Any VM entry (`Script::query` for signal/lifecycle handlers and UI callbacks via `Inner::enter`/`run_timed`) calls `sync_sched_clock` (`script.rs:542-548`), which chooses `max(inner.clock, s.now_at(real_now))`. After an off-screen full pause of wall duration `D`, host `inner.clock` is behind wall time by `clock_offset` `D`, while `s.now_at` includes paused wall time, so `max` writes wall-inflated time (`virtual_now + D`) into the `Sched` clock.
- Starting a new interval after that (`scripts/proof/card.js:82-92`, `107-128`) makes `setInterval` schedule `due = inflated_sched_now + delay`; subsequent host polls pass virtual time behind wall by `D`, so `Script::poll`'s `now >= deadline` early return suppresses ticks until virtual time traverses `D`. The copy stopwatch stays frozen while the never-paused original starts immediately via the queued `time-stop` signal.

Measured on both pinned Rune and Rune dev `fe9b5cfd` (clock files identical): copy card panned off-screen for ~1.63 s, Stop sent while off-screen, panned back, Sync at ~1.95 s, Start at ~2.10 s; original stopwatch advanced `240 → 1320` while copy stayed `200` until ~3.80 s (first tick **~1.65–1.70 s late** ≈ `D`). A Stop-before-pause variant showed ~1.1 s lag matching ~1.15 s off-screen time. Existing simulated-frame tests missed this because they advance host `now` much faster than real wall time, so Rune's `read_at.elapsed()` stays tiny and `max` picks the virtual clock; real windows advance host `now` and wall time together during pauses.

The user chose **host-only clock re-anchor mitigation now** (no Rune dependency/pin change, no upstream PR at this time). The robust Rune authoritative frame-clock fix was prototyped separately (see Alternatives/Consequences) and is deferred for future adoption.

## Decision

A bounded host-only mitigation is implemented in `crates/host/src/node_runtime.rs` for timerless awake node VMs, with real-wall-time regression tests and factual docs. No Rune dependency or lockstep pin change, no new capability/NodeKind, and no proof content changes occurred.

- **Mitigation rule:** when a node VM is awake (`!logic_paused`) and healthy and has no pending timers/tasks (`self.script.next_deadline().is_none()`), `reanchor_idle_clock` re-anchors its virtual clock to host time relative to that VM's creation-time host origin (`clock_offset = clock_origin`, clearing any stale `paused_at`) after `update_clock`. This runs in `NodeVm`/`sync_single_vm` and the `tick` polling path after `update_clock`, before `script.poll` and before signal/config/render/UI entries can schedule new timers. While a VM is logic-paused, the freeze state stays unchanged; when it wakes, the normal `update_clock(false, now)` path applies pause duration first and then the timerless re-anchor rule applies if no pending timer/task remains. The host's `virtual_now(now)` stays on Rune's per-VM creation-at-0 timeline before `setInterval`/`setTimeout` scheduling from UI or signal handlers, so the reported Stop → off-screen full pause → return → Sync → Start flow starts without the accumulated pause lag.
- **Preserve existing frozen-timer semantics:** when `next_deadline()` is `Some` (registered timer or live deferred task), do not re-anchor; the existing `clock_offset`/`paused_at` path continues to freeze timers across full pause and resume with remaining delay and no catch-up burst. Keep all existing pause/background-wake/re-quiesce/signal tests passing.
- **Documented limitation:** the mitigation handles timerless-vs-paused transitions and the reported flow, but cannot repair the general case where a handler/UI callback schedules a new timer while another frozen timer is still pending across a pause (Rune's scheduler clock can still be wall-inflated). This limitation is documented in `AGENTS.md`, `docs/architecture.md`, and `docs/scripting.md` rather than claiming full clock authority. The robust Rune authoritative frame-clock API fix remains a deferred alternative with prototype evidence (below).
- **Regression tests:** real-wall-time host integration tests use bounded `std::thread::sleep` while a node VM is off-screen full-paused (and host `now` driven from a wall-based baseline), not only simulated frame advancement:
  - Reported flow: bottom/copy card full-pause BG OFF, pan/offscreen bounds for wall duration `D`, Stop (including off-screen background-wake signal path), return, Sync, Start; assert copy first tick/elapsed stays aligned with the never-paused peer (within a small tolerance, not `D` late).
  - Stop-before-pause variant; assert peer alignment.
  - Keep/extend frozen pending-timer test: pause with a running pending timer across wall/offscreen time, resume, assert no catch-up burst and remaining-delay resume (the mitigation must not reset when `next_deadline()` is `Some`).
  - Test-owned node fixtures live under `crates/host/tests/fixtures/` (`node_clock_card.js`, `node_enter_timer.js`) in existing test harness style; tolerances avoid CI jitter (wall sleep ~200 ms, interval ~50–100 ms, assert not `D` delayed), including a nonzero-host-time creation regression.
- **Docs/invariants:** `docs/architecture.md` and `docs/scripting.md` node-runtime clock/timer notes state the host re-anchor rule for idle timerless VMs and the documented pending-timer/new-timer limitation; `docs/changelog.md` has a 2026-12-25 entry for the mitigation; `AGENTS.md` node-runtime invariant wording was updated accordingly. `Cargo.toml`/`Cargo.lock` and the Rune lockstep pin remain unchanged.

## Alternatives considered

- **Robust Rune authoritative frame-clock fix (prototyped, deferred)** — strongest case and confirmed fix: add an opt-in authoritative frame-clock mode to `Sched` (`task.rs`) so `now()`/`now_at()` return the host `clock` without wall interpolation, expose `Script::set_frame_clock(now)` (and sync scheduler clock on `Script::poll` even with no due work), stop `sync_sched_clock` from using `max` with wall time in authoritative mode, and have the host call `set_frame_clock(virtual_now)` on tick/pause/wake/entries. Prototype in disposable Rune dev clone `/tmp/opencode/rune-dev` (+122/−4 in `script.rs`, `task.rs`, `task_tests.rs`) with temporary host `node_runtime.rs` sync calls in `/tmp/opencode/host-clock-sanity` verified: reported repro copy/original identical (`240 → 1320`), Stop-before-pause identical, pending-timer no catch-up preserved, signal latency unchanged, host 148 tests pass, Rune task/script tests pass (new authoritative clock test passes; full `--features serde` lib run 279 passed with 3 unrelated upstream failures). Deferred by user choice for now to avoid a Rune repo PR/pin bump; can be adopted later by replacing this mitigation with the Rune API + lockstep pin bump.
- **Promise/leave Rune scheduler unchanged globally without host change** — rejected: leaves the confirmed root cause uncorrected; timerless VM entries after a real pause still schedule new timers `D` late.
- **Host-only reset without preserving pending timers (reset always on wake)** — rejected: would shift existing frozen timer deadlines and cause catch-up/early firing; condition on `next_deadline().is_none()` preserves frozen pending-timer behavior.
- **Content-only workaround (keep interval alive while stopped or use wall-clock stopwatch)** — rejected: changes proof timer/CPU semantics and frozen-timer contract, masks a generic node-runtime bug, and does not fix other scripts/handlers/UI callbacks.
- **Temporary/local or vendored Rune patch, or pinning a fork PR head** — rejected: breaks lockstep pin/upstream reproducibility and other checkouts; prototype remains disposable under `/tmp/opencode` only.
- **Permanent host-only workaround as if it fully fixed clock authority** — rejected: would hide the pending-timer/new-timer limitation; document it and leave the Rune authoritative-clock option as the robust future fix.

## Consequences

- **Benefit:** fixes the reported proof Stop/off-screen-pause/Sync/Start lag and Stop-before-pause variant with a small host-only change; preserves frozen pending timers/no catch-up/resume semantics and signal behavior; no Rune dependency/pin/PR, no proof content changes, and no new capabilities/NodeKinds/durable state.
- **Cost / trade-off:** host virtual clock becomes host-time-anchored whenever a VM is awake and timerless; the general pending-frozen-timer + newly scheduled timer edge remains unfixed (documented limitation); regression tests require real wall sleeps (bounded) to reproduce the wall-time/scheduler interaction; the robust Rune frame-clock authority remains deferred and the long-term clock seam stays in place until revisited.
- **Verification:** authoritative target `cargo test -p hippocompass-host` passes 152 tests with `cargo fmt --all -- --check`, `cargo build -p hippocompass-host`, and `git diff --check` clean; real-wall-time regression tests cover the reported flow, Stop-before-pause, pending-timer no-catch-up, and nonzero-host-time creation; regression sensitivity was verified by reverting the re-anchor (tests fail). Docs/changelog are updated factually; proof scripts, Rune pin, and Cargo lock entries are unchanged.
- **Scope:** host-only mitigation; no Rune repository/dependency/pin changes or PRs, no proof content changes, and no new capabilities/NodeKinds/durable state.
- **Related notes:** [host-managed node runtime](../../implemented/architecture/2026-12-24-host-managed-node-runtime.md), [host-managed node signals](../../implemented/architecture/2026-12-24-host-managed-node-signals.md), [proof stop/start button](../../implemented/feature/2026-12-25-proof-stop-button.md), [proof stopwatch, background-logic toggle, and time sync](../../implemented/feature/2026-12-25-proof-stopwatch-toggle-sync.md), [Rune lockstep pin (archived)](../../archived/architecture/2026-12-22-rune-lockstep-pin.md).
