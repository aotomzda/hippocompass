# Ink pipeline internals

Detailed implementation reference for Hippocompass freehand ink capture, double-precision storage, three-stage smoothing and LOD simplification, per-LOD tile-local caching, O(1) camera-relative rendering, hit-testing, undo/redo, persistence, SVG export, and script/command APIs. For system-level contracts see [Architecture](../specs/architecture.md); for rendering frame order see [Rendering and caching](render-caching.md); for gesture disambiguation see [Input pipeline](input-pipeline.md). Design rationale and trade-offs live in the linked decision notes under `.agents/notes/`.

## Overview & module map

End-to-end flow: raw pointer events enter Layer-1 `PointerGestureRecognizer`, resolve to `PointerAction`s, drive Layer-2 `HostState` `ActiveDrag` mutations on `DrawingDocument` in `f64` world space, pass through a shared three-stage `f64` geometry pipeline (incrementally via `ActiveStrokeFilter` while drawing, once via `InkPrimCache.base_entries` on commit), populate per-LOD tile-local `InkTile` caches, and emit chunked `canvas_static` primitives under camera-relative `Style.scale` transforms.

| Module | Ink responsibility |
| --- | --- |
| `src/drawing.blood` | `DrawingDocument`, `Stroke`, `StrokeStyle`, `StrokeVariability`, `PenWidthMode`, 3-stage `f64` smoothing and LOD pipeline, `ActiveStrokeFilter`, `InkOp`, `hit_test`, `to_svg`, `list_json`, `parse_seed_strokes` / `seed_probe_strokes` |
| `src/view.blood` | `InkPrimCache`, `BaseStrokeCache`, `InkLodLayer`, `InkTile`, `ink_tile_world_size`, `world_ink_transform_at`, `draw_ink_overlay`, `emit_world_ink_tiles`, `emit_world_ink_layer`, `emit_chunked_canvas` |
| `src/host.blood` | Layer-2 `ActiveDrag` (`Draw`/`MoveStroke`/`Erase`), `sync_active_ink_if_unmonitored`, `CMD_INK_*` dispatch, `active_stroke_diag_geom`, `apply_history_op_core` / `reapply_history_op_core` |
| `src/world.blood`, `src/viewport.blood`, `src/camera.blood` | `Vec2d` (`f64`), optional `center_f64: Option<Vec2d>`, `viewport_to_world_d`, `world_to_viewport_d`, `visible_world_bounds_f64`, `zoom` clamped to `[0.001, 1000.0]` |
| `src/spatial.blood` | 9-level power-of-4 `SpatialIndex` backing `DrawingDocument.spatial` for fast hit-test candidate lookup |
| `src/history.blood` | Unified `UndoTree<HistoryBatch>` (`MAX_HISTORY_NODES = 1024`) owning reversible `HistoryOp.Ink` entries |
| `src/workspace_store.blood` | Schema-v1 atomic JSON store (`state/workspace.json`, `PersistedInk`) persisting pen defaults and `f64` stroke points |
| `src/tools.blood`, `src/script_bridge.blood` | Built-in `CMD_INK_*` command declarations and `@app/ink` JS bridge |
| `src/draw_diag.blood` | Zero-work-when-disabled `HIPPOCOMPASS_DRAW_LOG` monitor |

## Coordinate precision & data model (`src/drawing.blood`)

### Dual `f32`/`f64` precision

Camera center (`Camera.center_f64`, `ViewTransform.center_f64`), viewport-to-world conversion (`viewport_to_world_d`), raw stroke samples (`Stroke.points_f64`), Stage-1/2/3 geometry (`SmoothedCenterline`, `CenterlineSegment`, `ActiveStrokeFilter`), tile bounds (`InkTile`), and transform offsets (`world_ink_transform_at`) all operate in `f64`. This keeps strokes sub-pixel accurate across `zoom ∈ [0.001, 1000.0]` even far from the world origin. `Stroke.points` mirrors the rounded `f32` coordinates for compatibility; `stroke_points_d(stroke)` returns `points_f64` when populated and matching length, or promotes `points` to `Vec2d` as a fallback.

### `Stroke`

Each `Stroke` stores raw, never-overwritten world-space input samples and the concrete style captured at stroke start:

