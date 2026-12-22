# Scene and nodes

**Target design** — agreed direction, not implemented. The current host has no generic node tree or `RootScene`; see [Current M1 state](#current-m1-state) and [Architecture](../architecture.md).

## RootScene

- The application always has a default `RootScene`.
- An empty workspace is the default root scene with native default nodes `Camera`, `Background`, and `Grid`, and no content/tool nodes mounted yet.
- `RootScene` persists across content reloads and references the active runtime `World`.

## Native nodes

- `Background` and `Grid` are native nodes in `RootScene` and use the same node tree, envelope, and lifecycle model as all other nodes. "Native" describes implementation only, not exemption from node rules.
- They are extendable: child logic/controller nodes may subscribe to and alter background/grid parameters or behavior through narrow parent-node capabilities/commands. They are not immutable or off-limits to script nodes.
- `Camera` is also a default native `RootScene` node; mapping it to the current camera service is an implementation detail, not an invented API here.

## Order

- There is no separate hardcoded visual layer order outside node tree/lifecycle order.
- Default root child order gives `Background`, then `Grid`, then any mounted content/overlays.
- Rendering/paint order follows node tree order (parents before children, siblings in order) rather than privileging Background/Grid/content/overlays as separate mandatory layers.
- Reordering, reparenting, and adding nodes controls order by node rules.

## Node model and lifecycle

- Host-owned tree modeled on Godot-style lifecycle: top-down `enter` (parent before children), bottom-up `ready` (children before parent), per-frame `poll`/tick, and bottom-up `exit`; readiness once per mount.
- Generic composition; new node kinds are added only when a concrete need cannot be met by existing nodes (no node catalog).
- Mutations are host-driven; scripts do not directly mutate the tree unless separately specified.

## Current M1 state

- **Implemented M1:** no generic node tree or `RootScene` exists. `World` holds at most one optional `ContentUnit`, `EditorScene` only holds a `WorldId`, and the view has fixed layers.
- Native Background/Grid are host-drawn layers, not nodes; an empty workspace means `World` is empty with no content VM and the fixed three-layer view (`editor.viewport` containing `editor.background` and `editor.grid`).
- See [Architecture](../architecture.md) and [Roadmap](../roadmap.md) for the implemented details.

## Scope

2D workspace only; no 3D editor or 3D nodes in this design.
