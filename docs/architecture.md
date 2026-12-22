# Architecture (Milestone 1)

This describes the implemented M1 host in `crates/host`, on `exp/thin-host`. It is a thin, generic native Rune host: native infrastructure is always present, a default invisible workspace-controller VM is always present (separate from `World`, never renders), and script content exists only when a tool directory is explicitly mounted.

## Ownership boundaries

- **Viewport owns runtime surface geometry:** `Viewport` (`viewport.rs`) holds only the logical-point surface size. It owns no content, layers, camera pose, or persisted state.
- **View and `World` own layers and content:** `World` (`world.rs`) owns the optional mounted content unit; `view.rs` composes the native background/grid/content layers and routes raw wheel input to the workspace controller (or its minimal native fallback).
- **Default workspace controller owns wheel policy:** `WorkspaceController` (`workspace.rs`) owns one disk-loaded, non-rendering `Script` VM (`ScriptOptions::with_ui(false)`), separate from `World`, with `@app/camera`, `@app/config`, and controller-only `@app/input`. It is loaded at startup from `paths.workspace` (default `scripts/workspace`, containing `init.js`; override `HIPPOCOMPASS_WORKSPACE` or `--workspace DIR`/`--workspace=DIR`, CLI wins over env), source-polled and hot-reloaded live. It has no render/lifecycle/hot-state exports or error card, never adds layers or elements, and remains invisible.
- **Camera service contributes transform and editor commands:** `Camera` (`camera.rs`) is low-level pose only (world center + zoom). `CameraHandle` is the camera service/controller: it shares the `Rc<Viewport>`, exposes the canonical `ViewTransform` over viewport + pose, applies editor policy commands (pan, zoom-at-cursor, fit, focus, reset), handles persistence/drag state, and provides a continuous-input scope that defers normally-immediate commands during input dispatch. It never owns content, layers, or viewport size.
- **One canonical transform:** `ViewTransform` (`viewport.rs`) is the single implementation of world<->viewport mapping and its exact inverse. Content placement, grid generation, visible-world queries, pointer/input mapping, and camera policy commands all go through it.

Implementation tier policy for script-owned behavior, including the default workspace controller, is defined in [promotion.md](promotion.md): PsychoScript is the default live tier and promotion to native Rust is deliberate and evidence-driven. That model is **not yet applied**: the disk-loaded, hot-reloaded controller (`scripts/workspace/init.js`) and the minimal native fallback (`view.rs`/`input.rs`) still coexist for workspace wheel policy.

## Native structure and runtime wiring

- `crates/host` builds library `hippocompass_host` and binary `hippocompass-host`. `main.rs` calls `run()` -> `rune::run(spec())`. The crate uses `#![forbid(unsafe_code)]`.
- `spec()` creates an `AppSpec<State>` titled `Hippocompass`, default size `960x640`, with:
  - `init`: `State::with_paths(Paths::from_env())`;
  - `view`: `view::view(state, cx)`;
  - `setup`: `State::attach_waker` (attaches the app waker to the workspace controller and mounted content and remembers it for later content mounts);
  - `poll`: `State::poll(now, tx)`.
- `State` owns `paths: Paths`, shared runtime `viewport: Rc<Viewport>`, shared native camera service `camera: Rc<CameraHandle>`, host-owned `World`, default invisible `workspace: WorkspaceController`, logical `EditorScene`, shared `ConfigStore`, log buffer, waker, cached last camera pose (center/zoom from the canonical view transform), and a dirty flag.
- Construction order in `State::with_paths_and_viewport`: load generic config tolerantly, create the runtime `Viewport`, load persisted camera view state into a `CameraHandle` sharing that viewport, construct the default `WorkspaceController::load` from `paths.workspace` (default `scripts/workspace`/`init.js`, loaded from disk at startup with live source polling; always, even with `paths.tool == None`), create empty `World`, mount one `ContentUnit` only if `paths.tool` is set (construct/top-level, then optional `enter`, `ready`), then create `EditorScene::new(world.id())`.
- Module map:
  - `paths`: repository-root defaults, env overrides, `--tool`/`--workspace` parsing;
  - `viewport`: `Viewport` runtime surface geometry, canonical `ViewTransform` + exact inverse, `LayerTransform`, `Rect`;
  - `camera`: low-level `Camera` pose, `CameraHandle` service/controller policy commands, `ViewState`/`ViewStore` persistence;
  - `input`: wheel/magnify zoom-factor math (wheel factor used only by the minimal native fallback) plus drag facades;
  - `grid`: adaptive world-aligned grid geometry derived from `ViewTransform` and screen-space drawing;
  - `world`: `World`, `WorldId`, `EditorScene`, `WorldSpace` convention;
  - `config`: generic JSON config snapshot and tolerant live file scan;
  - `capabilities`: `@app/camera` and `@app/config` host modules/signals for content, plus controller-only `@app/input`;
  - `workspace`: default invisible `WorkspaceController` (disk-loaded source from `paths.workspace`, source polling/live reload swapping VM/listener, `@app/input` delivery, startup/directory/reload/runtime error logging, config signal forwarding);
  - `content`: mounted `ContentUnit`, source polling/hot reload, error cards, M1 lifecycle subset;
  - `view`: native Rune view, viewport sizing, layer/input wiring, raw wheel payload + minimal native fallback;
  - `lib`: `State`, `spec`, `poll`.
