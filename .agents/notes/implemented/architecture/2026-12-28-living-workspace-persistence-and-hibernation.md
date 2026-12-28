---
status: implemented
category: architecture
topic: Living persistent workspace and off-screen VM hibernation
scope:
  - "src/spatial.blood"
  - "src/workspace_store.blood"
  - "src/paths.blood"
  - "src/host.blood"
  - "src/main.blood"
  - "src/scene.blood"
  - "src/selection.blood"
  - "src/view.blood"
  - "src/extensions.blood"
  - "src/node_runtime.blood"
  - "src/content.blood"
  - "src/script_bridge.blood"
  - "src/drawing.blood"
  - "src/tools.blood"
  - "src/psychoscript_tests.blood"
  - "docs/specs/architecture.md"
  - "docs/specs/scripting.md"
  - "docs/internals/script-runtime.md"
  - "docs/planning/roadmap.md"
  - "docs/history/changelog.md"
decided: 2026-12-28
supersedes: []
---

# Living persistent workspace and off-screen VM hibernation

## Problem

In design alignment on 2026-12-28, the user clarified that Hippocompass is intended to be an ongoing, evolving workspace that retains everything placed on it—not only undo-tree history—unless the user explicitly deletes, hides, or suspends it. At the same time, off-screen scenes and nodes that do not opt into running in the background should stop both rendering and logic so system resources stay focused on what is on screen.

The existing [empty workspace invariant](../feature/2026-12-22-empty-workspace-invariant.md) only specifies a clean Day-0 blank canvas (no hardcoded host furniture or hidden default script VMs when nothing is configured); it was never meant to enforce ephemeral sessions. Previously only `config.json` and camera pose (`state/workspace-view.json`) persisted on disk, `ElementPause.mode` defaulted to `"off"`, paused node VMs retained their heaps in RAM forever, top-level `Content` units had no spatial bounds, and visibility resolution and hit-testing scanned all `Element`s and strokes linearly.

## Decision

Implemented across three verified milestones on 2026-12-28 (Phase A commit `04804b3`, Phase B1 commit `e875602`, and Phase B2):

1. **Phase A — Default off-screen/sub-pixel pause, lazy VM boot, and node-VM hibernation** (logged in [2026-12-28-offscreen-deactivation-and-vm-hibernation.md](2026-12-28-offscreen-deactivation-and-vm-hibernation.md)): defaulted `ElementPause.mode` to `.Full` with `keep_alive` and `hibernate_ms` (`DEFAULT_HIBERNATE_MS = 30_000.0`), skipped booting off-screen/sub-pixel scripted `Element`s unless opted in, integrated `ElementScreenLod` enclosing subtree bounds, and added `saveHotState`/`loadHotState` VM hibernation (`<= 64 KiB`) + `exit()` unload + signal-wake rehydration.
2. **Phase B1 — Hierarchical O(visible) spatial index, explicit `LifecycleState`, and region-level scene hibernation** (`e875602`): added 9-level power-of-4 `SpatialIndex` (`src/spatial.blood`, cell sizes `64..4_194_304` + oversized bucket, `min_world_size` level skip) wired into `RootScene` (`query_visible_elements`, `is_after_in_preorder`), `hit_test_element` (`src/selection.blood`), and `DrawingDocument.hit_test` (`src/drawing.blood`). Added four-state `LifecycleState` (`Active`, `KeepAlive`, `Hidden`, `Suspended`) emitted as `lifecycleState` on `.Content` and `.Element` snapshots, `RenderNodeKind.Content` region culling in `src/view.blood`, optional `bounds`/`keepAlive`/`hidden`/`suspended`/`hibernateMs` on `scene.nodes` (`src/extensions.blood`), `hibernate_script_unit`/`rehydrate_script_unit` (`src/content.blood`), region-level one-check deactivation/hibernation, and an O(visible + active) steady-state spatial fast-path in `resolve_unit_element_runtimes` (`src/node_runtime.blood`).
3. **Phase B2 — Durable versioned workspace persistence (`state/workspace.json`, schema v1)**: added `WorkspaceStore` / `WorkspaceSnapshot` (`src/workspace_store.blood`) and `Paths.workspace` / `HIPPOCOMPASS_WORKSPACE` / `resolved_workspace_path` (`src/paths.blood`) persisting completed ink strokes + pen defaults (`widthMode`), host-owned placed `Element` nodes (`bounds`, `props`, `groups`, `pause`/lifecycle flags), and `ScriptUnit` entries with bounds, lifecycle flags, and unit + key-indexed node-VM `saveHotState` snapshots via atomic writes. Wired `HostState.load` / `save_workspace` / `flush_workspace` (`src/host.blood`), `CMD_WORKSPACE_SAVE` (`"workspace.save"`, `src/tools.blood`), `main.blood` flushes (on `is_up`/`is_tick`/`pending_workspace_save` and clean exit), and restart hot-state rehydration in `src/content.blood` and `src/node_runtime.blood`. Preserves the Day-0 empty workspace invariant: a missing `workspace.json` loads silently as `.None` and is never created until the workspace is mutated or `workspace.save` is invoked.

## Alternatives considered

- **Keep all workspace content session-only** — strongest case: simplest host with no migration or serialization complexity. Rejected because the workspace must keep everything the user places on it across sessions unless deleted, hidden, or suspended.
- **Keep paused node VMs frozen in memory indefinitely** — strongest case: instant wake with zero snapshot/rehydrate latency (Stage 1 behavior in [2026-12-24-host-managed-node-runtime.md](2026-12-24-host-managed-node-runtime.md)). Rejected as the sole mechanism for a long-running workspace because hundreds of historical nodes would accumulate unbounded heap memory.
- **Leave top-level `Content` units always live without spatial bounds** — strongest case: no changes needed to `ScriptUnit` or `RootScene` lifecycle. Rejected because entire off-screen scenes need to deactivate as a unit so resources concentrate on the on-screen scene and nodes.

## Consequences

- **Benefit:** Hippocompass now retains user-placed nodes, ink strokes, pen defaults, bounded scenes, lifecycle flags, and VM hot state across restarts while keeping CPU and memory usage proportional to on-screen and explicitly `keepAlive` items via region-level hibernation and the hierarchical spatial index. Day-0 blank startup remains zero-VM and zero-file.
- **Cost / trade-off:** Adds a versioned `workspace.json` persistence schema (v1), `saveHotState`/`loadHotState` snapshot/rehydration latency on approach or wake, incremental `SpatialIndex` maintenance on node/stroke edits, and scene-level lifecycle bookkeeping.
- **Verification:** Phase A (`04804b3`, 97/97), Phase B1 (`e875602`, 100/100 including 5,000-item `SpatialIndex` test and bounded `scene.nodes` region hibernation round-trip), and Phase B2 (`blood check .`, `blood lint .` with 0 findings in `src/*.blood`, `blood test 'hippocompass.' --engine native` 103/103 including `WorkspaceSnapshot` round-trip, Day-0 no-write invariant, and full Session 1 → 2 → 3 restart + deletion persistence test).