| Field | Type | Notes |
| --- | --- | --- |
| `id` | `u64` | Monotonic, never-reused ID starting at `1` (`DrawingDocument.next_id`) |
| `points` | `Vec<Vec2>` | Raw finite world-space samples (`f32` mirror) |
| `points_f64` | `Vec<Vec2d>` | Double-precision raw finite world-space samples |
| `pressures` | `Vec<f32>` | Placeholder schema field (serialized; constant-width rendered) |
| `simulate_pressure` | `bool` | Default `true` (placeholder schema field) |
| `capture_zoom` | `f32` | Sanitized camera zoom recorded at stroke start (`normalize_capture_zoom`); preserved across `clone_stroke`, undo/redo, and persistence |
| `style` | `StrokeStyle` | Concrete style captured at stroke start |

Raw samples are never mutated by smoothing or LOD simplification.

### `StrokeStyle` & `PenWidthMode`

`StrokeStyle` captures `color: ui.Color`, `width: f32` (`DEFAULT_STROKE_WIDTH = 2.0`, `MIN_PEN_WIDTH = 0.5`, `MAX_PEN_WIDTH = 64.0`), `opacity: f32` (`DEFAULT_STROKE_OPACITY = 1.0`), `variability: StrokeVariability` (`Constant` | `Variable`, constant-width rendered), and `streamline: f32` (`DEFAULT_STREAMLINE = 0.5`).

- `StrokeStyle.theme_default(system_dark)` yields `(235, 238, 244, 1.0)` in dark mode and `(28, 32, 38, 1.0)` in light mode.
- `StrokeStyle.effective_color()` multiplies `color.a * clamp(finite_or_f32(opacity, 1.0), 0.0, 1.0)` clamped to `[0.0, 1.0]`.

`DrawingDocument.width_mode` (`PenWidthMode`) controls how `default_width` translates into world-space stroke width when beginning a new stroke:

- **`PenWidthMode.World` (`"world"`, default):** fixed world units clamped to `[0.5, 64.0]`.
- **`PenWidthMode.Screen` (`"screen"`):** `effective_style_at_zoom(system_dark, zoom)` divides `base.width / normalize_capture_zoom(zoom)` in `f64` and casts back to `f32` **without** clamping back to `[MIN_PEN_WIDTH, MAX_PEN_WIDTH]`. New strokes match the configured logical screen width at the zoom where they were drawn, then scale naturally with world zoom afterward.

### `DrawingDocument` state & revisions

`DrawingDocument` holds `next_id`, `default_width`, `default_color: Option<ui.Color>`, `width_mode: PenWidthMode`, `selected_stroke: Option<u64>`, completed `strokes: Vec<Stroke>`, in-progress `active: Option<Stroke>`, `spatial: SpatialIndex`, and three monotonic revisions:

- **`revision`:** bumped on any active or completed change (`begin`, `extend`, `finish`, `cancel`, `translate`, `restyle`, `remove`, `undo`, `redo`, `clear`, `restore_persisted`).
- **`completed_revision`:** bumped on stroke commit or completed mutation.
- **`mutated_revision`:** bumped on in-place or non-append completed edits (`translate`, `restyle`, `remove`, `undo`, `redo`, `clear`, `restore_persisted`) to invalidate prefix-append caches (`base_entries` and `InkLodLayer`).

`restore_persisted` replaces completed strokes and pen defaults, clears `active` and `selected_stroke`, sets `next_id = max_id + 1`, rebuilds `spatial`, and bumps all three revisions.

`stroke_padded_bounds(stroke)` computes the finite raw-point bounding box expanded on every side by `style.width * 0.5 + INK_BOUNDS_EXTRA_MARGIN` (`INK_BOUNDS_EXTRA_MARGIN = 1.25`) and keeps `doc.spatial` synchronized on commit, insert, translate, restyle, remove, undo/redo, clear, and restore.

## Input capture & gesture lifecycle (`src/input.blood`, `src/host.blood`)

Layer-1 `PointerGestureRecognizer` emits resolved `PointerAction`s (`Raw` lane at 0 px slop vs. `Managed` lane with `LONG_PRESS_CLICK_SLOP = 6.0` logical px and up to `MAX_PENDING_SAMPLES = 32` buffered sub-slop points). Layer-2 `HostState` handles ink strictly inside `ActiveDrag`:

