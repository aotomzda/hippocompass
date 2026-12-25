//! Native Rune view for the Hippocompass workspace.
//!
//! Viewport children are built by traversing the always-present `RootScene` node tree in tree
//! order (pre-order flatten: parents before children, siblings in order). There is no fixed
//! background/grid/content layer order in view code:
//!
//! - `editor.viewport`: clipped full-window viewport and native input target (tool-layer input
//!   handlers plus the host menu when open)
//! - `RootScene`, `Camera`, and `Controller` nodes produce no rendered element
//! - `Background` renders a screen-space, camera-independent full-viewport fill using the
//!   node's optional color override (theme background otherwise)
//! - `Grid` renders the host-native adaptive world-space grid in screen-space primitives using
//!   the node's optional color overrides (theme separator/control_off otherwise); a hidden grid
//!   node (`visible == false`) is omitted from the view while remaining in the tree
//! - `Content` renders the mounted script surface under a host-owned wrapper carrying the
//!   canonical layer transform from `ViewTransform::layer_transform()`: origin `(0, 0)`,
//!   scale `zoom`, offset from the view transform (never recomputed here). Camera-only changes
//!   update this wrapper immediately; the script surface memo hits so no script VM is entered.
//!   Framework error surfaces (the built-in error card after a compile/start failure or a
//!   render-time throw) stay in screen space instead of receiving the world camera transform,
//!   so they remain fully visible at any camera center/zoom.
//! - `Element` renders a host-owned world-space wrapper keyed by the node's stable key (carrying
//!   the same canonical layer transform as healthy content) containing the owning content's
//!   memoized export surface or an empty element when the export is unavailable/failing.
//!
//! Above all scene-node children, the host-drawn ink overlay `editor.ink` (role `none`,
//! non-interactive, non-focusable, no handlers) renders completed and active strokes as
//! constant-width smoothed curves derived at render time from the stored raw world samples via
//! the canonical `ViewTransform`: a world-space Hex-style exponential streamline filter anchors
//! the exact endpoints, drops width-relative micro-moves, and midpoint quadratic Bézier
//! smoothing removes polygonal facets, then viewport-space adaptive quadratic flattening
//! produces the stroked viewport polyline (width scales with zoom; stored color/opacity applied;
//! round caps/joins). It is omitted when there are no completed or active strokes.
//! Above the ink overlay, the host-drawn selection outline `editor.selection` (role `none`,
//! non-interactive, non-focusable, no handlers) surrounds the selected Element's current world
//! `bounds` transformed through the canonical `ViewTransform` when the selected target is a
//! currently selectable Element (exists, Element, visible, non-render-culled, positive-area
//! finite bounds with width and height > 0). It is omitted when nothing qualifies, so the
//! untouched empty workspace stays exactly viewport/background/grid. Above it, the host editor
//! menu is rendered topmost when open (UI/menus first precedence): `editor.menu` (role `menu`)
//! with `editor.menu.item1`/`editor.menu.item2` (role `menuitem`), laid out in screen space
//! from the tool layer's world-space menu rect and the current camera so it stays world-anchored
//! across pan/zoom. The menu is host editor UI, not a scene node. With no strokes, no menu open,
//! and no content node mounted, the view emits only the viewport plus the default background and
//! grid elements (no content VM, placeholder, text, panels, toolbars, HUD, overlays, menus, or
//! controls).
//!
//! The viewport surface geometry (`Rc<Viewport>`) is set from the window size on every view
//! build; the camera service supplies a canonical `ViewTransform` over that viewport, which
//! grid generation, visible bounds, ink, input, menu placement, and content placement all share.
//! The view also caches `cx.env().system_dark` in host state so `State::draw_begin` can capture
//! the concrete theme-derived default stroke color at stroke start without recomputing it later.
//!
//! Input precedence: UI/menus first (Rune hit testing puts the host menu above the scene), then
//! the host tool layer, then content/local node handlers if the event passes through. The
//! viewport registers click handlers for currently bound mouse clicks (`on_background_press` for
//! primary/middle clicks and `on_secondary_press_local` for secondary clicks when
//! `input.bindings` binds them to `select`); Rune resolves clickable content controls first, so
//! only unclaimed viewport clicks reach `State::handle_click` and run click selection. The
//! secondary click handler requires a real pointer press (`press_clicks > 0`) so keyboard/a11y
//! context-menu activation never selects, and the host menu claims secondary presses so menu UI
//! blocks selection beneath it. The viewport always opts into middle drag and opts into
//! secondary drag when secondary drag is bound to `draw` or while an active secondary drawing
//! gesture is held (so a live binding change cannot cancel it); `on_drag` routes through
//! `State::handle_drag_event`, where an active drawing gesture owns Move/Up/cancel, otherwise
//! scripted tools and bound mouse drag drawing run before the native middle-pan fallback (so
//! `middle.drag = draw` preempts pan and default `none` keeps pan). The viewport also routes
//! wheel/magnify through the active navigation tool (optional direct input hook units first,
//! native default only when no hook consumes), long mouse hold through the hold-menu tool, and
//! a passive `on_any_press` observer closes the open menu on a primary mouse press outside it
//! without consuming the press. A bound middle click selects only when Rune resolves a click
//! without drag; native middle drag keeps panning unless bound to draw. A stationary primary
//! mouse hold (350 ms, 6 pt click slop) is captured by the viewport and drops the held press.
//! Handlers invalidate the render with `tx.instant()` when camera/menu/selection/drawing state
//! changes and flush coalesced view state on gesture end or drag Up.

