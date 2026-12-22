//! Hippocompass thin Rune host (Milestone 1).
//!
//! Native infrastructure: the runtime viewport surface geometry and canonical world<->viewport
//! transform (`viewport`), a host-owned camera service (`camera`), an empty-or-mounted host
//! `World` content record referenced by `EditorScene` (`world`), path resolution (`paths`),
//! native default wheel policy and zoom-factor math plus drag facades (`input`), adaptive
//! world-aligned grid geometry (`grid`), a generic JSON config store with live file watching
//! (`config`), narrow host capabilities (`capabilities`), an optional mounted PsychoScript
//! content unit with hot reload and the M1 lifecycle subset (`content`), an optional direct
//! input hook pipeline (`input_hooks`) with invisible hook VMs that run before the native wheel
//! default, and a Rune view (`view`) with a clipped viewport, screen-space background,
//! host-native grid, wheel/middle-drag/magnify input, and camera-transformed content above the
//! grid.
//!
//! Ownership boundaries: the viewport owns runtime surface geometry, the view and `World` own
//! layers and content, and the camera service contributes only a view transform and editor
//! commands. With no tool mounted (`Paths::tool == None`) `World` is empty and no content VM is
//! created. With no hooks root (`Paths::hooks == None`) no hook unit or hook VM exists and no
//! hook directory is scanned. With neither tool nor hooks the view emits only the
//! viewport/background/grid layers, and native wheel input drives the camera directly.

#![forbid(unsafe_code)]

pub mod camera;
pub mod capabilities;
pub mod config;
pub mod content;
pub mod grid;
pub mod input;
pub mod input_hooks;
pub mod paths;
pub mod view;
pub mod viewport;
pub mod world;

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use rune::{AppSpec, Cx, El, Tx, Waker};

use crate::camera::{CameraHandle, ViewStore};
use crate::config::{ConfigChange, ConfigStore, LogBuffer, new_log_buffer};
use crate::content::ContentUnit;
use crate::input_hooks::InputPipeline;
use crate::paths::Paths;
use crate::viewport::Viewport;
use crate::world::{EditorScene, World};

/// Application title used by the root `AppSpec`.
pub const APP_TITLE: &str = "Hippocompass";
/// Default window size in logical points.
pub const DEFAULT_SIZE: (f32, f32) = (960.0, 640.0);

/// Host state for the thin Rune host.
///
/// `config` is loaded before any script VM. When `paths.tool` is set, one content unit is
/// mounted into `world` (constructed, then `enter`, then `ready`). When `paths.hooks` is set,
/// immediate hook subdirectories mount invisible input hook units in `input` (never in
/// `world` or rendered layers). With neither tool nor hooks no script VM exists. The world
/// record stays independent from the logical `EditorScene` reference.
pub struct State {
    /// Host-local config, state, explicit tool, and optional hooks-root paths.
    pub paths: Paths,
    /// Shared runtime viewport surface geometry (owned by the viewport, not the camera).
    pub viewport: Rc<Viewport>,
    /// Shared native camera service (transform + editor commands).
    pub camera: Rc<CameraHandle>,
    /// Host-owned world runtime record and content (empty or holding one content unit).
    pub world: World,
    /// Logical editor scene referencing the world record by id.
    pub scene: EditorScene,
    /// Direct input hook pipeline (invisible hook VMs before the native default policy).
    pub input: InputPipeline,
    config: Rc<ConfigStore>,
    logs: LogBuffer,
    waker: Option<Waker>,
    last_camera: Cell<[f32; 3]>,
    dirty: Cell<bool>,
}

fn camera_pose(camera: &CameraHandle) -> [f32; 3] {
    let transform = camera.view_transform();
    let center = transform.center();
    [center[0], center[1], transform.zoom()]
}

impl State {
    /// Build state with explicit paths and the default viewport size.
    pub fn with_paths(paths: Paths) -> Self {
        Self::with_paths_and_viewport(paths, DEFAULT_SIZE.0, DEFAULT_SIZE.1)
    }

