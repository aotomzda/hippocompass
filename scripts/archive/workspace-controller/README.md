# Archived workspace controller (ARCHIVED / NON-LIVE)

**Status: ARCHIVED / NON-LIVE.** This directory is reference material only. Its `init.js`
is the retired default workspace-controller script snapshot. It must never be loaded, mounted,
embedded, polled, watched, compiled into, or used as a fallback by the host, build scripts,
tests, launchers, or any other runtime path. No build or runtime path may include archive files.

## Provenance

- Original path: `scripts/workspace/init.js`
- Last live revision: `dc5adb16a94586267c8e98c6871fe9bdc482f62d` on `exp/thin-host`
- Retirement date: 2026-12-22
- Archived snapshot: `scripts/archive/workspace-controller/init.js` (unchanged copy of the
  last live source)

## Retirement reason and replacement

Retired per the promotion model in [docs/promotion.md](../../../docs/promotion.md): the
workspace wheel policy had both a disk-loaded PsychoScript controller and a native Rust fallback
implementing the same behavior. The policy was promoted to native Rust as the single
authoritative implementation:

- Replacement: native default wheel policy `input::apply_wheel_default` in
  `crates/host/src/input.rs`, called by `input_hooks::InputPipeline::dispatch_wheel`
  (invoked from `view::on_wheel` in `crates/host/src/view.rs`) inside
  `CameraHandle::with_continuous_input` after any mounted direct input hooks pass through.
- Factor math: `input::wheel_zoom_factor` (`exp(dy / 200).clamp(0.05, 20)`).
- Removed with the controller: the `WorkspaceController` VM/module, `State.workspace`,
  controller source polling/reload, `Paths.workspace`, `HIPPOCOMPASS_WORKSPACE`,
  `--workspace DIR`, and the controller-only `@app/input` capability/signal.
- Direct input hooks (`crates/host/src/input_hooks.rs`, opt-in `--hooks`/`HIPPOCOMPASS_HOOKS`)
  are a separate optional extension; they never load this archived script and are not a
  duplicate of the native default wheel policy.

## Original contract and behavior at retirement

- One default invisible, non-rendering workspace-controller PsychoScript VM, separate from
  `World` content and constructed with `ScriptOptions::with_ui(false)`; it never rendered a
  layer/element, had no `render`, lifecycle, or hot-state exports, and showed no error card.
- Loaded from `scripts/workspace/init.js` (overridable with `--workspace` or
  `HIPPOCOMPASS_WORKSPACE`) at startup, watched live, and hot-reloaded via `Script::reload`.
- Capabilities: `@app/camera` and `@app/config` for scripts, plus the controller-only
  `@app/input` module whose `events` signal (`workspace-input`) received raw viewport wheel
  payloads from the native view. Content units never received `@app/input`.
- Wheel policy in `init.js`: ignore cancelled and zero-delta events; pan via
  `camera.panBy(dx, dy)` for touch/precise wheel input, Shift/Alt-held wheel input, or
  horizontal-dominant deltas; otherwise zoom at the cursor via
  `camera.zoomAt(event.x, event.y, factor)` with
  `factor = exp(dy / 200)` clamped to `0.05..20` (non-finite numbers sanitized to zero;
  factor `1` skipped).
- Camera behavior: canonical `ViewTransform`, zoom clamped to `0.1..=8.0`, continuous-input
  deferral during input, coalesced frame flushes, gestures flushing on `GesturePhase::Ended`,
  and camera pose persisted to `state/workspace-view.json` through the camera service.
- Error/fallback semantics at retirement: startup directory/compile failures logged host
  errors and left the controller not live; live reload failures logged
  `workspace controller reload failed for <dir>: ...` and kept the last-good VM; the native
  fallback ran only when dispatch failed and the camera pose was unchanged (so a listener that
  threw after mutating the camera was not double-applied).

## Evidence pointers

- [docs/architecture.md](../../../docs/architecture.md) and
  [docs/scripting.md](../../../docs/scripting.md): current architecture and host/script
  boundary contracts (native default wheel policy and optional direct input hooks; the
  workspace-controller wheel path is described here only as historical context).
- Native wheel policy tests: `crates/host/tests/workspace.rs` and
  `crates/host/tests/input_default.rs`.
- Former controller/fallback parity and error-path tests lived in
  `crates/host/tests/workspace_controller.rs` and were removed with the controller; the
  applicable native edge cases (zoom/pan rules, equal/opposite cancellation, clamp, non-finite
  deltas, persistence, drag/magnify, empty 3-layer view) are covered by the native tests above.