use std::rc::Rc;
use std::time::Duration;

use rune::tok;
use rune::{
    Anim, Color, Cx, Drag, El, LineCap, MagnifyEvent, Path, PointerButton, PointerEvent,
    PointerKind, Shape, Spring, TextStyle, Transition, Tx, WheelEvent, canvas, col, el, text,
};

use crate::State;
use crate::bindings::{BindingButton, ClickAction, DragAction};
use crate::content::bounded_element_diagnostic;
use crate::draw_diag::{DrawDiag, InkBuildSample, StrokeGeometry};
use crate::drawing::{CenterlineSegment, DrawingDocument, Stroke, smoothed_centerline};
use crate::scene::{GridState, NodeId, RenderNode, SceneHandle};
use crate::selection;
use crate::tools::{MENU_CONTAINER_LABEL, MENU_ITEM_LABELS, MenuScreenLayout, NativeTool};
pub use crate::tools::{MENU_ITEM1_KEY, MENU_ITEM2_KEY, MENU_KEY};
use crate::viewport::ViewTransform;

/// Stable key of the clipped full-window viewport.
pub const VIEWPORT_KEY: &str = "editor.viewport";
/// Stable key of the default screen-space background fill element.
pub const BACKGROUND_KEY: &str = crate::scene::BACKGROUND_NODE_KEY;
/// Stable key of the default adaptive world-space grid element.
pub const GRID_KEY: &str = crate::scene::GRID_NODE_KEY;
/// Stable key of the mounted camera-transformed content wrapper.
pub const CONTENT_KEY: &str = crate::scene::CONTENT_NODE_KEY;
/// Stable key of the host-drawn ink overlay (present only while completed or in-progress
/// strokes have points).
pub const INK_KEY: &str = "editor.ink";
/// Stable key of the host-drawn selection highlight outline (present only while the selected
/// target is a currently selectable Element).
pub const SELECTION_KEY: &str = "editor.selection";
/// Outline border width in screen points.
pub const SELECTION_OUTLINE_WIDTH: f32 = 2.0;

/// Long-press hold delay for the viewport's hold-menu trigger.
pub const LONG_PRESS_DELAY_MS: u64 = 350;
/// Movement slop (points) before a stationary hold cancels and becomes an ordinary drag.
pub const LONG_PRESS_CLICK_SLOP: f32 = 6.0;

/// Scene-revision-keyed cache of the render-node plan (tree order, keys, payloads, content
/// units). Repeated view builds for the same scene revision avoid re-traversing the tree and
/// re-cloning node payloads; any scene mutation bumps the revision and rebuilds the plan.
#[derive(Default)]
pub(crate) struct RenderPlanCache {
    revision: Option<u64>,
    nodes: Option<Rc<Vec<RenderNode>>>,
}

impl RenderPlanCache {
    pub(crate) fn nodes_for(&mut self, scene: &SceneHandle) -> Rc<Vec<RenderNode>> {
        let revision = scene.revision();
        if self.revision != Some(revision) || self.nodes.is_none() {
            self.nodes = Some(Rc::new(scene.render_nodes()));
            self.revision = Some(revision);
        }
        Rc::clone(self.nodes.as_ref().expect("render plan built above"))
    }
}

