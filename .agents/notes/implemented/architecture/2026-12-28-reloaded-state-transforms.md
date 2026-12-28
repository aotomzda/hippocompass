---
status: implemented
category: architecture
topic: Composable State transforms and unified ScriptUnit runtime
scope:
  - "src/tools.blood"
  - "src/overlays.blood"
  - "src/script_bridge.blood"
  - "src/content.blood"
  - "src/extensions.blood"
  - "src/node_runtime.blood"
  - "src/host.blood"
  - "src/view.blood"
  - "src/psychoscript_tests.blood"
  - "src/perf_tests.blood"
  - "scripts/nodes/help-button/init.js"
  - "docs/specs/architecture.md"
  - "docs/specs/scripting.md"
  - "docs/internals/script-runtime.md"
  - "docs/history/changelog.md"
decided: 2026-12-28
supersedes: []
---

# Composable `State` transforms and unified `ScriptUnit` runtime

## Problem

Following [OpenCode Reloaded](../../../../docs/references/opencode-reloaded.md), this change improves the `scene.nodes` and anchored `help-button` architecture ([2026-12-28-configurable-root-scene-nodes-and-help-button.md](2026-12-28-configurable-root-scene-nodes-and-help-button.md)) by replacing imperative in-place registry mutation with composable, deterministic `State` transforms and unifying the duplicated script unit runtimes (`ContentUnit` and `ExtensionUnit`) into one `ScriptUnit` runtime.

Five concrete issues existed:

