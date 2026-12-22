//! Host-owned input/tool layer for the 2D workspace.
//!
//! The tool layer is a host-owned controller above the scene/viewport. It is **not** a scene
//! node and is independent of node lifecycle. Tools are behaviors/controllers (built-in native
//! tools plus scripted tools registered from mounted content through `@app/tools`) that read
//! host state and issue camera/session commands.
//!
//! Built-in native tools (all active by default, no catalog):
//!
//! - `navigation` (`ToolId(1)`): wheel and magnify input. Wheel dispatch runs optional direct
//!   input hook units first and the native default policy only when no hook consumes the event;
//!   magnify applies the native zoom factor. Inactive navigation runs hooks only (no native
//!   fallback and no duplicate policy).
//! - `middle-pan` (`ToolId(2)`): mouse middle-button hold-drag panning. On drag Down the tool
//!   captures the start camera center in `EditorSession::capture` (`CaptureKind::Pan`); Move/Up
//!   route to the captured tool even if tool/session state changes; cancelled drags restore the
//!   start center and Up flushes coalesced persistence.
//! - `hold-menu` (`ToolId(3)`): stationary primary mouse hold opens the host placeholder menu
//!   at the pointer world point. The menu is host editor UI rendered above the scene in screen
//!   space from its world-space rect, not a scene node.
//!
//! Session state (`EditorSession`) holds the selected `active_tool` (defaults to
//! `Some(NAVIGATION_TOOL)`), `selected_node`, `focused_node` (node ids validated through the
//! `RootScene` when set through host APIs), and `capture` (tool id + capture kind, with the
//! pan start center for native pan captures).
//!
//! The placeholder menu opens with the earlier M1 world-space placement rules: a
//! screen-constant 190x84 pt rect at the open zoom divided by zoom, offset +12 pt from the
//! pointer, an 8 pt margin clamped inside the camera's visible world (centered when larger than
//! the visible bounds). The world rect stays fixed across later pan/zoom; the view maps it
//! through the current `ViewTransform` to screen space so the menu stays world-anchored and
//! hit-tests correctly. It renders two generic items (`Placeholder item 1`/`Placeholder item
//! 2`) with Rune theme styling (no config keys interpreted). Item clicks log the generic host
//! action `tool:menu:item1`/`tool:menu:item2` and close the menu; container padding clicks
//! keep it open; a primary mouse press outside the menu closes it.

use std::cell::RefCell;
use std::collections::HashSet;
use std::fmt;
use std::rc::Rc;

use crate::camera::CameraHandle;
use crate::config::LogBuffer;
use crate::scene::{NodeId, SceneHandle};
use crate::viewport::{Rect, ViewTransform};

/// Stable id of a tool. Built-in native tools use fixed ids; later scripted tools get new ids.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ToolId(pub u64);

impl ToolId {
    pub const fn get(self) -> u64 {
        self.0
    }
}

impl fmt::Display for ToolId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "tool#{}", self.0)
    }
}

/// Built-in navigation tool (wheel + magnify).
pub const NAVIGATION_TOOL: ToolId = ToolId(1);
/// Built-in middle-button pan tool.
pub const MIDDLE_PAN_TOOL: ToolId = ToolId(2);
/// Built-in hold-left menu tool.
pub const HOLD_MENU_TOOL: ToolId = ToolId(3);

/// Name of the built-in navigation tool.
pub const NAVIGATION_TOOL_NAME: &str = "navigation";
/// Name of the built-in middle-button pan tool.
pub const MIDDLE_PAN_TOOL_NAME: &str = "middle-pan";
/// Name of the built-in hold-left menu tool.
pub const HOLD_MENU_TOOL_NAME: &str = "hold-menu";

/// Default editor session active-tool selection (the base navigation tool).
pub const DEFAULT_ACTIVE_TOOL: Option<ToolId> = Some(NAVIGATION_TOOL);

/// Stable key of the host placeholder menu container element.
pub const MENU_KEY: &str = "editor.menu";
/// Stable key of the first host menu item element.
pub const MENU_ITEM1_KEY: &str = "editor.menu.item1";
/// Stable key of the second host menu item element.
pub const MENU_ITEM2_KEY: &str = "editor.menu.item2";

