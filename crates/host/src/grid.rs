//! Host-native adaptive grid geometry for the infinite 2D canvas.
//!
//! Grid lines are aligned to world coordinates (multiples of an adaptive world step), with
//! visible world bounds from the canonical `ViewTransform::visible_world_rect` and screen
//! positions from `ViewTransform::world_to_viewport`. Spacing adapts by powers of two from
//! `BASE_WORLD_STEP` so screen spacing stays in `[MIN_SCREEN_SPACING, MAX_SCREEN_SPACING]`
//! (for the camera's zoom clamp of 0.1..8 it is in [24, 48) px), bounding the line count.
//! Every line has constant screen thickness `LINE_WIDTH` logical points, independent of zoom.

use std::cell::RefCell;

use rune::{Color, LineCap, Shape};

use crate::camera::sanitize_zoom;
use crate::viewport::ViewTransform;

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

/// Complete grid geometry for one canonical view transform.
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

/// Compute world-aligned grid lines for `view`, in viewport-local screen coordinates.
pub fn grid_geometry(view: &ViewTransform) -> GridGeometry {
    let zoom = view.zoom();
    let viewport = view.viewport_size();
    let width = viewport[0];
    let height = viewport[1];
    let step = world_step(zoom);
    let mut vertical = Vec::new();
    let mut horizontal = Vec::new();
    if width > 0.0 && height > 0.0 {
        let visible = view.visible_world_rect(0.0);
        let step_f64 = step as f64;
        collect_axis(
            view,
            visible.x as f64,
            visible.x as f64 + visible.width as f64,
            step_f64,
            true,
            &mut vertical,
        );
        collect_axis(
            view,
            visible.y as f64,
            visible.y as f64 + visible.height as f64,
            step_f64,
            false,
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

fn collect_axis(
    view: &ViewTransform,
    world_min: f64,
    world_max: f64,
    step: f64,
    vertical: bool,
    out: &mut Vec<GridLine>,
) {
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
        let screen = if vertical {
            view.world_to_viewport([world_f32, 0.0])[0]
        } else {
            view.world_to_viewport([0.0, world_f32])[1]
        };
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
pub fn grid_shape(view: &ViewTransform, minor: Color, major: Color) -> Shape {
    let geometry = grid_geometry(view);
    let viewport = view.viewport_size();
    let width = viewport[0];
    let height = viewport[1];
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

#[derive(Clone, Copy, Debug, PartialEq)]
struct GridShapeKey {
    viewport_width: f32,
    viewport_height: f32,
    center: [f32; 2],
    zoom: f32,
    minor: Color,
    major: Color,
}

impl GridShapeKey {
    fn new(transform: &ViewTransform, minor: Color, major: Color) -> Self {
        let viewport = transform.viewport_size();
        Self {
            viewport_width: viewport[0],
            viewport_height: viewport[1],
            center: transform.center(),
            zoom: transform.zoom(),
            minor,
            major,
        }
    }
}

/// Single-entry cache of the grid `Shape` keyed by transform, viewport size, and resolved
/// minor/major colors. Any key change rebuilds the shape; repeated commits reuse it.
#[derive(Default)]
pub struct GridShapeCache {
    entry: RefCell<Option<(GridShapeKey, Shape)>>,
    #[cfg(test)]
    rebuilds: std::cell::Cell<u64>,
}

impl GridShapeCache {
    /// Return the cached shape when the key matches, otherwise rebuild and cache it.
    pub fn shape(&self, transform: &ViewTransform, minor: Color, major: Color) -> Shape {
        let key = GridShapeKey::new(transform, minor, major);
        if let Some((cached_key, shape)) = self.entry.borrow().as_ref()
            && *cached_key == key
        {
            return shape.clone();
        }
        let shape = grid_shape(transform, minor, major);
        *self.entry.borrow_mut() = Some((key, shape.clone()));
        #[cfg(test)]
        self.rebuilds.set(self.rebuilds.get().saturating_add(1));
        shape
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn color(r: f32, g: f32, b: f32, a: f32) -> Color {
        Color { r, g, b, a }
    }

    #[test]
    fn grid_shape_cache_matches_fresh_geometry_and_invalidates_on_every_key_part() {
        let cache = GridShapeCache::default();
        let minor = color(0.20, 0.25, 0.30, 1.0);
        let major = color(0.80, 0.82, 0.85, 1.0);
        let base = ViewTransform::new([960.0, 640.0], [0.0, 0.0], 1.0);

        let first = cache.shape(&base, minor, major);
        assert_eq!(first, grid_shape(&base, minor, major));
        assert_eq!(cache.rebuilds.get(), 1);

        let hit = cache.shape(&base, minor, major);
        assert_eq!(hit, first);
        assert_eq!(cache.rebuilds.get(), 1, "unchanged key reuses cached shape");

        let changes = [
            (
                "center",
                ViewTransform::new([960.0, 640.0], [32.0, -16.0], 1.0),
                minor,
                major,
            ),
            (
                "zoom",
                ViewTransform::new([960.0, 640.0], [0.0, 0.0], 1.5),
                minor,
                major,
            ),
            (
                "viewport width",
                ViewTransform::new([1000.0, 640.0], [0.0, 0.0], 1.0),
                minor,
                major,
            ),
            (
                "viewport height",
                ViewTransform::new([960.0, 700.0], [0.0, 0.0], 1.0),
                minor,
                major,
            ),
            ("minor color", base, color(0.21, 0.25, 0.30, 1.0), major),
            ("major color", base, minor, color(0.81, 0.82, 0.85, 1.0)),
        ];
        let mut rebuilds = 1;
        for (label, transform, next_minor, next_major) in changes {
            let shaped = cache.shape(&transform, next_minor, next_major);
            assert_eq!(
                shaped,
                grid_shape(&transform, next_minor, next_major),
                "{label} shape matches fresh geometry"
            );
            rebuilds += 1;
            assert_eq!(cache.rebuilds.get(), rebuilds, "{label} invalidates cache");
        }
    }
}
