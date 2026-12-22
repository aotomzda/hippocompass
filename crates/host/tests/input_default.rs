mod common;

use std::fs;
use std::rc::Rc;

use common::{TempDir, assert_close, assert_rect_close, wheel_factor};
use hippocompass_host::camera::{Camera, CameraHandle, MAX_ZOOM, MIN_ZOOM, ViewStore};
use hippocompass_host::input::apply_wheel_default;
use hippocompass_host::view::{BACKGROUND_KEY, GRID_KEY, VIEWPORT_KEY};
use hippocompass_host::viewport::{ViewTransform, Viewport};
use hippocompass_host::{State, view};
use rune::{Env, GesturePhase, MagnifyEvent, Mods, PointerButton, Runtime, WheelEvent};

fn test_handle(width: f32, height: f32) -> Rc<CameraHandle> {
    let viewport = Rc::new(Viewport::new(width, height));
    CameraHandle::new(Camera::new(), None, viewport)
}

fn runtime(state: State, width: f32, height: f32) -> Runtime<State> {
    Runtime::new(state, view, (width, height), Env::new(true, 1.0))
}

fn assert_native_empty_view(rt: &Runtime<State>, label: &str) {
    let elements = rt.elements();
    let keys: Vec<String> = elements
        .iter()
        .filter_map(|element| element.key.clone())
        .collect();
    assert_eq!(
        keys.len(),
        3,
        "{label}: expected exactly three native layers: {keys:?}"
    );
    for expected in [VIEWPORT_KEY, BACKGROUND_KEY, GRID_KEY] {
        assert!(
            keys.iter().any(|key| key == expected),
            "{label}: missing {expected}"
        );
    }
    assert!(
        elements
            .iter()
            .all(|element| element.text.is_none() && element.label.is_none() && !element.focusable),
        "{label}: native empty workspace must have no text/labels/focusable controls"
    );
    let viewport = elements
        .iter()
        .find(|element| element.key.as_deref() == Some(VIEWPORT_KEY))
        .unwrap();
    assert!(viewport.clips, "{label}: viewport stays clipped");
    assert_rect_close(viewport.rect, [0.0, 0.0, 960.0, 640.0], 0.01);
}

fn assert_zoom_anchor(
    rt: &Runtime<State>,
    before: ViewTransform,
    cursor: [f32; 2],
    expected_zoom: f32,
    label: &str,
) {
    let after = rt.state.camera.view_transform();
    assert_close(after.zoom(), expected_zoom, 1e-4, label);
    let world_before = before.viewport_to_world(cursor);
    let world_after = after.viewport_to_world(cursor);
    assert_close(world_after[0], world_before[0], 2e-2, label);
    assert_close(world_after[1], world_before[1], 2e-2, label);
}

