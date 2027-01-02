---
status: rejected
category: architecture
topic: Unlimited zoom, screen-size tree LOD, and togglable pen width mode
scope:
  - "src/camera.blood"
  - "src/viewport.blood"
  - "src/scene.blood"
  - "src/drawing.blood"
  - "src/view.blood"
  - "src/host.blood"
  - "src/script_bridge.blood"
  - "docs/specs/architecture.md"
  - "docs/internals/ink-pipeline.md"
  - "docs/internals/render-caching.md"
decided: 2026-12-28
supersedes: []
---

# Unlimited zoom, screen-size tree LOD, and togglable pen width mode

## Problem

The user wants Hippocompass to support nearly unlimited zoom in and out—limiting how deep the scene tree is rendered based on each node's projected on-screen size—with pen-width screen-relativity made togglable.

Today, simply lifting `MIN_ZOOM = 0.1` / `MAX_ZOOM = 8.0` in `src/camera.blood` hits three architectural walls:

1. **Floating-point precision wall:** `Camera` and `ViewTransform` use `f32`, and `pkg/ui` (`ui.Insets`, `ui.Size`, `ui.Style.scale`, `ui.canvas.Pt`) is `f32`. Large pan offsets or deep zooms suffer catastrophic cancellation, jitter, and overflow when passed directly as flat world-space coordinates/offsets.
2. **Zoom-out traversal explosion:** Flat viewport-rect culling returns the entire workspace when zoomed out orders of magnitude, causing unbounded draw calls and active node overhead unless sub-pixel subtrees are pruned and aggregated.
3. **Single-scale ink tiling:** `InkPrimCache` (`src/view.blood`) partitions all completed strokes into one fixed `1024×1024` world-space tile grid (`INK_TILE_WORLD_SIZE`), which explodes tile counts on deep zoom-out and collapses all micro-strokes into a single tile on deep zoom-in.

This note is a **proposal only** (no code changes yet) and complements [living persistent workspace and off-screen VM hibernation](../../implemented/architecture/2026-12-28-living-workspace-persistence-and-hibernation.md).

## Decision

Proposed staged architecture unifying ZUI screen-size tree culling, semantic zoom, multi-scale ink, togglable pen-width sizing, and off-screen VM hibernation:

1. **Stage 1 — `f64` camera-relative projection and screen-size tree LOD (`src/camera.blood`, `src/viewport.blood`, `src/scene.blood`, `src/view.blood`):**
   - Upgrade `Camera` / `ViewTransform` CPU math to `f64` `(center, log_zoom)` where `zoom = exp(log_zoom)` (lifting `[0.1, 8.0]` to a wide range such as `10⁻⁴..10⁺⁶` in Stage 1). Compute `(object_origin - camera_center) * zoom` in `f64` on CPU (Relative-to-Eye / RTE) before passing small camera-relative `f32` offsets and scales into `pkg/ui`.
   - Traverse `RootScene` top-down against enclosing subtree bounds (union AABB / BVH) using projected screen extent `px = max(bounds.w, bounds.h) * effective_scale` with split hysteresis thresholds (e.g., expand vs. collapse bands matching Godot 4 HLOD `visibility_range` / `VisibleOnScreenEnabler2D`):
     - Off-screen or `< 2 px`: prune subtree immediately; hibernate VM unless `keepAlive`.
     - `2–24 px`: render lightweight impostor/micro-proxy only (do not descend into children); keep VM hibernated.
     - `24–64 px`: render semantic summary (frame/title/badge without inner widgets); paused or static snapshot.
     - `>= 64 px`: full interactive subtree; recurse to children using the same screen-size check.
2. **Stage 2 — Multi-scale ink pyramid and togglable pen-width screen-relativity (`src/drawing.blood`, `src/view.blood`, `src/host.blood`, `src/script_bridge.blood`):**
   - Add a togglable `PenWidthMode` on `DrawingDocument`, host commands/config, and `@app/ink`:
     - **`World` (current default):** pen width is stored and drawn in fixed world units (`DEFAULT_STROKE_WIDTH`).
     - **`Screen` (capture-time screen-relative):** at stroke begin, convert the configured screen-pixel pen width into world units (`stroke_world_width = pen_width_px / capture_zoom`) and store that concrete width on the committed `Stroke` so strokes drawn while zoomed deep in or far out feel uniform on screen at capture time and still scale naturally with the canvas afterward.
   - Replace the single global `1024×1024` tile grid with scale-bucketed tiles (`scale_level = floor(log2(stroke_scale))`, `tile_world_size = 1024 * 2^scale_level`) storing tile-local `f32` geometry in `(0..1024)`, placed via camera-relative `f64 → f32` offsets + `Style.scale`. Skip sub-pixel scale levels in O(1) during rendering while keeping O(1) pan/zoom performance and preserving prefix-stable streaming LOD and `capture_zoom` smoothing ([capture-scale-aware ink smoothing](../../implemented/bug-fix/2026-12-28-capture-scale-ink-smoothing.md)).
