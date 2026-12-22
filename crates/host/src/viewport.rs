//! Runtime viewport surface geometry and the canonical world<->viewport transform.
//!
//! The viewport owns only runtime surface geometry (size in logical points). It never owns
//! content, layers, camera pose, or persisted state. The camera service contributes a view
//! transform and editor commands over that viewport; the RootScene/view own layers and content.
//!
//! `ViewTransform` is the single implementation of the world<->viewport mapping and its exact
//! inverse. Rendering/content placement (via `LayerTransform`), grid generation, visible-world
//! queries, pointer mapping, and camera policy commands all use it instead of duplicating the
//! transform arithmetic.
//!
//! World coordinates use the WorldSpace convention: y-down, one world unit equals one logical
//! point at zoom 1, fixed origin. Viewport coordinates are viewport-local logical points:
//! `(0, 0)` is the viewport's top-left corner and `(width, height)` its bottom-right.

use std::cell::Cell;

use crate::camera::{DEFAULT_CENTER, sanitize_zoom};

/// Axis-aligned rectangle in world units (or any consistent 2D units).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    /// Whether all coordinates are finite and the extents are non-negative.
    pub fn is_valid(&self) -> bool {
        self.x.is_finite()
            && self.y.is_finite()
            && self.width.is_finite()
            && self.height.is_finite()
            && self.width >= 0.0
            && self.height >= 0.0
    }

    /// Center point of the rectangle.
    pub fn center(&self) -> [f32; 2] {
        [self.x + self.width * 0.5, self.y + self.height * 0.5]
    }
}

/// Shared runtime viewport surface size in logical points.
///
/// Interior mutability lets `State`, the native view, and the camera service share one
/// `Rc<Viewport>` without putting viewport geometry on the camera state. Non-finite or
/// non-positive sizes sanitize to `0`. The viewport is runtime-only and never persisted.
#[derive(Clone, Debug, Default)]
pub struct Viewport {
    width: Cell<f32>,
    height: Cell<f32>,
}

impl Viewport {
    /// Create a viewport with sanitized width/height in logical points.
    pub fn new(width: f32, height: f32) -> Self {
        Self {
            width: Cell::new(sanitize_length(width)),
            height: Cell::new(sanitize_length(height)),
        }
    }

    /// Current viewport size `[width, height]` in logical points.
    pub fn size(&self) -> [f32; 2] {
        [self.width.get(), self.height.get()]
    }

    pub fn width(&self) -> f32 {
        self.width.get()
    }

    pub fn height(&self) -> f32 {
        self.height.get()
    }

    /// Update the viewport surface size in logical points. Non-finite or non-positive sizes
    /// sanitize to `0`. Returns whether the sanitized size changed.
    pub fn set_size(&self, width: f32, height: f32) -> bool {
        let width = sanitize_length(width);
        let height = sanitize_length(height);
        if width == self.width.get() && height == self.height.get() {
            return false;
        }
        self.width.set(width);
        self.height.set(height);
        true
    }
}

/// Affine placement of world content in viewport coordinates: `world * scale + offset`.
///
/// Applying this affine transform to a world point equals `ViewTransform::world_to_viewport`
/// for the same transform.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayerTransform {
    pub scale: f32,
    pub offset: [f32; 2],
}

impl LayerTransform {
    /// Apply `world * scale + offset`.
    pub fn apply(&self, world: [f32; 2]) -> [f32; 2] {
        [
            world[0] * self.scale + self.offset[0],
            world[1] * self.scale + self.offset[1],
        ]
    }
}

/// Immutable, sanitized world<->viewport transform and its exact inverse.
///
/// Viewport size and center/zoom are captured at construction, so the transform is a consistent
/// snapshot of the current viewport and camera pose. All accessors expose sanitized values.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewTransform {
    viewport_width: f32,
    viewport_height: f32,
    center_x: f32,
    center_y: f32,
    zoom: f32,
}

impl ViewTransform {
    /// Build a transform from runtime viewport size, world center, and zoom. Non-finite or
    /// non-positive viewport extents become `0`, non-finite center coordinates fall back to
    /// the default center coordinate, and zoom is sanitized/clamped by `sanitize_zoom`.
    pub fn new(viewport_size: [f32; 2], center: [f32; 2], zoom: f32) -> Self {
        Self {
            viewport_width: sanitize_length(viewport_size[0]),
            viewport_height: sanitize_length(viewport_size[1]),
            center_x: finite_or(center[0], DEFAULT_CENTER[0]),
            center_y: finite_or(center[1], DEFAULT_CENTER[1]),
            zoom: sanitize_zoom(zoom),
        }
    }

