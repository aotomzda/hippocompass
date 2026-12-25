//! Host-owned `RootScene` and generic node tree for the 2D workspace.
//!
//! The host always has one default `RootScene` whose root node holds the default native
//! children in order: `Camera`, `Background`, `Grid` (camera is non-rendering and first so
//! the visual order is background then grid). A mounted content unit is a real `Content` node
//! attached after the defaults; `Controller` nodes are host-driven behavior nodes with a
//! pending lifecycle/poll event queue for the later script capability layer.
//!
//! This module implements the Milestone 2 increment 1 subset:
//!
//! - Stable monotonic `NodeId`s (never reused), node envelope (id, kind, key, parent, ordered
//!   children, optional world-space bounds, lifecycle state, node state), and snapshots/JSON.
//! - Host-driven tree operations only: attach (new node or subtree), detach, reparent, reorder
//!   siblings, set bounds, and narrow controller-to-parent commands. Scripts have no direct
//!   node mutation API yet.
//! - Godot-style lifecycle on the host tree: top-down `enter` (pre-order), then bottom-up
//!   `ready` (reverse pre-order; readiness once per mount), per-frame top-down `poll`, and
//!   bottom-up `exit` on detach (reverse pre-order). Reparenting to a different parent exits
//!   the moved subtree, moves the same node ids/state/key/bounds, then enters/readies it under
//!   the new parent. Reordering siblings changes order without lifecycle transitions. Attaching
//!   children under an already-ready parent enters/readies only the new subtree.
//! - Content nodes own the mounted `ContentUnit` and drive its `enter`/`ready`/`exit` script
//!   exports; reload cleanup removes owned `Controller` and generic `Element` nodes across the
//!   tree (bottom-up exit) before the content lifecycle reruns. Failed reloads leave last-good
//!   nodes and the VM alive.
//! - Tree-order rendering state (`RenderNode`) is derived in pre-order: `RootScene`,
//!   `Camera`, and `Controller` produce no rendered element; `Background`, `Grid` (omitted
//!   from the view while `visible == false`), `Content`, and `Element` carry their stable keys.
//!
//! Script-facing node/controller capabilities (`@app/nodes`) and controller event dispatch
//! live in `editor_api` and are registered only for mounted content VMs; this module owns the
//! host-driven tree, lifecycle, controller commands, and event queue. The host input/tool layer
//! lives in `tools` and is not a scene node.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::path::PathBuf;
use std::rc::{Rc, Weak};

use rune::{Color, Tx};

use crate::content::ContentUnit;
use crate::node_runtime::NodeRuntime;
use crate::viewport::Rect;
use crate::world::WorldId;

/// Stable key of the default root node (non-rendering).
pub const ROOT_NODE_KEY: &str = "editor.root";
/// Stable key of the default camera node (non-rendering).
pub const CAMERA_NODE_KEY: &str = "editor.camera";
/// Stable key of the default background node and rendered background element.
pub const BACKGROUND_NODE_KEY: &str = "editor.background";
/// Stable key of the default grid node and rendered grid element.
pub const GRID_NODE_KEY: &str = "editor.grid";
/// Stable key of the mounted content node and rendered content wrapper.
pub const CONTENT_NODE_KEY: &str = "editor.content";
/// Prefix for auto-generated stable keys of nodes attached without an explicit key.
pub const GENERATED_NODE_KEY_PREFIX: &str = "editor.node.";

/// Monotonic, never-reused node id.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeId(pub u64);

impl NodeId {
    pub const fn get(self) -> u64 {
        self.0
    }
}

impl fmt::Display for NodeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "node#{}", self.0)
    }
}

/// Node kinds currently needed by the 2D workspace (no node catalog / no 3D kinds).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NodeKind {
    RootScene,
    Camera,
    Background,
    Grid,
    Content,
    Controller,
    Element,
}

impl NodeKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::RootScene => "root_scene",
            Self::Camera => "camera",
            Self::Background => "background",
            Self::Grid => "grid",
            Self::Content => "content",
            Self::Controller => "controller",
            Self::Element => "element",
        }
    }
}

impl fmt::Display for NodeKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Background node state: optional fill color override (theme background when `None`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BackgroundState {
    pub color: Option<Color>,
}

/// Grid node state: visibility (default true) and optional minor/major line color overrides
/// (theme separator/control_off when `None`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GridState {
    pub visible: bool,
    pub minor_color: Option<Color>,
    pub major_color: Option<Color>,
}

impl Default for GridState {
    fn default() -> Self {
        Self {
            visible: true,
            minor_color: None,
            major_color: None,
        }
    }
}

/// Camera node state placeholder mapping to the existing host camera service (no new camera
/// API in this increment).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CameraState;

/// Content node state holding the mounted content unit.
#[derive(Clone)]
pub struct ContentState {
    pub unit: Rc<ContentUnit>,
}

impl fmt::Debug for ContentState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ContentState")
            .field("source_dir", &self.unit.source_dir())
            .field("owner_node", &self.unit.owner_node_id())
            .finish()
    }
}

/// Controller node state: optional owning content node id and optional label. No controller
/// behavior is scripted yet (lifecycle affects only the host tree and event queue).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ControllerState {
    pub owner_content: Option<NodeId>,
    pub label: Option<String>,
}

/// Auto-pause mode for an off-screen Element subtree.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PauseMode {
    #[default]
    Off,
    Render,
    Full,
}

impl PauseMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Render => "render",
            Self::Full => "full",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "off" => Some(Self::Off),
            "render" => Some(Self::Render),
            "full" => Some(Self::Full),
            _ => None,
        }
    }

    pub const fn rank(self) -> u8 {
        match self {
            Self::Off => 0,
            Self::Render => 1,
            Self::Full => 2,
        }
    }

    /// Strongest pause wins (`full` > `render` > `off`).
    pub fn strongest(self, other: Self) -> Self {
        if other.rank() > self.rank() {
            other
        } else {
            self
        }
    }
}

impl fmt::Display for PauseMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Explicit manual pause state set through `@app/nodes` pause/resume operations.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ManualPause {
    #[default]
    None,
    Render,
    Full,
}

impl ManualPause {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Render => "render",
            Self::Full => "full",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "none" => Some(Self::None),
            "render" => Some(Self::Render),
            "full" => Some(Self::Full),
            _ => None,
        }
    }

    pub const fn to_pause_mode(self) -> PauseMode {
        match self {
            Self::None => PauseMode::Off,
            Self::Render => PauseMode::Render,
            Self::Full => PauseMode::Full,
        }
    }
}

impl fmt::Display for ManualPause {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Element pause configuration: optional off-screen auto-pause mode/timeout and explicit
/// manual pause. Configuration is runtime-only Element state (never durable state).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ElementPause {
    pub mode: PauseMode,
    pub timeout_ms: f64,
    pub manual: ManualPause,
}

impl Default for ElementPause {
    fn default() -> Self {
        Self {
            mode: PauseMode::Off,
            timeout_ms: 0.0,
            manual: ManualPause::None,
        }
    }
}

/// Host-derived read-only Element runtime status stored for coherent snapshots/revisions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ElementRuntimeState {
    pub visible: bool,
    pub render_culled: bool,
    pub logic_paused: bool,
    pub background_wake: bool,
    pub effective_mode: PauseMode,
}

impl Default for ElementRuntimeState {
    fn default() -> Self {
        Self {
            visible: true,
            render_culled: false,
            logic_paused: false,
            background_wake: false,
            effective_mode: PauseMode::Off,
        }
    }
}

/// Patch applied to Element state through host-driven update operations. All fields are
/// optional; provided values are validated before any mutation.
#[derive(Clone, Debug, Default)]
pub struct ElementUpdate {
    pub export: Option<String>,
    pub props: Option<serde_json::Value>,
    /// `Some(bounds)` sets/clears the node-envelope bounds; `None` leaves them unchanged.
    pub bounds: Option<Option<Rect>>,
    pub pause_mode: Option<PauseMode>,
    pub pause_timeout_ms: Option<f64>,
    pub manual_pause: Option<ManualPause>,
    pub groups: Option<Vec<String>>,
}

/// Generic Element node state: content-owned export name, opaque JSON props, pause config,
/// group tags, optional node VM script path, and host-derived runtime status. The host never
/// inspects or serializes a Rune `El`; snapshots expose only plain data. The internal state
/// version invalidates view memoization when the export/props payload changes and is omitted
/// from snapshots; pause/groups/bounds/runtime changes never bump it.
#[derive(Clone, Debug)]
pub struct ElementState {
    pub owner_content: NodeId,
    pub export: String,
    pub props: serde_json::Value,
    pub pause: ElementPause,
    pub groups: Vec<String>,
    pub script: Option<String>,
    pub runtime: ElementRuntimeState,
    state_version: u64,
}

impl ElementState {
    pub fn new(owner_content: NodeId, export: impl Into<String>, props: serde_json::Value) -> Self {
        Self {
            owner_content,
            export: export.into(),
            props,
            pause: ElementPause::default(),
            groups: Vec::new(),
            script: None,
            runtime: ElementRuntimeState::default(),
            state_version: 1,
        }
    }

    pub fn with_pause(mut self, pause: ElementPause) -> Self {
        self.pause = pause;
        self
    }

    pub fn with_groups(mut self, groups: Vec<String>) -> Self {
        self.groups = groups;
        self
    }

    pub fn with_script(mut self, script: Option<String>) -> Self {
        self.script = script;
        self
    }

    pub fn state_version(&self) -> u64 {
        self.state_version
    }
}

/// Node-specific state. The variant determines the node kind.
#[derive(Clone, Debug)]
pub enum NodeState {
    RootScene,
    Camera(CameraState),
    Background(BackgroundState),
    Grid(GridState),
    Content(ContentState),
    Controller(ControllerState),
    Element(ElementState),
}

impl NodeState {
    pub fn kind(&self) -> NodeKind {
        match self {
            Self::RootScene => NodeKind::RootScene,
            Self::Camera(_) => NodeKind::Camera,
            Self::Background(_) => NodeKind::Background,
            Self::Grid(_) => NodeKind::Grid,
            Self::Content(_) => NodeKind::Content,
            Self::Controller(_) => NodeKind::Controller,
            Self::Element(_) => NodeKind::Element,
        }
    }

    /// Default camera placeholder state.
    pub fn camera() -> Self {
        Self::Camera(CameraState)
    }

    /// Default background state (theme background, no override).
    pub fn background() -> Self {
        Self::Background(BackgroundState::default())
    }

    /// Default grid state (visible, theme colors, no overrides).
    pub fn grid() -> Self {
        Self::Grid(GridState::default())
    }

    /// Controller state with an optional owning content node.
    pub fn controller(owner_content: Option<NodeId>) -> Self {
        Self::Controller(ControllerState {
            owner_content,
            label: None,
        })
    }
}

/// Spec for attaching a new node (and optional descendant subtree) to the host tree.
#[derive(Clone, Debug)]
pub struct NodeSpec {
    pub key: Option<String>,
    pub bounds: Option<Rect>,
    pub state: NodeState,
    pub children: Vec<NodeSpec>,
}

impl NodeSpec {
    pub fn new(state: NodeState) -> Self {
        Self {
            key: None,
            bounds: None,
            state,
            children: Vec::new(),
        }
    }

