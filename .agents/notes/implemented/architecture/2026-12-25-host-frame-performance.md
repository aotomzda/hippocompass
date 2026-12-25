---
status: implemented
category: architecture
topic: host frame performance
scope:
  - "crates/host/src/node_runtime.rs"
  - "crates/host/src/lib.rs"
  - "crates/host/src/content.rs"
  - "crates/host/src/scene.rs"
  - "crates/host/src/view.rs"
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

Constraints in force: [host-managed node runtime](../../implemented/architecture/2026-12-24-host-managed-node-runtime.md), [host-managed node signals](../../implemented/architecture/2026-12-24-host-managed-node-signals.md), [authoritative frame clock fork](../../implemented/bug-fix/2026-12-25-rune-fork-authoritative-frame-clock.md), reload generation transactions, and the project's runtime-VM testing boundary. Existing docs stated per-frame source/config scanning (`README.md` hot reload, `docs/scripting.md` hooks/reload/config polls); this change updated them factually. The drawing monitor landed separately from baseline `67ec1c8` in [drawing performance monitor](2026-12-25-drawing-performance-monitor.md); this change built on that state without modifying `draw_diag.rs`.

## Decision

Targeted, semantics-preserving host hot-path fixes are implemented and measured before and after, with no proof-script, drawing-algorithm, Cargo profile, Cargo.lock, or launcher changes:

1. **Node runtime single-pass optimization (`node_runtime.rs`, `scene.rs`, `content.rs`, `lib.rs`):** tick/poll/sync/finish and config dispatch use compact copyable pre-order scene metadata (`scene::NodeMeta` with parent indices, ownership, bounds, pause config, runtime status) instead of cloning full `NodeSnapshot` lists per pass, avoid per-pass lookup HashMaps, refresh narrow per-node probes (`scene::element_probe`/`owned_scripted_elements`) after lifecycle/signal scripts that can mutate the scene, read render-time logic pause from resolved runtime state, and dedupe same-virtual-time authoritative `Script::set_frame_clock` syncs (still synced on sync/tick including paused VMs and before signal/config/render entries). Visibility/timeout/manual/group pause resolution, render culling, background wake/re-quiesce, lifecycle enter/ready/exit, node-scoped capabilities, event/signal ordering, error handling, and scene revisions are preserved.
2. **Watch-cadence disk scans (`lib.rs`, `content.rs`, `config.rs`, `input_hooks.rs`):** disk config/content-source/hook-source scans run at most once per existing 200 ms `content::WATCH_INTERVAL` of host frame-clock time (`State::last_watch_scan`); intervening frames perform no file reads, while every `State::poll` still runs non-disk error-card/candidate reconciliation (`ContentUnit::poll_reconcile`), script/event/signal drains, and arms `tx.wake_after(WATCH_INTERVAL)`. Hot-reload/config/hook ordering and no-VM-entry idle behavior are unchanged at the bounded watch latency; direct `ContentUnit::poll_sources`/`InputPipeline::poll_sources` retain their semantics, and no new env flag/config key/persistence is added.
3. **View-build reduction (`view.rs`, `grid.rs`, `scene.rs`, `lib.rs`):** `grid::GridShapeCache` caches the grid `Shape` keyed by viewport size, transform center/zoom, and resolved minor/major colors; `view::RenderPlanCache` caches the render-node plan by scene revision; `layer_transform()` is hoisted, the content preview/rendered slot is single, Element rendering borrows the owning node runtime, and JSON-to-`Data` conversion is skipped when no listener/memo consumes it (`Script::fire` lazy iterators; `render_fn_with`). Memo keys/versions, tree order, error cards, selection/ink/menu ordering, and the drawing monitor's disabled fast path/timing semantics are preserved.
4. **Profile/launcher unchanged:** dev profile and desktop dev launcher remain unchanged; measurements used the existing headless realtime matrix and `RUNE_COMMIT_BUDGET_MS`/Rune diagnostics. No permanent frame-performance monitor env flag was added; a dev-profile/release-launcher decision or Rune paint/profile follow-up remains separate.
5. **Verification:** authoritative target `cargo fmt --all -- --check`, `cargo build -p hippocompass-host`, and `cargo test -p hippocompass-host` pass 220 tests with `git diff --check` clean. Headless realtime matrix (60 fps/120 frames and 120 fps/240 frames, noisy debug environment): static p50 3.22→2.55 ms, spin-only 5.67→4.97, timers-only 3.28→2.65, current proof 5.70→5.01 at 60 fps and 3.17→2.57 at 120 fps; current@120 over-budget frames 10/239→5/239 after the first frame; empty/minimal stayed within noise, and stopwatch commit spikes remained text-layout dominated (view ~2.0→~1.9 ms). Focused tests cover watch-cadence/no in-interval scans, scan detection at the interval, and grid/render-plan cache output parity/invalidation (center, zoom, viewport size, colors/theme, hidden grid, tree order/snapshots); README test count is 220.

