---
status: implemented
category: feature
topic: smooth wheel zoom animation
scope:
  - "src/host.blood"
  - "src/viewport.blood"
  - "src/view.blood"
  - "src/main.blood"
  - "src/content.blood"
  - "src/script_bridge.blood"
  - "src/psychoscript_tests.blood"
  - "docs/internals/input-pipeline.md"
  - "docs/history/changelog.md"
decided: 2027-01-02
supersedes: []
---

# Snappy velocity-adaptive smooth wheel zoom and zoom-out descendant fix

## Problem

Discrete mouse-wheel scrolling jumped the camera directly to the new zoom level on each wheel event, causing an abrupt visual change. The user asked for smooth zoom animation that is also snappy and speed-adaptive (fast multi-level scroll bursts arrive quickly rather than crawling at a fixed animation speed).

While inspecting the deep zoom-out path reported alongside the request (the scale badge continued counting down past `1e-6` while canvas strokes stayed frozen at the same scale), we found three bugs:
1. `ViewTransform.new_f64_zoom` and `ViewTransform.zoom_d()` clamped descendant `SpaceFrame` and `WorldPortal` projections to `[1e-6, 1e6]`, freezing child frame strokes at `1e-6` once `depth_exp <= -20`.
2. `draw_descendant_frames_rec` skipped `cf.shapes` when `max_px >= 36.0` and skipped empty intermediate wrapper frames when `max_px < 36.0`.
3. `dispatch_script_raw_args` `cam_changed` only checked local `camera`/`anchor` equality, missing `active_frame`, `depth_exp`, and `world.id` transitions, and did not cancel in-flight wheel easing.

## Decision

1. **Velocity-adaptive additive log-zoom reservoir (`SmoothZoomAnim` in `src/host.blood`):**
   - Stores `active`, `anchor_screen`, `remaining_d_log`, `last_ms`, `last_wheel_ms`, and `scroll_speed` (`@derive(Copy, Eq, Show)`).
   - Uses exponential ease-out whose time constant `effective_tau_s()` interpolates between `SMOOTH_ZOOM_TAU_SLOW_S = 0.040 s` (single gentle click) and `SMOOTH_ZOOM_TAU_FAST_S = 0.016 s` (rapid multi-level burst), driven by measured `scroll_speed` within `SMOOTH_ZOOM_BURST_WINDOW_MS = 300 ms` (`[2.0, 20.0]` log-zoom/s) and queued `remaining_d_log` (`[0.6, 3.0]`).
   - `dt` is clamped to `[1 ms, 50 ms]`; `SMOOTH_ZOOM_EPSILON = 0.001` trims the invisible asymptote tail by snapping the exact remaining residual for zero drift.
   - `finish()` preserves `last_wheel_ms` and `scroll_speed` across consecutive bursts; `clear()` resets everything on explicit cancellation.
   - Applying incremental `d_log` steps through `zoom_infinite_at_screen` + `auto_rebase` + `auto_portal_rebase` stays invariant across `2^20` telescoping `SpaceFrame` hops and `WorldPortal` hops.
   - First sub-step runs immediately on the wheel event; same-direction clicks accumulate; opposite-direction clicks replace the opposing residual for instant reversal.
2. **Decoupled `HostMsg.ZoomTick` (`8 ms`) and `WheelZoomMode`:**
   - `HostState.handle_wheel_full(event, now_ms, mode: WheelZoomMode)` routes desktop `.Wheel` in `src/main.blood` with `.Smooth`, while keeping synchronous callers and tests explicit with `.Immediate` (eliminating `unwired_export`).
   - `src/main.blood` arms `HostMsg.ZoomTick` at `SMOOTH_ZOOM_TICK_MS = 8 ms` only while `zoom_anim.active` is true, independent of `FrameTick` and `units.is_empty()`, and defers `flush_camera(false)` until settlement.
   - `HostState.poll_frame` also steps `step_smooth_zoom(now_ms)` before its `units.is_empty()` early return so headless callers advance easing too.
   - Conflicting camera transitions (pan drag/wheel, `CMD_CAMERA_{PAN,ZOOM,ZOOM_TO_FIT,ZOOM_TO_SELECTION,JUMP_TO_PARENT,ENTER_FRAME}`, `reset_to_root_space`, `switch_world`, scripted wheel claim, `@app/camera.zoomAt`, and any script `cam_changed`) cancel active smooth zoom; `switch_world_internal` preserves it across portal hops.