/// Generic host log line for clicking the first menu item.
pub const MENU_ITEM1_ACTION: &str = "tool:menu:item1";
/// Generic host log line for clicking the second menu item.
pub const MENU_ITEM2_ACTION: &str = "tool:menu:item2";

/// Generic labels of the two host placeholder menu items.
pub const MENU_ITEM_LABELS: [&str; 2] = ["Placeholder item 1", "Placeholder item 2"];
/// Generic accessible label of the host menu container.
pub const MENU_CONTAINER_LABEL: &str = "Tool menu";

/// Menu width in screen points at open zoom.
pub const MENU_WIDTH_PT: f32 = 190.0;
/// Menu height in screen points at open zoom.
pub const MENU_HEIGHT_PT: f32 = 84.0;
/// Menu inner padding in screen points at open zoom.
pub const MENU_PADDING_PT: f32 = 8.0;
/// Gap between menu items in screen points at open zoom.
pub const MENU_ITEM_GAP_PT: f32 = 6.0;
/// Menu item height in screen points at open zoom.
pub const MENU_ITEM_HEIGHT_PT: f32 =
    (MENU_HEIGHT_PT - 2.0 * MENU_PADDING_PT - MENU_ITEM_GAP_PT) / 2.0;
/// Margin from the visible world edge in screen points at open zoom.
pub const MENU_MARGIN_PT: f32 = 8.0;
/// Pointer offset in screen points at open zoom.
pub const MENU_OFFSET_PT: f32 = 12.0;
/// Menu corner radius in screen points at open zoom.
pub const MENU_RADIUS_PT: f32 = 8.0;
/// Menu item corner radius in screen points at open zoom.
pub const MENU_ITEM_RADIUS_PT: f32 = 6.0;
/// Menu border width in screen points at open zoom.
pub const MENU_BORDER_PT: f32 = 1.0;
/// Menu text size in screen points at open zoom.
pub const MENU_TEXT_PT: f32 = 13.0;

/// Built-in native tool kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NativeTool {
    Navigation,
    MiddlePan,
    HoldMenu,
}

impl NativeTool {
    pub const fn id(self) -> ToolId {
        match self {
            Self::Navigation => NAVIGATION_TOOL,
            Self::MiddlePan => MIDDLE_PAN_TOOL,
            Self::HoldMenu => HOLD_MENU_TOOL,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Navigation => NAVIGATION_TOOL_NAME,
            Self::MiddlePan => MIDDLE_PAN_TOOL_NAME,
            Self::HoldMenu => HOLD_MENU_TOOL_NAME,
        }
    }
}

/// Plain descriptor of one registered tool (id, name, active enabled flag, and scripted
/// ownership metadata). Native tools have `scripted == false` and `None` owner/handler.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolDescriptor {
    pub id: ToolId,
    pub name: String,
    pub active: bool,
    pub scripted: bool,
    pub owner: Option<NodeId>,
    pub handler: Option<String>,
}

/// Owned scripted tool metadata used by the input dispatchers (never a raw script handle).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ScriptedToolInfo {
    pub id: ToolId,
    pub name: String,
    pub owner: NodeId,
    pub handler: String,
    pub generation: u64,
}

/// Error returned by tool/session operations. Rejected operations never mutate state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToolError {
    UnknownTool(ToolId),
    UnknownToolName(String),
    MissingNode(NodeId),
    InvalidToolName(String),
    DuplicateToolName(String),
    InvalidToolHandler,
}

impl fmt::Display for ToolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownTool(id) => write!(f, "unknown tool {id}"),
            Self::UnknownToolName(name) => write!(f, "unknown tool {name:?}"),
            Self::MissingNode(id) => write!(f, "tool session node {id} does not exist"),
            Self::InvalidToolName(name) => write!(f, "invalid tool name {name:?}"),
            Self::DuplicateToolName(name) => write!(f, "duplicate tool name {name:?}"),
            Self::InvalidToolHandler => f.write_str("tool handler export name must be non-empty"),
        }
    }
}

impl std::error::Error for ToolError {}