    pub fn with_key(mut self, key: impl Into<String>) -> Self {
        self.key = Some(key.into());
        self
    }

    pub fn with_bounds(mut self, bounds: Rect) -> Self {
        self.bounds = Some(bounds);
        self
    }

    pub fn with_child(mut self, child: NodeSpec) -> Self {
        self.children.push(child);
        self
    }

    pub fn with_children(mut self, children: impl IntoIterator<Item = NodeSpec>) -> Self {
        self.children.extend(children);
        self
    }
}

/// Auto-generated stable key for a node attached without an explicit key.
pub fn generated_node_key(id: NodeId) -> String {
    format!("{GENERATED_NODE_KEY_PREFIX}{}", id.0)
}

/// Per-mount lifecycle state of one node.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Lifecycle {
    pub entered: bool,
    pub ready: bool,
}

/// Lifecycle phase for trace/controller events.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LifecyclePhase {
    Enter,
    Ready,
    Poll,
    Exit,
}

impl LifecyclePhase {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Enter => "enter",
            Self::Ready => "ready",
            Self::Poll => "poll",
            Self::Exit => "exit",
        }
    }
}

impl fmt::Display for LifecyclePhase {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Observable lifecycle transition recorded on the RootScene (enter/ready/exit only; poll
/// events are queued separately for controllers so the trace stays bounded).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LifecycleEvent {
    pub node: NodeId,
    pub kind: NodeKind,
    pub phase: LifecyclePhase,
}

/// Pending controller lifecycle/poll event for the later script dispatch layer.
///
/// `snapshot` is a shared handle to the node snapshot captured when the event was queued;
/// events queued from the same scene revision and lifecycle state share one immutable value.
#[derive(Clone, Debug, PartialEq)]
pub struct ControllerEvent {
    pub phase: LifecyclePhase,
    pub owner_content: Option<NodeId>,
    pub controller: NodeId,
    pub snapshot: Rc<NodeSnapshot>,
}

/// Narrow parent-node commands a controller child may issue to its direct parent.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ControllerCommand {
    /// Background child command: set fill color from finite RGBA components.
    SetColor([f32; 4]),
    /// Background child command: clear the fill color override.
    ClearColor,
    /// Grid child command: show or hide the grid element.
    SetVisible(bool),
    /// Grid child command: set minor and major line colors from finite RGBA components.
    SetColors { minor: [f32; 4], major: [f32; 4] },
    /// Grid child command: clear line color overrides.
    ClearColors,
}

impl ControllerCommand {
    fn expected_parent(self) -> NodeKind {
        match self {
            Self::SetColor(_) | Self::ClearColor => NodeKind::Background,
            Self::SetVisible(_) | Self::SetColors { .. } | Self::ClearColors => NodeKind::Grid,
        }
    }
}

/// Error returned by host-driven tree/state operations. Rejected operations never mutate the
/// scene or bump its revision.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SceneError {
    MissingNode(NodeId),
    DuplicateNodeId(NodeId),
    DuplicateKey(String),
    InvalidKey,
    CannotDetachRoot,
    CannotReparentRoot,
    Cycle {
        node: NodeId,
        parent: NodeId,
    },
    NotChild {
        parent: NodeId,
        child: NodeId,
    },
    InvalidBounds,
    InvalidColor,
    ContentAlreadyMounted,
    NotController(NodeId),
    WrongParentKind {
        controller: NodeId,
        parent: Option<NodeId>,
        actual: Option<NodeKind>,
        expected: NodeKind,
    },
}

impl fmt::Display for SceneError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingNode(id) => write!(f, "missing node {id}"),
            Self::DuplicateNodeId(id) => write!(f, "duplicate node id {id}"),
            Self::DuplicateKey(key) => write!(f, "duplicate node key {key}"),
            Self::InvalidKey => f.write_str("node key must be non-empty"),
            Self::CannotDetachRoot => f.write_str("the root node cannot be detached"),
            Self::CannotReparentRoot => f.write_str("the root node cannot be reparented"),
            Self::Cycle { node, parent } => {
                write!(f, "reparenting {node} under {parent} would create a cycle")
            }
            Self::NotChild { parent, child } => {
                write!(f, "{child} is not a child of {parent}")
            }
            Self::InvalidBounds => {
                f.write_str("node bounds must be finite with non-negative extents")
            }
            Self::InvalidColor => f.write_str("controller color components must be finite"),
            Self::ContentAlreadyMounted => f.write_str("a content node is already mounted"),
            Self::NotController(id) => write!(f, "{id} is not a controller node"),
            Self::WrongParentKind {
                controller,
                parent,
                actual,
                expected,
            } => write!(
                f,
                "controller {controller} under {parent:?} ({actual:?}) cannot issue a {expected} command"
            ),
        }
    }
}

impl std::error::Error for SceneError {}

/// Snapshot of node state (plain data, no handles) for tools and tests.
#[derive(Clone, Debug, PartialEq)]
pub enum NodeStateSnapshot {
    RootScene,
    Camera,
    Background {
        color: Option<Color>,
    },
    Grid {
        visible: bool,
        minor_color: Option<Color>,
        major_color: Option<Color>,
    },
    Content {
        source_dir: PathBuf,
        owner_node: NodeId,
    },
    Controller {
        owner_content: Option<NodeId>,
        label: Option<String>,
    },
    Element {
        owner_content: NodeId,
        export: String,
        props: serde_json::Value,
        pause: ElementPause,
        groups: Vec<String>,
        script: Option<String>,
        runtime: ElementRuntimeState,
    },
}

fn pause_json(pause: &ElementPause) -> serde_json::Value {
    serde_json::json!({
        "mode": pause.mode.as_str(),
        "timeoutMs": pause.timeout_ms,
        "manual": pause.manual.as_str(),
    })
}

fn runtime_json(runtime: &ElementRuntimeState) -> serde_json::Value {
    serde_json::json!({
        "visible": runtime.visible,
        "renderCulled": runtime.render_culled,
        "logicPaused": runtime.logic_paused,
        "backgroundWake": runtime.background_wake,
        "effectiveMode": runtime.effective_mode.as_str(),
    })
}

fn color_json(color: Color) -> serde_json::Value {
    serde_json::json!([color.r, color.g, color.b, color.a])
}

fn rect_json(rect: Rect) -> serde_json::Value {
    serde_json::json!({
        "x": rect.x,
        "y": rect.y,
        "width": rect.width,
        "height": rect.height,
    })
}

impl NodeStateSnapshot {
    pub fn kind(&self) -> NodeKind {
        match self {
            Self::RootScene => NodeKind::RootScene,
            Self::Camera => NodeKind::Camera,
            Self::Background { .. } => NodeKind::Background,
            Self::Grid { .. } => NodeKind::Grid,
            Self::Content { .. } => NodeKind::Content,
            Self::Controller { .. } => NodeKind::Controller,
            Self::Element { .. } => NodeKind::Element,
        }
    }

    pub fn to_json(&self) -> serde_json::Value {
        match self {
            Self::RootScene => serde_json::json!({"kind": "root_scene"}),
            Self::Camera => serde_json::json!({"kind": "camera"}),
            Self::Background { color } => serde_json::json!({
                "kind": "background",
                "color": color.map(color_json),
            }),
            Self::Grid {
                visible,
                minor_color,
                major_color,
            } => serde_json::json!({
                "kind": "grid",
                "visible": visible,
                "minorColor": minor_color.map(color_json),
                "majorColor": major_color.map(color_json),
            }),
            Self::Content {
                source_dir,
                owner_node,
            } => serde_json::json!({
                "kind": "content",
                "sourceDir": source_dir.to_string_lossy(),
                "ownerNode": owner_node.0,
            }),
            Self::Controller {
                owner_content,
                label,
            } => serde_json::json!({
                "kind": "controller",
                "ownerContent": owner_content.map(|id| id.0),
                "label": label,
            }),
            Self::Element {
                owner_content,
                export,
                props,
                pause,
                groups,
                script,
                runtime,
            } => {
                let mut object = serde_json::Map::new();
                object.insert("kind".to_owned(), serde_json::json!("element"));
                object.insert(
                    "ownerContent".to_owned(),
                    serde_json::json!(owner_content.0),
                );
                object.insert("export".to_owned(), serde_json::json!(export));
                object.insert("props".to_owned(), props.clone());
                object.insert("pause".to_owned(), pause_json(pause));
                object.insert("groups".to_owned(), serde_json::json!(groups));
                if let Some(script) = script {
                    object.insert("script".to_owned(), serde_json::json!(script));
                }
                object.insert("runtime".to_owned(), runtime_json(runtime));
                serde_json::Value::Object(object)
            }
        }
    }
}

/// Compact copyable node metadata for host runtime passes (no snapshot cloning).
#[derive(Clone, Copy, Debug)]
pub(crate) struct NodeMeta {
    pub id: NodeId,
    pub parent_index: Option<usize>,
    pub is_element: bool,
    pub owner_content: Option<NodeId>,
    pub bounds: Option<Rect>,
    pub pause: ElementPause,
    pub runtime: ElementRuntimeState,
    pub scripted: bool,
}

/// Narrow borrowed Element state probe for runtime/event/render checks.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ElementProbe {
    pub scripted: bool,
    pub runtime: ElementRuntimeState,
    pub lifecycle: Lifecycle,
}

/// Borrowed Element selection probe: id, current bounds, and visibility/render-cull state.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SelectionProbe {
    pub id: NodeId,
    pub bounds: Option<Rect>,
    pub visible: bool,
    pub render_culled: bool,
}

/// Plain snapshot of one node envelope (id, kind, key, parent, ordered children, bounds,
/// lifecycle, state).
#[derive(Clone, Debug, PartialEq)]
pub struct NodeSnapshot {
    pub id: NodeId,
    pub kind: NodeKind,
    pub key: String,
    pub parent: Option<NodeId>,
    pub children: Vec<NodeId>,
    pub bounds: Option<Rect>,
    pub lifecycle: Lifecycle,
    pub state: NodeStateSnapshot,
}

impl NodeSnapshot {
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "id": self.id.0,
            "kind": self.kind.as_str(),
            "key": self.key,
            "parent": self.parent.map(|id| id.0),
            "children": self.children.iter().map(|id| id.0).collect::<Vec<_>>(),
            "bounds": self.bounds.map(rect_json),
            "lifecycle": {
                "entered": self.lifecycle.entered,
                "ready": self.lifecycle.ready,
            },
            "state": self.state.to_json(),
        })
    }
}

/// Plain snapshot of the whole RootScene in pre-order.
#[derive(Clone, Debug, PartialEq)]
pub struct SceneSnapshot {
    pub world: WorldId,
    pub root: NodeId,
    pub revision: u64,
    pub nodes: Vec<NodeSnapshot>,
}

impl SceneSnapshot {
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "world": self.world.0,
            "root": self.root.0,
            "revision": self.revision,
            "nodes": self.nodes.iter().map(NodeSnapshot::to_json).collect::<Vec<_>>(),
        })
    }
}