/// Resolve grid line colors against the current theme (node overrides take precedence).
pub fn grid_colors(state: &GridState, theme: &tok::Theme) -> (Color, Color) {
    (
        state.minor_color.unwrap_or(theme.separator),
        state.major_color.unwrap_or(theme.control_off),
    )
}

/// Build the native view from host state and the current window size.
///
/// The drawing performance monitor is observational: when disabled this is exactly the
/// existing view build with only an inline bool check; when enabled it records total host
/// view-build time around the build and ink-build timings/counts without changing output order,
/// geometry, or behavior.
pub fn view(state: &State, cx: &mut Cx<State>) -> El {
    if !state.draw_diag.is_enabled() {
        return view_build(state, cx, None);
    }
    let view_start_ns = state.draw_diag.now_ns();
    view_build(state, cx, Some(view_start_ns))
}

fn view_build(state: &State, cx: &mut Cx<State>, draw_view_start_ns: Option<u64>) -> El {
    let (width, height) = cx.window_size();
    state.viewport.set_size(width, height);
    let transform = state.camera.view_transform();
    let viewport_size = transform.viewport_size();
    let layer_transform = transform.layer_transform();
    let render_nodes = { state.render_plan.borrow_mut().nodes_for(&state.root_scene) };
    // Cache the environment's dark-mode flag for theme-derived stroke colors captured at
    // stroke start; the view's own output still depends only on state and this env value.
    let system_dark = cx.env().system_dark;
    state.system_dark.set(system_dark);
    let theme = tok::theme(system_dark);
    let bindings = state.input_bindings();
    let click_bindings = bindings.click();
    let drag_bindings = bindings.drag();
    // The viewport opts into middle drag always (native pan/bound drawing) and secondary drag
    // only when secondary drag is bound to draw or an active secondary drawing gesture must keep
    // receiving Move/Up through release despite live binding changes; unbound secondary drags
    // otherwise keep existing behavior.
    let mut pointer_buttons = vec![PointerButton::Middle];
    if drag_bindings.action(BindingButton::Secondary) == DragAction::Draw
        || state.active_draw_gesture_button() == Some(PointerButton::Secondary)
    {
        pointer_buttons.push(PointerButton::Secondary);
    }
    let mut viewport = col()
        .key(VIEWPORT_KEY)
        .w_full()
        .h_full()
        .clip_rounded(0.0)
        .pointer_buttons(pointer_buttons)
        .on_any_press(on_any_press)
        .on_drag(on_drag)
        .on_wheel(on_wheel)
        .on_magnify(on_magnify);
    // Register click handlers only for the currently bound mouse buttons. Rune resolves
    // clickable content controls first; unclaimed viewport clicks reach the host selection path.
    let press_binds_select = click_bindings.action(BindingButton::Primary) == ClickAction::Select
        || click_bindings.action(BindingButton::Middle) == ClickAction::Select;
    if press_binds_select {
        // A pane-like background press keeps the viewport's non-button role and never takes
        // keyboard focus while still resolving clicks like a primary/middle press handler.
        viewport = viewport.on_background_press(on_click_press);
    }
    if click_bindings.action(BindingButton::Secondary) == ClickAction::Select {
        viewport = viewport.on_secondary_press_local(on_secondary_click);
    }
    // Only arm the viewport hold-menu gesture while the hold-menu tool is active; an inactive
    // tool must not swallow or cancel ordinary content presses/drags.
    if state.tools.native_active(NativeTool::HoldMenu) {
        viewport = viewport
            .on_long_press(on_long_press)
            .long_press_delay(Duration::from_millis(LONG_PRESS_DELAY_MS))
            .long_press_pointer_kinds([PointerKind::Mouse])
            .click_slop(LONG_PRESS_CLICK_SLOP);
    }

    // Tree-order rendering: flatten the scene in pre-order; each renderable node appends its
    // element to the viewport in tree order. No layer ordering is hardcoded here. Content
    // surfaces are evaluated before any Element that precedes them in tree order so the
    // owning content's current error-card/error status is applied to Elements on the same
    // frame; the computed surface is then emitted at the Content node's own tree position.
    let mut content_rendered: Option<NodeId> = None;
    let mut content_preview: Option<(NodeId, El)> = None;
    for node in render_nodes.iter() {
        match node {
            RenderNode::Background { key, color, .. } => {
                let background = el()
                    .key(key.as_str())
                    .role("none")
                    .absolute(0.0, 0.0)
                    .size(viewport_size[0], viewport_size[1])
                    .transition(Transition::none())
                    .motion(Spring::NONE)
                    .fill((*color).unwrap_or(theme.bg));
                viewport = viewport.child(background);
            }
            RenderNode::Grid {
                key,
                visible,
                minor_color,
                major_color,
                ..
            } => {
                if !visible {
                    continue;
                }
                let grid_state = GridState {
                    visible: *visible,
                    minor_color: *minor_color,
                    major_color: *major_color,
                };
                let (minor, major) = grid_colors(&grid_state, &theme);
                let shape = state.grid_cache.shape(&transform, minor, major);
                let grid = canvas(shape)
                    .key(key.as_str())
                    .role("none")
                    .absolute(0.0, 0.0)
                    .size(viewport_size[0], viewport_size[1])
                    .transition(Transition::none())
                    .motion(Spring::NONE);
                viewport = viewport.child(grid);
            }
            RenderNode::Content { id, key, unit } => {
                let surface = match content_preview.take() {
                    Some((owner, preview)) if owner == *id => preview,
                    _ => unit.view(&*cx),
                };
                content_rendered = Some(*id);
                let error_surface = unit.surface_is_error() || unit.error().is_some();
                let mut layer = el()
                    .key(key.as_str())
                    .role("none")
                    .absolute(0.0, 0.0)
                    .size(viewport_size[0], viewport_size[1])
                    .transition(Transition::none());
                if !error_surface {
                    layer = layer
                        .origin(0.0, 0.0)
                        .scale(layer_transform.scale)
                        .offset(layer_transform.offset[0], layer_transform.offset[1])
                        .motion(Spring::NONE)
                        .scale_motion(Anim::INSTANT)
                        .offset_motion(Anim::INSTANT);
                }
                viewport = viewport.child(layer.child(surface));
            }
            RenderNode::Element {
                id,
                key,
                unit,
                export,
                props,
                state_version,
                node_vm,
                own_script,
            } => {
                let surface = match unit {
                    Some(unit) => {
                        let owner = unit.owner_node_id();
                        if content_rendered != Some(owner)
                            && content_preview.as_ref().is_none_or(|(id, _)| *id != owner)
                        {
                            let preview = unit.view(&*cx);
                            content_preview = Some((owner, preview));
                        }
                        match node_vm {
                            Some(vm_node) => unit.node_runtime_ref().render_element(
                                &*cx,
                                *vm_node,
                                *id,
                                &export,
                                &props,
                                *state_version,
                                *own_script,
                            ),
                            None => unit.render_element(&*cx, *id, &export, &props, *state_version),
                        }
                    }
                    None => {
                        let message = bounded_element_diagnostic(&format!(
                            "element node#{} render unavailable: owning content is not mounted",
                            id.0
                        ));
                        if state
                            .root_scene
                            .note_element_diagnostic(*id, *state_version, &message)
                        {
                            state.log_buffer().borrow_mut().push(message);
                        }
                        None
                    }
                };
                let layer = el()
                    .key(key.as_str())
                    .role("none")
                    .absolute(0.0, 0.0)
                    .size(viewport_size[0], viewport_size[1])
                    .transition(Transition::none())
                    .origin(0.0, 0.0)
                    .scale(layer_transform.scale)
                    .offset(layer_transform.offset[0], layer_transform.offset[1])
                    .motion(Spring::NONE)
                    .scale_motion(Anim::INSTANT)
                    .offset_motion(Anim::INSTANT)
                    .child(surface.unwrap_or_else(|| el()));
                viewport = viewport.child(layer);
            }
        }
    }

    // Host-drawn ink overlay sits above every scene-node child and below the selection outline
    // and host menu UI. It has no handlers and is omitted when there are no strokes.
    let mut ink_sample: Option<InkBuildSample> = None;
    if let Some(ink) = ink_overlay(state, &transform, draw_view_start_ns, &mut ink_sample) {
        viewport = viewport.child(ink);
    }

    // Host-drawn selection outline sits above ink and scene-node children and below host menu UI.
    if let Some(outline) = selection_outline(state, &transform, &theme) {
        viewport = viewport.child(outline);
    }

    // Host editor UI is topmost, above every scene-node child (UI/menus first precedence).
    if let Some(menu) = menu_view(state, &transform, &theme) {
        viewport = viewport.child(menu);
    }

    // Continuous camera input marks view state dirty; flush coalesced changes at most once per
    // view build. Active middle-button pan drags are skipped here and flushed on drag Up in
    // the middle-pan tool / `CameraHandle`.
    state.camera.flush_frame();
    if let Some(view_start_ns) = draw_view_start_ns {
        state.draw_diag.finish_view(view_start_ns, ink_sample);
    }
    viewport
}

