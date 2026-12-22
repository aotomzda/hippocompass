//! Native Rune view for the Hippocompass workspace.
//!
//! With no tool mounted, the tree contains exactly three structural layers, with no content
//! VM, content layer, text, panels, toolbars, HUD, overlays, menus, or placeholder widgets:
//!
//! - `editor.viewport`: clipped full-window viewport and native camera input target
//! - `editor.background`: screen-space, camera-independent background fill
//! - `editor.grid`: host-native adaptive world-space grid drawn in screen-space primitives
//!
//! The viewport surface geometry (`Rc<Viewport>`) is set from the window size on every view
//! build; the camera service supplies a canonical `ViewTransform` over that viewport, which
//! grid generation, visible bounds, input, and content placement all share.
//!
//! Wheel input goes through `State::input.dispatch_wheel`: optional direct input hook units
//! (invisible, never in `World` or layers) run first in priority/id order inside a camera
//! continuous-input scope (so camera changes are coalesced for persistence); if no hook consumes
//! the event, the native default `input::apply_wheel_default` runs once. The render is
//! invalidated when the camera pose changes, and `GesturePhase::Ended` flushes pending view
//! state. With no hooks root configured no hook VM exists and wheel input is native.
//!
//! Native drag handling pans only on a mouse middle-button hold-drag: the viewport opts into
//! `PointerButton::Middle`, Rune captures the held button through release/cancel, and drag Up
//! flushes pending view state. Primary drags are reserved for content/interaction and do not
//! pan; right/secondary and other buttons do not pan; touch and stylus/pen drags do not pan.
//! Pinch magnify and the wheel/native policy are unchanged.
//!
//! When a content unit is mounted in `World`, its cached script surface is added
//! above the grid (and inside the clipped viewport) in a host-owned `editor.content` layer
//! carrying the canonical layer transform from `ViewTransform::layer_transform()`: origin
//! `(0, 0)`, scale `zoom`, offset from the view transform (never recomputed here). Camera-only
//! changes update this wrapper immediately; the script surface memo hits so no script VM is
//! entered. Framework error surfaces (the built-in error card after a compile/start failure or
//! a render-time throw) stay in screen space instead of receiving the world camera transform,
//! so they remain fully visible at any camera center/zoom.

use rune::tok;
use rune::{
    Anim, Cx, Drag, El, GesturePhase, MagnifyEvent, Phase, PointerButton, PointerKind, Spring,
    Transition, Tx, WheelEvent, canvas, col, el,
};

use crate::State;
use crate::grid::grid_shape;

/// Stable key of the clipped full-window viewport.
pub const VIEWPORT_KEY: &str = "editor.viewport";
/// Stable key of the screen-space background fill layer.
pub const BACKGROUND_KEY: &str = "editor.background";
/// Stable key of the adaptive world-space grid layer.
pub const GRID_KEY: &str = "editor.grid";
/// Stable key of the optional camera-transformed mounted content layer.
pub const CONTENT_KEY: &str = "editor.content";

/// Build the native view from host state and the current window size.
pub fn view(state: &State, cx: &mut Cx<State>) -> El {
    let (width, height) = cx.window_size();
    state.viewport.set_size(width, height);
    let transform = state.camera.view_transform();
    let viewport_size = transform.viewport_size();
    let theme = tok::theme(cx.env().system_dark);
    let background = el()
        .key(BACKGROUND_KEY)
        .role("none")
        .absolute(0.0, 0.0)
        .size(viewport_size[0], viewport_size[1])
        .fill(theme.bg);
    let grid = canvas(grid_shape(&transform, theme.separator, theme.control_off))
        .key(GRID_KEY)
        .role("none")
        .absolute(0.0, 0.0)
        .size(viewport_size[0], viewport_size[1]);
    let mut viewport = col()
        .key(VIEWPORT_KEY)
        .w_full()
        .h_full()
        .clip_rounded(0.0)
        .pointer_buttons([PointerButton::Middle])
        .on_drag(on_drag)
        .on_wheel(on_wheel)
        .on_magnify(on_magnify)
        .child(background)
        .child(grid);

    if let Some(content) = state.world.content() {
        let surface = content.view(&*cx);
        let error_surface = content.surface_is_error() || content.error().is_some();
        let mut layer = el()
            .key(CONTENT_KEY)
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