/// Kind of input capture held by a tool.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptureKind {
    /// Native middle-button pan drag (carries the Down camera center).
    Pan,
    /// Generic tool drag capture reserved for scripted tools.
    ToolDrag,
}

/// Input capture owned by the tool layer during a drag.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InputCapture {
    pub tool: ToolId,
    pub kind: CaptureKind,
    /// Camera center captured on Down for `CaptureKind::Pan`.
    pub start_center: Option<[f32; 2]>,
}

impl InputCapture {
    pub fn pan(tool: ToolId, start_center: [f32; 2]) -> Self {
        Self {
            tool,
            kind: CaptureKind::Pan,
            start_center: Some(start_center),
        }
    }

    pub fn tool_drag(tool: ToolId) -> Self {
        Self {
            tool,
            kind: CaptureKind::ToolDrag,
            start_center: None,
        }
    }
}

/// Editor session state: active tool selection, selected/focused node ids, and input capture.
#[derive(Clone, Debug, PartialEq)]
pub struct EditorSession {
    pub active_tool: Option<ToolId>,
    pub selected_node: Option<NodeId>,
    pub focused_node: Option<NodeId>,
    pub capture: Option<InputCapture>,
}

impl Default for EditorSession {
    fn default() -> Self {
        Self {
            active_tool: DEFAULT_ACTIVE_TOOL,
            selected_node: None,
            focused_node: None,
            capture: None,
        }
    }
}

/// Open placeholder menu state: pointer world anchor, world-space rect computed at open, and
/// the open zoom used to keep screen-constant sizing at open and world-anchored scaling after.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MenuState {
    pub anchor_world: [f32; 2],
    pub rect: Rect,
    pub open_zoom: f32,
}

/// Menu geometry in viewport/screen points for the current camera transform.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MenuScreenLayout {
    /// Menu container rect in viewport coordinates.
    pub rect: Rect,
    /// Item rects in viewport coordinates (item 1, item 2).
    pub items: [Rect; 2],
    pub padding: f32,
    pub gap: f32,
    pub radius: f32,
    pub item_radius: f32,
    pub border_width: f32,
    pub text_size: f32,
}

/// Compute the world-space menu rect for a pointer world anchor with the M1 placement rules:
/// screen-constant 190x84 pt at the open zoom divided by zoom, +12 pt offset, 8 pt margin clamp
/// inside the visible world, centered along an axis when larger than the available range.
pub fn menu_world_rect(anchor_world: [f32; 2], transform: &ViewTransform) -> Rect {
    let zoom = transform.zoom();
    let w = MENU_WIDTH_PT / zoom;
    let h = MENU_HEIGHT_PT / zoom;
    let margin = MENU_MARGIN_PT / zoom;
    let offset = MENU_OFFSET_PT / zoom;
    let visible = transform.visible_world_rect(0.0);

    let mut left = anchor_world[0] + offset;
    let mut top = anchor_world[1] + offset;
    let min_left = visible.x + margin;
    let max_left = visible.x + visible.width - margin - w;
    if min_left > max_left {
        left = visible.x + (visible.width - w) / 2.0;
    } else {
        left = left.clamp(min_left, max_left);
    }
    let min_top = visible.y + margin;
    let max_top = visible.y + visible.height - margin - h;
    if min_top > max_top {
        top = visible.y + (visible.height - h) / 2.0;
    } else {
        top = top.clamp(min_top, max_top);
    }
    Rect::new(left, top, w, h)
}

