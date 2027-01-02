# Input pipeline internals

Implementation details of the two-layer pointer gesture recognizer, unified keymap, and command dispatch (`src/input.blood`, `src/bindings.blood`, `src/tools.blood`, `src/host.blood`). For high-level contracts see [Architecture](../specs/architecture.md) and [Scripting](../specs/scripting.md).

## Layer 1: `PointerGestureRecognizer` (`src/input.blood`)

`PointerGestureRecognizer` operates strictly in logical viewport pixels with zero access to `ViewTransform`, camera, scene, or drawing.

- **Phases (`PointerPhase`):**
  - `Idle`: no button pressed; tracks `last_hover: Option<Vec2>`.
  - `Pending { button, start_screen, last_screen, hold_token }`: managed press within `LONG_PRESS_CLICK_SLOP` (`6.0` logical px in `src/tools.blood`); buffers up to `MAX_PENDING_SAMPLES = 32` sub-slop points.
  - `Dragging { button, start_screen, last_screen }`: managed drag after crossing `LONG_PRESS_CLICK_SLOP`.
  - `RawDragging { button, start_screen, last_screen }`: zero-slop raw drag entered directly on `on_down`.
- **Resolved actions (`PointerAction`):** `None`, `Click`, `DoubleClick`, `Hold`, `RawMove { prev_screen, current_screen, dx, dy }`, `DragBegin`, `DragMove`, `DragEnd { cancelled }`, and `DragSingle` (single-step Down→Up exceeding slop without an intervening Move).
- **Transitions:**
  - `on_down(button, screen, lane: PointerLane, arm_hold: bool)`: `.Raw` enters `RawDragging` immediately and returns `(DragBegin, None)`; `.Managed` enters `Pending` and allocates a monotonic `hold_token` when `arm_hold` is true.
  - `on_move(screen, raw_move_active: bool)`: in `Idle`, emits `RawMove` immediately when `raw_move_active` is true (zero press required) and only updates `last_hover` when false; in `Pending`, buffers points until `hypot(dx, dy) > LONG_PRESS_CLICK_SLOP` then emits `DragBegin`; in `Dragging`/`RawDragging`, emits `DragMove`.
  - `on_up_at` / `on_up` / `on_cancel` / `on_hold_timer`: resolve to `Click`, `DoubleClick` (same button within `DOUBLE_CLICK_MAX_INTERVAL_MS = 380` ms and `DOUBLE_CLICK_MAX_DIST_PX = 8.0` px; clears pending click on match, drag, hold, or cancel), `DragSingle`, `DragEnd`, `Hold`, or `None` and reset to `Idle`.

## Automatic on-the-fly lane selection (`src/host.blood`)

- **`PointerLane` (`Managed` | `Raw`):** declared on `CommandEntry.lane` (default `.Managed`, configurable via `@app/commands.register(id, handler, { lane })`) and optionally overridden per rule on `KeymapEntry.lane` (`"lane": "raw" | "managed"`).
- **On `handle_pointer_down_at`:** resolves `<button>.drag`, `<button>.click`, and `<button>.hold` (gated by `HOLD_MENU_TOOL`) in the live context. Enters `PointerLane.Raw` automatically if `(entry.lane ?? cmd_entry.lane) == .Raw`, **or** if `<button>.drag` is bound with no competing click or hold (e.g. default `middle.drag = camera.pan`). Otherwise enters `PointerLane.Managed`. (`PointerLane` applies to button `.drag` triggers; `"pointer.move"` is always immediate while `Idle`.)
- **On `handle_pointer_move_at`:** when `pointer.phase is .Idle`, short-circuits immediately when `!keymap.index.has_pointer_move`; otherwise checks `resolve_trigger_indexed` for `"pointer.move"` in the live context (`config.json` `input.keymap` + `CommandRegistry`). Toggling a context key activates or deactivates `RawMove` on the very next `PointerMove`.

## Layer 2: `HostState` dispatch (`src/host.blood`)

