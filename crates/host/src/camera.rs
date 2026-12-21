//! Native, host-owned camera service for the infinite 2D canvas.
//!
//! Coordinates are the WorldSpace convention: y-down, one world unit equals one logical point at
//! zoom 1, fixed origin. Screen coordinates are viewport-local logical points: `(0, 0)` is the
//! viewport's top-left corner and `(viewport_width, viewport_height)` its bottom-right.
//!
//! Zoom is clamped to `MIN_ZOOM..=MAX_ZOOM` (0.1..=8.0). The camera is independent of Rune and
//! works with no scripts or tools mounted. Center and zoom are persisted to a plain local JSON
//! file; the viewport size is runtime state and is never persisted. All public operations
//! tolerate non-finite or invalid input without panicking.

use std::cell::{Cell, RefCell};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::{Value, json};

/// Minimum camera zoom (zoomed far out).
pub const MIN_ZOOM: f32 = 0.1;
/// Maximum camera zoom (zoomed far in).
pub const MAX_ZOOM: f32 = 8.0;
/// Default camera zoom.
pub const DEFAULT_ZOOM: f32 = 1.0;
/// Default camera center in world units.
pub const DEFAULT_CENTER: [f32; 2] = [0.0, 0.0];
/// Schema version written to the view-state JSON file.
pub const VIEW_STATE_SCHEMA_VERSION: u32 = 1;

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

/// Persisted camera view state: center and zoom plus schema version. Never contains the
/// viewport size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewState {
    pub schema_version: u32,
    pub center_x: f32,
    pub center_y: f32,
    pub zoom: f32,
}

impl Default for ViewState {
    fn default() -> Self {
        Self {
            schema_version: VIEW_STATE_SCHEMA_VERSION,
            center_x: DEFAULT_CENTER[0],
            center_y: DEFAULT_CENTER[1],
            zoom: DEFAULT_ZOOM,
        }
    }
}

impl ViewState {
    /// Plain JSON encoding `{"schema_version":1,"center":[x,y],"zoom":z}`.
    pub fn encode(&self) -> String {
        let value = json!({
            "schema_version": self.schema_version,
            "center": [
                finite_or(self.center_x, DEFAULT_CENTER[0]),
                finite_or(self.center_y, DEFAULT_CENTER[1]),
            ],
            "zoom": sanitize_zoom(self.zoom),
        });
        let mut text = serde_json::to_string_pretty(&value).unwrap_or_else(|_| "{}".to_owned());
        text.push('\n');
        text
    }

    /// Decode view state, rejecting invalid JSON, wrong schema versions, wrong field types,
    /// non-finite values, or out-of-range values. Finite zoom outside the clamp is clamped.
    pub fn decode(text: &str) -> Result<Self, String> {
        let value: Value = serde_json::from_str(text).map_err(|e| format!("invalid JSON: {e}"))?;
        let object = value
            .as_object()
            .ok_or_else(|| "view state must be a JSON object".to_owned())?;
        let version = object
            .get("schema_version")
            .and_then(Value::as_u64)
            .ok_or_else(|| "missing numeric schema_version".to_owned())?;
        if version != u64::from(VIEW_STATE_SCHEMA_VERSION) {
            return Err(format!("unsupported view state schema version {version}"));
        }
        let center = object
            .get("center")
            .and_then(Value::as_array)
            .ok_or_else(|| "missing center [x, y]".to_owned())?;
        if center.len() != 2 {
            return Err("center must contain exactly two numbers".to_owned());
        }
        let cx = center[0]
            .as_f64()
            .ok_or_else(|| "center[0] must be a number".to_owned())? as f32;
        let cy = center[1]
            .as_f64()
            .ok_or_else(|| "center[1] must be a number".to_owned())? as f32;
        let zoom = object
            .get("zoom")
            .and_then(Value::as_f64)
            .ok_or_else(|| "missing numeric zoom".to_owned())? as f32;
        if !cx.is_finite() || !cy.is_finite() || !zoom.is_finite() || zoom <= 0.0 {
            return Err("view state values must be finite with a positive zoom".to_owned());
        }
        Ok(Self {
            schema_version: VIEW_STATE_SCHEMA_VERSION,
            center_x: cx,
            center_y: cy,
            zoom: sanitize_zoom(zoom),
        })
    }
}

