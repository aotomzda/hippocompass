# Architecture (Milestone 1)

This describes the implemented M1 host in `crates/host`, on `exp/thin-host`. It is a thin, generic native Rune host: native infrastructure and the native default wheel policy are always present, while script VMs are opt-in—mounted content exists only when a tool directory is explicitly selected, and direct input hook units exist only when an explicit hooks root is selected. By default there is no script VM at all.

## Ownership boundaries

- **Viewport owns runtime surface geometry:** `Viewport` (`viewport.rs`) holds only the logical-point surface size. It owns no content, layers, camera pose, or persisted state.
- **View and `World` own layers and content:** `World` (`world.rs`) owns the optional mounted content unit; `view.rs` composes the native background/grid/content layers and routes wheel input through `State::input.dispatch_wheel` (optional direct hooks first, native default when no hook consumes the event).
- **Native default wheel policy is authoritative:** `input::apply_wheel_default` / `input::wheel_zoom_factor` (`crates/host/src/input.rs`) implement the default workspace wheel policy (pan/zoom rules, clamps, non-finite sanitization). `InputPipeline::dispatch_wheel` (`input_hooks.rs`), invoked by `view::on_wheel`, runs any mounted hooks and then the native default inside `CameraHandle::with_continuous_input`. There is no disk-loaded controller VM, no `--workspace` source directory, and no duplicate native fallback.
- **Optional direct input hooks:** `InputPipeline` (`input_hooks.rs`) owns zero or more mounted hook units. `Paths.hooks == None` (the default) mounts nothing and never scans the filesystem. When a root is set, each immediate subdirectory is a hook unit with `hook.json` plus script sources (recursive snapshot rules; `hook.json` is part of the snapshot). Each unit is one invisible `Script` VM (`ScriptOptions::with_ui(false)`), separate from `World`, never rendering a layer or element, with only `@app/camera` and `@app/config` (`@app/input` is retired and never registered). Active hooks run in ascending priority then lexicographic id order on each raw ordered wheel event: the first truthy/handled `handleInput(event)` result stops the chain and skips the native default; all falsy results let the native default run once; a throw/timeout/invalid result consumes the event without running the native default or later hooks (camera mutations before the error remain; diagnostics are rate-limited). Hook sources are source-polled and hot-reloaded live with last-good retention. Only the `wheel` point is implemented now; the pipeline is generic for future points.
- **Camera service contributes transform and editor commands:** `Camera` (`camera.rs`) is low-level pose only (world center + zoom). `CameraHandle` is the camera service/controller: it shares the `Rc<Viewport>`, exposes the canonical `ViewTransform` over viewport + pose, applies editor policy commands (pan, zoom-at-cursor, fit, focus, reset), handles persistence and middle-button pan drag state, and provides a continuous-input scope that defers normally-immediate commands during input dispatch. It never owns content, layers, or viewport size.
- **One canonical transform:** `ViewTransform` (`viewport.rs`) is the single implementation of world<->viewport mapping and its exact inverse. Content placement, grid generation, visible-world queries, pointer/input mapping, and camera policy commands all go through it.

Implementation tier policy is defined in [promotion.md](promotion.md): PsychoScript is the default live tier for script-owned behavior and content, and promotion to native Rust is deliberate and evidence-driven. The model has been **applied to the workspace wheel policy** (2026-12-22): the native default is the single authoritative implementation, the retired controller is archived non-live under `scripts/archive/workspace-controller/` (never loaded, embedded, polled, watched, or used as a fallback), and the duplicate fallback was removed. Optional direct input hooks are explicit opt-in extensions, not a duplicate default policy.

## Native structure and runtime wiring

- `crates/host` builds library `hippocompass_host` and binary `hippocompass-host`. `main.rs` calls `run()` -> `rune::run(spec())`. The crate uses `#![forbid(unsafe_code)]`.
- `spec()` creates an `AppSpec<State>` titled `Hippocompass`, default size `960x640`, with:
  - `init`: `State::with_paths(Paths::from_env())`;
  - `view`: `view::view(state, cx)`;
  - `setup`: `State::attach_waker` (attaches the app waker to mounted content and input hook scripts and remembers it for later mounts);
  - `poll`: `State::poll(now, tx)`.
