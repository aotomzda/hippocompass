---
status: proposed
category: architecture
topic: host frame performance
scope:
  - "crates/host/src/node_runtime.rs"
  - "crates/host/src/lib.rs"
  - "crates/host/src/content.rs"
  - "crates/host/src/scene.rs"
  - "crates/host/src/view.rs"
  - "crates/host/src/config.rs"
  - "crates/host/src/input_hooks.rs"
  - "crates/host/src/grid.rs"
  - "crates/host/tests/**"
  - "docs/architecture.md"
  - "docs/scripting.md"
  - "docs/changelog.md"
  - "README.md"
decided: 2026-12-25
supersedes: []
superseded_by: []
---

# Host frame performance

## Problem

The user reports that the proof cards feel slow generally, not only while drawing, and suspects a frame-rate drop ("the testing card become slow... it needs your investigation"). This is a host/runtime performance change with no requested feature or visual behavior change; the approved scope is targeted host hot-path fixes, measured before and after, while preserving all existing semantics. Dev-profile, `Cargo.toml`/`Cargo.lock`, and launcher changes are explicitly out of this scope for now.

Read-only investigation with the existing debug binary (from 67ec1c8, desktop dev launcher runs `cargo run` debug, so dependencies are unoptimized at opt-level 0) using headless realtime runs (`target/debug/hippocompass-host --tool ... --realtime --frames 120 --fps 60`, plus `--fps 120 --frames 240`) measured:

- Empty workspace: frame CPU p50 ~0.54 ms / p95 ~0.89 ms (0 animating frames).
- Minimal content tool: p50 ~0.73 ms / p95 ~1.29 ms.
- Proof static (spin and timers disabled): p50 ~1.7–2.0 ms / p95 ~3.3 ms, including ~1.2 ms/frame host poll over the minimal tool even when nothing changes.
- Proof spin-only (timers disabled): p50 ~3.7–4.4 ms / p95 ~5.4–6.3 ms, 119/119 frames animating.
- Proof timers-only (spinners static): p50 ~2.0 ms / p95 ~10.4 ms (100 ms stopwatch commit spikes).
- Proof current: p50 ~3.8–4.1 ms / p95 ~10.4–11.2 ms; at 120 fps, 18 of 239 frames exceeded the 8.33 ms budget.
- `RUNE_COMMIT_BUDGET_MS=4` stopped-watch commit: ~4.4 ms total (`view 1.7–2.2, layout 0.7–0.8 (text 0.4), apply 0.8`); initial commit ~19 ms mostly text layout; roughly one over-budget poll commit per stopwatch tick.
- Adding a 3 MB extra `.js` file to the tool directory added ~1.4 ms/frame, confirming source files are read on every poll/frame (current proof sources are ~23 KB, so small today but scaling with tool/hook source size).

Ranked causes: (1) two native spin loops keep Rune animating at display refresh forever, so host `State::poll` and Rune paint run every frame; (2) 100 ms stopwatch `setElement` prop updates trigger a scene revision, host `view()` rebuild, and Rune commit (~4.4 ms) every 100 ms, with two cards able to drift into alternating commits; (3) node-runtime tick/poll clones the full node-snapshot list several times per frame, builds per-pass HashMaps, and performs per-node snapshot lookups for 16 Elements (~1.2 ms/frame debug even unchanged); (4) `view()` itself costs ~1.9 ms per commit (grid shape rebuild, render-node/snapshot work, 16 Element wrappers and memo dispatch); (5) Rune paint/compositor cost of 16 full-viewport Element wrappers plus content/grid on animation frames is not attributable from headless CPU alone; (6) fork authoritative-clock sync calls and Rune upstream changes are lower-likelihood contributors; (7) drawing ink rebuild is separate and covered by the in-flight [drawing performance monitor](2026-12-25-drawing-performance-monitor.md).

Constraints in force: [host-managed node runtime](../../implemented/architecture/2026-12-24-host-managed-node-runtime.md), [host-managed node signals](../../implemented/architecture/2026-12-24-host-managed-node-signals.md), [authoritative frame clock fork](../../implemented/bug-fix/2026-12-25-rune-fork-authoritative-frame-clock.md), reload generation transactions, and the project's runtime-VM testing boundary. Existing docs currently state per-frame source/config scanning (`README.md` hot reload, `docs/scripting.md` hooks/reload/config polls), which this change updates factually. The drawing monitor is being implemented separately from baseline 67ec1c8 and touches `crates/host/src/lib.rs`, `view.rs`, tests, and docs; frame-perf implementation must wait for its integration or coordinate/rebase edits so both changes land without conflicting hooks or file overlap.

## Decision

Apply targeted, semantics-preserving host hot-path fixes, measured before and after, with no proof-script, drawing-algorithm, Cargo profile, Cargo.lock, or launcher changes:

