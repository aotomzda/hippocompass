---
status: proposed
category: architecture
topic: Extensible microkernel architecture (commands, keymap/leader input, slots, overlays, multi-extension host)
scope:
  - "src/bindings.blood"
  - "src/input.blood"
  - "src/tools.blood"
  - "src/input_hooks.blood"
  - "src/content.blood"
  - "src/script_bridge.blood"
  - "src/host.blood"
  - "src/view.blood"
  - "src/paths.blood"
  - "docs/architecture.md"
  - "docs/scripting.md"
  - "AGENTS.md"
decided: null
supersedes: []
superseded_by: []
---

# Extensible microkernel architecture

## Problem

Today's Blood host splits input handling, tools, menus, and extensibility across four overlapping, partially closed mechanisms:

1. **Narrow mouse bindings (`src/bindings.blood`):** only `{primary, secondary, middle} × {click, drag} → {select, draw, none}`. There are no keyboard bindings, no chords (e.g. `space+primary.drag`), no leader sequences (e.g. `space c r`), and no `pan` or custom command targets.
2. **Closed tool and menu layer (`src/tools.blood`, `src/view.blood`):** hardcodes three native tools (`navigation`, `middle-pan`, `hold-menu`), a hardcoded 2-item placeholder menu (`draw_host_menu`), and a separate scripted-tool list where only `wheel` is wired into `dispatch_scripted_tool_event`.
3. **Separate wheel-only hook pipeline (`src/input_hooks.blood`):** mounts isolated invisible `--hooks` VMs restricted to `points: ["wheel"]` and `@app/camera` + `@app/config`, creating a second lifecycle/scanner/reload path separate from content tools.
4. **Hardcoded precedence and closed host services (`src/host.blood`, `src/view.blood`):** precedence between drawing, selection, middle-pan, and hold-menu is hardcoded; keyboard events are not forwarded in `src/view.blood`; scripts can render only world-space `Element`s (no screen-space overlays); `DrawingDocument` and `EditorSession` expose no capabilities or change events; and only one monolithic `--tool` directory can be mounted at a time.

Because triggers, actions, and menu UI are coupled together, extending the hold menu, replacing it with a radial ring/pie menu, or letting users bind arbitrary chords/leader sequences requires modifying host Blood code across multiple files.

## Proposed architecture: 5 orthogonal kernel primitives

Keep the Blood host as a thin, fast native microkernel owning heavy state, hot paths, and rendering, and build all user-facing features (menus, ring menus, toolbars, brush pickers, shortcuts, tools, cards) from five orthogonal primitives:

### 1. Unified Command Registry (`@app/commands`)

- Every action—built-in host actions (`camera.pan`, `camera.zoom`, `camera.reset`, `ink.draw`, `selection.select`, `menu.open`, etc.) and script-registered actions—shares one string command ID namespace.
- Commands declare one of two shapes:
  - **Instant command (`run(ctx)`):** runs once with optional plain-JSON args and event context (e.g. `{ command: "menu.open", args: { slot: "menu.hold" } }`). All script-registered `@app/commands.register` commands use this single instant handler shape, keeping the scripting API simple and zero-overhead on mousemove.
  - **Continuous gesture command (native Blood only):** `begin` / `update` / `end` / `cancel` lifecycle for built-in hot paths (`ink.draw`, `camera.pan`, `camera.zoom`), staying 100% compiled Blood with **zero PsychoScript calls per mousemove/frame**. Open overlay drag/flick interactions (such as the ring-menu hold → drag → release flick) are handled directly by the open overlay's pointer events in Primitive 4.
- Script-registered commands are generation-tagged and automatically cleaned up on extension reload or failure rollback.
- Scripts can invoke commands by ID (`commands.run(id, args)`) and list registered metadata (`commands.list()`).

### 2. Declarative Input State Machine & Keymap (`config.json`)

- One native Blood state machine replaces ad-hoc precedence checks across `bindings.blood`, `tools.blood`, and `host.blood`.
- Handles mouse clicks, drags, holds (configurable delay/slop), first-class `wheel` / modifier+`wheel` (e.g. `alt+wheel`, `shift+wheel`) / `pinch` triggers carrying `{ x, y, worldX, worldY, dx, dy, precise, phase }` in `ctx` (fully replacing the separate `--hooks` wheel pipeline in `src/input_hooks.blood`), keyboard keys, modifier/key chords (e.g. `space+primary.drag`, `ctrl+z`), and multi-step leader sequences (e.g. `space c r`, `space m h`) with configurable `leaderTimeoutMs`.
- Handles `Esc`, window blur, and timeout cancellation cleanly, plus gesture-scoped capture so releasing or canceling a chord/drag never strands host state.
- Supports `when` context guards combining built-in contexts (`canvas`, `overlay`, `selection`, `text`, `global`) with script-settable dynamic contexts via `@app/input.setContext(key, value)` (e.g. `mode = "draw" | "select" | "eraser"` matched by `"canvas && mode == 'eraser'"`, generation-cleaned on extension reload/unload) so canvas bindings never steal typing or overlay navigation and extensions can build custom Vim-like modes with zero host edits.
- Exposes read-only active leader-prefix state and matching completions (`input.leader` change event) so PsychoScript extensions can render `which-key` hints or ring-menu previews without polling.
- Preserves today's exact empty-workspace defaults when unconfigured (primary click selects, primary drag draws, primary hold opens menu, middle drag pans, wheel zooms/pans) with `Space` as the default leader/chord key (tap enters leader sequence; hold acts as chord modifier such as `space+primary.drag`). Replaces `input.bindings` directly and retains bounded diagnostics for invalid config snapshots (last accepted keymap remains live).

