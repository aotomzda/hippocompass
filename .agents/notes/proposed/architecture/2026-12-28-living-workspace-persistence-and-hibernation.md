---
status: proposed
category: architecture
topic: Living persistent workspace and off-screen VM hibernation
scope:
  - "src/host.blood"
  - "src/scene.blood"
  - "src/node_runtime.blood"
  - "src/content.blood"
  - "src/drawing.blood"
  - "docs/specs/architecture.md"
  - "docs/specs/scripting.md"
  - "docs/planning/roadmap.md"
decided: 2026-12-28
supersedes: []
---

# Living persistent workspace and off-screen VM hibernation

## Problem

In design alignment on 2026-12-28, the user clarified that Hippocompass is intended to be an ongoing, evolving workspace that retains everything placed on it—not only undo-tree history—unless the user explicitly deletes, hides, or suspends it. At the same time, off-screen scenes and nodes that do not opt into running in the background should stop both rendering and logic so system resources stay focused on what is on screen.

The existing [empty workspace invariant](../../implemented/feature/2026-12-22-empty-workspace-invariant.md) only specifies a clean Day-0 blank canvas (no hardcoded host furniture or hidden default script VMs when nothing is configured); it was never meant to enforce ephemeral sessions. However, today only `config.json` and camera pose (`state/workspace-view.json`) persist on disk, `ElementPause.mode` defaults to `"off"`, paused node VMs retain their heaps in RAM forever, top-level `Content` units have no spatial bounds, and visibility resolution scans all `Element`s linearly.

This proposal records the agreed architectural direction and is intentionally parked in `proposed/` while we first clear the `@rune/ui` and `ScriptUnit` host-bridge roadblocks in [2026-12-28-rune-ui-bridge-parity-and-fixes.md](../../implemented/architecture/2026-12-28-rune-ui-bridge-parity-and-fixes.md).

## Decision

Proposed direction to refine and approve after the `@rune/ui` bridge parity work lands:

1. **Durable versioned workspace persistence:** Extend persistence beyond `state/workspace-view.json` with a versioned workspace store covering placed scenes/nodes, world `bounds`, `props`/hot state, `hidden`/`suspended`/`keepAlive` flags, and ink strokes so everything placed on the canvas survives restarts unless deleted, hidden, or suspended.
2. **Default off-screen auto-deactivation:** Change off-screen deactivation to `full` pause (both rendering and logic stopped) by default, unless a scene or node explicitly opts into `keepAlive` / background execution.
3. **Lazy VM boot and true hibernation:** Avoid booting VMs for off-screen nodes at startup; when a node is suspended or remains off-screen, snapshot its hot state (`saveHotState`) and unload its VM to free RAM, rehydrating transparently (`loadHotState`) when the camera approaches it or a signal wakes it.
4. **Scene/region-level spatial activation and spatial index:** Give placed scenes/regions world bounds so entire off-screen areas can deactivate in one check, distinguish four explicit lifecycle states (**Active** on-screen, **Keep-Alive** off-screen logic only, **Hidden / Suspended** saved and unloaded, **Deleted**), and back visibility queries with an O(visible) spatial index (grid/quadtree) as total workspace history grows.

## Alternatives considered

- **Keep all workspace content session-only** — strongest case: simplest host with no migration or serialization complexity. Rejected because the workspace must keep everything the user places on it across sessions unless deleted, hidden, or suspended.
- **Keep paused node VMs frozen in memory indefinitely** — strongest case: instant wake with zero snapshot/rehydrate latency (the current Stage 1 behavior in [2026-12-24-host-managed-node-runtime.md](../../implemented/architecture/2026-12-24-host-managed-node-runtime.md)). Rejected as the sole mechanism for a long-running workspace because hundreds of historical nodes would accumulate unbounded heap memory.
- **Leave top-level `Content` units always live without spatial bounds** — strongest case: no changes needed to `ScriptUnit` or `RootScene` lifecycle. Rejected because entire off-screen scenes need to deactivate as a unit so resources concentrate on the on-screen scene and nodes.

## Consequences

- **Benefit:** Aligns Hippocompass with a permanent, evolving workspace that retains all user-placed scenes, nodes, and ink while keeping CPU and memory usage proportional to on-screen and explicitly keep-alive items.
- **Cost / trade-off:** Introduces a versioned workspace persistence schema and migrations, VM snapshot/rehydration latency on approach or wake, scene-level bounds/lifecycle bookkeeping, and spatial-index maintenance.
- **Verification:** **Phase A landed** in [default off-screen/sub-pixel deactivation and VM hibernation](../../implemented/architecture/2026-12-28-offscreen-deactivation-and-vm-hibernation.md) (default `pause.mode = "full"`, `keepAlive`, lazy VM boot, `ElementScreenLod` sub-pixel deactivation, and `saveHotState`/`loadHotState` VM hibernation + signal-wake rehydration). **Phase B remains proposed:** durable versioned workspace disk store covering placed scenes/nodes, bounds, props, hot-state snapshots, lifecycle flags, and ink strokes, plus an O(visible) spatial index.
