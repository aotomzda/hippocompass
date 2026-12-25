//! Hippocompass thin Rune host (Milestone 1 + Milestone 2 increments 1/2A/2B scene/nodes,
//! host input/tool layer, and scripted node/controller/tool capabilities).
//!
//! Native infrastructure: the runtime viewport surface geometry and canonical world<->viewport
//! transform (`viewport`), a host-owned camera service (`camera`), an id-only host `World`
//! record referenced by the always-present `RootScene` (`world`, `scene`), path resolution
//! (`paths`), native default wheel policy and zoom-factor math plus drag facades (`input`),
//! adaptive world-aligned grid geometry (`grid`), a generic JSON config store with live file
//! watching (`config`), reserved click/drag bindings parsed from `input.bindings` (`bindings`),
//! bounds-based Element click selection and highlight bounds (`selection`), a host-owned
//! session-only world-space freehand drawing document (`drawing`), narrow host
//! capabilities (`capabilities`), an optional mounted
//! PsychoScript content unit with hot reload and the M1 lifecycle subset (`content`), an
//! optional direct input hook pipeline (`input_hooks`) with invisible hook VMs that run before
//! the native wheel default, a host-owned input/tool layer with editor session state and the
//! built-in native tools plus host placeholder menu (`tools`), and a Rune view (`view`) that
//! renders viewport children in `RootScene` tree order followed by the host ink overlay, the
//! selection outline, and the host menu when open, and routes input through the tool layer.
//!
//! Ownership boundaries: the viewport owns runtime surface geometry, the camera service
//! contributes only a view transform and editor commands, the `RootScene` always exists with
//! the default native tree (`Camera`, `Background`, `Grid` in root order) and owns the
//! generic host-driven node tree, the tool layer is a host-owned controller above the scene
//! (not a node) owning editor session state and the host menu, and mounted content is a
//! `Content` node in the tree. With no tool mounted (`Paths::tool == None`) there is no
//! content node/VM and the view emits only viewport/background/grid elements (plus the host
//! ink overlay when strokes exist, the selection outline when an Element is selected, and the
//! host menu while open). With no hooks root (`Paths::hooks == None`) no hook unit or hook VM
//! exists and no hook directory is scanned. With neither tool nor hooks no script VM exists at
//! all, and native wheel input drives the camera directly through the navigation tool.

#![forbid(unsafe_code)]

pub mod bindings;
pub mod camera;
pub mod capabilities;
pub mod config;
pub mod content;
pub mod content_runtime;
pub mod draw_diag;
pub mod drawing;
pub mod editor_api;
pub mod grid;
pub mod input;
pub mod input_hooks;
pub mod node_runtime;
pub mod paths;
pub mod scene;
pub mod selection;
pub mod tools;
pub mod view;
pub mod viewport;
pub mod world;

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use rune::{
    AppSpec, Cx, El, GesturePhase, MagnifyEvent, Phase, PointerButton, PointerKind, Tx, Waker,
    WheelEvent,
};

use crate::bindings::{ClickBindings, DragBindings, InputBindings, InputBindingsState};
use crate::camera::{CameraHandle, ViewState, ViewStore};
use crate::config::{ConfigChange, ConfigStore, LogBuffer, new_log_buffer};
use crate::content::ContentUnit;
use crate::draw_diag::DrawDiag;
use crate::drawing::{DrawingDocument, StrokeStyle};
use crate::grid::GridShapeCache;
use crate::input_hooks::InputPipeline;
use crate::paths::Paths;
use crate::scene::{CONTENT_NODE_KEY, ContentState, NodeId, NodeSpec, NodeState, SceneHandle};
use crate::tools::{
    CaptureKind, EditorSession, InputCapture, MIDDLE_PAN_TOOL, NativeTool, ToolDescriptor,
    ToolError, ToolId, ToolLayer,
};
use crate::viewport::Viewport;
use crate::world::World;

/// Application title used by the root `AppSpec`.
pub const APP_TITLE: &str = "Hippocompass";
/// Default window size in logical points.
pub const DEFAULT_SIZE: (f32, f32) = (960.0, 640.0);

