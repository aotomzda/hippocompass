# Architecture (Milestone 1)

This describes the implemented M1 host in `crates/host`, on `exp/thin-host`. It is a thin, generic native Rune host: native infrastructure is always present, and script content exists only when a tool directory is explicitly mounted.

## Ownership boundaries

- **Viewport owns runtime surface geometry:** `Viewport` (`viewport.rs`) holds only the logical-point surface size. It owns no content, layers, camera pose, or persisted state.
- **View and `World` own layers and content:** `World` (`world.rs`) owns the optional mounted content unit; `view.rs` composes the native background/grid/content layers.
- **Camera service contributes transform and editor commands:** `Camera` (`camera.rs`) is low-level pose only (world center + zoom). `CameraHandle` is the camera service/controller: it shares the `Rc<Viewport>`, exposes the canonical `ViewTransform` over viewport + pose, applies editor policy commands (pan, zoom-at-cursor, fit, focus, reset), and handles persistence/drag state. It never owns content, layers, or viewport size.
- **One canonical transform:** `ViewTransform` (`viewport.rs`) is the single implementation of world<->viewport mapping and its exact inverse. Content placement, grid generation, visible-world queries, pointer/input mapping, and camera policy commands all go through it.

## Native structure and runtime wiring

- `crates/host` builds library `hippocompass_host` and binary `hippocompass-host`. `main.rs` calls `run()` -> `rune::run(spec())`. The crate uses `#![forbid(unsafe_code)]`.
- `spec()` creates an `AppSpec<State>` titled `Hippocompass`, default size `960x640`, with:
  - `init`: `State::with_paths(Paths::from_env())`;
  - `view`: `view::view(state, cx)`;
  - `setup`: `State::attach_waker` (attaches the app waker to mounted content and remembers it for later mounts);
  - `poll`: `State::poll(now, tx)`.
- `State` owns `paths: Paths`, shared runtime `viewport: Rc<Viewport>`, shared native camera service `camera: Rc<CameraHandle>`, host-owned `World`, logical `EditorScene`, shared `ConfigStore`, log buffer, waker, cached last camera pose (center/zoom from the canonical view transform), and a dirty flag.
- Construction order in `State::with_paths_and_viewport`: load generic config tolerantly, create the runtime `Viewport`, load persisted camera view state into a `CameraHandle` sharing that viewport, create empty `World`, mount one `ContentUnit` only if `paths.tool` is set (construct/top-level, then optional `enter`, `ready`), then create `EditorScene::new(world.id())`.
- Module map:
  - `paths`: repository-root defaults, env overrides, `--tool` parsing;
  - `viewport`: `Viewport` runtime surface geometry, canonical `ViewTransform` + exact inverse, `LayerTransform`, `Rect`;
  - `camera`: low-level `Camera` pose, `CameraHandle` service/controller policy commands, `ViewState`/`ViewStore` persistence;
  - `input`: pure wheel/magnify classification and factor math plus drag facade;
  - `grid`: adaptive world-aligned grid geometry derived from `ViewTransform` and screen-space drawing;
  - `world`: `World`, `WorldId`, `EditorScene`, `WorldSpace` convention;
  - `config`: generic JSON config snapshot and tolerant live file scan;
  - `capabilities`: `@app/camera` and `@app/config` host modules/signals;
  - `content`: mounted `ContentUnit`, source polling/hot reload, error cards, M1 lifecycle subset;
  - `view`: native Rune view, viewport sizing, layer/input wiring;
  - `lib`: `State`, `spec`, `poll`.
- `State::poll` order:
  1. With content mounted: `ContentUnit::poll_script(now, tx)` reconciles framework-initiated reloads (e.g. error-card Reload), then calls `Script::poll(now, tx)` for due tasks/timers. Then camera pose changes mark rendered state dirty.
  2. Scan the config file; a new valid document updates the snapshot, fires the mounted script's `config-changed` signal, and marks changed.
  3. Poll content sources; a successful reload marks changed.
  4. Request a light 200 ms periodic wake (`content::WATCH_INTERVAL`) through `tx.wake_after` so a real window notices file edits while idle. Idle polls do not enter the script VM.
  - With no tool mounted, the host still keeps the config snapshot current and arms the same periodic wake; no VM exists and the empty workspace stays empty.

