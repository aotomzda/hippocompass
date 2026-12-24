---
status: proposed
category: bug-fix
topic: Rune fork authoritative frame clock
scope:
  - "crates/host/src/node_runtime.rs"
  - "crates/host/tests/extensions.rs"
  - "crates/host/tests/extensions_generation.rs"
  - "crates/host/tests/fixtures/**"
  - "Cargo.toml"
  - "Cargo.lock"
  - "docs/architecture.md"
  - "docs/scripting.md"
  - "docs/changelog.md"
  - "AGENTS.md"
decided: 2026-12-25
supersedes:
  - ".agents/notes/implemented/architecture/2026-12-22-rune-lockstep-pin.md"
  - ".agents/notes/implemented/bug-fix/2026-12-25-node-vm-virtual-clock-scheduler-drift.md"
superseded_by: []
---

# Replace node-VM clock mitigation with fork-pinned Rune authoritative frame clock

## Problem

The root cause of the node-VM timer drift is the clock-domain mismatch between the host node-VM virtual clock and Rune's internal `rune-psychoscript` scheduler (`Sched::now()`/`now_at()` use wall `read_at.elapsed()`; idle `Script::poll` early-returns without syncing `Sched`; `sync_sched_clock` takes `max(inner.clock, s.now_at(real))`, so after a full pause of wall duration `D` a later VM entry schedules timers `D` in the future). The landed host-only mitigation (`crates/host/src/node_runtime.rs`, re-anchor `clock_offset` to the VM creation origin when awake/healthy/timerless) fixes the reported Stop → off-screen full pause → return → Sync → Start flow but intentionally cannot fix a new timer scheduled from a handler/UI while another frozen timer is still pending across a pause (`Script::next_deadline().is_some()` prevents re-anchoring). The user chose to:

1. Showcase that remaining unmitigated case with a disposable measurement report (after the host mitigation lands) so the limitation is demonstrated without adding a test that asserts broken behavior.
2. Then adopt a fork-pinned Rune authoritative frame-clock fix (no upstream `anomalyco/rune` PR): fork base is current upstream `dev` at `fe9b5cfd5409a32d66958d3ecad4645197ae2c75`; pin both `rune` and `rune-psychoscript` to the fork URL at the same new revision; push the fork branch only.

A disposable prototype in `/tmp/opencode/rune-dev` + `/tmp/opencode/host-clock-sanity` already validated the Rune authoritative frame-clock change against the reported repro: copy/original matched at every mark (`240 → 1320`), Stop-before-pause matched, pending-timer freeze/no-catch-up held, signal latency stayed frame-scale, and host 148 + Rune task/script tests passed. That prototype also showed removal of the host mitigation is compatible with the robust fix.

## Decision

**Fork-pinned robust fix now; remove the host-only mitigation once the fork pin lands.**

- **GitHub/fork mechanics:** use the authenticated `gh` account `aotomzda` (HTTPS credential helper already configured; no PR to `anomalyco/rune`) to create/use `https://github.com/aotomzda/rune`, branch `fix/node-vm-frame-clock` from `fe9b5cfd5409a32d66958d3ecad4645197ae2c75`, and push the branch only. Capture the resulting fork commit SHA.
- **Rune fork changes (same commit for both crates):**
  - `crates/rune-psychoscript/src/task.rs`: add `Sched.authoritative_clock` + `set_authoritative_clock`; when authoritative, `Sched::now()`/`now_at()` return `self.clock` without wall interpolation, and timer `delay()` deadlines use that authoritative clock. Keep wall-interpolated behavior unchanged when the mode is not enabled.
  - `crates/rune-psychoscript/src/script.rs`: add `Inner.frame_clock_authoritative` and public `Script::set_frame_clock(now: f64)` that updates inner frame clock and synchronously syncs `Sched` clock/authority to `now` without entering JS callbacks (handles no live VM / busy borrow safely); make `Script::poll(now, tx)` sync the authoritative scheduler clock even on its no-due-work early-return path; make `Inner::sync_sched_clock` set the authoritative clock directly instead of overriding it with `max(inner.clock, s.now_at(real_wall))`. Preserve non-authoritative default behavior.
  - **Reload/new-VM hardening:** ensure a fresh/reloaded VM (`Inner::swap` / `Base`/`Vm` creation) inherits the script's authoritative frame-clock mode and current `inner.clock` into its new `Sched`, so generic `Script::reload`/error-card reload and host node-VM recreation remain authoritative. Add Rune tests for authoritative frame-clock timing under wall sleep, poll no-due sync, and reload/new-VM inheritance; run relevant Rune tests and push the fork branch.