/// Renderable node data derived from the tree in pre-order; the view renders these in order
/// without any hardcoded layer ordering.
#[derive(Clone)]
pub enum RenderNode {
    Background {
        id: NodeId,
        key: String,
        color: Option<Color>,
    },
    Grid {
        id: NodeId,
        key: String,
        visible: bool,
        minor_color: Option<Color>,
        major_color: Option<Color>,
    },
    Content {
        id: NodeId,
        key: String,
        unit: Rc<ContentUnit>,
    },
    Element {
        id: NodeId,
        key: String,
        unit: Option<Rc<ContentUnit>>,
        export: String,
        props: serde_json::Value,
        state_version: u64,
        /// Scripted Element node whose node VM renders this Element (itself when scripted or
        /// the nearest scripted ancestor).
        node_vm: Option<NodeId>,
        /// Whether this Element is the scripted root whose own `render` export is dispatched.
        own_script: bool,
    },
}

impl fmt::Debug for RenderNode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Background { id, key, color } => f
                .debug_struct("Background")
                .field("id", id)
                .field("key", key)
                .field("color", color)
                .finish(),
            Self::Grid {
                id,
                key,
                visible,
                minor_color,
                major_color,
            } => f
                .debug_struct("Grid")
                .field("id", id)
                .field("key", key)
                .field("visible", visible)
                .field("minor_color", minor_color)
                .field("major_color", major_color)
                .finish(),
            Self::Content { id, key, unit } => f
                .debug_struct("Content")
                .field("id", id)
                .field("key", key)
                .field("source_dir", &unit.source_dir())
                .finish(),
            Self::Element {
                id,
                key,
                unit,
                export,
                props,
                state_version,
                node_vm,
                own_script,
            } => f
                .debug_struct("Element")
                .field("id", id)
                .field("key", key)
                .field("has_unit", &unit.is_some())
                .field("export", export)
                .field("props", props)
                .field("state_version", state_version)
                .field("node_vm", node_vm)
                .field("own_script", own_script)
                .finish(),
        }
    }
}

#[derive(Clone)]
struct Node {
    id: NodeId,
    key: String,
    parent: Option<NodeId>,
    children: Vec<NodeId>,
    bounds: Option<Rect>,
    lifecycle: Lifecycle,
    state: NodeState,
    /// Last built snapshot shared by lifecycle/poll events, keyed by the scene revision and
    /// this node's lifecycle bits. Any non-lifecycle mutation bumps the revision and any
    /// lifecycle transition changes the key, so a cached snapshot is never stale.
    snapshot_cache: Option<(u64, Lifecycle, Rc<NodeSnapshot>)>,
}

impl Node {
    fn kind(&self) -> NodeKind {
        self.state.kind()
    }

    fn meta(&self, parent_index: Option<usize>) -> NodeMeta {
        match &self.state {
            NodeState::Element(state) => NodeMeta {
                id: self.id,
                parent_index,
                is_element: true,
                owner_content: Some(state.owner_content),
                bounds: self.bounds,
                pause: state.pause,
                runtime: state.runtime,
                scripted: state.script.is_some(),
            },
            _ => NodeMeta {
                id: self.id,
                parent_index,
                is_element: false,
                owner_content: None,
                bounds: self.bounds,
                pause: ElementPause::default(),
                runtime: ElementRuntimeState::default(),
                scripted: false,
            },
        }
    }

    fn cached_snapshot(&mut self, revision: u64) -> Rc<NodeSnapshot> {
        if let Some((cached_revision, cached_lifecycle, snapshot)) = &self.snapshot_cache
            && *cached_revision == revision
            && *cached_lifecycle == self.lifecycle
        {
            return Rc::clone(snapshot);
        }
        let snapshot = Rc::new(self.build_snapshot());
        self.snapshot_cache = Some((revision, self.lifecycle, Rc::clone(&snapshot)));
        snapshot
    }

    fn build_snapshot(&self) -> NodeSnapshot {
        NodeSnapshot {
            id: self.id,
            kind: self.kind(),
            key: self.key.clone(),
            parent: self.parent,
            children: self.children.clone(),
            bounds: self.bounds,
            lifecycle: self.lifecycle,
            state: match &self.state {
                NodeState::RootScene => NodeStateSnapshot::RootScene,
                NodeState::Camera(_) => NodeStateSnapshot::Camera,
                NodeState::Background(state) => {
                    NodeStateSnapshot::Background { color: state.color }
                }
                NodeState::Grid(state) => NodeStateSnapshot::Grid {
                    visible: state.visible,
                    minor_color: state.minor_color,
                    major_color: state.major_color,
                },
                NodeState::Content(state) => NodeStateSnapshot::Content {
                    source_dir: state.unit.source_dir().to_path_buf(),
                    owner_node: state.unit.owner_node_id(),
                },
                NodeState::Controller(state) => NodeStateSnapshot::Controller {
                    owner_content: state.owner_content,
                    label: state.label.clone(),
                },
                NodeState::Element(state) => NodeStateSnapshot::Element {
                    owner_content: state.owner_content,
                    export: state.export.clone(),
                    props: state.props.clone(),
                    pause: state.pause,
                    groups: state.groups.clone(),
                    script: state.script.clone(),
                    runtime: state.runtime,
                },
            },
        }
    }
}

struct PendingNode {
    id: NodeId,
    key: String,
    parent: NodeId,
    children: Vec<NodeId>,
    bounds: Option<Rect>,
    state: NodeState,
}

/// Host-owned RootScene tree data (without interior mutability; shared through `SceneHandle`).
pub struct RootScene {
    world: WorldId,
    next_id: u64,
    revision: u64,
    root_id: NodeId,
    camera_id: NodeId,
    background_id: NodeId,
    grid_id: NodeId,
    content_id: Option<NodeId>,
    nodes: HashMap<NodeId, Node>,
    lifecycle_trace: Vec<LifecycleEvent>,
    controller_events: Vec<ControllerEvent>,
    element_diagnostic_dedup: RefCell<HashMap<NodeId, (u64, String)>>,
}

impl fmt::Debug for RootScene {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RootScene")
            .field("world", &self.world)
            .field("root_id", &self.root_id)
            .field("revision", &self.revision)
            .field("node_count", &self.nodes.len())
            .field("content_id", &self.content_id)
            .finish()
    }
}

impl RootScene {
    fn new(world: WorldId) -> Self {
        let root_id = NodeId(1);
        let camera_id = NodeId(2);
        let background_id = NodeId(3);
        let grid_id = NodeId(4);
        let mut nodes = HashMap::new();
        nodes.insert(
            root_id,
            Node {
                id: root_id,
                key: ROOT_NODE_KEY.to_owned(),
                parent: None,
                children: vec![camera_id, background_id, grid_id],
                bounds: None,
                lifecycle: Lifecycle::default(),
                state: NodeState::RootScene,
                snapshot_cache: None,
            },
        );
        nodes.insert(
            camera_id,
            Node {
                id: camera_id,
                key: CAMERA_NODE_KEY.to_owned(),
                parent: Some(root_id),
                children: Vec::new(),
                bounds: None,
                lifecycle: Lifecycle::default(),
                state: NodeState::Camera(CameraState),
                snapshot_cache: None,
            },
        );
        nodes.insert(
            background_id,
            Node {
                id: background_id,
                key: BACKGROUND_NODE_KEY.to_owned(),
                parent: Some(root_id),
                children: Vec::new(),
                bounds: None,
                lifecycle: Lifecycle::default(),
                state: NodeState::Background(BackgroundState::default()),
                snapshot_cache: None,
            },
        );
        nodes.insert(
            grid_id,
            Node {
                id: grid_id,
                key: GRID_NODE_KEY.to_owned(),
                parent: Some(root_id),
                children: Vec::new(),
                bounds: None,
                lifecycle: Lifecycle::default(),
                state: NodeState::Grid(GridState::default()),
                snapshot_cache: None,
            },
        );
        Self {
            world,
            next_id: 5,
            revision: 1,
            root_id,
            camera_id,
            background_id,
            grid_id,
            content_id: None,
            nodes,
            lifecycle_trace: Vec::new(),
            controller_events: Vec::new(),
            element_diagnostic_dedup: RefCell::new(HashMap::new()),
        }
    }

    fn alloc_id(&mut self) -> NodeId {
        let id = NodeId(self.next_id);
        self.next_id = self.next_id.saturating_add(1);
        id
    }

    fn bump_revision(&mut self) {
        self.revision = self.revision.saturating_add(1);
    }

    fn preorder_from(&self, start: NodeId) -> Vec<NodeId> {
        let mut out = Vec::new();
        let mut stack = vec![start];
        while let Some(id) = stack.pop() {
            let Some(node) = self.nodes.get(&id) else {
                continue;
            };
            out.push(id);
            for child in node.children.iter().rev() {
                stack.push(*child);
            }
        }
        out
    }

    fn preorder_all(&self) -> Vec<NodeId> {
        self.preorder_from(self.root_id)
    }

    /// The active runtime world record referenced by this scene.
    pub fn world(&self) -> WorldId {
        self.world
    }

    pub fn root_id(&self) -> NodeId {
        self.root_id
    }

    pub fn camera_id(&self) -> NodeId {
        self.camera_id
    }

    pub fn background_id(&self) -> NodeId {
        self.background_id
    }

    pub fn grid_id(&self) -> NodeId {
        self.grid_id
    }

