---
status: implemented
category: architecture
topic: Extensible microkernel Phase 3 — screen overlay layer, 2D canvas primitives, and reference menus
scope:
  - "src/overlays.blood"
  - "src/node_runtime.blood"
  - "src/script_bridge.blood"
  - "src/host.blood"
  - "src/view.blood"
  - "src/extensions.blood"
  - "src/content.blood"
  - "scripts/extensions/"
  - "docs/architecture.md"
  - "docs/scripting.md"
  - "AGENTS.md"
decided: 2026-12-26
supersedes: []
superseded_by: []
---

# Extensible microkernel Phase 3 — screen overlay layer, 2D canvas primitives, and reference menus

## Problem

Phases 1 and 2 ([Phase 1](../../implemented/architecture/2026-12-26-extensible-microkernel-architecture.md), [Phase 2](../../implemented/architecture/2026-12-26-extensible-microkernel-phase-2.md)) established the native command registry, unified keymap/state machine, multi-extension loader, `@app/commands`, `@app/slots`, and narrow `@app/input` context/leader APIs. However, extensions still cannot render screen-space UI (menus, command palettes, leader-key hints, radial/pie pickers) or custom 2D vector geometry:

- Scripted surfaces only exist on world-space `Element` nodes (`UiSurfaceNode` with `Box` and `Text`), so they zoom/pan with the canvas and cannot act as viewport-pinned overlays.
- `@rune/ui` / `@hippo/ui` only exposes `box` and `text`, with no 2D canvas vector primitives (`line`, `quad`, `cubic`, `arc`, `ring`, `tri`).
- The host hold-left menu (`draw_host_menu` in `src/view.blood`) is still hardcoded native Blood UI with two placeholder items (`MENU_ITEM1_ACTION` / `MENU_ITEM2_ACTION`), rather than a PsychoScript extension reading `@app/slots` and `@app/commands`.

This note scopes **Phase 3 only**. Out of scope here (deferred to Phase 4): `@app/ink` and `@app/selection` capabilities, plus retiring `src/input_hooks.blood` and remaining legacy `ToolLayer` / `input.bindings` glue.

## Decision

Add a host-managed screen-space overlay layer (`@app/overlays`), extend `@rune/ui` / `@hippo/ui` with bounded 2D canvas vector primitives, and provide reference PsychoScript menu extensions built on `@app/slots`, `@app/commands`, and `@app/input`:

- **Screen-space overlay layer & `@app/overlays` capability (`src/overlays.blood`, `src/script_bridge.blood`, `src/host.blood`, `src/view.blood`):**
  - Add a host-owned, generation-tagged `OverlayRegistry` storing active screen-space overlays `{ id, owner_content, generation, anchor_x, anchor_y, modal, blocks_input, z_order, surface: Option<UiSurfaceNode> }`.
  - Expose `@app/overlays` to content and extension VMs (blocked in hook and node VM scopes):
    - `open(id, opts?)` / `close(id)` / `update(id, surfaceNode)` / `list()` — pure plain-JSON options and serialized `@rune/ui` trees (no handles); owner-scoped for update/close; automatically purged on extension/content reload commit, rollback, or unmount.
    - Interactive actions (`onPress` action IDs) on overlay surfaces route through `HostMsg.OverlayAction { owner_id, overlay_id, action_id }` into the owning VM at host boundaries, matching `ElementAction`.
  - **Rendering & empty-workspace invariant:** `host_draw` renders active overlays in a host-owned screen-space container (`editor.overlays`) above `editor.ink` and `editor.selection`, sorted by `(z_order, id)`. When no overlays are open, `editor.overlays` is omitted completely (preserving the empty-workspace invariant: zero default UI furniture).
  - **Context & cancellation integration:** `HostState.sync_input_contexts` sets `overlay = "true"` whenever any host menu or script overlay is open (disabling `canvas`-only bindings automatically). Pressing `escape` or clicking outside a modal overlay closes/notifies it cleanly; `blocks_input` prevents underlying canvas drags/clicks from firing through the overlay.
