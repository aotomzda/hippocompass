---
status: implemented
category: architecture
topic: content-only node and tool capabilities
scope:
  - "crates/host/src/editor_api.rs"
  - "crates/host/src/capabilities.rs"
  - "crates/host/src/content_runtime.rs"
  - "crates/host/tests/extensions.rs"
  - "crates/host/tests/extensions_tools.rs"
  - "crates/host/tests/extensions_generation.rs"
  - "docs/scripting.md"
decided: 2026-12-23
supersedes: []
superseded_by: []
---

# Content-only node and tool capabilities

## Problem

Mounted content needs narrow ways to extend `Background`/`Grid` through owned controllers and register scripted tools, while hook units stay invisible wheel-only VMs and scripts must not receive raw node mutation or global input.

## Decision

Mounted content VMs receive `@app/camera` and `@app/config` plus content-only `@app/nodes` and `@app/tools` (`crates/host/src/editor_api.rs`); hook VMs receive only `@app/camera` and `@app/config`; `@app/input` is retired and never registered. Capabilities return plain JSON/Data, never raw handles.

`@app/nodes` provides `root()`, `get(id)`, and `list()` snapshots (`NodeSnapshot` fields `id`, `kind`, `key`, `parent`, `children`, `bounds`, `lifecycle`, `state`; `SceneSnapshot` `world`, `root`, `revision`, `nodes` in pre-order), owned `attachController(parentId, label?)` under `Background`/`Grid` only (optional label sanitized/truncated to 64 chars), owner-validated `removeController(id)`, `command(id, command, payload?)` returning a changed boolean for the narrow validated commands (`setColor`/`clearColor` for `Background`; `setVisible`/`setColors`/`clearColors` for `Grid`; malformed/wrong/foreign commands return `false` without mutation; idempotent commands return `false`), and the `node-event` signal. Controller events queue for enter (pre-order), ready (bottom-up), poll (per-frame, only while controllers exist), and exit (bottom-up) and are delivered to the current content VM's listener as `{phase, controller, ownerContent, snapshot}` in order after script calls and in `State::poll` after poll/config/source processing; no listener means no VM entry, and events for removed non-exit controllers or stale owners are dropped. Listener callbacks may attach controllers; bounded follow-up drain batches pick up new events. `render` is not a lifecycle boundary; render-time controller/tool creations are tagged to the generation and removed on the next successful reload.

`@app/tools` provides `register(name, handlerExportName?)` (trimmed unique name <=64 chars, handler export default `handleToolInput`, trimmed non-empty <=128 chars, no control characters; active by default, owned by content, monotonic never-reused ids; candidate generation may reuse its own name during reload), `session()` returning `{activeTool, activeTools, selectedNode, focusedNode, capture}` with descriptors `{id, name, active, scripted, owner, handler}`, and validated `selectNode(id|null)`/`focusNode(id|null)`. Active scripted handlers receive JSON `wheel`/`magnify`/`drag`/`long_press` events and follow [host tool layer precedence](2026-12-23-host-tool-layer-precedence.md). Candidate reads hide old-generation content-owned controllers/tools and filter stale selection/focus/capture refs. Current contract: [scripting](../../../../docs/specs/scripting.md#node-and-tool-capabilities-content-only).

## Alternatives considered

- **Expose arbitrary node mutation, raw handles, or general node serialization/undo** — strongest case: flexible scripted scene editing. Rejected by the host-driven tree boundary: scripts get only owned `Controller` attach/remove/narrow-command operations under `Background`/`Grid`.
- **Give hook units `@app/nodes`/`@app/tools` or UI access** — strongest case: symmetric capabilities for all script units. Rejected because hook units are invisible wheel-only VMs with only `@app/camera`/`@app/config`.
- **Keep `@app/input` for content** — strongest case: raw input access for scripts. Rejected: `@app/input` is retired and never registered; scripts use structured `@app/tools` events and never receive raw global input.
- **Add a node/tool catalog or more controller parents/commands** — strongest case: broader native extension surface. Not implemented: no catalog, narrow `Background`/`Grid` command set, and broader commands remain deferred in the [roadmap](../../../../docs/planning/roadmap.md).

## Consequences

- **Benefit:** content gets bounded scene extension and scripted tool hooks without arbitrary node mutation; capabilities are snapshot/JSON only and generation-aware for reload candidates.
- **Cost / trade-off:** controllers are limited to owned children under `Background`/`Grid` with fixed commands; scripted tools cannot customize menus/UI; diagnostics are lifetime-deduped; multiple content nodes remain deferred.
- **Evidence:** commits `37ab60b` and `3f6ca00`; `crates/host/tests/extensions.rs`, `crates/host/tests/extensions_tools.rs`, and `crates/host/tests/extensions_generation.rs`.
