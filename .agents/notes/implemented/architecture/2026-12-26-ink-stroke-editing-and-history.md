---
status: implemented
category: architecture
topic: Session ink stroke editing — selection, move, restyle, delete, eraser, and undo/redo history
scope:
  - "src/drawing.blood"
  - "src/tools.blood"
  - "src/host.blood"
  - "src/view.blood"
  - "src/script_bridge.blood"
  - "scripts/extensions/ink-editor/"
  - "docs/architecture.md"
  - "docs/scripting.md"
  - "AGENTS.md"
decided: 2026-12-26
supersedes: []
superseded_by: []
---

# Session ink stroke editing — selection, move, restyle, delete, eraser, and undo/redo history

## Problem

Hippocompass supports high-FPS native freehand drawing (`DrawingDocument` + 4-LOD tiled `InkPrimCache`) and basic `@app/ink` inspection/removal from Phase 4, but users cannot interactively edit drawn ink lines:

- Strokes cannot be selected, dragged to a new position, restyled (color/width), or deleted via keyboard/menu.
- There is no drag-to-erase gesture for sweeping across strokes.
- `DrawingDocument.undo()` only pops the last stroke without a full undo/redo history stack covering edits (move, restyle, delete, erase, clear).

Strokes and their tiled GPU caches live in native Blood for 60–120 fps smoothness with zero PsychoScript calls per mousemove/frame, while tool UX, mode switching, and menus belong in PsychoScript extensions via `@app/ink`, `@app/commands`, `@app/slots`, and `@app/overlays`.

## Decision

Implement a microkernel split where native Blood owns `DrawingDocument` mutations, undo/redo history, stroke selection outline, and continuous drag hot paths (`ink.move`, `ink.erase`), while `@app/ink` and an opt-in PsychoScript extension expose full editing UX:

- **Native `DrawingDocument` editing & bounded undo/redo history (`src/drawing.blood`):**
  - Track `selected_stroke: Option<u64> = .None` (session-only; cleared automatically if the selected stroke is deleted, undone, or cleared).
  - Track `mutated_revision: u64 = 0u64` bumped on in-place edits (`translate_stroke`, `restyle_stroke`) so `InkWorldCache` and `InkPrimCache` reliably rebuild even when stroke IDs and stroke counts stay unchanged.
  - Add atomic edit operations:
    - `select_stroke(id: Option<u64>) -> bool` and `selected_stroke_bounds() -> Option<Rect>`.
    - `translate_stroke(id: u64, dx: f32, dy: f32) -> bool` (finite deltas, shifts raw points, bumps `revision`, `completed_revision`, `mutated_revision`).
    - `restyle_stroke(id: u64, width: Option<f32>, color: Option<ui.Color>) -> bool` (validates/clamps width `[MIN_PEN_WIDTH, MAX_PEN_WIDTH]`, updates stroke style, bumps revisions).
  - Add a bounded session-only undo/redo stack (`MAX_INK_HISTORY = 128`) recording reversible `InkHistoryOp` records:
    - `CommitStroke { stroke }` (pushed on `finish()`),
    - `RemoveStroke { index, stroke }` (pushed on `remove_stroke` / delete / erase),
    - `TranslateStroke { id, dx, dy }` (pushed as a single entry when a move gesture commits, never per mousemove),
    - `RestyleStroke { id, before, after }`,
    - `ClearStrokes { strokes }`.
    - `undo() -> bool`, `redo() -> bool`, `can_undo() -> bool`, `can_redo() -> bool`; any new forward edit clears the redo stack.
- **Native commands & continuous hot-path gestures (`src/tools.blood`, `src/host.blood`, `src/view.blood`):**
  - Register built-in commands in `CommandRegistry`:
    - Instant: `ink.select`, `ink.delete`, `ink.restyle`, `ink.undo`, `ink.redo`, `ink.clear`.
    - Native continuous gestures (zero PsychoScript per mousemove):
      - `ink.move`: on pointer down, selects/captures the hit-tested (or already-selected) stroke; on move, translates it live in world space; on release, commits one `TranslateStroke` undo entry; on cancel, restores original position.
      - `ink.erase`: on pointer down and move, hit-tests strokes within an eraser radius and removes them immediately (pushing `RemoveStroke` undo entries).
  - Preserve empty-workspace defaults (`primary.click` → `selection.select`, `primary.drag` → `ink.draw`, `primary.hold` → `menu.open`, `middle.drag` → `camera.pan`, `wheel` → `camera.zoom`), and add default keyboard bindings `ctrl+z` → `ink.undo`, `ctrl+shift+z` → `ink.redo`, and `backspace` / `delete` (when `inkSelection`) → `ink.delete`.
  - Render the selected stroke's padded world bounds using the existing host-drawn non-interactive `editor.selection` outline in `src/view.blood` when a stroke is selected (and no Element is selected).
  - Sync `inkSelection` (`"true"` / `"false"`) in `HostState.sync_input_contexts`.
- **Expanded `@app/ink` capability (`src/script_bridge.blood`):**
  - Add `selected()`, `select(id | null)`, `translateStroke(id, dx, dy)`, `restyleStroke(id, { width?, color? })`, `redo()`, `canUndo()`, and `canRedo()` alongside existing `@app/ink` ops.
- **Opt-in reference PsychoScript extension (`scripts/extensions/ink-editor/init.js`):**
  - Opt-in (mounted via `--extensions scripts/extensions`, never loaded in empty workspace).
  - Contributes mode switches (Pen / Move / Erase via `@app/input.setContext("ink.mode", ...)`), stroke color/width restyle presets, Delete Selected, Undo, and Redo to `@app/slots` (`menu.hold`).

**Out of scope (deferred):** per-vertex/control-point path reshaping, multi-stroke marquee/lasso selection, persistent drawing files/save-load, and variable-width/pressure rendering.

## Alternatives considered

- **Move `DrawingDocument` into PsychoScript:** strongest case: 100% script-owned ink data. Rejected because 60–120 fps freehand drawing, 4-LOD RDP simplification, and `1024×1024` world-space tiling require native Blood with zero per-mousemove VM calls.
- **Record a history entry on every `PointerMove` during `ink.move`:** strongest case: simpler implementation. Rejected because a single drag would fill the 128-entry undo stack; coalescing one `TranslateStroke` entry on drag end gives clean single-step undo/redo.
- **Partial stroke splitting on erase:** strongest case: pixel-like partial erasing. Rejected for this scope to keep stroke IDs, history ops, and RDP caches simple and predictable; whole-stroke hit-test erasing covers the primary workflow cleanly.

## Consequences

- **Benefit:** users can select, move, restyle, delete, erase, and undo/redo ink strokes at full native speed, while extensions can customize modes, styles, menus, and keybindings entirely in PsychoScript.
- **Cost / trade-off:** `DrawingDocument` holds a bounded in-memory undo/redo stack (`<= 128` ops) and tracks `mutated_revision` for cache coherence; `PointerGesture` gains move/erase gesture fields.
- **Verification:** standard host gates (`blood check .`, `blood lint .`, `blood test 'hippocompass.' --engine native` + `--engine vm` pure tests for `DrawingDocument` editing/history and cache coherence), plus mechanical doc alignment in `AGENTS.md`, `docs/architecture.md`, `docs/scripting.md`, and `docs/changelog.md` at implementation time.