impl MenuState {
    /// Menu geometry in screen/viewport points for `transform`. The world rect stays fixed;
    /// position and size follow the current camera so the menu stays world-anchored, and the
    /// open-zoom-derived spacing/radii/text scale proportionally with the camera zoom.
    pub fn screen_layout(&self, transform: &ViewTransform) -> MenuScreenLayout {
        let tl = transform.world_to_viewport([self.rect.x, self.rect.y]);
        let br = transform.world_to_viewport([
            self.rect.x + self.rect.width,
            self.rect.y + self.rect.height,
        ]);
        let x = tl[0];
        let y = tl[1];
        let width = (br[0] - tl[0]).max(0.0);
        let height = (br[1] - tl[1]).max(0.0);
        let scale = if self.open_zoom.is_finite() && self.open_zoom > 0.0 {
            transform.zoom() / self.open_zoom
        } else {
            1.0
        };
        let padding = MENU_PADDING_PT * scale;
        let gap = MENU_ITEM_GAP_PT * scale;
        let item_height = MENU_ITEM_HEIGHT_PT * scale;
        let item_width = (width - 2.0 * padding).max(0.0);
        let item_x = x + padding;
        let item1_y = y + padding;
        let item2_y = item1_y + item_height + gap;
        MenuScreenLayout {
            rect: Rect::new(x, y, width, height),
            items: [
                Rect::new(item_x, item1_y, item_width, item_height),
                Rect::new(item_x, item2_y, item_width, item_height),
            ],
            padding,
            gap,
            radius: MENU_RADIUS_PT * scale,
            item_radius: MENU_ITEM_RADIUS_PT * scale,
            border_width: MENU_BORDER_PT * scale,
            text_size: MENU_TEXT_PT * scale,
        }
    }
}

enum ToolSource {
    Native(NativeTool),
    Scripted {
        owner: NodeId,
        handler: String,
        generation: u64,
    },
}

struct ToolEntry {
    id: ToolId,
    name: String,
    source: ToolSource,
    active: bool,
}

impl ToolEntry {
    fn descriptor(&self) -> ToolDescriptor {
        match &self.source {
            ToolSource::Native(_) => ToolDescriptor {
                id: self.id,
                name: self.name.clone(),
                active: self.active,
                scripted: false,
                owner: None,
                handler: None,
            },
            ToolSource::Scripted { owner, handler, .. } => ToolDescriptor {
                id: self.id,
                name: self.name.clone(),
                active: self.active,
                scripted: true,
                owner: Some(*owner),
                handler: Some(handler.clone()),
            },
        }
    }

    fn scripted_info(&self) -> Option<ScriptedToolInfo> {
        match &self.source {
            ToolSource::Native(_) => None,
            ToolSource::Scripted {
                owner,
                handler,
                generation,
            } => Some(ScriptedToolInfo {
                id: self.id,
                name: self.name.clone(),
                owner: *owner,
                handler: handler.clone(),
                generation: *generation,
            }),
        }
    }
}

struct ToolLayerData {
    tools: Vec<ToolEntry>,
    next_tool_id: u64,
    session: EditorSession,
    menu: Option<MenuState>,
    logs: LogBuffer,
    scripted_diagnostics: HashSet<(ToolId, String)>,
    revision: u64,
}

/// Shareable handle to the host-owned tool layer and editor session.
///
/// `State` owns one clone; the view and tests share it. Tools are behaviors/controllers, not
/// scene nodes.
#[derive(Clone)]
pub struct ToolLayer(Rc<RefCell<ToolLayerData>>);

impl fmt::Debug for ToolLayer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let data = self.0.borrow();
        f.debug_struct("ToolLayer")
            .field(
                "tools",
                &data
                    .tools
                    .iter()
                    .map(|t| (t.id, t.name.as_str(), t.active))
                    .collect::<Vec<_>>(),
            )
            .field("session", &data.session)
            .field("menu", &data.menu)
            .finish()
    }
}

impl ToolLayer {
    /// Create the tool layer with the built-in native tools (all active by default) and the
    /// default session (`active_tool = Some(navigation)`, no selection/focus/capture).
    pub fn new(logs: LogBuffer) -> Self {
        let tools = vec![
            ToolEntry {
                id: NAVIGATION_TOOL,
                name: NAVIGATION_TOOL_NAME.to_owned(),
                source: ToolSource::Native(NativeTool::Navigation),
                active: true,
            },
            ToolEntry {
                id: MIDDLE_PAN_TOOL,
                name: MIDDLE_PAN_TOOL_NAME.to_owned(),
                source: ToolSource::Native(NativeTool::MiddlePan),
                active: true,
            },
            ToolEntry {
                id: HOLD_MENU_TOOL,
                name: HOLD_MENU_TOOL_NAME.to_owned(),
                source: ToolSource::Native(NativeTool::HoldMenu),
                active: true,
            },
        ];
        Self(Rc::new(RefCell::new(ToolLayerData {
            tools,
            next_tool_id: 4,
            session: EditorSession::default(),
            menu: None,
            logs,
            scripted_diagnostics: HashSet::new(),
            revision: 1,
        })))
    }