/// Build the constant-width world-space ink shape for all completed strokes plus the active
/// in-progress stroke. Returns `None` when there is no completed or active stroke; each stroke
/// is one open smoothed curve derived at render time from the raw world samples: the two-stage
/// Hex-style world-space centerline (streamline filter plus midpoint quadratic Béziers) is
/// mapped through the canonical `ViewTransform` and adaptively flattened in viewport space by
/// `rune::Path` (`quad_to` flattening within Rune's point tolerance), then stroked with round
/// caps/joins, stored color/opacity applied, and world-unit width scaled by the current zoom.
pub fn ink_shape(drawing: &DrawingDocument, transform: &ViewTransform) -> Option<Shape> {
    ink_shape_inner(drawing, transform, None)
}

fn measured_centerline_counts(segments: &[CenterlineSegment]) -> (u64, u64) {
    #[cfg(test)]
    tests::record_stats_pass();
    let quad_count = segments
        .iter()
        .filter(|segment| matches!(segment, CenterlineSegment::Quad { .. }))
        .count() as u64;
    (quad_count.saturating_add(2), segments.len() as u64)
}

/// Final geometry counts for one stroke at cancellation time (enabled monitor path only).
///
/// Counts only: uses the same smoothing and viewport-space `Path` flattening as the ink shape
/// without changing drawing/rendering behavior or doing any work when monitoring is disabled.
pub(crate) fn stroke_geometry_counts(stroke: &Stroke, transform: &ViewTransform) -> StrokeGeometry {
    let id = stroke.id;
    if stroke.points.len() < 2 {
        return StrokeGeometry {
            id,
            ..StrokeGeometry::default()
        };
    }
    let zoom = transform.zoom();
    let width = stroke.style.width * zoom;
    if !(width.is_finite() && width > 0.0) {
        return StrokeGeometry {
            id,
            ..StrokeGeometry::default()
        };
    }
    let Some(curve) = smoothed_centerline(&stroke.points, stroke.style.width) else {
        return StrokeGeometry {
            id,
            ..StrokeGeometry::default()
        };
    };
    let (filtered, segments) = measured_centerline_counts(&curve.segments);
    let mut path = Path::new().move_to(transform.world_to_viewport(curve.start));
    for segment in &curve.segments {
        path = match *segment {
            CenterlineSegment::Line { to } => path.line_to(transform.world_to_viewport(to)),
            CenterlineSegment::Quad { control, to } => path.quad_to(
                transform.world_to_viewport(control),
                transform.world_to_viewport(to),
            ),
        };
    }
    let flattened = path.subpaths.iter().fold(0u64, |acc, subpath| {
        acc.saturating_add(subpath.points.len() as u64)
    });
    StrokeGeometry {
        id,
        filtered,
        segments,
        flattened,
    }
}

