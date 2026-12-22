//! Native Rune view for the Hippocompass workspace.
//!
//! Viewport children are built by traversing the always-present `RootScene` node tree in tree
//! order (pre-order flatten: parents before children, siblings in order). There is no fixed
//! background/grid/content layer order in view code:
//!
//! - `editor.viewport`: clipped full-window viewport and native camera input target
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
//!
//! Default node keys are `editor.background`, `editor.grid`, and `editor.content`; nodes
//! attached without an explicit key use unique `editor.node.{id}` keys. With no content node
//! mounted the view emits only the viewport plus the default background and grid elements (no
//! content VM, placeholder, text, panels, toolbars, HUD, overlays, menus, or controls).
//!
//! The viewport surface geometry (`Rc<Viewport>`) is set from the window size on every view
//! build; the camera service supplies a canonical `ViewTransform` over that viewport, which
//! grid generation, visible bounds, input, and content placement all share.
//!
//! Wheel input goes through `State::input.dispatch_wheel`: optional direct input hook units
//! (invisible, never in the scene tree or rendered layers) run first in priority/id order inside
//! a camera continuous-input scope (so camera changes are coalesced for persistence); if no
//! hook consumes the event, the native default `input::apply_wheel_default` runs once. The
//! render is invalidated when the camera pose changes, and `GesturePhase::Ended` flushes pending
//! view state. With no hooks root configured no hook VM exists and wheel input is native.
//!
//! Native drag handling pans only on a mouse middle-button hold-drag: the viewport opts into
//! `PointerButton::Middle`, Rune captures the held button through release/cancel, and drag Up
//! flushes pending view state. Primary drags are reserved for content/interaction and do not
//! pan; right/secondary and other buttons do not pan; touch and stylus/pen drags do not pan.
//! Pinch magnify and the wheel/native policy are unchanged. These handlers stay in the view for
//! this increment; the later host input/tool layer owns them.

use rune::tok;
use rune::{
    Anim, Color, Cx, Drag, El, GesturePhase, MagnifyEvent, Phase, PointerButton, PointerKind,
    Spring, Transition, Tx, WheelEvent, canvas, col, el,
};

use crate::State;
use crate::grid::grid_shape;
use crate::scene::{GridState, RenderNode};

/// Stable key of the clipped full-window viewport.
pub const VIEWPORT_KEY: &str = "editor.viewport";
/// Stable key of the default screen-space background fill element.
pub const BACKGROUND_KEY: &str = crate::scene::BACKGROUND_NODE_KEY;
/// Stable key of the default adaptive world-space grid element.
pub const GRID_KEY: &str = crate::scene::GRID_NODE_KEY;
/// Stable key of the mounted camera-transformed content wrapper.
pub const CONTENT_KEY: &str = crate::scene::CONTENT_NODE_KEY;

/// Resolve grid line colors against the current theme (node overrides take precedence).
pub fn grid_colors(state: &GridState, theme: &tok::Theme) -> (Color, Color) {
    (
        state.minor_color.unwrap_or(theme.separator),
        state.major_color.unwrap_or(theme.control_off),
    )
}

/// Build the native view from host state and the current window size.
pub fn view(state: &State, cx: &mut Cx<State>) -> El {
    let (width, height) = cx.window_size();
    state.viewport.set_size(width, height);
    let transform = state.camera.view_transform();
    let viewport_size = transform.viewport_size();
    let theme = tok::theme(cx.env().system_dark);
    let mut viewport = col()
        .key(VIEWPORT_KEY)
        .w_full()
        .h_full()
        .clip_rounded(0.0)
        .pointer_buttons([PointerButton::Middle])
        .on_drag(on_drag)
        .on_wheel(on_wheel)
        .on_magnify(on_magnify);

    // Tree-order rendering: flatten the scene in pre-order; each renderable node appends its
    // element to the viewport in tree order. No layer ordering is hardcoded here.
    for node in state.root_scene.render_nodes() {
        match node {
            RenderNode::Background { key, color, .. } => {
                let background = el()
                    .key(key)
                    .role("none")
                    .absolute(0.0, 0.0)
                    .size(viewport_size[0], viewport_size[1])
                    .transition(Transition::none())
                    .motion(Spring::NONE)
                    .fill(color.unwrap_or(theme.bg));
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
                    visible,
                    minor_color,
                    major_color,
                };
                let (minor, major) = grid_colors(&grid_state, &theme);
                let grid = canvas(grid_shape(&transform, minor, major))
                    .key(key)
                    .role("none")
                    .absolute(0.0, 0.0)
                    .size(viewport_size[0], viewport_size[1])
                    .transition(Transition::none())
                    .motion(Spring::NONE);
                viewport = viewport.child(grid);
            }
            RenderNode::Content { key, unit, .. } => {
                let surface = unit.view(&*cx);
                let error_surface = unit.surface_is_error() || unit.error().is_some();
                let mut layer = el()
                    .key(key)
                    .role("none")
                    .absolute(0.0, 0.0)
                    .size(viewport_size[0], viewport_size[1])
                    .transition(Transition::none());
                if !error_surface {
                    let layer_transform = transform.layer_transform();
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
        }
    }

    // Continuous camera input marks view state dirty; flush coalesced changes at most once per
    // view build. Active middle-button pan drags are skipped here and flushed on drag Up in
    // `CameraHandle`.
    state.camera.flush_frame();
    viewport
}

fn on_drag(state: &mut State, drag: &mut Drag, tx: &mut Tx) {
    // Only a mouse middle-button hold-drag pans the camera. Primary drags belong to
    // content/interaction, right/secondary and other buttons are not opted in, and
    // touch/stylus/pen drags never pan.
    if tx.button() != PointerButton::Middle
        || drag.touch()
        || drag.pointer_kind() != PointerKind::Mouse
    {
        return;
    }
    match drag.phase {
        Phase::Down => {
            let start = state.camera.begin_drag();
            drag.set_data_xy(start);
        }
        Phase::Move => {
            let start = drag.data_xy();
            if state.camera.drag_to(start, drag.dx, drag.dy) {
                tx.instant();
            }
        }
        Phase::Up => {
            let start = drag.data_xy();
            if state
                .camera
                .end_drag(start, drag.dx, drag.dy, drag.cancelled())
            {
                tx.instant();
            }
        }
    }
}

fn on_wheel(state: &mut State, event: WheelEvent, tx: &mut Tx) -> bool {
    let before = state.camera.view_state();
    state.input.dispatch_wheel(&state.camera, &event);
    if state.camera.view_state() != before {
        tx.instant();
    }
    if event.phase == GesturePhase::Ended {
        state.camera.flush();
    }
    true
}

fn on_magnify(state: &mut State, event: MagnifyEvent, tx: &mut Tx) -> bool {
    if state.camera.apply_magnify(event.delta, [event.x, event.y]) {
        tx.instant();
    }
    if event.phase == GesturePhase::Ended {
        state.camera.flush();
    }
    true
}