- `State::poll` order:
  1. Poll the default workspace controller (`Script::poll(now, tx)`): due tasks/timers only; an idle controller never enters its VM.
  2. With content mounted: `ContentUnit::poll_script(now, tx)` reconciles framework-initiated reloads (e.g. error-card Reload), then calls `Script::poll(now, tx)` for due tasks/timers.
  3. Camera pose changes (input, `@app/camera`, or script timers) mark rendered state dirty even with no content mounted.
  4. Scan the config file; a new valid document updates the snapshot, fires `config-changed` into the workspace controller (skipped without a listener, so no VM entry for the default controller) and into mounted content, and marks changed.
  5. Poll host-owned script source watchers for the disk-loaded workspace controller and mounted content (reload only when `Sources` actually changed). A distinct controller snapshot compiles and swaps the VM/top-level listener live while preserving camera pose/state/view; a failed compile/swap logs `workspace controller reload failed for <dir>: ...` and keeps the last-good VM live without retrying until a distinct edit. Successful controller or content reloads mark changed; in-memory controllers constructed from explicit sources are a no-op here.
  6. Request a light 200 ms periodic wake (`content::WATCH_INTERVAL`) through `tx.wake_after` so a real window notices file edits while idle. Idle polls do not enter either VM.
  - With no tool mounted, `World` stays empty and no content VM exists, but the host still polls the invisible workspace controller, keeps the config snapshot current, and arms the same periodic wake.

## World, EditorScene, and WorldSpace

- `WorldSpace` is **only a coordinate convention**: y-down, one world unit equals one logical point at zoom 1, fixed origin `(0, 0)` (`Y_DOWN = true`, `POINTS_PER_UNIT = 1.0`, `ORIGIN = [0.0, 0.0]`). It is not a container, coordinate frame, or scene node.
- `World` is the host-owned runtime record for world content. It has a stable `WorldId(u64)` (`World::FIRST_ID = WorldId(1)`) and an optional single mounted `ContentUnit`; with no content it is empty. `mount_content` replaces any existing unit (unmounting it), and `unmount_content` removes and unmounts it. `World` is not a scene node or transform.
- `EditorScene` is the logical editor scene. It stores only a `WorldId` reference to the host-owned `World` record, not the `World` itself and not a node. In M1, `state.scene.world() == state.world.id()`.
- `WorldSpace` supplies the coordinate meaning used by the camera transform, grid geometry, and content placement; there is no separate scene graph or transform hierarchy in M1.

## Empty workspace invariant

With no tool mounted (`Paths::tool == None`), or after content is unmounted:

- `World` stays empty; no `ContentUnit` or content VM is created.
- One default invisible workspace-controller VM exists separately in `State::workspace` (never stored in `World`, `with_ui(false)`, no render/lifecycle/hot-state exports or error card). It is disk-loaded from `paths.workspace` (default `scripts/workspace/init.js`), source-polled/hot-reloaded live, owns default wheel input policy, and never emits a layer or element.
- The view tree contains **exactly three keyed layers**:
  1. `editor.viewport` — clipped full-window viewport and native camera input target;
  2. `editor.background` — screen-space background fill;
  3. `editor.grid` — host-native adaptive world-space grid.