struct InkMeasure<'a> {
    diag: &'a DrawDiag,
    smoothing_ns: u64,
    flatten_ns: u64,
    raw_points: u64,
    filtered_points: u64,
    flattened_points: u64,
    geometry: Vec<StrokeGeometry>,
}

impl<'a> InkMeasure<'a> {
    fn new(diag: &'a DrawDiag) -> Self {
        Self {
            diag,
            smoothing_ns: 0,
            flatten_ns: 0,
            raw_points: 0,
            filtered_points: 0,
            flattened_points: 0,
            geometry: Vec::new(),
        }
    }
}

fn ink_shape_inner(
    drawing: &DrawingDocument,
    transform: &ViewTransform,
    mut measure: Option<&mut InkMeasure<'_>>,
) -> Option<Shape> {
    if !drawing.has_ink() {
        return None;
    }
    let zoom = transform.zoom();
    let mut shape = Shape::new();
    for stroke in drawing
        .strokes()
        .iter()
        .chain(drawing.active_stroke().into_iter())
    {
        if let Some(measure) = measure.as_deref_mut() {
            measure.raw_points = measure
                .raw_points
                .saturating_add(stroke.points.len() as u64);
        }
        if stroke.points.len() < 2 {
            continue;
        }
        let width = stroke.style.width * zoom;
        if !(width.is_finite() && width > 0.0) {
            continue;
        }
        let curve = if let Some(measure) = measure.as_deref_mut() {
            let start_ns = measure.diag.now_ns();
            let curve = smoothed_centerline(&stroke.points, stroke.style.width);
            let end_ns = measure.diag.now_ns();
            measure.smoothing_ns = measure
                .smoothing_ns
                .saturating_add(end_ns.saturating_sub(start_ns));
            curve
        } else {
            smoothed_centerline(&stroke.points, stroke.style.width)
        };
        let Some(curve) = curve else {
            continue;
        };
        let build_start_ns = measure.as_deref_mut().map(|measure| measure.diag.now_ns());
        let mut path = Path::new().move_to(transform.world_to_viewport(curve.start));
        for segment in &curve.segments {
            path = match *segment {
                CenterlineSegment::Line { to } => path.line_to(transform.world_to_viewport(to)),
                CenterlineSegment::Quad { control, to } => path.quad_to(
                    transform.world_to_viewport(control),
                    transform.world_to_viewport(to),
                ),
            };
        }
        let color = Color {
            r: stroke.style.color.r,
            g: stroke.style.color.g,
            b: stroke.style.color.b,
            a: stroke.style.color.a * stroke.style.opacity,
        };
        shape = shape.stroke_path(&path, width, LineCap::Round, color);
        if let Some(measure) = measure.as_deref_mut() {
            let end_ns = measure.diag.now_ns();
            if let Some(start_ns) = build_start_ns {
                measure.flatten_ns = measure
                    .flatten_ns
                    .saturating_add(end_ns.saturating_sub(start_ns));
            }
            let flattened = path.subpaths.iter().fold(0u64, |acc, subpath| {
                acc.saturating_add(subpath.points.len() as u64)
            });
            // Stats/count passes are computed only inside the enabled measurement branch so the
            // disabled `ink_shape`/view path adds no extra per-segment work.
            let (filtered_count, segment_count) = measured_centerline_counts(&curve.segments);
            measure.filtered_points = measure.filtered_points.saturating_add(filtered_count);
            measure.flattened_points = measure.flattened_points.saturating_add(flattened);
            if measure.diag.stroke_interesting(stroke.id) {
                measure.geometry.push(StrokeGeometry {
                    id: stroke.id,
                    filtered: filtered_count,
                    segments: segment_count,
                    flattened,
                });
            }
        }
    }
    Some(shape)
}

