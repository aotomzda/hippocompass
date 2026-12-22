//! Pure input classification/factor math shared by the native Rune handlers and unit tests.
//!
//! This module classifies plain wheel vs Ctrl/Cmd zoom (unless Alt/Option is held or the delta
//! is a touch pan) and converts wheel/magnify deltas into zoom factors. Camera pan/zoom policy
//! and viewport-delta math live in the camera service/controller (`camera.rs`) using the
//! canonical `ViewTransform`; the drag facades below mirror the native view's drag lifecycle.

use rune::Mods;

use crate::camera::CameraHandle;

/// Wheel points that correspond to a 100% zoom change for Ctrl/Cmd + wheel.
pub const WHEEL_ZOOM_POINTS_PER_UNIT: f32 = 200.0;
/// Smallest multiplier accepted from a wheel delta.
pub const WHEEL_ZOOM_FACTOR_MIN: f32 = 0.05;
/// Largest multiplier accepted from a wheel delta.
pub const WHEEL_ZOOM_FACTOR_MAX: f32 = 20.0;

/// Whether a wheel event should zoom at the pointer rather than pan.
///
/// Matches Rune's canvas convention and native wheel routing: Ctrl/Cmd + wheel zooms only for
/// non-touch wheel input with Alt/Option not held. Alt-modified Ctrl/Cmd wheel arrives as a
/// plain `WheelEvent` on native hosts (Rune excludes Alt from synthetic pinch), and touchscreen
/// two-finger pans stay pans even if Ctrl/Cmd happens to be held.
pub fn wheel_is_zoom(mods: &Mods, touch: bool) -> bool {
    !touch && (mods.cmd || mods.ctrl) && !mods.alt
}

/// Convert a Ctrl/Cmd + wheel vertical delta into a zoom multiplier.
///
/// Positive `dy` (content moves down, wheel turned away from the user) zooms in, matching
/// Rune's pinch-wheel convention. Non-finite or zero deltas produce `1.0` (no change).
pub fn wheel_zoom_factor(dy: f32) -> f32 {
    if !dy.is_finite() {
        return 1.0;
    }
    (1.0 + dy / WHEEL_ZOOM_POINTS_PER_UNIT).clamp(WHEEL_ZOOM_FACTOR_MIN, WHEEL_ZOOM_FACTOR_MAX)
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
