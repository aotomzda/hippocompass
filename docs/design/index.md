# Design documents

Agreed target design for Hippocompass beyond Milestone 1. These documents describe direction, not implemented behavior.

**Status legend**

- **Target design** — agreed direction, not implemented; the current host does not behave this way yet.
- **Implemented M1** — current host behavior, described in [architecture](../architecture.md), [scripting](../scripting.md), and [roadmap](../roadmap.md).

## Scope

- 2D world-space workspace only; no 3D editor, 3D nodes, or 3D navigation/tools in this design.
- Thin, generic host: the host owns the shell, tree/runtime, input/tool layer, camera/transform/persistence contracts, and VM runtimes; scripts own app behavior and content.
- Existing M1 contracts remain: canonical `ViewTransform`, camera/view persistence, empty workspace with no content/tool nodes or script VM unless mounted, and documented lifecycle/capability boundaries.

## Documents

- [Scene and nodes](scene-and-nodes.md): target `RootScene`, default native `Camera`/`Background`/`Grid` nodes, node tree/lifecycle, tree-order rendering, and the current M1 contrast.
- [Input and tools](input-and-tools.md): target host-owned tool/input layer above the scene, input precedence, session state/ownership, runtime vs editor input, and the temporary proof hold-left workaround.

M1 implementation docs: [Architecture](../architecture.md), [Scripting](../scripting.md), [Roadmap](../roadmap.md), [Promotion model](../promotion.md), [Documentation index](../index.md).

## Implementation roadmap (target, not implemented)

None of these increments exist in the current host yet; the M1 docs linked above describe implemented state.

1. Minimal generic node envelope/tree + host-owned lifecycle (`enter`/`ready`/`poll`/`exit`; host-driven mutations; no node catalog).
2. Native `Camera`, `Background`, and `Grid` as default `RootScene` nodes in the same tree/lifecycle; default root child order; remove fixed hardcoded layer-order assumptions when this lands.
3. Content node migration: `RootScene` persists across content reloads, content mounts under `RootScene`, and `RootScene` references the active runtime `World`; preserve the no-VM default when nothing scripted is mounted.
4. Host-owned input/tool layer, session state, and precedence (UI/menus → tool layer/active tools → content/local node handlers); move global gestures, including the proof hold-left menu trigger, into the tool layer and retire the temporary proof surface workaround.
5. Add new node kinds only on concrete need; no node catalog.

Cross-cutting constraints: thin generic host; 2D only; keep the canonical `ViewTransform`, camera, and persistence contracts; an empty workspace still has the default `RootScene` with native nodes and no content/tool nodes or script VM unless mounted (once increments 2 and 3 land). Current tests and contracts do not yet reflect this target.