    pub fn center(&self) -> [f32; 2] {
        [self.center_x, self.center_y]
    }

    pub fn zoom(&self) -> f32 {
        self.zoom
    }

    pub fn viewport_size(&self) -> [f32; 2] {
        [self.viewport_width, self.viewport_height]
    }

    pub fn width(&self) -> f32 {
        self.viewport_width
    }

    pub fn height(&self) -> f32 {
        self.viewport_height
    }

    fn world_to_viewport_f64(&self, wx: f64, wy: f64) -> (f64, f64) {
        let zoom = self.zoom as f64;
        let center_x = self.center_x as f64;
        let center_y = self.center_y as f64;
        (
            (wx - center_x) * zoom + self.viewport_width as f64 * 0.5,
            (wy - center_y) * zoom + self.viewport_height as f64 * 0.5,
        )
    }

    fn viewport_to_world_f64(&self, sx: f64, sy: f64) -> (f64, f64) {
        let zoom = self.zoom as f64;
        let center_x = self.center_x as f64;
        let center_y = self.center_y as f64;
        (
            (sx - self.viewport_width as f64 * 0.5) / zoom + center_x,
            (sy - self.viewport_height as f64 * 0.5) / zoom + center_y,
        )
    }

    /// World point -> viewport-local point. A non-finite world coordinate falls back to the
    /// corresponding current center coordinate (the viewport center).
    pub fn world_to_viewport(&self, world: [f32; 2]) -> [f32; 2] {
        let wx = finite_or(world[0], self.center_x) as f64;
        let wy = finite_or(world[1], self.center_y) as f64;
        let (sx, sy) = self.world_to_viewport_f64(wx, wy);
        [sx as f32, sy as f32]
    }

    /// Viewport-local point -> world point, the exact inverse of `world_to_viewport`. A
    /// non-finite viewport coordinate falls back to the corresponding viewport center.
    pub fn viewport_to_world(&self, viewport: [f32; 2]) -> [f32; 2] {
        let half_width = self.viewport_width as f64 * 0.5;
        let half_height = self.viewport_height as f64 * 0.5;
        let sx = if viewport[0].is_finite() {
            viewport[0] as f64
        } else {
            half_width
        };
        let sy = if viewport[1].is_finite() {
            viewport[1] as f64
        } else {
            half_height
        };
        let (wx, wy) = self.viewport_to_world_f64(sx, sy);
        [wx as f32, wy as f32]
    }

    /// Convert a viewport-space delta to a world-space delta by the inverse zoom scale.
    /// Non-finite delta components sanitize to `0`.
    pub fn viewport_delta_to_world_delta(&self, delta: [f32; 2]) -> [f32; 2] {
        if !delta[0].is_finite() || !delta[1].is_finite() {
            return [0.0, 0.0];
        }
        let zoom = self.zoom as f64;
        [
            (delta[0] as f64 / zoom) as f32,
            (delta[1] as f64 / zoom) as f32,
        ]
    }

    /// Visible world rectangle, expanded by `padding` viewport points on every side.
    ///
    /// Derived by inverse-mapping the padded viewport corners through the canonical inverse.
    /// Non-finite or negative padding is treated as `0`.
    pub fn visible_world_rect(&self, padding: f32) -> Rect {
        let padding = if padding.is_finite() && padding > 0.0 {
            padding as f64
        } else {
            0.0
        };
        let (left, top) = self.viewport_to_world_f64(-padding, -padding);
        let (right, bottom) = self.viewport_to_world_f64(
            self.viewport_width as f64 + padding,
            self.viewport_height as f64 + padding,
        );
        Rect::new(
            left as f32,
            top as f32,
            (right - left) as f32,
            (bottom - top) as f32,
        )
    }

    /// Affine placement for world content layers: `world * scale + offset`, matching
    /// `world_to_viewport`.
    pub fn layer_transform(&self) -> LayerTransform {
        let zoom = self.zoom as f64;
        let offset_x = self.viewport_width as f64 * 0.5 - self.center_x as f64 * zoom;
        let offset_y = self.viewport_height as f64 * 0.5 - self.center_y as f64 * zoom;
        LayerTransform {
            scale: self.zoom,
            offset: [offset_x as f32, offset_y as f32],
        }
    }
}

fn sanitize_length(value: f32) -> f32 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        0.0
    }
}

fn finite_or(value: f32, fallback: f32) -> f32 {
    if value.is_finite() { value } else { fallback }
}
