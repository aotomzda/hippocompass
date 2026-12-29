---
status: implemented
category: testing
topic: Opt-in thorough scroll-wheel zoom-sweep circle ink test
scope:
  - "src/ink_zoom_sweep_tests.blood"
  - "docs/guides/development.md"
  - "docs/internals/ink-pipeline.md"
  - "docs/history/changelog.md"
decided: 2026-12-29
supersedes: []
---

# Opt-in thorough scroll-wheel zoom-sweep circle ink test

## Problem

The user requested a non-default ink test (excluded from default `blood test 'hippocompass.' --engine native`) that draws perfect circles at every discrete scroll-wheel zoom level in both directions (`MIN_ZOOM → MAX_ZOOM` and `MAX_ZOOM → MIN_ZOOM`), covers both pen width modes (`PenWidthMode.Screen` and `PenWidthMode.World`), accumulates strokes across the sweep, moves camera position while drawing, and thoroughly checks circle roundness and performance across same-area patterns (concentric circles, internally tangent circles), different areas (off-origin and tile seams), and related edge cases.

Existing tests in `src/perf_tests.blood` spot-checked only a few fixed zoom values (`0.001`, `0.1`, `1.0`, `1000.0`) on isolated canvases rather than sweeping every discrete scroll-wheel click in both directions with accumulated strokes, moving camera anchors, multi-region patterns, mid-stroke camera motion, full-pipeline GPU `fb.strokes` roundness verification, and per-level timings.

## Decision

Added `src/ink_zoom_sweep_tests.blood` (`namespace hippocompass`) gated by `HIPPOCOMPASS_INK_CIRCLE_SWEEP` (leaving all production `src/*.blood` files unchanged):

1. **Opt-in isolation and scenario selection:**
   - Unset, `""`, or `"0"` returns immediately (< 1 ms, zero allocations or scene setup), so default `blood test 'hippocompass.' --engine native` skips the sweep while `blood check .` and `blood lint .` still validate the file (0 findings in `src/*.blood`).
   - `"1"` or `"all"` runs all 7 scenarios in both `PenWidthMode.Screen` (`4.0 px`) and `PenWidthMode.World` (`DEFAULT_STROKE_WIDTH = 2.0 wu`); a single scenario name runs just that scenario.
2. **Discrete scroll-wheel zoom enumeration:**
   - Drives zoom exclusively through `HostState.handle_wheel` (`apply_wheel_default` → `wheel_zoom_factor(dy)` → `CameraController.zoom_at_screen`) on a `1280×800` viewport using `pkg/ui`'s discrete notch delta `dy = ±24.0` points, traversing all **117 distinct reachable zoom levels** across `[0.001, 1000.0]` and all four `InkLod` buckets in both `Out → In` and `In → Out`.
3. **7-scenario accumulated matrix (executed for both `PenWidthMode.Screen` and `PenWidthMode.World`):**
   - `concentric-out-in`: 117 nested `R = 120 px` circles (`0.001 → 1000.0`) plus multi-radius ordering checks (`30, 80, 150 px`) across all 4 LODs.
   - `concentric-in-out`: 117 nested `R = 120 px` circles (`1000.0 → 0.001`).
   - `tangent`: internally tangent circles anchored at right edge `T_screen = (760, 400)` in both directions plus same-zoom nested rings (`80, 40 px`), asserting anchor drift `< 0.1 px` and tangent error `< 1.5 px`.
   - `moving-areas`: `Out → In` and `In → Out` sweeps with middle-button drag pans between clicks, jumps across `(0, 0)`, `(25_000, -18_000)`, `(250_000, -180_000)`, `(-400_000, 300_000)`, explicit `InkTile` seam circles (`256`, `1024`, `4096`, `131072`), and viewport culling verification.
   - `mid-stroke-move`: mid-stroke `WheelInput { precise: true }` panning across 6 zooms at origin and `(250_000, -180_000)`, plus mid-stroke discrete `dy = +24.0` wheel zooms crossing `Coarse → Medium`, `Medium → Fine`, and `Fine → Detail` while `ActiveDrag.Draw` remains active.
   - `capture-variants`: smooth `128`-pt, integer screen-pixel-quantized `128`-pt, and sparse fast `32`-pt circles across `[0.001, 0.05, 0.24, 0.5, 1.0, 2.0, 50.0, 1000.0]`, using an LOD-invariant `±1.2 rad` angular skip on `sparse32` steady-state band checks to exclude Stage-1 `STREAMLINE_ALPHA = 0.45` endpoint settling.
   - `reinspection`: warms all 4 LOD layers, re-sweeps `0.001 → 1000.0` and `1000.0 → 0.001` asserting `0` `completed_misses`, checks cross-LOD centerline roundness evaluated at `view_z = min(capture_zoom, lod_max_z)`, spot-checks `SpatialIndex` `hit_test`, and checks `WorkspaceSnapshot.encode/decode` `points_f64` precision (`< 0.01 px`) on the far off-origin `1000x` circle.