1. `CommandRegistry`, `SlotRegistry`, and `OverlayRegistry` were mutated imperatively in place across VMs and cleaned up via ad-hoc `remove_owned_except` sweeps plus special-cased same-owner cross-generation replacement (`CommandRegistry.register_script` in [src/tools.blood](../../../../src/tools.blood)).
2. Command ownership was load-order-sensitive: `help-button` only deferred `help.toggle` to an extension because [src/host.blood](../../../../src/host.blood) ran `--extensions` before `scene_nodes_reconcile`.
3. Plugins could not compose transformations over shared registries (e.g., overriding a fallback command, reordering/relabeling/hiding another plugin's `menu.hold` slot, or patching overlay z-order) without losing those changes when the upstream plugin hot-reloaded.
4. [src/extensions.blood](../../../../src/extensions.blood) invoked `"__hippo_fire_config_changed"` instead of `"__hippo_fire_config"` ([src/script_bridge.blood](../../../../src/script_bridge.blood)), so `@app/config.changed` silently never fired in `--extensions` or `scene.nodes`.
5. `ContentUnit` ([src/content.blood](../../../../src/content.blood)) and `ExtensionUnit` ([src/extensions.blood](../../../../src/extensions.blood), shared by `--extensions` and `scene.nodes`) duplicated VM boot/reload/unmount, bridge take/return, surface caching, command/action dispatch, and config-change delivery across three separate runtime slots (`state.content`, `state.extensions.units`, `state.scene_nodes.units`), preventing extensions and `scene.nodes` from using `saveHotState`/`loadHotState`, `exit()`, `@app/signals`, per-Element `node_vms`, or `@app/nodes.events`.

`RootScene` controllers, `KeymapState`, `ToolLayer` scripted tools, `InputStateMachine`, and user session state (`DrawingDocument`, `Camera`, `FocusedTextInput`) were kept out of scope.

## Decision

1. **Pure-Blood declarative `State` transforms (`src/tools.blood`, `src/overlays.blood`):**
   - Separated `CommandRegistry`, `SlotRegistry`, and `OverlayRegistry` into pure host `initial()`, owner- and generation-tagged `transforms` `(owner_content, generation, priority, seq, op)`, and deterministic pure-Blood `reload()` sorted by `(priority, owner_content, seq)` with zero cross-VM re-entry.
   - `CommandRegistry`: added `CommandTransformOp.Register { id, handler_export, lane, fallback }` and `CommandRegistry.register_script_opts`. Built-ins remain immutable; non-fallback transforms replay in ascending priority (equal-priority foreign collisions fail closed; higher priority wins); `fallback: true` transforms replay in descending priority only where `id` is absent. Unregistering/unloading an override restores the fallback on `reload()`.
   - `SlotRegistry`: added `SlotTransformOp` (`Upsert`, `Patch`, `Hide`) plus `SlotRegistry.patch` and `SlotRegistry.hide`. `Upsert` replays before `Patch`/`Hide`, so cross-plugin patches survive upstream reloads and revert cleanly when the policy owner unmounts.
   - `OverlayRegistry`: added `OverlayTransformOp` (`Open`, `Patch`) plus `OverlayRegistry.patch` (supporting `anchor_x`, `anchor_y`, `z_order`, and `hidden` filtering) and `clear_overlay_registry` for test cleanup. `close_modal_on_escape` removes the topmost modal's `Open` transform so `reload()` does not resurrect it.
2. **Unified `ScriptUnit` runtime and thin source pipelines (`src/content.blood`, `src/extensions.blood`, `src/script_bridge.blood`, `src/node_runtime.blood`, `src/host.blood`, `src/view.blood`):**
   - Replaced `ContentUnit`, `ExtensionUnit`, and the three separate runtime slots with a single `ScriptUnit` tagged by `UnitOrigin` (`.Tool | .Extension | .SceneNode`) stored in `HostState.units: Vec<ScriptUnit>`.
   - Kept `--tool` (`HostState.tool_dir`), `--extensions` (`ExtensionsPipeline`), and `scene.nodes` (`SceneNodesPipeline`) as thin declarative reconcilers calling `reconcile_origin_units` / `mount_or_reload_unit` / `unmount_unit`. Fixed `extensions_load_or_reload` to reconcile when the last extension directory disappears.
   - Every unit shares the full transactional lifecycle: optional `saveHotState`/`loadHotState`, `enter(props?)`, `boot_scripted_elements`, `ready()`, `has_node_event_listeners`, atomic commit (dispose old-gen `node_vms`, prune prior-gen owned scene/tools/signals/input_state, drop prior-gen registry transforms and call `reload()`, drain `pending_command_runs`), rollback on failure, and bottom-up `unmount_unit` invoking optional `exit()` once and dropping all owned transforms.
   - Updated `bridge_from_state`, `bridge_take_from_state`, and `bridge_return_to_state` to resolve the owning unit in `state.units` by `ScriptScope.content_id()` for O(1) zero-clone take/return.
   - Unified `src/node_runtime.blood`, `src/content.blood` (`drain_unit_signals`, `drain_node_events`, `units_fire_config_changed` invoking `"__hippo_fire_config"`, `dispatch_scripted_tool_event`, `dispatch_script_raw_args`), and `src/view.blood` (`draw_element_node`, `lookup_surface_input*`, unique keys for multiple failed `.Content` error cards with `CONTENT_ERROR_KEY` preserved for the first) over `state.units` with immediate O(1) returns when `state.units.is_empty()`, deleting duplicated extension dispatch/surface/config-change helpers.
3. **Bridge API additions & order-independent `help-button` (`src/script_bridge.blood`, `scripts/nodes/help-button/init.js`):**
   - Extended `@app/commands.register(id, handler, opts?)` with optional `{ lane?, fallback?, priority? }`.
   - Added `@app/slots.patch(slot, id, patch, opts?)`, `@app/slots.hide(slot, id, opts?)`, and `@app/overlays.patch(id, patch, opts?)`.
   - Updated [scripts/nodes/help-button/init.js](../../../../scripts/nodes/help-button/init.js) to call `cmds.register(cfg.command, "onHelpToggle", { fallback: true })`.
4. **Tests & docs:**
   - Added unit tests for `CommandRegistry`, `SlotRegistry`, and `OverlayRegistry` `State.reload()` semantics (`src/tools.blood`, `src/overlays.blood`).
   - Updated existing tests in `src/extensions.blood`, `src/perf_tests.blood`, and `src/psychoscript_tests.blood` for `state.units`, and added an end-to-end test verifying order-independent `help-button` fallback/override/restore, cross-plugin slot/overlay patches surviving upstream reload, `@app/config.changed` in extensions and `scene.nodes`, and unified `ScriptUnit` capabilities (`saveHotState`/`loadHotState`, `exit()`, per-Element `node_vms`, `@app/signals`) in `--extensions`.
   - Synced [docs/specs/architecture.md](../../../../docs/specs/architecture.md), [docs/specs/scripting.md](../../../../docs/specs/scripting.md), [docs/internals/script-runtime.md](../../../../docs/internals/script-runtime.md), and [docs/history/changelog.md](../../../../docs/history/changelog.md).

## Alternatives considered

- **Re-invoke JS transform closures across isolated VMs on every `State.reload()` (literal 1:1 port of OpenCode's single-heap JS closures)** — strongest case: arbitrary Turing-complete JS transform logic per rebuild. Rejected because Hippocompass isolates every unit in its own sandboxed PsychoScript VM (`caps: []`); re-entering N VMs over JSON bridges on every reload adds latency, re-entrancy complexity, and failure modes compared to pure-Blood declarative transform ops replayed in microseconds.
- **Convert all host state (including `RootScene` controllers, `KeymapState`, `ToolLayer`, and `InputStateMachine`) in one large refactor** — strongest case: uniform architecture across every subsystem immediately. Rejected because staging the `State` pattern on the three registries directly exercised by `scene.nodes`/`help-button` (`commands`, `slots`, `overlays`) keeps the change bounded and independently verifiable before expanding.
- **Defer `ContentUnit`/`ExtensionUnit` unification to a separate pass** — strongest case: smaller initial diff focused strictly on the three registries. Rejected because the user explicitly requested unification and keeping two divergent unit runtimes would duplicate the new `State` transform commit/unmount lifecycle and keep extensions/`scene.nodes` as second-class VMs without `saveHotState`/`loadHotState`, `exit()`, `@app/signals`, or per-Element `node_vms`.
- **Keep imperative mutation and rely on startup load ordering (`--extensions` before `scene.nodes`)** — strongest case: zero additional code. Rejected because live hot-reload, late extension mounting, and cross-plugin slot/command overrides remain fragile and order-dependent.

## Consequences

- **Benefit:** Deterministic, order-independent command fallbacks/overrides and cross-plugin slot/overlay composition across hot reloads; single unified `ScriptUnit` lifecycle across `--tool`, `--extensions`, and `scene.nodes` (fixing `@app/config.changed` and giving all units hot state, `exit()`, signals, and per-Element node VMs); deletes duplicated extension dispatch, surface refresh, and config-change code; preserves O(1) empty-workspace fast paths, zero-per-frame VM re-entry, and backward compatibility for existing scripts.
- **Cost / trade-off:** Each of the three registries retains both its `transforms` list and derived `entries` snapshot (O(T log T) pure-Blood rebuild on mutation/reload); each `ScriptUnit` carries empty `signals`/`node_vms` containers even when unused; remaining host state (`Background`/`Grid` controllers, `KeymapState`, `ToolLayer` scripted tools, `InputStateMachine`) stays on existing paths until a follow-up pass.
- **Verification:** `blood check .` passed (`ok: check`); `blood lint .` reported 0 findings in `src/*.blood` (only the 4 existing upstream advice items in `vendor/psychoscript/`); `blood test 'hippocompass.' --engine native` passed (`74/74`, `0` failed, `0` skipped, `0` refused); `python3 .agents/skills/agent-notes/scripts/agent_notes.py validate --root .` passed.
