//! Native, host-owned camera service/controller for the infinite 2D canvas.
//!
//! `Camera` is low-level pose only: world center and zoom. Editor policy commands (pan, zoom
//! at cursor, fit, focus, reset), persistence/drag state, and the shared viewport reference live
//! on `CameraHandle`, the camera service/controller. The camera owns no content, layers, or
//! viewport size; the viewport owns runtime surface geometry (`viewport.rs`) and the camera
//! contributes a canonical `ViewTransform` over it.
//!
//! Coordinates are the WorldSpace convention: y-down, one world unit equals one logical point at
//! zoom 1, fixed origin. Viewport coordinates are viewport-local logical points: `(0, 0)` is the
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

pub use crate::viewport::Rect;
use crate::viewport::{ViewTransform, Viewport};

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

/// Low-level camera pose: world center and zoom. Always finite with zoom within the clamp.
///
/// Editor policy commands, viewport access, and persistence live on `CameraHandle`; this type
/// stores no viewport size and knows nothing about content, layers, or scripts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    center_x: f32,
    center_y: f32,
    zoom: f32,
}

impl Default for Camera {
    fn default() -> Self {
        Self::new()
    }
}

impl Camera {
    /// Default pose at the world origin with zoom 1.
    pub const fn new() -> Self {
        Self {
            center_x: DEFAULT_CENTER[0],
            center_y: DEFAULT_CENTER[1],
            zoom: DEFAULT_ZOOM,
        }
    }