/// Plain-file persistence for `ViewState`. Saves atomically through a sibling temp file and
/// rename, creating parent directories as needed.
#[derive(Clone, Debug)]
pub struct ViewStore {
    path: PathBuf,
}

impl ViewStore {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Load saved view state. Missing files, unreadable files, and invalid contents fall back
    /// to defaults without failing; invalid contents and read errors are logged to stderr.
    pub fn load(&self) -> ViewState {
        match fs::read_to_string(&self.path) {
            Ok(text) => match ViewState::decode(&text) {
                Ok(state) => state,
                Err(error) => {
                    eprintln!(
                        "hippocompass-host: ignoring invalid view state at {}: {error}",
                        self.path.display()
                    );
                    ViewState::default()
                }
            },
            Err(error) if error.kind() == io::ErrorKind::NotFound => ViewState::default(),
            Err(error) => {
                eprintln!(
                    "hippocompass-host: could not read view state at {}: {error}",
                    self.path.display()
                );
                ViewState::default()
            }
        }
    }

    /// Save `state` atomically: write a sibling temp file, then rename it over the target.
    pub fn save(&self, state: &ViewState) -> io::Result<()> {
        let parent = self.path.parent().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "state path has no parent directory",
            )
        })?;
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
        let file_name = self
            .path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("workspace-view.json");
        static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);
        let nonce = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let temp_path = parent.join(format!(".{file_name}.tmp-{}-{nonce}", std::process::id()));
        let text = state.encode();
        let write_result = (|| -> io::Result<()> {
            let mut file = fs::File::create(&temp_path)?;
            file.write_all(text.as_bytes())?;
            file.flush()?;
            Ok(())
        })();
        if let Err(error) = write_result {
            let _ = fs::remove_file(&temp_path);
            return Err(error);
        }
        if let Err(error) = fs::rename(&temp_path, &self.path) {
            let _ = fs::remove_file(&temp_path);
            return Err(error);
        }
        Ok(())
    }
}

/// Clamp a zoom value to `MIN_ZOOM..=MAX_ZOOM`; non-finite values fall back to `DEFAULT_ZOOM`.
pub fn sanitize_zoom(zoom: f32) -> f32 {
    if zoom.is_finite() {
        zoom.clamp(MIN_ZOOM, MAX_ZOOM)
    } else {
        DEFAULT_ZOOM
    }
}

fn finite_or(value: f32, fallback: f32) -> f32 {
    if value.is_finite() { value } else { fallback }
}

fn sanitize_viewport(value: f32) -> f32 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        0.0
    }
}

fn clamp_zoom_ratio(value: f32) -> Option<f32> {
    if value.is_nan() {
        None
    } else if value >= MAX_ZOOM {
        Some(MAX_ZOOM)
    } else if value <= MIN_ZOOM {
        Some(MIN_ZOOM)
    } else {
        Some(value)
    }
}

/// Immutable camera snapshot used by views and grid geometry.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraSnapshot {
    pub center_x: f32,
    pub center_y: f32,
    pub zoom: f32,
    pub viewport_width: f32,
    pub viewport_height: f32,
}

impl CameraSnapshot {
    pub fn center(&self) -> [f32; 2] {
        [self.center_x, self.center_y]
    }

    pub fn viewport(&self) -> [f32; 2] {
        [self.viewport_width, self.viewport_height]
    }

    /// World point -> viewport-local screen point.
    pub fn world_to_screen(&self, world: [f32; 2]) -> [f32; 2] {
        let zoom = sanitize_zoom(self.zoom);
        let center = self.center();
        let viewport = self.viewport();
        let wx = finite_or(world[0], center[0]);
        let wy = finite_or(world[1], center[1]);
        [
            (wx - center[0]) * zoom + viewport[0] * 0.5,
            (wy - center[1]) * zoom + viewport[1] * 0.5,
        ]
    }

    /// Viewport-local screen point -> world point.
    pub fn screen_to_world(&self, screen: [f32; 2]) -> [f32; 2] {
        let zoom = sanitize_zoom(self.zoom);
        let center = self.center();
        let viewport = self.viewport();
        let sx = finite_or(screen[0], viewport[0] * 0.5);
        let sy = finite_or(screen[1], viewport[1] * 0.5);
        [
            (sx - viewport[0] * 0.5) / zoom + center[0],
            (sy - viewport[1] * 0.5) / zoom + center[1],
        ]
    }