/// Host state for the thin Rune host.
///
/// `config` is loaded before any script VM. The always-present `root_scene` starts with the
/// default native nodes (`RootScene` root with `Camera`, `Background`, `Grid` in order). The
/// host-owned `tools` controller layer (not a scene node) owns the built-in native tools,
/// editor session state, and the host placeholder menu. When `paths.tool` is set, one content
/// unit is mounted as a `Content` node under the root after the defaults; its node lifecycle
/// drives script `enter`/`ready`/`exit`. When `paths.hooks` is set, immediate hook
/// subdirectories mount invisible input hook units in `input` (never in the scene tree or
/// rendered layers). With neither tool nor hooks no script VM exists.
pub struct State {
    /// Host-local config, state, explicit tool, and optional hooks-root paths.
    pub paths: Paths,
    /// Shared runtime viewport surface geometry (owned by the viewport, not the camera).
    pub viewport: Rc<Viewport>,
    /// Shared native camera service (transform + editor commands).
    pub camera: Rc<CameraHandle>,
    /// Host-owned id-only world runtime record referenced by `root_scene`.
    pub world: World,
    /// Always-present host-owned RootScene/node tree (default native nodes plus optional
    /// content/controller nodes).
    pub root_scene: SceneHandle,
    /// Host-owned input/tool layer, editor session state, and host placeholder menu (not a
    /// scene node).
    pub tools: ToolLayer,
    /// Direct input hook pipeline (invisible hook VMs before the native default policy).
    pub input: InputPipeline,
    /// Session-only host-owned world-space freehand drawing document (independent of content
    /// reload/unmount; persists in memory until process/session exit).
    pub drawing: DrawingDocument,
    /// Opt-in host-only drawing performance monitor (disabled by default; observational only).
    pub(crate) draw_diag: DrawDiag,
    /// Cached grid `Shape` keyed by transform, viewport size, and resolved grid colors.
    pub(crate) grid_cache: GridShapeCache,
    /// Scene-revision-keyed cached render-node plan for repeated view builds.
    pub(crate) render_plan: RefCell<crate::view::RenderPlanCache>,
    /// Host-owned UI-thread ink render cache (world stroke centerlines + completed/active
    /// rendered layers keyed by revision and bit-exact transform); session memory only.
    pub(crate) ink_cache: crate::view::InkRenderCache,
    /// Mouse button that began the active host drawing gesture, if any. Kept as host gesture
    /// state (not `EditorSession.capture`) so the view can keep accepting that button's drag
    /// through release even when live binding changes drop it.
    draw_gesture_button: Option<PointerButton>,
    config: Rc<ConfigStore>,
    bindings: InputBindingsState,
    /// Cached environment dark-mode flag from the view for theme-derived stroke color capture.
    pub(crate) system_dark: Cell<bool>,
    logs: LogBuffer,
    waker: Option<Waker>,
    last_camera: Cell<[f32; 3]>,
    last_scene_revision: Cell<u64>,
    last_tool_revision: Cell<u64>,
    last_drawing_revision: Cell<u64>,
    last_watch_scan: Cell<f64>,
    host_now: Cell<f64>,
    dirty: Cell<bool>,
}

fn camera_pose(camera: &CameraHandle) -> [f32; 3] {
    let transform = camera.view_transform();
    let center = transform.center();
    [center[0], center[1], transform.zoom()]
}

/// Mount a content unit as the scene's Content node. The content node id is reserved before
/// `ContentUnit::load` so the VM/capabilities know their owner content node id immediately;
/// attaching the node runs the Content node enter/ready lifecycle (which invokes script
/// `enter` then `ready`).
#[allow(clippy::too_many_arguments)]
fn mount_content_unit(
    root_scene: &SceneHandle,
    camera: &Rc<CameraHandle>,
    config: &Rc<ConfigStore>,
    tools: &ToolLayer,
    logs: &LogBuffer,
    dir: PathBuf,
    now: f64,
) -> Rc<ContentUnit> {
    let node_id = root_scene.reserve_node_id();
    let unit = Rc::new(ContentUnit::load(
        dir,
        node_id,
        root_scene.downgrade_weak(),
        Rc::clone(camera),
        Rc::clone(config),
        tools.clone(),
        Rc::clone(logs),
        now,
    ));
    let spec = NodeSpec::new(NodeState::Content(ContentState {
        unit: Rc::clone(&unit),
    }))
    .with_key(CONTENT_NODE_KEY);
    if let Err(error) = root_scene.attach_with_id(root_scene.root_id(), node_id, spec) {
        logs.borrow_mut().push(format!(
            "hippocompass-host: could not attach content node: {error}"
        ));
    }
    editor_api::drain_controller_events(root_scene);
    unit.sync_node_runtime(root_scene);
    editor_api::drain_controller_events(root_scene);
    unit
}

impl State {
    /// Build state with explicit paths and the default viewport size.
    pub fn with_paths(paths: Paths) -> Self {
        Self::with_paths_and_viewport(paths, DEFAULT_SIZE.0, DEFAULT_SIZE.1)
    }

    /// Build state with explicit paths and initial viewport size. Creates the always-present
    /// RootScene with its default native nodes first, loads persisted view state (missing or
    /// invalid files fall back to camera defaults), loads generic config tolerantly from
    /// `paths.config`, and, when `paths.tool` is set, mounts the content unit as a Content node
    /// (construct -> node enter -> node ready). When `paths.hooks` is set, the explicit hooks
    /// root is scanned once and its valid input hook units are mounted in `input`.
    pub fn with_paths_and_viewport(
        paths: Paths,
        viewport_width: f32,
        viewport_height: f32,
    ) -> Self {
        Self::with_paths_and_viewport_and_draw_diag(
            paths,
            viewport_width,
            viewport_height,
            DrawDiag::from_env(),
        )
    }

