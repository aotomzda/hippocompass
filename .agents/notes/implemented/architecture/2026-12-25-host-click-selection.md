---
status: implemented
category: architecture
topic: host click selection and bindings
scope:
  - "crates/host/src/bindings.rs"
  - "crates/host/src/selection.rs"
  - "crates/host/src/lib.rs"
  - "crates/host/src/view.rs"
  - "crates/host/tests/**"
  - "docs/architecture.md"
  - "docs/scripting.md"
  - "docs/changelog.md"
  - "docs/roadmap.md"
  - "AGENTS.md"
decided: 2026-12-25
supersedes: []
superseded_by: []
---

# Host click selection and bindings

## Problem

The user wants clicking a non-clickable scene node to select it, with a visible host highlight, before coding-agent wiring. Clicks on the grid or background do nothing and leave selection unchanged. Selection must not be hardcoded to the left button: the user must be able to change which mouse-button click selects through `config.json` now, including the middle button. Freehand hold-and-move drawing is a separate scope pending [Excalidraw drawing research](../../proposed/architecture/2026-12-25-host-draw-operations.md) and is not part of this decision.

Constraints: the host never inspects a Rune `El`, so node hit-testing uses content-supplied Element `bounds` ([generic Element scene node](../../implemented/architecture/2026-12-24-generic-element-node.md)); Rune UI controls must keep their clicks; middle drag remains the only native pan ([middle-button-only pan](../../implemented/architecture/2026-12-22-middle-button-only-pan.md)); and general selection/focus auto-pruning on host node detach stays deferred. This decision amends only the "host does not interpret config keys" clause of [thin native host boundary](../../implemented/architecture/2026-12-22-thin-native-host-boundary.md); its other boundaries remain.

## Decision

**Selection operation.** `State::select_at(world_point)` hit-tests `RootScene` in paint order and updates the existing `EditorSession.selected_node` to the last (topmost; a nested child wins over its ancestor) visible, non-render-culled `Element` whose finite envelope `bounds` contains the point. Missing bounds, non-Element nodes, and misses leave selection unchanged. `Background`, `Grid`, `Content`, `Controller`, `Camera`, and `RootScene` are never targets; single-node selection only, with no pick flags, box select, or focus change. The `@app/tools.session()` and `selectNode` contract is unchanged and reflects click selections. Rune resolves press targets before the viewport sees a click, so clickable Rune controls keep their presses and never select; the host select operation runs only for unclaimed viewport clicks.

**Selection feedback.** A host-drawn, non-interactive outline surrounds the current `bounds` of the selected Element, including selections set through `@app/tools`. It appears only while the selected node is a currently selectable Element. Hiding or off-screen render-culling does not clear selection and only hides the outline until it is eligible again. Existing validation and generation-cleanup pruning are unchanged; no general auto-prune on host node removal is added, and an absent target has no outline. The outline has no press/hover handlers and does not block Rune hit-testing.

**Click binds through `config.json`.** The host reserves one config namespace, `input.bindings`; all other keys remain opaque, and the full raw JSON still reaches scripts through the existing config snapshot and `config-changed` delivery. This increment recognizes only the `click` gesture:

```json
{
  "input": {
    "bindings": {
      "primary": { "click": "select" },
      "secondary": { "click": "none" },
      "middle": { "click": "none" }
    }
  }
}
```

- Bindable buttons are `primary`, `secondary`, and `middle`. Under `click`, the only accepted operations are `select` and `none`. `drag` entries and a `draw` operation belong to the pending drawing scope and are not accepted here.
- When `input.bindings` is absent, built-in defaults apply: primary click selects; secondary and middle clicks do nothing. When present, the map replaces defaults in full; omitted buttons or `click` values mean `none`. The same operation may be bound to more than one button's click, but one button's click maps to one operation. An empty map unbinds all clicks; removing `input.bindings` restores defaults.
- Unknown buttons/operations/keys, wrong JSON types, or invalid operations invalidate the whole binding section. It is rejected without changing the last accepted bindings (built-in defaults before any accepted config), logs a bounded diagnostic per distinct invalid snapshot, and never blocks the raw valid config from reaching scripts. Missing or invalid whole config files keep today's fallback behavior.
- Valid config changes are applied during the existing config poll and affect the next click. The repository `config.json` is unchanged; built-in defaults cover it, and `docs/architecture.md` documents the schema.

