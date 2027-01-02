# Ink pipeline internals

Detailed implementation reference for Hippocompass freehand ink capture, double-precision storage, adaptive three-stage smoothing and scale-relative simplification, intrinsic scale-octave caching, super-zoom `f64` clipping, O(1) camera-relative rendering, `f64` hit-testing, undo/redo, persistence, SVG export, and script/command APIs. For system-level contracts see [Architecture](../specs/architecture.md); for rendering frame order see [Rendering and caching](render-caching.md); for gesture disambiguation see [Input pipeline](input-pipeline.md). Design rationale and trade-offs live in the linked decision notes under `.agents/notes/`.

## Overview & module map

End-to-end flow: raw pointer events enter Layer-1 `PointerGestureRecognizer`, resolve to `PointerAction`s, drive Layer-2 `HostState` `ActiveDrag` mutations on `DrawingDocument` in `f64` world space, pass through a shared `f64` geometry pipeline (O(1) incrementally via `ActiveStrokeFilter` at native octave `Full` LOD while drawing, once via `InkPrimCache.base_entries` on commit), populate intrinsic scale-octave hash-keyed `[0, 256]` `ScaleTile` maps (with lazy `Mid`/`Low` tiers, O(1) `< 1.5 px` sub-pixel culling, and a viewport-clipped `f64` super-zoom fast path for `rel_zoom > 16.0`), and emit chunked `canvas_static` primitives under camera-relative `Style.scale` transforms.

| Module | Ink responsibility |
| --- | --- |
| `src/drawing.blood` | `DrawingDocument`, `Stroke`, `StrokeStyle`, `StrokeVariability`, `PenWidthMode`, adaptive Stage-1/2/3 `f64` pipeline, `InkRelLod`, `ink_scale_octave`/`ink_octave_scale`/`ink_octave_tile_world_size`, `ActiveStrokeFilter`, `InkOp`, `hit_test_d` / `hit_test`, `to_svg`, `list_json`, `parse_seed_strokes` / `seed_probe_strokes` |
| `src/view.blood` | `InkPrimCache`, `BaseStrokeCache`, `ScaleOctave`, `OctaveLodTier`, `ScaleTile`, `superzoom_clip_line`/`superzoom_clip_quad`/`sync_superzoom`, `world_ink_transform_scaled`, `draw_ink_overlay`, `emit_world_ink_octaves`, `emit_octave_tier`, `emit_world_ink_layer`, `emit_chunked_canvas` |
| `src/host.blood` | Layer-2 `ActiveDrag` (`Draw`/`MoveStroke`/`Erase`), `sync_active_ink_if_unmonitored`, `CMD_INK_*` dispatch (wired through `viewport_to_world_d` + `hit_test_d`), `active_stroke_diag_geom`, `apply_history_op_core` / `reapply_history_op_core` |
| `src/space.blood`, `src/world.blood`, `src/viewport.blood`, `src/camera.blood` | `SpaceTree` / `SpaceFrame` (`2^20` telescoping tiers removing the `[1e-6, 1e6]` ceiling, `FrameImpostor` proxies, `MAX_SPACE_LRU_CACHES = 16`), `WorldPortal` / `PortalHop` / `WorldRecord`, `Vec2d` / `Rectd` (`f64`), `zoom_by_log_delta_unclamped_preview`, `ViewState` optional `world_id`/`frame_id`/`depth_exp` |
| `src/spatial.blood` | Unbounded dynamic `f64` power-of-4 `SpatialIndex` (`Map<i32, SpatialLevel>`, levels `-20..=20`, `upsert_d`/`query_point_d`/`query_rect_d`) backing `DrawingDocument.spatial` |
| `src/history.blood` | Unified `UndoTree<HistoryBatch>` (`MAX_HISTORY_NODES = 1024`) owning reversible `HistoryOp.Ink` entries |
| `src/workspace_store.blood` | Schema-v1 atomic JSON store (`state/workspace.json`, `PersistedInk`) persisting pen defaults and `f64` stroke points |
| `src/tools.blood`, `src/script_bridge.blood` | Built-in `CMD_INK_*` command declarations and `@app/ink` JS bridge |
| `src/draw_diag.blood` | Zero-work-when-disabled `HIPPOCOMPASS_DRAW_LOG` monitor |

## Coordinate precision & data model (`src/drawing.blood`)

### Dual `f32`/`f64` precision

