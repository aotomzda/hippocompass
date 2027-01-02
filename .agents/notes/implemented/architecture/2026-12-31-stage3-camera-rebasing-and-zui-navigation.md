---
status: implemented
category: architecture
topic: "stage3-camera-rebasing-and-zui-navigation"
scope:
  - "src/camera.blood"
  - "src/scene.blood"
  - "src/grid.blood"
  - "src/view.blood"
  - "src/tools.blood"
  - "src/host.blood"
  - "src/content.blood"
  - "src/script_bridge.blood"
  - "src/psychoscript_tests.blood"
  - "scripts/extensions/zui-nav/init.js"
  - "docs/specs/architecture.md"
  - "docs/specs/scripting.md"
  - "docs/internals/render-caching.md"
  - "docs/planning/roadmap.md"
  - "docs/references/stage3-zui-rebasing-research.md"
  - "docs/history/changelog.md"
decided: 2026-12-31
supersedes:
  - ".agents/notes/rejected/architecture/2026-12-28-unlimited-zoom-and-screen-size-lod.md"
---

# Stage 3 camera rebasing and ZUI navigation safeguards

## Problem

This completes the remaining scope narrowed from [unlimited zoom, screen-size tree LOD, and togglable pen width mode](../../rejected/architecture/2026-12-28-unlimited-zoom-and-screen-size-lod.md) (2026-12-28) after Stages 1 and 2 landed ([Stage 1](2026-12-28-unlimited-zoom-stage1-and-pen-width-mode.md), [Stage 2](2026-12-29-multiscale-ink-pyramid-and-log-zoom.md), [superzoom culling](2026-12-29-superzoom-spatial-culling-and-bvh.md)). Single-frame world coordinates bounded practical nesting depth, and there was no camera-anchor rebasing or desert-fog navigation aid (breadcrumbs, parent/frame jumps, logarithmic grid alpha wrapping, semantic landmarks).

Research reference: [Stage 3 ZUI rebasing research](../../../../docs/references/stage3-zui-rebasing-research.md). The user requested implementing both open proposals (auto-approved) on 2027-01-02.

## Decision

1. **Nested local coordinate frames and LCA conversion (`src/scene.blood`):**
   - Added `CoordinateFrame { offset_x, offset_y, scale }` (`f64`, positive finite scale), `MAX_FRAME_DEPTH = 64`, and optional `frame: Option<CoordinateFrame> = .None` on `NodeSpec`, `SceneNode`, and `SceneNodeSnapshot` (preserving frames across `clone_scene` and undo/redo `restore_subtree`).
   - Added `RootScene.{set_frame, node_frame, is_coordinate_frame, frame_parent, frame_chain, frame_breadcrumbs, relative_frame_transform, convert_point_between_frames, frame_child_at}`. Conversions walk step-by-step through the least common ancestor (LCA) without flattening through global root.
2. **Anchored camera pose, rebasing with hysteresis, and `ViewState` v1→v2 migration (`src/camera.blood`):**
   - Kept `@derive(Copy) struct Camera` compact (< 64 bytes) and added `CameraAnchor { node_id, node_key }` plus `anchor` / `pending_anchor_key` on `CameraController`.
   - Bumped `VIEW_STATE_SCHEMA_VERSION` to `2` with optional `"anchor_key"`, decoding both schema v1 (migrated cleanly to v2 with no anchor) and v2.
   - Added `rebase_camera_pose`, `resolve_pending_anchor`, `rebase_to_frame` (using `convert_point_between_frames` for center conversion), `auto_rebase` across `[0.25, 4.0]` with `REBASE_HYSTERESIS_FACTOR = 1.25` to prevent oscillation, and `world_view_transform`.
   - Updated `CameraController.reset()` to clear `anchor` and `pending_anchor_key`.
3. **Unbounded logarithmic grid wrapping (`src/grid.blood`, `src/view.blood`):**
   - Added `grid_world_octave_d` and `grid_minor_alpha` (smooth `[0.25, 1.0]` fade across each octave) plus `GridGeometry.{octave, minor_alpha}`, removing the `[MIN_ZOOM_F64, MAX_ZOOM_F64]` clamp from `grid_world_step_d` so arbitrary positive `f64` scales wrap cleanly.
   - Applied `ui.Color.scale_alpha(minor, geom.minor_alpha)` in `GridPrimCache.sync` and `draw_grid_geom`.