    /// Plain descriptors of all registered tools in registration order.
    pub fn list(&self) -> Vec<ToolDescriptor> {
        self.0
            .borrow()
            .tools
            .iter()
            .map(ToolEntry::descriptor)
            .collect()
    }

    /// Look up a registered tool descriptor by id.
    pub fn tool(&self, id: ToolId) -> Option<ToolDescriptor> {
        self.0
            .borrow()
            .tools
            .iter()
            .find(|entry| entry.id == id)
            .map(ToolEntry::descriptor)
    }

    /// Look up a registered tool descriptor by name.
    pub fn tool_by_name(&self, name: &str) -> Option<ToolDescriptor> {
        self.0
            .borrow()
            .tools
            .iter()
            .find(|entry| entry.name == name)
            .map(ToolEntry::descriptor)
    }

    /// Whether a built-in native tool is currently enabled (active flag).
    pub(crate) fn native_active(&self, native: NativeTool) -> bool {
        self.0.borrow().tools.iter().any(|entry| {
            matches!(&entry.source, ToolSource::Native(kind) if *kind == native) && entry.active
        })
    }

    /// Register a scripted tool owned by `owner`. Names must be non-empty, unique, and within
    /// the length limit; the handler export must be non-empty. Scripted tools are active by
    /// default and receive monotonically allocated ids (never reused after removal).
    pub fn register_scripted_tool(
        &self,
        owner: NodeId,
        generation: u64,
        name: &str,
        handler: &str,
    ) -> Result<ToolId, ToolError> {
        let trimmed = name.trim();
        if trimmed.is_empty()
            || trimmed.chars().count() > 64
            || trimmed.chars().any(char::is_control)
        {
            return Err(ToolError::InvalidToolName(name.to_owned()));
        }
        let trimmed_handler = handler.trim();
        if trimmed_handler.is_empty()
            || trimmed_handler.chars().count() > 128
            || trimmed_handler.chars().any(char::is_control)
        {
            return Err(ToolError::InvalidToolHandler);
        }
        let mut data = self.0.borrow_mut();
        let duplicate = data.tools.iter().any(|entry| {
            if entry.name != trimmed {
                return false;
            }
            match &entry.source {
                ToolSource::Native(_) => true,
                ToolSource::Scripted {
                    owner: existing_owner,
                    generation: existing_generation,
                    ..
                } => !(*existing_owner == owner && *existing_generation != generation),
            }
        });
        if duplicate {
            return Err(ToolError::DuplicateToolName(trimmed.to_owned()));
        }
        let id = ToolId(data.next_tool_id);
        data.next_tool_id = data.next_tool_id.saturating_add(1);
        data.tools.push(ToolEntry {
            id,
            name: trimmed.to_owned(),
            source: ToolSource::Scripted {
                owner,
                handler: trimmed_handler.to_owned(),
                generation,
            },
            active: true,
        });
        Self::bump(&mut data);
        Ok(id)
    }

    /// Active scripted tools owned by `owner` created by `generation` in registration order.
    pub(crate) fn active_scripted_tools_for(
        &self,
        owner: NodeId,
        generation: u64,
    ) -> Vec<ScriptedToolInfo> {
        self.0
            .borrow()
            .tools
            .iter()
            .filter(|entry| entry.active)
            .filter_map(ToolEntry::scripted_info)
            .filter(|tool| tool.owner == owner && tool.generation == generation)
            .collect()
    }

    /// Tool descriptors visible to `owner`'s `generation` (native tools plus that generation's
    /// scripted tools; old-generation scripted tools are hidden during candidate evaluation).
    pub(crate) fn visible_descriptors(
        &self,
        owner: NodeId,
        generation: u64,
    ) -> Vec<ToolDescriptor> {
        self.0
            .borrow()
            .tools
            .iter()
            .filter(|entry| match &entry.source {
                ToolSource::Native(_) => true,
                ToolSource::Scripted {
                    owner: existing_owner,
                    generation: existing_generation,
                    ..
                } => *existing_owner == owner && *existing_generation == generation,
            })
            .map(ToolEntry::descriptor)
            .collect()
    }