Camera center (`Camera.center_f64`, `ViewTransform.center_f64`), zoom (`Camera.log_zoom_f64`, `ViewTransform.zoom_f64`, `zoom_d()`), viewport-to-world conversion (`viewport_to_world_d`), raw stroke samples (`Stroke.points_f64`), Stage-1/2/3 geometry (`SmoothedCenterline`, `CenterlineSegment`, `ActiveStrokeFilter`), spatial bounds (`Rectd`, `ScaleTile`, `stroke_padded_bounds_d`), and transform offsets (`world_ink_transform_scaled`) all operate in `f64`. This keeps strokes sub-pixel accurate across `zoom ∈ [1e-6, 1e6]` even far from the world origin. `Stroke.points` mirrors the rounded `f32` coordinates for compatibility; `stroke_points_d(stroke)` returns `points_f64` when populated and matching length, or promotes `points` to `Vec2d` as a fallback.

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

`DrawingDocument` holds `next_id`, `default_width`, `default_color: Option<ui.Color>`, `width_mode: PenWidthMode`, `selected_stroke: Option<u64>`, completed `strokes: Vec<Stroke>`, `id_to_index: Map<u64, u64>` (O(1) `find_index`), cached total bounds (`total_bounds_d`), `last_mutated_stroke_id: Option<u64>` (surgical single-stroke invalidation), in-progress `active: Option<Stroke>`, `spatial: SpatialIndex`, and three monotonic revisions:

- **`revision`:** bumped on any active or completed change (`begin`, `extend`, `finish`, `cancel`, `translate`, `restyle`, `remove`, `undo`, `redo`, `clear`, `restore_persisted`).
- **`completed_revision`:** bumped on stroke commit or completed mutation.
- **`mutated_revision`:** bumped on in-place or non-append completed edits (`translate`, `restyle`, `remove`, `undo`, `redo`, `clear`, `restore_persisted`) to invalidate prefix-append caches (`base_entries` and `ScaleOctave`/`OctaveLodTier`).

`restore_persisted` replaces completed strokes and pen defaults, clears `active` and `selected_stroke`, sets `next_id = max_id + 1`, rebuilds `spatial`, and bumps all three revisions.

`stroke_padded_bounds_d(stroke)` computes the finite `f64` raw-point bounding box expanded on every side by `style.width * 0.5 + INK_BOUNDS_EXTRA_MARGIN / normalize_capture_zoom(capture_zoom)` (`INK_BOUNDS_EXTRA_MARGIN = 1.25`) so deep-zoom strokes stay tightly bounded without defeating O(1) sub-pixel culling. `sync_stroke_spatial` stores `Rectd` bounds in `doc.spatial` on commit, insert, translate, restyle, remove, undo/redo, clear, and restore; `stroke_padded_bounds` is a thin `Rect` wrapper.

## Input capture & gesture lifecycle (`src/input.blood`, `src/host.blood`)

Layer-1 `PointerGestureRecognizer` emits resolved `PointerAction`s (`Raw` lane at 0 px slop vs. `Managed` lane with `LONG_PRESS_CLICK_SLOP = 6.0` logical px and up to `MAX_PENDING_SAMPLES = 32` buffered sub-slop points). Layer-2 `HostState` handles ink strictly inside `ActiveDrag`:

- **`ActiveDrag.Draw` (`ink.draw`):**
  1. `begin_active_drag` computes `start_world_d = vt.viewport_to_world_d(start_screen)`, resolves `style = state.drawing.effective_style_at_zoom(state.system_dark, vt.zoom)`, and calls `begin_at_zoom_d(start_world_d, style, vt.zoom)`.
  2. Drains buffered sub-slop samples from `state.pointer.take_pending_samples()` and replays each via `extend_d(vt.viewport_to_world_d(pt))`, then extends to `cur_world_d` if distinct from `start_screen`.
  3. Calls `sync_active_ink_if_unmonitored()` so only the active stroke cache rebuilds during live drawing.
  4. Each `DragMove` converts `current_screen` via `viewport_to_world_d`, calls `extend_d` (ignoring exact `Vec2d` duplicates), and calls `sync_active_ink_if_unmonitored()`.
  5. On `DragEnd`: if `cancelled`, calls `cancel()` (recording cancel diagnostics when enabled); otherwise appends the final `current_screen` sample, commits via `finish_op()`, records `HistoryOp.Ink { op: CommitStroke }` in `HistorySession`, drains history effects, and syncs caches.
