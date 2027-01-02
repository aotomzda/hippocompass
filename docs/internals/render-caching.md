# Rendering and caching internals

Implementation details of `host_draw`, O(1) world-space transforms, primitive caches, and `View.begin_memo` invalidation (`src/view.blood`, `src/host.blood`, `src/grid.blood`, `src/main.blood`).

## View tree order (`host_draw` in `src/view.blood`)

`host_draw` reads the live viewport size (`v.width()`, `v.height()`, falling back to `s.viewport`), constructs canonical `ViewTransform` and `LayerTransform`, and emits inside `editor.viewport` (`clip_children: true`):

1. **`RootScene.render_nodes()`** (cached in `RenderPlanCache` keyed by `root_scene.revision`):
   - `.Background`: solid fill rect (`theme_bg` or controller color).
   - `.Grid`: adaptive grid lines (`draw_grid_node`).
   - `.Content`: screen-space error card (`editor.content.error`) when `!live` and `error` is present.
   - `.Element`: gated by `ElementScreenLod` (`classify_element_screen_lod` using `HostState.element_lod_cache`, keyed on `element_lod_key = (TransformKey, root_scene.revision)` and reused directly in `host_draw`): `.Culled` (`< 2 px` or off-screen) skips the subtree, `.Proxy` (`< 16 px`) draws a micro-rect, `.Summary` (`< 36 px`) draws a bordered card with optional label, and `.Full` renders either a scripted `@rune/ui` surface (memoizing non-animated `ui.canvas` prim emission with `View.begin_memo("prims", memo_stamp)`) or a plain fill box and recurses.
2. **`editor.ink`** (`draw_ink_overlay`, omitted when `!s.drawing.has_ink() && s.space.frames.len() <= 1u64`):
   - `editor.ink.ancestors` (`draw_ancestor_frames_superzoom`): up to `MAX_ANCESTOR_SUPERZOOM_HOPS = 4` coarser telescoping frames clipped via step-by-step `superzoom` with early stop on opaque cover.
   - `editor.ink.superzoom`: viewport-clipped `f64 → f32` path for `rel_zoom > 16.0` coarse strokes with Euclidean cover/tangent guards, painted oldest-to-newest with opaque cover occlusion behind newer fine detail.
   - `editor.ink.completed` (`emit_world_ink_octaves`): visible hash-keyed `[0, 256]` `ScaleTile`s across intrinsic `ScaleOctave`s (lazy `Full`/`Mid`/`Low` tiers, per-tier `max_seg_overhang_w` probe pad, O(1) `< 1.5 px` sub-pixel cull), culled in `f64` against `vt.visible_world_bounds_f64(0.0)`.
   - Descendant telescoping frames (`draw_descendant_frames_rec`): up to `MAX_DESCENDANT_RENDER_DEPTH = 4` visible children; `< 36 px` emits cached `<= 16`-prim `FrameImpostor` proxies, dormant caches evicted LRU past `MAX_SPACE_LRU_CACHES = 16`.
   - `editor.ink.moving`: transient O(1) drag layer emitted during `ActiveDrag.MoveStroke` while the dragged stroke is excluded from its single octave.
   - `editor.ink.active` (`emit_world_ink_layer`): in-progress stroke primitives at native octave `Full` LOD when non-empty.
   - Visible shape `.Line`/`.Arrow` primitives batch into a single `emit_chunked_canvas` (`"sh.lines"`) using `ShapeDocument.find_index` without cloning shapes.
3. **`editor.portals`** (`draw_world_portals`): renders nested `WorldPortal` child worlds (clipped by default), skipping `< 2 px`/off-screen portals, drawing O(1) bordered impostors below `36 px` or at `MAX_PORTAL_DEPTH = 4` / recursive self-portal guard, and otherwise borrowing dormant `WorldRecord`s read-only.
4. **`editor.selection`** (`draw_selection_outline`): non-interactive 2 px accent outline around the selected `Element` or selected ink stroke.
5. **`editor.overlays`** (`draw_overlays`): screen-space script overlays from `OverlayRegistry`, sorted by `z_order` (with optional `blocks_input` event capture).
6. **`editor.menu`** (`draw_host_menu`): topmost world-anchored placeholder menu when open.

## O(1) world-space ink transform & memoization

`world_ink_transform_scaled(vt, origin_x, origin_y, octave_scale)` computes a camera-relative `WorldInkTransform` for each visible completed tile (and once for the active stroke using `active_origin` and `active_octave_scale`) to avoid re-projecting world coordinates on pan, zoom, or viewport resize:

- Stores octave-normalized tile-local `CanvasPrim` coordinates `(pt - origin) / octave_scale` and width `width / octave_scale` computed in `f64` before casting to `f32`, keeping `1e-6..1e6` zoom sub-pixel accurate and well-conditioned.
- Computes screen offset `tx = vw * 0.5 + (origin_x - cx) * zoom`, `ty = vh * 0.5 + (origin_y - cy) * zoom` in `f64` before casting split non-negative offsets to `f32`.
- Splits into non-negative `pad` (`pos_x`, `pos_y`) and negative offset (`neg_x`, `neg_y`) realized via `scale: 2.0, anchor: (1.0, 1.0)` on an inner `shift` stack, followed by `scale: (zoom * octave_scale) * 0.5, anchor: (0.0, 0.0)` on a `zoom` stack (both `transition: .Snap`).
- Inside `zoom`, each visible completed tile is emitted under `t_${oct}_${lod_tag}_${tile.tx}_${tile.ty}` and memoized with `v.begin_memo("m", tile.rev)`, super-zoom primitives under `editor.ink.superzoom` with `v.begin_memo("sz", superzoom_rev)`, and the active layer under `editor.ink.active` with `v.begin_memo("world", s.ink_prim_cache.active_prims_rev)`. Primitives are emitted in `<= 256`-primitive `canvas_static` chunks (`emit_chunked_canvas`).

## Cache hierarchy & active-stroke fast path

| Cache | Location | Invalidation key | Skipped on active draw? |
| --- | --- | --- | :---: |
| `RenderPlanCache` | `src/view.blood` | `root_scene.revision` | Yes |
| `GridCache` | `src/grid.blood` | `(viewport, center, zoom)` (`f64`, unbounded logarithmic `octave` + `minor_alpha` fade) | Yes |
| `GridPrimCache` | `src/view.blood` | `(TransformKey, minor, major)` (`cx`, `cy`, `zoom` hashed as `u64` bits; minor color scaled by `geom.minor_alpha`) → monotonic `rev` | Yes (`v.begin_memo("grid", rev)`) |
| `InkPrimCache` (`base_entries`) | `src/view.blood` | `completed_revision`, `mutated_revision`, `last_mutated_stroke_id` (single-smooth per stroke, surgical single-stroke update) | Yes |
| `InkPrimCache` (`octaves`) | `src/view.blood` | `completed_revision`, `mutated_revision`, `InkRelLod` (lazy `Mid`/`Low`, per-tier `max_seg_overhang_w`) | Yes |
| `InkPrimCache` (`moving_prims`) | `src/view.blood` | `ActiveDrag.MoveStroke` (`moving_offset`, `moving_prims_rev`) | N/A |
| `InkPrimCache` (`superzoom_prims`) | `src/view.blood` | `(TransformKey, base_mutated_rev)`, `superzoom_seen_strokes`, `superzoom_empty_*` | Yes (`occ_mask` + `SegChunk` + cover occlusion) |
| `InkPrimCache` (active) | `src/view.blood` | `drawing.revision` (incremental native octave `Full` LOD, `active_committed_*`) → `active_prims_rev` | Rebuilt via `sync_active_only` |
| `SvgTextureCache` | `src/svg_cache.blood` | `SvgCacheKey { owner_id, source_hash }`, `last_used_ticks` hit map, zoom bucket, sanitized crop rect (`has_svg`/`has_svg_surfaces` short-circuit) | Yes (debounce + LRU) |

- On `ActiveDrag.Draw` (`begin_active_drag` / `update_active_drag`), `HostState.sync_active_ink_if_unmonitored` calls only `ink_prim_cache.sync_active_only(state.drawing)`.
- When `HIPPOCOMPASS_DRAW_LOG` is enabled, `main.blood` calls `sync_caches_timed(now_ns)` so `DrawDiag` records accurate build timings and cache hit/miss counters; when disabled, `draw_diag` performs zero clock reads or allocations.

## Main loop & timer arming (`src/main.blood`)

`main.blood` runs `ui.app.Runner.open` / `Runner.next` with declarative `sh.every("poll", 200ms, .PollTick)` (config/content/extension watch cadence) and `sh.every("frame-kick", 16ms, .FrameTick)` when `!frame_armed`, `!skip_timer_scan` (`!s.units.is_empty()`), and `next_timer_wake_ms` is present (node-VM timers). Camera persistence flushes after `.Wheel` and `.PointerUp`/`.PointerCancel` (deferred while a pan drag is active). Workspace persistence uses `flush_workspace_debounced(now_ms, false)` (`WORKSPACE_SAVE_DEBOUNCE_MS = 1500`) in the event loop, with immediate `flush_workspace(true)` at exit.