    pub fn content_id(&self) -> Option<NodeId> {
        self.content_id
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Current Background and Grid node states (used by the content capability transaction to
    /// snapshot/restore controller-driven parent mutations on failed candidate boots).
    pub fn control_states(&self) -> (BackgroundState, GridState) {
        let background = match self.nodes.get(&self.background_id).map(|node| &node.state) {
            Some(NodeState::Background(state)) => *state,
            _ => BackgroundState::default(),
        };
        let grid = match self.nodes.get(&self.grid_id).map(|node| &node.state) {
            Some(NodeState::Grid(state)) => *state,
            _ => GridState::default(),
        };
        (background, grid)
    }

    /// Restore the Background and Grid node states captured by `control_states`, bumping the
    /// scene revision only when something changed.
    pub fn restore_control_states(&mut self, background: BackgroundState, grid: GridState) -> bool {
        let background_id = self.background_id;
        let grid_id = self.grid_id;
        let mut changed = false;
        if let Some(node) = self.nodes.get_mut(&background_id)
            && let NodeState::Background(state) = &mut node.state
            && *state != background
        {
            *state = background;
            changed = true;
        }
        if let Some(node) = self.nodes.get_mut(&grid_id)
            && let NodeState::Grid(state) = &mut node.state
            && *state != grid
        {
            *state = grid;
            changed = true;
        }
        if changed {
            self.bump_revision();
        }
        changed
    }

    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    pub fn node(&self, id: NodeId) -> Option<NodeSnapshot> {
        self.nodes.get(&id).map(Node::build_snapshot)
    }

    /// Pre-order snapshots of every node in the tree.
    pub fn nodes(&self) -> Vec<NodeSnapshot> {
        self.preorder_all()
            .into_iter()
            .filter_map(|id| self.nodes.get(&id).map(Node::build_snapshot))
            .collect()
    }

    /// Pre-order node ids (parents before children, siblings in order).
    pub fn order(&self) -> Vec<NodeId> {
        self.preorder_all()
    }

    /// Pre-order compact node metadata (no snapshot cloning) with parent indices.
    pub(crate) fn node_meta_preorder(&self) -> Vec<NodeMeta> {
        let mut out = Vec::with_capacity(self.nodes.len());
        let mut stack: Vec<(NodeId, Option<usize>)> = vec![(self.root_id, None)];
        while let Some((id, parent_index)) = stack.pop() {
            let Some(node) = self.nodes.get(&id) else {
                continue;
            };
            let index = out.len();
            out.push(node.meta(parent_index));
            for child in node.children.iter().rev() {
                stack.push((*child, Some(index)));
            }
        }
        out
    }

    /// Pre-order ids and script paths of scripted Elements owned by `owner`.
    pub(crate) fn owned_scripted_elements(&self, owner: NodeId) -> Vec<(NodeId, String)> {
        let mut out = Vec::new();
        let mut stack = vec![self.root_id];
        while let Some(id) = stack.pop() {
            let Some(node) = self.nodes.get(&id) else {
                continue;
            };
            if let NodeState::Element(state) = &node.state
                && state.owner_content == owner
                && let Some(script) = &state.script
            {
                out.push((id, script.clone()));
            }
            for child in node.children.iter().rev() {
                stack.push(*child);
            }
        }
        out
    }

    /// Narrow Element runtime/lifecycle probe for an Element owned by `owner`.
    pub(crate) fn element_probe(&self, id: NodeId, owner: NodeId) -> Option<ElementProbe> {
        let node = self.nodes.get(&id)?;
        let NodeState::Element(state) = &node.state else {
            return None;
        };
        if state.owner_content != owner {
            return None;
        }
        Some(ElementProbe {
            scripted: state.script.is_some(),
            runtime: state.runtime,
            lifecycle: node.lifecycle,
        })
    }

    /// Whether `id` currently exists in the tree (direct map membership, no snapshot clone).
    pub(crate) fn node_exists(&self, id: NodeId) -> bool {
        self.nodes.contains_key(&id)
    }

    /// Borrowed selection probe for one Element node: current bounds and visibility/cull bits
    /// without cloning a snapshot. Returns `None` for missing and non-Element nodes.
    pub(crate) fn selection_probe(&self, id: NodeId) -> Option<SelectionProbe> {
        let node = self.nodes.get(&id)?;
        let NodeState::Element(state) = &node.state else {
            return None;
        };
        Some(SelectionProbe {
            id,
            bounds: node.bounds,
            visible: state.runtime.visible,
            render_culled: state.runtime.render_culled,
        })
    }

    /// Borrowed selection probes for visible/render-eligible Elements in pre-order, walking
    /// actual nodes and skipping render-culled Elements with their subtrees exactly like
    /// `render_nodes`.
    pub(crate) fn selection_probes(&self) -> Vec<SelectionProbe> {
        let mut out = Vec::new();
        let mut stack = vec![self.root_id];
        while let Some(id) = stack.pop() {
            let Some(node) = self.nodes.get(&id) else {
                continue;
            };
            if let NodeState::Element(state) = &node.state {
                if state.runtime.render_culled {
                    continue;
                }
                out.push(SelectionProbe {
                    id,
                    bounds: node.bounds,
                    visible: state.runtime.visible,
                    render_culled: false,
                });
            }
            for child in node.children.iter().rev() {
                stack.push(*child);
            }
        }
        out
    }

    pub fn children(&self, id: NodeId) -> Option<Vec<NodeId>> {
        self.nodes.get(&id).map(|node| node.children.clone())
    }

    pub fn parent(&self, id: NodeId) -> Option<NodeId> {
        self.nodes.get(&id).and_then(|node| node.parent)
    }

    pub fn bounds(&self, id: NodeId) -> Result<Option<Rect>, SceneError> {
        self.nodes
            .get(&id)
            .map(|node| node.bounds)
            .ok_or(SceneError::MissingNode(id))
    }

    pub fn content_unit(&self) -> Option<Rc<ContentUnit>> {
        let id = self.content_id?;
        match self.nodes.get(&id)?.state {
            NodeState::Content(ref state) => Some(Rc::clone(&state.unit)),
            _ => None,
        }
    }

    pub fn lifecycle_trace(&self) -> Vec<LifecycleEvent> {
        self.lifecycle_trace.clone()
    }

    pub fn clear_lifecycle_trace(&mut self) {
        self.lifecycle_trace.clear();
    }

    pub fn controller_events(&self) -> Vec<ControllerEvent> {
        self.controller_events.clone()
    }

    pub fn take_controller_events(&mut self) -> Vec<ControllerEvent> {
        std::mem::take(&mut self.controller_events)
    }

    /// Update an Element node's provided export/props fields. Returns whether state changed;
    /// unchanged updates do not bump the state version or scene revision.
    pub fn set_element_payload(
        &mut self,
        id: NodeId,
        export: Option<String>,
        props: Option<serde_json::Value>,
    ) -> bool {
        self.update_element(
            id,
            ElementUpdate {
                export,
                props,
                ..ElementUpdate::default()
            },
        )
    }

    /// Atomically validate and apply an Element state update (payload, bounds, pause config,
    /// groups). Returns whether anything changed; unchanged values do not bump the state
    /// version or scene revision. Export/props changes bump the internal state version;
    /// pause/groups/bounds changes never do.
    pub fn update_element(&mut self, id: NodeId, update: ElementUpdate) -> bool {
        if let Some(Some(bounds)) = update.bounds
            && !bounds.is_valid()
        {
            return false;
        }
        if let Some(timeout_ms) = update.pause_timeout_ms
            && (!timeout_ms.is_finite() || timeout_ms < 0.0)
        {
            return false;
        }
        let Some(node) = self.nodes.get_mut(&id) else {
            return false;
        };
        if !matches!(node.state, NodeState::Element(_)) {
            return false;
        }
        let mut changed = false;
        if let Some(new_bounds) = update.bounds
            && node.bounds != new_bounds
        {
            node.bounds = new_bounds;
            changed = true;
        }
        let NodeState::Element(state) = &mut node.state else {
            return false;
        };
        let mut payload_changed = false;
        if update.export.is_some() || update.props.is_some() {
            let export = update.export.unwrap_or_else(|| state.export.clone());
            let props = update.props.unwrap_or_else(|| state.props.clone());
            if export != state.export || props != state.props {
                state.export = export;
                state.props = props;
                state.state_version = state.state_version.saturating_add(1);
                payload_changed = true;
            }
        }
        if let Some(mode) = update.pause_mode
            && state.pause.mode != mode
        {
            state.pause.mode = mode;
            changed = true;
        }
        if let Some(timeout_ms) = update.pause_timeout_ms
            && state.pause.timeout_ms != timeout_ms
        {
            state.pause.timeout_ms = timeout_ms;
            changed = true;
        }
        if let Some(manual) = update.manual_pause
            && state.pause.manual != manual
        {
            state.pause.manual = manual;
            changed = true;
        }
        if let Some(groups) = update.groups
            && state.groups != groups
        {
            state.groups = groups;
            changed = true;
        }
        if payload_changed || changed {
            self.bump_revision();
            true
        } else {
            false
        }
    }

    /// Set or clear an Element's explicit manual pause. Returns whether it changed (bumping
    /// the scene revision); unchanged manual values return false without mutation.
    pub fn set_element_manual_pause(&mut self, id: NodeId, manual: ManualPause) -> bool {
        let Some(node) = self.nodes.get_mut(&id) else {
            return false;
        };
        let NodeState::Element(state) = &mut node.state else {
            return false;
        };
        if state.pause.manual == manual {
            return false;
        }
        state.pause.manual = manual;
        self.bump_revision();
        true
    }

    /// Publish host-derived Element runtime status updates, bumping the scene revision once
    /// only when any runtime field changed.
    pub fn apply_element_runtimes(&mut self, updates: &[(NodeId, ElementRuntimeState)]) -> bool {
        let mut changed = false;
        for (id, runtime) in updates {
            let Some(node) = self.nodes.get_mut(id) else {
                continue;
            };
            let NodeState::Element(state) = &mut node.state else {
                continue;
            };
            if state.runtime != *runtime {
                state.runtime = *runtime;
                changed = true;
            }
        }
        if changed {
            self.bump_revision();
        }
        changed
    }

    /// Record a bounded Element render diagnostic once per distinct node/state/message.
    pub(crate) fn note_element_diagnostic(
        &self,
        id: NodeId,
        state_version: u64,
        message: &str,
    ) -> bool {
        let mut dedup = self.element_diagnostic_dedup.borrow_mut();
        let next = (state_version, message.to_owned());
        if dedup.get(&id) == Some(&next) {
            return false;
        }
        dedup.insert(id, next);
        true
    }

    /// Element node ids owned by `owner_content` across the tree in pre-order.
    pub fn elements_for_content(&self, owner_content: NodeId) -> Vec<NodeId> {
        self.preorder_all()
            .into_iter()
            .filter(|id| {
                self.nodes.get(id).is_some_and(|node| {
                    matches!(
                        &node.state,
                        NodeState::Element(state) if state.owner_content == owner_content
                    )
                })
            })
            .collect()
    }

    /// Controller node ids associated with `owner_content`: every controller owned by it
    /// across the tree plus any controller descendants under the content node itself.
    pub fn controllers_for_content(&self, owner_content: NodeId) -> Vec<NodeId> {
        let mut ids = Vec::new();
        let mut seen = HashSet::new();
        for id in self.preorder_all() {
            let owned = self.nodes.get(&id).is_some_and(|node| {
                matches!(
                    &node.state,
                    NodeState::Controller(state) if state.owner_content == Some(owner_content)
                )
            });
            if owned && seen.insert(id) {
                ids.push(id);
            }
        }
        if self.nodes.contains_key(&owner_content) {
            for id in self.preorder_from(owner_content) {
                if id == owner_content {
                    continue;
                }
                let controller = self
                    .nodes
                    .get(&id)
                    .is_some_and(|node| matches!(node.state, NodeState::Controller(_)));
                if controller && seen.insert(id) {
                    ids.push(id);
                }
            }
        }
        ids
    }

    /// Drop queued controller events that belong to the old generation after reload cleanup:
    /// events for `removed` controllers plus any owner event whose controller node no longer
    /// exists. Events for newly attached controllers of the same content node are kept.
    pub fn purge_controller_events_after_cleanup(&mut self, owner: NodeId, removed: &[NodeId]) {
        let removed: HashSet<NodeId> = removed.iter().copied().collect();
        let Self {
            controller_events,
            nodes,
            ..
        } = self;
        controller_events.retain(|event| {
            if removed.contains(&event.controller) {
                return false;
            }
            !(event.owner_content == Some(owner) && !nodes.contains_key(&event.controller))
        });
    }

    /// Drop all queued controller events for `owner` and for controllers that no longer exist
    /// (used on unmount/detach cleanup so no stale events reach a later content generation).
    pub fn purge_controller_events_for_content(&mut self, owner: NodeId) {
        let Self {
            controller_events,
            nodes,
            ..
        } = self;
        controller_events.retain(|event| {
            event.owner_content != Some(owner) && nodes.contains_key(&event.controller)
        });
    }

    pub fn snapshot(&self) -> SceneSnapshot {
        SceneSnapshot {
            world: self.world,
            root: self.root_id,
            revision: self.revision,
            nodes: self.nodes(),
        }
    }

    /// Renderable nodes in tree (pre-order) order, skipping non-rendering kinds and omitting
    /// render-culled Elements together with their entire subtrees.
    pub fn render_nodes(&self) -> Vec<RenderNode> {
        let mut out = Vec::new();
        let content_id = self.content_id;
        let content_unit = self.content_unit();
        let mut stack: Vec<(NodeId, Option<NodeId>)> = vec![(self.root_id, None)];
        while let Some((id, script_ancestor)) = stack.pop() {
            let Some(node) = self.nodes.get(&id) else {
                continue;
            };
            let mut child_script = script_ancestor;
            match &node.state {
                NodeState::Background(state) => out.push(RenderNode::Background {
                    id,
                    key: node.key.clone(),
                    color: state.color,
                }),
                NodeState::Grid(state) => out.push(RenderNode::Grid {
                    id,
                    key: node.key.clone(),
                    visible: state.visible,
                    minor_color: state.minor_color,
                    major_color: state.major_color,
                }),
                NodeState::Content(state) => out.push(RenderNode::Content {
                    id,
                    key: node.key.clone(),
                    unit: Rc::clone(&state.unit),
                }),
                NodeState::Element(state) => {
                    if state.runtime.render_culled {
                        continue;
                    }
                    let own_script = state.script.is_some();
                    let node_vm = if own_script {
                        Some(id)
                    } else {
                        script_ancestor
                    };
                    if own_script {
                        child_script = Some(id);
                    }
                    let unit = if Some(state.owner_content) == content_id {
                        content_unit.clone()
                    } else {
                        None
                    };
                    out.push(RenderNode::Element {
                        id,
                        key: node.key.clone(),
                        unit,
                        export: state.export.clone(),
                        props: state.props.clone(),
                        state_version: state.state_version(),
                        node_vm,
                        own_script,
                    });
                }
                NodeState::RootScene | NodeState::Camera(_) | NodeState::Controller(_) => {}
            }
            for child in node.children.iter().rev() {
                stack.push((*child, child_script));
            }
        }
        out
    }

    fn attach_plan(
        &mut self,
        parent: NodeId,
        reserved_id: Option<NodeId>,
        spec: NodeSpec,
    ) -> Result<Vec<NodeId>, SceneError> {
        if !self.nodes.contains_key(&parent) {
            return Err(SceneError::MissingNode(parent));
        }
        if let Some(id) = reserved_id
            && self.nodes.contains_key(&id)
        {
            return Err(SceneError::DuplicateNodeId(id));
        }
        let existing_keys: HashSet<String> =
            self.nodes.values().map(|node| node.key.clone()).collect();
        let mut keys = existing_keys;
        let mut new_content = false;
        let mut pending = Vec::new();
        let mut preorder = Vec::new();
        let root_id = build_pending(
            self,
            parent,
            spec,
            reserved_id,
            &mut keys,
            &mut new_content,
            &mut pending,
            &mut preorder,
        )?;
        // Insert the complete subtree before lifecycle transitions; keys/bounds were validated.
        let mut content_node = None;
        for pending_node in pending {
            let is_content = matches!(pending_node.state, NodeState::Content(_));
            let id = pending_node.id;
            self.nodes.insert(
                id,
                Node {
                    id,
                    key: pending_node.key,
                    parent: Some(pending_node.parent),
                    children: pending_node.children,
                    bounds: pending_node.bounds,
                    lifecycle: Lifecycle::default(),
                    state: pending_node.state,
                    snapshot_cache: None,
                },
            );
            if is_content {
                content_node = Some(id);
            }
        }
        if let Some(parent_node) = self.nodes.get_mut(&parent) {
            parent_node.children.push(root_id);
        }
        if let Some(content_node) = content_node {
            self.content_id = Some(content_node);
        }
        self.bump_revision();
        Ok(preorder)
    }

    fn remove_subtree_nodes(
        &mut self,
        preorder: &[NodeId],
    ) -> (Option<Rc<ContentUnit>>, Vec<(NodeId, Rc<NodeRuntime>)>) {
        let Some(target) = preorder.first().copied() else {
            return (None, Vec::new());
        };
        if let Some(node) = self.nodes.get(&target)
            && let Some(parent_id) = node.parent
            && let Some(parent) = self.nodes.get_mut(&parent_id)
        {
            parent.children.retain(|child| *child != target);
        }
        let mut removed_element_runtimes = Vec::new();
        for &id in preorder {
            if let Some(node) = self.nodes.get(&id)
                && let NodeState::Element(state) = &node.state
                && let Some(owner) = self.nodes.get(&state.owner_content)
                && let NodeState::Content(content) = &owner.state
            {
                removed_element_runtimes.push((id, content.unit.node_runtime()));
            }
        }
        let mut content_unit = None;
        for &id in preorder {
            if let Some(node) = self.nodes.remove(&id) {
                if let NodeState::Content(state) = node.state {
                    if self.content_id == Some(id) {
                        self.content_id = None;
                    }
                    if content_unit.is_none() {
                        content_unit = Some(state.unit);
                    }
                }
            }
            self.element_diagnostic_dedup.get_mut().remove(&id);
        }
        if self
            .content_id
            .is_some_and(|id| !self.nodes.contains_key(&id))
        {
            self.content_id = None;
        }
        self.bump_revision();
        (content_unit, removed_element_runtimes)
    }
}

#[allow(clippy::too_many_arguments)]
fn build_pending(
    scene: &mut RootScene,
    parent: NodeId,
    spec: NodeSpec,
    reserved_id: Option<NodeId>,
    keys: &mut HashSet<String>,
    new_content: &mut bool,
    pending: &mut Vec<PendingNode>,
    preorder: &mut Vec<NodeId>,
) -> Result<NodeId, SceneError> {
    if let Some(bounds) = spec.bounds
        && !bounds.is_valid()
    {
        return Err(SceneError::InvalidBounds);
    }
    let id = match reserved_id {
        Some(id) => {
            if scene.nodes.contains_key(&id) {
                return Err(SceneError::DuplicateNodeId(id));
            }
            if id.0 >= scene.next_id {
                scene.next_id = id.0.saturating_add(1);
            }
            id
        }
        None => scene.alloc_id(),
    };
    let key = match spec.key {
        Some(key) => {
            if key.is_empty() {
                return Err(SceneError::InvalidKey);
            }
            key
        }
        None => generated_node_key(id),
    };
    if !keys.insert(key.clone()) {
        return Err(SceneError::DuplicateKey(key));
    }
    if matches!(spec.state, NodeState::Content(_)) {
        if scene.content_id.is_some() || *new_content {
            return Err(SceneError::ContentAlreadyMounted);
        }
        *new_content = true;
    }
    preorder.push(id);
    let mut child_ids = Vec::new();
    for child in spec.children {
        let child_id = build_pending(scene, id, child, None, keys, new_content, pending, preorder)?;
        child_ids.push(child_id);
    }
    pending.push(PendingNode {
        id,
        key,
        parent,
        children: child_ids,
        bounds: spec.bounds,
        state: spec.state,
    });
    Ok(id)
}

fn rgba_is_finite(rgba: [f32; 4]) -> bool {
    rgba.iter().all(|component| component.is_finite())
}

fn color_from_rgba(rgba: [f32; 4]) -> Color {
    Color {
        r: rgba[0],
        g: rgba[1],
        b: rgba[2],
        a: rgba[3],
    }
}

/// Shareable handle to the always-present `RootScene` tree.
///
/// `State`, the view, host tree operations, and content capabilities (`editor_api`) share
/// this handle. All mutating operations are host-driven; scripts get only the narrow capability
/// operations bound to their own content-owned controllers, never raw node handles.
#[derive(Clone)]
pub struct SceneHandle(Rc<RefCell<RootScene>>);

/// Weak reference to the shared RootScene, passed to mounted content units for reload/unmount
/// controller cleanup without keeping the scene alive.
pub type WeakScene = Weak<RefCell<RootScene>>;

impl SceneHandle {
    /// Create the always-present RootScene with its default native tree
    /// (`RootScene` root -> `Camera`, `Background`, `Grid`) and run its initial
    /// enter/ready lifecycle.
    pub fn new(world: WorldId) -> Self {
        let handle = Self(Rc::new(RefCell::new(RootScene::new(world))));
        let preorder = handle.borrow().order();
        handle.enter_subtree(&preorder);
        handle.ready_subtree(&preorder);
        handle
    }

    /// Shared read-only borrow of the RootScene data.
    pub fn borrow(&self) -> std::cell::Ref<'_, RootScene> {
        self.0.borrow()
    }

    pub(crate) fn from_weak(weak: &WeakScene) -> Option<Self> {
        weak.upgrade().map(Self)
    }

    pub(crate) fn downgrade_weak(&self) -> WeakScene {
        Rc::downgrade(&self.0)
    }

    pub fn world(&self) -> WorldId {
        self.borrow().world()
    }

    pub fn root_id(&self) -> NodeId {
        self.borrow().root_id()
    }

    pub fn camera_id(&self) -> NodeId {
        self.borrow().camera_id()
    }

    pub fn background_id(&self) -> NodeId {
        self.borrow().background_id()
    }

    pub fn grid_id(&self) -> NodeId {
        self.borrow().grid_id()
    }

    pub fn content_id(&self) -> Option<NodeId> {
        self.borrow().content_id()
    }

    pub fn revision(&self) -> u64 {
        self.borrow().revision()
    }

    /// Snapshot current Background/Grid node states for capability transaction rollback.
    pub(crate) fn control_states(&self) -> (BackgroundState, GridState) {
        self.borrow().control_states()
    }

    /// Restore Background/Grid node states (returns whether anything changed).
    pub(crate) fn restore_control_states(
        &self,
        background: BackgroundState,
        grid: GridState,
    ) -> bool {
        self.0.borrow_mut().restore_control_states(background, grid)
    }

    pub fn len(&self) -> usize {
        self.borrow().len()
    }

    pub fn is_empty(&self) -> bool {
        self.borrow().is_empty()
    }

    pub fn node(&self, id: NodeId) -> Option<NodeSnapshot> {
        self.borrow().node(id)
    }

    pub fn nodes(&self) -> Vec<NodeSnapshot> {
        self.borrow().nodes()
    }

    pub fn order(&self) -> Vec<NodeId> {
        self.borrow().order()
    }

    pub(crate) fn node_meta_preorder(&self) -> Vec<NodeMeta> {
        self.borrow().node_meta_preorder()
    }

    pub(crate) fn owned_scripted_elements(&self, owner: NodeId) -> Vec<(NodeId, String)> {
        self.borrow().owned_scripted_elements(owner)
    }

    pub(crate) fn element_probe(&self, id: NodeId, owner: NodeId) -> Option<ElementProbe> {
        self.borrow().element_probe(id, owner)
    }

    /// Whether `id` currently exists in the tree (direct map lookup, no snapshot clone).
    pub fn node_exists(&self, id: NodeId) -> bool {
        self.borrow().node_exists(id)
    }

    pub(crate) fn selection_probe(&self, id: NodeId) -> Option<SelectionProbe> {
        self.borrow().selection_probe(id)
    }

    pub(crate) fn selection_probes(&self) -> Vec<SelectionProbe> {
        self.borrow().selection_probes()
    }

    pub fn children(&self, id: NodeId) -> Option<Vec<NodeId>> {
        self.borrow().children(id)
    }

    pub fn parent(&self, id: NodeId) -> Option<NodeId> {
        self.borrow().parent(id)
    }

    pub fn bounds(&self, id: NodeId) -> Result<Option<Rect>, SceneError> {
        self.borrow().bounds(id)
    }

    pub fn snapshot(&self) -> SceneSnapshot {
        self.borrow().snapshot()
    }

    pub fn lifecycle_trace(&self) -> Vec<LifecycleEvent> {
        self.borrow().lifecycle_trace()
    }

    pub fn clear_lifecycle_trace(&self) {
        self.0.borrow_mut().clear_lifecycle_trace();
    }

    pub fn controller_events(&self) -> Vec<ControllerEvent> {
        self.borrow().controller_events()
    }

    pub fn take_controller_events(&self) -> Vec<ControllerEvent> {
        self.0.borrow_mut().take_controller_events()
    }

    /// Update an Element node's provided export/props fields (returns whether state changed).
    pub fn set_element_payload(
        &self,
        id: NodeId,
        export: Option<String>,
        props: Option<serde_json::Value>,
    ) -> bool {
        self.0.borrow_mut().set_element_payload(id, export, props)
    }

    /// Atomically validate/apply an Element state update (returns whether anything changed).
    pub fn update_element(&self, id: NodeId, update: ElementUpdate) -> bool {
        self.0.borrow_mut().update_element(id, update)
    }

    /// Set or clear an Element's manual pause (returns whether manual pause changed).
    pub fn set_element_manual_pause(&self, id: NodeId, manual: ManualPause) -> bool {
        self.0.borrow_mut().set_element_manual_pause(id, manual)
    }

    /// Publish host-derived Element runtime status updates.
    pub fn apply_element_runtimes(&self, updates: &[(NodeId, ElementRuntimeState)]) -> bool {
        self.0.borrow_mut().apply_element_runtimes(updates)
    }

    /// Pre-order node ids of the subtree rooted at `start` (empty when missing).
    pub(crate) fn subtree_order(&self, start: NodeId) -> Vec<NodeId> {
        let guard = self.0.borrow();
        if !guard.nodes.contains_key(&start) {
            return Vec::new();
        }
        guard.preorder_from(start)
    }

    /// Whether `id` is `root` itself or a descendant of `root`.
    pub(crate) fn is_in_subtree(&self, root: NodeId, id: NodeId) -> bool {
        let guard = self.0.borrow();
        let mut cursor = Some(id);
        while let Some(candidate) = cursor {
            if candidate == root {
                return true;
            }
            cursor = guard.nodes.get(&candidate).and_then(|node| node.parent);
        }
        false
    }

    /// Record a bounded Element render diagnostic once per distinct node/state/message.
    pub(crate) fn note_element_diagnostic(
        &self,
        id: NodeId,
        state_version: u64,
        message: &str,
    ) -> bool {
        self.borrow()
            .note_element_diagnostic(id, state_version, message)
    }

    /// Controller node ids associated with `owner_content` (owned across the tree plus
    /// controller descendants under the content node).
    pub fn controllers_for_content(&self, owner_content: NodeId) -> Vec<NodeId> {
        self.borrow().controllers_for_content(owner_content)
    }

    /// Element node ids owned by `owner_content` across the tree in pre-order.
    pub fn elements_for_content(&self, owner_content: NodeId) -> Vec<NodeId> {
        self.borrow().elements_for_content(owner_content)
    }

    /// Remove only the controller ids in `allowed` that are associated with `owner_content`,
    /// using the same order as `remove_controllers_for_content` (owned controllers across the
    /// tree bottom-up, then controller descendants under the content node bottom-up). Used for
    /// reload cleanup so old-generation controllers are removed while new-generation top-level
    /// controllers attached during the new VM's boot are preserved.
    pub fn remove_controllers_for_content_in(
        &self,
        owner_content: NodeId,
        allowed: &[NodeId],
    ) -> usize {
        let allowed: HashSet<NodeId> = allowed.iter().copied().collect();
        if allowed.is_empty() {
            return 0;
        }
        let mut removed = 0;
        loop {
            let next = {
                let scene = self.0.borrow();
                scene.preorder_all().into_iter().rev().find(|id| {
                    allowed.contains(id)
                        && scene.nodes.get(id).is_some_and(|node| {
                            matches!(
                                &node.state,
                                NodeState::Controller(state) if state.owner_content == Some(owner_content)
                            )
                        })
                })
            };
            let Some(controller) = next else {
                break;
            };
            match self.detach_core(controller, Some(controller)) {
                Ok(_) => removed += 1,
                Err(SceneError::MissingNode(_)) => continue,
                Err(_) => break,
            }
        }
        loop {
            let next = {
                let scene = self.0.borrow();
                if !scene.nodes.contains_key(&owner_content) {
                    None
                } else {
                    scene
                        .preorder_from(owner_content)
                        .into_iter()
                        .rev()
                        .find(|&id| {
                            id != owner_content
                                && allowed.contains(&id)
                                && scene.nodes.get(&id).is_some_and(|node| {
                                    matches!(node.state, NodeState::Controller(_))
                                })
                        })
                }
            };
            let Some(controller) = next else {
                break;
            };
            match self.detach_core(controller, Some(controller)) {
                Ok(_) => removed += 1,
                Err(SceneError::MissingNode(_)) => continue,
                Err(_) => break,
            }
        }
        removed
    }

    /// Drop queued controller events for the old generation after reload cleanup.
    pub fn purge_controller_events_after_cleanup(&self, owner: NodeId, removed: &[NodeId]) {
        self.0
            .borrow_mut()
            .purge_controller_events_after_cleanup(owner, removed);
    }

    /// Drop all queued controller events for `owner` and removed controllers.
    pub fn purge_controller_events_for_content(&self, owner: NodeId) {
        self.0
            .borrow_mut()
            .purge_controller_events_for_content(owner);
    }

    pub fn content_unit(&self) -> Option<Rc<ContentUnit>> {
        self.borrow().content_unit()
    }

    pub fn render_nodes(&self) -> Vec<RenderNode> {
        self.borrow().render_nodes()
    }

    /// Reserve a monotonic node id for a node that will be attached later (used to preassign
    /// the content node id before the content VM is constructed). The id is never reused even
    /// if it is not attached.
    pub fn reserve_node_id(&self) -> NodeId {
        self.0.borrow_mut().alloc_id()
    }

    /// Attach a new node (and its `NodeSpec` child subtree) under `parent`. Enters the new
    /// subtree top-down (pre-order), then readies it bottom-up (reverse pre-order). Attaching
    /// under an already-ready parent enters/readies only the new subtree. Returns the new root
    /// node id.
    pub fn attach(&self, parent: NodeId, spec: NodeSpec) -> Result<NodeId, SceneError> {
        let preorder = self.0.borrow_mut().attach_plan(parent, None, spec)?;
        let root = preorder[0];
        self.enter_subtree(&preorder);
        self.ready_subtree(&preorder);
        Ok(root)
    }

    /// Attach a node using a previously reserved id (the content mount path preassigns the
    /// content node id before constructing the content VM).
    pub fn attach_with_id(
        &self,
        parent: NodeId,
        id: NodeId,
        spec: NodeSpec,
    ) -> Result<NodeId, SceneError> {
        let preorder = self.0.borrow_mut().attach_plan(parent, Some(id), spec)?;
        self.enter_subtree(&preorder);
        self.ready_subtree(&preorder);
        Ok(preorder[0])
    }

    /// Detach a node and its subtree, exiting bottom-up (reverse pre-order) then removing the
    /// nodes. Rejects detaching the root or a missing node.
    pub fn detach(&self, id: NodeId) -> Result<(), SceneError> {
        self.detach_core(id, None).map(|_| ())
    }

    /// Detach the mounted content node (if any), cleaning up controllers owned by it across the
    /// tree before its exit, and return the removed content unit.
    pub fn detach_content(&self) -> Option<Rc<ContentUnit>> {
        let id = self.content_id()?;
        self.detach_core(id, None).ok().flatten()
    }

    /// Reparent `node` to `new_parent` (appended as the last child). A different parent exits
    /// the moved subtree bottom-up, moves the same node ids/state/key/bounds, then enters/readies
    /// it under the new parent. Same-parent reparent is a no-op; the root and cycles are
    /// rejected.
    pub fn reparent(&self, node: NodeId, new_parent: NodeId) -> Result<(), SceneError> {
        let preorder = {
            let scene = self.0.borrow();
            if node == scene.root_id() {
                return Err(SceneError::CannotReparentRoot);
            }
            let Some(entry) = scene.nodes.get(&node) else {
                return Err(SceneError::MissingNode(node));
            };
            if !scene.nodes.contains_key(&new_parent) {
                return Err(SceneError::MissingNode(new_parent));
            }
            let Some(current_parent) = entry.parent else {
                return Err(SceneError::CannotReparentRoot);
            };
            if current_parent == new_parent {
                return Ok(());
            }
            let mut cursor = Some(new_parent);
            while let Some(candidate) = cursor {
                if candidate == node {
                    return Err(SceneError::Cycle {
                        node,
                        parent: new_parent,
                    });
                }
                cursor = scene.nodes.get(&candidate).and_then(|n| n.parent);
            }
            scene.preorder_from(node)
        };
        self.exit_subtree(&preorder);
        {
            let mut guard = self.0.borrow_mut();
            let scene = &mut *guard;
            if let Some(current_parent) = scene.nodes.get(&node).and_then(|n| n.parent)
                && let Some(parent) = scene.nodes.get_mut(&current_parent)
            {
                parent.children.retain(|child| *child != node);
            }
            if let Some(entry) = scene.nodes.get_mut(&node) {
                entry.parent = Some(new_parent);
            }
            if let Some(parent) = scene.nodes.get_mut(&new_parent) {
                parent.children.push(node);
            }
            scene.bump_revision();
        }
        self.enter_subtree(&preorder);
        self.ready_subtree(&preorder);
        Ok(())
    }

    /// Reorder `child` within `parent`'s children. `index` is the insertion position in the
    /// sibling list after removing `child`; values past the remaining sibling count clamp to
    /// the end. Reordering changes sibling order without lifecycle transitions. The root and
    /// non-child/reparented relationships are rejected.
    pub fn reorder(&self, parent: NodeId, child: NodeId, index: usize) -> Result<(), SceneError> {
        let mut guard = self.0.borrow_mut();
        let scene = &mut *guard;
        if !scene.nodes.contains_key(&parent) {
            return Err(SceneError::MissingNode(parent));
        }
        if !scene.nodes.contains_key(&child) {
            return Err(SceneError::MissingNode(child));
        }
        let Some(parent_node) = scene.nodes.get_mut(&parent) else {
            return Err(SceneError::MissingNode(parent));
        };
        let Some(current) = parent_node.children.iter().position(|id| *id == child) else {
            return Err(SceneError::NotChild { parent, child });
        };
        parent_node.children.remove(current);
        let clamped = index.min(parent_node.children.len());
        parent_node.children.insert(clamped, child);
        scene.bump_revision();
        Ok(())
    }

    /// Set or clear optional world-space bounds for `id`. Valid bounds must be finite with
    /// non-negative extents; invalid bounds and missing nodes are rejected without mutation.
    pub fn set_bounds(&self, id: NodeId, bounds: Option<Rect>) -> Result<(), SceneError> {
        if let Some(rect) = bounds
            && !rect.is_valid()
        {
            return Err(SceneError::InvalidBounds);
        }
        let mut guard = self.0.borrow_mut();
        let scene = &mut *guard;
        let Some(node) = scene.nodes.get_mut(&id) else {
            return Err(SceneError::MissingNode(id));
        };
        if node.bounds != bounds {
            node.bounds = bounds;
            scene.bump_revision();
        }
        Ok(())
    }

    /// Issue a narrow parent command from `controller` to its direct parent. Only a controller
    /// child directly under the matching parent kind is accepted: `Background` commands from a
    /// controller under `Background`, `Grid` commands from a controller under `Grid`.
    /// Invalid controllers, parent relations, payloads (non-finite colors), or missing nodes are
    /// rejected without mutating state or bumping the revision. Returns whether state changed.
    pub fn apply_controller_command(
        &self,
        controller: NodeId,
        command: ControllerCommand,
    ) -> Result<bool, SceneError> {
        let mut guard = self.0.borrow_mut();
        let scene = &mut *guard;
        let Some(node) = scene.nodes.get(&controller) else {
            return Err(SceneError::MissingNode(controller));
        };
        if !matches!(node.state, NodeState::Controller(_)) {
            return Err(SceneError::NotController(controller));
        }
        let parent_id = node.parent;
        let expected = command.expected_parent();
        let actual = parent_id
            .and_then(|pid| scene.nodes.get(&pid))
            .map(Node::kind);
        if actual != Some(expected) {
            return Err(SceneError::WrongParentKind {
                controller,
                parent: parent_id,
                actual,
                expected,
            });
        }
        let Some(parent_id) = parent_id else {
            return Err(SceneError::WrongParentKind {
                controller,
                parent: None,
                actual: None,
                expected,
            });
        };
        // Validate typed/finite payloads before mutating anything.
        match command {
            ControllerCommand::SetColor(rgba) => {
                if !rgba_is_finite(rgba) {
                    return Err(SceneError::InvalidColor);
                }
            }
            ControllerCommand::SetColors { minor, major } => {
                if !rgba_is_finite(minor) || !rgba_is_finite(major) {
                    return Err(SceneError::InvalidColor);
                }
            }
            ControllerCommand::ClearColor
            | ControllerCommand::SetVisible(_)
            | ControllerCommand::ClearColors => {}
        }
        let Some(parent) = scene.nodes.get_mut(&parent_id) else {
            return Err(SceneError::MissingNode(parent_id));
        };
        let changed = match (&mut parent.state, command) {
            (NodeState::Background(state), ControllerCommand::SetColor(rgba)) => {
                let color = color_from_rgba(rgba);
                if state.color == Some(color) {
                    false
                } else {
                    state.color = Some(color);
                    true
                }
            }
            (NodeState::Background(state), ControllerCommand::ClearColor) => {
                if state.color.is_none() {
                    false
                } else {
                    state.color = None;
                    true
                }
            }
            (NodeState::Grid(state), ControllerCommand::SetVisible(visible)) => {
                if state.visible == visible {
                    false
                } else {
                    state.visible = visible;
                    true
                }
            }
            (NodeState::Grid(state), ControllerCommand::SetColors { minor, major }) => {
                let minor = color_from_rgba(minor);
                let major = color_from_rgba(major);
                if state.minor_color == Some(minor) && state.major_color == Some(major) {
                    false
                } else {
                    state.minor_color = Some(minor);
                    state.major_color = Some(major);
                    true
                }
            }
            (NodeState::Grid(state), ControllerCommand::ClearColors) => {
                if state.minor_color.is_none() && state.major_color.is_none() {
                    false
                } else {
                    state.minor_color = None;
                    state.major_color = None;
                    true
                }
            }
            _ => {
                // Parent kind was validated above; keep a defensive rejection without mutation.
                return Err(SceneError::WrongParentKind {
                    controller,
                    parent: Some(parent_id),
                    actual: Some(parent.kind()),
                    expected,
                });
            }
        };
        if changed {
            scene.bump_revision();
        }
        Ok(changed)
    }

    /// Remove all `Controller` nodes owned by `owner_content` across the tree, exiting each
    /// bottom-up first (reverse pre-order, deepest/last first). Returns how many controller
    /// nodes were removed.
    pub fn remove_controllers_owned_by(&self, owner_content: NodeId) -> usize {
        self.remove_controllers_owned_by_inner(owner_content, None)
    }

    /// Remove `Controller` nodes associated with a content node: every controller owned by
    /// `owner_content` across the tree (for example under Background/Grid) plus any controller
    /// descendants under the content node itself. Each removed subtree exits bottom-up first.
    /// Used on successful content reload before the script lifecycle reruns.
    pub fn remove_controllers_for_content(&self, owner_content: NodeId) -> usize {
        let mut removed = self.remove_controllers_owned_by_inner(owner_content, None);
        loop {
            let next = {
                let scene = self.0.borrow();
                if !scene.nodes.contains_key(&owner_content) {
                    None
                } else {
                    scene
                        .preorder_from(owner_content)
                        .into_iter()
                        .rev()
                        .find(|&id| {
                            id != owner_content
                                && scene.nodes.get(&id).is_some_and(|node| {
                                    matches!(node.state, NodeState::Controller(_))
                                })
                        })
                }
            };
            let Some(controller) = next else {
                break;
            };
            match self.detach_core(controller, Some(controller)) {
                Ok(_) => removed += 1,
                Err(SceneError::MissingNode(_)) => continue,
                Err(_) => break,
            }
        }
        removed
    }

    /// Remove all `Element` nodes owned by `owner_content` across the tree, exiting each
    /// bottom-up first (reverse pre-order, deepest/last first). Returns how many element nodes
    /// were removed.
    pub fn remove_elements_owned_by(&self, owner_content: NodeId) -> usize {
        self.remove_elements_owned_by_inner(owner_content, None)
    }

    /// Remove owned `Element` nodes for a content node across the tree (unmount/reload
    /// cleanup). Each removed subtree exits bottom-up first.
    pub fn remove_elements_for_content(&self, owner_content: NodeId) -> usize {
        self.remove_elements_owned_by_inner(owner_content, None)
    }

    /// Remove only owned `Element` nodes in `allowed` across the tree bottom-up (used to
    /// remove one generation while preserving another generation's elements).
    pub fn remove_elements_owned_by_in(&self, owner_content: NodeId, allowed: &[NodeId]) -> usize {
        let allowed: HashSet<NodeId> = allowed.iter().copied().collect();
        if allowed.is_empty() {
            return 0;
        }
        let mut removed = 0;
        loop {
            let next = {
                let scene = self.0.borrow();
                scene.preorder_all().into_iter().rev().find(|id| {
                    allowed.contains(id)
                        && scene.nodes.get(id).is_some_and(|node| {
                            matches!(
                                &node.state,
                                NodeState::Element(state) if state.owner_content == owner_content
                            )
                        })
                })
            };
            let Some(element) = next else {
                break;
            };
            match self.detach_core(element, Some(element)) {
                Ok(_) => removed += 1,
                Err(SceneError::MissingNode(_)) => continue,
                Err(_) => break,
            }
        }
        removed
    }

    fn remove_elements_owned_by_inner(
        &self,
        owner_content: NodeId,
        exclude: Option<NodeId>,
    ) -> usize {
        let mut removed = 0;
        loop {
            let next = {
                let scene = self.0.borrow();
                let mut found = None;
                for id in scene.preorder_all().into_iter().rev() {
                    if Some(id) == exclude {
                        continue;
                    }
                    let owned = scene.nodes.get(&id).is_some_and(|node| {
                        matches!(&node.state, NodeState::Element(state) if state.owner_content == owner_content)
                    });
                    if owned {
                        found = Some(id);
                        break;
                    }
                }
                found
            };
            let Some(element) = next else {
                break;
            };
            match self.detach_core(element, Some(element)) {
                Ok(_) => removed += 1,
                Err(SceneError::MissingNode(_)) => continue,
                Err(_) => break,
            }
        }
        removed
    }

    fn remove_controllers_owned_by_inner(
        &self,
        owner_content: NodeId,
        exclude: Option<NodeId>,
    ) -> usize {
        let mut removed = 0;
        loop {
            let next = {
                let scene = self.0.borrow();
                let mut found = None;
                for id in scene.preorder_all().into_iter().rev() {
                    if Some(id) == exclude {
                        continue;
                    }
                    let owned = scene.nodes.get(&id).is_some_and(|node| {
                        matches!(&node.state, NodeState::Controller(state) if state.owner_content == Some(owner_content))
                    });
                    if owned {
                        found = Some(id);
                        break;
                    }
                }
                found
            };
            let Some(controller) = next else {
                break;
            };
            match self.detach_core(controller, Some(controller)) {
                Ok(_) => removed += 1,
                Err(SceneError::MissingNode(_)) => continue,
                Err(_) => break,
            }
        }
        removed
    }

    fn detach_core(
        &self,
        id: NodeId,
        exclude: Option<NodeId>,
    ) -> Result<Option<Rc<ContentUnit>>, SceneError> {
        let initial_preorder = {
            let scene = self.0.borrow();
            if id == scene.root_id() {
                return Err(SceneError::CannotDetachRoot);
            }
            if !scene.nodes.contains_key(&id) {
                return Err(SceneError::MissingNode(id));
            }
            scene.preorder_from(id)
        };
        let content_ids: Vec<NodeId> = {
            let scene = self.0.borrow();
            initial_preorder
                .iter()
                .copied()
                .filter(|node_id| {
                    scene
                        .nodes
                        .get(node_id)
                        .is_some_and(|node| matches!(node.state, NodeState::Content(_)))
                })
                .collect()
        };
        for content_id in content_ids {
            self.remove_elements_owned_by_inner(content_id, exclude.or(Some(id)));
            self.remove_controllers_owned_by_inner(content_id, exclude.or(Some(id)));
        }
        let preorder = {
            let scene = self.0.borrow();
            if !scene.nodes.contains_key(&id) {
                return Ok(None);
            }
            scene.preorder_from(id)
        };
        self.exit_subtree(&preorder);
        let (removed, removed_element_runtimes) = {
            let mut guard = self.0.borrow_mut();
            let scene = &mut *guard;
            scene.remove_subtree_nodes(&preorder)
        };
        for (element, runtime) in removed_element_runtimes {
            runtime.on_element_removed(element);
        }
        Ok(removed)
    }

    /// Per-frame top-down (pre-order) node poll. `Content` nodes advance due script tasks/
    /// timers and reconcile framework error-card reloads; `Controller` nodes queue `poll`
    /// events (with their owner content id and snapshot) for the later script dispatch layer;
    /// native nodes are no-ops. Idle content scripts never enter their VM. Returns whether a
    /// content script changed rendered state.
    pub fn poll(&self, now: f64, tx: &mut Tx) -> bool {
        let order = {
            let scene = self.0.borrow();
            scene.preorder_all()
        };
        let mut changed = false;
        for id in order {
            let content = {
                let mut guard = self.0.borrow_mut();
                let scene = &mut *guard;
                let revision = scene.revision;
                let Some(node) = scene.nodes.get_mut(&id) else {
                    continue;
                };
                let mut poll_event: Option<(Option<NodeId>, NodeId)> = None;
                let content = match &node.state {
                    NodeState::Content(state) => Some(Rc::clone(&state.unit)),
                    NodeState::Controller(controller) => {
                        poll_event = Some((controller.owner_content, id));
                        None
                    }
                    NodeState::Element(element) => {
                        if !element.runtime.logic_paused {
                            poll_event = Some((Some(element.owner_content), id));
                        }
                        None
                    }
                    _ => None,
                };
                if let Some((owner_content, controller)) = poll_event {
                    let snapshot = node.cached_snapshot(revision);
                    scene.controller_events.push(ControllerEvent {
                        phase: LifecyclePhase::Poll,
                        owner_content,
                        controller,
                        snapshot,
                    });
                }
                content
            };
            if let Some(unit) = content
                && unit.poll_script(now, tx)
            {
                changed = true;
            }
        }
        changed
    }

    fn enter_subtree(&self, preorder: &[NodeId]) {
        for &id in preorder {
            self.enter_phase(id);
        }
    }

    fn ready_subtree(&self, preorder: &[NodeId]) {
        for &id in preorder.iter().rev() {
            self.ready_phase(id);
        }
    }

    fn exit_subtree(&self, preorder: &[NodeId]) {
        for &id in preorder.iter().rev() {
            self.exit_phase(id);
        }
    }

    fn enter_phase(&self, id: NodeId) {
        let mut content: Option<Rc<ContentUnit>> = None;
        {
            let mut guard = self.0.borrow_mut();
            let scene = &mut *guard;
            let revision = scene.revision;
            let Some(node) = scene.nodes.get_mut(&id) else {
                return;
            };
            if node.lifecycle.entered {
                return;
            }
            node.lifecycle.entered = true;
            node.lifecycle.ready = false;
            let kind = node.state.kind();
            let controller_owner = match &node.state {
                NodeState::Controller(state) => Some(state.owner_content),
                NodeState::Element(state) => Some(Some(state.owner_content)),
                _ => None,
            };
            let controller = controller_owner
                .map(|owner_content| (owner_content, node.cached_snapshot(revision)));
            if let NodeState::Content(state) = &node.state {
                content = Some(Rc::clone(&state.unit));
            }
            scene.lifecycle_trace.push(LifecycleEvent {
                node: id,
                kind,
                phase: LifecyclePhase::Enter,
            });
            if let Some((owner_content, snapshot)) = controller {
                scene.controller_events.push(ControllerEvent {
                    phase: LifecyclePhase::Enter,
                    owner_content,
                    controller: id,
                    snapshot,
                });
            }
        }
        if let Some(unit) = content {
            unit.enter_node();
        }
        self.element_lifecycle_hook(id, 0);
    }

    fn ready_phase(&self, id: NodeId) {
        let mut content: Option<Rc<ContentUnit>> = None;
        {
            let mut guard = self.0.borrow_mut();
            let scene = &mut *guard;
            let revision = scene.revision;
            let Some(node) = scene.nodes.get_mut(&id) else {
                return;
            };
            if !node.lifecycle.entered || node.lifecycle.ready {
                return;
            }
            node.lifecycle.ready = true;
            let kind = node.state.kind();
            let controller_owner = match &node.state {
                NodeState::Controller(state) => Some(state.owner_content),
                NodeState::Element(state) => Some(Some(state.owner_content)),
                _ => None,
            };
            let controller = controller_owner
                .map(|owner_content| (owner_content, node.cached_snapshot(revision)));
            if let NodeState::Content(state) = &node.state {
                content = Some(Rc::clone(&state.unit));
            }
            scene.lifecycle_trace.push(LifecycleEvent {
                node: id,
                kind,
                phase: LifecyclePhase::Ready,
            });
            if let Some((owner_content, snapshot)) = controller {
                scene.controller_events.push(ControllerEvent {
                    phase: LifecyclePhase::Ready,
                    owner_content,
                    controller: id,
                    snapshot,
                });
            }
        }
        if let Some(unit) = content {
            unit.ready_node();
        }
        self.element_lifecycle_hook(id, 1);
    }

    fn exit_phase(&self, id: NodeId) {
        let mut content: Option<Rc<ContentUnit>> = None;
        {
            let mut guard = self.0.borrow_mut();
            let scene = &mut *guard;
            let revision = scene.revision;
            let Some(node) = scene.nodes.get_mut(&id) else {
                return;
            };
            if !node.lifecycle.entered && !node.lifecycle.ready {
                return;
            }
            node.lifecycle.entered = false;
            node.lifecycle.ready = false;
            let kind = node.state.kind();
            let controller_owner = match &node.state {
                NodeState::Controller(state) => Some(state.owner_content),
                NodeState::Element(state) => Some(Some(state.owner_content)),
                _ => None,
            };
            let controller = controller_owner
                .map(|owner_content| (owner_content, node.cached_snapshot(revision)));
            if let NodeState::Content(state) = &node.state {
                content = Some(Rc::clone(&state.unit));
            }
            scene.lifecycle_trace.push(LifecycleEvent {
                node: id,
                kind,
                phase: LifecyclePhase::Exit,
            });
            if let Some((owner_content, snapshot)) = controller {
                scene.controller_events.push(ControllerEvent {
                    phase: LifecyclePhase::Exit,
                    owner_content,
                    controller: id,
                    snapshot,
                });
            }
        }
        if let Some(unit) = content {
            unit.exit_node();
        }
        self.element_lifecycle_hook(id, 2);
    }

    fn element_owner_unit(&self, id: NodeId) -> Option<Rc<ContentUnit>> {
        let guard = self.0.borrow();
        let scene = &*guard;
        let node = scene.nodes.get(&id)?;
        let NodeState::Element(state) = &node.state else {
            return None;
        };
        let owner = scene.nodes.get(&state.owner_content)?;
        let NodeState::Content(content) = &owner.state else {
            return None;
        };
        Some(Rc::clone(&content.unit))
    }

    fn element_lifecycle_hook(&self, id: NodeId, phase: u8) {
        let Some(unit) = self.element_owner_unit(id) else {
            return;
        };
        let runtime = unit.node_runtime();
        let content_runtime = unit.content_runtime();
        match phase {
            0 => runtime.on_element_enter(id, &content_runtime),
            1 => runtime.on_element_ready(id, &content_runtime),
            _ => runtime.on_element_exit(id, &content_runtime),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restore_control_states_bumps_revision_and_invalidates_cached_snapshots() {
        let mut scene = RootScene::new(WorldId(1));
        let background = scene.background_id();
        let grid = scene.grid_id();
        let revision = scene.revision();
        let bg_before = scene
            .nodes
            .get_mut(&background)
            .unwrap()
            .cached_snapshot(revision);
        let grid_before = scene
            .nodes
            .get_mut(&grid)
            .unwrap()
            .cached_snapshot(revision);

        let (background_state, grid_state) = scene.control_states();
        assert!(!scene.restore_control_states(background_state, grid_state));
        assert_eq!(scene.revision(), revision);
        let bg_same = scene
            .nodes
            .get_mut(&background)
            .unwrap()
            .cached_snapshot(revision);
        assert!(Rc::ptr_eq(&bg_before, &bg_same));

        let new_background = BackgroundState {
            color: Some(Color {
                r: 0.1,
                g: 0.2,
                b: 0.3,
                a: 1.0,
            }),
        };
        let new_grid = GridState {
            visible: false,
            minor_color: Some(Color {
                r: 0.4,
                g: 0.5,
                b: 0.6,
                a: 1.0,
            }),
            major_color: None,
        };
        assert!(scene.restore_control_states(new_background, new_grid));
        assert!(scene.revision() > revision);
        let next_revision = scene.revision();
        let bg_after = scene
            .nodes
            .get_mut(&background)
            .unwrap()
            .cached_snapshot(next_revision);
        let grid_after = scene
            .nodes
            .get_mut(&grid)
            .unwrap()
            .cached_snapshot(next_revision);
        assert!(!Rc::ptr_eq(&bg_before, &bg_after));
        assert!(!Rc::ptr_eq(&grid_before, &grid_after));
        assert_eq!(
            bg_after.state,
            NodeStateSnapshot::Background {
                color: Some(Color {
                    r: 0.1,
                    g: 0.2,
                    b: 0.3,
                    a: 1.0,
                }),
            }
        );
        assert_eq!(
            grid_after.state,
            NodeStateSnapshot::Grid {
                visible: false,
                minor_color: Some(Color {
                    r: 0.4,
                    g: 0.5,
                    b: 0.6,
                    a: 1.0,
                }),
                major_color: None,
            }
        );

        // Restoring unchanged states returns false without bumping or invalidating the cache.
        assert!(!scene.restore_control_states(new_background, new_grid));
        assert_eq!(scene.revision(), next_revision);
        let bg_again = scene
            .nodes
            .get_mut(&background)
            .unwrap()
            .cached_snapshot(next_revision);
        assert!(Rc::ptr_eq(&bg_after, &bg_again));
    }

    #[test]
    fn cached_snapshot_keys_on_revision_and_lifecycle_bits() {
        let mut scene = RootScene::new(WorldId(1));
        let background = scene.background_id();
        let revision = scene.revision();
        let initial = scene
            .nodes
            .get_mut(&background)
            .unwrap()
            .cached_snapshot(revision);
        assert!(!initial.lifecycle.entered && !initial.lifecycle.ready);

        // Lifecycle transitions change the key without bumping the scene revision.
        {
            let node = scene.nodes.get_mut(&background).unwrap();
            node.lifecycle.entered = true;
            node.lifecycle.ready = false;
        }
        let entered = scene
            .nodes
            .get_mut(&background)
            .unwrap()
            .cached_snapshot(revision);
        assert_eq!(scene.revision(), revision);
        assert!(!Rc::ptr_eq(&initial, &entered));
        assert!(entered.lifecycle.entered && !entered.lifecycle.ready);

        {
            let node = scene.nodes.get_mut(&background).unwrap();
            node.lifecycle.ready = true;
        }
        let ready = scene
            .nodes
            .get_mut(&background)
            .unwrap()
            .cached_snapshot(revision);
        assert!(!Rc::ptr_eq(&entered, &ready));
        assert!(ready.lifecycle.entered && ready.lifecycle.ready);

        // A revision bump invalidates even when visible fields are unchanged.
        scene.bump_revision();
        let bumped_revision = scene.revision();
        let after_bump = scene
            .nodes
            .get_mut(&background)
            .unwrap()
            .cached_snapshot(bumped_revision);
        assert!(!Rc::ptr_eq(&ready, &after_bump));
        assert_eq!(*after_bump, *ready);
    }
}