- **`ActiveDrag.Draw` (`ink.draw`):**
  1. `begin_active_drag` computes `start_world_d = vt.viewport_to_world_d(start_screen)`, resolves `style = state.drawing.effective_style_at_zoom(state.system_dark, vt.zoom)`, and calls `begin_at_zoom_d(start_world_d, style, vt.zoom)`.
  2. Drains buffered sub-slop samples from `state.pointer.take_pending_samples()` and replays each via `extend_d(vt.viewport_to_world_d(pt))`, then extends to `cur_world_d` if distinct from `start_screen`.
  3. Calls `sync_active_ink_if_unmonitored()` so only the active stroke cache rebuilds during live drawing.
  4. Each `DragMove` converts `current_screen` via `viewport_to_world_d`, calls `extend_d` (ignoring exact `Vec2d` duplicates), and calls `sync_active_ink_if_unmonitored()`.
  5. On `DragEnd`: if `cancelled`, calls `cancel()` (recording cancel diagnostics when enabled); otherwise appends the final `current_screen` sample, commits via `finish_op()`, records `HistoryOp.Ink { op: CommitStroke }` in `HistorySession`, drains history effects, and syncs caches.
- **`ActiveDrag.MoveStroke` (`ink.move`):**
  1. Hit-tests `start_world` with radius `DEFAULT_ERASE_RADIUS / vt.zoom` (`DEFAULT_ERASE_RADIUS = 10.0`), falling back to `drawing.selected_stroke`.
  2. Selects the stroke (clearing node selection) and translates in place via `translate_stroke_raw` in `f64` (updating both `points_f64`, `points`, and `spatial`) without pushing per-move history entries.
  3. On `DragEnd`: records one coalesced `InkOp.TranslateStroke { id, dx: total_dx, dy: total_dy }` (or reverses with `-total_dx, -total_dy` on cancel).
- **`ActiveDrag.Erase` (`ink.erase`):**
  1. Hit-tests along drag start and every `DragMove` with radius `DEFAULT_ERASE_RADIUS / vt.zoom`.
  2. Calls `remove_stroke_op(sid)` for each hit stroke, recording one `InkOp.RemoveStroke` entry per removal and draining history effects immediately.

## Three-stage render-time geometry pipeline (`src/drawing.blood`)

All smoothing and simplification run purely at render time in `f64` without modifying stored raw samples.

### Stage 1 — Capture-scale-aware exponential streamline filter

Implemented by `filter_centerline_at_zoom_d`, `filter_step_point`, and incremental `ActiveStrokeFilter`:

| Constant | Value | Purpose |
| --- | --- | --- |
| `STREAMLINE_ALPHA` | `0.45` | Exponential low-pass blend weight (`prev + (target - prev) * alpha`) |
| `CORNER_DEFLECT_COS` | `0.5` | Cosine deflection threshold (`60°`) for sharp-corner preservation |
| `CORNER_LAG_PX` | `2.5` | Minimum incoming leg length in capture pixels before triggering corner lock |
| `CORNER_OUT_PX` | `2.5` | Minimum outgoing leg length in capture pixels before triggering corner lock |
| `QUANT_MIDPOINT_STEP_PX` | `2.0` | Outgoing step threshold (capture px) for midpoint pre-averaging of quantized staircases |
| `MICRO_MOVE_MIN_PX` / `MICRO_MOVE_BASE_WIDTH_PX` | `0.5` / `4.5` | Width-proportional micro-move base factor |
| `MICRO_MOVE_MAX_CAPTURE_PX` | `0.25` | Capture-pixel upper cap on micro-move drop distance |

1. **Micro-move threshold:**
   `micro_move_threshold_at_zoom(width, capture_zoom) = min(width * (0.5 / 4.5), 0.25 / capture_zoom)`
   Bounding the threshold by `0.25` capture pixels prevents dropping real detail when zoomed in under `World` width mode or with thick `Screen` pens.
