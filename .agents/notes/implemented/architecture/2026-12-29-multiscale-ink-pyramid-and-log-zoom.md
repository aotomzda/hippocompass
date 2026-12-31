---
status: implemented
category: architecture
topic: Multi-scale ink pyramid, f64 log_zoom camera, adaptive smoothing, and f64 spatial index
scope:
  - "src/camera.blood"
  - "src/viewport.blood"
  - "src/input.blood"
  - "src/grid.blood"
  - "src/world.blood"
  - "src/spatial.blood"
  - "src/drawing.blood"
  - "src/host.blood"
  - "src/view.blood"
  - "src/perf_tests.blood"
  - "src/ink_zoom_sweep_tests.blood"
  - "docs/specs/architecture.md"
  - "docs/internals/ink-pipeline.md"
  - "docs/internals/render-caching.md"
  - "docs/guides/development.md"
  - "docs/history/changelog.md"
decided: 2026-12-29
supersedes: []
---

# Multi-scale ink pyramid, `f64` `log_zoom` camera, adaptive smoothing, and `f64` spatial index

## Problem

Empirical results from the [opt-in thorough scroll-wheel zoom-sweep circle ink test](../testing/2026-12-29-zoom-sweep-circle-ink-test.md) (`1,544` circles, `2,066` wheel clicks across `0.001..1000.0`) pinpointed five concrete bottlenecks inherited from the original `[0.1, 8.0]` zoom range:

1. **Four hardcoded global `InkLod` buckets shattered coarse strokes into thousands of `Detail` tiles:** `Detail`/`Fine`/`Medium`/`Coarse` thresholds (`1.5`/`0.75`/`0.25`) forced giant `0.001x` circles (`R = 120,000 wu`) into `256×256` `Detail` tiles on zoom-in, producing **`4,670–7,892` tiles** and **`31.5–40.7 ms` wheel-click hitches**.
2. **No sub-pixel stroke culling on zoom-out:** `Coarse` emitted 129 GPU Béziers for microscopic `1000x` circles (`0.00012 px` across), flooding `fb_total` to **`14,409`** and driving `ui_us` up to **`12.2 ms`**.
3. **Non-incremental active Stage-3 simplification:** `Medium`/`Fine` re-flattened and re-simplified the whole active stroke on every pointer move (`draw_us` `23–30 µs` vs. `2–4 µs` in `Detail`/`Coarse`).
4. **Causal fixed-alpha Stage-1 shrinkage:** `STREAMLINE_ALPHA = 0.45` pulled 128-pt circles inward by `~0.45 px` and fast 32-pt circles by **`6.815 px`**.
5. **`f32` remnants capped scale and precision:** `Camera.zoom` was `f32` clamped to `[0.001, 1000.0]`, `grid_geometry` used `f32` bounds, and `SpatialIndex`/`DrawingDocument.hit_test` used `f32` `Rect`/points—breaking hit-testing far off-origin at deep zoom.

This implements Stage 2 of [unlimited zoom, screen-size tree LOD, and togglable pen width mode](../../rejected/architecture/2026-12-28-unlimited-zoom-and-screen-size-lod.md) while keeping Stage 3 (nested local coordinate frames and camera rebasing) orthogonal.

## Decision

Implemented the four-phase rewrite (Option B) across `7145152`, `84268fa`, `858f7ab`, `217a9fe`, and `ce96345`:

1. **Phase 1 — `f64` `log_zoom` camera, `ViewTransform`, and logarithmic `f64` grid (`src/camera.blood`, `src/viewport.blood`, `src/input.blood`, `src/grid.blood`):**
   - Stored `log_zoom_f64: Option<f64>` (`zoom = exp(log_zoom)`) on `Camera` and `zoom_f64` on `ViewTransform`/`ViewState` alongside the `zoom: f32` mirror and `zoom_d() -> f64`.
   - Applied discrete wheel zoom as exact `f64` addition (`wheel_zoom_log_delta(dy) = dy / 200.0`) with zero cumulative drift across thousands of wheel clicks. Lifted zoom bounds from `[0.001, 1000.0]` (`10⁶×`) to **`[1e-6, 1e6]`** (`10¹²×`).
   - Kept `state/workspace-view.json` schema v1 backward-compatible by decoding and encoding full `f64` `"zoom"`.
   - Upgraded `grid_world_step_d(zoom: f64)`, `grid_geometry`, and `GridCacheKey` to `f64` (`center: Vec2d`, `zoom: u64` bits).
2. **Phase 2 — Intrinsic scale-octave ink pyramid and explosion-proof `f64` super-zoom clipper (`src/drawing.blood`, `src/view.blood`, `src/host.blood`):**
   - Replaced the 4 global `InkLod` layers with `Map<i32, ScaleOctave>` keyed by `k = -floor(log2(capture_zoom_d))` (`tile_world_size(k) = 256.0 * 2^k`) and hash-keyed `Map<u64, ScaleTile>` storing octave-normalized `[0, 256]` `f32` coordinates/widths (`Style.scale = (zoom_d * 2^k) * 0.5`).
   - Lazily maintained 3 relative LOD tiers per octave (`InkRelLod`: `Full` for `rel_zoom >= 0.5`, `Mid` for `[0.125, 0.5)` at `0.35 * 2^k`, `Low` for `< 0.125` at `2.0 * 2^k`). Octaves with `max_extent_w * z < 1.5 px` cull cleanly in O(1) (no cluster dot impostors).
   - Added `sync_superzoom` for `rel_zoom > 16.0` strokes: stores `style` on `BaseStrokeCache` (zero `Stroke`/`CenterlineSegment` clones), tracks `(TransformKey, base_mutated_rev)` + `superzoom_seen_strokes` for O(1) incremental appends, uses exact Euclidean distance-to-viewport culling, emits single-primitive `superzoom_emit_cover` / `f32`-safe `superzoom_emit_tangent_edge` (`INK_SUPERZOOM_SAFE_HW_PX = 65536.0`) for thick strokes, and scales `max_span = max(4096.0, hw_px * 0.5)` so subdivision never explodes.
