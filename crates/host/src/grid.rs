//! Host-native adaptive grid geometry for the infinite 2D canvas.
//!
//! Grid lines are aligned to world coordinates (multiples of an adaptive world step) and
//! projected into viewport-local screen space from the camera snapshot. Spacing adapts by powers
//! of two from `BASE_WORLD_STEP` so screen spacing stays in `[MIN_SCREEN_SPACING, MAX_SCREEN_SPACING]`
//! (for the camera's zoom clamp of 0.1..8 it is in [24, 48) px), bounding the line count.
//! Every line has constant screen thickness `LINE_WIDTH` logical points, independent of zoom.

use rune::{Color, LineCap, Shape};

use crate::camera::{CameraSnapshot, sanitize_zoom};

/// World-space grid spacing at zoom 1 before adaptation.
pub const BASE_WORLD_STEP: f32 = 16.0;
/// Minimum on-screen spacing between grid lines, in logical points.
pub const MIN_SCREEN_SPACING: f32 = 24.0;
/// Maximum on-screen spacing between grid lines, in logical points.
pub const MAX_SCREEN_SPACING: f32 = 96.0;
/// Every Nth grid line is a stronger "major" line (including the world axes).
pub const MAJOR_LINE_EVERY: i64 = 4;
/// Constant screen-space grid line thickness, in logical points.
pub const LINE_WIDTH: f32 = 1.0;
/// Hard cap on grid lines generated per axis for pathological viewports.
pub const MAX_LINES_PER_AXIS: usize = 512;

/// One world-aligned grid line projected into screen space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GridLine {
    /// Coordinate along the line's perpendicular axis in world units.
    pub world: f32,
    /// Position along the line's perpendicular axis in viewport-local logical points.
    pub screen: f32,
    /// Whether this line belongs to the stronger every-Nth subset.
    pub major: bool,
}

/// Complete grid geometry for one camera snapshot.
#[derive(Clone, Debug, PartialEq)]
pub struct GridGeometry {
    pub world_step: f32,
    pub screen_spacing: f32,
    pub line_width: f32,
    pub vertical: Vec<GridLine>,
    pub horizontal: Vec<GridLine>,
}

impl GridGeometry {
    pub fn line_count(&self) -> usize {
        self.vertical.len() + self.horizontal.len()
    }
}

/// Adaptive world step for `zoom`, chosen so `world_step * zoom` is at least
/// `MIN_SCREEN_SPACING` and at most `MAX_SCREEN_SPACING`, with `BASE_WORLD_STEP * 2^k` steps.
pub fn world_step(zoom: f32) -> f32 {
    let zoom = sanitize_zoom(zoom);
    let mut step = BASE_WORLD_STEP;
    let mut guard = 0u32;
    while step * zoom < MIN_SCREEN_SPACING && guard < 64 {
        step *= 2.0;
        guard += 1;
    }
    while step * 0.5 * zoom >= MIN_SCREEN_SPACING && guard < 128 {
        step *= 0.5;
        guard += 1;
    }
    while step * zoom > MAX_SCREEN_SPACING && guard < 256 {
        step *= 0.5;
        guard += 1;
    }
    step
}

fn sanitize_len(value: f32) -> f32 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        0.0
    }
}

fn sanitize_coord(value: f32) -> f32 {
    if value.is_finite() { value } else { 0.0 }
}

/// Compute world-aligned grid lines for `camera`, in viewport-local screen coordinates.
pub fn grid_geometry(camera: &CameraSnapshot) -> GridGeometry {
    let zoom = sanitize_zoom(camera.zoom);
    let width = sanitize_len(camera.viewport_width);
    let height = sanitize_len(camera.viewport_height);
    let step = world_step(zoom);
    let mut vertical = Vec::new();
    let mut horizontal = Vec::new();
    if width > 0.0 && height > 0.0 {
        collect_axis(
            sanitize_coord(camera.center_x),
            width,
            zoom,
            step,
            &mut vertical,
        );
        collect_axis(
            sanitize_coord(camera.center_y),
            height,
            zoom,
            step,
            &mut horizontal,
        );
    }
    GridGeometry {
        world_step: step,
        screen_spacing: step * zoom,
        line_width: LINE_WIDTH,
        vertical,
        horizontal,
    }
}

fn collect_axis(center: f32, length: f32, zoom: f32, step: f32, out: &mut Vec<GridLine>) {
    let half = length as f64 * 0.5;
    let center = center as f64;
    let zoom = zoom as f64;
    let step = step as f64;
    let world_min = center - half / zoom;
    let world_max = center + half / zoom;
    let first = (world_min / step).ceil();
    let last = (world_max / step).floor();
    if !first.is_finite() || !last.is_finite() || last < first {
        return;
    }
    let count = (last - first + 1.0).clamp(0.0, MAX_LINES_PER_AXIS as f64) as usize;
    out.reserve(count);
    for index in 0..count {
        let k = first + index as f64;
        let world = k * step;
        let world_f32 = world as f32;
        if !world_f32.is_finite() {
            continue;
        }
        let screen = ((world - center) * zoom + half) as f32;
        if !screen.is_finite() {
            continue;
        }
        let major = k.rem_euclid(MAJOR_LINE_EVERY as f64) == 0.0;
        out.push(GridLine {
            world: world_f32,
            screen,
            major,
        });
    }
}

/// Screen-space grid primitives clipped to the viewport bounds, drawn with constant thickness.
pub fn grid_shape(camera: &CameraSnapshot, minor: Color, major: Color) -> Shape {
    let geometry = grid_geometry(camera);
    let width = sanitize_len(camera.viewport_width);
    let height = sanitize_len(camera.viewport_height);
    let mut shape = Shape::with_capacity(geometry.vertical.len() + geometry.horizontal.len());
    for line in &geometry.vertical {
        let color = if line.major { major } else { minor };
        shape = shape.segment(
            [line.screen, 0.0],
            [line.screen, height],
            geometry.line_width,
            LineCap::Butt,
            color,
        );
    }
    for line in &geometry.horizontal {
        let color = if line.major { major } else { minor };
        shape = shape.segment(
            [0.0, line.screen],
            [width, line.screen],
            geometry.line_width,
            LineCap::Butt,
            color,
        );
    }
    shape
}