- **Hippocompass dependency pin:** update `Cargo.toml` so both `rune = { git = "https://github.com/aotomzda/rune", rev = "<fork-SHA>", ... }` and `rune-psychoscript = { git = "https://github.com/aotomzda/rune", rev = "<fork-SHA>", ... }` use the same fork revision, regenerate `Cargo.lock`, and update the `AGENTS.md` Rune lockstep rule (and supersede the old lockstep-pin note) to the fork URL + shared revision. This supersedes the previous `anomalyco/rune` `7ef18ef` pin; upstream `dev` history since `7ef18ef` is included in the fork commit.
- **Host integration (`crates/host/src/node_runtime.rs`):** add `NodeVm::sync_frame_clock(now)` calling `script.set_frame_clock(self.virtual_now(now))`; call it after `update_clock(paused, now)` in `sync_single_vm` and the `tick` polling path (including paused VMs, without entering their logic) and before signal handler/config/render/UI entries (with `ScriptOptions::around` if needed to sync before UI callbacks). Keep virtual clock offsets/frozen timers/re-quiesce/signals intact. **Remove the host-only mitigation** (`reanchor_idle_clock`/`clock_origin` and its condition) — the authoritative Rune clock makes it unnecessary and avoids virtual-clock discontinuities; the host virtual clock remains continuous (`host now − creation origin − accumulated paused duration`).
- **Showcase (disposable, no repo changes):** after the mitigation target, run a temporary instrumented content/fixture probe (under `/tmp/opencode`) with a node VM holding a pending timer across an off-screen full pause and scheduling a new timer from a signal/UI handler while that pending timer remains; report the new timer’s measured lag (~`D`) to the user. Do not add a host test asserting this broken behavior; the limitation is documented and becomes a fixed-behavior regression under this fork fix.
- **Host tests:** update/replace mitigation-specific tests with robust authoritative-clock tests: both reported repro variants with real wall sleeps, peer alignment, frozen pending-timer no-catch-up/remaining-delay resume, **new timer scheduled via signal/UI while another frozen timer is pending across an off-screen pause now starting without pause lag**, nonzero-host-time VM creation/timers in `enter`/`ready`, and reload/new-VM inheritance; keep test-owned fixtures and do not touch proof content. Run full host suite, fmt/check/diff checks.
- **Docs:** update `docs/architecture.md` and `docs/scripting.md` to describe the authoritative host frame clock synced for node VMs (pause/wake/entries), remove/reword the host-only re-anchor limitation, update `docs/changelog.md` (2026-12-25 fork-based robust fix entry), and update `AGENTS.md` node-runtime + fork lockstep invariants. Document that the fork URL/commit is temporary until upstream adoption is separately decided.

## Alternatives considered

- **Keep host-only re-anchor mitigation only** — strongest case: already landed, no fork/dependency change; fixes reported Stop/Sync/Start flow and preserves frozen pending timers. Rejected as final: leaves the documented pending-timer + newly-scheduled timer edge unfixed, where the host cannot reset offset because pending timers keep the frozen domain and Rune still injects wall-inflated scheduler time.
- **Keep mitigation alongside the fork authoritative clock fix** — strongest case: defense in depth if Rune behavior regresses. Rejected: once Rune frame clock is authoritative, re-anchor is redundant and introduces a virtual-clock discontinuity on timerless wake; continuous host virtual time is simpler and testable. (Mitigation code/history remains in git history if needed.)
- **Wait for an upstream `anomalyco/rune` PR/merge** — strongest case: keeps dependency on official upstream URL and lockstep pin. Rejected by user choice: user is not the maintainer and chose a fork pin now (`aotomzda/rune`, branch pushed only, no upstream PR).
- **Pin a fork PR head temporarily / local Cargo path patch** — strongest case: no fork URL rule change. Rejected as final: local paths are not reproducible; a fork commit on a pushed branch is a stable, shared lockstep pin; upstream migration can be revisited later if desired.
- **Content-only timer workaround or keeping intervals alive while stopped** — rejected: masks clock-domain bug, changes proof timer semantics/contract, leaves all other node scripts/handlers vulnerable.
- **Test asserting the current mitigation limitation** — rejected: would codify broken behavior in the host suite; use a disposable showcase report now and add a desired-behavior regression test under the fork fix instead.

## Consequences

- **Benefit:** full clock-domain fix for node-VM timers and handler/UI-scheduled timers after any pause/wake, including the previously unfixable pending-frozen-timer + new-timer edge; Rune authoritative frame clock opt-in preserves normal non-authoritative Rune behavior; signal/Node capabilities/Element snapshots/proof content unchanged; host clock logic simplifies (no re-anchor heuristic/limitation).
- **Cost / trade-off:** Rune dependency moves to fork URL `https://github.com/aotomzda/rune` at a new commit (includes upstream `dev` changes since `7ef18ef` and a fork-pinned lockstep rule); requires maintaining/pushing the fork branch and regenerating `Cargo.lock`; larger dependency/pin diff and Rune-side tests/reload hardening; removes previous mitigation code/tests/doc wording; full rebuild of Rune crates.
- **Verification:** Rune fork tests (authoritative clock, poll no-due, reload/new-VM inheritance, existing scheduler/timer tests); Hippocompass real-wall-time host regressions for both repro variants, pending-timer no-catch-up, pending-timer + new-timer edge, nonzero-host-time `enter` timers, reload inheritance; full `cargo test -p hippocompass-host`, `cargo fmt --all -- --check`, `git diff --check`; docs/changelog/AGENTS updated; no proof content changes.
- **Approval/blockers:** explicit user approval is required for this new proposed note, fork creation/push, fork lockstep pin URL/revision change, and removal of the host mitigation. Fork/HTTPS push mechanics are feasible with current `gh` auth (`aotomzda`, repo scope; `https://github.com/aotomzda/rune` does not exist yet and will be created from `anomalyco/rune`; branch from `fe9b5cfd`; no PR to `anomalyco/rune`). Showcase is disposable only; no repo changes.
- **Related notes:** [host-managed node runtime](../../implemented/architecture/2026-12-24-host-managed-node-runtime.md), [host-managed node signals](../../implemented/architecture/2026-12-24-host-managed-node-signals.md), [Rune lockstep dependency pin](../../implemented/architecture/2026-12-22-rune-lockstep-pin.md), [node-VM virtual clock mitigation](../../implemented/bug-fix/2026-12-25-node-vm-virtual-clock-scheduler-drift.md), [proof stop/start button](../../implemented/feature/2026-12-25-proof-stop-button.md), [proof stopwatch, background-logic toggle, and time sync](../../implemented/feature/2026-12-25-proof-stopwatch-toggle-sync.md).