fn ink_overlay(
    state: &State,
    transform: &ViewTransform,
    draw_view_start_ns: Option<u64>,
    ink_sample: &mut Option<InkBuildSample>,
) -> Option<El> {
    let enabled = draw_view_start_ns.is_some();
    if enabled && !state.drawing.has_ink() {
        return None;
    }
    let ink_start_ns = enabled.then(|| state.draw_diag.now_ns());
    let mut measure = enabled.then(|| InkMeasure::new(&state.draw_diag));
    let shape = ink_shape_inner(&state.drawing, transform, measure.as_mut())?;
    let viewport_size = transform.viewport_size();
    let ink = canvas(shape)
        .key(INK_KEY)
        .role("none")
        .absolute(0.0, 0.0)
        .size(viewport_size[0], viewport_size[1])
        .transition(Transition::none())
        .motion(Spring::NONE)
        .focusable(false);
    if let (Some(start_ns), Some(measure)) = (ink_start_ns, measure) {
        let ink_ns = state.draw_diag.now_ns().saturating_sub(start_ns);
        *ink_sample = Some(InkBuildSample {
            active: state.drawing.active_stroke().is_some(),
            completed_strokes: state.drawing.strokes().len() as u64,
            raw_points: measure.raw_points,
            filtered_points: measure.filtered_points,
            flattened_points: measure.flattened_points,
            smoothing_ns: measure.smoothing_ns,
            flatten_ns: measure.flatten_ns,
            ink_ns,
            geometry: measure.geometry,
        });
    }
    Some(ink)
}