    /// Session snapshot filtered for `owner`'s `generation`: hidden old-generation active-tool
    /// and capture references fall back/clear so candidate reads never leak stale ids.
    pub(crate) fn session_for_generation(
        &self,
        owner: NodeId,
        generation: u64,
        active_fallback: Option<ToolId>,
    ) -> EditorSession {
        let data = self.0.borrow();
        let visible = |id: ToolId| {
            data.tools.iter().any(|entry| {
                entry.id == id
                    && match &entry.source {
                        ToolSource::Native(_) => true,
                        ToolSource::Scripted {
                            owner: existing_owner,
                            generation: existing_generation,
                            ..
                        } => *existing_owner == owner && *existing_generation == generation,
                    }
            })
        };
        let mut session = data.session.clone();
        if let Some(active) = session.active_tool
            && !visible(active)
        {
            session.active_tool = active_fallback.filter(|id| visible(*id));
        }
        if let Some(capture) = session.capture
            && !visible(capture.tool)
        {
            session.capture = None;
        }
        session
    }

    /// Restore a previously captured session snapshot (candidate rollback).
    pub(crate) fn restore_session(&self, session: EditorSession) {
        let mut data = self.0.borrow_mut();
        if data.session != session {
            data.session = session;
            Self::bump(&mut data);
        }
    }

    /// Scripted tool metadata by id (regardless of its active flag, for captured drags).
    pub(crate) fn scripted_tool(&self, id: ToolId) -> Option<ScriptedToolInfo> {
        self.0
            .borrow()
            .tools
            .iter()
            .find(|entry| entry.id == id)
            .and_then(ToolEntry::scripted_info)
    }

    /// Remove all scripted tools owned by `owner` (never native tools). Clears session capture
    /// and active-tool selection if they referenced a removed tool. Returns removed count.
    pub fn remove_scripted_tools_owned_by(&self, owner: NodeId) -> usize {
        let mut data = self.0.borrow_mut();
        let removed: HashSet<ToolId> = data
            .tools
            .iter()
            .filter(|entry| {
                matches!(
                    &entry.source,
                    ToolSource::Scripted { owner: tool_owner, .. } if *tool_owner == owner
                )
            })
            .map(|entry| entry.id)
            .collect();
        Self::finish_removal(&mut data, &removed)
    }

    /// Remove scripted tools owned by `owner` created by `generation` (candidate rollback).
    pub(crate) fn remove_scripted_tools_by_generation(
        &self,
        owner: NodeId,
        generation: u64,
    ) -> usize {
        let mut data = self.0.borrow_mut();
        let removed: HashSet<ToolId> = data
            .tools
            .iter()
            .filter(|entry| {
                matches!(
                    &entry.source,
                    ToolSource::Scripted {
                        owner: tool_owner,
                        generation: tool_generation,
                        ..
                    } if *tool_owner == owner && *tool_generation == generation
                )
            })
            .map(|entry| entry.id)
            .collect();
        Self::finish_removal(&mut data, &removed)
    }

    /// Remove scripted tools owned by `owner` whose generation is not `keep_generation`
    /// (successful reload cleanup; keeps the candidate generation's tools).
    pub(crate) fn remove_scripted_tools_not_generation(
        &self,
        owner: NodeId,
        keep_generation: u64,
    ) -> usize {
        let mut data = self.0.borrow_mut();
        let removed: HashSet<ToolId> = data
            .tools
            .iter()
            .filter(|entry| {
                matches!(
                    &entry.source,
                    ToolSource::Scripted {
                        owner: tool_owner,
                        generation: tool_generation,
                        ..
                    } if *tool_owner == owner && *tool_generation != keep_generation
                )
            })
            .map(|entry| entry.id)
            .collect();
        Self::finish_removal(&mut data, &removed)
    }