    /// Build state with explicit paths, viewport size, and drawing monitor handle. Production
    /// state reads `HIPPOCOMPASS_DRAW_LOG` through [`DrawDiag::from_env`]; tests inject a
    /// disabled or in-memory monitor here without mutating process environment.
    pub fn with_paths_and_viewport_and_draw_diag(
        paths: Paths,
        viewport_width: f32,
        viewport_height: f32,
        draw_diag: DrawDiag,
    ) -> Self {
        let logs = new_log_buffer();
        let config = ConfigStore::load(paths.config.clone(), Rc::clone(&logs));
        let mut bindings = InputBindingsState::new();
        bindings.apply_config(&config.get(), &logs);
        let store = ViewStore::new(paths.state.clone());
        let viewport = Rc::new(Viewport::new(viewport_width, viewport_height));
        let camera = CameraHandle::from_store(Some(store), Rc::clone(&viewport));
        let world = World::empty();
        let root_scene = SceneHandle::new(world.id());
        let tools = ToolLayer::new(Rc::clone(&logs));
        if let Some(tool) = paths.tool.clone() {
            mount_content_unit(&root_scene, &camera, &config, &tools, &logs, tool, 0.0);
        }
        let input = InputPipeline::new(
            paths.hooks.clone(),
            Rc::clone(&camera),
            Rc::clone(&config),
            Rc::clone(&logs),
        );
        let last_camera = Cell::new(camera_pose(&camera));
        let last_scene_revision = Cell::new(root_scene.revision());
        let last_tool_revision = Cell::new(tools.revision());
        let drawing = DrawingDocument::new();
        let last_drawing_revision = Cell::new(drawing.revision());
        Self {
            paths,
            viewport,
            camera,
            world,
            root_scene,
            tools,
            input,
            drawing,
            draw_diag,
            grid_cache: GridShapeCache::default(),
            render_plan: RefCell::new(crate::view::RenderPlanCache::default()),
            ink_cache: crate::view::InkRenderCache::default(),
            draw_gesture_button: None,
            config,
            bindings,
            system_dark: Cell::new(false),
            logs,
            waker: None,
            last_camera,
            last_scene_revision,
            last_tool_revision,
            last_drawing_revision,
            last_watch_scan: Cell::new(0.0),
            host_now: Cell::new(0.0),
            dirty: Cell::new(false),
        }
    }

    /// Build state with defaults under `root`.
    pub fn for_root(root: &Path) -> Self {
        Self::with_paths(Paths::for_root(root))
    }

    /// Build state with explicit paths and drawing monitor handle at the default viewport size.
    pub fn with_paths_and_draw_diag(paths: Paths, draw_diag: DrawDiag) -> Self {
        Self::with_paths_and_viewport_and_draw_diag(
            paths,
            DEFAULT_SIZE.0,
            DEFAULT_SIZE.1,
            draw_diag,
        )
    }

    /// Host/script logs collected so far (oldest first): host warnings/errors, content
    /// lifecycle/error logs, input hook diagnostics, and script `console` output.
    pub fn logs(&self) -> Vec<String> {
        self.logs.borrow().clone()
    }

    /// Shared host log buffer handle.
    pub fn log_buffer(&self) -> LogBuffer {
        Rc::clone(&self.logs)
    }

    /// Current generic config JSON snapshot.
    pub fn config(&self) -> serde_json::Value {
        self.config.get()
    }

    /// Shared config store.
    pub fn config_store(&self) -> Rc<ConfigStore> {
        Rc::clone(&self.config)
    }

    /// Mounted content unit (the Content node's unit), if any.
    pub fn content(&self) -> Option<Rc<ContentUnit>> {
        self.root_scene.content_unit()
    }

    /// Attach the app waker to mounted content and hook scripts; units mounted later receive
    /// it too.
    pub fn attach_waker(&mut self, waker: Waker) {
        if let Some(content) = self.content() {
            content.set_waker(waker.clone());
        }
        self.input.set_waker(waker.clone());
        self.waker = Some(waker);
    }

    /// Mount a content unit from `dir`, replacing any existing content (which detaches/exits
    /// and cleans up owned controllers). The content node id is reserved before VM construction
    /// and replaced on remount. Updates `paths.tool` and applies any attached waker.
    pub fn mount_content(&mut self, dir: impl Into<PathBuf>) -> bool {
        let dir = dir.into();
        let old_unit = self.root_scene.content_unit();
        let old_content = self.root_scene.content_id();
        self.root_scene.detach_content();
        if let Some(unit) = old_unit {
            unit.unmount();
        }
        if let Some(old_content) = old_content {
            self.root_scene.remove_controllers_for_content(old_content);
            self.tools.remove_scripted_tools_owned_by(old_content);
            self.root_scene
                .purge_controller_events_for_content(old_content);
        }
        self.drain_controller_events();
        let content = mount_content_unit(
            &self.root_scene,
            &self.camera,
            &self.config,
            &self.tools,
            &self.logs,
            dir.clone(),
            self.host_now.get(),
        );
        if let Some(waker) = &self.waker {
            content.set_waker(waker.clone());
        }
        self.drain_controller_events();
        self.paths.tool = Some(dir);
        self.last_camera.set(camera_pose(&self.camera));
        self.dirty.set(true);
        true
    }

    /// Explicitly unmount content (detaches the Content node, cleans up owned controllers and
    /// scripted tools, and invokes optional `exit`); leaves the default RootScene intact.
    /// Returns whether any content node was mounted.
    pub fn unmount_content(&mut self) -> bool {
        let old_unit = self.root_scene.content_unit();
        let old_content = self.root_scene.content_id();
        let had = self.root_scene.detach_content().is_some();
        if let Some(unit) = old_unit {
            unit.unmount();
        }
        if let Some(old_content) = old_content {
            self.root_scene.remove_controllers_for_content(old_content);
            self.tools.remove_scripted_tools_owned_by(old_content);
            self.root_scene
                .purge_controller_events_for_content(old_content);
        }
        self.drain_controller_events();
        if had {
            self.paths.tool = None;
            self.dirty.set(true);
        }
        had
    }

    /// Explicit shutdown: unmount content (invoking `exit`) and flush pending camera state.
    pub fn shutdown(&mut self) {
        self.unmount_content();
        self.camera.flush();
    }