Example `config.json` snippet:

```json
{
  "input": {
    "leaderTimeoutMs": 600,
    "keymap": [
      { "trigger": "primary.click", "when": "canvas", "command": "selection.select" },
      { "trigger": "primary.drag", "when": "canvas", "command": "ink.draw" },
      { "trigger": "middle.drag", "when": "canvas", "command": "camera.pan" },
      { "trigger": "space+primary.drag", "when": "canvas", "command": "camera.pan" },
      { "trigger": "primary.hold", "when": "canvas", "command": "menu.open", "args": { "slot": "menu.hold" } },
      { "trigger": "space c r", "when": "canvas", "command": "camera.reset" },
      { "trigger": "space m h", "when": "canvas", "command": "menu.open", "args": { "slot": "menu.hold" } },
      { "trigger": "alt+wheel", "when": "canvas", "command": "ink.resizeBrush" },
      { "trigger": "primary.click", "when": "canvas && mode == 'eraser'", "command": "ink.eraseAt" },
      { "trigger": "escape", "when": "overlay", "command": "overlay.close" }
    ]
  }
}
```

### 3. Generic Contribution Slots (`@app/slots`)

- One small, generation-tagged key-value slot registry in the host—no hardcoded "hold menu item", "toolbar button", or "inspector panel" concepts in Blood.
- Any extension contributes plain-JSON descriptors to named slots (e.g. `menu.hold`, `menu.context`, `tool.modes`, `status.bar`) via `slots.contribute(slot, entry)`.
- Any UI extension reads ordered entries via `slots.list(slot)` and subscribes to `slots.changed`.
- Adding a feature to the hold menu becomes one script registering a command and contributing `{ command, label, icon?, order? }` to `"menu.hold"`. Replacing the list menu with a radial ring menu swaps only the UI extension handling `menu.open`—all existing contributions continue working unchanged.

### 4. Screen Overlay Layer & 2D Canvas Primitives (`@app/overlays` + `@rune/ui`)

- The host owns a generic screen-space / anchor-positioned overlay stack above `RootScene` `Element`s, ink, and selection outlines, including modal input capture and `Esc`/outside-press dismissal.
- Extensions render overlays using `@rune/ui` plus lightweight GPU-backed 2D canvas draw primitives (`line`, `quad`, `arc`/`wedge`, `circle`, `text`, and hit regions).
- List menus, radial ring/pie menus, `which-key` leader popups, command palettes, and custom selection gizmos all share this single surface contract.

### 5. Multi-Extension Loader & Host Service Capabilities

- Extend the single `--tool` unit loader into a `0..N` extension loader (**still `0` loaded by default**, preserving the empty-workspace invariant). Each extension runs in an isolated PsychoScript VM with generation-safe reload transactions and rollback on failure.
- Users can enable, disable, or swap individual extensions (e.g. swap `list-menu` for `ring-menu`) without touching other features.
- Keep heavy data and GPU rendering native in Blood (`InkPrimCache`, `CameraController`, `RootScene`, `EditorSession`), exposing narrow capabilities and change events to extensions:
  - Existing: `@app/camera`, `@app/config`, `@app/nodes`, `@app/signals`.
  - Added: `@app/ink` (active brush style, clear/undo/remove strokes, bounds/counts) and `@app/selection` (get/set/clear selected node, `selection.changed`).

## Integration with `RootScene` and node structure

- **Zero new `NodeKind`s:** keeps the closed 7-kind `NodeKind` (`RootScene`, `Camera`, `Background`, `Grid`, `Content`, `Controller`, `Element`). Replaces the singleton `HostState.content: Option<ContentUnit>` with `0..N` mounted `Content` children under `RootScene` (e.g. `editor.ext.<id>`), reusing Godot-style `enter`/`ready`/`exit` lifecycle and existing `(owner_content: NodeId, generation: u64)` ownership tags across `Element`s, `Controller`s, commands, slot contributions, and overlays:

  ```text
  RootScene (always present — strictly 2D world-space)
  ├── Camera                (native)
  ├── Background            (native; extensible via Controller)
  ├── Grid                  (native; extensible via Controller)
  ├── Content: proof        (extension VM → owns its 16 card Elements & intra-ext signals)
  ├── Content: ring-menu    (extension VM → renders overlay, reads "menu.hold" slot)
  └── Content: brush-tools  (extension VM → registers commands & "menu.hold" items)
  ```

