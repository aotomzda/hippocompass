---
status: proposed
category: architecture
topic: Composable State transforms for scene.nodes and host registries
scope:
  - "src/tools.blood"
  - "src/overlays.blood"
  - "src/script_bridge.blood"
  - "src/extensions.blood"
  - "src/content.blood"
  - "src/host.blood"
  - "src/psychoscript_tests.blood"
  - "scripts/nodes/help-button/init.js"
  - "docs/specs/architecture.md"
  - "docs/specs/scripting.md"
  - "docs/internals/script-runtime.md"
  - "docs/history/changelog.md"
decided: 2026-12-28
supersedes: []
---

# Composable `State` transforms for `scene.nodes` and host registries

## Problem

Following [OpenCode Reloaded](../../../../docs/references/opencode-reloaded.md), this proposal improves the recently landed `scene.nodes` and anchored `help-button` architecture ([2026-12-28-configurable-root-scene-nodes-and-help-button.md](../../implemented/architecture/2026-12-28-configurable-root-scene-nodes-and-help-button.md)) by replacing imperative in-place registry mutation with composable, deterministic `State` transforms.

Four concrete issues exist in the current implementation:

1. `CommandRegistry`, `SlotRegistry`, and `OverlayRegistry` are mutated imperatively in place across VMs and cleaned up via ad-hoc `remove_owned_except` sweeps plus special-cased same-owner cross-generation replacement (`CommandRegistry.register_script` in [src/tools.blood](../../../../src/tools.blood)).
2. Command ownership is load-order-sensitive: `help-button` only defers `help.toggle` to an extension because [src/host.blood](../../../../src/host.blood) happens to run `--extensions` before `scene_nodes_reconcile`; adding or reloading an extension later or in another order still breaks deterministic resolution.
3. Plugins cannot compose transformations over shared registries (e.g., overriding a fallback command, reordering/relabeling/hiding another plugin's `menu.hold` slot, or patching overlay z-order) without losing those changes when the upstream plugin hot-reloads.
4. Separately, [src/extensions.blood](../../../../src/extensions.blood) invokes `"__hippo_fire_config_changed"` instead of `"__hippo_fire_config"` ([src/script_bridge.blood](../../../../src/script_bridge.blood)), so `@app/config.changed` silently never fires in `--extensions` or `scene.nodes`.

Allowed scope boundary: refactor `CommandRegistry`, `SlotRegistry`, and `OverlayRegistry` onto the deterministic `State` (`initial()` + ordered owner-tagged transforms + `reload()`) pattern, expose `{ fallback?, priority? }` on `@app/commands.register` and declarative `patch`/`hide` transforms on `@app/slots` (plus `patch` on `@app/overlays`), update `scripts/nodes/help-button/init.js` to register its default stub with `{ fallback: true }`, fix `__hippo_fire_config` for extensions and `scene.nodes`, add tests, and mechanically sync living docs and changelog. Keep `RootScene` controllers, `KeymapState`, `ContentUnit`/`ExtensionUnit` runtime unification, and user session state (`DrawingDocument`, `Camera`, `FocusedTextInput`) out of scope for this pass.

## Decision

1. **Pure-Blood declarative `State` transform pattern for `CommandRegistry`, `SlotRegistry`, and `OverlayRegistry` (`src/tools.blood`, `src/overlays.blood`):**
   - Separate each registry into: (a) pure host `initial()` (built-in host commands; empty slots; empty overlays), (b) an owner- and generation-tagged `transforms` list carrying `(owner_content, generation, priority, seq, op)`, and (c) deterministic `reload()` that rebuilds `entries` from `initial()` by replaying transforms in sorted `(priority, owner_content, seq)` order in pure Blood (zero cross-VM re-entry, preserving sandbox isolation and zero-per-frame-VM invariants).
   - **`CommandRegistry` (`src/tools.blood`):** transforms support `Register { id, handler_export, lane, fallback }` with optional `priority` (default `0`; `fallback: true` sorts below normal transforms and only populates `id` when absent). Built-in commands from `initial()` are always immutable; colliding non-fallback transforms from distinct owners at the same priority remain deterministic/fail-closed; higher-priority or non-fallback transforms cleanly supersede `fallback: true` stubs regardless of mount/reload order, and removing the override automatically restores the fallback stub on `reload()`.
   - **`SlotRegistry` (`src/tools.blood`):** transforms support `Upsert(SlotEntry)` (backing existing `slots.contribute`), `Patch { slot, id, label?, when?, order? }`, and `Hide { slot, id }`, allowing policy/profile extensions or `scene.nodes` to adjust or hide another plugin's slot items deterministically across hot reloads of either plugin.
   - **`OverlayRegistry` (`src/overlays.blood`):** transforms support `Open(OverlayEntry)` (backing `overlays.open`/`update`) and `Patch { id, anchor_x?, anchor_y?, z_order?, hidden? }`; runtime modal `escape` dismissal removes/dismisses the topmost active modal entry without breaking rebuild determinism.
2. **Bridge & lifecycle integration (`src/script_bridge.blood`, `src/content.blood`, `src/extensions.blood`, `src/host.blood`):**
   - Extend `@app/commands.register(id, handler, opts?)` with optional `{ lane?, fallback?, priority? }`.
   - Add `@app/slots.patch(slot, id, patch, opts?)` and `@app/slots.hide(slot, id, opts?)` (preserving backward compatibility with `contribute`/`remove`/`list`).
   - Add `@app/overlays.patch(id, patch, opts?)` (preserving backward compatibility with `open`/`update`/`close`/`list`).
   - On candidate commit: drop prior-generation transforms for `owner_content` and call `reload()` on `commands`, `slots`, and `overlays` (replacing ad-hoc entry mutation and `CommandRegistry.register_script` cross-generation special-casing). On rollback: discard candidate-generation transforms. On unmount/disable: drop all transforms for `owner_content` and call `reload()`.
   - Fix `units_fire_config_changed` in [src/extensions.blood](../../../../src/extensions.blood) to invoke `"__hippo_fire_config"` matching [src/script_bridge.blood](../../../../src/script_bridge.blood) and [src/content.blood](../../../../src/content.blood).
3. **Order-independent `help-button` (`scripts/nodes/help-button/init.js`):**
   - Register the default stub with `cmds.register(cfg.command, "onHelpToggle", { fallback: true })` so any extension or `scene.nodes` unit registering `help.toggle` (or a custom `cfg.command`) automatically takes precedence regardless of startup or hot-reload order, and removing/disabling that provider automatically restores the fallback stub.
4. **Tests & mechanical doc alignment (`src/tools.blood`, `src/overlays.blood`, `src/psychoscript_tests.blood`, `docs/specs/{architecture,scripting}.md`, `docs/internals/script-runtime.md`, `docs/history/changelog.md`):**
   - Unit tests for deterministic `State.reload()` on `CommandRegistry` (fallback vs. override, built-in immutability, unload restores fallback, order independence), `SlotRegistry` (`Upsert` + `Patch` + `Hide` surviving upstream reload), and `OverlayRegistry` (`Open` + `Patch` + modal escape).
   - End-to-end PsychoScript tests verifying: `help-button` mounted before an extension providing `help.toggle` (and vice versa) resolves to the extension, disabling the extension restores `help-button`'s fallback stub, cross-plugin `slots.patch`/`slots.hide` survives upstream extension reload, and `@app/config.changed` fires in `scene.nodes` / `--extensions` VMs.

## Alternatives considered

- **Re-invoke JS transform closures across isolated VMs on every `State.reload()` (literal 1:1 port of OpenCode's single-heap JS closures)** — strongest case: arbitrary Turing-complete JS transform logic per rebuild. Rejected because Hippocompass isolates every unit in its own sandboxed PsychoScript VM (`caps: []`); re-entering N VMs over JSON bridges on every reload adds latency, re-entrancy complexity, and failure modes compared to pure-Blood declarative transform ops replayed in microseconds.
- **Convert all host state (including `RootScene` controllers, `KeymapState`, `ToolLayer`, `InputStateMachine`, and `ContentUnit`/`ExtensionUnit` unification) in one large refactor** — strongest case: uniform architecture across every subsystem immediately. Rejected because staging the `State` pattern on the three registries directly exercised by `scene.nodes`/`help-button` (`commands`, `slots`, `overlays`) keeps the change bounded, low-risk, and independently verifiable before expanding.
- **Keep imperative mutation and rely on startup load ordering (`--extensions` before `scene.nodes`)** — strongest case: zero additional code. Rejected because live hot-reload, late extension mounting, and cross-plugin slot/command overrides remain fragile and order-dependent.

## Consequences

- **Benefit:** Deterministic, order-independent command fallbacks/overrides and cross-plugin slot/overlay composition across hot reloads; eliminates cross-generation replacement special cases and load-order hacks; fixes silent `@app/config.changed` drop in extensions and `scene.nodes`; preserves zero-per-frame VM re-entry and full backward compatibility for existing scripts.
- **Cost / trade-off:** Each of the three registries retains both its `transforms` list and derived `entries` snapshot (modest memory overhead for tens of entries) and runs an O(T log T) pure-Blood rebuild on mutation/reload; remaining registries (`Background`/`Grid` controllers, `KeymapState`, `InputStateMachine`) stay on their existing paths until a follow-up pass.
- **Verification:** Planned — `blood check .`, `blood lint .` (0 findings in `src/*.blood`), `blood test 'hippocompass.' --engine native`, and `python3 .agents/skills/agent-notes/scripts/agent_notes.py validate --root .`.
