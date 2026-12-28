---
status: implemented
category: architecture
topic: Unified extensible system-wide undo tree (UndoTree<T>, composable functional HistoryOp transforms, drop/cherryPick/rebase, and @app/history)
scope:
  - "src/history.blood"
  - "src/drawing.blood"
  - "src/scene.blood"
  - "src/tools.blood"
  - "src/bindings.blood"
  - "src/host.blood"
  - "src/script_bridge.blood"
  - "src/content.blood"
  - "src/psychoscript_tests.blood"
  - "config.json"
  - "scripts/extensions/undo-tree/init.js"
  - "docs/specs/architecture.md"
  - "docs/specs/scripting.md"
  - "docs/internals/script-runtime.md"
  - "docs/history/changelog.md"
decided: 2026-12-28
supersedes: []
---

# Unified extensible system-wide undo tree (composable functional transforms over `UndoTree<T>`)

## Problem

Previously undo/redo existed only as a linear, ink-local pair of private stacks (`undo_stack` / `redo_stack` capped at `MAX_INK_HISTORY = 128`) inside `DrawingDocument` ([src/drawing.blood](../../../../src/drawing.blood)). Making a new edit after undoing discarded the entire redo future, `RootScene` mutations (`Element` attach/detach/patch, `Background`, `Grid`) could not be undone, and PsychoScript units could not group multi-step edits or record reversible domain operations.

The core goal was **isolating and recombining individual edits as composable functional transforms** — e.g. given strokes `1, 2, 3` (`f3(f2(f1(S0)))`), removing `2` works under the hood by undoing `3` and `2`, then functionally reapplying `3` onto a new branch (`f3'(f1(S0))`), keeping the original branch intact so even dropping `2` is reversible. ("Layers" was strictly an analogy for this transform isolation, not a separate Photoshop-style layer object.)

Allowed scope boundary: a **single unified, extensible system-wide undo tree** built on composable functional transforms (`drop`, `cherryPick`, `rebase`) covering ink strokes, `RootScene` `Element`/`Background`/`Grid` mutations, and script-defined transactions (`@app/history`), session-only in memory, with default `ctrl+z`/`ctrl+shift+z` rebound to `history.undo`/`history.redo` (`ink.undo`/`ink.redo` delegating), plus the opt-in visual extension [scripts/extensions/undo-tree/init.js](../../../../scripts/extensions/undo-tree/init.js). Upstream `pkg/ui`, `vendor/psychoscript/`, and historical artifacts remained untouched, with no persistence or camera/selection history added.

## Decision

Implemented system-wide undo/redo as **three decoupled layers**:

### Layer 1 — Generic, domain-agnostic `UndoTree<T: Discard>` ([src/history.blood](../../../../src/history.blood))

- Parameterized over payload `T: Discard` with zero imports of ink, scene, commands, or scripts (`HistoryNode<T: Discard>` carries monotonic `id`, `parent`, `children`, `active_child`, `source_id` provenance, `label`, `timestamp_ms`, optional `merge_key`, and `payload: T`).
- Bounds size at `MAX_HISTORY_NODES = 1024u64`: prunes the oldest inactive leaf outside the active spine, or compacts the oldest root child on a pure linear spine.
- Provides pure planners independent of `T`: `plan_undo`, `plan_redo`, `plan_goto` (`LCA` returning `(undo_ids, redo_ids)`), `plan_drop` (`anchor_id`, `undo_ids`, `replay_ids`), `plan_rebase`, and `switch_branch` (`None` / `PreferredChanged` / `GotoSibling`).

### Layer 2 — Uniform `HistoryBatch`, domain `HistoryOp`, and symmetric 3-function replay contract

- Each domain owns its own pure-data `<Domain>Op` and implements `apply_forward`, `apply_backward`, and `reapply` (recomputing concrete live before-state inverses on a new base and returning `.None` cleanly when a dependent target is absent):
  - **Ink (`InkOp` in [src/drawing.blood](../../../../src/drawing.blood)):** migrated `InkHistoryOp` (`CommitStroke`, `RemoveStroke`, `TranslateStroke`, `RestyleStroke`, `ClearStrokes`) into `InkOp` and removed `DrawingDocument`'s duplicate private `undo_stack`/`redo_stack`.
  - **`RootScene` (`SceneOp` in [src/scene.blood](../../../../src/scene.blood)):** reversible `AttachElement`, `DetachElement`, `PatchElement`, `SetBackground`, and `SetGrid` ops, plus `RootScene.restore_subtree` preserving original `NodeId`s and keys (keeping `next_id` strictly monotonic). Post-replay sync calls `resolve_element_runtimes` and `refresh_element_surfaces`.
  - **Plugins (`PluginOp` in [src/history.blood](../../../../src/history.blood) / [src/script_bridge.blood](../../../../src/script_bridge.blood)):** `{ domain, owner_content, generation, undo_export, redo_export, payload_json }` drained at host boundaries via `drain_history_effects` ([src/content.blood](../../../../src/content.blood)); ops from reloaded or unmounted generations become safe no-ops.
- **`HistorySession` (`HostState.history`):** wraps `UndoTree<HistoryBatch>`, scoped transactions (`begin_tx`/`commit_tx`/`abort_tx`, auto-aborted on VM exit), the `replaying` guard, O(1) zero-clone `BridgeState` take/return (candidate reload bridges keep `recording_enabled = false` so mount/reload mutations never pollute user history, merging only newly registered `onChange` listeners on commit), and shared `history_*_core` replay helpers used by both `HostState` and `ScriptBridge`.