#[test]
fn apply_wheel_default_zoom_pan_rules_and_edge_cases() {
    let camera = test_handle(960.0, 640.0);
    assert!(camera.focus_point([20.0, -10.0], Some(1.5)));
    let cursor = [640.0, 220.0];
    let start = camera.view_transform();
    let start_world = start.viewport_to_world(cursor);

    // Plain vertical wheel zooms at the cursor with the symmetric exponential factor.
    assert!(apply_wheel_default(
        &camera,
        &WheelEvent::new(0.0, 40.0).at(cursor[0], cursor[1])
    ));
    let zoomed_in = camera.view_transform();
    assert_close(
        zoomed_in.zoom(),
        start.zoom() * wheel_factor(40.0),
        1e-4,
        "plain wheel zoom in",
    );
    let anchor_after = zoomed_in.viewport_to_world(cursor);
    assert_close(anchor_after[0], start_world[0], 1e-2, "zoom in anchor x");
    assert_close(anchor_after[1], start_world[1], 1e-2, "zoom in anchor y");

    assert!(apply_wheel_default(
        &camera,
        &WheelEvent::new(0.0, -40.0).at(cursor[0], cursor[1])
    ));
    let zoomed_out = camera.view_transform();
    assert_close(
        zoomed_out.zoom(),
        start.zoom(),
        1e-4,
        "opposite wheel pair returns zoom",
    );
    assert_close(
        zoomed_out.center()[0],
        start.center()[0],
        1e-3,
        "opposite wheel pair returns center x",
    );
    assert_close(
        zoomed_out.center()[1],
        start.center()[1],
        1e-3,
        "opposite wheel pair returns center y",
    );

    // Cmd/Ctrl plain wheel uses the same zoom branch.
    for (mods, label) in [(Mods::CMD, "cmd"), (Mods::CTRL, "ctrl")] {
        let before = camera.view_transform();
        assert!(apply_wheel_default(
            &camera,
            &WheelEvent::new(0.0, 40.0)
                .at(cursor[0], cursor[1])
                .mods(mods)
        ));
        let after = camera.view_transform();
        assert_close(
            after.zoom(),
            before.zoom() * wheel_factor(40.0),
            1e-4,
            label,
        );
    }

    // Shift/Alt, touch/precise, and horizontal-dominant wheel input pans instead of zooming.
    let before = camera.view_transform();
    assert!(apply_wheel_default(
        &camera,
        &WheelEvent::new(30.0, -50.0)
            .at(480.0, 320.0)
            .mods(Mods::SHIFT)
    ));
    let after = camera.view_transform();
    assert_eq!(after.zoom(), before.zoom(), "shift wheel keeps zoom");
    assert_close(
        after.center()[0],
        before.center()[0] - 30.0 / before.zoom(),
        1e-3,
        "shift wheel pans x",
    );
    assert_close(
        after.center()[1],
        before.center()[1] + 50.0 / before.zoom(),
        1e-3,
        "shift wheel pans y",
    );

    let before = camera.view_transform();
    assert!(apply_wheel_default(
        &camera,
        &WheelEvent::new(0.0, 20.0).at(480.0, 320.0).mods(Mods::ALT)
    ));
    let after = camera.view_transform();
    assert_eq!(after.zoom(), before.zoom(), "alt wheel keeps zoom");
    assert_close(
        after.center()[1],
        before.center()[1] - 20.0 / before.zoom(),
        1e-3,
        "alt wheel pans y",
    );

    let before = camera.view_transform();
    assert!(apply_wheel_default(
        &camera,
        &WheelEvent::new(10.0, -20.0)
            .at(480.0, 320.0)
            .mods(Mods::CMD)
            .touch(true)
    ));
    let after = camera.view_transform();
    assert_eq!(after.zoom(), before.zoom(), "touch wheel keeps zoom");
    assert_close(
        after.center()[0],
        before.center()[0] - 10.0 / before.zoom(),
        1e-3,
        "touch wheel pans x",
    );
    assert_close(
        after.center()[1],
        before.center()[1] + 20.0 / before.zoom(),
        1e-3,
        "touch wheel pans y",
    );

    let before = camera.view_transform();
    assert!(apply_wheel_default(
        &camera,
        &WheelEvent::new(12.0, -8.0).at(480.0, 320.0).precise(true)
    ));
    let after = camera.view_transform();
    assert_eq!(after.zoom(), before.zoom(), "precise wheel keeps zoom");
    assert_close(
        after.center()[0],
        before.center()[0] - 12.0 / before.zoom(),
        1e-3,
        "precise wheel pans x",
    );
    assert_close(
        after.center()[1],
        before.center()[1] + 8.0 / before.zoom(),
        1e-3,
        "precise wheel pans y",
    );

    let before = camera.view_transform();
    assert!(apply_wheel_default(
        &camera,
        &WheelEvent::new(24.0, -10.0).at(480.0, 320.0)
    ));
    let after = camera.view_transform();
    assert_eq!(after.zoom(), before.zoom(), "horizontal wheel keeps zoom");
    assert_close(
        after.center()[0],
        before.center()[0] - 24.0 / before.zoom(),
        1e-3,
        "horizontal wheel pans x",
    );
    assert_close(
        after.center()[1],
        before.center()[1] + 10.0 / before.zoom(),
        1e-3,
        "horizontal wheel pans y",
    );

    // Cancelled, zero-delta, and non-finite-delta events are ignored or sanitized.
    let before = camera.view_transform();
    assert!(!apply_wheel_default(
        &camera,
        &WheelEvent::new(0.0, 40.0)
            .at(480.0, 320.0)
            .phase(GesturePhase::Ended)
            .cancelled(true)
    ));
    assert!(!apply_wheel_default(
        &camera,
        &WheelEvent::new(0.0, 0.0).at(480.0, 320.0)
    ));
    assert!(!apply_wheel_default(
        &camera,
        &WheelEvent::new(0.0, f32::NAN).at(480.0, 320.0)
    ));
    assert!(!apply_wheel_default(
        &camera,
        &WheelEvent::new(f32::NAN, f32::INFINITY).at(480.0, 320.0)
    ));
    assert_eq!(
        camera.view_transform(),
        before,
        "ignored wheel events change nothing"
    );

    // Non-finite axis values sanitize to zero rather than poisoning the camera; a non-finite
    // anchor sanitizes to (0, 0).
    assert!(apply_wheel_default(
        &camera,
        &WheelEvent::new(10.0, f32::NAN).at(480.0, 320.0)
    ));
    let after = camera.view_transform();
    assert_close(
        after.center()[0],
        before.center()[0] - 10.0 / before.zoom(),
        1e-3,
        "non-finite dy sanitized to horizontal pan",
    );
    let before = camera.view_transform();
    let zero_world = before.viewport_to_world([0.0, 0.0]);
    assert!(apply_wheel_default(
        &camera,
        &WheelEvent::new(0.0, 40.0).at(f32::NAN, f32::INFINITY)
    ));
    let after = camera.view_transform();
    assert!(after.zoom() > before.zoom(), "sanitized anchor still zooms");
    let zero_world_after = after.viewport_to_world([0.0, 0.0]);
    assert_close(
        zero_world_after[0],
        zero_world[0],
        1e-2,
        "sanitized anchor x",
    );
    assert_close(
        zero_world_after[1],
        zero_world[1],
        1e-2,
        "sanitized anchor y",
    );
    assert!(
        after.center().iter().all(|value| value.is_finite()),
        "camera stays finite"
    );

    // Extreme deltas saturate the factor and camera clamps.
    let clamp_camera = test_handle(960.0, 640.0);
    assert!(apply_wheel_default(
        &clamp_camera,
        &WheelEvent::new(0.0, 1.0e9).at(cursor[0], cursor[1])
    ));
    assert_eq!(clamp_camera.zoom(), MAX_ZOOM);
    assert!(apply_wheel_default(
        &clamp_camera,
        &WheelEvent::new(0.0, -1.0e9).at(cursor[0], cursor[1])
    ));
    assert!(apply_wheel_default(
        &clamp_camera,
        &WheelEvent::new(0.0, -1.0e9).at(cursor[0], cursor[1])
    ));
    assert_eq!(clamp_camera.zoom(), MIN_ZOOM);
}