    /// Per-frame poll for tree-order node polling (content due tasks/timers and error-card
    /// reconciliation, controller poll events), direct input hooks, camera changes, scene and
    /// tool-layer revisions, and file watchers. `now` is the frame clock in seconds. Returns
    /// true when rendered state may have changed.
    pub fn poll(&mut self, now: f64, tx: &mut Tx) -> bool {
        self.host_now.set(now);
        let mut changed = self.dirty.replace(false);
        let watch_scan_due = self.watch_scan_due(now);

        // 1. Host-managed node runtime tick: resolve Element visibility/timeouts/effective
        // pause state, synchronize scripted node VMs, and poll awake node VMs with frozen
        // per-node clocks. Runs before tree-order poll so logic-paused Elements do not queue
        // per-frame poll events; auto re-quiesce finishes after the poll/event drain below so
        // background-woken logic (including non-scripted Elements) is visible to the poll.
        if let Some(content) = self.content()
            && content.tick_node_runtime(&self.root_scene, now, tx)
        {
            changed = true;
        }

        // 1b. Tree-order node poll: Content nodes advance due script tasks/timers and reconcile
        // error-card reloads; Controller nodes queue poll events; native nodes are no-ops. Idle
        // content scripts never enter their VM.
        if self.root_scene.poll(now, tx) {
            changed = true;
        }

        // 2. Input hook frame clock and due hook script tasks/timers (no VM entry when idle).
        if self.input.poll(now, tx) {
            changed = true;
        }

        // 3. Host camera changes (input or `@app/camera`) rerender the transform wrapper; the
        // content script surface memo stays hot when the script itself did not bump its version.
        let camera = camera_pose(&self.camera);
        if camera != self.last_camera.get() {
            self.last_camera.set(camera);
            changed = true;
        }

        // 4. Generic config scan on the watch cadence: valid change updates the snapshot and
        // fires the signal into mounted content and hook scripts with a `config.changed`
        // listener (no listener = no VM entry).
        if watch_scan_due && let ConfigChange::Valid(value) = self.config.scan() {
            self.bindings.apply_config(&value, &self.logs);
            if let Some(content) = self.content() {
                content.fire_config_changed(&value);
                content.fire_node_config_changed(&value);
            }
            self.input.fire_config_changed(&value);
            changed = true;
        }

        // 5. Reconcile framework reloads/error-card state every poll without touching disk;
        // scan the mounted content source directory for hot reloads only on the watch cadence.
        // A successful reload may detach owned controllers and rerun enter/ready; a failed
        // reload leaves the last-good VM and controllers alive.
        if let Some(content) = self.content() {
            if content.poll_reconcile() {
                changed = true;
            }
            if watch_scan_due && content.poll_source_scan() {
                changed = true;
            }
        }

        // 6. Host-owned hooks root and unit source watcher on the watch cadence (no scanning
        // when `paths.hooks` is `None`).
        if watch_scan_due && self.input.poll_sources() {
            changed = true;
        }

        // 6b. Deliver queued controller enter/ready/poll/exit events to the current content
        // VM's `@app/nodes` `events` signal after node poll/config/source watchers. Events
        // with no owner or a stale owner are dropped; no VM entry occurs without listeners.
        // Listener callback changes show up in the camera/scene/tool checks below. Signals
        // queued by listeners drain once at the central boundary below (single per-frame
        // drain budget).
        editor_api::drain_controller_events(&self.root_scene);

        // 6c. Finish the node runtime frame: non-scripted background-woken Elements have now
        // had their poll event queued/drained; re-quiesce wake origins after descendant
        // scripted VMs' pending work completes or the wake window elapses.
        if let Some(content) = self.content()
            && content.finish_node_runtime_tick(&self.root_scene, now)
        {
            changed = true;
        }

        // 6d. Central @app/signals delivery boundary: drain queued host-mediated deliveries
        // outside all VM call frames after tree/node poll, config/source/event handling, and
        // finish_node_runtime_tick; handler wakes/mutations are reflected below.
        if let Some(content) = self.content()
            && content.drain_signals()
        {
            changed = true;
        }
        let camera_after_events = camera_pose(&self.camera);
        if camera_after_events != self.last_camera.get() {
            self.last_camera.set(camera_after_events);
            changed = true;
        }

        // 7. Scene revision: tree/node state mutations (including controller cleanup during
        // content reload/unmount) invalidate the view.
        let revision = self.root_scene.revision();
        if revision != self.last_scene_revision.get() {
            self.last_scene_revision.set(revision);
            changed = true;
        }

        // 8. Tool-layer revision: host/session/menu mutations invalidate the view (input
        // handlers also request an immediate commit through Tx).
        let tool_revision = self.tools.revision();
        if tool_revision != self.last_tool_revision.get() {
            self.last_tool_revision.set(tool_revision);
            changed = true;
        }

        // 8b. Drawing document revision: stroke begin/extend/finish/cancel changes invalidate
        // the ink overlay even when camera/scene/tool revisions do not change.
        let drawing_revision = self.drawing.revision();
        if drawing_revision != self.last_drawing_revision.get() {
            self.last_drawing_revision.set(drawing_revision);
            self.draw_diag.note_poll_drawing_revision();
            changed = true;
        }

        // Light periodic wake so a real window notices file edits while idle. This schedules
        // frames, never a view commit; poll still returns false when nothing changed.
        tx.wake_after(crate::content::WATCH_INTERVAL);
        changed
    }

    /// Whether the host-frame-clock watch cadence allows disk config/source scans now.
    fn watch_scan_due(&self, now: f64) -> bool {
        if !now.is_finite() {
            return true;
        }
        let last = self.last_watch_scan.get();
        if now < last || now - last >= crate::content::WATCH_INTERVAL.as_secs_f64() {
            self.last_watch_scan.set(now);
            true
        } else {
            false
        }
    }
}

