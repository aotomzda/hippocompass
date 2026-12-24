//! Native default wheel policy, pure zoom-factor math, and drag facades over the camera
//! service.
//!
//! Direct input hooks (`input_hooks`) run first when a hooks root is mounted; when no hook
//! consumes a wheel event, [`apply_wheel_default`] is the native default policy over the camera
//! service. Camera pan/zoom and viewport-delta math live in the camera service (`camera.rs`)
//! using the canonical `ViewTransform`.

use rune::WheelEvent;

use crate::camera::CameraHandle;

/// Wheel points per unit in the exponent of the default wheel zoom factor.
pub const WHEEL_ZOOM_POINTS_PER_UNIT: f32 = 200.0;
/// Smallest multiplier accepted from a wheel delta.
pub const WHEEL_ZOOM_FACTOR_MIN: f32 = 0.05;
/// Largest multiplier accepted from a wheel delta.
pub const WHEEL_ZOOM_FACTOR_MAX: f32 = 20.0;

/// Convert a wheel vertical delta into a zoom multiplier: `exp(dy / 200).clamp(0.05, 20)`.
///
/// Positive `dy` zooms in; non-finite or zero deltas produce `1.0` (no change). The symmetric
/// exponential mapping makes equal opposite deltas reciprocal, so repeated scroll up/down
/// cancels instead of drifting.
pub fn wheel_zoom_factor(dy: f32) -> f32 {
    if !dy.is_finite() {
        return 1.0;
    }
    let exponent = f64::from(dy) / f64::from(WHEEL_ZOOM_POINTS_PER_UNIT);
    exponent.exp().clamp(
        f64::from(WHEEL_ZOOM_FACTOR_MIN),
        f64::from(WHEEL_ZOOM_FACTOR_MAX),
    ) as f32
}

/// Apply the native default workspace wheel policy to `event` for `camera`.
///
/// Cancelled and zero-delta events are ignored. Touch/precise input, Shift/Alt-held input, and
/// horizontal-dominant deltas pan through the camera service; other wheel input zooms at the
/// cursor with [`wheel_zoom_factor`]. Non-finite numbers are sanitized to zero. Returns whether
/// the camera pose changed. `InputPipeline::dispatch_wheel` runs this inside
/// `CameraHandle::with_continuous_input` and the view flushes pending view state on gesture end
/// through the drag-aware flush (deferred while a middle-button pan drag is active).
pub fn apply_wheel_default(camera: &CameraHandle, event: &WheelEvent) -> bool {
    if event.cancelled {
        return false;
    }
    let dx = finite(event.dx);
    let dy = finite(event.dy);
    if dx == 0.0 && dy == 0.0 {
        return false;
    }
    let pan =
        event.touch || event.precise || event.mods.shift || event.mods.alt || dx.abs() > dy.abs();
    if pan {
        camera.pan_by_screen_delta(dx, dy)
    } else {
        let factor = wheel_zoom_factor(dy);
        if factor == 1.0 {
            return false;
        }
        camera.zoom_at_screen([finite(event.x), finite(event.y)], factor)
    }
}

fn finite(value: f32) -> f32 {
    if value.is_finite() { value } else { 0.0 }
}

/// Convert a magnify gesture delta into a zoom multiplier (`1 + delta`), or `None` when the
/// delta is non-finite or would not produce a positive multiplier.
pub fn magnify_zoom_factor(delta: f32) -> Option<f32> {
    if !delta.is_finite() {
        return None;
    }
    let factor = 1.0 + delta;
    if factor.is_finite() && factor > 0.0 {
        Some(factor)
    } else {
        None
    }
}

/// Host-side command facade mirroring the middle-pan tool's drag lifecycle for tests/tools.
pub fn drag_begin(camera: &CameraHandle) -> [f32; 2] {
    camera.begin_drag()
}

/// Host-side command facade for incremental drag movement: `dx`/`dy` are cumulative pointer
/// deltas and only the new delta since the previous drag event is applied from the current
/// center and zoom.
pub fn drag_move(camera: &CameraHandle, start_center: [f32; 2], dx: f32, dy: f32) -> bool {
    camera.drag_to(start_center, dx, dy)
}

/// Host-side command facade for drag Up (restores `start_center` when cancelled).
pub fn drag_end(
    camera: &CameraHandle,
    start_center: [f32; 2],
    dx: f32,
    dy: f32,
    cancelled: bool,
) -> bool {
    camera.end_drag(start_center, dx, dy, cancelled)
}
