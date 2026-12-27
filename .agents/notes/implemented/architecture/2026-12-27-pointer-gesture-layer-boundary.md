---
status: implemented
category: architecture
topic: Pointer gesture recognition layer boundary
scope:
  - "src/input.blood"
  - "src/host.blood"
  - "src/main.blood"
  - "src/view.blood"
  - "src/draw_diag.blood"
decided: 2026-12-27
supersedes: []
superseded_by: []
---

# Pointer gesture recognition layer boundary

## Problem

Drag detection in `HostState` (`src/host.blood`) mixed raw screen-space pointer disambiguation with world-space tool execution: `handle_pointer_down_at` started `drawing.begin`, `camera.begin_drag`, and `move_stroke_id` immediately on raw `PointerDown`, `ink.draw` extended the active stroke on any 1 px move (bypassing `LONG_PRESS_CLICK_SLOP`), and `handle_hold_timer_at` / `handle_pointer_up_at` had to inspect `moved_past_slop` / `drew_distinct_sample` and cancel speculative 1-point strokes. Enforcing raw pointer disambiguation on a dedicated screen-space layer prevents per-tool slop leaks by design.

## Decision

Raw pointer disambiguation and world/tool execution are separated into two layers:

1. **Layer 1 — Screen-space pointer gesture recognizer (`src/input.blood`):**
   - `PointerGestureRecognizer` (`@derive(Copy, Eq, Show)`) owns `PointerPhase` (`Idle` → `Pending { button, start_screen, last_screen, hold_token }` → `Dragging { button, start_screen, last_screen }`) strictly in viewport logical pixels using `LONG_PRESS_CLICK_SLOP` (`6.0` logical px; see [host hold-left menu overlay](../feature/2026-12-23-host-hold-left-menu.md)), with zero access to `ViewTransform`, camera, scene, or drawing.
   - `on_down`, `on_move`, `on_up`, `on_cancel`, and `on_hold_timer` emit only resolved `PointerAction` values (`None`, `Click`, `Hold`, `DragBegin`, `DragMove`, `DragEnd`, and `DragSingle` for single-step Down→Up drags exceeding slop).
2. **Layer 2 — Host / tool / world dispatch (`src/host.blood`, `src/main.blood`, `src/view.blood`):**
   - `HostState` holds `pointer: PointerGestureRecognizer` and `active_drag: Option<ActiveDrag>` (`Draw`, `MoveStroke`, `Erase`, `Pan`), which exists only between `DragBegin` and `DragEnd`.
   - `handle_pointer_down_at`, `handle_pointer_move_at`, `handle_pointer_up_at`, `handle_pointer_cancel_at`, and `handle_hold_timer_at` feed raw events to `state.pointer` and dispatch exclusively through `dispatch_pointer_action` (`begin_active_drag`, `update_active_drag`, `end_active_drag`, `handle_click`, and hold-command execution).
   - Passive outside primary press menu-close runs on primary down without consuming the press. `src/main.blood` and `src/view.blood` route `PointerCancel` through `handle_pointer_cancel_at` / `handle_pointer_cancel` without inspecting internal gesture state.
3. **Verification (`src/input.blood`, `src/host.blood`, `src/draw_diag.blood`):**
   - Unit tests cover `PointerGestureRecognizer` state transitions (click, hold, sub-slop jitter, drag begin/move/end, cancel, `DragSingle`) and zoomed-out (`MIN_ZOOM = 0.1`) host click/hold/middle-pan/draw behavior.
   - `src/draw_diag.blood` integration test reflects stroke start at `DragBegin` (`completed_hits=1 completed_misses=2`).

## Alternatives considered

- **Gate each tool branch on `moved_past_slop` inside `HostState`** — strongest case: smaller diff and preserves `drawing.begin` on raw `PointerDown`. Rejected because it leaves raw pointer disambiguation mixed into `HostState`, retains speculative 1-point stroke cancellation in click/hold paths, and depends on every tool checking slop manually.
- **Scale `LONG_PRESS_CLICK_SLOP` in world coordinates** — strongest case: ties drag detection to world geometry. Rejected because drag vs. click/hold disambiguation is a physical viewport-space property (`6.0` logical px) and must remain zoom-invariant in screen space.

## Consequences

- **Benefit:** Raw pointer events and screen-space slop disambiguation are isolated in one pure recognizer (`src/input.blood`); Layer-2 world/tool handlers receive only resolved `Click`, `Hold`, and `Drag*` actions, eliminating speculative 1-point strokes and per-tool slop leaks by construction.
- **Cost / trade-off:** Intentional drags shorter than `6.0` logical screen pixels resolve as clicks, and `ink.draw` / `draw_diag` stroke start timestamps begin on `DragBegin` rather than raw `PointerDown`.
- **Verification:** `blood check .`, `blood lint .` (0 findings in `src/*.blood`), and `blood test 'hippocompass.' --engine native` (60/60) pass. Related: [active and completed ink LOD parity](../bug-fix/2026-12-27-active-completed-ink-lod-parity.md).