fn selection_outline(state: &State, transform: &ViewTransform, theme: &tok::Theme) -> Option<El> {
    let bounds = selection::selection_outline_bounds(
        &state.root_scene,
        state.tools.session().selected_node,
    )?;
    let origin = transform.world_to_viewport([bounds.x, bounds.y]);
    let zoom = transform.zoom();
    Some(
        el().key(SELECTION_KEY)
            .role("none")
            .absolute(origin[0], origin[1])
            .size(bounds.width * zoom, bounds.height * zoom)
            .border(SELECTION_OUTLINE_WIDTH, theme.knob)
            .transition(Transition::none())
            .motion(Spring::NONE)
            .focusable(false),
    )
}

fn menu_view(state: &State, transform: &ViewTransform, theme: &tok::Theme) -> Option<El> {
    let menu = state.tools.menu()?;
    let layout = menu.screen_layout(transform);
    let rect = layout.rect;
    let item_rect = |index: usize| {
        let item = layout.items[index];
        (
            [item.x - rect.x, item.y - rect.y],
            [item.width, item.height],
        )
    };
    let (offset1, size1) = item_rect(0);
    let (offset2, size2) = item_rect(1);
    let item1 = menu_item(
        0,
        MENU_ITEM1_KEY,
        MENU_ITEM_LABELS[0],
        offset1,
        size1,
        &layout,
        theme,
    );
    let item2 = menu_item(
        1,
        MENU_ITEM2_KEY,
        MENU_ITEM_LABELS[1],
        offset2,
        size2,
        &layout,
        theme,
    );
    Some(
        el().key(MENU_KEY)
            .role("menu")
            .label(MENU_CONTAINER_LABEL)
            .absolute(rect.x, rect.y)
            .size(rect.width, rect.height)
            .fill(theme.card)
            .radius(layout.radius)
            .border(layout.border_width, theme.control_off)
            .transition(Transition::none())
            .motion(Spring::NONE)
            // Stop Rune long-press resolution at the menu: a slow click/hold on menu padding or an
            // item must stay an ordinary menu press (never climb to the viewport hold-menu
            // trigger, reposition the menu, or drop the item's on_press).
            .on_long_press(menu_long_press)
            .long_press_pointer_kinds(std::iter::empty::<PointerKind>())
            .on_press(menu_padding_press)
            // Host menu UI claims secondary presses so they never bubble to the viewport's
            // bound click selection (UI/menus-first precedence).
            .on_secondary_press_local(menu_secondary_press)
            .child(item1)
            .child(item2),
    )
}

#[allow(clippy::too_many_arguments)]
fn menu_item(
    index: usize,
    key: &'static str,
    label: &'static str,
    offset: [f32; 2],
    size: [f32; 2],
    layout: &MenuScreenLayout,
    theme: &tok::Theme,
) -> El {
    let font = TextStyle::new(layout.text_size, 600.0);
    el().key(key)
        .role("menuitem")
        .label(label)
        .absolute(offset[0], offset[1])
        .size(size[0], size[1])
        .fill(theme.control_track)
        .radius(layout.item_radius)
        .border(layout.border_width, theme.control_off)
        .items_center()
        .justify_center()
        .transition(Transition::none())
        .motion(Spring::NONE)
        .on_press(move |state: &mut State, tx: &mut Tx| {
            if state.handle_menu_item(index) {
                tx.instant();
            }
        })
        .child(
            text(label)
                .font(font)
                .color(theme.text)
                .transition(Transition::none()),
        )
}

fn menu_padding_press(_state: &mut State, _tx: &mut Tx) {}

fn menu_secondary_press(_state: &mut State, _event: PointerEvent, _tx: &mut Tx) {}

fn menu_long_press(_state: &mut State, _event: PointerEvent, _tx: &mut Tx) {}

fn on_drag(state: &mut State, drag: &mut Drag, tx: &mut Tx) {
    if state.handle_drag_event(
        tx.button(),
        drag.touch(),
        drag.pointer_kind(),
        drag.phase,
        drag.x,
        drag.y,
        drag.dx,
        drag.dy,
        drag.cancelled(),
    ) {
        tx.instant();
    }
}

fn on_wheel(state: &mut State, event: WheelEvent, tx: &mut Tx) -> bool {
    if state.handle_wheel(&event) {
        tx.instant();
    }
    true
}

fn on_magnify(state: &mut State, event: MagnifyEvent, tx: &mut Tx) -> bool {
    if state.handle_magnify(&event) {
        tx.instant();
    }
    true
}

fn on_long_press(state: &mut State, event: PointerEvent, tx: &mut Tx) {
    if state.handle_long_press([event.x, event.y], event.pointer_kind()) {
        tx.instant();
    }
}