3. **Unclamped descendant/portal `ViewTransform` and frame-change detection:**
   - Added `ViewTransform.new_unclamped_f64_zoom` and updated `ViewTransform.zoom_d()` (`src/viewport.blood`, zero extra struct fields) so `draw_descendant_frames_rec` and `draw_world_portals` (`src/view.blood`) project scales `< 1e-6` and `> 1e6` accurately without clamping.
   - Updated `draw_descendant_frames_rec` to render `cf.shapes` and recurse through empty intermediate wrapper frames when `max_px < 36.0`.
   - Expanded `cam_changed` in `dispatch_script_raw_args` (`src/content.blood`) to check `active_frame`, `depth_exp`, and `world.id`, and cancel `zoom_anim` when any script camera mutation occurs.

## Alternatives considered

- **Interpolating toward an absolute `target_zoom`:** Strong case is simplicity for a bounded single-frame camera. Rejected because crossing `2^20` telescoping `SpaceFrame` tiers or `WorldPortal` boundaries changes the active frame's coordinate system and exponent mid-animation; an additive `remaining_d_log` reservoir stays invariant across frame and portal hops.
- **Fixed slow `tau` (e.g. `0.055 s`):** Strong case is uniform gentle feel. Rejected per user feedback because rapid multi-level scrolling felt sluggish instead of snapping quickly to the target level.
- **Adding `unclamped: bool` field to `ViewTransform`:** Strong case is explicit per-value flag. Rejected because constructors `new`/`new_f64`/`new_f64_zoom` already clamp via `sanitize_zoom_d`; removing the redundant clamp from `zoom_d()` and adding `new_unclamped_f64_zoom` keeps `ViewTransform` byte-identical in size and avoids struct bloat.
- **Reusing `HostMsg.FrameTick` (16–200 ms):** Strong case is avoiding a new `HostMsg` variant. Rejected because `FrameTick` is gated on `!units.is_empty()` / `next_timer_wake_ms` and clamped to `>= 16 ms`; a dedicated `ZoomTick` at `8 ms` works cleanly in the empty workspace and runs up to 120 Hz with zero idle overhead.

## Consequences

- **Benefits:** Snappy, velocity-adaptive smooth wheel zooming in empty and scripted workspaces, across `2^20` telescoping frames and portals; zero per-frame timer overhead when idle; zero disk write churn mid-scroll; exact convergence with zero drift; zooming out past `1e-6` now visually shrinks descendant strokes, shapes, and portals continuously instead of freezing at `1e-6`.
- **Costs/trade-offs:** Adds `SmoothZoomAnim` + `zoom_frame_armed` to `HostState`, `WheelZoomMode` parameter on `handle_wheel_full`, and one `HostMsg.ZoomTick` variant.
- **Verification:**
  - `blood check .`: `ok: check`
  - `blood lint .`: 0 findings in `src/*.blood` (5 pre-existing upstream `advice` items in `vendor/psychoscript/`)
  - `blood test 'hippocompass.' --engine native`: `ok listed=0 picked=193 executed=193 passed=193 failed=0 skipped=0 refused=0` (includes 6 new tests for empty-workspace monotonic glide/convergence, accumulation & reversal, `2^20` telescoping crossing, pan/reset cancellation, velocity-adaptive burst speed, and unclamped descendant zoom-out past `1e-6`)