    /// Visible world rectangle, expanded by `padding` screen points on every side.
    pub fn visible_world_rect(&self, padding: f32) -> Rect {
        let zoom = sanitize_zoom(self.zoom);
        let center = self.center();
        let viewport = self.viewport();
        let padding = if padding.is_finite() && padding > 0.0 {
            padding
        } else {
            0.0
        };
        let width = (viewport[0] + 2.0 * padding) / zoom;
        let height = (viewport[1] + 2.0 * padding) / zoom;
        Rect {
            x: center[0] - width * 0.5,
            y: center[1] - height * 0.5,
            width,
            height,
        }
    }

    pub fn to_view_state(&self) -> ViewState {
        ViewState {
            schema_version: VIEW_STATE_SCHEMA_VERSION,
            center_x: finite_or(self.center_x, DEFAULT_CENTER[0]),
            center_y: finite_or(self.center_y, DEFAULT_CENTER[1]),
            zoom: sanitize_zoom(self.zoom),
        }
    }
}

/// Mutable camera state. Always holds finite center/zoom within the clamp and a non-negative
/// viewport.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    center_x: f32,
    center_y: f32,
    zoom: f32,
    viewport_width: f32,
    viewport_height: f32,
}

impl Default for Camera {
    fn default() -> Self {
        Self::new(0.0, 0.0)
    }
}

impl Camera {
    /// Default view at origin, zoom 1, with the given viewport size in logical points.
    pub fn new(viewport_width: f32, viewport_height: f32) -> Self {
        Self {
            center_x: DEFAULT_CENTER[0],
            center_y: DEFAULT_CENTER[1],
            zoom: DEFAULT_ZOOM,
            viewport_width: sanitize_viewport(viewport_width),
            viewport_height: sanitize_viewport(viewport_height),
        }
    }

    /// Build a camera from persisted view state and a runtime viewport size.
    pub fn from_view_state(state: &ViewState, viewport_width: f32, viewport_height: f32) -> Self {
        Self {
            center_x: finite_or(state.center_x, DEFAULT_CENTER[0]),
            center_y: finite_or(state.center_y, DEFAULT_CENTER[1]),
            zoom: sanitize_zoom(state.zoom),
            viewport_width: sanitize_viewport(viewport_width),
            viewport_height: sanitize_viewport(viewport_height),
        }
    }

    pub fn snapshot(&self) -> CameraSnapshot {
        CameraSnapshot {
            center_x: self.center_x,
            center_y: self.center_y,
            zoom: self.zoom,
            viewport_width: self.viewport_width,
            viewport_height: self.viewport_height,
        }
    }

    pub fn view_state(&self) -> ViewState {
        ViewState {
            schema_version: VIEW_STATE_SCHEMA_VERSION,
            center_x: self.center_x,
            center_y: self.center_y,
            zoom: self.zoom,
        }
    }

    pub fn center(&self) -> [f32; 2] {
        [self.center_x, self.center_y]
    }

    pub fn zoom(&self) -> f32 {
        self.zoom
    }

    pub fn viewport(&self) -> [f32; 2] {
        [self.viewport_width, self.viewport_height]
    }

    /// Update the viewport size in logical points. Non-finite or negative sizes become 0.
    /// Returns whether the viewport changed.
    pub fn set_viewport(&mut self, width: f32, height: f32) -> bool {
        let width = sanitize_viewport(width);
        let height = sanitize_viewport(height);
        if width == self.viewport_width && height == self.viewport_height {
            return false;
        }
        self.viewport_width = width;
        self.viewport_height = height;
        true
    }

    /// Set the world center; non-finite coordinates are ignored.
    pub fn set_center(&mut self, center: [f32; 2]) -> bool {
        if !center[0].is_finite() || !center[1].is_finite() {
            return false;
        }
        if center[0] == self.center_x && center[1] == self.center_y {
            return false;
        }
        self.center_x = center[0];
        self.center_y = center[1];
        true
    }

    /// Pan content by a screen-space delta: center moves opposite the delta divided by zoom.
    /// This is the shared behavior for plain wheel and drag panning. Non-finite deltas are
    /// ignored.
    pub fn pan_by_screen_delta(&mut self, dx: f32, dy: f32) -> bool {
        if !dx.is_finite() || !dy.is_finite() {
            return false;
        }
        let x = self.center_x - dx / self.zoom;
        let y = self.center_y - dy / self.zoom;
        self.set_center([x, y])
    }

