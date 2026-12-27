---
status: implemented
category: architecture
topic: RootScene owns node tree with id-only World
scope:
  - "crates/host/src/scene.rs"
  - "crates/host/src/world.rs"
  - "crates/host/src/lib.rs"
  - "crates/host/src/view.rs"
  - "crates/host/src/content.rs"
  - "crates/host/tests/nodes.rs"
  - "docs/architecture.md"
  - "docs/scripting.md"
decided: 2026-12-22
supersedes: []
superseded_by: []
---

# RootScene owns node tree with id-only World

## Problem

The workspace needs one host-owned node hierarchy/lifecycle that persists across content reloads and references world state without turning `World` into a content container or leaving a second scene holder in the host.

## Decision

The host always has one `RootScene`/`SceneHandle` owning the node tree. Its root node `editor.root` has default native children in order: `Camera` (`editor.camera`), `Background` (`editor.background`), `Grid` (`editor.grid`). `World` is an id-only runtime record referenced by `RootScene` (`RootScene::world()` matches the host `WorldId`); `WorldSpace` is only a coordinate convention (y-down, one world unit per logical point at zoom 1, fixed origin). `EditorScene` is not present. The node envelope has monotonic never-reused `NodeId`s, `NodeKind` limited to `RootScene`/`Camera`/`Background`/`Grid`/`Content`/`Controller`, stable keys (`editor.node.{id}` when generated), parent/ordered children, optional finite non-negative `Rect` bounds, entered/ready lifecycle state, node-specific state, and `NodeSnapshot`/`SceneSnapshot` JSON/revision. Tree mutations are host-driven only (`SceneHandle::attach`, `attach_with_id`, `detach`, `reparent`, `reorder`, `set_bounds`, plus `reserve_node_id`) and reject invalid root/reparent/cycle/id/key/bounds/duplicate operations without mutation. Lifecycle is pre-order `enter`, bottom-up `ready`, per-frame pre-order `poll`, and bottom-up `exit`; the lifecycle trace is clearable and controller enter/ready/poll/exit events queue in order. A mounted content unit attaches as a real `Content` node after defaults with a pre-reserved id; root/default/content ids persist across reloads; one content node is supported currently. Scripts have no arbitrary node mutation and receive only narrow `@app/nodes` controller operations. See [architecture](../../../../docs/specs/architecture.md) and [scripting](../../../../docs/specs/scripting.md).

## Alternatives considered

- **Keep the M1 `EditorScene` holder and keep node data inside `World`** — strongest case: fewer new types and less migration from the existing holder. Rejected by the Milestone 2 direction: `RootScene` owns the tree, references the id-only `World`, and `EditorScene` is removed.
- **Allow arbitrary script node mutations, serialization, and undo** — strongest case: maximum script flexibility. Rejected by the current boundary: tree mutations are host-driven only, and scripts get narrow owned-controller operations under `Background`/`Grid`.
- **Create a node catalog with many kinds** — strongest case: discoverable node types. Rejected for current scope: `NodeKind` stays limited to six kinds and add new kinds only on concrete need (no catalog).

## Consequences

- **Benefit:** a persistent tree and ids across content reloads, generic lifecycle/snapshot behavior, and a clean id-only `World` reference.
- **Cost / trade-off:** host owns node validation/lifecycle machinery; scripted structural flexibility stays intentionally narrow; multiple content nodes/worlds remain deferred.
- **Evidence:** commit `027b997`; design direction recorded by commit `e8dd1fd`; `crates/host/tests/nodes.rs`.
