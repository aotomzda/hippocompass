---
status: implemented
category: architecture
topic: Low-latency active-ink host sync and view memoization fast path
scope:
  - "src/host.blood"
  - "src/view.blood"
  - "src/perf_tests.blood"
decided: 2026-12-27
supersedes: []
superseded_by: []
---

# Low-latency active-ink host sync and view memoization fast path

## Problem

On every `PointerMove` during an active freehand stroke (`ActiveDrag.Draw`), `HostState.sync_if_unmonitored` ran full `sync_caches()` (syncing `render_plan_cache`, `grid_cache`, `grid_prim_cache`, `ink_cache`, and completed LOD layers even though only `doc.active` changed), and `draw_grid_node` (`src/view.blood`) re-emitted all `editor.grid` canvas primitives every frame without `View.begin_memo`.

## Decision

1. **Active-only ink sync fast path (`src/view.blood`, `src/host.blood`):**
   - `InkPrimCache.sync_active_only(mut cache, doc, zoom)` updates only `active_prims` (applying `ActiveStrokeFilter` + active-zoom `simplify_centerline_lod`, bumping `active_prims_rev`) without touching completed LOD layers or `InkWorldCache`.
   - `HostState.sync_active_ink_if_unmonitored` calls `sync_active_only` during `begin_active_drag(.Draw)` and `update_active_drag(.Draw)` when `draw_diag` is disabled (`draw_diag` enabled paths continue using `sync_caches_timed` unchanged).
2. **Memoized `editor.grid` emission (`src/view.blood`):**
   - `GridPrimCache` tracks monotonic `pub rev: u64 = 0u64`, bumped only on cache misses when grid primitives rebuild.
   - `draw_grid_node` wraps `emit_chunked_canvas` in `v.begin_memo("grid", s.grid_prim_cache.rev)`, skipping grid canvas re-emission during active strokes while camera, viewport, and theme are unchanged.
3. **Regression test (`src/perf_tests.blood`):**
   - Verifies active-stroke `PointerMove` updates `active_prims` without incrementing `grid_prim_cache` or completed-ink hit/miss counters, and that `GridPrimCache.rev` bumps only when the grid rebuilds.

## Alternatives considered

- **Direct GPU front-buffer overlay bypassing `pkg/ui`** — strongest case: lowest theoretical draw-to-photon latency. Rejected because `pkg/ui` `v0.0.24` does not expose a direct front-buffer overlay surface API.
- **Throttle or coalesce `PointerMove` on a fixed timer** — strongest case: fewer `host_draw` passes per second. Rejected because throttling adds latency and degrades fast curved strokes.

## Consequences

- **Benefit:** Active-stroke `PointerMove` performs strictly O(active stroke) host sync (zero scene/grid/completed-ink sync) and skips grid canvas re-emission in `host_draw` via `View.begin_memo`, with unchanged visual output and `draw_diag` metrics.
- **Cost / trade-off:** Downstream `pkg/ui` GPU paint and compositor presentation latency remain governed by `pkg/ui` (tracked in `docs/problems.md`).
- **Verification:** `blood check .`, `blood lint .` (0 findings in `src/*.blood`), and `blood test 'hippocompass.' --engine native` (62/62) pass. Related: [automatic on-the-fly raw and managed pointer lanes](2026-12-27-low-latency-raw-pointer-lane.md).