    fn finish_removal(data: &mut ToolLayerData, removed: &HashSet<ToolId>) -> usize {
        if removed.is_empty() {
            return 0;
        }
        let before = data.tools.len();
        data.tools.retain(|entry| !removed.contains(&entry.id));
        let count = before - data.tools.len();
        if data
            .session
            .active_tool
            .is_some_and(|id| removed.contains(&id))
        {
            let fallback = DEFAULT_ACTIVE_TOOL.filter(|id| {
                !removed.contains(id) && data.tools.iter().any(|entry| entry.id == *id)
            });
            data.session.active_tool = fallback;
        }
        if data
            .session
            .capture
            .is_some_and(|capture| removed.contains(&capture.tool))
        {
            data.session.capture = None;
        }
        data.scripted_diagnostics
            .retain(|(tool, _)| !removed.contains(tool));
        Self::bump(data);
        count
    }

    /// Log a scripted tool handler diagnostic once per distinct message per tool.
    pub(crate) fn report_scripted_tool_error(&self, id: ToolId, message: &str) {
        let mut data = self.0.borrow_mut();
        let Some(name) = data
            .tools
            .iter()
            .find(|entry| entry.id == id)
            .map(|entry| entry.name.clone())
        else {
            return;
        };
        let key = (id, message.to_owned());
        if !data.scripted_diagnostics.insert(key) {
            return;
        }
        data.logs.borrow_mut().push(format!(
            "hippocompass-host: scripted tool {name} ({id}) handler error: {message}; treating as pass"
        ));
    }

    /// Forget logged diagnostics for `id` after a successful handler call.
    pub(crate) fn clear_scripted_tool_errors(&self, id: ToolId) {
        self.0
            .borrow_mut()
            .scripted_diagnostics
            .retain(|(tool, _)| *tool != id);
    }

    /// Monotonic host-visible revision bumped on every session/menu/tool change (used by
    /// `State::poll` to invalidate the view when the host mutates the tool layer directly).
    pub fn revision(&self) -> u64 {
        self.0.borrow().revision
    }

    fn bump(data: &mut ToolLayerData) {
        data.revision = data.revision.saturating_add(1);
    }

    /// Current editor session snapshot.
    pub fn session(&self) -> EditorSession {
        self.0.borrow().session.clone()
    }

    /// Current active-tool selection.
    pub fn active_tool(&self) -> Option<ToolId> {
        self.0.borrow().session.active_tool
    }

    /// Set (or clear with `None`) the session's active-tool selection. Unknown ids are rejected
    /// without mutating state.
    pub fn set_active_tool(&self, id: Option<ToolId>) -> Result<(), ToolError> {
        let mut data = self.0.borrow_mut();
        if let Some(id) = id
            && !data.tools.iter().any(|entry| entry.id == id)
        {
            return Err(ToolError::UnknownTool(id));
        }
        if data.session.active_tool != id {
            data.session.active_tool = id;
            Self::bump(&mut data);
        }
        Ok(())
    }

    /// Select a tool by name as the session's active tool.
    pub fn select_tool(&self, name: &str) -> Result<ToolDescriptor, ToolError> {
        let mut data = self.0.borrow_mut();
        let Some(entry) = data.tools.iter().find(|entry| entry.name == name) else {
            return Err(ToolError::UnknownToolName(name.to_owned()));
        };
        let descriptor = entry.descriptor();
        if data.session.active_tool != Some(entry.id) {
            data.session.active_tool = Some(entry.id);
            Self::bump(&mut data);
        }
        Ok(descriptor)
    }

    /// Enable or disable a tool. Returns whether the active flag changed.
    pub fn set_tool_active(&self, id: ToolId, active: bool) -> Result<bool, ToolError> {
        let mut data = self.0.borrow_mut();
        let Some(entry) = data.tools.iter_mut().find(|entry| entry.id == id) else {
            return Err(ToolError::UnknownTool(id));
        };
        let changed = entry.active != active;
        if changed {
            entry.active = active;
            Self::bump(&mut data);
        }
        Ok(changed)
    }

    /// Enable a tool by id.
    pub fn activate_tool(&self, id: ToolId) -> Result<bool, ToolError> {
        self.set_tool_active(id, true)
    }

    /// Disable a tool by id.
    pub fn deactivate_tool(&self, id: ToolId) -> Result<bool, ToolError> {
        self.set_tool_active(id, false)
    }