    /// Multiply zoom by `factor` while keeping the world point under `anchor` (viewport-local
    /// screen points) fixed. Invalid factors are ignored; a non-finite anchor falls back to the
    /// viewport center. Zoom is clamped to `MIN_ZOOM..=MAX_ZOOM`.
    pub fn zoom_at_screen(&mut self, anchor: [f32; 2], factor: f32) -> bool {
        if !factor.is_finite() || factor <= 0.0 {
            return false;
        }
        let raw = self.zoom * factor;
        let Some(new_zoom) = clamp_zoom_ratio(raw) else {
            return false;
        };
        if new_zoom == self.zoom {
            return false;
        }
        let anchor = if anchor[0].is_finite() && anchor[1].is_finite() {
            anchor
        } else {
            [self.viewport_width * 0.5, self.viewport_height * 0.5]
        };
        let half_w = self.viewport_width as f64 * 0.5;
        let half_h = self.viewport_height as f64 * 0.5;
        let ax = anchor[0] as f64;
        let ay = anchor[1] as f64;
        let old_zoom = self.zoom as f64;
        let new_zoom_f = new_zoom as f64;
        let world_x = (ax - half_w) / old_zoom + self.center_x as f64;
        let world_y = (ay - half_h) / old_zoom + self.center_y as f64;
        let next_x = world_x - (ax - half_w) / new_zoom_f;
        let next_y = world_y - (ay - half_h) / new_zoom_f;
        if !next_x.is_finite() || !next_y.is_finite() {
            return false;
        }
        let next_x = next_x as f32;
        let next_y = next_y as f32;
        if !next_x.is_finite() || !next_y.is_finite() {
            return false;
        }
        self.zoom = new_zoom;
        self.center_x = next_x;
        self.center_y = next_y;
        true
    }

    /// Fit `bounds` inside the viewport with `padding` screen points on every side, centered on
    /// the bounds' center. Degenerate bounds are handled safely: zero width or height fits only
    /// along the positive extent, and a point (both zero) centers without changing zoom. Invalid
    /// bounds are ignored; an empty viewport centers without changing zoom; padding is clamped
    /// to the non-negative finite range and the zoom is clamped to `MIN_ZOOM..=MAX_ZOOM`.
    pub fn fit_bounds(&mut self, bounds: Rect, padding: f32) -> bool {
        if !bounds.is_valid() {
            return false;
        }
        let center = bounds.center();
        if !center[0].is_finite() || !center[1].is_finite() {
            return false;
        }
        let padding = if padding.is_finite() && padding > 0.0 {
            padding
        } else {
            0.0
        };
        let mut new_zoom = self.zoom;
        if self.viewport_width > 0.0 && self.viewport_height > 0.0 {
            let avail_w = (self.viewport_width - 2.0 * padding).max(1.0);
            let avail_h = (self.viewport_height - 2.0 * padding).max(1.0);
            let fit_zoom = match (bounds.width > 0.0, bounds.height > 0.0) {
                (true, true) => Some((avail_w / bounds.width).min(avail_h / bounds.height)),
                (true, false) => Some(avail_w / bounds.width),
                (false, true) => Some(avail_h / bounds.height),
                (false, false) => None,
            };
            if let Some(zoom) = fit_zoom.and_then(clamp_zoom_ratio) {
                new_zoom = zoom;
            }
        }
        let changed =
            new_zoom != self.zoom || center[0] != self.center_x || center[1] != self.center_y;
        self.zoom = new_zoom;
        self.center_x = center[0];
        self.center_y = center[1];
        changed
    }

    /// Center on a world point, optionally setting zoom (clamped; non-finite zoom leaves the
    /// current zoom unchanged). Invalid points are ignored.
    pub fn focus_point(&mut self, point: [f32; 2], zoom: Option<f32>) -> bool {
        if !point[0].is_finite() || !point[1].is_finite() {
            return false;
        }
        let new_zoom = match zoom {
            Some(zoom) if zoom.is_finite() => sanitize_zoom(zoom),
            _ => self.zoom,
        };
        let changed =
            new_zoom != self.zoom || point[0] != self.center_x || point[1] != self.center_y;
        self.zoom = new_zoom;
        self.center_x = point[0];
        self.center_y = point[1];
        changed
    }