- There are no text elements, labels, accessible names, focusable controls, panels, toolbars, HUD, minimaps, inspectors, menus, overlays, presets, content placeholders, or `editor.content` layer.
- A successful controller source reload swaps the VM/top-level listener live and preserves camera pose, persisted view state, and the native view; it has no lifecycle/hot-state calls and emits no error card. A reload compile/swap failure logs `workspace controller reload failed for <dir>: ...` and keeps the last-good VM/listener/policy live; the bad snapshot is recorded and not retried until a distinct source edit. An unreadable source directory logs once and keeps the old VM, and idle unchanged polls do not enter the controller VM.
- If the workspace controller's source directory is missing/unreadable at startup or initial compile/start fails, the directory read error is logged when applicable plus `workspace controller failed to start: ...`, `is_live()` is false, and a runtime listener throw is logged via `on_log` with `dispatch_input` reporting false. The view stays exactly three native layers (no error card for the controller) and the minimal native wheel fallback keeps input usable; a later readable valid source can recover live during source polling. The fallback runs only when dispatch failed and the camera pose is unchanged, so a listener that changed the camera before throwing is not double-applied.
- Window resizing updates the runtime `Viewport` surface size and all three native layer sizes only; it never changes camera pose and is never persisted as view state.

Constants `VIEWPORT_KEY`, `BACKGROUND_KEY`, `GRID_KEY`, and `CONTENT_KEY` are defined in `view.rs`.

## Layers and input ordering

The root view is `viewport = col().key("editor.viewport").w_full().h_full().clip_rounded(0.0)` with three handlers attached: `.on_drag(on_drag)`, `.on_wheel(on_wheel)`, and `.on_magnify(on_magnify)`. On each view build, `view.rs` sets `state.viewport.set_size(window_width, window_height)`, obtains `state.camera.view_transform()`, and uses the transform's sanitized viewport size for all layer sizing. Children are added in paint order:

1. **`editor.background`**: `el()` with `role("none")`, absolute at `(0, 0)`, sized to the viewport, filled with Rune's theme `bg` color (`tok::theme(cx.env().system_dark)`). It is screen-space and camera-independent.
2. **`editor.grid`**: `canvas(grid_shape(&transform, theme.separator, theme.control_off))`, `role("none")`, absolute at `(0, 0)`, sized to the viewport. It is world-aligned geometry derived from `ViewTransform` (visible rect + canonical projection) into screen-space primitives, clipped by the viewport.
3. **`editor.content`** (only when `World` has mounted content): a host-owned layer inside the clipped viewport, above the grid, carrying `transform.layer_transform()` for healthy content: origin `(0, 0)`, `scale = view_transform.zoom()`, `offset = view_transform.layer_transform().offset` (never recomputed in the view). Its child is the cached script surface from `ContentUnit::view`.

The viewport itself is the native input target: drag, wheel, and magnify handlers run on it. Drag (primary drag) and magnify remain native handlers driving the shared camera service directly. Wheel events are delivered as a raw payload (`kind: "wheel"`, viewport-local `x`/`y`, `dx`/`dy`, `mods: { shift, alt, ctrl, cmd, logo }`, `touch`, `precise`, `notch`, `phase`, `cancelled`, `momentum`; numeric fields finite JSON numbers) to the workspace controller's `@app/input` signal.

- The controller dispatch runs inside `camera.with_continuous_input(...)`, so `@app/camera` commands a script issues during input dispatch are deferred into the coalesced pending-persistence flag instead of writing immediately.
- If the controller is not live, has no input listener, or a listener throws synchronously (logged via `on_log`), `dispatch_input` returns false; the `@app/input` `Connect`/`Once` wrappers observe listener exceptions while `Script::fire` reports whether a listener ran. `view.rs` runs a minimal native fallback with the same default policy only when the camera pose is still unchanged since before dispatch: pan via direct `pan_by_screen_delta` for touch/precise/Shift/Alt/horizontal-dominant deltas, otherwise zoom at the cursor with `wheel_zoom_factor(dy)` via `zoom_at_screen`, also inside a continuous-input scope. A listener that returned normally (even after logging an error) is handled, and a listener that already mutated the camera before throwing does not get the fallback applied on top.
- If camera view state changed, the view requests `tx.instant()`; on `GesturePhase::Ended` it calls `camera.flush()`. Wheel input is always consumed and never adds visible nodes.

