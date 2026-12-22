# Scene and nodes

**Implemented M2 subset** — current host behavior is described below; items under [Remaining target / deferred](#remaining-target--deferred) are not implemented. See [Architecture](../architecture.md) and [Scripting](../scripting.md) for the implemented contracts.

## RootScene

- The application always has one host-owned `RootScene` (`crates/host/src/scene.rs`) shared through `SceneHandle`. Its root node (`editor.root`) holds the default native children in order: `Camera` (`editor.camera`), `Background` (`editor.background`), `Grid` (`editor.grid`). `Camera` is non-rendering and first, so the default visual paint order is `Background` then `Grid`.
- An empty workspace is this default root scene with native `Camera`, `Background`, and `Grid` nodes and no `Content` or `Controller` nodes. The mounted tool layer's built-in native tools exist in the host, but no scripted tools exist and no script VM exists.
- `RootScene` persists across content reloads and references the active runtime `World` by `WorldId`; `World` is an id-only host record (no content/nodes), and `EditorScene` is removed. A mounted content unit is a real `Content` node (`editor.content`) attached under `RootScene` after the defaults.
- Default node keys are `editor.root`, `editor.camera`, `editor.background`, `editor.grid`, and `editor.content`; nodes attached without an explicit key receive a stable generated key `editor.node.{id}`.

## Native nodes

- `Background` and `Grid` are native nodes in `RootScene` and use the same node envelope, tree, and lifecycle as all other nodes. "Native" describes implementation only, not exemption from node rules.
- `Background` state carries an optional fill-color override (theme background otherwise). `Grid` state carries visibility (default visible) and optional minor/major line color overrides (theme separator/control_off otherwise). A hidden grid node is omitted from rendered elements while remaining in the tree.
- `Background` and `Grid` are extendable: scripted `Controller` nodes may attach directly under `Background` or `Grid` (owned by the mounted content node) and issue only narrow parent commands: for `Background`, `setColor`/`clearColor`; for `Grid`, `setVisible`/`setColors`/`clearColors`. Payloads and parent/controller relationships are validated; invalid commands, wrong parent kinds, missing nodes, non-owned controllers, and non-finite color components do not mutate state.
- `Camera` is a default native `RootScene` node with placeholder state mapping to the existing host camera service; no separate camera-node API is invented here.

## Order

- There is no separate hardcoded visual layer order outside node tree order. The view renders `RootScene::render_nodes()` in pre-order: parents before children, siblings in order. `RootScene`, `Camera`, and `Controller` nodes produce no rendered element; `Background`, visible `Grid`, and `Content` nodes do.
- Default root child order gives `Background`, then `Grid`, then any mounted `Content` node. Reordering siblings, reparenting nodes, or adding nodes changes rendered order by node rules.
- `Content` renders through a host-owned wrapper with key `editor.content` (or the node's key) and the canonical camera layer transform for healthy content; error-card surfaces remain screen-space. Hook units never render.

## Node model and lifecycle

- Each node has a monotonic, never-reused `NodeId`; a `NodeKind` limited to `RootScene`, `Camera`, `Background`, `Grid`, `Content`, and `Controller`; a stable key; parent; ordered child ids; optional world-space `Rect` bounds (finite, non-negative extents); entered/ready lifecycle state; and node-specific state. Snapshots are plain `NodeSnapshot` data (`id`, `kind`, `key`, `parent`, `children`, `bounds`, `lifecycle`, `state`) and `SceneSnapshot` (`world`, `root`, `revision`, `nodes` in pre-order), both JSON-serializable. Scene revisions increment on mutations; rejected operations do not mutate the scene or bump the revision. No node catalog exists.
- Host-driven tree operations only: `SceneHandle::attach`, `attach_with_id` (for pre-reserved ids, used for content), `detach`, `reparent`, `reorder`, and `set_bounds`; `reserve_node_id` allocates an unused monotonic id. Root detach/reparent, missing nodes, duplicate ids/keys, empty keys, cycles, reorder of a non-child, duplicate content mounts, and invalid bounds are rejected without mutation. `reorder` clamps an index past the remaining sibling count to the end.
- Lifecycle is host-owned: top-down pre-order `enter`, bottom-up (reverse pre-order) `ready` once per mount, per-frame pre-order `poll`, and bottom-up `exit` on detach. Initial `RootScene` construction runs enter then ready for the default tree. Attaching a subtree under an already-ready parent enters/readies only the new subtree. Reordering siblings is lifecycle-free. Same-parent reparent is a no-op; reparenting to a different parent exits the moved subtree bottom-up, moves the same node ids/state/key/bounds, then enters/readies it under the new parent.
- The lifecycle trace records enter/ready/exit transitions and is clearable. Controller nodes additionally queue enter/ready/poll/exit events (`ControllerEvent`: phase, optional owner content id, controller id, node snapshot) in lifecycle order; `RootScene::poll` queries `Content` nodes and queues `poll` controller events while controllers exist, and native-only polls are no-ops. Event delivery to content scripts via `@app/nodes.events` is described in [Scripting](../scripting.md).
- Mutations are host-driven. Scripts cannot mutate arbitrary nodes; content gets only the narrow `@app/nodes` controller operations for its own controllers under `Background`/`Grid`.

## Content node migration

- `ContentUnit::load` constructs/starts the VM without auto-running script `enter`/`ready`. The mounted content is attached as a `Content` node under `RootScene` after the defaults, with its node id reserved before VM construction so capabilities know their owner id immediately. Node enter invokes optional script `enter`, node ready invokes optional script `ready`, and node exit/detach/unmount invokes optional script `exit` once (never on reload). On a compile/start failure the content node still exists with the error card; script `enter`/`ready` do not run until a fixed source reloads.
- `RootScene`, default node ids, and the content node id persist across hot reloads; the content node itself does not exit/re-enter on reload. A successful reload removes old-generation owned controllers across the tree (bottom-up exit), owned scripted tools, and stale queued controller events, then reruns script `enter` then `ready`; new-generation registrations survive. Failed reloads keep the old VM/controllers/tools/listeners/state live and roll back candidate mutations (see [Reload generation transactions](../scripting.md#reload-generation-transactions)).
- Failed initial runtime starts roll back candidate mutations and attach the content node in error-card state with no live script generation (`script_live = false`); failed error-card candidates roll back candidate mutations and preserve any last-good generation. Error-card reload cleanup and unmount/detach cleanup follow the generation rules in [Scripting](../scripting.md#reload-generation-transactions). Unmount/detach removes owned controllers across the tree plus controller descendants under the content node, removes owned scripted tools, purges controller events, and invokes optional `exit` once. One content node is supported currently; remounting creates a new content node id while defaults stay intact.

## Current M2 state

- **Implemented M2 subset:** always-present `RootScene`/`SceneHandle` with default `Camera`, `Background`, `Grid` nodes; generic node envelope/tree/snapshots/revision; host-driven operations and lifecycle; tree-order rendering; content node migration with node-driven script lifecycle; narrow `Background`/`Grid` controller commands and queued controller events; reload/unmount cleanup of owned controllers/tools/events.
- **Superseded M1 behavior:** no generic node tree, the `EditorScene` id holder, native Background/Grid as host-drawn non-node layers, and fixed visual layer ordering. The empty workspace still renders only `editor.viewport` containing `editor.background` and `editor.grid` because no `Content` node is mounted.

## Remaining target / deferred

- Node catalog or additional node kinds beyond `RootScene`/`Camera`/`Background`/`Grid`/`Content`/`Controller`; add new kinds only on concrete need.
- 3D editor, 3D nodes, and 3D transforms.
- Arbitrary script node mutation, general node serialization, and undo/history.
- Multiple content nodes/worlds, node pause/fixed-step control, and `Script::watch` watchers.
- Broader controller command sets beyond the narrow `Background`/`Grid` commands above.

## Scope

2D workspace only; no 3D editor or 3D nodes.