- `State` owns `paths: Paths`, shared runtime `viewport: Rc<Viewport>`, shared native camera service `camera: Rc<CameraHandle>`, host-owned `World`, direct input hook pipeline `input: InputPipeline`, logical `EditorScene`, shared `ConfigStore`, log buffer, waker, cached last camera pose (center/zoom from the canonical view transform), and a dirty flag. There is no workspace-controller field.
- Construction order in `State::with_paths_and_viewport`: load generic config tolerantly, create the runtime `Viewport`, load persisted camera view state into a `CameraHandle` sharing that viewport, create empty `World`, mount one `ContentUnit` only if `paths.tool` is set (construct/top-level, then optional `enter`, `ready`), construct `InputPipeline::new(paths.hooks, camera, config, logs)` (scans the hooks root once when set; `None` mounts nothing and scans nothing), then create `EditorScene::new(world.id())`.
- Module map:
  - `paths`: repository-root defaults, env overrides (`HIPPOCOMPASS_CONFIG`, `HIPPOCOMPASS_STATE`, `HIPPOCOMPASS_TOOL`, `HIPPOCOMPASS_HOOKS`), `--tool`/`--hooks` parsing (CLI wins env; empty ignored; `Paths.hooks` defaults to `None`);
  - `viewport`: `Viewport` runtime surface geometry, canonical `ViewTransform` + exact inverse, `LayerTransform`, `Rect`;
  - `camera`: low-level `Camera` pose, `CameraHandle` service/controller policy commands, `ViewState`/`ViewStore` persistence;
  - `input`: native default wheel policy (`apply_wheel_default`, `wheel_zoom_factor`, clamps), magnify zoom-factor math, middle-button pan drag facades;
  - `grid`: adaptive world-aligned grid geometry derived from `ViewTransform` and screen-space drawing;
  - `world`: `World`, `WorldId`, `EditorScene`, `WorldSpace` convention;
  - `config`: generic JSON config snapshot and tolerant live file scan;
  - `capabilities`: `@app/camera` and `@app/config` host modules/signals for mounted content and input hooks (`@app/input` retired);
  - `input_hooks`: optional direct input hook pipeline (hooks root scanning/manifest validation, invisible hook VMs, priority/id dispatch, raw wheel envelope, error/rate-limit handling, source polling/live reload, native default handoff);
  - `content`: mounted `ContentUnit`, source polling/hot reload, error cards, M1 lifecycle subset;
  - `view`: native Rune view, viewport sizing, layer/input wiring, wheel dispatch to `State::input.dispatch_wheel`;
  - `lib`: `State`, `spec`, `poll`.
- `State::poll` order:
  1. With content mounted: `ContentUnit::poll_script(now, tx)` reconciles framework-initiated reloads (e.g. error-card Reload), then calls `Script::poll(now, tx)` for due tasks/timers.
  2. Direct input hooks: `InputPipeline::poll(now, tx)` updates the frame clock and advances due hook script tasks/timers; idle unchanged polls never enter a hook VM. With `Paths.hooks == None` there are no units and no VM entries.
  3. Camera pose changes (input, `@app/camera`, or script timers) mark rendered state dirty.
  4. Scan the config file; a new valid document updates the snapshot, fires `config-changed` into mounted content and hook scripts that registered a listener (`Script::fire` skips VM entry when nothing is listening), and marks changed.
  5. With content mounted: poll the host-owned tool source watcher (`ContentUnit::poll_sources`), reloading only when `Sources` actually changed.
  6. Poll the host-owned hooks root/unit source watcher (`InputPipeline::poll_sources`); with `Paths.hooks == None` this is a no-op false with no filesystem scan. Successful content/hook/manifest reloads or hook set changes mark changed.
  7. Request a light 200 ms periodic wake (`content::WATCH_INTERVAL`) through `tx.wake_after` so a real window notices file edits while idle; an idle unchanged poll returns false and does not enter any script VM.
  - With no tool mounted, `World` stays empty and no content VM exists. With no hooks root selected, no hook VM exists and no hook directory is scanned; by default no script VM exists at all. The host still keeps the config snapshot current, drives the camera from the native wheel default, and arms the same periodic wake.