    /// Reset camera center to the world origin and zoom to 1.
    pub fn reset(&mut self) -> bool {
        let changed = self.center_x != DEFAULT_CENTER[0]
            || self.center_y != DEFAULT_CENTER[1]
            || self.zoom != DEFAULT_ZOOM;
        self.center_x = DEFAULT_CENTER[0];
        self.center_y = DEFAULT_CENTER[1];
        self.zoom = DEFAULT_ZOOM;
        changed
    }
}

/// Shared, interior-mutable camera handle used by the native view/input and (in Task 2) the
/// `@app/camera` capability. UI-thread only.
pub struct CameraHandle {
    camera: RefCell<Camera>,
    store: Option<ViewStore>,
    /// Deferred continuous-input changes not yet written to `store`.
    dirty: Cell<bool>,
    /// True between drag Down and drag Up; per-frame flushes wait for drag Up.
    drag_active: Cell<bool>,
}

impl CameraHandle {
    /// Wrap a camera with an optional persistence store. Wrapped in `Rc` for shared access.
    pub fn new(camera: Camera, store: Option<ViewStore>) -> Rc<Self> {
        Rc::new(Self {
            camera: RefCell::new(camera),
            store,
            dirty: Cell::new(false),
            drag_active: Cell::new(false),
        })
    }

    /// Load persisted view state (or defaults on missing/invalid state) and wrap it in a handle.
    pub fn from_store(
        store: Option<ViewStore>,
        viewport_width: f32,
        viewport_height: f32,
    ) -> Rc<Self> {
        let state = store.as_ref().map(ViewStore::load).unwrap_or_default();
        Self::new(
            Camera::from_view_state(&state, viewport_width, viewport_height),
            store,
        )
    }

    pub fn store_path(&self) -> Option<&Path> {
        self.store.as_ref().map(ViewStore::path)
    }

    pub fn snapshot(&self) -> CameraSnapshot {
        self.camera.borrow().snapshot()
    }

    pub fn view_state(&self) -> ViewState {
        self.camera.borrow().view_state()
    }

    pub fn center(&self) -> [f32; 2] {
        self.camera.borrow().center()
    }

    pub fn zoom(&self) -> f32 {
        self.camera.borrow().zoom()
    }

    pub fn viewport(&self) -> [f32; 2] {
        self.camera.borrow().viewport()
    }

    /// World point -> viewport-local screen point for the current camera.
    pub fn world_to_screen(&self, world: [f32; 2]) -> [f32; 2] {
        self.camera.borrow().snapshot().world_to_screen(world)
    }

    /// Viewport-local screen point -> world point for the current camera.
    pub fn screen_to_world(&self, screen: [f32; 2]) -> [f32; 2] {
        self.camera.borrow().snapshot().screen_to_world(screen)
    }

    /// Visible world rectangle expanded by `padding` screen points.
    pub fn visible_world_rect(&self, padding: f32) -> Rect {
        self.camera.borrow().snapshot().visible_world_rect(padding)
    }

    /// Update viewport size only. Viewport changes are never persisted.
    pub fn set_viewport(&self, width: f32, height: f32) -> bool {
        self.camera.borrow_mut().set_viewport(width, height)
    }

    /// Write the current view state to the store (no-op without a store). Returns I/O errors.
    /// Clears the pending-persistence flag on success.
    pub fn persist(&self) -> io::Result<()> {
        let Some(store) = &self.store else {
            self.dirty.set(false);
            return Ok(());
        };
        let state = self.camera.borrow().view_state();
        store.save(&state)?;
        self.dirty.set(false);
        Ok(())
    }

    /// Whether continuous-input camera changes are waiting to be written to the store.
    pub fn has_pending_persist(&self) -> bool {
        self.dirty.get()
    }

    /// Persist any deferred continuous-input camera changes now. Returns `true` when pending
    /// changes were written successfully, `false` when nothing was pending or the write failed
    /// (errors are logged; pending state stays dirty).
    pub fn flush(&self) -> bool {
        if !self.dirty.get() {
            return false;
        }
        if let Err(error) = self.persist() {
            self.log_save_error(&error);
        }
        !self.dirty.get()
    }

    /// Coalesced per-frame flush used by the native view: writes at most once per frame, and
    /// leaves an active drag pending until drag Up flushes the final state.
    pub fn flush_frame(&self) -> bool {
        if self.drag_active.get() {
            return false;
        }
        self.flush()
    }