    /// Build a camera pose from persisted view state, sanitizing invalid values to defaults.
    pub fn from_view_state(state: &ViewState) -> Self {
        Self {
            center_x: finite_or(state.center_x, DEFAULT_CENTER[0]),
            center_y: finite_or(state.center_y, DEFAULT_CENTER[1]),
            zoom: sanitize_zoom(state.zoom),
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
}

/// Shared, interior-mutable camera service/controller used by the native view/input and the
/// `@app/camera` capability. UI-thread only.
///
/// The service owns the low-level camera pose, shares the runtime `Viewport` by reference
/// (never owning content/layers), applies editor policy commands, and handles persistence.
pub struct CameraHandle {
    camera: RefCell<Camera>,
    viewport: Rc<Viewport>,
    store: Option<ViewStore>,
    /// Deferred continuous-input changes not yet written to `store`.
    dirty: Cell<bool>,
    /// True between middle-button pan drag Down and drag Up; per-frame flushes wait for drag Up.
    drag_active: Cell<bool>,
    /// Previous cumulative pointer delta recorded by the active middle-button pan drag, so each
    /// drag event applies only the incremental delta since the previous event and composes with
    /// wheel or scripted camera changes made during the capture.
    drag_prev_delta: Cell<[f32; 2]>,
    /// Nesting depth of `with_continuous_input` scopes; while > 0 even normally-immediate
    /// commands defer persistence into `dirty`.
    continuous_depth: Cell<u32>,
    /// Depth of candidate-VM transaction scopes. While > 0 camera commands defer persistence
    /// and flushes/persists are suppressed so a failing script boot cannot write candidate
    /// view state; rollback restores the captured baseline in memory.
    candidate_depth: Cell<u32>,
}

impl CameraHandle {
    /// Wrap a camera pose with an optional persistence store and shared runtime viewport.
    pub fn new(camera: Camera, store: Option<ViewStore>, viewport: Rc<Viewport>) -> Rc<Self> {
        Rc::new(Self {
            camera: RefCell::new(camera),
            viewport,
            store,
            dirty: Cell::new(false),
            drag_active: Cell::new(false),
            drag_prev_delta: Cell::new([0.0, 0.0]),
            continuous_depth: Cell::new(0),
            candidate_depth: Cell::new(0),
        })
    }

    /// Load persisted view state (or defaults on missing/invalid state) and wrap it in a handle.
    /// Viewport geometry comes from the shared runtime `Viewport`, never from persisted state.
    pub fn from_store(store: Option<ViewStore>, viewport: Rc<Viewport>) -> Rc<Self> {
        let state = store.as_ref().map(ViewStore::load).unwrap_or_default();
        Self::new(Camera::from_view_state(&state), store, viewport)
    }

    pub fn store_path(&self) -> Option<&Path> {
        self.store.as_ref().map(ViewStore::path)
    }

    fn transform_for(&self, camera: &Camera) -> ViewTransform {
        ViewTransform::new(self.viewport.size(), camera.center(), camera.zoom())
    }

    /// Canonical immutable transform over the shared viewport and current camera pose.
    pub fn view_transform(&self) -> ViewTransform {
        let camera = self.camera.borrow();
        self.transform_for(&camera)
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

    /// Runtime viewport size in logical points.
    pub fn viewport_size(&self) -> [f32; 2] {
        self.viewport.size()
    }

    /// World point -> viewport-local point through the canonical view transform.
    pub fn world_to_viewport(&self, world: [f32; 2]) -> [f32; 2] {
        self.view_transform().world_to_viewport(world)
    }

    /// Viewport-local point -> world point through the canonical view transform.
    pub fn viewport_to_world(&self, viewport: [f32; 2]) -> [f32; 2] {
        self.view_transform().viewport_to_world(viewport)
    }

    /// Visible world rectangle expanded by `padding` viewport points.
    pub fn visible_world_rect(&self, padding: f32) -> Rect {
        self.view_transform().visible_world_rect(padding)
    }

    /// Write the current view state to the store (no-op without a store). Returns I/O errors.
    /// Clears the pending-persistence flag on success.
    pub fn persist(&self) -> io::Result<()> {
        if self.candidate_depth.get() > 0 {
            return Ok(());
        }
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
        if self.candidate_depth.get() > 0 {
            return false;
        }
        if !self.dirty.get() {
            return false;
        }
        if let Err(error) = self.persist() {
            self.log_save_error(&error);
        }
        !self.dirty.get()
    }

    /// Coalesced per-frame flush used by the native view: writes at most once per frame, and
    /// leaves an active middle-button pan drag pending until drag Up flushes the final state.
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
            if immediate && self.continuous_depth.get() == 0 && self.candidate_depth.get() == 0 {
                self.persist_now_logged();
            } else if self.store.is_some() {
                self.dirty.set(true);
            }
        }
        changed
    }

    /// Capture the in-memory view state and pending-persist flag for a candidate-VM
    /// transaction.
    pub(crate) fn candidate_baseline(&self) -> (ViewState, bool) {
        (self.view_state(), self.has_pending_persist())
    }

    /// Begin a candidate-VM transaction scope: commands defer into `dirty` and file
    /// flush/persist is suppressed until the scope is committed or rolled back.
    pub(crate) fn begin_candidate_scope(&self) {
        self.candidate_depth
            .set(self.candidate_depth.get().saturating_add(1));
    }

    /// Finish a candidate-VM transaction scope. Commit leaves the candidate pose in memory and
    /// flushes pending state once the last candidate scope ends. Rollback restores the captured
    /// view state and pending flag without writing the candidate state to the view store.
    pub(crate) fn finish_candidate_scope(&self, baseline: (ViewState, bool), commit: bool) {
        self.candidate_depth
            .set(self.candidate_depth.get().saturating_sub(1));
        if commit {
            if self.candidate_depth.get() == 0 {
                self.flush();
            }
        } else {
            {
                let mut camera = self.camera.borrow_mut();
                camera.center_x = baseline.0.center_x;
                camera.center_y = baseline.0.center_y;
                camera.zoom = baseline.0.zoom;
            }
            self.dirty.set(baseline.1);
        }
    }

    /// Run `f` in a continuous-input scope: while active, even normally-immediate camera
    /// commands (`@app/camera` calls made by a script during input dispatch) defer persistence
    /// into the coalesced pending flag instead of writing immediately. Nesting is supported.
    pub(crate) fn with_continuous_input<R>(&self, f: impl FnOnce() -> R) -> R {
        struct Guard<'a>(&'a Cell<u32>);
        impl Drop for Guard<'_> {
            fn drop(&mut self) {
                self.0.set(self.0.get().saturating_sub(1));
            }
        }
        let _guard = Guard(&self.continuous_depth);
        self.continuous_depth
            .set(self.continuous_depth.get().saturating_add(1));
        f()
    }

    /// Apply a discrete camera command and persist it immediately.
    fn apply(&self, change: impl FnOnce(&mut Camera) -> bool) -> bool {
        self.apply_with(change, true)
    }

    /// Apply a continuous input change and defer persistence until `flush`/`flush_frame`.
    fn apply_deferred(&self, change: impl FnOnce(&mut Camera) -> bool) -> bool {
        self.apply_with(change, false)
    }

    fn set_camera_center(camera: &mut Camera, center: [f32; 2]) -> bool {
        if !center[0].is_finite() || !center[1].is_finite() {
            return false;
        }
        if center[0] == camera.center_x && center[1] == camera.center_y {
            return false;
        }
        camera.center_x = center[0];
        camera.center_y = center[1];
        true
    }

    fn pan_camera(&self, camera: &mut Camera, dx: f32, dy: f32) -> bool {
        if !dx.is_finite() || !dy.is_finite() {
            return false;
        }
        let transform = self.transform_for(camera);
        let delta = transform.viewport_delta_to_world_delta([dx, dy]);
        let center = camera.center();
        Self::set_camera_center(camera, [center[0] - delta[0], center[1] - delta[1]])
    }

    fn zoom_camera(&self, camera: &mut Camera, anchor: [f32; 2], factor: f32) -> bool {
        if !factor.is_finite() || factor <= 0.0 {
            return false;
        }
        let raw = camera.zoom * factor;
        let Some(new_zoom) = clamp_zoom_ratio(raw) else {
            return false;
        };
        if new_zoom == camera.zoom {
            return false;
        }
        let transform = self.transform_for(camera);
        let viewport = transform.viewport_size();
        let anchor = if anchor[0].is_finite() && anchor[1].is_finite() {
            anchor
        } else {
            [viewport[0] * 0.5, viewport[1] * 0.5]
        };
        let world_anchor = transform.viewport_to_world(anchor);
        let probe = ViewTransform::new(viewport, DEFAULT_CENTER, new_zoom);
        let anchored_offset = probe.viewport_to_world(anchor);
        let next_center = [
            world_anchor[0] - anchored_offset[0],
            world_anchor[1] - anchored_offset[1],
        ];
        if !next_center[0].is_finite() || !next_center[1].is_finite() {
            return false;
        }
        camera.zoom = new_zoom;
        camera.center_x = next_center[0];
        camera.center_y = next_center[1];
        true
    }

    fn fit_camera(&self, camera: &mut Camera, bounds: Rect, padding: f32) -> bool {
        if !bounds.is_valid() {
            return false;
        }
        let center = bounds.center();
        if !center[0].is_finite() || !center[1].is_finite() {
            return false;
        }
        let viewport = self.transform_for(camera).viewport_size();
        let padding = if padding.is_finite() && padding > 0.0 {
            padding
        } else {
            0.0
        };
        let mut new_zoom = camera.zoom;
        if viewport[0] > 0.0 && viewport[1] > 0.0 {
            let avail_w = (viewport[0] - 2.0 * padding).max(1.0);
            let avail_h = (viewport[1] - 2.0 * padding).max(1.0);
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
            new_zoom != camera.zoom || center[0] != camera.center_x || center[1] != camera.center_y;
        if changed {
            camera.zoom = new_zoom;
            camera.center_x = center[0];
            camera.center_y = center[1];
        }
        changed
    }

    fn focus_camera(&self, camera: &mut Camera, point: [f32; 2], zoom: Option<f32>) -> bool {
        if !point[0].is_finite() || !point[1].is_finite() {
            return false;
        }
        let new_zoom = match zoom {
            Some(zoom) if zoom.is_finite() => sanitize_zoom(zoom),
            _ => camera.zoom,
        };
        let changed =
            new_zoom != camera.zoom || point[0] != camera.center_x || point[1] != camera.center_y;
        if changed {
            camera.zoom = new_zoom;
            camera.center_x = point[0];
            camera.center_y = point[1];
        }
        changed
    }

    fn reset_camera(camera: &mut Camera) -> bool {
        let changed = camera.center_x != DEFAULT_CENTER[0]
            || camera.center_y != DEFAULT_CENTER[1]
            || camera.zoom != DEFAULT_ZOOM;
        if changed {
            camera.center_x = DEFAULT_CENTER[0];
            camera.center_y = DEFAULT_CENTER[1];
            camera.zoom = DEFAULT_ZOOM;
        }
        changed
    }

    /// Pan content by a screen-space delta: center moves opposite the viewport delta divided
    /// by zoom. Non-finite deltas are ignored. Discrete command: persists immediately.
    pub fn pan_by_screen_delta(&self, dx: f32, dy: f32) -> bool {
        self.apply(|camera| self.pan_camera(camera, dx, dy))
    }

    /// Multiply zoom by `factor` while keeping the world point under `anchor` (viewport-local
    /// screen points) fixed. Invalid factors are ignored; a non-finite anchor falls back to the
    /// viewport center. Zoom is clamped to `MIN_ZOOM..=MAX_ZOOM`. Discrete command.
    pub fn zoom_at_screen(&self, anchor: [f32; 2], factor: f32) -> bool {
        self.apply(|camera| self.zoom_camera(camera, anchor, factor))
    }

    /// Fit `bounds` inside the viewport with `padding` screen points on every side, centered on
    /// the bounds' center. Degenerate bounds are handled safely: zero width or height fits only
    /// along the positive extent, and a point (both zero) centers without changing zoom. Invalid
    /// bounds are ignored; an empty viewport centers without changing zoom; padding is clamped
    /// to the non-negative finite range and the zoom is clamped to `MIN_ZOOM..=MAX_ZOOM`.
    pub fn fit_bounds(&self, bounds: Rect, padding: f32) -> bool {
        self.apply(|camera| self.fit_camera(camera, bounds, padding))
    }

    /// Center on a world point, optionally setting zoom (clamped; non-finite zoom leaves the
    /// current zoom unchanged). Invalid points are ignored. Discrete command.
    pub fn focus_point(&self, point: [f32; 2], zoom: Option<f32>) -> bool {
        self.apply(|camera| self.focus_camera(camera, point, zoom))
    }

    /// Reset camera center to the world origin and zoom to 1. Discrete command.
    pub fn reset(&self) -> bool {
        self.apply(Self::reset_camera)
    }

    /// Magnify pinch delta at `cursor`: zooms by `1 + delta`. Persistence is deferred
    /// continuous input until a coalesced flush or gesture end.
    pub fn apply_magnify(&self, delta: f32, cursor: [f32; 2]) -> bool {
        match crate::input::magnify_zoom_factor(delta) {
            Some(factor) => self.apply_deferred(|camera| self.zoom_camera(camera, cursor, factor)),
            None => false,
        }
    }

    /// Capture the camera center for the start of a middle-button pan drag, reset the stored
    /// cumulative drag delta, and mark the drag active (per-frame flushes are deferred until
    /// `end_drag`).
    pub fn begin_drag(&self) -> [f32; 2] {
        self.drag_active.set(true);
        self.drag_prev_delta.set([0.0, 0.0]);
        self.camera.borrow().center()
    }

    fn drag_camera(&self, camera: &mut Camera, dx: f32, dy: f32) -> bool {
        if !dx.is_finite() || !dy.is_finite() {
            return false;
        }
        let previous = self.drag_prev_delta.get();
        let step = [dx - previous[0], dy - previous[1]];
        if !step[0].is_finite() || !step[1].is_finite() {
            return false;
        }
        let transform = self.transform_for(camera);
        let delta = transform.viewport_delta_to_world_delta(step);
        let center = camera.center();
        let target = [center[0] - delta[0], center[1] - delta[1]];
        if !target[0].is_finite() || !target[1].is_finite() {
            return false;
        }
        self.drag_prev_delta.set([dx, dy]);
        Self::set_camera_center(camera, target)
    }

    /// Pan by the new cumulative pointer delta since the previous drag event through the current
    /// zoom and current camera center. Wheel zoom/pan or other camera changes during the capture
    /// are preserved, and invalid/non-finite deltas are ignored without changing the stored
    /// previous delta. `start_center` is the captured Down center used for cancel restore.
    /// Persistence is deferred until drag Up or an explicit flush.
    pub fn drag_to(&self, start_center: [f32; 2], dx: f32, dy: f32) -> bool {
        let _ = start_center;
        self.apply_deferred(|camera| self.drag_camera(camera, dx, dy))
    }

    /// Finish a middle-button pan drag: cancelled drags restore `start_center`; otherwise apply
    /// the final incremental pan. Always ends the active drag, resets the stored cumulative drag
    /// delta, and flushes the final view state if changes are pending.
    pub fn end_drag(&self, start_center: [f32; 2], dx: f32, dy: f32, cancelled: bool) -> bool {
        let changed = if cancelled {
            self.apply_deferred(|camera| Self::set_camera_center(camera, start_center))
        } else {
            self.drag_to(start_center, dx, dy)
        };
        self.drag_active.set(false);
        self.drag_prev_delta.set([0.0, 0.0]);
        self.flush();
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn continuous_input_scope_defers_immediate_commands_until_flush() {
        let dir =
            std::env::temp_dir().join(format!("hippocompass-camera-scope-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let state_path = dir.join("workspace-view.json");
        let store = ViewStore::new(state_path.clone());
        let viewport = Rc::new(Viewport::new(800.0, 600.0));
        let handle = CameraHandle::from_store(Some(store.clone()), Rc::clone(&viewport));
        assert!(handle.focus_point([10.0, 20.0], Some(2.0)));
        let baseline = fs::read_to_string(&state_path).unwrap();

        // Inside nested continuous-input scopes, normally-immediate commands defer to dirty.
        let zoom_before = handle.zoom();
        handle.with_continuous_input(|| {
            assert!(handle.zoom_at_screen([400.0, 300.0], 1.5));
            assert!(handle.with_continuous_input(|| handle.pan_by_screen_delta(20.0, 0.0)));
            assert!(handle.has_pending_persist());
            assert_eq!(fs::read_to_string(&state_path).unwrap(), baseline);
        });
        assert_close_camera(handle.zoom(), zoom_before * 1.5, "deferred zoom in memory");
        assert!(handle.has_pending_persist());
        assert_eq!(fs::read_to_string(&state_path).unwrap(), baseline);

        // Flush persists the coalesced state once; a later discrete command persists directly.
        assert!(handle.flush());
        assert!(!handle.has_pending_persist());
        let flushed = store.load();
        assert_eq!(flushed.zoom, handle.zoom());
        let after_flush = fs::read_to_string(&state_path).unwrap();
        assert_ne!(after_flush, baseline);
        assert!(handle.focus_point([0.0, 0.0], Some(1.0)));
        assert!(!handle.has_pending_persist());
        assert_ne!(fs::read_to_string(&state_path).unwrap(), after_flush);
        assert_eq!(store.load(), ViewState::default());
        let _ = fs::remove_dir_all(&dir);
    }

    #[track_caller]
    fn assert_close_camera(actual: f32, expected: f32, label: &str) {
        assert!(
            (actual - expected).abs() <= 1e-4,
            "{label}: expected {expected}, got {actual}"
        );
    }
}