## World, EditorScene, and WorldSpace

- `WorldSpace` is **only a coordinate convention**: y-down, one world unit equals one logical point at zoom 1, fixed origin `(0, 0)` (`Y_DOWN = true`, `POINTS_PER_UNIT = 1.0`, `ORIGIN = [0.0, 0.0]`). It is not a container, coordinate frame, or scene node.
- `World` is the host-owned runtime record for world content. It has a stable `WorldId(u64)` (`World::FIRST_ID = WorldId(1)`) and an optional single mounted `ContentUnit`; with no content it is empty. `mount_content` replaces any existing unit (unmounting it), and `unmount_content` removes and unmounts it. `World` is not a scene node or transform. Input hook units are never stored in `World`.
- `EditorScene` is the logical editor scene. It stores only a `WorldId` reference to the host-owned `World` record, not the `World` itself and not a node. In M1, `state.scene.world() == state.world.id()`.
- `WorldSpace` supplies the coordinate meaning used by the camera transform, grid geometry, and content placement; there is no separate scene graph or transform hierarchy in M1.

## Empty workspace invariant

With no tool mounted (`Paths.tool == None`), or after content is unmounted:

- `World` stays empty; no `ContentUnit` or content VM is created.
- With no hooks root selected (`Paths.hooks == None`, the default), no hook unit or hook VM is created and no hook directory is scanned. By default there is **no script VM at all**.
- If an explicit hooks root is selected, its valid hook units run in invisible VMs separate from `World` (`with_ui(false)`, no render/lifecycle/hot-state contract or error card); they never emit a layer or element, so the view tree remains the three native layers.
- The view tree contains **exactly three keyed layers**:
  1. `editor.viewport` — clipped full-window viewport and native camera input target;
  2. `editor.background` — screen-space background fill;
  3. `editor.grid` — host-native adaptive world-space grid.
- There are no text elements, labels, accessible names, focusable controls, panels, toolbars, HUD, minimaps, inspectors, menus, overlays, presets, content placeholders, or `editor.content` layer.
- Native wheel input remains usable through `input::apply_wheel_default` (no controller startup/reload failure path or fallback needed). Hook errors/diagnostics are logged and follow the hook error rule (event consumed, no native default on top); the view still stays three native layers.
- Window resizing updates the runtime `Viewport` surface size and all three native layer sizes only; it never changes camera pose and is never persisted as view state.

Constants `VIEWPORT_KEY`, `BACKGROUND_KEY`, `GRID_KEY`, and `CONTENT_KEY` are defined in `view.rs`.

## Layers and input ordering