- **`ActiveDrag.MoveStroke` (`ink.move`):**
  1. Hit-tests `start_world_d` via `hit_test_d` with radius `DEFAULT_ERASE_RADIUS / vt.zoom_d()` (`DEFAULT_ERASE_RADIUS = 10.0`), falling back to `drawing.selected_stroke`.
  2. Selects the stroke (clearing node selection), calls `InkPrimCache.begin_move_stroke` to move it into the transient `moving_stroke_*` / `moving_prims` layer (rebuilding only its single scale octave), translates in place via `translate_stroke_raw` in `f64`, and updates `moving_offset` in O(1) via `update_move_stroke` without re-smoothing other strokes or pushing per-move history entries.
  3. On `DragEnd`: restores `-total_dx, -total_dy` on cancel, calls `InkPrimCache.end_move_stroke(state.drawing)` to commit only the moved stroke and its single scale octave, and records one coalesced `InkOp.TranslateStroke { id, dx: total_dx, dy: total_dy }` when not cancelled.
- **`ActiveDrag.Erase` (`ink.erase`):**
  1. Hit-tests along drag start and every `DragMove` via `viewport_to_world_d` and `hit_test_d` with radius `DEFAULT_ERASE_RADIUS / vt.zoom_d()`.
  2. Calls `remove_stroke_op(sid)` for each hit stroke, recording one `InkOp.RemoveStroke` entry per removal and draining history effects immediately.

## Three-stage render-time geometry pipeline (`src/drawing.blood`)

All smoothing and simplification run purely at render time in `f64` without modifying stored raw samples.

### Stage 1 — Capture-scale-aware exponential streamline filter

Implemented by `filter_centerline_at_zoom_d`, `filter_step_point`, and incremental `ActiveStrokeFilter`:

| Constant | Value | Purpose |
| --- | --- | --- |
| `STREAMLINE_ALPHA` | `0.45` | Base exponential low-pass blend weight for quantized `<= 2 px` steps |
| `STREAMLINE_ALPHA_FAST` | `0.95` | Upper blend weight reached at `>= 10` capture px steps (adaptive ramp) |
| `STREAMLINE_RAMP_MIN_PX` / `STREAMLINE_RAMP_MAX_PX` | `2.0` / `10.0` | Capture-pixel step-length ramp bounds for adaptive alpha |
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
   - Otherwise, let `target = (cur + next_raw) * 0.5` when `|v| <= 2.0 * px_world` (smoothing 1–2 px screen-quantized staircases across all capture zooms) or `cur` otherwise, linearly ramp `alpha` from `0.45` (`|u| / px_world <= 2.0`) to `0.95` (`>= 10.0`), and emit `prev + (target - prev) * alpha`.
   - Points closer than `threshold` to `prev` (or non-finite / equal to `prev`) are skipped.
3. **Exact endpoints:** the first finite raw sample is always `filtered[0]`, and the final finite raw sample is always exact (appended if `dist(prev, last) >= threshold`; otherwise overwrites the final filtered point and truncates if equal to `filtered[len - 2]`).
4. **Incremental `ActiveStrokeFilter`:** caches `(stroke_id, width, capture_zoom, threshold, scanned_raw, prefix: Vec<Vec2d>, pending_last: Option<Vec2d>)`, resetting if `id`, `width`, or `capture_zoom` changes or if raw length shrinks. `advance_prefix` processes each newly finalized interior sample in O(1); `apply_tail` / `restore_tail` temporarily apply and undo the exact tail rule (`restore_kind` `0/1/2/3`) around `prefix_view()`. `InkPrimCache.sync_active_layer` freezes committed interior primitives up to `safe_end = plen - 2` (`active_committed_filtered`, `active_committed_prims`) and emits only the trailing segments per move—guaranteeing bit-exact parity with `stroke_centerline_stats_for_stroke`.

### Stage 2 — Midpoint quadratic Bézier (`centerline_from_filtered_d`)

Converts filtered `Vec2d` points into `SmoothedCenterline { start: Vec2d, segments: Vec<CenterlineSegment> }`, where each segment is `.Line { to: Vec2d }` or `.Quad { control: Vec2d, to: Vec2d }`:

- Fewer than `2` points: returns `.None`.
- Exactly `2` points: single `.Line { to: pts[1] }`.
- `>= 3` points:
  1. `.Line { to: mid(pts[0], pts[1]) }`.
  2. For each interior point `pts[i]`: if `is_sharp_corner(prev, control, next)` (`|u| <= 1e-9 || |v| <= 1e-9 || dot(u, v) < 0.5 * |u| * |v|`), emits `.Line { to: control }` followed by `.Line { to: mid(control, next) }`; otherwise emits `.Quad { control, to: mid(control, next) }`.
  3. Final `.Line { to: pts[last] }`.

