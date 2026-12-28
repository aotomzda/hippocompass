# Rendering and caching internals

Implementation details of `host_draw`, O(1) world-space transforms, primitive caches, and `View.begin_memo` invalidation (`src/view.blood`, `src/host.blood`, `src/grid.blood`, `src/main.blood`).

## View tree order (`host_draw` in `src/view.blood`)

`host_draw` reads the live viewport size (`v.width()`, `v.height()`, falling back to `s.viewport`), constructs canonical `ViewTransform` and `LayerTransform`, and emits inside `editor.viewport` (`clip_children: true`):

1. **`RootScene.render_nodes()`** (cached in `RenderPlanCache` keyed by `root_scene.revision`):
   - `.Background`: solid fill rect (`theme_bg` or controller color).
   - `.Grid`: adaptive grid lines (`draw_grid_node`).
   - `.Content`: screen-space error card (`editor.content.error`) when `!live` and `error` is present.
   - `.Element`: gated by `ElementScreenLod` (`classify_element_screen_lod` using `HostState.element_lod_cache` hysteresis against enclosing `subtree_bounds` and `subtree_end`): `.Culled` (`< 2 px` or off-screen) skips the subtree, `.Proxy` (`< 16 px`) draws a micro-rect, `.Summary` (`< 36 px`) draws a bordered card with optional label, and `.Full` renders either a scripted `@rune/ui` surface or a plain fill box and recurses.
2. **`editor.ink`** (`draw_ink_overlay`, omitted when `!s.drawing.has_ink()`):
   - `editor.ink.completed` (`emit_world_ink_tiles`): visible per-LOD tile-local `InkTile`s (`256`/`1024`/`4096`/`131072`) for `active_lod`, culled in `f64` against `vt.visible_world_bounds_f64(0.0)`.
   - `editor.ink.active` (`emit_world_ink_layer`): in-progress stroke primitives when non-empty.
3. **`editor.selection`** (`draw_selection_outline`): non-interactive 2 px accent outline around the selected `Element` or selected ink stroke.
4. **`editor.overlays`** (`draw_overlays`): screen-space script overlays from `OverlayRegistry`, sorted by `z_order` (with optional `blocks_input` event capture).
5. **`editor.menu`** (`draw_host_menu`): topmost world-anchored placeholder menu when open.

## O(1) world-space ink transform & memoization

`world_ink_transform_at(vt, origin_x, origin_y)` computes a camera-relative `WorldInkTransform` for each visible completed tile (and once for the active stroke using `active_origin`) to avoid re-projecting world coordinates on pan, zoom, or viewport resize:

- Stores tile-local `CanvasPrim` coordinates subtracted from `(origin_x, origin_y)` in `f64` before casting to `f32`, keeping deep off-origin zoom (`1000.0`) sub-pixel accurate.
- Computes screen offset `tx = vw * 0.5 + (origin_x - cx) * zoom`, `ty = vh * 0.5 + (origin_y - cy) * zoom` in `f64` before casting split non-negative offsets to `f32`.
- Splits into non-negative `pad` (`pos_x`, `pos_y`) and negative offset (`neg_x`, `neg_y`) realized via `scale: 2.0, anchor: (1.0, 1.0)` on an inner `shift` stack, followed by `scale: zoom * 0.5, anchor: (0.0, 0.0)` on a `zoom` stack (both `transition: .Snap`).
- Inside `zoom`, each visible completed tile is emitted under `t_${lod_tag}_${tile.tx}_${tile.ty}` and memoized with `v.begin_memo("m", tile.rev)`, and the active layer under `editor.ink.active` uses `active_origin` and `v.begin_memo("world", s.ink_prim_cache.active_prims_rev)`. Primitives are emitted in `<= 256`-primitive `canvas_static` chunks (`emit_chunked_canvas`).

## Cache hierarchy & active-stroke fast path

| Cache | Location | Invalidation key | Skipped on active draw? |
| --- | --- | --- | :---: |
| `RenderPlanCache` | `src/view.blood` | `root_scene.revision` | Yes |
| `GridCache` | `src/grid.blood` | `(viewport, center, zoom)` | Yes |
| `GridPrimCache` | `src/view.blood` | `(TransformKey, minor, major)` (`cx`, `cy` hashed as `u64` bits) → monotonic `rev` | Yes (`v.begin_memo("grid", rev)`) |
| `InkPrimCache` (`base_entries`) | `src/view.blood` | `completed_revision`, `mutated_revision` (single-smooth per stroke) | Yes |
| `InkPrimCache` (completed LODs) | `src/view.blood` | `completed_revision`, `mutated_revision`, `InkLod` | Yes |
| `InkPrimCache` (active) | `src/view.blood` | `(drawing.revision, InkLod)` → `active_prims_rev` | Rebuilt via `sync_active_only` |

- On `ActiveDrag.Draw` (`begin_active_drag` / `update_active_drag`), `HostState.sync_active_ink_if_unmonitored` calls only `ink_prim_cache.sync_active_only(state.drawing, vt.zoom)`.
- When `HIPPOCOMPASS_DRAW_LOG` is enabled, `main.blood` calls `sync_caches_timed(now_ns)` so `DrawDiag` records accurate build timings and cache hit/miss counters; when disabled, `draw_diag` performs zero clock reads or allocations.

## Main loop & timer arming (`src/main.blood`)

`main.blood` runs `ui.app.Runner.open` / `Runner.next` with declarative `sh.every("poll", 200ms, .PollTick)` (config/content/extension watch cadence) and `sh.every("frame-kick", 16ms, .FrameTick)` when `!frame_armed` and `next_timer_wake_ms` is present (node-VM timers). Camera persistence flushes after `.Wheel` and `.PointerUp`/`.PointerCancel` (deferred while a pan drag is active).
