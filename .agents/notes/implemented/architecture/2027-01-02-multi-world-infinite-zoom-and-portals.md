---
status: implemented
category: architecture
topic: multi-world infinite zoom and portals
scope:
  - "src/space.blood"
  - "src/camera.blood"
  - "src/tools.blood"
  - "src/host.blood"
  - "src/view.blood"
  - "src/workspace_store.blood"
decided: 2027-01-02
supersedes: []
---

# Multi-world, telescoping infinite zoom, and nested portal child worlds

## Problem

Hippocompass currently models `World` as an id-only record (`src/world.blood`) inside a single flat `HostState`, clamps zoom to `[1e-6, 1e6]` (`src/camera.blood`), and only rebases into manually created `CoordinateFrame` nodes. Users want both multiple independent worlds and primarily nested/portal child worlds with true infinite zoom—without hurting frame time, precision, or memory usage.

## Decision

Unify multi-world isolation, true infinite zoom, and nested portal child worlds across three incremental milestones inside one cohesive spatial engine:

1. **Milestone 1 — `SpaceFrame` / `WorldRecord` foundation & multi-world hot-swap (`src/space.blood`, `src/tools.blood`, `src/host.blood`):**
   - Introduce `src/space.blood` with `FrameId`, `SpaceFrame`, `FrameImpostor` (`<= 16` simplified frame-local proxy prims), `WorldPortal`, `PortalHop`, `SpaceTree`, `WorldMeta`, and `WorldRecord`.
   - Keep `HostState` as the active-world kernel holding global OS services (`Viewport`, `ConfigStore`, `KeymapState`, `InputStateMachine`, `CommandRegistry`, `SlotRegistry`, `OverlayRegistry`, `SvgTextureCache`, extensions, `OpenCode`) alongside `worlds: Map<u64, WorldRecord>` and zero-clone `std.mem.replace` hot-swap helpers (`create_world`, `switch_world`, `switch_world_internal`, `list_worlds_json`).
   - Add built-in commands `world.create`, `world.switch`, `world.list`, `world.createPortal`, `world.enterPortal`, and `world.exitPortal` (wiring `world.list` to log `list_worlds_json()`).
2. **Milestone 2 — Telescoping `SpaceFrame` & true infinite zoom (`src/camera.blood`, `src/host.blood`, `src/view.blood`):**
   - Use exact power-of-2 telescoping tiers (`SPACE_TIER_STEP_EXP = 20`, `2^20 = 1_048_576`, encompassing the existing `[1e-6, 1e6]` band inside the root frame).
   - Add `CameraController.zoom_by_log_delta_unclamped_preview` and optional backward-compatible `ViewState.{world_id, frame_id, depth_exp}` fields (literal `1u64` / `0i64` defaults, omitted when default so existing v1/v2 JSON stays unchanged).
   - Route wheel zooming in `HostState.handle_wheel` through `zoom_infinite_at_screen` (materializing child/parent frames lazily, adjusting empty root `depth_exp` in place, pruning empty leaf frames on zoom-out, and enforcing `MAX_SPACE_LRU_CACHES = 16` LRU cache eviction).
   - Keep the existing single-frame fast path untouched; when multiple frames exist, render up to `MAX_ANCESTOR_SUPERZOOM_HOPS = 4` ancestor frames via step-by-step `superzoom` clipping (`editor.ink.ancestors`) and up to `MAX_DESCENDANT_RENDER_DEPTH = 4` visible descendant frames using `< 36 px` cached `FrameImpostor` proxies.
3. **Milestone 3 — Nested / portal child worlds & additive persistence (`src/host.blood`, `src/view.blood`, `src/workspace_store.blood`):**
   - Add `WorldPortal` creation, explicit `enter_portal_at` / `exit_portal`, and hysteresis-guarded `auto_portal_rebase` (`PORTAL_ENTER_COVERAGE = 0.85`, `PORTAL_EXIT_COVERAGE = 0.55`, `portal_stack` on `CameraController`).
   - Render portals in `draw_world_portals` (skip `< 2 px`/off-screen, draw O(1) bordered impostor `< 36 px` or at `MAX_PORTAL_DEPTH = 4` / recursive self-portal guard, otherwise borrow dormant `WorldRecord` read-only and recurse clipped/unclipped).
   - Extend `WorkspaceSnapshot` and `WorkspaceStore` additively with optional `spaceFrames`, `portals`, and secondary `worlds` manifest (saving secondary worlds to `<workspace_dir>/worlds/world-<id>.json`, keeping `state.workspace_store` active on `HostState` across world switches so saving inside a child world never overwrites root `state/workspace.json`, keeping top-level `ink`/`shapes` tied to `root_frame`, and rebuilding impostors for restored dormant frames).

## Alternatives considered

- **Global BigInt / arbitrary-precision coordinates on the render hot path:** Rejected because it slows every frame and defeats `f64`/`f32` GPU submission. Power-of-2 telescoping frames keep every hot-path value well-conditioned in `f64`/`f32`.
- **Single host-wide `UndoTree` across all worlds:** Rejected because independent per-world `HistorySession`s cleanly isolate undo/redo and allow one child world to be portaled in multiple locations.
- **Unbounded recursive portal rendering:** Rejected because self-portals or A↔B cycles would hang; capping `MAX_PORTAL_DEPTH = 4` and falling back to cached impostors guarantees bounded frame time.
- **Modifying `vendor/psychoscript/`:** Rejected to preserve the upstream minimal-patch invariant.

## Consequences

- **Benefits:** Removes the `[1e-6, 1e6]` zoom ceiling in both directions (verified past `10^30×` inward and `10^-30×` outward) with seamless `2^20` tier transitions, supports independent multi-world switching and nested/portal child worlds on the same spatial engine, and bounds per-frame cost via ancestor early-out, `< 36 px` impostor proxies, portal depth caps, and LRU tile eviction.
- **Costs / trade-offs:** Adds `src/space.blood` and per-world/per-frame swap bookkeeping in `HostState`, plus additive optional fields in `state/workspace.json` and `state/workspace-view.json` when non-default frames, portals, or secondary worlds are used. Also caught and fixed saving while inside a secondary world by keeping the root `WorkspaceStore` on `HostState` instead of swapping it out.
- **Verification:** Added 5 unit and headless `ui.Scene` integration tests in `src/host.blood` covering `10^30×` / `10^-30×` infinite zoom + anchor + empty-frame pruning, ancestor super-zoom / descendant impostor / LRU eviction, multi-world isolation, nested portal rendering + `MAX_PORTAL_DEPTH` cycle cap + hysteresis rebase, and additive persistence round-trip preserving the Day-0 blank invariant. Follow-up closed 6 end-to-end UX/rendering gaps (scientific `format_scale_label`, `append_camera_space_json` shared with `@app/camera.get()`, unbounded `@app/camera.zoomAt` & `CMD_CAMERA_ZOOM`, `HostState.reset_to_root_space`, `menu-button`/`zui-nav` scale badges, `hw_w`-padded ancestor super-zoom clipping, deep-tier `RootScene` `Element` gating, and `128 * 2^-20` grid-snapped child origins) with 2 additional regression tests (`src/host.blood`, `src/psychoscript_tests.blood`). Verified with `node --check scripts/nodes/menu-button/init.js && node --check scripts/extensions/zui-nav/init.js`, `blood check .` (`ok: check`), `blood lint .` (0 findings in `src/*.blood`; 5 unchanged upstream `advice` items in `vendor/psychoscript/`), and `blood test 'hippocompass.' --engine native` (`ok listed=0 picked=187 executed=187 passed=187 failed=0 skipped=0 refused=0`).