1. **Node runtime tick/poll single-pass optimization (`node_runtime.rs`, `scene.rs`, `content.rs`, `lib.rs`):** collect node snapshots once per tick where semantics allow instead of 3–4 full-list clones, eliminate per-pass HashMaps and per-node `scene.node()` clones where possible, and avoid redundant frame-clock syncs across resolve/sync/tick/render calls. Preserve exactly: visibility/auto-pause/manual/group pause resolution, render culling, background wake/re-quiesce, lifecycle enter/ready/exit, node-scoped capabilities, signal queue/delivery ordering and wakes, and authoritative host frame-clock behavior for paused and awake node VMs.
2. **Throttle watcher scans to the existing 200 ms watch wake (`lib.rs`, `content.rs`, `config.rs`, `input_hooks.rs`):** stop scanning config/tool sources/hook sources on every animation frame; perform scans at most on the existing 200 ms `WATCH_INTERVAL` cadence (still arming the periodic wake so idle windows notice edits, and headless frame-time advancement still drives scans). Keep hot-reload/config-changed latency and semantics unchanged at the 200 ms wake bound, keep no-VM-entry when idle/unchanged, and perform no per-frame file reads. No new env vars, config keys, or persistence.
3. **Reduce view-build cost (`view.rs`, `grid.rs`, `scene.rs`, `lib.rs`):** cache the grid `Shape` by transform/viewport size/grid colors so commits do not rebuild geometry every time; avoid redundant render-node/snapshot cloning, per-element owning-snapshot lookups, and `Data` conversions where safe. Preserve tree-order rendering, Element snapshots/revisions, Rune memo keys/versions, error-card handling, selection/ink/menu ordering, and unchanged output.
4. **Profile/launcher unchanged in this scope:** keep the dev profile and desktop dev launcher as-is. Measure before/after using the existing headless realtime matrix and `RUNE_COMMIT_BUDGET_MS` (plus `RUNE_PERF_WARN` when useful); a dev-profile opt-level or release-launcher decision is deferred until after these measurements. No permanent frame-performance monitor env flag is added; Rune's built-in diagnostics plus headless stats provide attribution, and a deeper Rune `frame-profile` build or paint investigation is a possible follow-up only if host fixes leave a paint-bound gap.
5. **Verification:** record before/after headless realtime matrix numbers (empty/minimal/proof static/spin-only/timers-only/current at 60 and 120 fps) and `RUNE_COMMIT_BUDGET_MS` commit breakdowns; run full `cargo test -p hippocompass-host`, formatting/build checks, and add focused host tests covering throttled scans (e.g., source/config change detected within the watch interval but no rescan/no file read on intervening in-interval frames) and grid/view cache correctness/invalidation (camera/zoom, viewport size, colors/theme dark switch, hidden grid, tree order/snapshots unchanged). Update `docs/architecture.md`, `docs/scripting.md`, `README.md`, and `docs/changelog.md` factually for the watch-cadence scanning and measured host-path behavior.

## Alternatives considered

- **Measurement-first only, no host changes** — strongest case: avoids touching hot paths before real-window numbers are fully attributed. Rejected because the headless evidence already isolates per-frame node-runtime/Poll and stopwatch-commit/spike costs, and the user chose targeted fixes measured before/after; measurement remains mandatory inside the scope.
- **Change dev build profile / launcher to release first** — strongest case: a single opt-level change would likely cut all unoptimized CPU costs (host and Rune) substantially with low code risk. Rejected for now by user choice: build-time/distribution policy is deferred until after host-path measurements, and no `Cargo.toml`/`Cargo.lock`/launcher changes are allowed in this scope.
- **Add a permanent opt-in frame diagnostics module/env flag** — strongest case: ongoing frame/poll/view visibility for users. Rejected for now: overlaps the in-flight drawing monitor's files and adds surface not needed for the approved fixes; existing Rune env diagnostics and headless stats suffice for before/after, and a frame-profile feature build can be temporary if needed later.
- **Change proof content (fewer/spinner-less cards, slower stopwatch)** — strongest case: immediate perceived speedup. Rejected: changes the proof workload/behavior and masks generic host costs; proof scripts remain untouched.
- **Change drawing ink smoothing/caching in this scope** — strongest case: also removes drawing lag. Rejected: drawing behavior is covered by the separate select-draw drawing-monitor scope; only its file-overlap coordination applies here.
- **Rune upstream/fork paint or layer-structure changes** — strongest case: needed if compositor/paint dominates after host fixes. Deferred: requires fork lockstep/pin discipline and real-window frame-stage evidence; investigate only as a follow-up from measurements.

## Consequences

- **Benefit:** removes per-frame disk scans and redundant node-snapshot/HashMap work while 16 Elements animate, reduces stopwatch-commit view/grid rebuild cost, keeps animation frames and interactions responsive, and keeps all node-runtime/pause/wake/signal/frame-clock/reload semantics and rendered output unchanged. Before/after numbers give an objective basis for a later dev-profile/release-launcher decision.
- **Cost / trade-off:** hot reload and live config edits are observed at the 200 ms watch cadence rather than every frame (bounded latency, consistent with the existing wake), so tests or expectations relying on same-frame rescan may need deterministic frame-time advancement; single-pass snapshot reuse must preserve intermediate state after lifecycle/signal mutations (re-resolve where required), and view/grid caching must invalidate on every transform, viewport, color/theme, and visibility change or output becomes stale. Debug-frame costs outside the host hot paths (Rune paint/compositor in an opt-level-0 build) may remain; if so, paint/profile follow-up is explicitly separate. Implementation cannot start until select-draw's drawing-monitor integration is merged or coordinated, to avoid conflicting `lib.rs`/`view.rs` and test/doc edits.
- **Validation / follow-up:** before/after headless matrix and commit diagnostics, host tests for scan cadence and cache invalidation, full host test suite, and factual doc updates are required; if residual frame cost is paint/Rune-side, a separate decision will consider dev-profile optimization or Rune-side investigation rather than expanding this scope.
- **Related notes:** [drawing performance monitor](2026-12-25-drawing-performance-monitor.md) (separate scope, file-overlap coordination), [host-managed node runtime](../../implemented/architecture/2026-12-24-host-managed-node-runtime.md), [host-managed node signals](../../implemented/architecture/2026-12-24-host-managed-node-signals.md), [Rune fork authoritative frame clock](../../implemented/bug-fix/2026-12-25-rune-fork-authoritative-frame-clock.md), [reload generation transactions](../../implemented/architecture/2026-12-23-reload-generation-transactions.md), [runtime-VM content test boundary](../../implemented/process/2026-12-24-runtime-vm-content-not-app-tests.md).