impl State {
    /// Current editor session snapshot (active tool, selected/focused node ids, capture).
    pub fn session(&self) -> EditorSession {
        self.tools.session()
    }

    /// Set (or clear) the session active-tool selection. Unknown tool ids are rejected.
    pub fn set_active_tool(&mut self, id: Option<ToolId>) -> Result<(), ToolError> {
        self.tools.set_active_tool(id)
    }

    /// Select a registered tool by name as the session's active tool.
    pub fn select_tool(&mut self, name: &str) -> Result<ToolDescriptor, ToolError> {
        self.tools.select_tool(name)
    }

    /// Enable a tool by id.
    pub fn activate_tool(&mut self, id: ToolId) -> Result<bool, ToolError> {
        self.tools.activate_tool(id)
    }

    /// Disable a tool by id.
    pub fn deactivate_tool(&mut self, id: ToolId) -> Result<bool, ToolError> {
        self.tools.deactivate_tool(id)
    }

    /// Select a node id (validated against the `RootScene`), or clear with `None`.
    pub fn select_node(&mut self, id: Option<NodeId>) -> Result<(), ToolError> {
        self.tools.select_node(&self.root_scene, id)
    }

    /// Last accepted click bindings from the reserved `input.bindings` config section
    /// (built-in defaults until an accepted config arrives).
    pub fn click_bindings(&self) -> ClickBindings {
        self.bindings.current().click()
    }

    /// Last accepted drag bindings from the reserved `input.bindings` config section
    /// (built-in defaults until an accepted config arrives).
    pub fn drag_bindings(&self) -> DragBindings {
        self.bindings.current().drag()
    }

    /// Last accepted click and drag bindings from the reserved `input.bindings` config section.
    pub fn input_bindings(&self) -> InputBindings {
        self.bindings.current()
    }

    /// Start an in-progress freehand stroke at a finite world point with the first-increment
    /// default style: the concrete theme-derived color for the currently cached environment
    /// dark-mode flag captured now, width 2.0 world units, opacity 1.0, constant variability,
    /// streamline 0.5. Non-finite points and a second begin while a stroke is active are ignored.
    pub fn draw_begin(&mut self, world_point: [f32; 2]) -> bool {
        let style = StrokeStyle::theme_default(self.system_dark.get());
        let started = self.drawing.begin(world_point, style);
        if started
            && self.draw_diag.is_enabled()
            && let Some(stroke) = self.drawing.active_stroke()
        {
            self.draw_diag.stroke_begin(stroke.id);
        }
        started
    }

    /// Append a finite raw world sample to the in-progress stroke (ignoring non-finite points
    /// and points identical to the current last sample).
    pub fn draw_extend(&mut self, world_point: [f32; 2]) -> bool {
        if !self.draw_diag.is_enabled() {
            return self.drawing.extend(world_point);
        }
        let had_active = self.drawing.active_stroke().is_some();
        let extended = self.drawing.extend(world_point);
        if had_active {
            if extended {
                self.draw_diag.sample_accepted();
            } else {
                self.draw_diag.sample_ignored();
            }
        }
        extended
    }

    /// Atomically commit the in-progress stroke as one completed record and return its id.
    pub fn draw_finish(&mut self) -> Option<u64> {
        let before = if self.draw_diag.is_enabled() {
            self.drawing
                .active_stroke()
                .map(|stroke| (stroke.id, stroke.points.len() as u64))
        } else {
            None
        };
        let finished = self.drawing.finish();
        if self.drawing.active_stroke().is_none() {
            self.draw_gesture_button = None;
        }
        if let (Some(id), Some((active_id, raw))) = (finished, before)
            && id == active_id
        {
            self.draw_diag.stroke_finish(id, raw);
        }
        finished
    }

    /// Discard the in-progress stroke without adding it.
    pub fn draw_cancel(&mut self) -> bool {
        let before = if self.draw_diag.is_enabled() {
            let transform = self.camera.view_transform();
            self.drawing.active_stroke().map(|stroke| {
                let geometry = crate::view::stroke_geometry_counts(stroke, &transform);
                (stroke.id, stroke.points.len() as u64, geometry)
            })
        } else {
            None
        };
        let cancelled = self.drawing.cancel();
        if self.drawing.active_stroke().is_none() {
            self.draw_gesture_button = None;
        }
        if cancelled && let Some((id, raw, geometry)) = before {
            self.draw_diag.stroke_cancel(id, raw, geometry);
        }
        cancelled
    }

    /// Mouse button that began the active host drawing gesture, or `None` when no stroke is in
    /// progress (direct `draw_begin` calls outside a drag gesture have no button). The view uses
    /// this to keep accepting an active secondary drag through release even if a live binding
    /// change drops `secondary.drag = draw`.
    pub fn active_draw_gesture_button(&self) -> Option<PointerButton> {
        if self.drawing.active_stroke().is_some() {
            self.draw_gesture_button
        } else {
            None
        }
    }

    /// Click-selection operation: hit-test `RootScene` Elements in paint/pre-order at the world
    /// point and select the last (topmost/deepest) visible, non-render-culled `Element` whose
    /// positive-area finite bounds (width and height > 0) contain it via the existing tool
    /// session API. Misses (background, grid, empty, missing/zero-extent bounds, non-Element
    /// nodes) leave selection unchanged; focus is untouched. Returns whether the selected node
    /// changed.
    pub fn select_at(&mut self, world_point: [f32; 2]) -> bool {
        self.settle_content_boundary();
        let Some(id) = selection::hit_test_element(&self.root_scene, world_point) else {
            return false;
        };
        let before = self.tools.session().selected_node;
        let _ = self.tools.select_node(&self.root_scene, Some(id));
        self.tools.session().selected_node != before
    }

