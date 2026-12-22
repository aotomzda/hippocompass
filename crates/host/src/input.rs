//! Pure zoom-factor math shared by the script fallback/native input and unit tests, plus drag
//! facades over the camera service.
//!
//! Workspace wheel policy lives in the default workspace controller (`scripts/workspace/init.js`)
//! and its minimal native fallback in `view.rs`. Camera pan/zoom and viewport-delta math live
//! in the camera service/controller (`camera.rs`) using the canonical `ViewTransform`.

use crate::camera::CameraHandle;

/// Wheel points per unit in the exponent of the default wheel zoom factor.
pub const WHEEL_ZOOM_POINTS_PER_UNIT: f32 = 200.0;
/// Smallest multiplier accepted from a wheel delta.
pub const WHEEL_ZOOM_FACTOR_MIN: f32 = 0.05;
/// Largest multiplier accepted from a wheel delta.
pub const WHEEL_ZOOM_FACTOR_MAX: f32 = 20.0;

/// Convert a wheel vertical delta into a zoom multiplier: `exp(dy / 200).clamp(0.05, 20)`.
///
/// Used only by the minimal native fallback when the workspace controller cannot handle input
/// (the default controller implements the same formula in script). Positive `dy` zooms in;
/// non-finite or zero deltas produce `1.0` (no change). The symmetric exponential mapping makes
/// equal opposite deltas reciprocal, so repeated scroll up/down cancels instead of drifting.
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

/// Host-side command facade mirroring the Rune view's drag lifecycle for tests/tools.
pub fn drag_begin(camera: &CameraHandle) -> [f32; 2] {
    camera.begin_drag()
}

/// Host-side command facade for drag movement from the saved Down center.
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