4. **ZUI navigation commands, landmarks, script bridges, and opt-in UI (`src/tools.blood`, `src/host.blood`, `src/content.blood`, `src/script_bridge.blood`, `scripts/extensions/zui-nav/init.js`):**
   - Added `camera.jumpToParent` and `camera.enterFrame` commands alongside `camera.zoomToFit`, `camera.zoomToSelection`, and `camera.jumpToRoot`, wired `auto_rebase` after wheel/`camera.zoom`, and resolved pending anchors in `sync_caches`.
   - Added `ZuiLandmark` / `compute_zui_landmarks_raw` / `HostState.compute_zui_landmarks` (capped at 16 nearest off-screen/sub-proxy clusters; excludes only manually hidden/suspended elements so off-screen/hibernated clusters remain discoverable; empty workspace returns `[]`).
   - Added shared `HostState.camera_state_json` / `camera_state_json_full` emitting world pose (via `world_view_transform`) plus additive `localCenterX/Y`, `localZoom`, `anchorNodeId`, `anchorKey`, `breadcrumbs`, and `landmarks`.
   - Exposed `@app/camera.{jumpToParent, jumpToRoot, zoomToFit, zoomToSelection, enterFrame}` and `@app/nodes.setFrame(id, frame | null)`, preserving `CameraController.anchor` across `ScriptBridge` calls and firing `viewportChanged` on anchor changes.
   - Added opt-in `scripts/extensions/zui-nav/init.js` (non-modal top breadcrumb/scale pill with `Parent`/`Fit`/`Home` and clickable bottom landmark chips; never loaded on empty workspace).

## Alternatives considered

- **Keep the original 2026-12-28 proposal open as-is** — strongest case: no note churn. Rejected because its Problem/Today section and Stage 1/2 scope were stale relative to landed code.
- **Wait for upstream `pkg/ui` `f64` coordinates / `f64` GPU shaders** — strongest case: avoids rebasing complexity. Rejected because camera-relative projection already works on `f32` `pkg/ui`; anchor rebasing solves arbitrary nesting depth on CPU without upstream changes.
- **Only add breadcrumbs/zoom commands without coordinate-frame rebasing** — strongest case: smaller UX-only change. Rejected because navigation aids alone do not address single-frame precision/depth bounds.
- **Embed `CameraAnchor` directly inside `Camera`** — strongest case: single pose struct. Rejected because `Camera` is `@derive(Copy)` and adding owned/optional fields would break `Copy` or exceed the 64-byte `large_copy_struct` lint limit.

## Consequences

- **Benefit:** delivers mathematically bounded local zoom poses across arbitrarily deep nested coordinate frames, smooth logarithmic grid wrapping, seamless `ViewState` v1→v2 migration, and opt-in desert-fog navigation aids with zero impact on the empty-workspace invariant.
- **Cost / trade-off:** adds coordinate-frame hierarchy and anchor state across `RootScene`/`CameraController`/`ScriptBridge`; off-screen landmark computation scans bounded scene elements/shapes/ink only when `@app/camera.get()` or `viewportChanged` runs.
- **Verification:**
  - `node --check scripts/extensions/zui-nav/init.js` -> `OK`.
  - `blood check .` -> `ok: check`.
  - `blood lint .` -> 0 warnings and 0 advice in `src/*.blood` (5 unchanged upstream `advice` items in `vendor/psychoscript/`).
  - `blood test 'hippocompass.' --engine native` -> `172/172 passed` (includes new 12-level LCA/breadcrumbs/tie-break tests, anchor rebasing/hysteresis/`ViewState` v1→v2 migration tests, unbounded logarithmic grid tests, host `enterFrame`/`jumpToParent`/`jumpToRoot`/landmark tests, and end-to-end `zui-nav` extension test).
  - `blood build --dev` and `blood build --release` -> both `ok`.
  - Note: caught and fixed a real bug during integration testing where `compute_zui_landmarks_raw` skipped `render_culled`/`hibernated` off-screen elements instead of only manually hidden/suspended ones (`pause.manual is .Render || .Full`).
