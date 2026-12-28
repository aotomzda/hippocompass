---
status: implemented
category: architecture
topic: Default off-screen/sub-pixel deactivation and VM hibernation
scope:
  - "src/scene.blood"
  - "src/content.blood"
  - "src/node_runtime.blood"
  - "src/script_bridge.blood"
  - "src/psychoscript_tests.blood"
decided: 2026-12-28
supersedes: []
---

# Default off-screen/sub-pixel deactivation and VM hibernation

## Problem

This implements **Phase A** of [living persistent workspace and off-screen VM hibernation](../../proposed/architecture/2026-12-28-living-workspace-persistence-and-hibernation.md), plugging directly into `ElementScreenLod` from [unlimited zoom Stage 1 and togglable pen width mode](2026-12-28-unlimited-zoom-stage1-and-pen-width-mode.md). Previously, `ElementPause.mode` defaulted to `.Off`, every attached scripted `Element` eagerly booted a VM at startup regardless of visibility or screen size, and paused node VMs retained their PsychoScript heaps in RAM indefinitely. Phase B (durable versioned workspace disk persistence + spatial index) remains proposed.

## Decision

1. **Lifecycle defaults and flags (`src/scene.blood`, `src/script_bridge.blood`, `src/content.blood`):**
   - Default `ElementPause.mode` to `.Full`, add `keep_alive: bool = false`, and add `hibernate_ms: f64 = DEFAULT_HIBERNATE_MS` (`30_000.0`).
   - Add `hibernated: bool = false` to `ElementRuntime` and expose `keepAlive`, `hibernateMs`, and `runtime.hibernated` in `RootScene.node_snapshot_json`.
   - Accept `keepAlive`, `hibernateMs`, `hidden`, and `suspended` in `nodes.attachElement` / `nodes.setElement` (both inside `pause` and as top-level ergonomic options/patches).
   - Track `hibernated_states: Map<u64, str>`, `failed_node_vms: Set<u64>`, and `last_resolved_zoom: Option<f32>` on `ScriptUnit`, and `supports_hot_state: bool` on `NodeVmUnit`.
2. **Lazy VM boot (`src/node_runtime.blood`):**
   - Extract `boot_one_node_vm` (checking `__hippo_has_export("saveHotState")`, calling `loadHotState` before `enter()`/`ready()` when rehydrating).
   - In `boot_scripted_elements`, skip booting scripted `Element`s unless `keep_alive`, `pause.mode is .Off`, or `!(pause.manual is .Full)` and `classify_element_screen_lod(...) is .Full`. Non-eager nodes start marked `render_culled: true, logic_paused: true, hibernated: true` with zero VM allocated.
3. **Sub-pixel deactivation and true VM hibernation (`src/node_runtime.blood`):**
   - Update `resolve_unit_element_runtimes` to evaluate enclosing subtree bounds with `classify_element_screen_lod(..., prev_lod)` so both off-screen and sub-pixel (`< 36 px`) nodes auto-pause unless `keep_alive` is set (and `!(eff_manual is .Full)`).
   - Keep `skip` guard disabled while any live `supports_hot_state` VM has `pause_started_ms is .Some(_)` so hibernation timers always advance.
   - Add `hibernate_node_vm` (calls `saveHotState` capped at `MAX_HIBERNATED_STATE_BYTES = 65_536`, stores snapshot in `hibernated_states`, calls `dispose_node_vm_unit` to run `exit()` and drop the VM heap) and `rehydrate_node_vm` (restores snapshot via `loadHotState` on approach or signal wake).
   - Trigger hibernation only when `unit.supports_hot_state && pause.hibernate_ms > 0.0` and either manually suspended (`eff_manual is .Full`) or `paused_elapsed >= pause.hibernate_ms`. Scripts without `saveHotState` (such as `scripts/proof/card.js`) pause in RAM cleanly without unloading.
   - Update `apply_uniform_wake` to rehydrate hibernated scripted roots before delivering pending signals/work, and clean up `hibernated_states` / `failed_node_vms` when elements are removed.

## Alternatives considered

- **Hibernate all paused VMs even without `saveHotState`** — strongest case: maximum RAM reclamation. Rejected because stateful scripts without `saveHotState` (e.g., `scripts/proof/card.js`) would lose in-memory state and duplicate child elements on re-enter.
- **Unconditionally boot every scripted node at mount, then hibernate** — strongest case: simpler `boot_scripted_elements`. Rejected because a long-running workspace with hundreds of off-screen historical nodes would spike startup time and memory.
- **Drop `keepAlive` and require `pause: { mode: "off" }`** — strongest case: fewer fields. Rejected because `keepAlive: true` cleanly expresses Godot `PROCESS_MODE_ALWAYS`-style background opt-in without disabling off-screen render culling.

## Consequences

- **Benefit:** Off-screen and sub-pixel scripted nodes stop both rendering and logic by default, do not boot VMs until approached or woken, and unload their heaps after `hibernateMs` (or immediately on `suspended: true`) while preserving state across `saveHotState`/`loadHotState` and signal wakes. `keepAlive: true` cleanly keeps background logic alive while still culling rendering off-screen.
- **Cost / trade-off:** `resolve_element_runtimes` and `apply_uniform_wake` now carry `needs { std.sys.Clock }`. Snapshot rehydration incurs one VM boot on first approach or signal wake after hibernation. Disk persistence across restarts remains Phase B.
- **Verification:** `blood check .`, `blood lint .`, and `blood test 'hippocompass.' --engine native` (including the end-to-end Phase A test in `src/psychoscript_tests.blood` covering lazy boot, `keepAlive`, approach boot, sub-pixel auto-hibernation, `loadHotState` rehydration, and manual suspend + signal wake). Related: [host-managed node runtime](2026-12-24-host-managed-node-runtime.md), [unlimited zoom Stage 1 and togglable pen width mode](2026-12-28-unlimited-zoom-stage1-and-pen-width-mode.md).
