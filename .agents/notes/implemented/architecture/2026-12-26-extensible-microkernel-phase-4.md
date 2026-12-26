---
status: implemented
category: architecture
topic: Extensible microkernel Phase 4 — @app/ink, @app/selection, and retirement of legacy input hooks and binding glue
scope:
  - "src/drawing.blood"
  - "src/selection.blood"
  - "src/script_bridge.blood"
  - "src/host.blood"
  - "src/paths.blood"
  - "src/bindings.blood"
  - "src/input_hooks.blood"
  - "docs/architecture.md"
  - "docs/scripting.md"
  - "AGENTS.md"
decided: 2026-12-26
supersedes:
  - ".agents/notes/implemented/architecture/2026-12-25-host-click-selection.md"
  - ".agents/notes/implemented/architecture/2026-12-25-host-draw-operations.md"
superseded_by: []
---

# Extensible microkernel Phase 4 — `@app/ink`, `@app/selection`, and retirement of legacy input hooks and binding glue

## Problem

Phases 1–3 ([Phase 1](../../implemented/architecture/2026-12-26-extensible-microkernel-architecture.md), [Phase 2](../../implemented/architecture/2026-12-26-extensible-microkernel-phase-2.md), [Phase 3](../../implemented/architecture/2026-12-26-extensible-microkernel-phase-3.md)) completed the native command registry, unified keymap/state machine, multi-extension loader, `@app/commands`, `@app/slots`, `@app/input`, `@app/overlays`, and 2D canvas primitives. Two final gaps remain before the microkernel foundation is self-contained:

- Extensions still cannot inspect or operate on session ink (e.g., set pen color/width, erase/hit-test a stroke, clear/undo last stroke) or query/mutate selection (`@app/selection`) without touching host Blood code.
- Legacy pre-microkernel input plumbing (`src/input_hooks.blood` / `--hooks` / `HIPPOCOMPASS_HOOKS` / `ScriptScope.Hook` and the redundant `HostState.bindings` field) still exists in parallel with the unified `input.keymap` + multi-extension loader, adding maintenance surface and duplicate code paths.

This note scopes **Phase 4** — the final phase of the 4-phase extensible microkernel plan.

## Decision

Expose narrow, plain-JSON `@app/ink` and `@app/selection` capabilities to content and extension VMs, and retire the superseded direct input hook pipeline and redundant `HostState.bindings` state:

- **`@app/ink` capability (`src/drawing.blood`, `src/script_bridge.blood`, `src/host.blood`):**
  - Expose narrow, plain-JSON operations over the session-only `DrawingDocument` to content and extension VMs (blocked in node VMs):
    - `getStyle()` / `setStyle({ width?, color? })` — reads/sets the host's active default pen style for subsequent `ink.draw` strokes (finite positive width clamped to safe bounds, validated hex color or `null` to reset to theme default).
    - `count()` / `list()` — returns read-only plain-JSON metadata (`[{ id, points, width, bounds }]`) for completed strokes (never raw mutable handles).
    - `hitTest(worldX, worldY, radius?)` — returns the topmost completed stroke ID whose geometry/bounds intersect `(worldX, worldY)` within `radius`, or `null`.
    - `removeStroke(id)` / `undo()` / `clear()` — mutates `DrawingDocument` cleanly, bumping `revision` and `completed_revision` so `InkWorldCache` and `InkPrimCache` stay coherent.
  - Continuous freehand drawing (`ink.draw`) remains 100% native Blood with zero PsychoScript calls per mousemove/frame; strokes remain session-only in memory (never written to durable `state/`).
- **`@app/selection` capability (`src/selection.blood`, `src/script_bridge.blood`, `src/host.blood`):**
  - Expose narrow, plain-JSON operations over `EditorSession.selected_node` and `focused_node` to content and extension VMs (blocked in node VMs):
    - `get()` — returns `{ selected: nodeId | null, focused: nodeId | null }`.
    - `select(nodeId | null)` / `focus(nodeId | null)` — updates selection/focus with visibility and ownership checks (fails closed on foreign/hidden/non-existent nodes).
    - `selectAt(worldX, worldY)` — runs host bounds-based Element hit-testing at `(worldX, worldY)` and updates selection, returning the selected `nodeId` or `null`.
    - `clear()` — clears `selected_node` and syncs `selection` context.
- **Retire `src/input_hooks.blood` and redundant `HostState.bindings` glue (`src/input_hooks.blood`, `src/paths.blood`, `src/host.blood`, `src/script_bridge.blood`, `src/bindings.blood`):**
  - Remove `src/input_hooks.blood`, `Paths.hooks` / `--hooks` / `HIPPOCOMPASS_HOOKS`, `HostState.hooks`, `ScriptScope.Hook`, and `hook_bridge_take`/`hook_bridge_return` (superseded by `input.keymap` modifier+wheel triggers + `@app/commands` + `--extensions`).
  - Remove redundant `HostState.bindings` (`InputBindingsState`) from `HostState` and `HostState.load`/`poll_watch_at`; `HostState.keymap` (`KeymapState`) is now the sole live input-binding state (retaining `parse_input_bindings` + `Keymap.from_legacy_bindings` inside `src/bindings.blood` for backwards-compatible config translation when `input.keymap` is absent).
  - Keep `ToolLayer` for `EditorSession`, `hold-menu` fallback, and existing `scripts/proof` `@app/tools` compatibility so existing proof content continues working without breaking changes.

No `fs`, `net`, `process`, or OpenCode capabilities are added (`psychoscript` remains `caps: []`). Existing host verification gates (`blood check .`, `blood lint .`, `blood test 'hippocompass.' --engine native` + `--engine vm` pure tests) apply.

## Alternatives considered

- **Keep `src/input_hooks.blood` indefinitely alongside `--extensions`:** strongest case: zero breaking change for any `--hooks` caller. Rejected because Phase 1–3 replaced every wheel-hook capability with `input.keymap` + `@app/commands` + `--extensions`, and keeping two separate VM pipelines violates the single-implementation rule in `AGENTS.md`.
- **Remove `@app/tools` and `ToolLayer` completely in Phase 4:** strongest case: maximum host simplification. Rejected because `scripts/proof` and existing tests rely on `@app/tools` (`session`, `selectNode`, `focusNode`, `register`) and `EditorSession`; keeping `ToolLayer` slim avoids breaking existing proof content while new extensions use `@app/commands`, `@app/selection`, and `@app/overlays`.
- **Expose per-point stroke mutation / streaming draw callbacks in `@app/ink`:** strongest case: enables scripted brush engines. Rejected to preserve zero PsychoScript calls per mousemove/frame and O(1) world-space `InkPrimCache` tiling.

## Consequences

- **Benefit:** completes the 4-phase extensible microkernel — extensions can build pens, erasers, selection tools, menus, and leader HUDs purely in PsychoScript while keeping all hot paths (drawing, panning, zooming, tiling, rendering) native Blood; removes ~450 lines of superseded hook/binding glue.
- **Cost / trade-off:** removes `--hooks` / `HIPPOCOMPASS_HOOKS` CLI/env flags (documented in `AGENTS.md`, `docs/architecture.md`, `docs/scripting.md`, and `docs/changelog.md`); `DrawingDocument` gains stroke removal/undo/clear + default pen style override state.
- **Verification:** standard host gates (`blood check .`, `blood lint .`, `blood test 'hippocompass.' --engine native` + `--engine vm` pure tests) and mechanical doc alignment at implementation time.
