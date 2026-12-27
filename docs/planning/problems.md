# Open problems

Current known problems for the native Blood host on the `blood` branch. Entries are current observations only — not decisions, deferred ideas, or history. Every listed entry is open (there is no status field). When a problem is fixed or no longer holds, remove its entry and record the change in [Changelog](../history/changelog.md) (plus a `.agents/notes/` decision note when non-trivial); no resolved or archive section is kept here.

Each entry records fixed bullets: **Area**, **Impact**, **Symptoms and evidence**, **Current mitigation**, **Open questions / next investigation**, and **Links**. Evidence is dated and updated when facts change; rationale and alternatives live in the linked notes.

## Real-window Blood GPU paint and frame cost are unmeasured on a display

- **Area:** Blood host rendering (`src/view.blood`, `src/host.blood`), `pkg/ui` GPU paint path, and opt-in `HIPPOCOMPASS_DRAW_LOG` monitor (`src/draw_diag.blood`).
- **Impact:** headless tests verify cache hit rates, GPU stroke coordinates, and memoized surface render counts, but actual desktop compositor/GPU frame times under sustained freehand drawing and proof animations are unmeasured on a live display.
- **Symptoms and evidence:** O(1) world-space ink transform (`Style.scale` + `View.begin_memo`) eliminates pan/zoom/resize CPU primitive rebuilds, and `HIPPOCOMPASS_DRAW_LOG` measures host-side smoothing/prim/ink timings, but neither measures downstream `pkg/ui` GPU paint or display presentation latency.
- **Current mitigation:** world-space `InkPrimCache`, incremental `ActiveStrokeFilter`, prefix-stable streaming LOD simplification, `GridPrimCache` with `View.begin_memo`, `RenderPlanCache`, memoized dirty-only Element surface rendering, and opt-in `HIPPOCOMPASS_DRAW_LOG`.
- **Open questions / next investigation:** run `HIPPOCOMPASS_DRAW_LOG=stderr blood run --release -- --tool scripts/proof` on a live desktop display to capture real-window draw timings and compare against perceived responsiveness.
- **Links:** [Blood host performance](../../.agents/notes/implemented/architecture/2026-12-25-blood-host-performance.md), [world-space ink and draw diagnostics](../../.agents/notes/implemented/architecture/2026-12-25-blood-world-ink-and-draw-diag.md), [Development diagnostics](../guides/development.md#drawing-performance-diagnostics-opt-in).