Pointer positions are mapped through the same canonical `ViewTransform`. Mounted content controls remain interactive above the grid (the proof press button is tested under camera transform). After building the view, `camera.flush_frame()` writes any coalesced continuous-input camera state (skipped while a drag is active; drag Up flushes).

## Viewport and camera service

The viewport is host-owned (`viewport.rs`), independent of Rune and scripts, and shared as `Rc<Viewport>` between `State`, the native view (which updates its size from the window), and the camera service. The camera service (`camera.rs`) is independent of Rune, `World`, content, and layers, and works with no tool mounted. It is shared between native view/input and the `@app/camera` capability through `Rc<CameraHandle>`.

### State, viewport, and canonical transform

- `Viewport`: runtime surface geometry in logical points; `new(width, height)`, `size()`, `width()`, `height()`, and interior-mutable `set_size(width, height) -> bool`. Non-finite or non-positive extents sanitize to `0`. It stores no content, layers, or camera pose and is never persisted.
- `Camera` (low-level pose): world center `(center_x, center_y)` in world units and `zoom`; defaults `(0, 0)` and `1.0`; zoom is clamped to `MIN_ZOOM = 0.1` .. `MAX_ZOOM = 8.0`. It has no viewport fields and no editor policy commands.
- `CameraHandle` (service/controller): owns `RefCell<Camera>`, `Rc<Viewport>`, optional `ViewStore`, deferred-persistence dirty flag, drag-active flag, and a continuous-input scope depth. Constructors: `CameraHandle::from_store(Option<ViewStore>, Rc<Viewport>)` and `CameraHandle::new(Camera, Option<ViewStore>, Rc<Viewport>)`. `with_continuous_input(f)` (crate-internal, nestable) treats even normally-immediate commands as deferred (`dirty`) while active; commands outside the scope remain immediate. Viewport resizing is done through `Viewport::set_size` and is never persisted or pushed into camera state.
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
- `apply_magnify`, `begin_drag`, `drag_to`, `end_drag`: continuous input entry points; `drag_to` uses the captured Down center, current zoom, and cumulative pointer delta through `Viewport`/`ViewTransform` delta math; cancelled drags restore the start center. `pan_by_screen_delta` and `zoom_at_screen` are normally immediate commands but defer while inside `with_continuous_input`.

Native input conventions (`view.rs` handlers + default script policy in `scripts/workspace/init.js`; no duplicate camera policy math):

- **Default wheel policy (script-owned):** the workspace controller ignores non-wheel, `cancelled`, and zero-delta events. It pans via `camera.panBy(dx, dy)` for touch/precise scroll, Shift/Alt held, or horizontal-dominant deltas (`|dx| > |dy|`). Otherwise it zooms at the cursor via `camera.zoomAt(x, y, factor)` with factor `clamp(exp(dy / 200), 0.05, 20)`; positive `dy` zooms in, negative zooms out, and the symmetric exponential mapping makes equal opposite deltas cancel instead of drifting. The Rust camera still clamps zoom to `0.1..=8.0` and handles anchor/state/persistence. Ctrl/Cmd plain vertical wheel follows the same zoom branch.
- **Minimal native fallback:** only when dispatch failed (controller not live, no listener, or the `@app/input` listener wrapper observed a listener throw) and dispatch left the camera pose unchanged, `view.rs` applies the same default wheel pan/zoom policy with direct `pan_by_screen_delta` / `zoom_at_screen` commands using `input::wheel_zoom_factor(dy)`, under `with_continuous_input` deferral. Logging an error from a normally returning listener does not trigger fallback, and a listener that mutated the camera before throwing is not double-applied. Controller errors are logged via `on_log` and never panic.
- **Magnify pinches zoom at the pointer (native):** factor `1 + delta` when valid and positive (`magnify_zoom_factor`), deferred via `apply_magnify`.
- **Primary drag pans (native):** capture the camera center on drag Down (`begin_drag`); move to `start_center - viewport_delta_to_world_delta(cumulative_dx, cumulative_dy)` at current zoom; a cancelled drag restores the start center; drag Up flushes persisted state. `input::{drag_begin, drag_move, drag_end}` are thin facades over the service.
- Changed gestures request immediate redraw (`tx.instant()`). Wheel `Ended` and drag Up flush persisted state. The content layer uses no transition/spring animation, so the camera transform applies immediately.

