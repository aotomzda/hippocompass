# Architecture (Milestone 1)

This describes the implemented M1 host in `crates/host`, on `exp/thin-host`. It is a thin, generic native Rune host: native infrastructure is always present, and script content exists only when a tool directory is explicitly mounted.

## Native structure and runtime wiring

- `crates/host` builds library `hippocompass_host` and binary `hippocompass-host`. `main.rs` calls `run()` -> `rune::run(spec())`. The crate uses `#![forbid(unsafe_code)]`.
- `spec()` creates an `AppSpec<State>` titled `Hippocompass`, default size `960x640`, with:
  - `init`: `State::with_paths(Paths::from_env())`;
  - `view`: `view::view(state, cx)`;
  - `setup`: `State::attach_waker` (attaches the app waker to mounted content and remembers it for later mounts);
  - `poll`: `State::poll(now, tx)`.
- `State` owns `paths: Paths`, shared native `Rc<CameraHandle>`, host-owned `World`, logical `EditorScene`, shared `ConfigStore`, log buffer, waker, cached last camera pose, and a dirty flag.
- Construction order in `State::with_paths_and_viewport`: load generic config tolerantly, load persisted camera view state into the camera handle, create empty `World`, mount one `ContentUnit` only if `paths.tool` is set (construct/top-level, then optional `enter`, `ready`), then create `EditorScene::new(world.id())`.
- Module map: `paths`, `camera`, `input`, `grid`, `world`, `config`, `capabilities`, `content`, `view`, and `lib` (`State`, `spec`, `poll`).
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
- `WorldSpace` supplies the coordinate meaning used by cameras, grid geometry, and content placement; there is no separate scene graph or transform hierarchy in M1.

## Empty workspace invariant

With no tool mounted (`Paths::tool == None`), or after content is unmounted:

- `World` stays empty; no `ContentUnit` or script VM is created.
- The view tree contains **exactly three keyed layers**:
  1. `editor.viewport` — clipped full-window viewport and native camera input target;
  2. `editor.background` — screen-space background fill;
  3. `editor.grid` — host-native adaptive world-space grid.
- There are no text elements, labels, accessible names, focusable controls, panels, toolbars, HUD, minimaps, inspectors, menus, overlays, presets, content placeholders, or `editor.content` layer.
- Window resizing updates the camera viewport and all three native layer sizes only; it is never persisted as view state.

Constants `VIEWPORT_KEY`, `BACKGROUND_KEY`, `GRID_KEY`, and `CONTENT_KEY` are defined in `view.rs`.

## Layers and input ordering

The root view is `viewport = col().key("editor.viewport").w_full().h_full().clip_rounded(0.0)` with three handlers attached: `.on_drag(on_drag)`, `.on_wheel(on_wheel)`, and `.on_magnify(on_magnify)`. Children are added in paint order:

1. **`editor.background`**: `el()` with `role("none")`, absolute at `(0, 0)`, sized to the camera viewport, filled with Rune's theme `bg` color (`tok::theme(cx.env().system_dark)`). It is screen-space and camera-independent.
2. **`editor.grid`**: `canvas(grid_shape(&camera, theme.separator, theme.control_off))`, `role("none")`, absolute at `(0, 0)`, sized to the viewport. It is world-aligned geometry projected into screen-space primitives, clipped by the viewport.
3. **`editor.content`** (only when `World` has mounted content): a host-owned layer inside the clipped viewport, above the grid, carrying the camera transform for healthy content. Its child is the cached script surface from `ContentUnit::view`.

The viewport itself is the native input target: drag, wheel, and magnify handlers run on it and drive the shared camera. Mounted content controls remain interactive above the grid (the proof press button is tested under camera transform). After building the view, `camera.flush_frame()` writes any coalesced continuous-input camera state (skipped while a drag is active; drag Up flushes).

## Camera native service

The camera is host-owned (`camera.rs`), independent of Rune and scripts, and works with no tool mounted. It is shared between native view/input and the `@app/camera` capability through `Rc<CameraHandle>`.

### State and transforms

- State: world center `(center_x, center_y)` in world units, `zoom`, and viewport size in logical points. Screen coordinates are viewport-local: `(0, 0)` top-left, `(viewport_width, viewport_height)` bottom-right.
- Defaults: center `(0, 0)`, zoom `1.0`. Zoom is clamped to `MIN_ZOOM = 0.1` .. `MAX_ZOOM = 8.0`. Non-finite inputs are ignored or sanitized; negative/non-finite viewport sizes become `0`.
- Types: `Camera`, immutable `CameraSnapshot`, shared `CameraHandle`, persisted `ViewState`, atomic-file `ViewStore`, and `Rect`.
- `world_to_screen(world) = (world - center) * zoom + viewport / 2`.
- `screen_to_world(screen) = (screen - viewport / 2) / zoom + center`.
- `visible_world_rect(padding)` returns the visible world rectangle expanded by `padding` screen points on every side.

### Commands and input conventions