4. **Verification and reporting details:**
   - Isolates each newly drawn circle on accumulated canvases via pre-down baseline `sh.core.fb.strokes.len()` vs. active-stroke render before `handle_pointer_up`, checks active-vs-completed tile-local prim count and world-space roundness parity (`< 0.1 px`), bounds new tiles per circle (`<= 64`), and uses a local `sweep_world_to_viewport_d` helper to avoid triggering `lint[unwired_export]` on `src/viewport.blood`.
   - Emits `INK_CIRCLE_SWEEP` rows plus per-scenario and global `INK_CIRCLE_SUMMARY` lines (`p50/p95/max` microsecond timings for `draw_us`, `commit_us`, `ui_us`, and `wheel_us`).

## Alternatives considered

- **Use Blood `@tag("ink-sweep")` without an env gate** — strongest case: native Blood CLI tag filtering. Rejected because default `blood test 'hippocompass.' --engine native` executes tagged tests unless every caller passes `--skip-tag`.
- **Use Blood `@skip("manual")` attribute** — strongest case: skips automatically in default runs. Rejected because `@skip` cannot be un-skipped from the CLI without editing source code.
- **Separate standalone Blood package outside `hippocompass`** — strongest case: physically absent from `blood test 'hippocompass.'`. Rejected because it would lose access to `priv` helpers/types in `namespace hippocompass`, add package plumbing, and risk bitrot outside `blood check .` / `blood lint .`.
- **Check only `SmoothedCenterline` endpoints without rendering `ui.Scene` / `fb.strokes`** — strongest case: faster execution. Rejected because it misses quadratic Bézier distortion, `f32` tile-local precision, `world_ink_transform_at` errors, and `ui.Scene` projection timing.
- **Use arbitrary synthetic zoom factors (e.g. `dy = 120.0`) instead of `pkg/ui`'s discrete `dy = ±24.0` wheel click** — strongest case: fewer levels (~25 instead of 117). Rejected because the user specifically requested every zoom level reachable via a scroll-wheel click.
- **Reset/clear `DrawingDocument` between zoom levels (isolated-only sweep)** — strongest case: simpler GPU stroke isolation and constant O(1) scene size. Rejected because the user requested accumulated circles, which surface tile accumulation, prefix-append cache behavior, and multi-stroke render scaling.
- **Test only `PenWidthMode.Screen` at world origin `(0, 0)`** — strongest case: shorter runtime. Rejected because the user requested both pen modes and moving/multi-area coverage.

## Consequences

- **Benefit:** Exhaustively verifies ink capture, smoothing, LOD simplification, per-LOD tiling, camera-relative `f64` transforms, off-center wheel zoom anchoring, mid-stroke camera motion, and accumulated CPU render performance across all 117 reachable discrete wheel-click zoom levels in both pen modes without slowing down default `blood test`.
- **Cost / trade-off:** Adds `src/ink_zoom_sweep_tests.blood` and `HIPPOCOMPASS_INK_CIRCLE_SWEEP` to maintain; headless `ui.Scene` timings measure CPU host and `pkg/ui` projection only (excluding GPU rasterization and compositor latency).
- **Verification:**
  - `BLOOD_NO_VERDICT_CACHE=1 HIPPOCOMPASS_INK_CIRCLE_SWEEP=1 blood test 'hippocompass.' -k 'ink zoom-sweep circle' --release --engine native --show-output --timeout 600` passed (`1,544` circles, `2,066` wheel clicks, `23.3 s`):
    - Dense & quantized circles: worst radial error `0.647 px`, worst band `0.647 px`, min ratio `0.9923`, worst turn `0.000°`, worst tangent error `0.017 px`.
    - `sparse32`: worst overall error `6.815 px` (expected Stage-1 `0.45` exponential attenuation), steady-state `band_px < 2.0` and `ratio >= 0.98`, worst turn `0.000°`.
    - `reinspection`: `0` `completed_misses` across all 232 wheel clicks per mode (`wheel_us = 2/2/13`).
    - Global timing (`p50/p95/max` µs): `draw_us = 4/24/63`, `commit_us = 69/135/3199`, `ui_us = 1025/5058/12238`, `wheel_us = 7/25/40670`.
  - **Architectural observation:** When giant `0.001x` circles (`R_w = 120,000 wu`) are zoomed into `Detail` (`tile_size = 256`), accumulated tile counts reach `4,113–7,892` and the LOD-boundary wheel click spikes to `31.5–40.7 ms` — concrete data motivating Stage 2 (multi-scale ink tile pyramid) in [unlimited zoom, screen-size tree LOD, and togglable pen width mode](../../proposed/architecture/2026-12-28-unlimited-zoom-and-screen-size-lod.md).
  - Related: [Unlimited zoom Stage 1 and togglable pen width mode](../../implemented/architecture/2026-12-28-unlimited-zoom-stage1-and-pen-width-mode.md), [Capture-scale-aware ink smoothing](../../implemented/bug-fix/2026-12-28-capture-scale-ink-smoothing.md), [Ink simplification and world tiling](../../implemented/architecture/2026-12-26-ink-simplification-and-world-tiling.md), and [Ink pipeline internals](../../../../docs/internals/ink-pipeline.md).