### Persistence

- Default plain JSON path: `state/workspace-view.json` at the repository root; override with `HIPPOCOMPASS_STATE`.
- Schema version `1` encodes only `center` and `zoom`; viewport size is never persisted.
- Missing/unreadable/invalid files fall back to defaults (invalid contents/read errors are logged to stderr). Finite out-of-range zoom in a file is clamped. Saves write a sibling temp file, create parent directories, and rename into place.
- Discrete service commands (`pan_by_screen_delta`, `zoom_at_screen`, `fit_bounds`, `focus_point`, `reset`; used by both host helpers and `@app/camera`) persist immediately when called outside input dispatch. During wheel input dispatch (`with_continuous_input`), controller `@app/camera` commands and the native fallback defer into the pending flag; continuous magnify/drag input also sets it. Pending writes coalesce to at most once per view build/gesture end (wheel `Ended` and drag Up flush), with explicit `shutdown` flush. Failed saves log errors and keep pending state dirty.
- Viewport resizing via `Viewport::set_size` is runtime-only and never persisted.

## Grid

The grid is host-native and camera-driven, owned by `grid.rs`:

- `grid_geometry(&ViewTransform)` / `grid_shape(&ViewTransform, minor, major)` take the canonical transform. Viewport extents, zoom/step, and visible world bounds come from the transform (`visible_world_rect(0.0)`), and line screen positions come from `world_to_viewport`; no projection arithmetic is duplicated in `grid.rs`.
- World-aligned lines sit at multiples of an adaptive world step. `BASE_WORLD_STEP = 16.0` world units; `world_step(zoom)` scales by powers of two to keep on-screen spacing within the configured bounds (`MIN_SCREEN_SPACING = 24.0`, `MAX_SCREEN_SPACING = 96.0` logical points).
- Every 4th line is major (`MAJOR_LINE_EVERY = 4`, including the world axes), colored with `theme.control_off`; minor lines use `theme.separator`.
- `grid_shape` builds screen-space `Shape` segments clipped to viewport bounds with constant screen-space thickness `LINE_WIDTH = 1.0` logical point, independent of zoom.
- Line generation is capped at `MAX_LINES_PER_AXIS = 512` per axis for pathological viewports. Zero/invalid viewports produce no lines and do not panic. Grid geometry is native and does not involve the content or workspace-controller VMs.

## Content layer and screen-space error cards

- `editor.content` is **lazy**: it is added only when `World` has mounted content. With no tool, no content layer and no content VM exist (the default invisible workspace controller is separate and never renders a layer).
- For healthy content, the layer is `absolute(0, 0)` at viewport size inside the clipped viewport, with the canonical layer transform: origin `(0, 0)`, scale `layer_transform.scale`, offset `layer_transform.offset`. It has `Transition::none()`, `Spring::NONE` motion, and instant scale/offset motion, so camera changes apply immediately.
- Camera-only changes update this wrapper immediately; the script surface is cached with `Script::render_fn`, so camera movement hits the surface memo without entering the VM.
- Framework error surfaces (compile/start failure, render-time throw, missing `render`) are rendered by `ContentUnit::view` as Rune's built-in error card based on the actual `Script::render_fn` result. When the surface is an error, the host omits the camera transform so the card stays in screen space and fits the viewport at any camera center/zoom. Healthy renders that merely log errors (e.g. `console.error`) stay world-space; there is no log-delta heuristic.
- No overlays are implemented. Background and grid are native infrastructure layers, and screen-space error cards are framework error surfaces within the content layer; any future panel/overlay/preset behavior must be explicit and opt-in.

## Local config files

The generic config store (`config.rs`) loads `config.json` at the repository root (override `HIPPOCOMPASS_CONFIG`), or `{}` with a warning if missing/invalid. `State::poll` scans it live; valid changes update the snapshot and fire `config-changed` into the workspace controller (skipped by `Script::fire` when it has no listener, as the default controller does not) and mounted content, while invalid/unreadable changes keep the last good value and log once per distinct file text. The host does not interpret config keys; proof-specific keys are read only by `scripts/proof/init.js`. See [scripting.md](scripting.md) for the `@app/config`, `@app/camera`, and `@app/input` contracts.