//! Native Rune view for the Hippocompass workspace.
//!
//! With no tool mounted, the tree contains exactly three structural layers, with no content
//! VM, content layer, text, panels, toolbars, HUD, overlays, menus, or placeholder widgets
//! (the default workspace controller VM is invisible and never emits UI):
//!
//! - `editor.viewport`: clipped full-window viewport and native camera input target
//! - `editor.background`: screen-space, camera-independent background fill
//! - `editor.grid`: host-native adaptive world-space grid drawn in screen-space primitives
//!
//! The viewport surface geometry (`Rc<Viewport>`) is set from the window size on every view
//! build; the camera service supplies a canonical `ViewTransform` over that viewport, which
//! grid generation, visible bounds, input, and content placement all share.
//!
//! Wheel input is delivered as a raw payload to the default workspace controller's
//! `@app/input` signal under a camera continuous-input scope (so script camera commands are
//! coalesced for persistence). If dispatch reports false (controller absent/failed, unlistened,
//! or listener threw) and the camera pose is still unchanged, a minimal native fallback applies
//! the same default wheel policy using direct camera commands; a listener that already changed
//! the camera before throwing does not get the fallback applied on top. Drag and magnify remain
//! native handlers.
//!
//! When a content unit is mounted in `World`, its cached script surface is added
//! above the grid (and inside the clipped viewport) in a host-owned `editor.content` layer
//! carrying the canonical layer transform from `ViewTransform::layer_transform()`: origin
//! `(0, 0)`, scale `zoom`, offset from the view transform (never recomputed here). Camera-only
//! changes update this wrapper immediately; the script surface memo hits so no script VM is
//! entered. Framework error surfaces (the built-in error card after a compile/start failure or
//! a render-time throw) stay in screen space instead of receiving the world camera transform,
//! so they remain fully visible at any camera center/zoom.

use std::rc::Rc;

use rune::tok;
use rune::{
    Anim, Cx, Drag, El, GesturePhase, MagnifyEvent, Phase, Spring, Transition, Tx, WheelEvent,
    canvas, col, el,
};

use crate::State;
use crate::camera::CameraHandle;
use crate::grid::grid_shape;
use crate::input::wheel_zoom_factor;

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
    // view build. Active drags are skipped here and flushed on drag Up in `CameraHandle`.
    state.camera.flush_frame();
    viewport
}

fn on_drag(state: &mut State, drag: &mut Drag, tx: &mut Tx) {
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
    let camera = Rc::clone(&state.camera);
    let before = camera.view_state();
    let payload = wheel_input_payload(&event);
    let workspace = &state.workspace;
    let handled = camera.with_continuous_input(|| workspace.dispatch_input(&payload));
    if !handled && camera.view_state() == before {
        camera.with_continuous_input(|| fallback_wheel(&camera, &event));
    }
    if camera.view_state() != before {
        tx.instant();
    }
    if event.phase == GesturePhase::Ended {
        camera.flush();
    }
    true
}

/// Raw wheel payload delivered to the workspace controller's `@app/input` signal. Numeric
/// fields are sanitized to finite JSON numbers.
fn wheel_input_payload(event: &WheelEvent) -> serde_json::Value {
    serde_json::json!({
        "kind": "wheel",
        "x": finite(event.x),
        "y": finite(event.y),
        "dx": finite(event.dx),
        "dy": finite(event.dy),
        "mods": {
            "shift": event.mods.shift,
            "alt": event.mods.alt,
            "ctrl": event.mods.ctrl,
            "cmd": event.mods.cmd,
            "logo": event.mods.logo,
        },
        "touch": event.touch,
        "precise": event.precise,
        "notch": event.notch,
        "phase": match event.phase {
            GesturePhase::Began => "began",
            GesturePhase::Moved => "moved",
            GesturePhase::Ended => "ended",
        },
        "cancelled": event.cancelled,
        "momentum": event.momentum,
    })
}

/// Minimal native fallback wheel policy used only when the default workspace controller is
/// absent/failed or does not handle the event and dispatch left the camera pose unchanged:
/// pan for touch/precise, Shift/Alt, or horizontal-dominant deltas; otherwise zoom at the cursor
/// with the default factor. Callers run this inside `CameraHandle::with_continuous_input`.
fn fallback_wheel(camera: &CameraHandle, event: &WheelEvent) -> bool {
    if event.cancelled {
        return false;
    }
    let dx = finite(event.dx);
    let dy = finite(event.dy);
    if dx == 0.0 && dy == 0.0 {
        return false;
    }
    let pan =
        event.touch || event.precise || event.mods.shift || event.mods.alt || dx.abs() > dy.abs();
    if pan {
        camera.pan_by_screen_delta(dx, dy)
    } else {
        let factor = wheel_zoom_factor(dy);
        if factor == 1.0 {
            return false;
        }
        camera.zoom_at_screen([finite(event.x), finite(event.y)], factor)
    }
}

fn finite(value: f32) -> f32 {
    if value.is_finite() { value } else { 0.0 }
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

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{GesturePhase, Mods, WheelEvent};

    #[test]
    fn wheel_input_payload_has_raw_fields_and_finite_numbers() {
        let mods = Mods {
            shift: true,
            alt: true,
            ctrl: true,
            cmd: true,
            logo: true,
        };
        let event = WheelEvent::new(12.5, -8.25)
            .at(300.25, 200.75)
            .mods(mods)
            .touch(true)
            .precise(true)
            .notch(true)
            .phase(GesturePhase::Began)
            .cancelled(true)
            .momentum(true);
        let payload = wheel_input_payload(&event);
        assert_eq!(
            payload,
            serde_json::json!({
                "kind": "wheel",
                "x": 300.25,
                "y": 200.75,
                "dx": 12.5,
                "dy": -8.25,
                "mods": {
                    "shift": true,
                    "alt": true,
                    "ctrl": true,
                    "cmd": true,
                    "logo": true,
                },
                "touch": true,
                "precise": true,
                "notch": true,
                "phase": "began",
                "cancelled": true,
                "momentum": true,
            })
        );
        for (phase, name) in [
            (GesturePhase::Began, "began"),
            (GesturePhase::Moved, "moved"),
            (GesturePhase::Ended, "ended"),
        ] {
            let event = WheelEvent::new(0.0, 0.0).phase(phase);
            assert_eq!(wheel_input_payload(&event)["phase"], name);
        }
        let weird = WheelEvent::new(f32::NAN, f32::INFINITY).at(f32::NEG_INFINITY, f32::NAN);
        let payload = wheel_input_payload(&weird);
        for key in ["x", "y", "dx", "dy"] {
            assert_eq!(payload[key].as_f64(), Some(0.0), "{key} sanitized");
        }
    }
}
