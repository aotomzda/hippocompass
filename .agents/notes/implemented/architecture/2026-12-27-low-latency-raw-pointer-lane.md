---
status: implemented
category: architecture
topic: Automatic on-the-fly raw and managed pointer lanes in Layer 1
scope:
  - "src/input.blood"
  - "src/bindings.blood"
  - "src/tools.blood"
  - "src/host.blood"
  - "src/script_bridge.blood"
decided: 2026-12-27
supersedes: []
superseded_by: []
---

# Automatic on-the-fly raw and managed pointer lanes in Layer 1

## Problem

In [pointer gesture recognition layer boundary](2026-12-27-pointer-gesture-layer-boundary.md), `PointerGestureRecognizer` (`src/input.blood`) routed every pointer press through `Pending` (`LONG_PRESS_CLICK_SLOP = 6.0` logical px), dropped sub-slop samples on managed drags, and ignored unpressed `PointerMove` events while `Idle`. Multi-tool scenes (such as a drawing board with a raw pen tool alongside a managed move/select tool) and unpressed continuous raw consumers (such as an FPS mini-game look) need automatic on-the-fly switching between raw and managed input at Layer 1 without breaking the Layer-1 / Layer-2 boundary.

## Decision

1. **Declarative pointer lane metadata & `pointer.move` trigger (`src/tools.blood`, `src/bindings.blood`, `src/script_bridge.blood`):**
   - `PointerLane` (`Managed` | `Raw`, `PointerLane.parse`) is carried on `CommandEntry.lane` (default `.Managed`) and optionally overridden per rule on `KeymapEntry.lane` via `"lane": "raw" | "managed"` in `input.keymap` (unknown/non-string values reject the keymap section).
   - `@app/commands.register(id, handler, opts?)` accepts optional `{ lane: "raw" | "managed" }` and registers through `CommandRegistry.register_script`.
   - `"pointer.move"` is supported as a context-guarded keymap trigger; when `"pointer.move"` dispatches to a script command, `HostState.execute_command_at_depth` passes plain JSON `{ x, y, dx, dy, worldX, worldY }` (no handles).
2. **Dual-lane Layer-1 recognizer with immediate unpressed raw move (`src/input.blood`):**
   - `PointerGestureRecognizer` tracks `last_hover: Option<Vec2>` and a bounded `pending_samples` buffer (`MAX_PENDING_SAMPLES = 32`).
   - **Unpressed raw move (`PointerAction.RawMove { prev_screen, current_screen, dx, dy }`):** while `Idle`, `on_move(screen, raw_move_active)` immediately emits `RawMove` when `raw_move_active` is true (zero button press required) and only updates `last_hover` when false.
   - **Press-initiated `Raw` lane (`PointerPhase.RawDragging`):** `on_down(button, screen, .Raw, arm_hold)` enters `RawDragging` immediately (0 px slop, no hold timer) and returns `DragBegin`.
   - **Press-initiated `Managed` lane (`PointerPhase.Pending` → `Click` / `Hold` / `Dragging`):** `on_down(button, screen, .Managed, arm_hold)` buffers sub-slop moves (drained via `take_pending_samples()` on `DragBegin` / `DragSingle` so small fast strokes preserve their initial curve).
3. **Automatic on-the-fly resolution (`src/host.blood`):**
   - On `handle_pointer_move_at`, when `state.pointer.phase is .Idle`, `HostState` checks whether `"pointer.move"` resolves to a registered command in the live keymap/context; context transitions toggle raw movement on the very next `PointerMove`.
   - On `handle_pointer_down_at`, `HostState` resolves `<button>.drag`, `<button>.click`, and `<button>.hold` in the live context and enters `.Raw` automatically when `effective_lane == .Raw` (`entry.lane ?? cmd_entry.lane`) or when `<button>.drag` is bound with no competing click/hold (e.g. default `middle.drag = camera.pan`); otherwise it enters `.Managed`.
   - `dispatch_pointer_action` consumes only resolved `PointerAction`s and replays buffered sub-slop samples into `ink.draw` on `DragBegin`.

## Alternatives considered

- **Evaluate raw vs. managed only on `PointerDown` (no `pointer.move` / `RawMove`)** — strongest case: simpler recognizer with no hover tracking. Rejected because continuous unpressed consumers (such as an FPS mini-game) need raw pointer deltas immediately on `PointerMove` without holding a button.
- **Global manual raw-mode toggle (`input.rawMode.toggle`)** — strongest case: no per-command/per-rule metadata. Rejected because multi-tool scenes should switch between raw and managed automatically from active context/bindings.
- **Expose an unconstrained raw pointer listener on `@app/input`** — strongest case: direct JS callback without keymap entries. Rejected because `@app/input` stays narrow and user-keymap-gated with `when` guards and `escape`/`blur` safety.

## Consequences

- **Benefit:** Press-based raw tools (e.g. pen vs. managed move/select), uncompeted drag buttons (`middle.drag`), and unpressed continuous raw consumers (e.g. FPS look via `pointer.move`) switch between raw and managed automatically on the fly, with zero overhead when inactive and preserved sub-slop curves on managed drags.
- **Cost / trade-off:** OS-level cursor/pointer lock past viewport edges is not yet exposed by `pkg/ui` `v0.0.24`; `PointerGestureRecognizer` is move-only due to its bounded pending-sample buffer.
- **Verification:** `blood check .`, `blood lint .` (0 findings in `src/*.blood`), and `blood test 'hippocompass.' --engine native` (62/62) pass. Related: [active-ink fast path](2026-12-27-active-ink-fast-path.md).
