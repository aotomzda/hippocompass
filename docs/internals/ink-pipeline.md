# Ink pipeline internals

Implementation details of session-only freehand ink storage, smoothing, prefix-stable streaming LOD simplification, world-space tiling, and undo/redo (`src/drawing.blood`, `src/view.blood`). For contracts see [Architecture](../specs/architecture.md).

## Raw document & undo/redo (`src/drawing.blood`)

- `DrawingDocument` stores ordered completed `strokes: Vec<Stroke>` plus `active: Option<Stroke>`, `selected_stroke: Option<u64>`, default pen style (`default_width`, `default_color`), and three monotonic revisions:
  - `revision`: bumped on any active or completed change.
  - `completed_revision`: bumped on stroke commit or completed mutation.
  - `mutated_revision`: bumped on in-place completed edits (`translate`, `restyle`, `remove`, `undo`, `redo`, `clear`) to invalidate prefix-only append caches.
- Each `Stroke` stores raw finite world-space `points: Vec<Vec2>` and double-precision `points_f64: Vec<Vec2d>` (preserving sub-pixel fidelity across `0.001..=1000.0` zoom even far from world origin; serialized in `f64` inside `state/workspace.json`), `pressures`, `simulate_pressure`, `capture_zoom` (sanitized camera zoom recorded at stroke start, preserved across `clone_stroke`/undo/redo), monotonic never-reused `id`, and captured `StrokeStyle` (`color`, `width`, `opacity`). `DrawingDocument.width_mode` toggles `PenWidthMode` (`World` fixed world units [default] vs. `Screen` capture-time `width / capture_zoom` without clamping back to `[MIN_PEN_WIDTH, MAX_PEN_WIDTH]`). Raw samples are never overwritten by smoothing or LOD simplification.
- Undo/redo is owned by the unified `UndoTree` (`src/history.blood`, bounded at `MAX_HISTORY_NODES = 1024`) via reversible `InkOp` variants (`CommitStroke`, `RemoveStroke`, `TranslateStroke`, `RestyleStroke`, `ClearStrokes`). Live move drags call `translate_stroke_raw` and record one coalesced `TranslateStroke` entry on `commit_translate_history`.

## Three-stage render-time geometry pipeline

1. **Stage 1 — Exponential streamline filter (`filter_centerline_at_zoom` / `ActiveStrokeFilter`):**
   - World-space low-pass filter with fixed `STREAMLINE_ALPHA = 0.45`, exact first and last finite raw anchors, and capture-pixel-normalized micro-move drop (`micro_move_threshold_at_zoom(width, capture_zoom) = min(width * (0.5 / 4.5), 0.25 / capture_zoom)`), preventing sample loss when zoomed in under `World` width mode or thick `Screen` pens.
   - Across all capture zooms (`px_world = 1.0 / capture_zoom`), sharp-corner guards scale with capture pixel size (`CORNER_LAG_PX = 2.5`, `CORNER_OUT_PX = 2.5`) so 1–2 px screen-quantized staircases do not bypass smoothing, and outgoing steps within `QUANT_MIDPOINT_STEP_PX * px_world` (`2.0 * px_world`) filter toward `point_mid(cur, next_raw)` instead of `cur`.
   - `ActiveStrokeFilter` maintains finalized `prefix: Vec<Vec2>` and `pending_last: Option<Vec2>` in O(1) per sample (invalidating if `capture_zoom` changes), temporarily applies/restores the tail point, and calls `centerline_from_filtered` directly so active and completed Stage-2 geometry match bit-for-bit by construction.
2. **Stage 2 — Midpoint quadratic Bézier (`centerline_from_filtered`):**
   - Emits `.Line` to the first midpoint, `.Quad` with interior filtered points as controls between adjacent midpoints (or `.Line` through the apex on sharp corners), and `.Line` to the exact final endpoint.
3. **Stage 3 — Prefix-stable C1-smooth LOD simplification (`simplify_centerline_lod_at_zoom`):**
   - Four zoom buckets (`InkLod.for_zoom(zoom)`) with screen-space-bounded world tolerances independent of stroke width (`InkLod.tolerance`): `Detail` (`>= 1.5`, tol `0.0`), `Fine` (`>= 0.75`, tol `0.18`), `Medium` (`>= 0.25`, tol `0.45`), `Coarse` (`< 0.25`, tol `1.20`).
   - When `tol <= 0.0`, `base.segments.len() <= 1`, or `tol < 0.15 / capture_zoom`, returns the unsimplified analytical Stage-2 centerline directly (avoiding flattening blowup for strokes captured while zoomed out).
   - Otherwise, flattens quads (`flatten_centerline`, tolerance `0.15 * tol`), runs deterministic left-to-right `simplify_centerline_streaming` (tolerance `0.65 * tol`, capped at `MAX_STREAM_SIMPLIFY_SPAN = 32` for strictly O(N) worst-case runtime), and reconstructs C1-continuous midpoint quadratic Béziers with `smooth_polyline_centerline` (bounding true perpendicular deviation `0.25 * |cross(u, v)| / sqrt(|u| * |v|)` to `0.65 * tol` while preserving sharp-corner apices as exact `.Line` joins).
   - Because each committed vertex depends only on points to its left, already-drawn segments past the active tail stay bit-for-bit frozen while drawing (zero wobble at `Coarse` / `zoom = 0.1`), and active and completed strokes match bit-for-bit on button release across all 4 LODs.

## Spatial tiling & lazy LOD caches (`src/view.blood`)

- `InkPrimCache.base_entries` (`Vec<BaseStrokeCache>`) caches per-completed-stroke `filtered_len` and unsimplified Stage-1/Stage-2 centerlines via `sync_base(doc)`, smoothing each completed stroke at most once and reusing it across all LOD layers and `DrawDiag` builds.
- `InkPrimCache` holds four lazy `InkLodLayer`s (`detail`, `fine`, `medium`, `coarse`) partitioned into per-LOD world-space `InkTile`s (`ink_tile_world_size`: `256` for `Detail`, `1024` for `Fine`, `4096` for `Medium`, `131072` for `Coarse`, using `f64` floor division) sorted by `(ty, tx)` so extreme zoom-out (`0.001`) does not fragment strokes into hundreds of tiles and deep zoom-in (`1000.0`) far from origin keeps tile-local `f32` geometry sub-pixel accurate. Each tile stores tile-local `CanvasPrim` coordinates relative to `(origin_x, origin_y)` subtracted in `f64` and renders with its own camera-relative `world_ink_transform_at(vt, tile.origin_x, tile.origin_y)`; active strokes use the matching tile origin `active_origin` for bit-for-bit release parity. Each primitive is assigned to one tile by its midpoint (zero duplicate segments across tiles); committing a stroke appends only to touched tiles and bumps only their `rev`.
- Active strokes update via `InkPrimCache.sync_active_only` (sharing `sync_active_layer` with `sync_with_diag`) during `ActiveDrag.Draw`, tracking `active_built_lod` and monotonic `active_prims_rev` so mid-stroke zoom LOD transitions invalidate cleanly.