    /// Build state with explicit paths and initial viewport size. Loads persisted view state
    /// (missing or invalid files fall back to camera defaults), loads generic config
    /// tolerantly from `paths.config`, and, when `paths.tool` is set, mounts the content
    /// unit (construct -> `enter` -> `ready`). When `paths.hooks` is set, the explicit hooks
    /// root is scanned once and its valid input hook units are mounted in `input`.
    pub fn with_paths_and_viewport(
        paths: Paths,
        viewport_width: f32,
        viewport_height: f32,
    ) -> Self {
        let logs = new_log_buffer();
        let config = ConfigStore::load(paths.config.clone(), Rc::clone(&logs));
        let store = ViewStore::new(paths.state.clone());
        let viewport = Rc::new(Viewport::new(viewport_width, viewport_height));
        let camera = CameraHandle::from_store(Some(store), Rc::clone(&viewport));
        let mut world = World::empty();
        if let Some(tool) = paths.tool.clone() {
            let content = ContentUnit::load(
                tool,
                Rc::clone(&camera),
                Rc::clone(&config),
                Rc::clone(&logs),
            );
            world.mount_content(content);
        }
        let input = InputPipeline::new(
            paths.hooks.clone(),
            Rc::clone(&camera),
            Rc::clone(&config),
            Rc::clone(&logs),
        );
        let scene = EditorScene::new(world.id());
        let last_camera = Cell::new(camera_pose(&camera));
        Self {
            paths,
            viewport,
            camera,
            world,
            scene,
            input,
            config,
            logs,
            waker: None,
            last_camera,
            dirty: Cell::new(false),
        }
    }

    /// Build state with defaults under `root`.
    pub fn for_root(root: &Path) -> Self {
        Self::with_paths(Paths::for_root(root))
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

    /// Mounted content unit, if any.
    pub fn content(&self) -> Option<&ContentUnit> {
        self.world.content()
    }

    /// Attach the app waker to mounted content and hook scripts; units mounted later receive
    /// it too.
    pub fn attach_waker(&mut self, waker: Waker) {
        if let Some(content) = self.world.content() {
            content.set_waker(waker.clone());
        }
        self.input.set_waker(waker.clone());
        self.waker = Some(waker);
    }

    /// Mount a content unit from `dir`, replacing any existing content (which unmounts and
    /// invokes `exit`). Updates `paths.tool` and applies any attached waker.
    pub fn mount_content(&mut self, dir: impl Into<PathBuf>) -> bool {
        let dir = dir.into();
        let content = ContentUnit::load(
            dir.clone(),
            Rc::clone(&self.camera),
            Rc::clone(&self.config),
            Rc::clone(&self.logs),
        );
        if let Some(waker) = &self.waker {
            content.set_waker(waker.clone());
        }
        self.paths.tool = Some(dir);
        self.world.mount_content(content);
        self.last_camera.set(camera_pose(&self.camera));
        self.dirty.set(true);
        true
    }

    /// Explicitly unmount content (invoking optional `exit`); returns whether any was mounted.
    pub fn unmount_content(&mut self) -> bool {
        let had = self.world.unmount_content().is_some();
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

    /// Per-frame poll for mounted content, direct input hooks, and file watchers. `now` is
    /// the frame clock in seconds. Returns true when rendered state may have changed.
    pub fn poll(&mut self, now: f64, tx: &mut Tx) -> bool {
        let mut changed = self.dirty.replace(false);

        // 1. Mounted content due tasks/timers and external error-card reload reconciliation.
        if let Some(content) = self.world.content()
            && content.poll_script(now, tx)
        {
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

        // 4. Generic config scan: valid change updates the snapshot and fires the signal into
        // mounted content and hook scripts with a `config.changed` listener (no listener = no VM
        // entry).
        if let ConfigChange::Valid(value) = self.config.scan() {
            if let Some(content) = self.world.content() {
                content.fire_config_changed(&value);
            }
            self.input.fire_config_changed(&value);
            changed = true;
        }

        // 5. Host-owned script source watcher for mounted content (reload only when Sources
        // actually changed).
        if let Some(content) = self.world.content()
            && content.poll_sources()
        {
            changed = true;
        }

        // 6. Host-owned hooks root and unit source watcher (no scanning when `paths.hooks` is
        // `None`).
        if self.input.poll_sources() {
            changed = true;
        }

        // Light periodic wake so a real window notices file edits while idle. This schedules
        // frames, never a view commit; poll still returns false when nothing changed.
        tx.wake_after(crate::content::WATCH_INTERVAL);
        changed
    }
}

fn init() -> State {
    State::with_paths(Paths::from_env())
}

/// Root Rune view function: native layers plus optional camera-transformed content.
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
