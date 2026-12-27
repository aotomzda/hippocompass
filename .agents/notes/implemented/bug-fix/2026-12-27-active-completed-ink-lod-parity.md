---
status: implemented
category: bug-fix
topic: Active and completed ink LOD parity
scope:
  - "src/view.blood"
  - "src/perf_tests.blood"
decided: 2026-12-27
supersedes: []
superseded_by: []
---

# Active and completed ink LOD parity

## Problem

`InkPrimCache.sync_with_diag` (`src/view.blood`) emitted `doc.active` from `ActiveStrokeFilter` unsimplified (`Detail`), while `sync_lod_layer` rendered committed strokes through `simplify_centerline_lod(..., lod)` for the active zoom LOD (`Fine`, `Medium`, or `Coarse`; see [completed-ink simplification and world tiling](../architecture/2026-12-26-ink-simplification-and-world-tiling.md)). Releasing the mouse button at zoom `< 1.5` (most visibly at `Coarse` / `zoom < 0.25`) caused the rendered stroke to visibly change shape.

## Decision

1. **Active stroke LOD parity (`src/view.blood`):**
   - `InkPrimCache` tracks `active_built_lod: Option<InkLod>` and monotonic `active_prims_rev: u64`.
   - `InkPrimCache.sync_with_diag` rebuilds `active_prims` whenever `doc.revision` or `lod` changes and applies `simplify_centerline_lod(cl, active_stroke.style.width, lod)` for non-`Detail` LODs before emitting primitives.
   - `draw_ink_overlay` passes `s.ink_prim_cache.active_prims_rev` to `emit_world_ink_layer` so mid-stroke zoom LOD transitions invalidate the retained memo cleanly.
2. **All-LOD parity test (`src/perf_tests.blood`):**
   - The bit-for-bit active-vs-completed primitive parity test covers all four zoom LODs (`Detail` at `8.0`, `Fine` at `1.0`, `Medium` at `0.5`, `Coarse` at `0.1`).

## Alternatives considered

- **Render completed strokes unsimplified (`Detail`)** — strongest case: no simplification work on active strokes. Rejected because it defeats the completed-ink LOD performance budget in [completed-ink simplification and world tiling](../architecture/2026-12-26-ink-simplification-and-world-tiling.md).
- **Scale Stage-1 `micro_move_threshold` by `1 / zoom`** — strongest case: fewer points collected when drawing zoomed out. Rejected because it bakes draw-time zoom artifacts into world-space stroke geometry when zooming back in and does not eliminate the `Quad`→polyline switch on commit.

## Consequences

- **Benefit:** Active and completed stroke primitives match bit-for-bit at every zoom LOD (`Detail`, `Fine`, `Medium`, `Coarse`), eliminating the visible line change on release while keeping `DrawingDocument` raw samples untouched.
- **Cost / trade-off:** `InkPrimCache.sync_with_diag` runs `simplify_centerline_lod` on the single in-progress stroke per `extend` at non-`Detail` LODs.
- **Verification:** `blood check .`, `blood lint .` (0 findings in `src/*.blood`), and `blood test 'hippocompass.' --engine native` (60/60) pass. Related: [pointer gesture recognition layer boundary](../architecture/2026-12-27-pointer-gesture-layer-boundary.md).