### Stage 3 — Intrinsic scale-octave relative-LOD simplification (`simplify_centerline_with_tol`)

Instead of four fixed global world-space LOD buckets, each stroke belongs permanently to its intrinsic scale octave `k = -floor(log2(capture_zoom))` (`octave_scale = 2^k`, `tile_world_size = 256.0 * 2^k`). At render time, each octave selects a relative LOD tier from `rel_zoom = view_zoom_d * octave_scale`:

| `InkRelLod` | `rel_zoom` range | Tag | World tolerance (`InkRelLod.tolerance`) |
| --- | --- | --- | --- |
| `Full` | `>= 0.5` (and non-finite) | `"full"` | `0.0` (exact Stage-2 centerline) |
| `Mid` | `[0.125, 0.5)` | `"mid"` | `0.35 * octave_scale` |
| `Low` | `< 0.125` | `"low"` | `2.0 * octave_scale` |

- **Sub-pixel cull & super-zoom handoff:** octaves whose `max_extent_w * view_zoom_d < 1.5` (`INK_SUBPIXEL_CULL_PX`) skip in O(1); octaves with `rel_zoom > 16.0` (`INK_SUPERZOOM_REL_THRESHOLD`) route through the viewport-clipped `f64` super-zoom fast path instead of subdividing into fine tiles.
- **Simplify & reconstruct (`simplify_centerline_with_tol`):**
  1. `flatten_centerline(base, tol * 0.15)` iteratively subdivides quadratic segments (`flatten_quad_into`, stopping when sagitta `0.5 * |c - mid(a, b)| <= flat_tol` or recursion `depth >= 6`).
  2. `simplify_centerline_streaming_d(flat, tol * 0.65)` scans left-to-right from `anchor`, committing `end - 1` whenever an interior point's chord distance squared exceeds `(0.65 * tol)^2` **or** the span hits `MAX_STREAM_SIMPLIFY_SPAN = 32` (strictly O(N) worst-case time and prefix-stable).
  3. `smooth_polyline_centerline(simp, tol * 0.65)` reconstructs C1-continuous midpoint quadratic Béziers: sharp corners emit exact `.Line` joins, and smooth corners clamp quad endpoints toward `ctrl` by `r = max_dev / dev` when true perpendicular deviation exceeds `max_dev = 0.65 * tol`.

Active strokes (`sync_active_layer`) always render at their own native octave (`rel_zoom ≈ 1.0` → `Full` LOD) with zero per-move Stage-3 flattening or simplification, keeping active drawing O(1) and matching committed `Full` primitives on release.

## Caching, scale-octave tiling & O(1) camera-relative rendering (`src/view.blood`)

### `InkPrimCache` layers

| Cache component | Key / invalidation | Update strategy |
| --- | --- | --- |
| `base_entries: Vec<BaseStrokeCache>` | `base_completed_rev`, `base_mutated_rev`, tail `stroke_id` boundary check, `last_mutated_stroke_id` | `sync_base`: smooths each completed stroke once into `(stroke_id, filtered_len, octave, style, bounds_f64, chunks: Vec<SegChunk>, centerline)`; updates only the single entry on single-stroke mutation and reuses across relative LODs, super-zoom clipping, and `DrawDiag` |
| `octaves: Map<i32, ScaleOctave>` (`octave_keys`) | `completed_rev`, `mutated_rev`, tail `stroke_id` boundary check, `last_mutated_stroke_id` | Each octave keeps `full`, `mid`, `low` (`OctaveLodTier` maps keyed by packed `(tx, ty)`, per-tier `max_seg_overhang_w`, plus `8×8` `occ_mask: u64` and `stroke_indices` on `.Full`). `full` appends on commit and rebuilds only the touched octave on single-stroke mutation; `mid`/`low` build lazily only for visible non-culled octaves |
| `moving_stroke_id` / `moving_prims` / `moving_offset` | `ActiveDrag.MoveStroke` (`begin_move_stroke` / `update_move_stroke` / `end_move_stroke`) | Transient `editor.ink.moving` layer updated in O(1) during live stroke drags and committed surgically into `base_entries` and one octave on `DragEnd` |
| `superzoom_prims` | `(TransformKey, base_mutated_rev)`, `superzoom_seen_strokes`, `superzoom_empty_*` | Viewport-clipped `f64 → f32` screen-space fast path for `rel_zoom > 16.0` strokes using tile `occ_mask`, 16-segment `SegChunk` AABBs, zero-`hypot` squared-distance clipping, temporal empty-space safe-box coherence, and opaque full-viewport cover occlusion |
| `active_prims` / `active_origin` / `active_octave` / `active_committed_*` | `doc.revision` → monotonic `active_prims_rev` | Rebuilt incrementally in O(1) per sample at native octave `Full` LOD via `sync_active_layer`; during `ActiveDrag.Draw`, `HostState.sync_active_ink_if_unmonitored` calls `sync_active_only`, skipping `RenderPlanCache`, `GridCache`, `GridPrimCache`, `base_entries`, and completed octaves |