fn on_click_press(state: &mut State, tx: &mut Tx) {
    let Some(point) = tx.press_point() else {
        return;
    };
    if state.handle_click(
        tx.button(),
        point.pointer_kind(),
        [point.window_x, point.window_y],
    ) {
        tx.instant();
    }
}

fn on_secondary_click(state: &mut State, event: PointerEvent, tx: &mut Tx) {
    // Rune resolves keyboard Menu/Shift+F10 context-menu activation and accessibility secondary
    // actions to `on_secondary_press` with a synthetic mouse PointerEvent; `press_clicks` is 0
    // outside real pointer presses, so only an actual mouse click reaches selection.
    if tx.press_clicks() == 0 || event.pointer_kind() != PointerKind::Mouse {
        return;
    }
    if state.handle_click(
        PointerButton::Secondary,
        event.pointer_kind(),
        [event.window_x, event.window_y],
    ) {
        tx.instant();
    }
}

fn on_any_press(state: &mut State, button: PointerButton, event: PointerEvent, tx: &mut Tx) {
    if state.handle_any_press(button, event.pointer_kind(), [event.x, event.y]) {
        tx.instant();
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;
    use crate::draw_diag::{ManualDrawClock, memory_monitor};
    use crate::drawing::{DrawingDocument, StrokeStyle};

    thread_local! {
        static STATS_PASSES: Cell<u64> = const { Cell::new(0) };
    }

    pub(super) fn record_stats_pass() {
        STATS_PASSES.with(|passes| passes.set(passes.get().saturating_add(1)));
    }

    fn stats_passes() -> u64 {
        STATS_PASSES.with(Cell::get)
    }

    #[test]
    fn unmeasured_ink_shape_skips_monitor_statistics_and_matches_measured_output() {
        let mut doc = DrawingDocument::new();
        let style = StrokeStyle::default();
        assert!(doc.begin([0.0, 0.0], style));
        assert!(doc.extend([30.0, 10.0]));
        assert!(doc.extend([70.0, 50.0]));
        assert_eq!(doc.finish(), Some(1));
        let transform = ViewTransform::new([960.0, 640.0], [0.0, 0.0], 1.0);

        let before = stats_passes();
        let unmeasured = ink_shape(&doc, &transform).expect("ink shape");
        assert_eq!(
            stats_passes(),
            before,
            "disabled/unmeasured ink_shape computes no monitor statistics"
        );

        let clock = ManualDrawClock::new();
        let (diag, _sink) = memory_monitor(&clock);
        let mut measure = InkMeasure::new(&diag);
        let measured = ink_shape_inner(&doc, &transform, Some(&mut measure));
        assert_eq!(Some(unmeasured), measured);
        assert_eq!(stats_passes(), before + 1);
        assert!(measure.filtered_points > 0);
        assert!(measure.flattened_points > 0);

        // Cancel-time geometry counts match the measured ink geometry.
        let geometry = stroke_geometry_counts(&doc.strokes()[0], &transform);
        assert_eq!(geometry.id, 1);
        assert_eq!(geometry.filtered, measure.filtered_points);
        assert_eq!(geometry.segments, 3);
        assert_eq!(geometry.flattened, measure.flattened_points);
    }

    #[test]
    fn render_plan_cache_reuses_unchanged_revision_and_rebuilds_on_scene_change() {
        let scene = SceneHandle::new(crate::world::World::empty().id());
        let mut cache = RenderPlanCache::default();
        let first = cache.nodes_for(&scene);
        let second = cache.nodes_for(&scene);
        assert!(
            Rc::ptr_eq(&first, &second),
            "unchanged revision reuses plan"
        );
        assert_eq!(
            format!("{:?}", *first),
            format!("{:?}", scene.render_nodes()),
            "cached plan matches a fresh render-node traversal"
        );

        assert!(
            scene
                .set_bounds(
                    scene.grid_id(),
                    Some(crate::viewport::Rect::new(1.0, 2.0, 3.0, 4.0))
                )
                .is_ok()
        );
        let third = cache.nodes_for(&scene);
        assert!(
            !Rc::ptr_eq(&first, &third),
            "scene revision change rebuilds the plan"
        );
        assert_eq!(
            format!("{:?}", *third),
            format!("{:?}", scene.render_nodes())
        );
    }
}