    /// Mouse-button click dispatch from the viewport click handlers: only mouse-pointer clicks
    /// run the currently bound `select` operation (non-mouse pointer kinds and unbound buttons
    /// are ignored). `pointer` is viewport/window-local screen points. Returns whether
    /// selection changed.
    pub fn handle_click(
        &mut self,
        button: PointerButton,
        pointer_kind: PointerKind,
        pointer: [f32; 2],
    ) -> bool {
        if pointer_kind != PointerKind::Mouse
            || !self.bindings.current().selects_on_click(button)
            || !pointer[0].is_finite()
            || !pointer[1].is_finite()
        {
            return false;
        }
        let world = self.camera.viewport_to_world(pointer);
        self.select_at(world)
    }

    /// Focus a node id (validated against the `RootScene`), or clear with `None`.
    pub fn focus_node(&mut self, id: Option<NodeId>) -> Result<(), ToolError> {
        self.tools.focus_node(&self.root_scene, id)
    }

    /// Release any active input capture and return it. Releasing a native pan capture also
    /// ends the camera drag (cancelling back to the captured start center) so frame flushes
    /// are not left deferred; releasing a scripted tool-drag capture flushes pending camera
    /// state.
    pub fn release_capture(&mut self) -> Option<InputCapture> {
        let capture = self.tools.release_capture();
        if let Some(capture) = capture {
            match capture.kind {
                CaptureKind::Pan => {
                    let start = capture.start_center.unwrap_or_else(|| self.camera.center());
                    self.camera.end_drag(start, 0.0, 0.0, true);
                }
                CaptureKind::ToolDrag => {
                    self.camera.flush();
                }
            }
        }
        capture
    }

    /// Navigation tool wheel dispatch: active scripted tools first, then optional direct input
    /// hooks and the native default policy only when the navigation tool is active and no
    /// scripted tool/hook consumed the event. When navigation is inactive and scripted tools
    /// pass, hooks still run with no native fallback. Scripted handlers run under the camera
    /// continuous-input scope; persisted view state flushes on `GesturePhase::Ended` through the
    /// drag-aware frame flush path, so it stays deferred while a middle-button pan drag is
    /// active. Returns whether redraw is needed (camera/scene/tool change or scripted
    /// consumption).
    pub fn handle_wheel(&mut self, event: &WheelEvent) -> bool {
        self.settle_content_boundary();
        let before_camera = self.camera.view_state();
        let before_scene = self.root_scene.revision();
        let before_tools = self.tools.revision();

        let base_event = editor_api::wheel_tool_event(event);
        let handled = self.camera.with_continuous_input(|| {
            editor_api::dispatch_active_scripted_tools(&self.root_scene, &self.tools, &base_event)
                .is_some()
        });

        if !handled {
            if self.tools.native_active(NativeTool::Navigation) {
                self.input.dispatch_wheel(&self.camera, event);
            } else {
                self.input.dispatch_wheel_hooks_only(&self.camera, event);
            }
        }
        if event.phase == GesturePhase::Ended {
            self.camera.flush_frame();
        }
        self.drain_controller_events();
        handled || self.changed_since(before_camera, before_scene, before_tools)
    }

    /// Navigation tool magnify dispatch: active scripted tools first, then the native magnify
    /// zoom factor, coalesced persistence flushed on `GesturePhase::Ended`. Inactive
    /// navigation does nothing when no scripted tool consumes. Returns whether redraw is
    /// needed (camera/scene/tool change or scripted consumption).
    pub fn handle_magnify(&mut self, event: &MagnifyEvent) -> bool {
        self.settle_content_boundary();
        let before_camera = self.camera.view_state();
        let before_scene = self.root_scene.revision();
        let before_tools = self.tools.revision();

        let base_event = editor_api::magnify_tool_event(event);
        let handled = self.camera.with_continuous_input(|| {
            editor_api::dispatch_active_scripted_tools(&self.root_scene, &self.tools, &base_event)
                .is_some()
        });
        if !handled && self.tools.native_active(NativeTool::Navigation) {
            self.camera.apply_magnify(event.delta, [event.x, event.y]);
        }
        if event.phase == GesturePhase::Ended {
            self.camera.flush();
        }
        self.drain_controller_events();
        handled || self.changed_since(before_camera, before_scene, before_tools)
    }

    /// Tool-layer drag dispatch (default x/y 0; view uses `handle_drag_event` with pointer
    /// coordinates). See `handle_drag_event`.
    #[allow(clippy::too_many_arguments)]
    pub fn handle_drag(
        &mut self,
        button: PointerButton,
        touch: bool,
        pointer_kind: PointerKind,
        phase: Phase,
        dx: f32,
        dy: f32,
        cancelled: bool,
    ) -> bool {
        self.handle_drag_event(
            button,
            touch,
            pointer_kind,
            phase,
            0.0,
            0.0,
            dx,
            dy,
            cancelled,
        )
    }

