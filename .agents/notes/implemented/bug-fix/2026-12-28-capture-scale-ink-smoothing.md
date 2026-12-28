---
status: implemented
category: bug-fix
topic: Capture-scale-aware ink smoothing
scope:
  - "src/drawing.blood"
  - "src/host.blood"
  - "src/view.blood"
  - "src/perf_tests.blood"
decided: 2026-12-28
supersedes: []
superseded_by: []
---

# Capture-scale-aware ink smoothing

## Problem

Drawing a freehand stroke while zoomed all the way out (`zoom = 0.1`, where one logical screen pixel spans `10.0` world units) and then zooming back in (`zoom = 8.0`) produced visible 90° staircase zigzags. Two causes compounded:

1. Upstream Blood `pkg/ui` (`v0.0.25`) delivers `EV_MOVE` events in integer/compositor screen-pixel coordinates rather than raw hardware mouse deltas (`XI_RawMotion` / `zwp_relative_pointer_v1` / `WM_INPUT` / `CGEvent`).
2. Stage 1 (`filter_step_point` in `src/drawing.blood`) evaluated its sharp-corner bypass in fixed world units (`min_lag = max(width, 2.0)`, `lv >= micro_move_threshold(width)`). At `zoom = 0.1` with default `width = 2.0`, every 1-pixel staircase step (`10.0` world units, `dot = 0`) exceeded both thresholds, bypassed streamline smoothing completely, and caused Stage 2 (`is_sharp_corner`) to emit literal 90° `.Line` segments instead of smooth `.Quad` curves.

## Decision

1. **Persist capture zoom on `Stroke` (`src/drawing.blood`, `src/host.blood`):**
   - Add `pub capture_zoom: f32 = DEFAULT_ZOOM` to `Stroke` (normalized via `normalize_capture_zoom` / `sanitize_zoom`, serialized as `"captureZoom"` in `Stroke.to_json`, preserved in `clone_stroke` for `InkOp` undo/redo).
   - Add `DrawingDocument.begin_at_zoom(world_point, style, capture_zoom)` (`begin` delegates with `DEFAULT_ZOOM`) and pass `vt.zoom` / `state.camera.camera.zoom` from `ActiveDrag.Draw` and `CMD_INK_DRAW` `"begin"`.
2. **Capture-scale-aware Stage-1 smoothing (`src/drawing.blood`, `src/view.blood`):**
   - Add `filter_centerline_at_zoom`, `stroke_centerline_stats_at_zoom`, `stroke_centerline_lod_stats_at_zoom`, and `smoothed_centerline_at_zoom` (existing non-`_at_zoom` entry points delegate with `DEFAULT_ZOOM`, keeping `zoom >= 1.0` bit-for-bit identical).
   - When `capture_zoom < 1.0` (`px_world = 1.0 / capture_zoom`), scale Stage-1 sharp-corner guards to `min_lag = max(width, CORNER_ZOOMED_OUT_LAG_PX * px_world)` (`2.5 * px_world`) and `min_out = max(threshold, CORNER_ZOOMED_OUT_OUT_PX * px_world)` (`2.5 * px_world`), and when the outgoing step is within `QUANT_MIDPOINT_STEP_PX * px_world` (`2.0 * px_world`), low-pass toward `point_mid(cur, next_raw)` instead of `cur`.
   - Keep Stage-2 `is_sharp_corner` and `micro_move_threshold` unchanged so `assert_no_sharp_quads` continues to hold and valid samples are not dropped.
   - Thread `stroke.capture_zoom` through `ActiveStrokeFilter` (including cache invalidation when `capture_zoom` changes), `InkWorldCache.sync_visible`, `active_stroke_diag_geom`, and `sync_lod_layer`'s uncomputed fallback.
3. **Track raw pointer deltas upstream (`docs/planning/roadmap.md`):**
   - Document raw/relative OS mouse deltas as an upstream `pkg/ui` follow-up alongside OS cursor/pointer lock; keep zero custom C FFI in Hippocompass.

## Alternatives considered

- **Relax Stage-2 `is_sharp_corner` to emit `.Quad` on sharp filtered triplets** — strongest case: fewer lines of code in Stage 1. Rejected because sharp quadratic Béziers violate `assert_no_sharp_quads`, produce cusp/miter artifacts, and leave the underlying unsmoothed staircase vertices intact.
- **Scale `micro_move_threshold` by `1 / zoom`** — strongest case: drops closely spaced samples while zoomed out. Rejected because it discards real samples and bakes draw-time zoom artifacts into stored raw world points (already rejected in [active and completed ink LOD parity](2026-12-27-active-completed-ink-lod-parity.md)).
- **Add custom C FFI for raw mouse events (`XI_RawMotion` / `zwp_relative_pointer_v1`)** — strongest case: true sub-pixel hardware deltas immediately. Rejected because Hippocompass maintains zero custom FFI and `pkg/ui` owns platform FFI.

## Consequences

- **Benefit:** Zoomed-out (`zoom = 0.1`) 1-pixel diagonal staircases and quantized circles smooth into `.Quad` curves with sub-world-unit ripple (removing 90° staircase `.Line` teeth when zoomed in), deliberate long-leg corners and hairpins keep exact apexes, `ActiveStrokeFilter` matches `smoothed_centerline_at_zoom` bit-for-bit across all 4 LODs, and O(1) `Style.scale` + `1024×1024` tiling cache behavior is preserved.
- **Cost / trade-off:** Each `Stroke` stores one additional `f32` (`capture_zoom`). True sub-pixel raw mouse registration before quantization remains blocked on upstream `pkg/ui`.
- **Verification:** Regression tests in `src/drawing.blood` and `src/perf_tests.blood` plus `blood check .`, `blood lint .`, and `blood test 'hippocompass.' --engine native`. Related: [world-space ink and draw diagnostics](../architecture/2026-12-25-blood-world-ink-and-draw-diag.md), [ink simplification and world tiling](../architecture/2026-12-26-ink-simplification-and-world-tiling.md), [prefix-stable streaming LOD simplification](2026-12-27-prefix-stable-streaming-lod-simplification.md).