    fn log_save_error(&self, error: &io::Error) {
        if let Some(store) = &self.store {
            eprintln!(
                "hippocompass-host: could not save view state at {}: {error}",
                store.path().display()
            );
        }
    }

    fn persist_now_logged(&self) {
        if let Err(error) = self.persist() {
            self.log_save_error(&error);
        }
    }

    fn apply_with(&self, change: impl FnOnce(&mut Camera) -> bool, immediate: bool) -> bool {
        let changed = {
            let mut camera = self.camera.borrow_mut();
            change(&mut camera)
        };
        if changed {
            if immediate {
                self.persist_now_logged();
            } else if self.store.is_some() {
                self.dirty.set(true);
            }
        }
        changed
    }

    /// Apply a discrete camera command and persist it immediately.
    fn apply(&self, change: impl FnOnce(&mut Camera) -> bool) -> bool {
        self.apply_with(change, true)
    }

    /// Apply a continuous input change and defer persistence until `flush`/`flush_frame`.
    fn apply_deferred(&self, change: impl FnOnce(&mut Camera) -> bool) -> bool {
        self.apply_with(change, false)
    }

    pub fn pan_by_screen_delta(&self, dx: f32, dy: f32) -> bool {
        self.apply(|camera| camera.pan_by_screen_delta(dx, dy))
    }

    pub fn zoom_at_screen(&self, anchor: [f32; 2], factor: f32) -> bool {
        self.apply(|camera| camera.zoom_at_screen(anchor, factor))
    }

    pub fn fit_bounds(&self, bounds: Rect, padding: f32) -> bool {
        self.apply(|camera| camera.fit_bounds(bounds, padding))
    }

    pub fn focus_point(&self, point: [f32; 2], zoom: Option<f32>) -> bool {
        self.apply(|camera| camera.focus_point(point, zoom))
    }

    pub fn reset(&self) -> bool {
        self.apply(Camera::reset)
    }

    /// Plain wheel pans by `(dx, dy)`; Ctrl/Cmd + wheel zooms at `cursor` using
    /// `input::wheel_zoom_factor(dy)`. Continuous-input changes are deferred until a
    /// coalesced frame flush or gesture-end flush.
    pub fn apply_wheel(&self, dx: f32, dy: f32, zoom_modifier: bool, cursor: [f32; 2]) -> bool {
        if zoom_modifier {
            let factor = crate::input::wheel_zoom_factor(dy);
            self.apply_deferred(|camera| camera.zoom_at_screen(cursor, factor))
        } else {
            self.apply_deferred(|camera| camera.pan_by_screen_delta(dx, dy))
        }
    }

    /// Magnify pinch delta at `cursor`: zooms by `1 + delta`. Persistence is deferred like
    /// wheel input until a coalesced flush or gesture end.
    pub fn apply_magnify(&self, delta: f32, cursor: [f32; 2]) -> bool {
        match crate::input::magnify_zoom_factor(delta) {
            Some(factor) => self.apply_deferred(|camera| camera.zoom_at_screen(cursor, factor)),
            None => false,
        }
    }

    /// Capture the camera center for the start of a drag and mark the drag active (per-frame
    /// flushes are deferred until `end_drag`).
    pub fn begin_drag(&self) -> [f32; 2] {
        self.drag_active.set(true);
        self.camera.borrow().center()
    }

    /// Pan to `start_center - (dx, dy) / zoom` while dragging. Persistence is deferred until
    /// drag Up or an explicit flush.
    pub fn drag_to(&self, start_center: [f32; 2], dx: f32, dy: f32) -> bool {
        self.apply_deferred(|camera| {
            let target = crate::input::drag_pan_center(start_center, dx, dy, camera.zoom);
            camera.set_center(target)
        })
    }

    /// Finish a drag: cancelled drags restore `start_center`; otherwise apply the final pan.
    /// Always ends the active drag and flushes the final view state if changes are pending.
    pub fn end_drag(&self, start_center: [f32; 2], dx: f32, dy: f32, cancelled: bool) -> bool {
        let changed = if cancelled {
            self.apply_deferred(|camera| camera.set_center(start_center))
        } else {
            self.drag_to(start_center, dx, dy)
        };
        self.drag_active.set(false);
        self.flush();
        changed
    }
}