    /// Tool-layer drag dispatch. An active host drawing gesture owns Move/Up/cancel through
    /// release regardless of newly active tools or bindings: Move appends the world sample,
    /// normal Up appends a distinct final point and commits the stroke (a stationary press with
    /// no distinct sample cancels the in-progress stroke so clicks stay click-only), and a
    /// cancelled Up discards it; drawing never sets `session.capture`. Otherwise existing
    /// capture kinds route first. On Down, active scripted tools handle first; the first
    /// consuming tool sets `session.capture = ToolDrag(tool_id)` and consumes the event. While
    /// capture is `ToolDrag`, Move/Up route only to the capturing tool (even if inactive) and
    /// are consumed until Up releases the capture and flushes pending camera state. If no
    /// scripted tool consumes Down, a mouse non-touch drag whose button is bound to `draw` in
    /// `input.bindings` starts a stroke at the Down world point and returns redraw true before
    /// the native middle-pan fallback (so `middle.drag = draw` preempts pan while default
    /// `middle.drag = none` keeps pan). Otherwise the native middle-pan tool starts only for
    /// mouse middle-button non-touch drags and stores the start camera center in
    /// `session.capture`; Move/Up route to the captured pan even if tool state changes, Up
    /// releases the capture, restores the start center when cancelled, and flushes persistence.
    /// Unbound buttons and touch/stylus/pen drags do not draw or pan. Returns whether redraw is
    /// needed.
    #[allow(clippy::too_many_arguments)]
    pub fn handle_drag_event(
        &mut self,
        button: PointerButton,
        touch: bool,
        pointer_kind: PointerKind,
        phase: Phase,
        x: f32,
        y: f32,
        dx: f32,
        dy: f32,
        cancelled: bool,
    ) -> bool {
        self.settle_content_boundary();

        // An active drawing gesture owns Move/Up/cancel through release regardless of newly
        // active tools or bindings; it never sets EditorSession.capture.
        if self.drawing.active_stroke().is_some() {
            match phase {
                Phase::Down => return false,
                Phase::Move => {
                    self.draw_diag.pointer_event();
                    if x.is_finite() && y.is_finite() {
                        let world = self.camera.viewport_to_world([x, y]);
                        self.draw_extend(world);
                    } else {
                        self.draw_diag.sample_ignored();
                    }
                    self.draw_diag.note_drag_input();
                    return true;
                }
                Phase::Up => {
                    self.draw_diag.pointer_event();
                    if cancelled {
                        self.draw_cancel();
                    } else {
                        if x.is_finite() && y.is_finite() {
                            let world = self.camera.viewport_to_world([x, y]);
                            self.draw_extend(world);
                        } else {
                            self.draw_diag.sample_ignored();
                        }
                        let has_segment = self
                            .drawing
                            .active_stroke()
                            .is_some_and(|stroke| stroke.points.len() >= 2);
                        if has_segment {
                            self.draw_finish();
                        } else {
                            self.draw_cancel();
                        }
                    }
                    self.draw_diag.note_drag_input();
                    return true;
                }
            }
        }

        let before_camera = self.camera.view_state();
        let before_scene = self.root_scene.revision();
        let before_tools = self.tools.revision();

        if let Some(capture) = self.tools.capture() {
            match capture.kind {
                CaptureKind::Pan => {
                    let start = capture.start_center.unwrap_or_else(|| self.camera.center());
                    return match phase {
                        Phase::Down => false,
                        Phase::Move => self.camera.drag_to(start, dx, dy),
                        Phase::Up => {
                            let changed = self.camera.end_drag(start, dx, dy, cancelled);
                            self.tools.release_capture();
                            changed
                        }
                    };
                }
                CaptureKind::ToolDrag => {
                    let base_event = editor_api::drag_tool_event(
                        button,
                        touch,
                        pointer_kind,
                        phase,
                        x,
                        y,
                        dx,
                        dy,
                        cancelled,
                    );
                    self.camera.with_continuous_input(|| {
                        if let Some(tool) = self.tools.scripted_tool(capture.tool) {
                            editor_api::dispatch_scripted_tool(
                                &self.root_scene,
                                &self.tools,
                                &tool,
                                &base_event,
                            );
                        }
                    });
                    if phase == Phase::Up {
                        self.tools.release_capture();
                        self.camera.flush();
                    }
                    self.drain_controller_events();
                    // Captured tool-drag events are consumed by the capture through Up.
                    return true;
                }
            }
        }

        if phase != Phase::Down {
            return false;
        }

        let base_event = editor_api::drag_tool_event(
            button,
            touch,
            pointer_kind,
            phase,
            x,
            y,
            dx,
            dy,
            cancelled,
        );
        let consumed_by = self.camera.with_continuous_input(|| {
            editor_api::dispatch_active_scripted_tools(&self.root_scene, &self.tools, &base_event)
        });
        if let Some(tool_id) = consumed_by {
            self.tools
                .set_capture(Some(InputCapture::tool_drag(tool_id)));
            self.drain_controller_events();
            return true;
        }

        // Changes made by passing scripted handlers (camera/scene/tool state), measured before
        // native pan capture bookkeeping bumps the tool revision.
        let mut changed = self.changed_since(before_camera, before_scene, before_tools);
        // Bound mouse-button drag drawing runs after scripted tools pass and before the native
        // middle-pan fallback, so `middle.drag = draw` opts into drawing instead of panning.
        if pointer_kind == PointerKind::Mouse
            && !touch
            && x.is_finite()
            && y.is_finite()
            && self.bindings.current().draws_on_drag(button)
        {
            let world = self.camera.viewport_to_world([x, y]);
            if self.draw_begin(world) {
                self.draw_diag.pointer_event();
                self.draw_diag.note_drag_input();
                self.draw_gesture_button = Some(button);
                // A passing scripted handler may have issued deferred camera commands on Down;
                // persist them when no drag capture will flush later.
                self.camera.flush();
                self.drain_controller_events();
                return true;
            }
        }
        if button == PointerButton::Middle
            && !touch
            && pointer_kind == PointerKind::Mouse
            && self.tools.native_active(NativeTool::MiddlePan)
        {
            let start = self.camera.begin_drag();
            self.tools
                .set_capture(Some(InputCapture::pan(MIDDLE_PAN_TOOL, start)));
            self.drain_controller_events();
            return changed;
        }
        if self.tools.capture().is_none() {
            // A passing scripted handler may have issued deferred camera commands on Down;
            // persist them when no drag capture will flush later.
            self.camera.flush();
        }
        self.drain_controller_events();
        changed |= self.changed_since(before_camera, before_scene, before_tools);
        changed
    }

