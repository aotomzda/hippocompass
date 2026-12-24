---
status: implemented
category: architecture
topic: generic Element scene node
scope:
  - "crates/host/src/scene.rs"
  - "crates/host/src/view.rs"
  - "crates/host/src/editor_api.rs"
  - "crates/host/src/capabilities.rs"
  - "crates/host/src/content.rs"
  - "crates/host/src/content_runtime.rs"
  - "crates/host/tests/nodes.rs"
  - "crates/host/tests/extensions.rs"
  - "crates/host/tests/extensions_generation.rs"
  - "docs/architecture.md"
  - "docs/scripting.md"
  - "docs/roadmap.md"
  - "AGENTS.md"
decided: 2026-12-24
supersedes: []
superseded_by: []
---

# Generic Element scene node

## Problem

The user asked whether `RootScene` can have nodes corresponding to Rune's element varieties, motivated by a future coding-agent flow where agent-authored PsychoScript makes UI appear live without a Rust recompile. Approved scope for this increment: **one** generic `Element` node kind wrapping an arbitrary Rune `El`/script surface, **content-owned via `@app/nodes`**, **world-space anywhere in `RootScene` except under a `Controller`**, single concrete first increment. Agent wiring and "no reload" live execution are explicitly out of scope for this note.

At decision time `NodeKind` was limited to six kinds (`RootScene`, `Camera`, `Background`, `Grid`, `Content`, `Controller`) with no node catalog, content rendered only through its single `Content` surface, and scripts could only attach `Controller` children under `Background`/`Grid` (see [RootScene owns node tree](../../implemented/architecture/2026-12-22-rootscene-owns-node-tree.md), [native nodes and tree-order rendering](../../implemented/architecture/2026-12-22-native-nodes-tree-order.md), [content-only node and tool capabilities](../../implemented/architecture/2026-12-23-content-only-node-tool-capabilities.md)). Both architecture notes rejected extra kinds/catalogs for the earlier scope with "add kinds only on concrete need"; this decision exercises that clause and amends only their six-kind/catalog boundary while keeping their broader decisions (RootScene ownership, host-driven tree, no catalog). Rune itself has no closed `ElementKind` enum: every retained node is one `El` built via builders/methods, so a single generic node matches Rune's model better than mirrored kinds.

## Decision

There is one generic `Element` `NodeKind` (`NodeState::Element(ElementState)`), bringing `NodeKind` to seven kinds with still no node/tool catalog. An `Element` node:

- is an ordinary node in the host-driven tree: monotonic id, stable key (generated if not provided), ordered children, optional finite non-negative bounds, enter/ready/poll/exit lifecycle, snapshots/revisions; tree mutations remain host-driven only;
- renders in pre-order tree order like every renderable node, placed in world space with the canonical `ViewTransform::layer_transform()` (world anchors through the camera) and host-owned wrapper key;
- is **content-owned**: `ElementState` records the owning content node id, a validated bounded render export name on that content's module, and opaque JSON props (plain JSON/Data, no handles). The host never inspects or serializes the Rune `El`; snapshots expose `{ownerContent, export, props}` only, and that plain data is the node's whole state: Elements are never written to durable `state/`, and after restart or reload the owning content reconstructs them by calling its ops again;
- is populated dynamically by calling the owning content's render export with the JSON props as argument at view time (through the script render/rune-`El` path, keyed/memoized per node so unchanged and camera-only frames do not enter the VM). A missing owner, error-card/reloading content, missing export, or failing/non-element return logs a bounded diagnostic and renders an empty element without panicking; no default or host-built Element nodes exist, preserving the [empty workspace invariant](../../implemented/feature/2026-12-22-empty-workspace-invariant.md);
- participates in the existing `node-event` lifecycle queue to its owner (enter/ready/poll/exit), entering the VM only when listeners exist.

Content-only `@app/nodes` has owner-scoped, validated, generation-aware operations: `attachElement(parentId, export, props?)` -> new id or null, `setElement(id, payload)` -> changed boolean (update export/props), `removeElement(id)` -> boolean. All three are synchronous immediate host calls returning plain JSON primitives (never promises or handles), so scripts—and future model-authored code—call them directly, while stale or wrong-owner ids fail closed (`null`/`false`) without throwing. Only the owning content may mutate/remove an Element; the parent must be an existing node that is not a `Controller` (any other node, including `Content`, `Element`, `Background`, `Grid`, `RootScene`); invalid/malformed/wrong-owner/foreign requests return null/false without mutation, matching controller semantics. Element nodes are tagged to the creating content generation in `ContentRuntime`: candidate-generation reads filter stale content-owned Elements like controllers; successful reload commit removes old-generation owned Elements bottom-up (exit); failed reload rollback removes candidate-created Elements and keeps last-good ones; unmount removes all owned Elements; render-time creations are generation-tagged and cleaned on the next successful reload.

