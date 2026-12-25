---
status: archived
category: bug-fix
topic: Rune fork authoritative frame clock
scope:
  - "crates/host/src/node_runtime.rs"
  - "crates/host/tests/extensions.rs"
  - "crates/host/tests/fixtures/**"
  - "Cargo.toml"
  - "Cargo.lock"
  - "docs/architecture.md"
  - "docs/scripting.md"
  - "docs/changelog.md"
  - "AGENTS.md"
decided: 2026-12-25
supersedes:
  - ".agents/notes/archived/architecture/2026-12-22-rune-lockstep-pin.md"
  - ".agents/notes/archived/bug-fix/2026-12-25-node-vm-virtual-clock-scheduler-drift.md"
superseded_by:
  - ".agents/notes/implemented/architecture/2026-12-25-rune-official-dependency.md"
---

# Replace node-VM clock mitigation with fork-pinned Rune authoritative frame clock

## Problem

The root cause of the node-VM timer drift is the clock-domain mismatch between the host node-VM virtual clock and Rune's internal `rune-psychoscript` scheduler (`Sched::now()`/`now_at()` use wall `read_at.elapsed()`; idle `Script::poll` early-returns without syncing `Sched`; `sync_sched_clock` takes `max(inner.clock, s.now_at(real))`, so after a full pause of wall duration `D` a later VM entry schedules timers `D` in the future). The landed host-only mitigation (`crates/host/src/node_runtime.rs`, re-anchor `clock_offset` to the VM creation origin when awake/healthy/timerless) fixes the reported Stop → off-screen full pause → return → Sync → Start flow but intentionally cannot fix a new timer scheduled from a handler/UI while another frozen timer is still pending across a pause (`Script::next_deadline().is_some()` prevents re-anchoring). The user chose to:

1. Showcase that remaining unmitigated case with a disposable measurement report (after the host mitigation lands) so the limitation is demonstrated without adding a test that asserts broken behavior.
2. Then adopt a fork-pinned Rune authoritative frame-clock fix (no upstream `anomalyco/rune` PR): fork base is current upstream `dev` at `fe9b5cfd5409a32d66958d3ecad4645197ae2c75`; pin both `rune` and `rune-psychoscript` to the fork URL at the same new revision; push the fork branch only.

A disposable prototype in `/tmp/opencode/rune-dev` + `/tmp/opencode/host-clock-sanity` already validated the Rune authoritative frame-clock change against the reported repro: copy/original matched at every mark (`240 → 1320`), Stop-before-pause matched, pending-timer freeze/no-catch-up held, signal latency stayed frame-scale, and host 148 + Rune task/script tests passed. That prototype also showed removal of the host mitigation is compatible with the robust fix.

## Decision

**Fork-pinned robust Rune frame-clock fix is landed; the host-only recovery mitigation is removed.**

- **Fork pin:** `Cargo.toml` pins both `rune` and `rune-psychoscript` to the same fork revision: `https://github.com/aotomzda/rune`, branch `fix/node-vm-frame-clock`, rev `e245bf978c86a4fd49fdd334ac92cc0a690d16c1` (based on upstream `dev` `fe9b5cfd5409a32d66958d3ecad4645197ae2c75`). `Cargo.lock` was regenerated from that revision. The fork branch was pushed only (no PR to `anomalyco/rune`); this replaces the previous `anomalyco/rune` `7ef18ef` pin and `AGENTS.md` records the temporary fork lockstep rule.
- **Rune fork changes (same commit for both crates):**
  - `crates/rune-psychoscript/src/task.rs`: `Sched.authoritative_clock` and `set_authoritative_clock`; in authoritative mode `Sched::now()`/`now_at()` return `self.clock` without wall interpolation and timer `delay()` deadlines use that clock. Non-authoritative wall-interpolated behavior is unchanged.
  - `crates/rune-psychoscript/src/script.rs`: `Inner.frame_clock_authoritative` and public `Script::set_frame_clock(now: f64)` update the inner frame clock and synchronously sync `Sched` clock/authority to `now` without entering JS callbacks (handling no live VM / busy borrow safely); `Script::poll(now, tx)` syncs the authoritative scheduler clock even on the no-due-work early-return path; `Inner::sync_sched_clock` sets the authoritative clock directly instead of `max(inner.clock, s.now_at(real_wall))`. Non-authoritative default behavior is preserved.
  - Reload/new-VM hardening: fresh/reloaded VMs (`Inner::swap` / `Base`/`Vm` creation) inherit the script's authoritative frame-clock mode and current `inner.clock` into their new `Sched`, so `Script::reload`/error-card reload and host node-VM recreation remain authoritative. Rune fork tests cover authoritative timing under wall sleep, poll no-due sync, and reload/new-VM inheritance.