The root view is `viewport = col().key("editor.viewport").w_full().h_full().clip_rounded(0.0).pointer_buttons([PointerButton::Middle]).on_drag(on_drag).on_wheel(on_wheel).on_magnify(on_magnify)`: the viewport opts into the middle mouse button for `on_drag` (Rune's `El::pointer_buttons`; primary stays the default drag button, so `on_drag` also checks the gesture button). On each view build, `view.rs` sets `state.viewport.set_size(window_width, window_height)`, obtains `state.camera.view_transform()`, and uses the transform's sanitized viewport size for all layer sizing. Children are added in paint order:

1. **`editor.background`**: `el()` with `role("none")`, absolute at `(0, 0)`, sized to the viewport, filled with Rune's theme `bg` color (`tok::theme(cx.env().system_dark)`). It is screen-space and camera-independent.
2. **`editor.grid`**: `canvas(grid_shape(&transform, theme.separator, theme.control_off))`, `role("none")`, absolute at `(0, 0)`, sized to the viewport. It is world-aligned geometry derived from `ViewTransform` (visible rect + canonical projection) into screen-space primitives, clipped by the viewport.
3. **`editor.content`** (only when `World` has mounted content): a host-owned layer inside the clipped viewport, above the grid, carrying `transform.layer_transform()` for healthy content: origin `(0, 0)`, `scale = view_transform.zoom()`, `offset = view_transform.layer_transform().offset` (never recomputed in the view). Its child is the cached script surface from `ContentUnit::view`. Hook units are not here and add no layer.

The viewport itself is the native input target: middle-button pan drag, wheel, and magnify handlers run on it. The viewport opts into `PointerButton::Middle`; `view::on_drag` guards on `tx.button() == PointerButton::Middle`, `!drag.touch()`, and `drag.pointer_kind() == PointerKind::Mouse` (Rune's `Drag` exposes the pointer kind while the active button comes from `Tx::button()`), so only a mouse middle-button hold-drag pans. Primary drags are reserved for content/interaction, and right/secondary, other buttons, and touch/stylus/pen drags do not pan; a middle click without movement is a no-op. Middle-button pan drag and magnify remain native handlers driving the shared camera service directly. Wheel events go through `view::on_wheel`, which calls `state.input.dispatch_wheel(&state.camera, &event)`; `InputPipeline::dispatch_point` stamps the raw event (monotonic sequence, non-decreasing event time) and runs inside `camera.with_continuous_input(...)`:

- When active hooks for `"wheel"` exist (live, dispatchable, manifest includes the point), the pipeline builds one immutable JSON envelope and runs them synchronously in ascending `priority` then lexicographic `id` order:
  - Envelope: `schema: 1`, `point: "wheel"`, `sequence`, `time_ms`, raw `event` fields (`kind: "wheel"`, viewport-local `x`/`y`, `dx`/`dy`, `mods: { shift, alt, ctrl, cmd, logo }`, `touch`, `precise`, `notch`, `ticks`, `ticks_x`, `unrouted_dy`, `page`, `phase`, `cancelled`, `momentum`; non-finite numbers sanitized to 0), and an immutable `context` snapshot (`viewport`, `camera`, `visibleWorld`).
  - `handleInput(event)` results: a truthy/handled result (including `{ handled: true }`, non-zero finite numbers, non-empty strings, lists, or objects without a `handled` field) consumes the event and stops the chain, skipping the native default; `false`/`undefined`/`null`/`0`/empty string/`{ handled: false }` pass to the next hook; `{ handled }` must be boolean. If every hook passes, the native default runs once.
  - Errors: a query throw, timeout, invalid result (non-boolean `handled`, non-finite number, binary data), logs a rate-limited diagnostic (at most once per hook per 1000 ms of event time, including suppressed count), stops the hook chain, consumes the event, and never runs the native default on top; later hooks are not called. Camera mutations made before the error remain (direct model, no rollback/transaction) and are not double-applied.
  - Hook scripts may call `@app/camera` mutators directly; because the whole hook/default dispatch is inside `camera.with_continuous_input`, those commands defer persistence into the coalesced pending flag rather than writing immediately.
- When no hook consumes the event (no active hooks, or all passed), **native default policy** `input::apply_wheel_default` runs once:
  - ignore `cancelled` and zero-delta events; sanitize non-finite deltas to 0;
  - pan via `camera.pan_by_screen_delta(dx, dy)` for touch/precise scroll, Shift/Alt held, or horizontal-dominant deltas (`|dx| > |dy|`);
  - otherwise zoom at the cursor via `camera.zoom_at_screen([x, y], factor)` with `factor = clamp(exp(dy / 200), 0.05, 20)`, skipping factor 1; positive `dy` zooms in, negative zooms out, and the symmetric exponential mapping makes equal opposite deltas cancel instead of drifting;
  - the Rust camera service still clamps zoom to `0.1..=8.0` and owns anchor/state/persistence. Ctrl/Cmd plain vertical wheel follows the same zoom branch.
- If camera view state changed, the view requests `tx.instant()`; on `GesturePhase::Ended` it calls `camera.flush()`. Wheel input is always consumed and never adds visible nodes.

Pointer positions are mapped through the same canonical `ViewTransform`. Mounted content controls remain interactive above the grid (the proof press button is tested under camera transform). After building the view, `camera.flush_frame()` writes any coalesced continuous-input camera state (skipped while a middle-button pan drag is active; middle-button pan drag Up flushes).

## Viewport and camera service

The viewport is host-owned (`viewport.rs`), independent of Rune and scripts, and shared as `Rc<Viewport>` between `State`, the native view (which updates its size from the window), and the camera service. The camera service (`camera.rs`) is independent of Rune, `World`, content, and layers, and works with no tool or hooks mounted. It is shared between native view/input/capabilities and hook scripts through `Rc<CameraHandle>`.

### State, viewport, and canonical transform

- `Viewport`: runtime surface geometry in logical points; `new(width, height)`, `size()`, `width()`, `height()`, and interior-mutable `set_size(width, height) -> bool`. Non-finite or non-positive extents sanitize to `0`. It stores no content, layers, or camera pose and is never persisted.
- `Camera` (low-level pose): world center `(center_x, center_y)` in world units and `zoom`; defaults `(0, 0)` and `1.0`; zoom is clamped to `MIN_ZOOM = 0.1` .. `MAX_ZOOM = 8.0`. It has no viewport fields and no editor policy commands.
- `CameraHandle` (service/controller): owns `RefCell<Camera>`, `Rc<Viewport>`, optional `ViewStore`, deferred-persistence dirty flag, middle-button pan drag-active flag, and a continuous-input scope depth. Constructors: `CameraHandle::from_store(Option<ViewStore>, Rc<Viewport>)` and `CameraHandle::new(Camera, Option<ViewStore>, Rc<Viewport>)`. `with_continuous_input(f)` (crate-internal, nestable) treats even normally-immediate commands as deferred (`dirty`) while active; commands outside the scope remain immediate. Viewport resizing is done through `Viewport::set_size` and is never persisted or pushed into camera state.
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
- `apply_magnify`, `begin_drag`, `drag_to`, `end_drag`: continuous input entry points; `drag_to` uses the captured Down center, current zoom, and cumulative pointer delta through `Viewport`/`ViewTransform` delta math; cancelled middle-button pan drags restore the start center. `pan_by_screen_delta` and `zoom_at_screen` are normally immediate commands but defer while inside `with_continuous_input`.

Native input conventions (`view.rs` handlers + `input.rs` native default + `input_hooks.rs`; no duplicate camera policy math):

- **Wheel (native default, authoritative):** as described under [Layers and input ordering](#layers-and-input-ordering), `input::apply_wheel_default` pan/zoom rules run inside the continuous-input scope when no mounted hook consumes the event.
- **Optional direct input hooks:** `handleInput(event)` runs synchronously before the native default with the envelope/ordering/error/result rules above; direct `@app/camera` calls made by hooks are coalesced as continuous input. Hook units never render and never enter `World`.
- **Magnify pinches zoom at the pointer (native):** factor `1 + delta` when valid and positive (`magnify_zoom_factor`), deferred via `apply_magnify`.
- **Mouse middle-button hold-drag pans (native):** the viewport opts into `PointerButton::Middle` via `.pointer_buttons([PointerButton::Middle])`; `on_drag` returns early unless `tx.button() == PointerButton::Middle`, `!drag.touch()`, and `drag.pointer_kind() == PointerKind::Mouse` (Rune's `Drag` exposes the pointer kind while the active button comes from `Tx::button()`), so primary drags (reserved for content/interaction), right/secondary and other buttons, and touch/stylus/pen drags do not pan. Press (`Phase::Down`) captures the camera center (`begin_drag`); Move pans to `start_center - viewport_delta_to_world_delta(cumulative_dx, cumulative_dy)` at current zoom; a middle click without movement is a no-op; Rune holds pointer capture through pointer leave and cancel; a cancelled drag (including Escape) restores the start center on drag Up and flushes persisted state. `input::{drag_begin, drag_move, drag_end}` are thin facades over the service.
- Changed gestures request immediate redraw (`tx.instant()`). Wheel `Ended` and middle-button pan drag Up flush persisted state. The content layer uses no transition/spring animation, so the camera transform applies immediately.

### Persistence

- Default plain JSON path: `state/workspace-view.json` at the repository root; override with `HIPPOCOMPASS_STATE`.
- Schema version `1` encodes only `center` and `zoom`; viewport size is never persisted.
- Missing/unreadable/invalid files fall back to defaults (invalid contents/read errors are logged to stderr). Finite out-of-range zoom in a file is clamped. Saves write a sibling temp file, create parent directories, and rename into place.
- Discrete service commands (`pan_by_screen_delta`, `zoom_at_screen`, `fit_bounds`, `focus_point`, `reset`; used by host helpers and `@app/camera`) persist immediately when called outside input dispatch. During wheel input dispatch (`with_continuous_input` around hooks and the native default), hook `@app/camera` commands and the native default defer into the pending flag; continuous magnify/middle-button pan drag input also sets it. Pending writes coalesce to at most once per view build/gesture end (wheel `Ended` and middle-button pan drag Up flush), with explicit `shutdown` flush. Failed saves log errors and keep pending state dirty.
- Viewport resizing via `Viewport::set_size` is runtime-only and never persisted.

## Grid

The grid is host-native and camera-driven, owned by `grid.rs`:

- `grid_geometry(&ViewTransform)` / `grid_shape(&ViewTransform, minor, major)` take the canonical transform. Viewport extents, zoom/step, and visible world bounds come from the transform (`visible_world_rect(0.0)`), and line screen positions come from `world_to_viewport`; no projection arithmetic is duplicated in `grid.rs`.
- World-aligned lines sit at multiples of an adaptive world step. `BASE_WORLD_STEP = 16.0` world units; `world_step(zoom)` scales by powers of two to keep on-screen spacing within the configured bounds (`MIN_SCREEN_SPACING = 24.0`, `MAX_SCREEN_SPACING = 96.0` logical points).
- Every 4th line is major (`MAJOR_LINE_EVERY = 4`, including the world axes), colored with `theme.control_off`; minor lines use `theme.separator`.
- `grid_shape` builds screen-space `Shape` segments clipped to viewport bounds with constant screen-space thickness `LINE_WIDTH = 1.0` logical point, independent of zoom.
- Line generation is capped at `MAX_LINES_PER_AXIS = 512` per axis for pathological viewports. Zero/invalid viewports produce no lines and do not panic. Grid geometry is native and does not involve any script VM.

## Content layer and screen-space error cards

- `editor.content` is **lazy**: it is added only when `World` has mounted content. With no tool, no content layer and no content VM exist; optional hook units are separate, invisible, and never render a layer. By default no script VM exists.
- For healthy content, the layer is `absolute(0, 0)` at viewport size inside the clipped viewport, with the canonical layer transform: origin `(0, 0)`, scale `layer_transform.scale`, offset `layer_transform.offset`. It has `Transition::none()`, `Spring::NONE` motion, and instant scale/offset motion, so camera changes apply immediately.
- Camera-only changes update this wrapper immediately; the script surface is cached with `Script::render_fn`, so camera movement hits the surface memo without entering the VM.
- Framework error surfaces (compile/start failure, render-time throw, missing `render`) are rendered by `ContentUnit::view` as Rune's built-in error card based on the actual `Script::render_fn` result. When the surface is an error, the host omits the camera transform so the card stays in screen space and fits the viewport at any camera center/zoom. Healthy renders that merely log errors (e.g. `console.error`) stay world-space; there is no log-delta heuristic.
- No overlays are implemented. Background and grid are native infrastructure layers, and screen-space error cards are framework error surfaces within the content layer; any future panel/overlay/preset behavior must be explicit and opt-in.

## Local config files

The generic config store (`config.rs`) loads `config.json` at the repository root (override `HIPPOCOMPASS_CONFIG`), or `{}` with a warning if missing/invalid. `State::poll` scans it live; valid changes update the snapshot and fire `config-changed` into mounted content and input hook scripts that registered a listener (`Script::fire` returns false without VM entry when nothing listens), while invalid/unreadable changes keep the last good value and log once per distinct file text. The host does not interpret config keys; proof-specific keys are read only by `scripts/proof/init.js`. Keep live config files outside the tool directory and hook unit directories because `.json` files are part of their source snapshots. See [scripting.md](scripting.md) for the `@app/config` and `@app/camera` contracts.