- **Decoupled cross-extension boundaries:** `@app/nodes` and `@app/signals` stay scoped to each extension's own `Content` subtree; cross-extension interaction goes through `@app/commands` and `@app/slots`.
- **Host services and screen overlays stay above `RootScene`:** the Input State Machine/Keymap, Command Registry, Contribution Slot Registry, `DrawingDocument`, and `EditorSession` stay non-node host controllers/services. Screen overlays (`@app/overlays`: list menu, ring menu, `which-key`, command palette) render in the dedicated host overlay pass above `editor.ink` and `editor.selection`, supporting both screen and world-projected anchors while keeping `RootScene` strictly 2D world-space (no special cases in world click-selection, visibility culling, auto-pause, or ink z-order).

## Simplifications and retirements

Once the corresponding phases land:

- Remove hardcoded `draw_host_menu` and placeholder `MenuItem`s from `src/tools.blood` / `src/view.blood` (replaced by a swappable overlay extension).
- Retire the separate wheel-only `src/input_hooks.blood` pipeline and duplicate reload/scanner code.
- Collapse split native-vs-scripted `ToolLayer` dispatch into the unified Command + Input State Machine.
- Generalize narrow 2-verb `input.bindings` into the declarative keymap while keeping default behavior unchanged when absent.

## Alternatives considered

- **Expand `--hooks` into a raw `handleInput(event)` firehose for all pointer/key events:** rejected. Stateless hooks cannot safely own `Down → Move → Up/Cancel` gestures without stranding host strokes/pans, firing JS on uncaptured hover `PointerMove` wastes frame budget, and granting hooks scene/selection APIs duplicates `@app/tools` into two competing extension models.
- **Add separate host registries for menus, toolbars, shortcuts, and inspectors:** rejected. Hardcodes UI concepts into the thin host and scales poorly as users invent new UI surfaces.
- **Hardcode a native ring menu in Blood while keeping one monolithic `--tool`:** rejected. Violates the thin-host / PsychoScript-default live tier and prevents swapping or customizing menu presentation independently of features.

## Phased delivery plan

1. **Phase 1 — Native Command Registry + Unified Input State Machine:** wire keyboard events in `src/view.blood`, implement chords/leader sequences/timeouts/gesture capture/`when` contexts in native Blood, and migrate built-in actions (`ink.draw`, `camera.pan`, `camera.zoom`, `selection.select`, `menu.open`) onto commands using the upgraded `config.json` keymap (preserving today's defaults).
2. **Phase 2 — Multi-Extension Loader + `@app/commands` & `@app/slots`:** support loading `0..N` isolated extensions with generation-tagged command registration and slot contributions/change events.
3. **Phase 3 — Screen Overlay Layer + 2D Canvas Primitives:** replace hardcoded `draw_host_menu` with the host-managed overlay layer and `@rune/ui` canvas primitives, shipping reference List Menu and Ring/Pie Menu extensions reading the same `"menu.hold"` slot.
4. **Phase 4 — Host Service Capabilities & Legacy Retirement:** add narrow `@app/ink` and `@app/selection` capabilities/events, then retire `src/input_hooks.blood` and remaining split `ToolLayer` glue.

## Aligned decisions

1. **Keymap config schema:** replace `input.bindings` directly with the unified trigger → command schema (keeping current empty-workspace defaults when absent).
2. **Leader key default:** default `Space` (tap enters leader sequence; hold acts as chord modifier such as `space+primary.drag`).
3. **Multi-extension discovery:** load from an extensions directory (`--extensions DIR` / `HIPPOCOMPASS_EXTENSIONS` plus optional `config.json` enable/disable list), migrating `scripts/proof` into this layout in Phase 2.
4. **Ring menu interaction style (Phase 3):** support both click-to-pick slices and hold → drag toward slice → release (marking-menu flick).
5. **Script command handler shape:** instant handler `run(ctx)` only for `@app/commands.register` (native Blood owns continuous canvas gestures; overlays own open-overlay drag/flick tracking).
6. **Wheel/pinch extensibility:** fully replace `--hooks` (`src/input_hooks.blood`) with first-class `wheel` / modifier+`wheel` / `pinch` keymap triggers carrying `{ x, y, worldX, worldY, dx, dy, precise, phase }` in `ctx`.
7. **Script-owned modes / contexts:** expose `@app/input.setContext(key, value)` for custom `when` predicates in `config.json`.