2. **Per-sample filter step** (`px_world = 1.0 / normalize_capture_zoom(capture_zoom)`):
   Given filtered `prev`, current raw `cur`, and next raw `next_raw`, let `u = cur - prev` and `v = next_raw - cur`.
   - If `|u| >= 2.5 * px_world && |v| >= max(threshold, 2.5 * px_world) && dot(u, v) < 0.5 * |u| * |v|`, keep exact apex `cur` (sharp corner guard).
   - Otherwise, let `target = (cur + next_raw) * 0.5` when `|v| <= 2.0 * px_world` (smoothing 1–2 px screen-quantized staircases across all capture zooms) or `cur` otherwise, and emit `prev + (target - prev) * 0.45`.
   - Points closer than `threshold` to `prev` (or non-finite / equal to `prev`) are skipped.
3. **Exact endpoints:** the first finite raw sample is always `filtered[0]`, and the final finite raw sample is always exact (appended if `dist(prev, last) >= threshold`; otherwise overwrites the final filtered point and truncates if equal to `filtered[len - 2]`).
4. **Incremental `ActiveStrokeFilter`:** caches `(stroke_id, width, capture_zoom, threshold, scanned_raw, prefix: Vec<Vec2d>, pending_last: Option<Vec2d>)`, resetting if `id`, `width`, or `capture_zoom` changes or if raw length shrinks. Each newly finalized interior sample runs in O(1); to render the live stroke, it temporarily applies the exact tail rule to `prefix` (tracking `restore_kind` `0/1/2/3`), calls `centerline_from_filtered_d(prefix)` directly, and restores `prefix` afterward—guaranteeing bit-exact parity with `stroke_centerline_stats_for_stroke`.

### Stage 2 — Midpoint quadratic Bézier (`centerline_from_filtered_d`)

Converts filtered `Vec2d` points into `SmoothedCenterline { start: Vec2d, segments: Vec<CenterlineSegment> }`, where each segment is `.Line { to: Vec2d }` or `.Quad { control: Vec2d, to: Vec2d }`:

- Fewer than `2` points: returns `.None`.
- Exactly `2` points: single `.Line { to: pts[1] }`.
- `>= 3` points:
  1. `.Line { to: mid(pts[0], pts[1]) }`.
  2. For each interior point `pts[i]`: if `is_sharp_corner(prev, control, next)` (`|u| <= 1e-9 || |v| <= 1e-9 || dot(u, v) < 0.5 * |u| * |v|`), emits `.Line { to: control }` followed by `.Line { to: mid(control, next) }`; otherwise emits `.Quad { control, to: mid(control, next) }`.
  3. Final `.Line { to: pts[last] }`.

### Stage 3 — Prefix-stable C1-smooth LOD simplification (`simplify_centerline_lod_at_zoom`)

Four discrete zoom buckets govern both simplification tolerance and spatial tile size:

| `InkLod` | Zoom range (`InkLod.for_zoom`) | Tag | World tolerance (`InkLod.tolerance`) | Tile world size (`ink_tile_world_size`) |
| --- | --- | --- | --- | --- |
| `Detail` | `>= 1.5` | `"detail"` | `0.0` | `256` |
| `Fine` | `[0.75, 1.5)` (and non-finite) | `"fine"` | `0.18` | `1024` (`INK_TILE_WORLD_SIZE`) |
| `Medium` | `[0.25, 0.75)` | `"med"` | `0.45` | `4096` |
| `Coarse` | `< 0.25` | `"coarse"` | `1.20` | `131072` |

`InkLod.tolerance` is independent of stroke width so tolerance stays bounded in screen space.

- **Bypass:** when `tol <= 0.0`, `base.segments.len() <= 1`, or `tol < 0.15 / capture_zoom`, returns a copy of the unsimplified Stage-2 centerline directly (avoiding unnecessary flattening on strokes captured while zoomed out).
- **Simplify & reconstruct:**
  1. `flatten_centerline(base, tol * 0.15)` iteratively subdivides quadratic segments (`flatten_quad_into`, stopping when sagitta `0.5 * |c - mid(a, b)| <= flat_tol` or recursion `depth >= 6`).
  2. `simplify_centerline_streaming_d(flat, tol * 0.65)` scans left-to-right from `anchor`, committing `end - 1` whenever an interior point's chord distance squared exceeds `(0.65 * tol)^2` **or** the span hits `MAX_STREAM_SIMPLIFY_SPAN = 32` (guaranteeing strictly O(N) worst-case time). Because committed vertices depend only on points to their left, already-drawn segments past the active tail remain bit-for-bit frozen (zero wobble while drawing at `Coarse`).
  3. `smooth_polyline_centerline(simp, tol * 0.65)` reconstructs C1-continuous midpoint quadratic Béziers: sharp corners emit exact `.Line` joins, and smooth corners clamp quad endpoints toward `ctrl` by `r = max_dev / dev` when true perpendicular deviation `dev = 0.25 * |cross(u, v)| / sqrt(|u| * |v|)` exceeds `max_dev = 0.65 * tol` (with `u = m_prev - ctrl`, `v = m_next - ctrl`).