    /// Hold-menu tool long-press dispatch: active scripted tools receive a `long_press` event
    /// first; if one consumes it the host menu is skipped. Otherwise a stationary primary
    /// mouse hold opens/repositions the host menu at the pointer world point (`pointer` is
    /// viewport-local screen points). Non-mouse pointer kinds and an inactive hold-menu tool
    /// (which also disables the viewport long-press gesture, so scripted long-press tools are
    /// not called) are ignored. Returns whether redraw is needed.
    pub fn handle_long_press(&mut self, pointer: [f32; 2], pointer_kind: PointerKind) -> bool {
        if pointer_kind != PointerKind::Mouse
            || !pointer[0].is_finite()
            || !pointer[1].is_finite()
            || !self.tools.native_active(NativeTool::HoldMenu)
        {
            return false;
        }
        self.settle_content_boundary();
        let before_camera = self.camera.view_state();
        let before_scene = self.root_scene.revision();
        let before_tools = self.tools.revision();

        let world = self.camera.viewport_to_world(pointer);
        let base_event = editor_api::long_press_tool_event(pointer, world, pointer_kind);
        let handled =
            editor_api::dispatch_active_scripted_tools(&self.root_scene, &self.tools, &base_event)
                .is_some();
        self.drain_controller_events();
        if handled {
            return true;
        }
        let anchor_world = self.camera.viewport_to_world(pointer);
        let menu_changed = self.tools.open_menu(&self.camera, anchor_world);
        self.drain_controller_events();
        menu_changed || self.changed_since(before_camera, before_scene, before_tools)
    }

    /// Passive `on_any_press` observer dispatch: when the host menu is open and a primary
    /// mouse press lands outside the menu screen rect, close the menu (redraw). Inside the
    /// menu (including padding) leaves the press for menu controls. Never consumes the press.
    /// Returns whether the menu changed.
    pub fn handle_any_press(
        &mut self,
        button: PointerButton,
        pointer_kind: PointerKind,
        pointer: [f32; 2],
    ) -> bool {
        if button != PointerButton::Primary || pointer_kind != PointerKind::Mouse {
            return false;
        }
        let Some(rect) = self.tools.menu_screen_rect(&self.camera) else {
            return false;
        };
        let inside = pointer[0].is_finite()
            && pointer[1].is_finite()
            && pointer[0] >= rect.x
            && pointer[0] <= rect.x + rect.width
            && pointer[1] >= rect.y
            && pointer[1] <= rect.y + rect.height;
        if inside {
            return false;
        }
        self.tools.close_menu()
    }

    /// Handle a click on host menu item `index` (0 or 1): logs the generic host action and
    /// closes the menu. Returns whether the menu changed.
    pub fn handle_menu_item(&mut self, index: usize) -> bool {
        self.tools.handle_menu_item(index)
    }

    fn drain_controller_events(&self) -> bool {
        let events = editor_api::drain_controller_events(&self.root_scene);
        // Node-event listeners may emit @app/signals; drain them at the same host boundary.
        let signals = self
            .content()
            .is_some_and(|content| content.drain_signals());
        events || signals
    }

    fn settle_content_boundary(&self) {
        if let Some(content) = self.content() {
            content.settle_candidate_at_boundary();
        }
    }

    fn changed_since(
        &self,
        before_camera: ViewState,
        before_scene: u64,
        before_tools: u64,
    ) -> bool {
        self.camera.view_state() != before_camera
            || self.root_scene.revision() != before_scene
            || self.tools.revision() != before_tools
    }
}

fn init() -> State {
    State::with_paths(Paths::from_env())
}

/// Root Rune view function: tree-order scene rendering plus optional camera-transformed content.
pub fn view(state: &State, cx: &mut Cx<State>) -> El {
    view::view(state, cx)
}

/// Attach the app waker to mounted content/hook scripts (and remember it for units mounted
/// later).
pub fn setup(state: &mut State, waker: Waker) {
    state.attach_waker(waker);
}

/// Per-frame poll entry point for `AppSpec`.
pub fn poll(state: &mut State, now: f64, tx: &mut Tx) -> bool {
    state.poll(now, tx)
}

/// Build the root application spec: title `Hippocompass`, 960x640 default size, setup/poll
/// wired for optional mounted content, optional direct input hooks, and generic file watchers.
pub fn spec() -> AppSpec<State> {
    let mut spec = AppSpec::new(APP_TITLE, DEFAULT_SIZE, init, view);
    spec.setup = Some(setup);
    spec.poll = Some(poll);
    spec
}

/// Run the native host window (or Rune's headless tooling when invoked with its flags).
pub fn run() {
    rune::run(spec());
}
