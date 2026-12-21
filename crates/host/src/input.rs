//! Pure input math shared by the native Rune handlers and unit tests.
//!
//! Plain wheel deltas pan content (camera center moves opposite the delta divided by zoom);
//! Ctrl/Cmd + wheel zooms at the pointer (unless Alt/Option is held or the delta is a touch pan);
//! magnify pinches zoom at the pointer. Drag pans from the camera center captured on drag Down
//! minus pointer travel divided by zoom.

use rune::Mods;

use crate::camera::CameraHandle;
use crate::camera::{DEFAULT_ZOOM, MIN_ZOOM};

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

/// Camera center while dragging from `start_center` by cumulative pointer travel `(dx, dy)`:
/// `start_center - (dx, dy) / zoom`. Invalid travel keeps `start_center`.
pub fn drag_pan_center(start_center: [f32; 2], dx: f32, dy: f32, zoom: f32) -> [f32; 2] {
    let sx = if start_center[0].is_finite() {
        start_center[0]
    } else {
        0.0
    };
    let sy = if start_center[1].is_finite() {
        start_center[1]
    } else {
        0.0
    };
    let zoom = if zoom.is_finite() {
        zoom.clamp(MIN_ZOOM, crate::camera::MAX_ZOOM)
    } else {
        DEFAULT_ZOOM
    };
    if !dx.is_finite() || !dy.is_finite() {
        return [sx, sy];
    }
    let x = sx - dx / zoom;
    let y = sy - dy / zoom;
    if x.is_finite() && y.is_finite() {
        [x, y]
    } else {
        [sx, sy]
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