- **Host integration (`crates/host/src/node_runtime.rs`):** `NodeVm::sync_frame_clock(now)` calls `script.set_frame_clock(self.virtual_now(now))`; it runs after `update_clock(paused, now)` in `sync_single_vm` and the `tick` polling path (including paused VMs, without entering their logic) and before signal/config/render/UI entries. Virtual clock offsets/frozen timers/re-quiesce/signals remain intact. The previous host-only mitigation (`reanchor_idle_clock`/`clock_origin`) is removed; the host virtual clock remains continuous (`host now - creation origin - accumulated paused duration`).
- **Showcase:** the pending-timer + new-timer limitation was demonstrated with a disposable probe under `/tmp/opencode` before the fix; no repository change or test asserting broken behavior was added. Fixed-behavior regression tests now cover that case.
- **Host tests:** `crates/host/tests/extensions.rs` uses test-owned fixtures, including `node_pending_new_timer.js`, and covers both reported real-wall repro variants and peer alignment, frozen pending-timer no-catch-up/remaining-delay resume, new timers scheduled via signal or UI callback while another frozen timer is pending across an off-screen pause starting without pause lag, nonzero-host-time VM creation/timers in `enter`/`ready`, and reload/new-VM authoritative inheritance; proof content is untouched.
- **Docs:** `docs/architecture.md` and `docs/scripting.md` describe the authoritative host frame clock synced for node VMs (pause/wake/entries) and remove the host-only re-anchor limitation; `docs/changelog.md` has the 2026-12-25 fork-based robust fix entry; `AGENTS.md` records the node-runtime and temporary fork lockstep invariants. The fork URL/commit is temporary until upstream adoption is separately decided.

## Alternatives considered

- **Keep host-only re-anchor mitigation only** — strongest case: already landed, no fork/dependency change; fixes reported Stop/Sync/Start flow and preserves frozen pending timers. Rejected as final: leaves the documented pending-timer + newly-scheduled timer edge unfixed, where the host cannot reset offset because pending timers keep the frozen domain and Rune still injects wall-inflated scheduler time.
- **Keep mitigation alongside the fork authoritative clock fix** — strongest case: defense in depth if Rune behavior regresses. Rejected: once Rune frame clock is authoritative, re-anchor is redundant and introduces a virtual-clock discontinuity on timerless wake; continuous host virtual time is simpler and testable. (Mitigation code/history remains in git history if needed.)
- **Wait for an upstream `anomalyco/rune` PR/merge** — strongest case: keeps dependency on official upstream URL and lockstep pin. Rejected by user choice: user is not the maintainer and chose a fork pin now (`aotomzda/rune`, branch pushed only, no upstream PR).
- **Pin a fork PR head temporarily / local Cargo path patch** — strongest case: no fork URL rule change. Rejected as final: local paths are not reproducible; a fork commit on a pushed branch is a stable, shared lockstep pin; upstream migration can be revisited later if desired.
- **Content-only timer workaround or keeping intervals alive while stopped** — rejected: masks clock-domain bug, changes proof timer semantics/contract, leaves all other node scripts/handlers vulnerable.
- **Test asserting the current mitigation limitation** — rejected: would codify broken behavior in the host suite; use a disposable showcase report now and add a desired-behavior regression test under the fork fix instead.

## Consequences

- **Benefit:** full clock-domain fix for node-VM timers and handler/UI-scheduled timers after any pause/wake, including the previously unfixable pending-frozen-timer + new-timer edge; Rune authoritative frame clock opt-in preserves normal non-authoritative Rune behavior; signal/Node capabilities/Element snapshots/proof content are unchanged; host clock logic is simpler (no re-anchor heuristic/limitation).
- **Cost / trade-off:** Rune dependency uses fork URL `https://github.com/aotomzda/rune` at commit `e245bf978c86a4fd49fdd334ac92cc0a690d16c1` (includes upstream `dev` changes since `7ef18ef` and a fork-pinned lockstep rule); maintaining/pushing the fork branch and regenerating `Cargo.lock` are required; the dependency/pin diff is larger and includes Rune-side tests/reload hardening; previous mitigation code/tests/doc wording were removed; Rune crates require a full rebuild. The fork URL/commit remains temporary until upstream adoption is separately decided.
- **Verification:** authoritative target `cargo fmt --all -- --check`, `cargo build -p hippocompass-host`, and `cargo test -p hippocompass-host` pass 155 tests (extensions 33) with `git diff --check` clean and `Cargo.lock` consistent with the same fork revision; host real-wall regressions cover both repro variants, pending-timer no-catch-up, pending-timer + signal/UI-scheduled new-timer, nonzero-host-time `enter` timers, and reload/new-VM inheritance. Rune fork full lib suite run: 279 passed / 4 failed (3 pre-existing unrelated + one order-dependent retained test passing individually), reported and not blockers. Docs/changelog/AGENTS are updated; proof content is unchanged.
- **Fork/upstream:** `https://github.com/aotomzda/rune` branch `fix/node-vm-frame-clock` at `e245bf978c86a4fd49fdd334ac92cc0a690d16c1`; branch pushed only, no PR to `anomalyco/rune`; temporary until upstream adoption is separately decided. Supersedes the archived Rune lockstep pin and host-only clock mitigation notes.
- **Related notes:** [host-managed node runtime](../../implemented/architecture/2026-12-24-host-managed-node-runtime.md), [host-managed node signals](../../implemented/architecture/2026-12-24-host-managed-node-signals.md), [Rune lockstep dependency pin (archived)](../../archived/architecture/2026-12-22-rune-lockstep-pin.md), [node-VM virtual clock mitigation (archived)](../../archived/bug-fix/2026-12-25-node-vm-virtual-clock-scheduler-drift.md), [proof stop/start button](../../implemented/feature/2026-12-25-proof-stop-button.md), [proof stopwatch, background-logic toggle, and time sync](../../implemented/feature/2026-12-25-proof-stopwatch-toggle-sync.md).