### Layer 3 — Built-in commands, `@app/history` bridge, and opt-in visual extension

- Registered `history.{undo,redo,goto,drop,cherryPick,rebase,switchBranch,clear}` ([src/tools.blood](../../../../src/tools.blood), [src/host.blood](../../../../src/host.blood)); rebound default `ctrl+z`/`ctrl+shift+z` to `history.undo`/`history.redo` ([src/bindings.blood](../../../../src/bindings.blood), [config.json](../../../../config.json)) while keeping `ink.undo`/`ink.redo` and `@app/ink.{undo,redo,canUndo,canRedo}` delegating.
- Exposed `@app/history` (`undo`, `redo`, `goto`, `drop`, `cherryPick`, `rebase`, `switchBranch`, `canUndo`, `canRedo`, `begin`, `commit`, `abort`, `record`, `tree`, `onChange`, `clear`) to content/extension/`scene.nodes` VMs (blocked in per-`Element` node VMs).
- Added opt-in [scripts/extensions/undo-tree/init.js](../../../../scripts/extensions/undo-tree/init.js) (loaded only via `--extensions scripts/extensions`, preserving the empty-workspace invariant) rendering a floating non-modal panel (`mouseFilter: "stop"`, semantic `"$..."` tokens, `ui.canvas` connector lines, clickable `history.goto(id)` nodes, `Drop` on active-path ancestors, `Apply`/`cherryPick` on off-path nodes, and Undo/Redo/Branch buttons).

### Tests & mechanical doc alignment

- Added unit tests in [src/history.blood](../../../../src/history.blood) (`UndoTree<i64>` branching, `LCA` `goto`, `active_child`, `switch_branch`, `plan_drop`, `plan_rebase`, pruning/compaction) and updated [src/drawing.blood](../../../../src/drawing.blood) tests for symmetric `InkOp`.
- Added integration test in [src/host.blood](../../../../src/host.blood) (`1, 2, 3 -> drop(2) -> 1, 3'`, preserved original branch `goto(3)`, dependent-op skipping, `cherryPick`, `rebase`, default keymap routing, and `ink.undo`/`ink.redo` delegation) and end-to-end PsychoScript test in [src/psychoscript_tests.blood](../../../../src/psychoscript_tests.blood) (interleaved `SceneOp`/`InkOp` transactions, `restore_subtree` `NodeId` stability, reload-staging exclusion, `PluginOp` callbacks, stale-generation safe no-op, and `scripts/extensions/undo-tree/init.js`).
- Mechanically synced [docs/specs/architecture.md](../../../../docs/specs/architecture.md), [docs/specs/scripting.md](../../../../docs/specs/scripting.md), [docs/internals/script-runtime.md](../../../../docs/internals/script-runtime.md), and [docs/history/changelog.md](../../../../docs/history/changelog.md).

## Alternatives considered

- **Dedicated Photoshop-style layer stack / separate per-layer undo trees** — strongest case: explicit user-managed layers with visibility/opacity/mute toggles. Rejected per user clarification: "layers" was an analogy for isolating and recombining individual transforms functionally (`f3(f2(f1())) -> f3(f1())`), not separate layer objects to implement.
- **Include camera pose and selection changes immediately** — strongest case: every piece of mutable view state is undoable on day one. Rejected per user choice to avoid noisy navigation/selection entries; with the unified `HistoryOp` router, either can be added later as one small `<Domain>Op` with zero engine changes.
- **Persist the undo tree to disk under `state/`** — strongest case: history survives app restarts. Rejected per user choice to match the existing session-only ink/scene invariant; pure-data `UndoTree<HistoryBatch>` keeps persistence straightforward to add later.
- **Store full-state snapshots per tree node instead of inverse/reapplicable delta ops** — strongest case: simpler `goto(id)` without replay logic. Rejected because copying full ink stroke arrays and scene trees on every edit multiplies memory usage; delta replay with `reapply` is compact and `O(path length)`.
- **Keep separate per-subsystem undo stacks (ink vs. scene vs. script)** — strongest case: minimal coupling between modules. Rejected because it breaks chronological interleaving, duplicates tree/transaction logic across modules, and cannot express `drop`/`cherryPick`/`rebase` across subsystems.

## Consequences

- **Benefit:** One domain-agnostic `UndoTree<T: Discard>` and 3-function replay contract (`apply_forward`, `apply_backward`, `reapply`) gives ink, `RootScene`, and scripts non-destructive branching, functional transform removal (`1, 2, 3 -> drop(2) -> 1, 3'`), cherry-picking, and rebasing today — while letting future host subsystems (one `<Domain>Op` + one router arm), extensions (zero host edits via `PluginOp`), and optional persistence plug in without rebuilding or duplicating history infrastructure.
- **Cost / trade-off:** Each domain must implement `reapply` alongside `apply_forward`/`apply_backward` to recompute exact inverses on a new base state and skip missing dependent targets cleanly; `PluginOp` entries from reloaded or unmounted generations become safe no-ops; compaction past `MAX_HISTORY_NODES = 1024` prunes oldest inactive leaves (or compacts the oldest root child on a linear chain).
- **Verification:** `blood check .` (`ok: check`), `blood lint .` (0 findings in `src/*.blood`; only the 4 pre-existing upstream advice items in `vendor/psychoscript/`), `blood test 'hippocompass.' --engine native` (`84/84` passed), and `python3 .agents/skills/agent-notes/scripts/agent_notes.py validate --root .`.