    /// Set or clear the selected node id; a non-`None` id must exist in `scene`.
    pub fn select_node(&self, scene: &SceneHandle, id: Option<NodeId>) -> Result<(), ToolError> {
        if let Some(id) = id
            && scene.node(id).is_none()
        {
            return Err(ToolError::MissingNode(id));
        }
        let mut data = self.0.borrow_mut();
        if data.session.selected_node != id {
            data.session.selected_node = id;
            Self::bump(&mut data);
        }
        Ok(())
    }

    /// Set or clear the focused node id; a non-`None` id must exist in `scene`.
    pub fn focus_node(&self, scene: &SceneHandle, id: Option<NodeId>) -> Result<(), ToolError> {
        if let Some(id) = id
            && scene.node(id).is_none()
        {
            return Err(ToolError::MissingNode(id));
        }
        let mut data = self.0.borrow_mut();
        if data.session.focused_node != id {
            data.session.focused_node = id;
            Self::bump(&mut data);
        }
        Ok(())
    }

    /// Current input capture, if any.
    pub fn capture(&self) -> Option<InputCapture> {
        self.0.borrow().session.capture
    }

    /// Set or clear the session input capture.
    pub fn set_capture(&self, capture: Option<InputCapture>) {
        let mut data = self.0.borrow_mut();
        if data.session.capture != capture {
            data.session.capture = capture;
            Self::bump(&mut data);
        }
    }

    /// Release any active input capture and return it.
    pub fn release_capture(&self) -> Option<InputCapture> {
        let mut data = self.0.borrow_mut();
        let capture = data.session.capture.take();
        if capture.is_some() {
            Self::bump(&mut data);
        }
        capture
    }

    /// Current open placeholder menu state, if open.
    pub fn menu(&self) -> Option<MenuState> {
        self.0.borrow().menu
    }

    /// Whether the host placeholder menu is open.
    pub fn menu_open(&self) -> bool {
        self.0.borrow().menu.is_some()
    }

    /// Open (or reposition) the host placeholder menu at `anchor_world`, computing its
    /// world-space rect from the current camera transform. Returns false for non-finite anchors.
    pub fn open_menu(&self, camera: &CameraHandle, anchor_world: [f32; 2]) -> bool {
        if !anchor_world[0].is_finite() || !anchor_world[1].is_finite() {
            return false;
        }
        let transform = camera.view_transform();
        let rect = menu_world_rect(anchor_world, &transform);
        let next = MenuState {
            anchor_world,
            rect,
            open_zoom: transform.zoom(),
        };
        let mut data = self.0.borrow_mut();
        if data.menu != Some(next) {
            data.menu = Some(next);
            Self::bump(&mut data);
        }
        true
    }

    /// Close the host placeholder menu. Returns whether a menu was open.
    pub fn close_menu(&self) -> bool {
        let mut data = self.0.borrow_mut();
        let closed = data.menu.take().is_some();
        if closed {
            Self::bump(&mut data);
        }
        closed
    }

    /// Menu geometry in screen/viewport points for the current camera transform.
    pub fn menu_screen_layout(&self, camera: &CameraHandle) -> Option<MenuScreenLayout> {
        let menu = self.menu()?;
        Some(menu.screen_layout(&camera.view_transform()))
    }

    /// Menu container rect in screen/viewport points for the current camera transform.
    pub fn menu_screen_rect(&self, camera: &CameraHandle) -> Option<Rect> {
        self.menu_screen_layout(camera).map(|layout| layout.rect)
    }

    /// Handle a click on host menu item `index` (0 or 1): log the generic host action and close
    /// the menu. Returns whether the menu closed. Invalid indexes or a closed menu are no-ops.
    pub fn handle_menu_item(&self, index: usize) -> bool {
        let action = match index {
            0 => MENU_ITEM1_ACTION,
            1 => MENU_ITEM2_ACTION,
            _ => return false,
        };
        let mut data = self.0.borrow_mut();
        if data.menu.take().is_none() {
            return false;
        }
        data.logs.borrow_mut().push(action.to_owned());
        Self::bump(&mut data);
        true
    }
}