## World, EditorScene, and WorldSpace

- `WorldSpace` is **only a coordinate convention**: y-down, one world unit equals one logical point at zoom 1, fixed origin `(0, 0)` (`Y_DOWN = true`, `POINTS_PER_UNIT = 1.0`, `ORIGIN = [0.0, 0.0]`). It is not a container, coordinate frame, or scene node.
- `World` is the host-owned runtime record for world content. It has a stable `WorldId(u64)` (`World::FIRST_ID = WorldId(1)`) and an optional single mounted `ContentUnit`; with no content it is empty. `mount_content` replaces any existing unit (unmounting it), and `unmount_content` removes and unmounts it. `World` is not a scene node or transform.
- `EditorScene` is the logical editor scene. It stores only a `WorldId` reference to the host-owned `World` record, not the `World` itself and not a node. In M1, `state.scene.world() == state.world.id()`.
- `WorldSpace` supplies the coordinate meaning used by the camera transform, grid geometry, and content placement; there is no separate scene graph or transform hierarchy in M1.

## Empty workspace invariant

With no tool mounted (`Paths::tool == None`), or after content is unmounted:

- `World` stays empty; no `ContentUnit` or script VM is created.
- The view tree contains **exactly three keyed layers**:
  1. `editor.viewport` — clipped full-window viewport and native camera input target;
  2. `editor.background` — screen-space background fill;
  3. `editor.grid` — host-native adaptive world-space grid.
- There are no text elements, labels, accessible names, focusable controls, panels, toolbars, HUD, minimaps, inspectors, menus, overlays, presets, content placeholders, or `editor.content` layer.
- Window resizing updates the runtime `Viewport` surface size and all three native layer sizes only; it never changes camera pose and is never persisted as view state.

Constants `VIEWPORT_KEY`, `BACKGROUND_KEY`, `GRID_KEY`, and `CONTENT_KEY` are defined in `view.rs`.

## Layers and input ordering

The root view is `viewport = col().key("editor.viewport").w_full().h_full().clip_rounded(0.0)` with three handlers attached: `.on_drag(on_drag)`, `.on_wheel(on_wheel)`, and `.on_magnify(on_magnify)`. On each view build, `view.rs` sets `state.viewport.set_size(window_width, window_height)`, obtains `state.camera.view_transform()`, and uses the transform's sanitized viewport size for all layer sizing. Children are added in paint order:

1. **`editor.background`**: `el()` with `role("none")`, absolute at `(0, 0)`, sized to the viewport, filled with Rune's theme `bg` color (`tok::theme(cx.env().system_dark)`). It is screen-space and camera-independent.
2. **`editor.grid`**: `canvas(grid_shape(&transform, theme.separator, theme.control_off))`, `role("none")`, absolute at `(0, 0)`, sized to the viewport. It is world-aligned geometry derived from `ViewTransform` (visible rect + canonical projection) into screen-space primitives, clipped by the viewport.
3. **`editor.content`** (only when `World` has mounted content): a host-owned layer inside the clipped viewport, above the grid, carrying `transform.layer_transform()` for healthy content: origin `(0, 0)`, `scale = view_transform.zoom()`, `offset = view_transform.layer_transform().offset` (never recomputed in the view). Its child is the cached script surface from `ContentUnit::view`.

The viewport itself is the native input target: drag, wheel, and magnify handlers run on it and drive the shared camera service; pointer positions are mapped through the same canonical `ViewTransform`. Mounted content controls remain interactive above the grid (the proof press button is tested under camera transform). After building the view, `camera.flush_frame()` writes any coalesced continuous-input camera state (skipped while a drag is active; drag Up flushes).

## Viewport and camera service

The viewport is host-owned (`viewport.rs`), independent of Rune and scripts, and shared as `Rc<Viewport>` between `State`, the native view (which updates its size from the window), and the camera service. The camera service (`camera.rs`) is independent of Rune, `World`, content, and layers, and works with no tool mounted. It is shared between native view/input and the `@app/camera` capability through `Rc<CameraHandle>`.

### State, viewport, and canonical transform

