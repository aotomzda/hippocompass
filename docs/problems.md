# Open problems

Current known problems for the native Blood host on the `blood` branch. Entries are current observations only — not decisions, deferred ideas, or history. Every listed entry is open (there is no status field). When a problem is fixed or no longer holds, remove its entry and record the change in [Changelog](changelog.md) (plus a `.agents/notes/` decision note when the fix is non-trivial); no resolved or archive section is kept here.

Each entry records fixed bullets: **Area**, **Impact**, **Symptoms and evidence**, **Current mitigation**, **Open questions / next investigation**, and **Links**. Evidence is dated and updated when facts change; rationale and alternatives live in the linked notes.

## Real-window Blood GPU paint and frame cost are unmeasured on a display

- **Area:** Blood host rendering (`src/view.blood`, `src/host.blood`), `pkg/ui` GPU paint path, and opt-in `HIPPOCOMPASS_DRAW_LOG` monitor (`src/draw_diag.blood`).
- **Impact:** headless tests verify cache hit rates, GPU stroke coordinates, and memoized surface render counts, but actual desktop compositor/GPU frame times under sustained freehand drawing and proof animations are unmeasured on a live display.
- **Symptoms and evidence:** O(1) world-space ink transform (`Style.scale` + `View.begin_memo`) eliminates pan/zoom/resize CPU primitive rebuilds, and `HIPPOCOMPASS_DRAW_LOG` measures host-side smoothing/prim/ink timings, but neither measures downstream `pkg/ui` GPU paint or display presentation latency.
- **Current mitigation:** world-space `InkPrimCache`, incremental `ActiveStrokeFilter`, `GridPrimCache`, `RenderPlanCache`, memoized dirty-only Element surface rendering, and opt-in `HIPPOCOMPASS_DRAW_LOG`.
- **Open questions / next investigation:** run `HIPPOCOMPASS_DRAW_LOG=stderr blood run --release -- --tool scripts/proof` on a live desktop display to capture real-window draw timings and compare against perceived responsiveness.
- **Links:** [Blood host performance](../.agents/notes/implemented/architecture/2026-12-25-blood-host-performance.md), [world-space ink and draw diagnostics](../.agents/notes/implemented/architecture/2026-12-25-blood-world-ink-and-draw-diag.md), [README diagnostics](../README.md#drawing-performance-diagnostics-opt-in).

## Initial `PollTick`/`FrameTick` arming waits for the first UI message

- **Area:** desktop entry loop (`src/main.blood`).
- **Impact:** hot-reload/config scanning (`PollTick`) and node-VM timers/stopwatches (`FrameTick`) are armed inside the `ui.app.run` message handler rather than before the first event, so an idle window that has not received any initial pointer/window event will not tick until the first event arrives.
- **Symptoms and evidence:** in `src/main.blood`, `if !s.poll_armed` and `if !s.frame_armed` run only inside the update closure passed to `ui.app.run`.
- **Current mitigation:** any first window/input message arms both timers and keeps them rescheduled normally afterward.
- **Open questions / next investigation:** verify whether `ui.app.run` emits a startup event on launch; if not, arm initial `PollTick`/`FrameTick` via `ui.app` startup hook or initial command support.
- **Links:** [src/main.blood](../src/main.blood).

## Blood binary lacks headless `--tree`/`--snap`/`--script` CLI flags

- **Area:** CLI headless inspection and compatibility with `scripts/dev/fast-content-check.py`.
- **Impact:** the legacy Python fast-content harness targets the Rust/Rune binary's `--tree`/`--snap`/`--script` flags (on `exp/thin-host`) and cannot drive the Blood binary directly.
- **Symptoms and evidence:** `src/paths.blood` parses only `--tool` and `--hooks`. Verification on `blood` uses in-process Blood tests (`blood test 'hippocompass.' --engine native`) including `ui.Scene`/`ui.Window.headless` and real unmodified `scripts/proof/{init,card}.js`.
- **Current mitigation:** comprehensive native test suite covering host state, GPU stroke coordinates, proof content dual node VMs, pause/wake, signals, live config reload, and draw diagnostics.
- **Open questions / next investigation:** decide whether to add headless CLI flags (`--tree`/`--snap`/`--script`) to the Blood host or replace the Python harness with Blood native integration tests.
- **Links:** [Roadmap](roadmap.md), [README](../README.md#build-check-lint-and-test).