### Scale-normalized `ScaleTile` layout & super-zoom thick-stroke guards

- **Single-tile ownership & active-tile batching:** `append_centerline_to_octave_tier` assigns each `.Line` or `.Quad` segment to exactly one tile by its midpoint (`ink_tile_coord_f64(m, tile_size) = floor(m / tile_size)` in `f64`), keeping the active `ScaleTile` across consecutive segments in the same tile to eliminate redundant map remove/insert churn.
- **Octave-normalized `[0, 256]` storage:** tile coordinates `(pt - origin) / octave_scale` and stroke widths `width / octave_scale` are computed in `f64` before casting to `f32`, keeping `pkg/ui` coordinates and `Style.scale = (zoom_d * octave_scale) * 0.5` well-conditioned across `1e-6..1e6`.
- **Hash probing vs. deterministic fallback:** `emit_octave_tier` pads probes by per-tier `tier.max_seg_overhang_w + oct.max_hw_w` (instead of whole-stroke `oct.max_extent_w`) and probes `(tx0..tx1, ty0..ty1)` directly in O(visible) when `nx * ny <= min(256, tiles.len() * 2)`; otherwise it collects visible `(ty, tx)` keys and insertion-sorts them for deterministic Z-order.
- **Explosion-proof super-zoom clipping (`scan_superzoom_octave`, `superzoom_clip_line`, `superzoom_clip_quad`):** probes `occ_mask` in `.Full` tiles (`nx * ny <= min(16, tiles.len() * 2)`, falling back to reverse `oct.stroke_indices` for large thick-stroke pads), skips off-screen 16-segment `SegChunk` AABBs, rejects segments AABB-first with zero-`hypot` world-space squared-distance checks (`reject_r_w_sq` / `cover_lim_w_sq`), maintains temporal empty-space safe-box coherence (`superzoom_empty_*`, shrinking bounds whenever `empty_min_k` drops on zoom-in), emits a single viewport-covering round-capped line (`superzoom_make_cover`) that occludes coarser octaves when opaque (`a >= 0.999`), emits a single `f32`-safe tangent boundary line (`superzoom_emit_tangent_edge`, `INK_SUPERZOOM_SAFE_HW_PX = 65536.0`) for grazing huge-width strokes, and adapts `max_span = max(4096.0, hw_px * 0.5)`.
- **Active stroke origin parity:** `sync_active_layer` derives `active_origin` from `ink_tile_coord_f64(cl.start.{x,y}, tile_size) * tile_size`, matching completed tile origin quantization.

### Camera-relative transform & chunked emission

- `draw_ink_overlay` returns immediately when `!s.drawing.has_ink() && s.space.frames.len() <= 1u64`. When multiple telescoping `SpaceFrame`s exist, `draw_ancestor_frames_superzoom` renders up to `MAX_ANCESTOR_SUPERZOOM_HOPS = 4` ancestor frames via step-by-step `superzoom` clipping (`editor.ink.ancestors`, stopping on opaque cover) and `draw_descendant_frames_rec` renders up to `MAX_DESCENDANT_RENDER_DEPTH = 4` visible children (using cached `<= 16`-prim `FrameImpostor` proxies below `36 px`). Otherwise it culls completed octaves in `f64` via `vt.visible_world_bounds_f64(0.0)`, `oct.max_extent_w * z >= 1.5`, and `ScaleOctave.intersects_bounds_f64`.
- `world_ink_transform_scaled(vt, origin_x, origin_y, octave_scale)` computes `tx = vw * 0.5 + (origin_x - cx) * zoom` and `ty = vh * 0.5 + (origin_y - cy) * zoom` in `f64`, splitting each axis into non-negative `pad` (`pos_x`, `pos_y`) and negative offset (`neg_x`, `neg_y`) realized with `scale: 2.0, anchor: (1.0, 1.0)` on `shift` and `scale: (zoom * octave_scale) * 0.5, anchor: (0.0, 0.0)` on `zoom` (both `transition: .Snap`).
- Completed tiles emit under `editor.ink.completed` → `t_${oct}_${lod_tag}_${tile.tx}_${tile.ty}` → `shift` → `zoom` → `v.begin_memo("m", tile.rev)`; super-zoom segments emit under `editor.ink.superzoom` → `v.begin_memo("sz", superzoom_rev)`; the active stroke emits under `editor.ink.active` → `shift` → `zoom` → `v.begin_memo("world", active_prims_rev)`.
- `emit_chunked_canvas` emits primitives in stacked `canvas_static` boxes of at most `ui.canvas.CTX_STROKES` (256) primitives each so zero segments are dropped.