- `pan_by_screen_delta(dx, dy)`: pan content by a screen-space delta; center moves to `center - (dx, dy) / zoom`.
- `zoom_at_screen(anchor, factor)`: multiply zoom by `factor` while keeping the world point under the viewport-local `anchor` fixed; clamp zoom; invalid factors are ignored and non-finite anchors fall back to viewport center.
- `fit_bounds(Rect, padding)`: center on bounds and fit them with screen-point padding; degenerate and invalid bounds are handled safely; zoom is clamped.
- `focus_point(point, zoom?)`: center on a world point with optional clamped zoom.
- `reset()`: center `(0, 0)`, zoom `1.0`.
- Public operations return whether state changed and tolerate invalid/non-finite input without panicking.

Native input conventions (`view.rs` handlers + pure math in `input.rs`):

- **Plain wheel pans**: wheel deltas pan content (`center - delta / zoom`); touchscreen two-finger pan also stays a pan.
- **Ctrl/Cmd + wheel zooms at the pointer**: only non-touch wheels with Cmd or Ctrl held and Alt/Option not held. Factor is `(1 + dy / 200).clamp(0.05, 20)`; positive `dy` zooms in. Alt/Option-modified Ctrl/Cmd wheel pans instead.
- **Magnify pinches zoom at the pointer**: factor `1 + delta` when valid and positive.
- **Primary drag pans**: capture the camera center on drag Down; move to `start_center - (dx, dy) / zoom`; a cancelled drag restores the start center; drag Up flushes persisted state.
- Changed gestures request immediate redraw (`tx.instant()`). The content layer uses no transition/spring animation, so the camera transform applies immediately.

### Persistence

- Default plain JSON path: `state/workspace-view.json` at the repository root; override with `HIPPOCOMPASS_STATE`.
- Schema version `1` encodes only `center` and `zoom`; viewport size is never persisted.
- Missing/unreadable/invalid files fall back to defaults (invalid contents/read errors are logged to stderr). Finite out-of-range zoom in a file is clamped. Saves write a sibling temp file, create parent directories, and rename into place.
- Discrete commands (`pan_by_screen_delta`, `zoom_at_screen`, `fit_bounds`, `focus_point`, `reset`; used by both host helpers and `@app/camera`) persist immediately. Continuous wheel/magnify/drag input sets a pending flag and coalesces writes to at most once per view build/gesture end, with explicit `shutdown` flush.
- Viewport changes are runtime-only and never persisted.

## Grid

The grid is host-native and camera-driven, owned by `grid.rs`:

- World-aligned lines sit at multiples of an adaptive world step, projected into viewport-local screen coordinates from the current camera snapshot.
- `BASE_WORLD_STEP = 16.0` world units; `world_step(zoom)` scales by powers of two to keep on-screen spacing within the configured bounds (`MIN_SCREEN_SPACING = 24.0`, `MAX_SCREEN_SPACING = 96.0` logical points).
- Every 4th line is major (`MAJOR_LINE_EVERY = 4`, including the world axes), colored with `theme.control_off`; minor lines use `theme.separator`.
- `grid_shape` builds screen-space `Shape` segments clipped to viewport bounds with constant screen-space thickness `LINE_WIDTH = 1.0` logical point, independent of zoom.
- Line generation is capped at `MAX_LINES_PER_AXIS = 512` per axis for pathological viewports. No script VM is involved.

## Content layer and screen-space error cards

- `editor.content` is **lazy**: it is added only when `World` has mounted content. With no tool, no layer and no VM exist.
- For healthy content, the layer is `absolute(0, 0)` at viewport size inside the clipped viewport, with camera transform: origin `(0, 0)`, scale `zoom`, offset `(viewport / 2 - center * zoom)`. It has `Transition::none()`, `Spring::NONE` motion, and instant scale/offset motion, so camera changes apply immediately.
- Camera-only changes update this wrapper immediately; the script surface is cached with `Script::render_fn`, so camera movement hits the surface memo without entering the VM.
- Framework error surfaces (compile/start failure, render-time throw, missing `render`) are rendered by `ContentUnit::view` as Rune's built-in error card based on the actual `Script::render_fn` result. When the surface is an error, the host omits the camera transform so the card stays in screen space and fits the viewport at any camera center/zoom. Healthy renders that merely log errors (e.g. `console.error`) stay world-space; there is no log-delta heuristic.
- No overlays are implemented. Background and grid are native infrastructure layers, and screen-space error cards are framework error surfaces within the content layer; any future panel/overlay/preset behavior must be explicit and opt-in.

## Local config files

The generic config store (`config.rs`) loads `config.json` at the repository root (override `HIPPOCOMPASS_CONFIG`), or `{}` with a warning if missing/invalid. `State::poll` scans it live; valid changes update the snapshot and notify mounted content, while invalid/unreadable changes keep the last good value and log once per distinct file text. The host does not interpret config keys; proof-specific keys are read only by `scripts/proof/init.js`. See [scripting.md](scripting.md) for the `@app/config` and `@app/camera` contracts.
