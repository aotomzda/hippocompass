# Input pipeline internals

Implementation details of the two-layer pointer gesture recognizer, unified keymap, and command dispatch (`src/input.blood`, `src/bindings.blood`, `src/tools.blood`, `src/host.blood`). For high-level contracts see [Architecture](../specs/architecture.md) and [Scripting](../specs/scripting.md).

## Layer 1: `PointerGestureRecognizer` (`src/input.blood`)

`PointerGestureRecognizer` operates strictly in logical viewport pixels with zero access to `ViewTransform`, camera, scene, or drawing.

- **Phases (`PointerPhase`):**
  - `Idle`: no button pressed; tracks `last_hover: Option<Vec2>`.
  - `Pending { button, start_screen, last_screen, hold_token }`: managed press within `LONG_PRESS_CLICK_SLOP` (`6.0` logical px in `src/tools.blood`); buffers up to `MAX_PENDING_SAMPLES = 32` sub-slop points.
  - `Dragging { button, start_screen, last_screen }`: managed drag after crossing `LONG_PRESS_CLICK_SLOP`.
  - `RawDragging { button, start_screen, last_screen }`: zero-slop raw drag entered directly on `on_down`.
- **Resolved actions (`PointerAction`):** `None`, `Click`, `Hold`, `RawMove { prev_screen, current_screen, dx, dy }`, `DragBegin`, `DragMove`, `DragEnd { cancelled }`, and `DragSingle` (single-step Down→Up exceeding slop without an intervening Move).
- **Transitions:**
  - `on_down(button, screen, lane: PointerLane, arm_hold: bool)`: `.Raw` enters `RawDragging` immediately and returns `(DragBegin, None)`; `.Managed` enters `Pending` and allocates a monotonic `hold_token` when `arm_hold` is true.
  - `on_move(screen, raw_move_active: bool)`: in `Idle`, emits `RawMove` immediately when `raw_move_active` is true (zero press required) and only updates `last_hover` when false; in `Pending`, buffers points until `hypot(dx, dy) > LONG_PRESS_CLICK_SLOP` then emits `DragBegin`; in `Dragging`/`RawDragging`, emits `DragMove`.
  - `on_up` / `on_cancel` / `on_hold_timer`: resolve to `Click`, `DragSingle`, `DragEnd`, `Hold`, or `None` and reset to `Idle`.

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