3. **Phase 3 — O(1) active ink pipeline and step-size-adaptive Stage-1 smoothing (`src/drawing.blood`, `src/view.blood`):**
   - Live active strokes always render at their native octave (`Full` LOD) without per-move Stage-3 flattening, keeping `draw_us` O(1) and matching committed `Full` primitives on release.
   - Replaced fixed `STREAMLINE_ALPHA = 0.45` with a smooth ramp from `0.45` (`<= 2` capture px staircases unchanged) to `STREAMLINE_ALPHA_FAST = 0.95` (`>= 10` capture px fast steps) in `f64`, preserving exact `>= 60°` sharp corners and `ActiveStrokeFilter` parity.
4. **Phase 4 — Unbounded `f64` `SpatialIndex` and `hit_test_d` (`src/world.blood`, `src/spatial.blood`, `src/drawing.blood`, `src/host.blood`):**
   - Added `Rectd` (`f64`) and dynamic power-of-4 `Map<i32, SpatialLevel>` (`levels -20..=20`, `cell_size = 2^(2 * level)`) with sorted `level_keys` and lazy empty-level removal.
   - Added `DrawingDocument.hit_test_d` testing `stroke_points_d` in `f64` (keeping `hit_test` as a thin `f32` wrapper) and wired `ink.select`, `ink.move`, and `ink.erase` through `viewport_to_world_d` and `hit_test_d`.

## Alternatives considered

- **Option A — Incremental patches on the 4-LOD architecture** — smaller diff, but global world-space buckets remain fundamentally mismatched to multi-decade zoom ranges and `f32` `Style.scale`/`Camera.zoom` still cap scale.
- **Rasterized tile bitmaps / GPU texture pyramid** — O(1) fragment cost per tile, but adds texture-upload latency, VRAM management, and blurriness during continuous zoom; vector octaves plus sub-pixel culling solve the bottleneck while staying resolution-independent.
- **Jump straight to Stage 3 (nested local coordinate frames and camera rebasing)** — orthogonal follow-on requiring scene-tree frame hierarchy and anchor-rebasing contracts across `RootScene`/`ScriptUnit`/`state/workspace.json`.

## Consequences

- **Before / after (`HIPPOCOMPASS_INK_CIRCLE_SWEEP=1 --release --engine native`):**
  - Baseline (`0.001..1000.0`, 117 levels, 1,544 circles, 2,066 wheel clicks, 23.3 s): dense worst err `0.647 px`, `sparse32` `6.815 px`, `min_ratio = 0.9923`, `worst_turn = 0.000°`, `worst_tan = 0.017 px`, `max_total_tiles = 7,892`, `draw_us = 4/24/63`, `commit_us = 69/135/3199`, `ui_us = 1025/5058/12238`, `wheel_us = 7/25/40670`.
  - After (`1e-6..1e6`, 232 levels, 2,942 circles, 3,906 wheel clicks, 55.0 s): dense worst err `0.160 px`, `sparse32` `0.721 px`, `worst_band = 0.541 px` (dense `0.160 px`), `min_ratio = 0.9955`, `worst_turn = 0.002°`, `worst_tan = 0.000 px`, `max_new_tiles = 4`, `max_total_tiles = 722`, `draw_us = 5/20/65`, `commit_us = 114/207/6147`, `ui_us = 1651/7607/17615`, `wheel_us = 128/2996/11258` (`reinspection`: `0` `completed_misses`, `wheel_us = 20–30/98–110/161–162 µs`).
- **Release `HIPPOCOMPASS_PERF_PROBE=1` (`2,001` strokes):** `PERF_PROBE 2001`: `prims = 135,858`, `fb_strokes = 135,924`, `ext_host_us = 47`, `commit_host_us = 147`, `panzoom_host_us = 52`; `LOD_SWEEP zoom=0.2 lod=mid tiles=48 fb_strokes=52226 ui_us=30112`; `TILED_4X4 strokes=2001 tiles=177 total_prims=136068 visible_fb_strokes=8084 ui_us=4510`.
- **Trade-off observed:** `wheel_us` p50/p95 rose on heavily accumulated `concentric-out-in`/`tangent` canvases (`128/2996` vs. `7/25 µs` baseline) because `sync_superzoom` re-evaluates coarse octaves whose bboxes enclose the viewport on each wheel click; worst-case wheel hitch dropped 3.6× (`40,670 → 11,258 µs`) and tile count dropped 10.9× (`7,892 → 722`) across a `10⁶×` wider zoom range.
- **Verification:** `blood check .` (`ok: check`), `blood lint .` (0 findings in `src/*.blood`), `blood test 'hippocompass.' --engine native` (`122/122` passed), `blood build --dev`, `blood build --release`, `HIPPOCOMPASS_INK_CIRCLE_SWEEP=1` (`2,942` circles passed), `HIPPOCOMPASS_PERF_PROBE=1` (passed), `agent_notes.py validate`, and `check_repo.py --notes --diff-check`.