**Middle-button click versus pan.** A bound middle click selects only when Rune resolves it as a click without drag. Native mouse middle-button drag still captures and pans exactly as before; a middle drag never triggers click selection, and a middle click without movement starts no pan. This scope adds no drag bindings, so no action competes with native pan.

**Precedence.** Host menu and Rune content controls claim presses first. An unclaimed viewport click runs the bound `select` operation, if any. No scripted-click contract is added; hooks remain wheel-only; scripted tools, tool captures, hold-menu long-press, wheel/magnify, and middle-pan behavior are unchanged. Drawing operations and ink overlays are not implemented by this decision.

## Alternatives considered

- **Include drawing in the same note and increment** — strongest case: one input-routing design and one config schema. Rejected by the user: click/selection is approved now while drawing is split into a separate proposed scope pending Excalidraw research and separate approval.
- **Hardcode left click or omit config bindings** — strongest case: smallest host change. Rejected by the explicit request for user-changeable click bindings in `config.json` now.
- **Do not allow middle-click binding to avoid pan interaction** — strongest case: zero coupling with native pan. Rejected by the user's request that middle also be bindable; binding applies only to resolved clicks, and middle drag pan is untouched because no drag binding exists here.
- **Operation-centric bindings with arbitrary gestures** — strongest case: a more generic table. Rejected for this scope: only click selection exists; a future drawing scope can extend the same button map with `drag` entries without changing click semantics.
- **Reuse proof config keys or let content define click bindings** — strongest case: no host config interpretation. Rejected by the user's choice of `config.json`; reserving `input.bindings` limits the amendment to one namespace.
- **Root-only selection, content-declared pick flags, or clearing selection on background clicks** — strongest case: simpler or more controllable card selection. Rejected: user chose topmost/deepest Element and literal no-op background/grid clicks; pick flags would expand `@app/nodes` state.
- **No highlight or content-rendered highlight** — strongest case: fewer host visuals or content-styled outlines. Rejected: user chose a host highlight; it needs no content changes and also shows script-set selection.
- **Auto-clear selection on every host removal or visibility/cull loss** — strongest case: no stale session ids or hidden selection. Rejected as out of scope: off-screen panning must not deselect, and widening general auto-prune changes the existing session contract and deferred boundary; generation cleanup keeps its existing pruning.

## Consequences

- **Benefit:** click selection and visible feedback work immediately, including in an empty workspace with no content VM; no new NodeKinds/capabilities are added; users can move selection to right or middle click through `config.json` without code changes; middle-drag pan and all existing input paths remain intact.
- **Cost / trade-off:** the host now interprets the reserved `input.bindings` click namespace and owns its schema/validation, so docs and the thin-host invariant clause must be amended. Selection is only as accurate as content-supplied Element bounds. Clickable Rune controls cannot be selected, and stale selected ids on general host removal retain existing behavior. Drawing, drag bindings, and future Excalidraw-style features are not delivered here.
- **Validation and docs:** authoritative target `cargo fmt --all -- --check`, `cargo build -p hippocompass-host`, and `cargo test -p hippocompass-host` pass 166 tests (11 click_selection tests) with `git diff --check` clean; host app-development tests cover click hit priority/bounds/visibility/overlay, Rune control precedence, primary/secondary/middle click bindings, middle click versus middle-drag pan, config defaults/replacement/invalid-section retention/live updates, unchanged empty-workspace output, and unchanged wheel/magnify/tool behavior. `docs/architecture.md`, `docs/scripting.md`, `docs/changelog.md`, `docs/roadmap.md`, and `AGENTS.md` are updated; proof content is unchanged; no drawing/drag bindings or Excalidraw features are implemented.