- `Viewport`: runtime surface geometry in logical points; `new(width, height)`, `size()`, `width()`, `height()`, and interior-mutable `set_size(width, height) -> bool`. Non-finite or non-positive extents sanitize to `0`. It stores no content, layers, or camera pose and is never persisted.
- `Camera` (low-level pose): world center `(center_x, center_y)` in world units and `zoom`; defaults `(0, 0)` and `1.0`; zoom is clamped to `MIN_ZOOM = 0.1` .. `MAX_ZOOM = 8.0`. It has no viewport fields and no editor policy commands.
- `CameraHandle` (service/controller): owns `RefCell<Camera>`, `Rc<Viewport>`, optional `ViewStore`, deferred-persistence dirty flag, and drag-active flag. Constructors: `CameraHandle::from_store(Option<ViewStore>, Rc<Viewport>)` and `CameraHandle::new(Camera, Option<ViewStore>, Rc<Viewport>)`. Viewport resizing is done through `Viewport::set_size` and is never persisted or pushed into camera state.
- `ViewState`: persisted schema version `1` with `center = [x, y]` and `zoom` only. `ViewStore` handles plain JSON atomic-file load/save.
- `ViewTransform`: immutable, sanitized canonical transform built from viewport size, world center, and zoom (`ViewTransform::new(viewport_size, center, zoom)`). Accessors: `center()`, `zoom()`, `viewport_size()`, `width()`, `height()`.
  - `world_to_viewport(world) = (world - center) * zoom + viewport / 2`.
  - `viewport_to_world(viewport) = (viewport - viewport / 2) / zoom + center` — the exact inverse, implemented alongside the forward mapping with shared f64 intermediates.
  - `viewport_delta_to_world_delta([dx, dy]) = [dx / zoom, dy / zoom]` (non-finite components sanitize to `0`).
  - `visible_world_rect(padding)` inverse-maps the padded viewport corners `(-padding, -padding)` and `(viewport + padding)` through `viewport_to_world`; non-finite/negative padding is `0`.
  - `layer_transform()` returns `LayerTransform { scale: zoom, offset: [viewport/2 - center * zoom] }`; applying `world * scale + offset` agrees with `world_to_viewport(world)`.
- `CameraHandle::view_transform()` is the canonical transform used by the view, grid, capabilities, and tests; helpful handle accessors (`world_to_viewport`, `viewport_to_world`, `visible_world_rect`, `viewport_size`) delegate to it.

### Editor policy commands and input conventions

The camera service/controller implements editor policy commands (not the low-level `Camera`); each returns whether state changed and tolerates invalid/non-finite input without panicking:

- `pan_by_screen_delta(dx, dy)`: pan content by a viewport-space delta; center moves to `center - viewport_delta_to_world_delta(dx, dy)`. Invalid deltas are ignored.
- `zoom_at_screen(anchor, factor)`: multiply zoom by `factor` while keeping the world point under the viewport-local `anchor` fixed using the canonical inverse; factor must be finite and positive; clamp zoom to `MIN_ZOOM..=MAX_ZOOM`; non-finite anchors fall back to viewport center.
- `fit_bounds(Rect, padding)`: center on bounds and fit them with screen-point padding; degenerate and invalid bounds are handled safely; zoom is clamped.
- `focus_point(point, zoom?)`: center on a world point with optional clamped zoom; non-finite zoom leaves current zoom unchanged.
- `reset()`: center `(0, 0)`, zoom `1.0`.
- `apply_wheel`, `apply_magnify`, `begin_drag`, `drag_to`, `end_drag`: continuous input entry points; `drag_to` uses the captured Down center, current zoom, and cumulative pointer delta through `Viewport`/`ViewTransform` delta math; cancelled drags restore the start center.

Native input conventions (`view.rs` handlers + pure classification/factor math in `input.rs`; no duplicate camera policy math):

- **Plain wheel pans**: wheel deltas pan content via `pan_by_screen_delta`; touchscreen two-finger pan also stays a pan.
- **Ctrl/Cmd + wheel zooms at the pointer**: only non-touch wheels with Cmd or Ctrl held and Alt/Option not held (`wheel_is_zoom`). Factor is `(1 + dy / 200).clamp(0.05, 20)` (`wheel_zoom_factor`); positive `dy` zooms in. Alt/Option-modified Ctrl/Cmd wheel pans instead.
- **Magnify pinches zoom at the pointer**: factor `1 + delta` when valid and positive (`magnify_zoom_factor`).
- **Primary drag pans**: capture the camera center on drag Down (`begin_drag`); move to `start_center - viewport_delta_to_world_delta(cumulative_dx, cumulative_dy)` at current zoom; a cancelled drag restores the start center; drag Up flushes persisted state. `input::{drag_begin, drag_move, drag_end}` are thin facades over the service.
- Changed gestures request immediate redraw (`tx.instant()`). The content layer uses no transition/spring animation, so the camera transform applies immediately.

