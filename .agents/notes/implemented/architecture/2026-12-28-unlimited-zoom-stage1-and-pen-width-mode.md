---
status: implemented
category: architecture
topic: Unlimited zoom Stage 1 and togglable pen width mode
scope:
  - "src/camera.blood"
  - "src/viewport.blood"
  - "src/grid.blood"
  - "src/scene.blood"
  - "src/drawing.blood"
  - "src/tools.blood"
  - "src/host.blood"
  - "src/view.blood"
  - "src/script_bridge.blood"
  - "src/psychoscript_tests.blood"
decided: 2026-12-28
supersedes: []
---

# Unlimited zoom Stage 1 and togglable pen width mode

## Problem

This implements Stage 1 plus the togglable pen-width mode from [unlimited zoom, screen-size tree LOD, and togglable pen width mode](../../proposed/architecture/2026-12-28-unlimited-zoom-and-screen-size-lod.md): widen camera zoom well beyond `[0.1, 8.0]` with `f64` camera-relative projection, prune/simplify nested `Element` subtrees by projected screen size with hysteresis, and allow toggling pen width between fixed world units and capture-time screen-relative sizing. Stages 2 (multi-scale ink tile pyramid) and 3 (nested local coordinate frames with camera anchor rebasing) remain proposed.

## Decision

1. **Wide zoom range and `f64` camera-relative projection (`src/camera.blood`, `src/viewport.blood`, `src/grid.blood`, `src/view.blood`):**
   - Widen `MIN_ZOOM` / `MAX_ZOOM` to `[0.001, 1000.0]`; perform `CameraController` pan deltas in `f64`.
   - Extend `LayerTransform` with `camera_center`, `viewport_half`, and `camera_relative` so `LayerTransform.apply` evaluates `(world - camera_center) * scale + viewport_half` in `f64` before casting to `f32`.
   - Add `ViewTransform.world_rect_to_viewport` and compute `world_ink_transform` and `collect_grid_axis` screen positions in `f64` prior to `f32` conversion.
2. **Screen-size tree LOD with hysteresis (`src/scene.blood`, `src/host.blood`, `src/view.blood`):**
   - Add `ElementScreenLod` (`Culled`, `Proxy`, `Summary`, `Full`) and `classify_element_screen_lod` using thresholds `2.0 / 16.0 / 36.0` px with hysteresis bands (`±0.5`, `±2.0`, `±4.0` px). Unbounded subtrees (`.None`) always classify as `.Full`.
   - Augment `RenderNodeKind.Element` with enclosing `subtree_bounds` (union AABB of element and non-culled descendants, `.None` if any is unbounded) and `subtree_end` index for O(1) subtree skipping in `host_draw`.
   - Cache previous per-node LODs on `HostState.element_lod_cache` inside `sync_scene_and_grid_caches`.
   - Render `.Proxy` as a lightweight tinted rect and `.Summary` as a bordered rect with optional label (when `>= 24×16` px), skipping children for both.
3. **Togglable `PenWidthMode` (`src/drawing.blood`, `src/tools.blood`, `src/host.blood`, `src/script_bridge.blood`):**
   - Add `PenWidthMode` (`World` [default] | `Screen`) on `DrawingDocument` (preserved in `clone_document`).
   - Add `DrawingDocument.effective_style_at_zoom`: in `.Screen` mode, converts configured width into `width / capture_zoom` world units at stroke begin without clamping back to `[MIN_PEN_WIDTH, MAX_PEN_WIDTH]`.
   - Scale Stage-1 `CORNER_MIN_LAG_PX` by `1 / capture_zoom` when `cz >= 1.0` so deep-zoom strokes preserve 2-capture-pixel corner guards (leaving `cz == 1.0` bit-identical).
   - Register `ink.toggleWidthMode` (`CMD_INK_TOGGLE_WIDTH_MODE`, accepting optional `{"mode": "world" | "screen"}`) and extend `@app/ink.getStyle` / `setStyle` with `widthMode` (`"world" | "screen"`) and `screenRelative` (`bool`).

## Alternatives considered

- **Implement Stages 2 and 3 (multi-scale ink pyramid and nested camera rebasing) immediately** — strongest case: solves mathematically unlimited depth in one pass. Rejected in favor of landing Stage 1 + `PenWidthMode` first as a localized, low-risk slice that also establishes the screen-size LOD signal needed for off-screen VM hibernation.
- **Clamp `.Screen` world width into `[MIN_PEN_WIDTH, MAX_PEN_WIDTH]` (`[0.5, 64.0]`)** — strongest case: reuses existing constant bounds. Rejected because at `zoom = 1000.0` or `0.001` clamping breaks screen-relative pen sizing.
- **Always prune unbounded `.Element` containers at small zoom** — strongest case: stricter culling. Rejected because containers with `bounds == .None` may hold children anywhere on the canvas; returning `.Full` guarantees soundness.

## Consequences

- **Benefit:** Zoom range expands from `80×` (`0.1..8.0`) to `1,000,000×` (`0.001..1000.0`) with `f64` camera-relative projection for UI, grid, selection, and ink transform offsets; nested `Element` subtrees cull/simplify by projected screen size with hysteresis; pen width is cleanly togglable between fixed world units and capture-time screen-relative sizing via host command and `@app/ink`.
- **Cost / trade-off:** `InkPrimCache` tiles remain single-scale `1024×1024` world-space coordinates (Stage 2) and camera coordinates remain single-frame `f32` storage (Stage 3). `HostState.element_lod_cache` is updated on `sync_scene_and_grid_caches`.
- **Verification:** `blood check .`, `blood lint .`, `blood test 'hippocompass.' --engine native` (including new unit, headless `ui.Scene`, `HostState`, and PsychoScript tests). Related: [capture-scale-aware ink smoothing](../bug-fix/2026-12-28-capture-scale-ink-smoothing.md), [ink pipeline simplification](2026-12-28-ink-pipeline-simplification.md), [living persistent workspace and off-screen VM hibernation](../../proposed/architecture/2026-12-28-living-workspace-persistence-and-hibernation.md).