## Alternatives considered

- **Measurement-first only, no host changes** — strongest case: avoids touching hot paths before real-window numbers are fully attributed. Rejected because the headless evidence already isolates per-frame node-runtime/Poll and stopwatch-commit/spike costs, and the user chose targeted fixes measured before/after; measurement remains mandatory inside the scope.
- **Change dev build profile / launcher to release first** — strongest case: a single opt-level change would likely cut all unoptimized CPU costs (host and Rune) substantially with low code risk. Rejected for now by user choice: build-time/distribution policy is deferred until after host-path measurements, and no `Cargo.toml`/`Cargo.lock`/launcher changes are allowed in this scope.
- **Add a permanent opt-in frame diagnostics module/env flag** — strongest case: ongoing frame/poll/view visibility for users. Rejected for now: overlaps the in-flight drawing monitor's files and adds surface not needed for the approved fixes; existing Rune env diagnostics and headless stats suffice for before/after, and a frame-profile feature build can be temporary if needed later.
- **Change proof content (fewer/spinner-less cards, slower stopwatch)** — strongest case: immediate perceived speedup. Rejected: changes the proof workload/behavior and masks generic host costs; proof scripts remain untouched.
- **Change drawing ink smoothing/caching in this scope** — strongest case: also removes drawing lag. Rejected: drawing behavior is covered by the separate select-draw drawing-monitor scope; only its file-overlap coordination applies here.
- **Rune upstream/fork paint or layer-structure changes** — strongest case: needed if compositor/paint dominates after host fixes. Deferred: requires fork lockstep/pin discipline and real-window frame-stage evidence; investigate only as a follow-up from measurements.

## Consequences

- **Benefit:** per-frame disk scans and redundant node-snapshot/HashMap work are removed while 16 Elements animate, stopwatch-commit view/grid rebuild cost is reduced, animation frames/interactions stay more responsive, and all node-runtime/pause/wake/signal/frame-clock/reload semantics and rendered output remain unchanged. Before/after numbers give an objective basis for a later dev-profile/release-launcher decision.
- **Cost / trade-off:** hot reload and live config edits are observed at the 200 ms watch cadence rather than every frame (bounded latency matching the existing wake); timing-sensitive tests advance frame time deterministically. Single-pass snapshot reuse refreshes probes after lifecycle/signal mutations, and view/grid caches invalidate on every transform, viewport, color/theme, and visibility change. Debug-frame costs outside host hot paths (Rune paint/compositor in opt-level-0 builds) may remain and are a separate follow-up. `crates/host/src/draw_diag.rs`, proof content, `config.json`, notes, and Cargo/profile/launcher files were unchanged.
- **Validation and observations:** authoritative tests pass 220; measured improvements and cache/cadence coverage are recorded above and in `docs/changelog.md`. Known pre-existing observation: `scripts/dev/fast-content-check.py` reports 14/15 with the stale `native-middle-drag-pan` expectation identically on baseline, untouched per the runtime-VM content policy. Out-of-scope residual overheads observed and not implemented: `drain_controller_events`/`node_event_json` overhead, `RootScene::poll` full `NodeSnapshot` clones for awake Element/Controller poll events, selection `hit_test`/outline snapshot clones, and residual Rune paint/layout/text cost.
- **Related notes:** [drawing performance monitor](2026-12-25-drawing-performance-monitor.md), [host-managed node runtime](../../implemented/architecture/2026-12-24-host-managed-node-runtime.md), [host-managed node signals](../../implemented/architecture/2026-12-24-host-managed-node-signals.md), [Rune fork authoritative frame clock](../../implemented/bug-fix/2026-12-25-rune-fork-authoritative-frame-clock.md), [reload generation transactions](../../implemented/architecture/2026-12-23-reload-generation-transactions.md), [runtime-VM content test boundary](../../implemented/process/2026-12-24-runtime-vm-content-not-app-tests.md).
