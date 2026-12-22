# Design documents

Design direction and implementation status for Hippocompass's scene/nodes and input/tools work. Milestone 2 implements a scoped subset; these documents separate current host behavior from remaining target/deferred ideas.

**Status legend**

- **Implemented M2** — current host behavior, also described in [architecture](../architecture.md), [scripting](../scripting.md), and [roadmap](../roadmap.md).
- **Remaining target / deferred** — agreed direction that is not implemented yet; do not treat it as current behavior.

## Scope

- 2D world-space workspace only; no 3D editor, 3D nodes, or 3D navigation/tools.
- Thin, generic host: the host owns the shell, `RootScene`/node tree, input/tool layer, camera/transform/persistence contracts, narrow capabilities, and VM runtimes; scripts own app behavior and content.
- Existing contracts remain: canonical `ViewTransform`, camera/view persistence, always-present default `RootScene` with native `Camera`/`Background`/`Grid` nodes, an empty workspace with no `Content`/`Controller` nodes, no scripted tools, and no script VM unless mounted, and documented lifecycle/capability boundaries.

## Documents

- [Scene and nodes](scene-and-nodes.md): implemented M2 `RootScene`, default native `Camera`/`Background`/`Grid` nodes, node tree/envelope/lifecycle, content node migration, narrow controller commands, tree-order rendering; remaining target/deferrals.
- [Input and tools](input-and-tools.md): implemented M2 host-owned tool layer, session state, input precedence, native/scripted tools, hold-left host menu, and removed proof workaround; remaining target/deferrals.

Implementation docs: [Architecture](../architecture.md), [Scripting](../scripting.md), [Roadmap](../roadmap.md), [Promotion model](../promotion.md), [Documentation index](../index.md).

## Implementation status

1. **Minimal generic node envelope/tree + host-owned lifecycle** — **Implemented M2 subset** (`crates/host/src/scene.rs`): monotonic `NodeId`, `NodeKind` limited to `RootScene`/`Camera`/`Background`/`Grid`/`Content`/`Controller`, stable keys, parent/ordered children, optional bounds, entered/ready lifecycle, snapshots/revision, host-driven attach/detach/reparent/reorder/set-bounds, pre-order enter / bottom-up ready / pre-order poll / bottom-up exit, lifecycle trace/events. Host-driven mutations only; no node catalog.
2. **Native `Camera`, `Background`, `Grid` as default `RootScene` nodes** — **Implemented M2 subset**: default root order `Camera`, `Background`, `Grid` (visual paint `Background` then `Grid`), same tree/lifecycle as other nodes, tree-order rendering, no hardcoded layer order. `Background`/`Grid` are extendable via `Controller` children under them with narrow commands.
3. **Content node migration** — **Implemented M2 subset**: `RootScene` persists across content reloads and references the id-only runtime `World`; content mounts as a real `Content` node under `RootScene` after defaults; node ID reserved before VM construction; node lifecycle drives script `enter`/`ready`/`exit`; default no-VM/no-`Content` invariant preserved. One content node currently.
4. **Host-owned input/tool layer + session state and precedence** — **Implemented M2 subset** (`crates/host/src/tools.rs`): host `ToolLayer` is not a node and is independent of node lifecycle; built-in native tools `navigation`, `middle-pan`, `hold-menu` are active by default; editor session holds active tool (default `navigation`), selected/focused node ids, and capture; precedence is UI/menus → active scripted tools → hooks/native tool behavior → passed-through content/local node handlers; scripted tools/`@app/tools`, captures, and hold-left host menu are implemented; the proof `proof.surface`/`proof.menu` workaround is retired. **Remaining:** no tool selection UI/shortcut system/custom menu items or scripted menu customization; native tools/menu labels are fixed; scripted long-press dispatch runs only while native `hold-menu` is active; no separate gameplay/runtime input layer; direct input hooks cover only `wheel`.
5. **Add new node kinds only on concrete need; no node catalog** — **Ongoing policy**: no node or tool catalog exists; add kinds only on concrete need.

## Remaining target / deferred

- 3D editor, 3D nodes, and 3D navigation/tools (2D only).
- Node/tool catalog or additional node kinds beyond the six current `NodeKind`s and three native tools.
- Arbitrary script node mutation or general node serialize/undo: scripts only attach/remove/command their own `Controller` nodes under `Background`/`Grid` via `@app/nodes`; tree mutations remain host-driven.
- Tool selection UI, shortcut system, custom/scripted menu items, or scripted menu customization; fixed native tool/menu labels.
- Separate runtime/gameplay input layer and scripted long-press dispatch while native `hold-menu` is inactive.
- Multiple mounted content nodes/worlds, node pause/fixed-step control, and `Script::watch` watchers.
- Broader selection/focus lifecycle polish (general host node detach does not auto-prune; content generation cleanup prunes missing refs) and time-windowed tool diagnostics (current diagnostics dedup per tool+message for tool lifetime and clear after a successful handler call).

Cross-cutting constraints: thin generic host; 2D only; keep the canonical `ViewTransform`, camera, and persistence contracts; an empty workspace still has the default `RootScene` with native nodes and no `Content`/`Controller` nodes, scripted tools, or script VM unless mounted. Current tests/docs describe the implemented M2 subset; remaining items above are not current behavior.
