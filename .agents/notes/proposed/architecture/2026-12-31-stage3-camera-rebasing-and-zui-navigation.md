---
status: proposed
category: architecture
topic: "stage3-camera-rebasing-and-zui-navigation"
scope:
  - "src/camera.blood"
  - "src/viewport.blood"
  - "src/scene.blood"
  - "src/view.blood"
  - "src/host.blood"
  - "docs/specs/architecture.md"
  - "docs/internals/render-caching.md"
decided: 2026-12-31
supersedes:
  - ".agents/notes/rejected/architecture/2026-12-28-unlimited-zoom-and-screen-size-lod.md"
---

# Stage 3 camera rebasing and ZUI navigation safeguards

## Problem

This narrows the remaining open scope from [unlimited zoom, screen-size tree LOD, and togglable pen width mode](../../rejected/architecture/2026-12-28-unlimited-zoom-and-screen-size-lod.md) (2026-12-28). Stages 1 and 2 of that proposal are already landed: `f64` log-zoom camera / camera-relative projection and screen-size element LOD + togglable `PenWidthMode` ([implemented 2026-12-28](../../implemented/architecture/2026-12-28-unlimited-zoom-stage1-and-pen-width-mode.md)), multi-scale ink pyramid / `[1e-6,1e6]` f64 log zoom / adaptive smoothing / f64 spatial index ([implemented 2026-12-29](../../implemented/architecture/2026-12-29-multiscale-ink-pyramid-and-log-zoom.md)), and superzoom spatial culling/BVH follow-up ([implemented 2026-12-29](../../implemented/architecture/2026-12-29-superzoom-spatial-culling-and-bvh.md)).

What remains unimplemented is mathematically-unbounded nested depth and navigation safety at extreme zoom: single-frame world coordinates still bound practical depth, and there is no camera-anchor rebasing or desert-fog navigation aids (breadcrumbs, zoom-to-fit/jump-to-parent, semantic landmarks).

Research reference: [Stage 3 ZUI rebasing research](../../../../docs/references/stage3-zui-rebasing-research.md).

## Decision

Proposed remaining work (not implemented):

1. **Stage 3 — nested local coordinate frames and camera rebasing.** Allow container/scene nodes to act as nested coordinate frames with local `(offset, scale)` relative to their parent. Anchor the camera to `(anchor_node_id, local_center, local_zoom)` where `local_zoom` stays bounded near `[0.25, 4.0]`; automatically rebase downward when zooming past `4.0` into a child frame and upward to `anchor.parent` when zooming below `0.25`, keeping `pkg/ui` f32 values safe at arbitrary depth.
2. **ZUI navigation / desert-fog safeguards.** Extend adaptive grid with logarithmic scale wrapping at any zoom; add opt-in scale/frame breadcrumbs, zoom-to-fit / jump-to-parent commands, and subtle semantic landmarks so distant clusters remain discoverable when zoomed far out.

## Alternatives considered

- **Keep the original 2026-12-28 proposal open as-is** — strongest case: no note churn. Rejected because: its Problem/Today section and Stage 1/2 scope are stale relative to landed code, which makes retrieval misleading.
- **Wait for upstream `pkg/ui` f64 coordinates / f64 GPU shaders** — strongest case: avoids rebasing complexity. Rejected because: camera-relative projection already works on current f32 `pkg/ui`; anchor rebasing is the remaining CPU-side step for mathematically unbounded depth.
- **Only add breadcrumbs/zoom commands without coordinate-frame rebasing** — strongest case: smaller UX-only change. Rejected because: navigation aids do not solve precision/depth limits; both are needed for the stated "unlimited zoom" goal.

## Consequences

- **Benefit:** isolates the real remaining work after Stage 1/2; makes retrieval accurate; preserves a clear path to mathematically unbounded depth and safer navigation.
- **Cost / trade-off:** Stage 3 adds scene-tree frame hierarchy, anchor persistence/migration in workspace-view state, and rebasing complexity across camera/scene/render paths.
- **Verification:** when implemented, add tests for anchor rebasing across deep zoom in/out, local_zoom bounds, parent/child frame jumps, and workspace-view migration/restore; run `blood check .`, `blood lint .`, `blood test 'hippocompass.' --engine native`.
