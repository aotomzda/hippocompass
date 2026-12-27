---
status: implemented
category: architecture
topic: native nodes and tree-order rendering
scope:
  - "crates/host/src/scene.rs"
  - "crates/host/src/view.rs"
  - "crates/host/src/grid.rs"
  - "crates/host/tests/nodes.rs"
  - "docs/architecture.md"
  - "docs/scripting.md"
decided: 2026-12-22
supersedes: []
superseded_by: []
---

# Native nodes and tree-order rendering

## Problem

Native `Camera`, `Background`, and `Grid` need the same node envelope/lifecycle as other scene nodes, and rendered order should follow the node tree instead of a hardcoded layer order. `Background`/`Grid` also need narrow script-driven extension without exposing arbitrary node state.

## Decision

`Camera`, `Background`, and `Grid` are default native `RootScene` nodes using the same tree and lifecycle as all other nodes. Rendering walks `RootScene::render_nodes()` in pre-order tree order (parents before children, siblings in order) with no hardcoded layer order; `RootScene`, `Camera`, and `Controller` produce no rendered element, while `Background`, visible `Grid`, and `Content` do. The default root order `Camera`, `Background`, `Grid` gives visual paint order `Background`, then `Grid`, then a mounted `Content` node. `Background` carries an optional fill-color override; `Grid` carries visibility and optional minor/major color overrides, and a hidden grid node is omitted from the view while remaining in the tree. `Background`/`Grid` extend only via owned `Controller` children directly under them with narrow validated commands: Background `SetColor`/`ClearColor`; Grid `SetVisible`/`SetColors`/`ClearColors`. Wrong parent/controller, missing nodes, and non-finite payloads do not mutate; idempotent commands return `false` as the changed flag. Reorder/reparent/attach changes render order immediately. See [architecture](../../../../docs/specs/architecture.md).

## Alternatives considered

- **Keep `Background`/`Grid` as host-drawn non-node layers with fixed layer ordering** — strongest case: simpler M1 rendering with no node lifecycle. Rejected by the Milestone 2 direction: native nodes share the tree/lifecycle and view rendering follows tree order.
- **Expose broad controller commands or arbitrary parent-node state** — strongest case: script flexibility for custom background/grid behavior. Rejected in current scope: controller commands are limited to the narrow validated `Background`/`Grid` set; broader commands are deferred in the [roadmap](../../../../docs/planning/roadmap.md).
- **Add a node catalog or extra native node kinds** — strongest case: extensible native feature surface. Rejected for current scope: no node catalog exists; add kinds only on concrete need.

## Consequences

- **Benefit:** render order is controlled by tree operations, native nodes share lifecycle/snapshots/events, and hidden/overridden grid state is data-driven.
- **Cost / trade-off:** native node bookkeeping and controller validation add host complexity; script-facing extension is intentionally narrow, and broader controller commands/kinds are deferred.
- **Evidence:** commit `027b997`; design direction recorded by commit `e8dd1fd`; `crates/host/tests/nodes.rs`.