### Persistence

- Default plain JSON path: `state/workspace-view.json` at the repository root; override with `HIPPOCOMPASS_STATE`.
- Schema version `1` encodes only `center` and `zoom`; viewport size is never persisted.
- Missing/unreadable/invalid files fall back to defaults (invalid contents/read errors are logged to stderr). Finite out-of-range zoom in a file is clamped. Saves write a sibling temp file, create parent directories, and rename into place.
- Discrete service commands (`pan_by_screen_delta`, `zoom_at_screen`, `fit_bounds`, `focus_point`, `reset`; used by both host helpers and `@app/camera`) persist immediately. Continuous wheel/magnify/drag input sets a pending flag and coalesces writes to at most once per view build/gesture end, with explicit `shutdown` flush. Failed saves log errors and keep pending state dirty.
- Viewport resizing via `Viewport::set_size` is runtime-only and never persisted.

## Grid

The grid is host-native and camera-driven, owned by `grid.rs`:

- `grid_geometry(&ViewTransform)` / `grid_shape(&ViewTransform, minor, major)` take the canonical transform. Viewport extents, zoom/step, and visible world bounds come from the transform (`visible_world_rect(0.0)`), and line screen positions come from `world_to_viewport`; no projection arithmetic is duplicated in `grid.rs`.
- World-aligned lines sit at multiples of an adaptive world step. `BASE_WORLD_STEP = 16.0` world units; `world_step(zoom)` scales by powers of two to keep on-screen spacing within the configured bounds (`MIN_SCREEN_SPACING = 24.0`, `MAX_SCREEN_SPACING = 96.0` logical points).
- Every 4th line is major (`MAJOR_LINE_EVERY = 4`, including the world axes), colored with `theme.control_off`; minor lines use `theme.separator`.
- `grid_shape` builds screen-space `Shape` segments clipped to viewport bounds with constant screen-space thickness `LINE_WIDTH = 1.0` logical point, independent of zoom.
- Line generation is capped at `MAX_LINES_PER_AXIS = 512` per axis for pathological viewports. Zero/invalid viewports produce no lines and do not panic. No script VM is involved.

## Content layer and screen-space error cards

- `editor.content` is **lazy**: it is added only when `World` has mounted content. With no tool, no layer and no VM exist.
- For healthy content, the layer is `absolute(0, 0)` at viewport size inside the clipped viewport, with the canonical layer transform: origin `(0, 0)`, scale `layer_transform.scale`, offset `layer_transform.offset`. It has `Transition::none()`, `Spring::NONE` motion, and instant scale/offset motion, so camera changes apply immediately.
- Camera-only changes update this wrapper immediately; the script surface is cached with `Script::render_fn`, so camera movement hits the surface memo without entering the VM.
- Framework error surfaces (compile/start failure, render-time throw, missing `render`) are rendered by `ContentUnit::view` as Rune's built-in error card based on the actual `Script::render_fn` result. When the surface is an error, the host omits the camera transform so the card stays in screen space and fits the viewport at any camera center/zoom. Healthy renders that merely log errors (e.g. `console.error`) stay world-space; there is no log-delta heuristic.
- No overlays are implemented. Background and grid are native infrastructure layers, and screen-space error cards are framework error surfaces within the content layer; any future panel/overlay/preset behavior must be explicit and opt-in.

## Local config files

The generic config store (`config.rs`) loads `config.json` at the repository root (override `HIPPOCOMPASS_CONFIG`), or `{}` with a warning if missing/invalid. `State::poll` scans it live; valid changes update the snapshot and notify mounted content, while invalid/unreadable changes keep the last good value and log once per distinct file text. The host does not interpret config keys; proof-specific keys are read only by `scripts/proof/init.js`. See [scripting.md](scripting.md) for the `@app/config` and `@app/camera` contracts.