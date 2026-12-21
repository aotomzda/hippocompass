//! Hippocompass thin Rune host (Milestone 1, Task 1).
//!
//! Native infrastructure only: a host-owned camera service (`camera`), an empty host `World`
//! record referenced by `EditorScene` (`world`), path resolution (`paths`), pure input math
//! (`input`), adaptive world-aligned grid geometry (`grid`), and a Rune view (`view`) with a
//! clipped viewport, screen-space background, and host-native grid.
//!
//! No PsychoScript script/tool is mounted yet. Task 2 extends `State` and `World` with content
//! units, hot reload, and config while keeping this host shell generic.

#![forbid(unsafe_code)]

pub mod camera;
pub mod grid;
pub mod input;
pub mod paths;
pub mod view;
pub mod world;

use std::path::Path;
use std::rc::Rc;

use rune::{AppSpec, Cx, El};

use crate::camera::{CameraHandle, ViewStore};
use crate::paths::Paths;
use crate::world::{EditorScene, World};

/// Application title used by the root `AppSpec`.
pub const APP_TITLE: &str = "Hippocompass";
/// Default window size in logical points.
pub const DEFAULT_SIZE: (f32, f32) = (960.0, 640.0);

/// Host state for the thin Rune host.
///
/// Task 2 adds an optional content unit (and any script/hot-reload handles) to this record and
/// to `World`; M1 keeps only world/camera/path records.
pub struct State {
    /// Host-local config, state, and explicit tool paths.
    pub paths: Paths,
    /// Shared native camera handle (host input now, `@app/camera` capability in Task 2).
    pub camera: Rc<CameraHandle>,
    /// Host-owned world runtime record (empty in M1).
    pub world: World,
    /// Logical editor scene referencing the world record by id.
    pub scene: EditorScene,
}

impl State {
    /// Build state with explicit paths and the default viewport size.
    pub fn with_paths(paths: Paths) -> Self {
        Self::with_paths_and_viewport(paths, DEFAULT_SIZE.0, DEFAULT_SIZE.1)
    }

    /// Build state with explicit paths and initial viewport size, loading persisted view state
    /// (missing or invalid files fall back to camera defaults).
    pub fn with_paths_and_viewport(
        paths: Paths,
        viewport_width: f32,
        viewport_height: f32,
    ) -> Self {
        let world = World::empty();
        let scene = EditorScene::new(world.id());
        let store = ViewStore::new(paths.state.clone());
        let camera = CameraHandle::from_store(Some(store), viewport_width, viewport_height);
        Self {
            paths,
            camera,
            world,
            scene,
        }
    }

    /// Build state with defaults under `root`.
    pub fn for_root(root: &Path) -> Self {
        Self::with_paths(Paths::for_root(root))
    }
}

fn init() -> State {
    State::with_paths(Paths::from_env())
}

/// Root Rune view function; native infrastructure layers only.
pub fn view(state: &State, cx: &mut Cx<State>) -> El {
    view::view(state, cx)
}

/// Build the root application spec: title `Hippocompass`, 960x640 default size, `init` and
/// `view` wired, no tool/script mounted by default.
pub fn spec() -> AppSpec<State> {
    AppSpec::new(APP_TITLE, DEFAULT_SIZE, init, view)
}

/// Run the native host window (or Rune's headless tooling when invoked with its flags).
pub fn run() {
    rune::run(spec());
}