Because active (`sync_active_layer`) and completed (`sync_lod_layer`) strokes both call `simplify_centerline_lod_at_zoom` at the active `InkLod`, active and completed geometry match bit-for-bit on button release across all 4 LODs.

## Caching, spatial tiling & O(1) camera-relative rendering (`src/view.blood`)

### `InkPrimCache` layers

| Cache component | Key / invalidation | Update strategy |
| --- | --- | --- |
| `base_entries: Vec<BaseStrokeCache>` | `base_completed_rev`, `base_mutated_rev`, prefix `stroke_id` match | `sync_base`: smooths each completed stroke once into `(stroke_id, filtered_len, centerline)` and reuses it across all 4 LOD layers and `DrawDiag` |
| `detail` / `fine` / `medium` / `coarse` (`InkLodLayer`) | `completed_rev`, `mutated_rev`, prefix `stroke_ids` match | Lazy per-LOD `sync_lod_layer`: prefix-appends newly committed strokes (bumping `tile.rev` only on touched tiles); clears and rebuilds on mutation or ID mismatch |
| `active_prims` / `active_origin` | `(doc.revision, InkLod)` → monotonic `active_prims_rev` | Rebuilt via `sync_active_layer`; during `ActiveDrag.Draw`, `HostState.sync_active_ink_if_unmonitored` calls `sync_active_only`, skipping `RenderPlanCache`, `GridCache`, `GridPrimCache`, `base_entries`, and completed LOD layers |

### Per-LOD tile-local `InkTile` layout

- **Single-tile ownership:** `append_centerline_to_tiles` assigns each `.Line` or `.Quad` segment to exactly one tile by its midpoint (`ink_tile_coord_f64(m, tile_size) = floor(m / tile_size)` in `f64`), eliminating duplicate segments across tile boundaries.
- **Per-LOD sizing:** `Detail` uses `256` so tile-local `f32` coordinates stay sub-pixel accurate at `zoom = 1000.0`; `Coarse` uses `131072` so extreme zoom-out (`0.001`) does not fragment strokes into hundreds of tiles.
- **Sorted storage & local origin:** `InkLodLayer.tiles` stays sorted by `(ty, tx)` via binary search (`find_or_insert_tile`). Each `InkTile` stores `f64` `origin_x = tx * tile_size`, `origin_y = ty * tile_size`, `f64` padded bounds `(min_x, min_y, max_x, max_y)`, monotonic `rev`, and tile-local `prims: Vec<CanvasPrim>` (coordinates subtracted from `(origin_x, origin_y)` in `f64` before casting to `f32`, rendered with `ui.CAP_ROUND`).
- **Active stroke origin parity:** `sync_active_layer` derives `active_origin` from `ink_tile_coord_f64(render_cl.start.{x,y}, tile_size) * tile_size`, matching completed tile origin quantization.

### Camera-relative transform & chunked emission