- **2D canvas vector primitives in `@rune/ui` / `@hippo/ui` (`src/node_runtime.blood`, `src/script_bridge.blood`, `src/view.blood`):**
  - Add `UiSurfaceKind.Canvas` carrying a bounded list of plain-data 2D vector primitives matching `pkg/ui`'s `ui.canvas.Ctx`: `line`, `quad` (quadratic Bézier), `cubic` (cubic Bézier), `arc`, `ring`, and `tri` (solid triangle, enabling filled circles/wedges/polygons), plus `w`/`h`/`pin`.
  - Expose `ui.canvas(props, prims)` (and helper constructors `ui.line`, `ui.arc`, `ui.ring`, `ui.quad`, `ui.cubic`, `ui.tri`) in `@rune/ui` / `@hippo/ui`, rendered through `emit_chunked_canvas` (`<= ui.canvas.CTX_STROKES` per chunk) in both screen-space overlays and world-space `Element` surfaces.
  - Strictly bounded per-canvas primitive cap (e.g. `MAX_SCRIPT_CANVAS_PRIMS = 512`) and finite-coordinate sanitization so malformed scripts cannot degrade host rendering.
- **Reference PsychoScript menus (`scripts/extensions/`):**
  - Provide opt-in reference PsychoScript extensions (never loaded by default; mounted via `--extensions scripts/extensions`):
    - **`hold-menu`:** registers/handles `menu.open` (or listens to slot `menu.hold`), reads `@app/slots.list("menu.hold", { filterWhen: true })`, renders a screen-space menu via `@app/overlays` + `@rune/ui` (including 2D canvas accents), and runs selected items via `@app/commands.run(item.command, item.args)`.
    - **`leader-hud`:** subscribes to `@app/input.onLeaderChange` and renders a minimal screen-space leader prefix + completions hint overlay while a leader sequence is active, closing automatically when the leader clears.
  - Native `draw_host_menu` remains as the empty-workspace fallback when no extension overrides `menu.open`, and is skipped when an extension owns an active overlay for `menu.open` (full removal of hardcoded `draw_host_menu` completes once a default/opt-in menu policy is finalized or in Phase 4).

No `fs`, `net`, `process`, or OpenCode capabilities are added (`psychoscript` remains `caps: []`). Existing host verification gates (`blood check .`, `blood lint .`, `blood test 'hippocompass.' --engine native`) apply; script-only reference extensions under `scripts/extensions/` follow the AGENTS.md testing boundary.

## Alternatives considered

- **Mount overlays as special `RootScene` nodes:** strongest case: reuses `RootScene` tree lifecycle. Rejected because `RootScene` is a world-space scene graph limited to 7 `NodeKind`s (`AGENTS.md` invariant); screen-space overlays are viewport-pinned host UI layers, not world-space scene nodes.
- **Add imperative canvas drawing calls across the VM boundary (`ctx.lineTo()` per call):** strongest case: familiar HTML5 Canvas API. Rejected because per-primitive VM↔host bridge calls add overhead and complicate candidate rollback; declarative `ui.canvas(props, prims)` submits a single bounded plain-JSON batch per surface update.
- **Delete `draw_host_menu` unconditionally in Phase 3:** strongest case: removes native menu code immediately. Rejected because empty-workspace mode (`--extensions` unset) currently guarantees hold-left menu behavior (`host state click selection, draw precedence, middle pan, and hold menu` test); keeping it as fallback until superseded avoids breaking empty-workspace defaults.

## Consequences

- **Benefit:** extensions can build rich screen-space menus, radial pickers, command palettes, and leader-key HUDs entirely in PsychoScript using `@app/overlays`, `@app/slots`, `@app/commands`, `@app/input`, and 2D canvas primitives—without recompiling the Blood host.
- **Cost / trade-off:** adds `OverlayRegistry`, `OverlayAction` dispatch, and `UiSurfaceKind.Canvas` serialization/rendering to `src/view.blood` and `src/script_bridge.blood`, plus a bounded primitive sanitization pass.
- **Follow-ups:** Phase 4 adds `@app/ink` and `@app/selection` capabilities and retires `src/input_hooks.blood` and remaining legacy `ToolLayer` / `input.bindings` glue.
- **Verification:** standard host gates (`blood check .`, `blood lint .`, `blood test 'hippocompass.' --engine native` + `--engine vm` pure tests) and mechanical doc alignment in `AGENTS.md`, `docs/architecture.md`, `docs/scripting.md`, and `docs/changelog.md` at implementation time.
