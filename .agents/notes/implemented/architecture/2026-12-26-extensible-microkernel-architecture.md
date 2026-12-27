---
status: implemented
category: architecture
topic: Extensible microkernel Phase 1 — native command registry and unified input state machine
scope:
  - "src/bindings.blood"
  - "src/input.blood"
  - "src/tools.blood"
  - "src/host.blood"
  - "src/view.blood"
  - "src/config.blood"
  - "docs/architecture.md"
  - "docs/scripting.md"
  - "AGENTS.md"
decided: 2026-12-26
supersedes:
  - ".agents/notes/implemented/architecture/2026-12-25-host-click-selection.md"
  - ".agents/notes/implemented/architecture/2026-12-25-host-draw-operations.md"
superseded_by: []
---

# Extensible microkernel Phase 1 — native command registry and unified input state machine

## Problem

The host's input and tool handling is split across `src/bindings.blood`, `src/tools.blood`, and `src/host.blood`, with only a narrow `{primary, secondary, middle} × {click, drag}` binding namespace, hardcoded precedence, and no keyboard/chord/leader support. Extending triggers (chords, leader sequences, wheel modifiers, pinch, keyboard) or binding arbitrary commands currently requires editing host Blood code. This Phase 1 scope delivers the native foundation that later phases build on, while leaving multi-extension loading, overlays, and new host capabilities to separate follow-up scopes.

This note scopes **Phase 1 only**. Out of scope here (future scopes): multi-extension loader and `@app/commands`/`@app/slots` (Phase 2), screen overlay layer and 2D canvas primitives plus reference menus (Phase 3), and `@app/ink`/`@app/selection` capabilities plus retirement of `src/input_hooks.blood` and remaining `ToolLayer` glue (Phase 4). Legacy mechanisms are retired incrementally as those phases land, not in Phase 1.

## Decision

Implement, in native Blood, a unified Command Registry and a declarative Input State Machine/Keymap, and migrate all built-in actions onto commands:

- **Command Registry (`@app/commands`-shaped host service):** every built-in action (`camera.pan`, `camera.zoom`, `camera.reset`, `ink.draw`, `selection.select`, `menu.open`, etc.) shares one string command ID namespace. Commands have either an instant `run(ctx)` shape or a native-only continuous gesture lifecycle (`begin`/`update`/`end`/`cancel`) for hot paths (`ink.draw`, `camera.pan`, `camera.zoom`); script-registered commands use the instant shape only. Commands are generation-tagged and cleaned up on extension reload/failure rollback where applicable.
- **Unified Input State Machine & Keymap (`config.json`):** replace the narrow `input.bindings` click+drag namespace with a declarative trigger → command keymap handling mouse clicks/drags/holds, first-class `wheel`/modifier+`wheel`/`pinch` carrying `{ x, y, worldX, worldY, dx, dy, precise, phase }` in `ctx`, keyboard keys, modifier/key chords, and multi-step leader sequences with configurable `leaderTimeoutMs`. Includes `when` context guards combining built-in contexts (`canvas`, `overlay`, `selection`, `text`, `global`) with script-settable dynamic contexts via `@app/input.setContext(key, value)`, plus `Esc`/blur/timeout cancellation and gesture-scoped capture. Exposes read-only active leader-prefix state and matching completions via an `input.leader` change event.
- **Defaults preserved:** absent config keeps today's empty-workspace behavior (primary click selects, primary drag draws, primary hold opens menu, middle drag pans, wheel zooms/pans), with `Space` as the default leader/chord key. Invalid keymap snapshots retain the last accepted keymap with one bounded diagnostic per distinct invalid snapshot.
- **Wire keyboard events** in `src/view.blood` into the state machine.
- **Migrate all listed built-ins** (`ink.draw`, `camera.pan`, `camera.zoom`, `selection.select`, `menu.open`) onto commands using the upgraded keymap.

Phase 1 does not add multi-extension loading, overlays, new capabilities, or retire `src/input_hooks.blood`/hardcoded menu UI; those remain governed by later scopes. Existing host tests and verification gates (`blood check .`, `blood lint .`, `blood test 'hippocompass.' --engine native`) apply.

## Alternatives considered

- **Keep `input.bindings` and add a parallel keymap layer:** strongest case: avoids breaking existing config consumers. Rejected because two overlapping binding mechanisms reintroduce the coupling Phase 1 removes; the keymap replaces `input.bindings` directly while preserving defaults when absent.
- **Expose continuous gesture lifecycles to scripts:** strongest case: richer scriptable canvas gestures. Rejected for Phase 1 to keep zero PsychoScript calls per mousemove/frame; continuous gestures stay native-only, and overlays own open-overlay drag/flick tracking.
- **Fold Phases 2–4 into this scope:** strongest case: one coordinated landing. Rejected to keep the change bounded and reviewable; later phases depend on this foundation but are independent scopes.

## Consequences

- **Benefit:** one native input/command foundation with chords, leaders, wheel modifiers, and contexts; built-in actions become command-addressable; empty-workspace defaults unchanged.
- **Cost / trade-off:** substantial host input/command API surface and validation; `input.bindings` consumers migrate to the keymap schema; `AGENTS.md`/docs invariant language about reserved `input.bindings` must be amended mechanically at implementation. `src/input_hooks.blood`, hardcoded `draw_host_menu`, and split `ToolLayer` dispatch remain until their respective phases.
- **Supersedes:** replaces the `input.bindings` click/drag decisions in the host click-selection and host draw-operations notes with the unified keymap schema. Direct input hooks, tool-layer precedence, and host hold-left menu remain in force until later phases supersede them. (Mechanical doc alignment is authorized with this change but is performed by the executor at implementation, not by this planner.)
- **Verification:** standard host gates above; docs/changelog updated factually.