- `draw_ink_overlay` returns immediately when `!s.drawing.has_ink()`. Otherwise it culls completed tiles in `f64` via `vt.visible_world_bounds_f64(0.0)` and `InkTile.intersects_bounds_f64`.
- `world_ink_transform_at(vt, origin_x, origin_y)` computes `tx = vw * 0.5 + (origin_x - cx) * zoom` and `ty = vh * 0.5 + (origin_y - cy) * zoom` in `f64`, splitting each axis into non-negative `pad` (`pos_x`, `pos_y`) and negative offset (`neg_x`, `neg_y`) realized with `scale: 2.0, anchor: (1.0, 1.0)` on `shift` and `scale: zoom * 0.5, anchor: (0.0, 0.0)` on `zoom` (both `transition: .Snap`).
- Completed tiles emit under `editor.ink.completed` → `t_${lod_tag}_${tile.tx}_${tile.ty}` → `shift` → `zoom` → `v.begin_memo("m", tile.rev)`; the active stroke emits under `editor.ink.active` → `shift` → `zoom` → `v.begin_memo("world", active_prims_rev)`.
- `emit_chunked_canvas` emits primitives in stacked `canvas_static` boxes of at most `ui.canvas.CTX_STROKES` (256) primitives each so zero segments are dropped.

## Hit-testing, selection, editing & unified undo tree (`src/drawing.blood`, `src/history.blood`)

- **Hit-testing (`DrawingDocument.hit_test`):** queries `doc.spatial.query_rect` for `(world_x ± r, world_y ± r)`, then scans matching strokes in reverse draw order (topmost first), testing exact point-to-segment distance (`point_segment_dist_sq`) against `r + style.width * 0.5` (or point distance for 1-point dots).
- **Selection:** `select_stroke` validates stroke existence; in `HostState`, stroke selection and `Element` selection are mutually exclusive. Selection drives the built-in `inkSelection` input context and renders a 2 px non-interactive accent outline in `editor.selection` (`selected_stroke_bounds`).
- **Editing & reversible `InkOp`s:** mutations (`CommitStroke`, `RemoveStroke`, `TranslateStroke`, `RestyleStroke`, `ClearStrokes`) are stored as `HistoryOp.Ink` inside the unified `UndoTree<HistoryBatch>` (`MAX_HISTORY_NODES = 1024`):
  - `apply_ink_op_forward` / `apply_ink_op_backward` perform symmetric redo/undo along existing branches.
  - `reapply_ink_op` functionally reapplies an operation during `drop`, `cherryPick`, or `rebase`, recomputing live before-state inverses and returning `.None` if a dependent stroke no longer exists.

## Persistence & SVG export (`src/workspace_store.blood`, `src/drawing.blood`)

- **Schema-v1 `state/workspace.json` (`PersistedInk`):** stores `defaultWidth`, `defaultColor`, `widthMode`, and `strokes` (each recording `id`, `captureZoom`, `simulatePressure`, `style`, `f64` `[x, y]` `points`, and `pressures`). Flushed atomically on pointer up, tick, `workspace.save`, and clean exit, and restored via `DrawingDocument.restore_persisted`. Preserves the Day-0 blank invariant (no file is created while empty and unmodified); bypassed when `HIPPOCOMPASS_SEED_STROKES` is active.
- **Standalone SVG export (`DrawingDocument.to_svg(padding)`):** zero-dependency exporter (`padding` defaults to `16.0` when invalid/negative; empty documents emit `viewBox="0 0 100 100"`). Emits `<circle>` for 1-point dots and `<path d="M ... L ... Q ...">` from `stroke_centerline_stats_for_stroke` in `f64` with `stroke-linecap="round" stroke-linejoin="round"`.

## Built-in commands, `@app/ink` script API & diagnostics

### Built-in commands (`src/tools.blood`, `src/host.blood`)

| Command ID | Shape | Behavior |
| --- | --- | --- |
| `ink.draw` | `Gesture` | Freehand draw (`begin` / `update` / `end` / `cancel`; also callable programmatically with world coordinates) |
| `ink.select` | `Instant` | Hit-test and select topmost stroke at cursor/world point (clears node selection) |
| `ink.move` | `Gesture` | Live drag-translate hit or selected stroke, committing one coalesced `TranslateStroke` op |
| `ink.erase` | `Gesture` | Hit-test and remove strokes along drag path (one `RemoveStroke` op per stroke) |
| `ink.delete` | `Instant` | Delete currently selected stroke (records `RemoveStroke`) |
| `ink.restyle` | `Instant` | Update selected stroke `width`/`color` from JSON args (records `RestyleStroke`) |
| `ink.undo` | `Instant` | Delegates to unified `history.undo` |
| `ink.redo` | `Instant` | Delegates to unified `history.redo` (optional `branchIndex`) |
| `ink.clear` | `Instant` | Clear all completed and active strokes (records `ClearStrokes` if non-empty) |
| `ink.toggleWidthMode` | `Instant` | Toggle `PenWidthMode` (`World` ↔ `Screen`) or set explicit `{"mode":"world"|"screen"}` |

