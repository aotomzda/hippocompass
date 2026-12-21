//! Native Rune view for the empty Hippocompass workspace.
//!
//! The tree contains exactly three structural layers, with no text, panels, toolbars, HUD,
//! overlays, menus, or placeholder widgets:
//!
//! - `editor.viewport`: clipped full-window viewport and native camera input target
//! - `editor.background`: screen-space, camera-independent background fill
//! - `editor.grid`: host-native adaptive world-space grid drawn in screen-space primitives
//!
//! Content added in Task 2 mounts above the grid inside the viewport.

use rune::tok;
use rune::{Cx, Drag, El, GesturePhase, MagnifyEvent, Phase, Tx, WheelEvent, canvas, col, el};

use crate::State;
use crate::grid::grid_shape;
use crate::input::wheel_is_zoom;

/// Stable key of the clipped full-window viewport.
pub const VIEWPORT_KEY: &str = "editor.viewport";
/// Stable key of the screen-space background fill layer.
pub const BACKGROUND_KEY: &str = "editor.background";
/// Stable key of the adaptive world-space grid layer.
pub const GRID_KEY: &str = "editor.grid";

/// Build the native view from host state and the current window size.
pub fn view(state: &State, cx: &mut Cx<State>) -> El {
    let (width, height) = cx.window_size();
    state.camera.set_viewport(width, height);
    let camera = state.camera.snapshot();
    let theme = tok::theme(cx.env().system_dark);
    let background = el()
        .key(BACKGROUND_KEY)
        .role("none")
        .absolute(0.0, 0.0)
        .size(camera.viewport_width, camera.viewport_height)
        .fill(theme.bg);
    let grid = canvas(grid_shape(&camera, theme.separator, theme.control_off))
        .key(GRID_KEY)
        .role("none")
        .absolute(0.0, 0.0)
        .size(camera.viewport_width, camera.viewport_height);
    let viewport = col()
        .key(VIEWPORT_KEY)
        .w_full()
        .h_full()
        .clip_rounded(0.0)
        .on_drag(on_drag)
        .on_wheel(on_wheel)
        .on_magnify(on_magnify)
        .child(background)
        .child(grid);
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
    let zoom_modifier = wheel_is_zoom(&event.mods, event.touch);
    let changed = state
        .camera
        .apply_wheel(event.dx, event.dy, zoom_modifier, [event.x, event.y]);
    if changed {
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