Docs and invariants describe this landed contract: `docs/architecture.md` and `docs/scripting.md` (kind list, `@app/nodes` ops, tree-order rendering), `docs/roadmap.md` (deferred item narrowed to "no node/tool catalog; no additional kinds beyond the generic Element"), and `AGENTS.md` invariant lists.

## Alternatives considered

- **Host-only native Element nodes with narrow `Controller` commands** — strongest case: smallest capability surface, all state host-defined and inspectable, no script render delegation or per-node VM calls. Rejected because scripts could not create UI nodes dynamically and every new element variety would need a host Rust change, conflicting with free/agent-authored UI.
- **Mirror Rune element varieties as `NodeKind` variants (node catalog)** — strongest case: discoverable typed nodes with meaningful snapshots, literal "corresponding nodes". Rejected: Rune has no closed element-kind enum (one `El` struct plus builders), mirroring invents a catalog and couples the thin generic host to Rune's UI API; one generic Element covers all varieties.
- **Typed host-validated Element payload (text/color/rect fields, host builds the element)** — strongest case: inspectable snapshots, no view-time VM entry, host-side validation. Rejected for this increment: new UI varieties would require host changes/recompiles, defeating the motivating goal; may be revisited later.
- **Script-facing tree construction / arbitrary node mutation** — strongest case: maximum freedom with no per-op capability API. Rejected: violates the host-driven tree boundary and prior rejection of arbitrary node mutation/serialization/undo; owner-scoped narrow ops give equivalent UI freedom with validation and generation cleanup.
- **Inline render callback passed to `attachElement` (closure or persistent-REPL helper instead of module export name)** — strongest case: natural for code-mode scripts that build UI inline and reuse helper closures across REPL turns. Rejected: closures are tied to one VM/generation and are not reload-stable, snapshot-serializable, or memoizable across reload; an export name re-binds to the reloaded module and keeps `ElementState` pure data.
- **Restrict owned Elements to under `Content` only** — strongest case: simpler placement and clean subtree ownership mapping. Rejected by user choice ("anywhere except under Controller"); owner-scoped ops keep safety regardless of parent.
- **Include live agent wiring / no-reload execution in this scope** — strongest case: one design pass for the full vision. Rejected by user choice: node kinds now, agent wiring later as separate scope(s) (capabilities, execution model, IPC/security, `Script::watch`/VM snapshot remain deferred and are not wired here).

## Consequences

- **Benefit:** scripts can create/update/remove arbitrary Rune-UI scene nodes at runtime, world-space anywhere except under a Controller, in tree order with lifecycle and snapshots, without host recompiles; generation transactions keep reload/rollback safe; the no-catalog invariant holds with one generic kind.
- **Cost / trade-off:** Element snapshots are opaque (owner/export/props only, no element internals); the host delegates rendering per node to the owning content VM (memoized, but per-node error/diagnostic handling and render-export plumbing add surface); Elements are always content-owned and not persistent across successful reloads; parent-anywhere expands `@app/nodes` beyond `Background`/`Grid` and needs owner-filtered Element snapshots; docs and `AGENTS.md` invariants are amended accordingly. The full agent/no-reload vision still requires a separate future scope (code-mode tool catalog/search/pinning, REPL-persisted ids, suspend/resume durability, automations, and `agent()`/`llm()` workflows are future decisions; this note only keeps the Element contract compatible with them by being pure data with synchronous fail-closed ops); source edits continue to go through the existing reload-generation path.
- **Related notes:** [RootScene owns node tree](../../implemented/architecture/2026-12-22-rootscene-owns-node-tree.md), [native nodes and tree-order rendering](../../implemented/architecture/2026-12-22-native-nodes-tree-order.md), [content-only node and tool capabilities](../../implemented/architecture/2026-12-23-content-only-node-tool-capabilities.md), [empty workspace invariant](../../implemented/feature/2026-12-22-empty-workspace-invariant.md), [thin native host boundary](../../implemented/architecture/2026-12-22-thin-native-host-boundary.md).