- `dispatch_pointer_action` consumes only resolved `PointerAction`s. `HostState.active_drag: Option<ActiveDrag>` (`Draw`, `MoveStroke { id, total_dx, total_dy }`, `Erase`, `Pan`) exists strictly between `DragBegin` and `DragEnd`.
- On `DragBegin` for `CMD_INK_DRAW`, `begin_active_drag` drains `pointer.take_pending_samples()` and replays them into `DrawingDocument.extend_d` (via `vt.viewport_to_world_d`) so managed shared buttons preserve the initial curve of small fast strokes.
- When `"pointer.move"` invokes a script command, `execute_command_at_depth` passes plain JSON `{"x":..,"y":..,"dx":..,"dy":..,"worldX":..,"worldY":..}` (bounded by `MAX_COMMAND_RUN_DEPTH = 8`).

## Keymap & `InputStateMachine` (`src/bindings.blood`, `src/input.blood`)

- `parse_keymap` parses `input.keymap` (or translates legacy `input.bindings` when `input.keymap` is absent); invalid sections are rejected wholesale with bounded diagnostics (`MAX_LOGGED_INVALID_BINDINGS`).
- `KeymapState` builds a `KeymapIndex` (`by_trigger: Map<str, Vec<u64>>`, pre-parsed `WhenAtom` guards, and `has_pointer_move: bool`) whenever config changes; `InputStateMachine.resolve_trigger_indexed` evaluates guards with zero string allocations.
- `InputStateMachine` stores contexts in `Map<str, str>` (ignoring no-op writes), evaluates `when` boolean expressions (`&&`, `!`, `==`, `!=`) against reserved host contexts (`canvas`, `overlay`, `selection`, `inkSelection`, `text`, `global`) and script-owned dynamic contexts, tracks multi-step leader prefixes (`leaderTimeoutMs` default `600` ms, cleared on `escape`/`blur`/timeout), and publishes read-only `LeaderState` completions.

## Smooth wheel zoom animation (`src/host.blood`, `src/view.blood`, `src/main.blood`)

- Desktop `.Wheel` events enter `HostState.handle_wheel_full(..., .Smooth)`; synchronous callers use `handle_wheel` or `handle_wheel_full(..., .Immediate)`.
- Discrete vertical wheel zoom accumulates additive `remaining_d_log` in `HostState.zoom_anim: SmoothZoomAnim` using snappy, scroll-velocity-adaptive exponential ease-out (`SMOOTH_ZOOM_TAU_SLOW_S = 0.040` down to `SMOOTH_ZOOM_TAU_FAST_S = 0.016` driven by measured `scroll_speed` within `SMOOTH_ZOOM_BURST_WINDOW_MS = 300` ms and queued `remaining_d_log`; clamped `dt` in `[1, 50]` ms; settle epsilon `0.001`). The first sub-step runs immediately on the wheel event, same-direction clicks accumulate, opposite-direction clicks replace the opposing residual, and the final residual snaps exactly for zero drift.
- Each step executes `zoom_infinite_at_screen` + `auto_rebase` + `auto_portal_rebase`, keeping the cursor anchor invariant across `2^20` telescoping `SpaceFrame` hops and `WorldPortal` hops.
- `src/main.blood` drives active easing via a dedicated `HostMsg.ZoomTick` at `SMOOTH_ZOOM_TICK_MS = 8` ms (independent of `FrameTick` and `units.is_empty()`), and `HostState.poll_frame` also steps `step_smooth_zoom` before its `units.is_empty()` early return. Camera persistence (`flush_camera(false)`) is deferred until `zoom_anim.active` clears.
- Conflicting camera transitions (pan/pan-wheel, `CMD_CAMERA_{PAN,ZOOM,ZOOM_TO_FIT,ZOOM_TO_SELECTION,JUMP_TO_PARENT,ENTER_FRAME}`, `reset_to_root_space`, `switch_world`, scripted wheel claims, and `@app/camera.zoomAt`) cancel active smooth zoom; `switch_world_internal` preserves it across portal hops.