3. **Stage 3 — Nested local coordinate frames and camera rebasing (mathematically unlimited depth):**
   - Allow container/scene nodes to act as nested coordinate frames with local `(offset, scale)` relative to their parent (Piccolo2D / Endless Paper pattern).
   - Anchor the camera to `(anchor_node_id, local_center, local_zoom)` where `local_zoom` stays bounded near `[0.25, 4.0]`; automatically rebase downward when zooming past `4.0` into a child frame and upward to `anchor.parent` when zooming below `0.25`, keeping `pkg/ui` `f32` values strictly safe at arbitrary depth (`10⁻∞..10⁺∞`).
4. **ZUI navigation / desert-fog safeguards:**
   - Extend the adaptive grid with logarithmic scale wrapping so grid density transitions seamlessly at any zoom.
   - Add opt-in scale/frame breadcrumbs, zoom-to-fit / jump-to-parent commands, and subtle semantic landmarks so distant clusters remain discoverable when zoomed far out.

## Alternatives considered

- **Remove `MIN_ZOOM` / `MAX_ZOOM` while keeping flat `f32` coordinates and single-scale `1024×1024` tiles** — strongest case: smallest diff. Rejected because `f32` precision breaks quickly, `pkg/ui` offsets overflow/jitter, and zoom-out tile counts explode quadratically.
- **Make screen-relative pen width always-on (non-togglable) or cosmetic hairline at render time** — strongest case: simpler single mode. Rejected because the user explicitly asked for pen-width screen-relativity to be togglable, and render-time cosmetic hairlines detach stroke thickness from canvas proportions when zooming.
- **Keep screen-size render culling independent from VM hibernation** — strongest case: simpler decoupling between rendering and scripting. Rejected because invisible sub-pixel subtrees would keep VMs burning CPU and RAM; unifying both on the same screen-size thresholds matches [living persistent workspace and off-screen VM hibernation](../../implemented/architecture/2026-12-28-living-workspace-persistence-and-hibernation.md).
- **Wait for `f64` GPU shaders and upstream `pkg/ui` `f64` coordinates** — strongest case: avoids camera-relative projection math in Hippocompass. Rejected because tile/frame-local `f32` with CPU `f64` camera-relative rebasing works immediately on existing `f32` `pkg/ui`.

## Consequences

- **Benefit:** Enables smooth deep zoom-in/out while bounding rendered tree depth, draw calls, and active VMs to what occupies meaningful screen pixels, preserves O(1) pan/zoom ink rendering across scales, and supports both fixed-world-width diagrams and scale-matched deep sketching via the togglable `PenWidthMode`.
- **Cost / trade-off:** Introduces `f64` camera/transform math and camera-relative projection in `view.blood`, enclosing-subtree bounds (BVH/union AABB) and hysteresis tuning, scale-pyramid ink tile management (plus migration of `state/workspace-view.json` schema when `log_zoom` / anchor persist), and anchor-rebasing complexity in Stage 3.
- **Verification:** Stage 1 (`[0.001, 1000.0]` zoom, `f64` camera-relative projection, `ElementScreenLod` with hysteresis) and togglable `PenWidthMode` landed in [unlimited zoom Stage 1 and togglable pen width mode](../../implemented/architecture/2026-12-28-unlimited-zoom-stage1-and-pen-width-mode.md); Stage 2 (multi-scale ink pyramid, `[1e-6, 1e6]` `f64` `log_zoom` camera, adaptive smoothing, and unbounded `f64` `SpatialIndex`) landed in [multi-scale ink pyramid, `f64` `log_zoom` camera, adaptive smoothing, and `f64` spatial index](../../implemented/architecture/2026-12-29-multiscale-ink-pyramid-and-log-zoom.md); Stage 3 (nested coordinate frames & camera rebasing) remains proposed. Related: [ink simplification and world tiling](../../implemented/architecture/2026-12-26-ink-simplification-and-world-tiling.md), [ink pipeline simplification](../../implemented/architecture/2026-12-28-ink-pipeline-simplification.md), [capture-scale-aware ink smoothing](../../implemented/bug-fix/2026-12-28-capture-scale-ink-smoothing.md).
- **Status note (2026-12-31):** Rejected as written because Stages 1/2 landed; remaining Stage 3 / ZUI-safeguards scope is narrowed and superseded by [Stage 3 camera rebasing and ZUI navigation safeguards](../../implemented/architecture/2026-12-31-stage3-camera-rebasing-and-zui-navigation.md).