## Hit-testing, selection, editing & unified undo tree (`src/drawing.blood`, `src/history.blood`)

- **Hit-testing (`DrawingDocument.hit_test_d` / `hit_test`):** queries `doc.spatial.query_rect_d` with `Rectd` `(world_x ± r, world_y ± r)`, then scans matching strokes in reverse draw order (topmost first), testing exact `f64` point-to-segment distance (`point_segment_dist_sq_d`) against `stroke_points_d(s)` and `r + style.width * 0.5` (or point distance for 1-point dots). `hit_test` is a thin `f32` wrapper.
- **Selection:** `select_stroke` validates stroke existence; in `HostState`, stroke selection and `Element` selection are mutually exclusive. Selection drives the built-in `inkSelection` input context and renders a 2 px non-interactive accent outline in `editor.selection` (`selected_stroke_bounds`).
- **Editing & reversible `InkOp`s:** mutations (`CommitStroke`, `RemoveStroke`, `TranslateStroke`, `RestyleStroke`, `ClearStrokes`) are stored as `HistoryOp.Ink` inside the unified `UndoTree<HistoryBatch>` (`MAX_HISTORY_NODES = 1024`):
  - `apply_ink_op_forward` / `apply_ink_op_backward` perform symmetric redo/undo along existing branches.
  - `reapply_ink_op` functionally reapplies an operation during `drop`, `cherryPick`, or `rebase`, recomputing live before-state inverses and returning `.None` if a dependent stroke no longer exists.

## Persistence & SVG export (`src/workspace_store.blood`, `src/drawing.blood`)

- **Schema-v1 `state/workspace.json` (`PersistedInk`):** stores `defaultWidth`, `defaultColor`, `widthMode`, and `strokes` (each recording `id`, `captureZoom`, `simulatePressure`, `style`, `f64` `[x, y]` `points`, and `pressures`). Encoded directly as compact single-line JSON from borrowed live slices via `encode_live_workspace_json` / `WorkspaceStore.save_encoded` (no `format_pretty` re-parse). Interactive loop writes are debounced via `HostState.flush_workspace_debounced` (`WORKSPACE_SAVE_DEBOUNCE_MS = 1500`); `workspace.save`, `HostState.flush_workspace`, and clean exit flush immediately. Restored via `DrawingDocument.restore_persisted`. Preserves the Day-0 blank invariant (no file is created while empty and unmodified); bypassed when `HIPPOCOMPASS_SEED_STROKES` is active.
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
- **`HIPPOCOMPASS_INK_CIRCLE_SWEEP`** (`src/ink_zoom_sweep_tests.blood`): opt-in scroll-wheel zoom-sweep circle roundness and performance suite (`1` | `all` | `<scenario>`) across both `PenWidthMode`s, accumulated canvases, and all 232 discrete `dy = ±24.0` wheel levels (`1e-6..1e6`).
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
- [Multi-scale ink pyramid, `f64` `log_zoom` camera, adaptive smoothing, and `f64` spatial index](../../.agents/notes/implemented/architecture/2026-12-29-multiscale-ink-pyramid-and-log-zoom.md)
- [Super-zoom spatial culling, occupancy bitmasks, chunk AABBs, empty safe-box, and cover occlusion](../../.agents/notes/implemented/architecture/2026-12-29-superzoom-spatial-culling-and-bvh.md)
- [Host architecture optimizations](../../.agents/notes/implemented/architecture/2027-01-02-host-architecture-optimizations.md)
- [Multi-world, telescoping infinite zoom, and nested portal child worlds](../../.agents/notes/implemented/architecture/2027-01-02-multi-world-infinite-zoom-and-portals.md)