### `@app/ink` script API (`src/script_bridge.blood`)

Granted only to Content, Extension, and `scene.nodes` VMs (denied in per-Element Node VMs):

- **Style & inspection:** `getStyle()`, `setStyle({ width?, color?, widthMode?, screenRelative? })`, `count()`, `list()`, `exportSvg(padding?)`, `hitTest(worldX, worldY, radius?)`.
- **Selection & mutation:** `selected()`, `select(id | null)`, `translateStroke(id, dx, dy)`, `restyleStroke(id, { width?, color? })`, `removeStroke(id)`, `clear()`.
- **History delegation:** `undo()`, `redo()`, `canUndo()`, `canRedo()`.

### Diagnostics & benchmarks

- **`HIPPOCOMPASS_DRAW_LOG`** (`src/draw_diag.blood`): opt-in observational monitor with zero clock reads, allocations, or I/O when disabled. Reports per-stroke commit/cancel summaries and ~1 s rolling timings/cache hit-miss counts.
- **`HIPPOCOMPASS_PERF_PROBE`** (`src/perf_tests.blood`): opt-in headless CPU scaling benchmark (`PERF_PROBE`, `LOD_SWEEP`, `TILED_4X4`).
- **`HIPPOCOMPASS_INK_CIRCLE_SWEEP`** (`src/ink_zoom_sweep_tests.blood`): opt-in scroll-wheel zoom-sweep circle roundness and performance suite (`1` | `all` | `<scenario>`) across both `PenWidthMode`s, accumulated canvases, and all 117 discrete `dy = ±24.0` wheel levels (`0.001..1000.0`).
- **`HIPPOCOMPASS_SEED_STROKES`** (`parse_seed_strokes` / `seed_probe_strokes`): seeds deterministic 64-pt sinusoidal strokes (`<N>`, `<N>:dense`, `<N>:tiled`, capped at `MAX_SEED_STROKES = 10_000`) at startup while bypassing both `state/workspace-view.json` and `state/workspace.json`.

See [Development, diagnostics, and profiling](../guides/development.md) for usage commands.

## Related decision notes

- [Ink simplification and world tiling](../../.agents/notes/implemented/architecture/2026-12-26-ink-simplification-and-world-tiling.md)
- [Ink stroke editing and history](../../.agents/notes/implemented/architecture/2026-12-26-ink-stroke-editing-and-history.md)
- [Blood world ink and draw diagnostics](../../.agents/notes/implemented/architecture/2026-12-25-blood-world-ink-and-draw-diag.md)
- [Active-ink fast path](../../.agents/notes/implemented/architecture/2026-12-27-active-ink-fast-path.md)
- [Active/completed ink LOD parity](../../.agents/notes/implemented/bug-fix/2026-12-27-active-completed-ink-lod-parity.md)
- [Prefix-stable streaming LOD simplification](../../.agents/notes/implemented/bug-fix/2026-12-27-prefix-stable-streaming-lod-simplification.md)
- [Capture-scale-aware ink smoothing](../../.agents/notes/implemented/bug-fix/2026-12-28-capture-scale-ink-smoothing.md)
- [Ink pipeline simplification](../../.agents/notes/implemented/architecture/2026-12-28-ink-pipeline-simplification.md)
- [Unlimited zoom Stage 1 and togglable pen width mode](../../.agents/notes/implemented/architecture/2026-12-28-unlimited-zoom-stage1-and-pen-width-mode.md)
- [Living persistent workspace and off-screen VM hibernation](../../.agents/notes/implemented/architecture/2026-12-28-living-workspace-persistence-and-hibernation.md)
- [Native SVG rendering, GPU vector paths, ink export, and headless SVG test suite](../../.agents/notes/implemented/architecture/2026-12-28-native-svg-rendering-and-export.md)
- [Opt-in thorough scroll-wheel zoom-sweep circle ink test](../../.agents/notes/implemented/testing/2026-12-29-zoom-sweep-circle-ink-test.md)