#[test]
fn native_wheel_default_on_empty_workspace_handles_zoom_pan_clamp_drag_and_magnify() {
    let temp = TempDir::new("native-wheel-default");
    let paths = temp.paths();
    fs::write(&paths.config, "{}\n").unwrap();
    let state = State::with_paths(paths.clone());
    assert!(state.content().is_none());
    assert!(state.root_scene.content_id().is_none());
    assert!(
        state.logs().is_empty(),
        "empty workspace with no content has no script VM logs: {:?}",
        state.logs()
    );

    let mut rt = runtime(state, 960.0, 640.0);
    rt.frame(0.0);
    assert_native_empty_view(&rt, "empty workspace");
    let store = ViewStore::new(paths.state.clone());

    let cursor = [640.0, 220.0];
    let before = rt.state.camera.view_transform();
    rt.wheel_event(WheelEvent::new(0.0, 40.0).at(cursor[0], cursor[1]));
    rt.frame(1.0 / 60.0);
    assert_zoom_anchor(
        &rt,
        before,
        cursor,
        before.zoom() * wheel_factor(40.0),
        "plain wheel zoom in",
    );
    assert_close(
        store.load().zoom,
        rt.state.camera.zoom(),
        1e-4,
        "wheel zoom persisted",
    );
    assert!(!rt.state.camera.has_pending_persist());

    let before = rt.state.camera.view_transform();
    rt.wheel_event(WheelEvent::new(0.0, -40.0).at(cursor[0], cursor[1]));
    rt.frame(1.0 / 60.0);
    assert_zoom_anchor(
        &rt,
        before,
        cursor,
        before.zoom() * wheel_factor(-40.0),
        "plain wheel zoom out",
    );

    // Shift, touch, and horizontal-dominant wheel input pan instead of zooming.
    let before = rt.state.camera.view_transform();
    rt.wheel_event(
        WheelEvent::new(0.0, -30.0)
            .at(480.0, 320.0)
            .mods(Mods::SHIFT),
    );
    rt.frame(1.0 / 60.0);
    let after = rt.state.camera.view_transform();
    assert_eq!(after.zoom(), before.zoom(), "shift wheel keeps zoom");
    assert_close(
        after.center()[1],
        before.center()[1] + 30.0 / before.zoom(),
        1e-3,
        "shift wheel pans y",
    );

    let before = rt.state.camera.view_transform();
    rt.wheel_event(WheelEvent::new(0.0, -20.0).at(480.0, 320.0).touch(true));
    rt.frame(1.0 / 60.0);
    let after = rt.state.camera.view_transform();
    assert_eq!(after.zoom(), before.zoom(), "touch wheel keeps zoom");
    assert_close(
        after.center()[1],
        before.center()[1] + 20.0 / before.zoom(),
        1e-3,
        "touch wheel pans y",
    );

    let before = rt.state.camera.view_transform();
    rt.wheel_event(WheelEvent::new(24.0, -10.0).at(480.0, 320.0));
    rt.frame(1.0 / 60.0);
    let after = rt.state.camera.view_transform();
    assert_eq!(after.zoom(), before.zoom(), "horizontal wheel keeps zoom");
    assert_close(
        after.center()[0],
        before.center()[0] - 24.0 / before.zoom(),
        1e-3,
        "horizontal wheel pans x",
    );

    // Native middle-button drag still pans.
    let before_drag = rt.state.camera.view_transform();
    rt.pointer_move(480.0, 320.0);
    rt.button_down(480.0, 320.0, PointerButton::Middle);
    rt.pointer_move(520.0, 350.0);
    rt.button_up(520.0, 350.0, PointerButton::Middle);
    rt.frame(1.0 / 60.0);
    let after_drag = rt.state.camera.view_transform();
    assert_close(
        after_drag.center()[0],
        before_drag.center()[0] - 40.0 / before_drag.zoom(),
        1e-3,
        "native middle drag pans x",
    );
    assert_close(
        after_drag.center()[1],
        before_drag.center()[1] - 30.0 / before_drag.zoom(),
        1e-3,
        "native middle drag pans y",
    );
    assert_close(
        store.load().center_x,
        after_drag.center()[0],
        1e-3,
        "middle drag persisted",
    );

    // Native magnify still works.
    let cursor = [300.0, 420.0];
    let before = rt.state.camera.view_transform();
    rt.magnify_event(
        MagnifyEvent::new(0.25)
            .at(cursor[0], cursor[1])
            .phase(GesturePhase::Began),
    );
    rt.magnify_event(
        MagnifyEvent::new(0.0)
            .at(cursor[0], cursor[1])
            .phase(GesturePhase::Ended),
    );
    rt.frame(1.0 / 60.0);
    assert_zoom_anchor(&rt, before, cursor, before.zoom() * 1.25, "native magnify");

    // Extreme wheel deltas still hit the camera's zoom clamps.
    for _ in 0..16 {
        rt.wheel_event(WheelEvent::new(0.0, 1.0e9).at(cursor[0], cursor[1]));
        rt.frame(1.0 / 60.0);
    }
    assert_eq!(rt.state.camera.zoom(), MAX_ZOOM);
    for _ in 0..16 {
        rt.wheel_event(WheelEvent::new(0.0, -1.0e9).at(cursor[0], cursor[1]));
        rt.frame(1.0 / 60.0);
    }
    assert_eq!(rt.state.camera.zoom(), MIN_ZOOM);

    // Non-finite deltas are ignored.
    let before = rt.state.camera.view_transform();
    rt.wheel_event(WheelEvent::new(0.0, f32::NAN).at(cursor[0], cursor[1]));
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.state.camera.view_transform(),
        before,
        "native wheel ignores non-finite dy"
    );

    assert_native_empty_view(&rt, "after native input");
    assert!(rt.state.content().is_none());
    assert!(rt.state.root_scene.content_id().is_none());
    assert!(
        rt.state.logs().is_empty(),
        "native wheel input never creates or logs a script VM: {:?}",
        rt.state.logs()
    );
    assert_close(
        store.load().zoom,
        rt.state.camera.zoom(),
        1e-4,
        "final wheel state persisted",
    );
}
