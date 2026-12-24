mod common;

use std::fs;

use common::{TempDir, assert_close, wheel_factor};
use hippocompass_host::camera::ViewStore;
use hippocompass_host::{State, view};
use rune::{
    Env, GesturePhase, Key, KeyEvent, MagnifyEvent, Mods, PointerButton, PointerKind,
    PointerMetrics, Runtime, TouchPhase, WheelEvent,
};

fn temp_runtime(tag: &str) -> (TempDir, Runtime<State>) {
    let temp = TempDir::new(tag);
    let paths = temp.paths();
    fs::write(&paths.config, "{}\n").unwrap();
    let state = State::with_paths(paths);
    let mut rt = Runtime::new(state, view, (960.0, 640.0), Env::new(true, 1.0));
    rt.frame(0.0);
    (temp, rt)
}

/// Seed a persisted baseline camera at center [10, 20] and zoom 2, so a 40x30 viewport drag
/// pans to [-10, 5] and the state file can be compared byte-for-byte.
fn seeded_runtime(tag: &str) -> (TempDir, Runtime<State>, ViewStore, String) {
    let (temp, mut rt) = temp_runtime(tag);
    assert!(rt.state.camera.focus_point([10.0, 20.0], Some(2.0)));
    rt.frame(1.0 / 60.0);
    let store = ViewStore::new(rt.state.paths.state.clone());
    let baseline = fs::read_to_string(&rt.state.paths.state).unwrap();
    (temp, rt, store, baseline)
}

#[test]
fn middle_button_drag_pans_with_deferred_persistence_and_redraw() {
    let (_temp, mut rt, store, baseline) = seeded_runtime("gesture-middle-drag");
    let before = rt.state.camera.view_transform();
    let commits = rt.stats.commits;

    rt.pointer_move(480.0, 320.0);
    rt.button_down(480.0, 320.0, PointerButton::Middle);
    rt.pointer_move(520.0, 350.0);
    rt.frame(1.0 / 60.0);

    let mid = rt.state.camera.view_transform();
    assert_close(mid.center()[0], -10.0, 1e-3, "middle drag midpoint x");
    assert_close(mid.center()[1], 5.0, 1e-3, "middle drag midpoint y");
    assert_eq!(mid.zoom(), before.zoom(), "middle drag keeps zoom");
    assert!(rt.stats.commits > commits, "middle drag pans commit/redraw");
    assert!(rt.state.camera.has_pending_persist());
    assert_eq!(
        fs::read_to_string(&rt.state.paths.state).unwrap(),
        baseline,
        "middle drag Move must defer persistence while the button is held"
    );

    rt.button_up(520.0, 350.0, PointerButton::Middle);
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.camera.has_pending_persist());
    let saved = store.load();
    assert_close(saved.center_x, -10.0, 1e-3, "middle drag Up persists x");
    assert_close(saved.center_y, 5.0, 1e-3, "middle drag Up persists y");
    assert_eq!(saved.zoom, before.zoom(), "middle drag Up persists zoom");
    assert_ne!(
        fs::read_to_string(&rt.state.paths.state).unwrap(),
        baseline,
        "middle drag Up writes the final view state"
    );

    // Plain pointer movement after release does not pan.
    rt.pointer_move(600.0, 420.0);
    rt.frame(1.0 / 60.0);
    let after = rt.state.camera.view_transform();
    assert_close(after.center()[0], -10.0, 1e-3, "post-release move x");
    assert_close(after.center()[1], 5.0, 1e-3, "post-release move y");
}

#[test]
fn primary_drag_does_not_pan_or_persist() {
    let (_temp, mut rt, store, baseline) = seeded_runtime("gesture-primary-drag");
    let before = rt.state.camera.view_transform();

    rt.pointer_move(480.0, 320.0);
    rt.pointer_down(480.0, 320.0);
    rt.pointer_move(540.0, 380.0);
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.state.camera.view_transform(),
        before,
        "primary drag Move must not move the camera"
    );
    assert!(!rt.state.camera.has_pending_persist());
    assert_eq!(
        fs::read_to_string(&rt.state.paths.state).unwrap(),
        baseline,
        "primary drag Move must not rewrite the state file"
    );
    rt.pointer_up(540.0, 380.0);
    rt.frame(1.0 / 60.0);

    assert_eq!(
        rt.state.camera.view_transform(),
        before,
        "primary drag Up must not move the camera"
    );
    assert!(!rt.state.camera.has_pending_persist());
    assert_eq!(
        fs::read_to_string(&rt.state.paths.state).unwrap(),
        baseline,
        "primary drag must not rewrite the state file"
    );
    assert_eq!(
        store.load().center_x,
        10.0,
        "primary drag leaves persisted x"
    );
    assert_eq!(
        store.load().center_y,
        20.0,
        "primary drag leaves persisted y"
    );
    assert_eq!(store.load().zoom, 2.0, "primary drag leaves persisted zoom");
    assert!(!rt.pressing());

    // A no-button move after the primary drag still does nothing.
    rt.pointer_move(600.0, 420.0);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.camera.view_transform(), before);
}

#[test]
fn secondary_and_other_button_drags_do_not_pan() {
    let (_temp, mut rt, _store, baseline) = seeded_runtime("gesture-other-buttons");
    let before = rt.state.camera.view_transform();

    // Right/secondary drag.
    rt.pointer_move(480.0, 320.0);
    rt.secondary_down(480.0, 320.0);
    rt.pointer_move(540.0, 380.0);
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.state.camera.view_transform(),
        before,
        "secondary drag Move must not pan"
    );
    rt.secondary_up(540.0, 380.0);
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.state.camera.view_transform(),
        before,
        "secondary drag must not pan"
    );
    assert!(!rt.state.camera.has_pending_persist());
    assert_eq!(
        fs::read_to_string(&rt.state.paths.state).unwrap(),
        baseline,
        "secondary drag must not persist"
    );
    assert!(!rt.pressing());

    // Other non-opted-in buttons (Back/Forward) do not pan either.
    for button in [PointerButton::Back, PointerButton::Forward] {
        rt.pointer_move(480.0, 320.0);
        rt.button_down(480.0, 320.0, button);
        rt.pointer_move(540.0, 380.0);
        rt.frame(1.0 / 60.0);
        rt.button_up(540.0, 380.0, button);
        rt.frame(1.0 / 60.0);
        assert_eq!(
            rt.state.camera.view_transform(),
            before,
            "{button:?} drag must not pan"
        );
        assert!(!rt.state.camera.has_pending_persist());
        assert_eq!(
            fs::read_to_string(&rt.state.paths.state).unwrap(),
            baseline,
            "{button:?} drag must not persist"
        );
        assert!(!rt.pressing());
    }

    // Wheel and magnify handlers remain intact alongside middle-drag panning.
    let before_wheel = rt.state.camera.view_transform();
    rt.wheel_event(WheelEvent::new(0.0, 40.0).at(480.0, 320.0));
    rt.frame(1.0 / 60.0);
    assert!(
        rt.state.camera.zoom() != before_wheel.zoom(),
        "plain wheel still zooms"
    );

    let before_magnify = rt.state.camera.view_transform();
    rt.magnify_event(
        MagnifyEvent::new(0.25)
            .at(480.0, 320.0)
            .phase(GesturePhase::Began),
    );
    rt.magnify_event(
        MagnifyEvent::new(0.0)
            .at(480.0, 320.0)
            .phase(GesturePhase::Ended),
    );
    rt.frame(1.0 / 60.0);
    assert!(
        rt.state.camera.zoom() != before_magnify.zoom(),
        "magnify still zooms"
    );
}

#[test]
fn middle_click_without_movement_is_a_noop() {
    let (_temp, mut rt, _store, baseline) = seeded_runtime("gesture-middle-click");
    let before = rt.state.camera.view_transform();

    rt.pointer_move(480.0, 320.0);
    rt.button_down(480.0, 320.0, PointerButton::Middle);
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.state.camera.view_transform(),
        before,
        "middle Down alone changes nothing"
    );
    assert!(!rt.state.camera.has_pending_persist());
    rt.button_up(480.0, 320.0, PointerButton::Middle);
    rt.frame(1.0 / 60.0);

    assert_eq!(
        rt.state.camera.view_transform(),
        before,
        "middle click without movement does not pan"
    );
    assert!(!rt.state.camera.has_pending_persist());
    assert_eq!(
        fs::read_to_string(&rt.state.paths.state).unwrap(),
        baseline,
        "middle click must not rewrite the state file"
    );
    assert!(!rt.pressing(), "middle click must not leave a press held");

    // No stuck drag: a later no-button pointer move does not pan.
    rt.pointer_move(600.0, 420.0);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.camera.view_transform(), before);
    assert_eq!(fs::read_to_string(&rt.state.paths.state).unwrap(), baseline);
}

#[test]
fn middle_drag_release_ends_pan() {
    let (_temp, mut rt, store, baseline) = seeded_runtime("gesture-middle-release");
    let before = rt.state.camera.view_transform();

    rt.pointer_move(480.0, 320.0);
    rt.button_down(480.0, 320.0, PointerButton::Middle);
    rt.pointer_move(520.0, 350.0);
    rt.frame(1.0 / 60.0);
    let mid = rt.state.camera.view_transform();
    assert_close(mid.center()[0], -10.0, 1e-3, "drag midpoint x");
    assert_close(mid.center()[1], 5.0, 1e-3, "drag midpoint y");
    assert_eq!(
        fs::read_to_string(&rt.state.paths.state).unwrap(),
        baseline,
        "state deferred during middle drag"
    );

    rt.button_up(520.0, 350.0, PointerButton::Middle);
    rt.frame(1.0 / 60.0);
    let final_state = rt.state.camera.view_transform();
    assert_close(final_state.center()[0], -10.0, 1e-3, "final center x");
    assert_close(final_state.center()[1], 5.0, 1e-3, "final center y");
    assert_eq!(final_state.zoom(), before.zoom());
    assert!(!rt.state.camera.has_pending_persist());
    assert!(!rt.pressing());
    assert_close(store.load().center_x, -10.0, 1e-3, "final persisted x");
    assert_close(store.load().center_y, 5.0, 1e-3, "final persisted y");

    // Further no-button moves without a new middle press do not pan or persist.
    let saved_text = fs::read_to_string(&rt.state.paths.state).unwrap();
    for (x, y) in [(560.0, 390.0), (620.0, 430.0), (700.0, 500.0)] {
        rt.pointer_move(x, y);
        rt.frame(1.0 / 60.0);
        assert_eq!(
            rt.state.camera.view_transform(),
            final_state,
            "post-release move ({x}, {y}) must not pan"
        );
    }
    assert_eq!(
        fs::read_to_string(&rt.state.paths.state).unwrap(),
        saved_text,
        "post-release moves must not persist"
    );
}

#[test]
fn middle_drag_plus_off_center_wheel_zoom_release_preserves_anchor_without_snap() {
    let (_temp, mut rt, store, baseline) = seeded_runtime("gesture-drag-wheel-zoom-hold");
    rt.pointer_move(480.0, 320.0);
    rt.button_down(480.0, 320.0, PointerButton::Middle);
    rt.frame(1.0 / 60.0);
    let before = rt.state.camera.view_transform();
    let cursor = [620.0, 180.0];
    let anchor_before = before.viewport_to_world(cursor);

    rt.wheel_event(WheelEvent::new(0.0, 40.0).at(cursor[0], cursor[1]));
    rt.frame(1.0 / 60.0);
    let after_wheel = rt.state.camera.view_transform();
    assert_close(
        after_wheel.zoom(),
        before.zoom() * wheel_factor(40.0),
        1e-4,
        "off-center wheel zoom during middle hold",
    );
    let anchor_after = after_wheel.viewport_to_world(cursor);
    assert_close(anchor_after[0], anchor_before[0], 1e-3, "wheel anchor x");
    assert_close(anchor_after[1], anchor_before[1], 1e-3, "wheel anchor y");
    assert_ne!(
        after_wheel.center(),
        before.center(),
        "wheel zoom moves center to keep the cursor anchor fixed"
    );
    assert!(rt.state.camera.has_pending_persist());
    assert_eq!(
        fs::read_to_string(&rt.state.paths.state).unwrap(),
        baseline,
        "wheel during a held middle button defers persistence"
    );

    // Releasing the middle button without pointer movement must not snap back to the Down pose.
    rt.button_up(480.0, 320.0, PointerButton::Middle);
    rt.frame(1.0 / 60.0);
    let released = rt.state.camera.view_transform();
    assert_close(
        released.zoom(),
        after_wheel.zoom(),
        1e-4,
        "release keeps wheel zoom",
    );
    assert_close(
        released.center()[0],
        after_wheel.center()[0],
        1e-3,
        "release keeps wheel-anchored center x",
    );
    assert_close(
        released.center()[1],
        after_wheel.center()[1],
        1e-3,
        "release keeps wheel-anchored center y",
    );
    assert!(!rt.state.camera.has_pending_persist());
    assert!(!rt.pressing());
    let saved = store.load();
    assert_close(saved.center_x, released.center()[0], 1e-3, "saved x");
    assert_close(saved.center_y, released.center()[1], 1e-3, "saved y");
    assert_close(saved.zoom, released.zoom(), 1e-4, "saved zoom");
    assert_ne!(
        fs::read_to_string(&rt.state.paths.state).unwrap(),
        baseline,
        "drag Up persists the wheel-composed pose"
    );
}

#[test]
fn middle_drag_composes_wheel_zoom_and_continued_pointer_movement() {
    let (_temp, mut rt, store, baseline) = seeded_runtime("gesture-drag-wheel-move");
    rt.pointer_move(480.0, 320.0);
    rt.button_down(480.0, 320.0, PointerButton::Middle);
    rt.pointer_move(520.0, 350.0);
    rt.frame(1.0 / 60.0);
    assert_close(rt.state.camera.center()[0], -10.0, 1e-3, "drag midpoint x");
    assert_close(rt.state.camera.center()[1], 5.0, 1e-3, "drag midpoint y");

    let before_wheel = rt.state.camera.view_transform();
    let cursor = [640.0, 200.0];
    let anchor_before = before_wheel.viewport_to_world(cursor);
    rt.wheel_event(WheelEvent::new(0.0, 40.0).at(cursor[0], cursor[1]));
    rt.frame(1.0 / 60.0);
    let after_wheel = rt.state.camera.view_transform();
    let anchor_after = after_wheel.viewport_to_world(cursor);
    assert_close(anchor_after[0], anchor_before[0], 1e-3, "wheel anchor x");
    assert_close(anchor_after[1], anchor_before[1], 1e-3, "wheel anchor y");
    assert_close(
        after_wheel.zoom(),
        before_wheel.zoom() * wheel_factor(40.0),
        1e-4,
        "wheel zoom during drag",
    );
    assert_eq!(
        fs::read_to_string(&rt.state.paths.state).unwrap(),
        baseline,
        "wheel zoom during drag defers persistence"
    );
    let wheel_center = after_wheel.center();
    let wheel_zoom = after_wheel.zoom();

    // The next pointer move applies only the new cumulative delta (40, 30 -> 80, 60) at the new
    // zoom and from the wheel-adjusted center.
    rt.pointer_move(560.0, 380.0);
    rt.frame(1.0 / 60.0);
    let after_move = rt.state.camera.view_transform();
    assert_close(
        after_move.zoom(),
        wheel_zoom,
        1e-4,
        "continued drag keeps wheel zoom",
    );
    assert_close(
        after_move.center()[0],
        wheel_center[0] - 40.0 / wheel_zoom,
        1e-3,
        "continued pan x uses the new zoom",
    );
    assert_close(
        after_move.center()[1],
        wheel_center[1] - 30.0 / wheel_zoom,
        1e-3,
        "continued pan y uses the new zoom",
    );
    assert_eq!(
        fs::read_to_string(&rt.state.paths.state).unwrap(),
        baseline,
        "continued drag still defers persistence"
    );

    rt.button_up(560.0, 380.0, PointerButton::Middle);
    rt.frame(1.0 / 60.0);
    let released = rt.state.camera.view_transform();
    assert_close(
        released.center()[0],
        after_move.center()[0],
        1e-3,
        "release does not snap x",
    );
    assert_close(
        released.center()[1],
        after_move.center()[1],
        1e-3,
        "release does not snap y",
    );
    assert_close(released.zoom(), wheel_zoom, 1e-4, "release keeps zoom");
    assert!(!rt.state.camera.has_pending_persist());
    let saved = store.load();
    assert_close(saved.center_x, released.center()[0], 1e-3, "saved x");
    assert_close(saved.center_y, released.center()[1], 1e-3, "saved y");
    assert_close(saved.zoom, released.zoom(), 1e-4, "saved zoom");
    assert_ne!(
        fs::read_to_string(&rt.state.paths.state).unwrap(),
        baseline,
        "drag Up persists the composed pose"
    );
}

#[test]
fn wheel_pan_branches_during_middle_drag_are_not_undone() {
    let (_temp, mut rt, store, baseline) = seeded_runtime("gesture-drag-wheel-pan");
    rt.pointer_move(480.0, 320.0);
    rt.button_down(480.0, 320.0, PointerButton::Middle);
    rt.pointer_move(520.0, 350.0);
    rt.frame(1.0 / 60.0);
    let zoom = rt.state.camera.zoom();
    assert_eq!(zoom, 2.0, "seeded zoom");
    let mut expected = [-10.0, 5.0];

    let cases = [
        (
            "shift",
            WheelEvent::new(0.0, 40.0)
                .at(480.0, 320.0)
                .mods(Mods::SHIFT),
            [0.0, -40.0 / 2.0],
        ),
        (
            "alt",
            WheelEvent::new(0.0, 20.0).at(480.0, 320.0).mods(Mods::ALT),
            [0.0, -20.0 / 2.0],
        ),
        (
            "horizontal-dominant",
            WheelEvent::new(30.0, -10.0).at(480.0, 320.0),
            [-30.0 / 2.0, 10.0 / 2.0],
        ),
        (
            "precise",
            WheelEvent::new(0.0, 16.0).at(480.0, 320.0).precise(true),
            [0.0, -16.0 / 2.0],
        ),
        (
            "touch",
            WheelEvent::new(0.0, -8.0).at(480.0, 320.0).touch(true),
            [0.0, 8.0 / 2.0],
        ),
    ];
    for (label, event, delta) in cases {
        expected[0] += delta[0];
        expected[1] += delta[1];
        rt.wheel_event(event);
        rt.frame(1.0 / 60.0);
        let transform = rt.state.camera.view_transform();
        assert_eq!(transform.zoom(), zoom, "{label} wheel pan keeps zoom");
        assert_close(transform.center()[0], expected[0], 1e-3, label);
        assert_close(transform.center()[1], expected[1], 1e-3, label);
        assert!(
            rt.state.camera.has_pending_persist(),
            "{label} defers persistence"
        );
        assert_eq!(
            fs::read_to_string(&rt.state.paths.state).unwrap(),
            baseline,
            "{label} pan during drag must not write state"
        );
    }

    rt.button_up(520.0, 350.0, PointerButton::Middle);
    rt.frame(1.0 / 60.0);
    let released = rt.state.camera.view_transform();
    assert_close(
        released.center()[0],
        expected[0],
        1e-3,
        "release keeps pan x",
    );
    assert_close(
        released.center()[1],
        expected[1],
        1e-3,
        "release keeps pan y",
    );
    assert_eq!(released.zoom(), zoom);
    assert!(!rt.state.camera.has_pending_persist());
    let saved = store.load();
    assert_close(saved.center_x, expected[0], 1e-3, "saved x");
    assert_close(saved.center_y, expected[1], 1e-3, "saved y");
}

#[test]
fn wheel_ended_persistence_stays_deferred_during_middle_drag_and_flushes_on_release() {
    let (_temp, mut rt, store, baseline) = seeded_runtime("gesture-drag-wheel-ended");
    rt.pointer_move(480.0, 320.0);
    rt.button_down(480.0, 320.0, PointerButton::Middle);
    rt.pointer_move(520.0, 350.0);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.camera.has_pending_persist());

    let cursor = [660.0, 200.0];
    let before_wheel = rt.state.camera.view_transform();
    let anchor_before = before_wheel.viewport_to_world(cursor);
    rt.wheel_event(
        WheelEvent::new(0.0, 40.0)
            .at(cursor[0], cursor[1])
            .phase(GesturePhase::Ended),
    );
    rt.frame(1.0 / 60.0);
    let after_zoom = rt.state.camera.view_transform();
    let anchor_after = after_zoom.viewport_to_world(cursor);
    assert_close(anchor_after[0], anchor_before[0], 1e-3, "zoom anchor x");
    assert_close(anchor_after[1], anchor_before[1], 1e-3, "zoom anchor y");
    assert_close(
        after_zoom.zoom(),
        before_wheel.zoom() * wheel_factor(40.0),
        1e-4,
        "ended wheel zoom during drag",
    );
    assert!(rt.state.camera.has_pending_persist());
    assert_eq!(
        fs::read_to_string(&rt.state.paths.state).unwrap(),
        baseline,
        "wheel Ended during drag must not write state"
    );

    let zoom = after_zoom.zoom();
    let before_pan = after_zoom.center();
    rt.wheel_event(
        WheelEvent::new(0.0, 20.0)
            .at(480.0, 320.0)
            .mods(Mods::SHIFT)
            .phase(GesturePhase::Ended),
    );
    rt.frame(1.0 / 60.0);
    let after_pan = rt.state.camera.view_transform();
    assert_close(after_pan.center()[0], before_pan[0], 1e-3, "pan keeps x");
    assert_close(
        after_pan.center()[1],
        before_pan[1] - 20.0 / zoom,
        1e-3,
        "pan y at the wheel zoom",
    );
    assert_eq!(after_pan.zoom(), zoom);
    assert!(rt.state.camera.has_pending_persist());
    assert_eq!(
        fs::read_to_string(&rt.state.paths.state).unwrap(),
        baseline,
        "ended pan during drag must not write state"
    );

    // Further pointer movement composes with the wheel changes and remains deferred.
    let pan_center = after_pan.center();
    rt.pointer_move(540.0, 380.0);
    rt.frame(1.0 / 60.0);
    let after_move = rt.state.camera.view_transform();
    assert_close(
        after_move.center()[0],
        pan_center[0] - 20.0 / zoom,
        1e-3,
        "composed drag x",
    );
    assert_close(
        after_move.center()[1],
        pan_center[1] - 30.0 / zoom,
        1e-3,
        "composed drag y",
    );
    assert!(rt.state.camera.has_pending_persist());
    assert_eq!(
        fs::read_to_string(&rt.state.paths.state).unwrap(),
        baseline,
        "drag movement during drag must stay deferred"
    );

    rt.button_up(540.0, 380.0, PointerButton::Middle);
    rt.frame(1.0 / 60.0);
    let released = rt.state.camera.view_transform();
    assert_close(
        released.center()[0],
        after_move.center()[0],
        1e-3,
        "final x",
    );
    assert_close(
        released.center()[1],
        after_move.center()[1],
        1e-3,
        "final y",
    );
    assert_close(released.zoom(), zoom, 1e-4, "final zoom");
    assert!(!rt.state.camera.has_pending_persist());
    assert_ne!(
        fs::read_to_string(&rt.state.paths.state).unwrap(),
        baseline,
        "drag Up writes the final composed state"
    );
    let saved = store.load();
    assert_close(saved.center_x, released.center()[0], 1e-3, "saved x");
    assert_close(saved.center_y, released.center()[1], 1e-3, "saved y");
    assert_close(saved.zoom, released.zoom(), 1e-4, "saved zoom");
}

#[test]
fn middle_drag_cancellation_restores_start_and_persists() {
    let (_temp, mut rt, store, baseline) = seeded_runtime("gesture-middle-cancel");
    let before = rt.state.camera.view_transform();
    let before_state = store.load();

    rt.pointer_move(480.0, 320.0);
    rt.button_down(480.0, 320.0, PointerButton::Middle);
    rt.pointer_move(580.0, 420.0);
    rt.frame(1.0 / 60.0);
    assert_ne!(
        rt.state.camera.center(),
        before.center(),
        "middle drag moved before cancellation"
    );
    assert!(rt.state.camera.has_pending_persist());
    assert_eq!(fs::read_to_string(&rt.state.paths.state).unwrap(), baseline);

    rt.cancel_pointer();
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.state.camera.view_transform(),
        before,
        "cancelled middle drag restores the start center"
    );
    assert!(!rt.state.camera.has_pending_persist());
    assert_eq!(store.load(), before_state);
    assert_eq!(
        fs::read_to_string(&rt.state.paths.state).unwrap(),
        baseline,
        "cancelled drag persists the restored start state"
    );
    assert!(!rt.pressing());

    // No stuck drag after cancellation.
    rt.pointer_move(600.0, 420.0);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.camera.view_transform(), before);

    // Escape also cancels a held middle-button drag and restores/persists the start state.
    rt.pointer_move(480.0, 320.0);
    rt.button_down(480.0, 320.0, PointerButton::Middle);
    rt.pointer_move(580.0, 420.0);
    rt.frame(1.0 / 60.0);
    assert_ne!(rt.state.camera.center(), before.center());
    rt.key(KeyEvent::from(Key::Escape));
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.state.camera.view_transform(),
        before,
        "Escape cancels the middle drag and restores the start center"
    );
    assert!(!rt.state.camera.has_pending_persist());
    assert_eq!(store.load(), before_state, "Escape persists restored state");
    assert!(!rt.pressing());
    rt.button_up(580.0, 420.0, PointerButton::Middle);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.camera.view_transform(), before);
}

#[test]
fn touch_and_pen_drags_do_not_pan_and_middle_drag_still_works() {
    let (_temp, mut rt, store, baseline) = seeded_runtime("gesture-touch-pen");
    let before = rt.state.camera.view_transform();

    // Stylus/pen contact drag (primary pointer kind Pen) must not pan.
    let pen_metrics = Some(PointerMetrics::new().with_pressure(0.4));
    rt.pointer_move_with(480.0, 320.0, PointerKind::Pen, 7, pen_metrics);
    rt.pointer_down_with(480.0, 320.0, PointerKind::Pen, 7, pen_metrics);
    rt.pointer_move_with(540.0, 380.0, PointerKind::Pen, 7, pen_metrics);
    rt.frame(1.0 / 60.0);
    rt.pointer_up_with(540.0, 380.0, PointerKind::Pen, 7, pen_metrics);
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.state.camera.view_transform(),
        before,
        "pen drag must not pan"
    );
    assert!(!rt.state.camera.has_pending_persist());
    assert_eq!(
        fs::read_to_string(&rt.state.paths.state).unwrap(),
        baseline,
        "pen drag must not persist"
    );
    assert!(!rt.pressing());

    // Direct finger touch drag must not pan either.
    rt.touch(1, TouchPhase::Started, 400.0, 300.0, 0.0);
    rt.touch(1, TouchPhase::Moved, 460.0, 360.0, 0.02);
    rt.frame(1.0 / 60.0);
    rt.touch(1, TouchPhase::Ended, 460.0, 360.0, 0.04);
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.state.camera.view_transform(),
        before,
        "touch drag must not pan"
    );
    assert!(!rt.state.camera.has_pending_persist());
    assert_eq!(
        fs::read_to_string(&rt.state.paths.state).unwrap(),
        baseline,
        "touch drag must not persist"
    );
    assert!(!rt.pressing());

    // A subsequent mouse middle-button drag still pans normally.
    rt.pointer_move(480.0, 320.0);
    rt.button_down(480.0, 320.0, PointerButton::Middle);
    rt.pointer_move(520.0, 350.0);
    rt.button_up(520.0, 350.0, PointerButton::Middle);
    rt.frame(1.0 / 60.0);
    let after = rt.state.camera.view_transform();
    assert_close(
        after.center()[0],
        -10.0,
        1e-3,
        "middle drag after pen/touch x",
    );
    assert_close(
        after.center()[1],
        5.0,
        1e-3,
        "middle drag after pen/touch y",
    );
    assert_eq!(after.zoom(), before.zoom());
    assert_close(
        store.load().center_x,
        -10.0,
        1e-3,
        "persisted after pen/touch x",
    );
    assert_close(
        store.load().center_y,
        5.0,
        1e-3,
        "persisted after pen/touch y",
    );
}

#[test]
fn pointer_leave_during_middle_drag_does_not_leave_a_stuck_drag() {
    let (_temp, mut rt, store, baseline) = seeded_runtime("gesture-pointer-leave");
    let before = rt.state.camera.view_transform();

    rt.pointer_move(480.0, 320.0);
    rt.button_down(480.0, 320.0, PointerButton::Middle);
    rt.pointer_move(520.0, 350.0);
    rt.frame(1.0 / 60.0);
    assert_ne!(rt.state.camera.center(), before.center());
    assert_eq!(fs::read_to_string(&rt.state.paths.state).unwrap(), baseline);

    // Rune keeps pointer capture across leave; the release at the captured point finishes the
    // pan instead of leaving the drag stuck, and the release persists the final state.
    rt.pointer_leave();
    rt.button_up(520.0, 350.0, PointerButton::Middle);
    rt.frame(1.0 / 60.0);
    assert!(!rt.pressing(), "pointer leave plus release ends the drag");
    let finished = rt.state.camera.view_transform();
    assert_close(finished.center()[0], -10.0, 1e-3, "finished center x");
    assert_close(finished.center()[1], 5.0, 1e-3, "finished center y");
    assert!(!rt.state.camera.has_pending_persist());
    assert_close(
        store.load().center_x,
        -10.0,
        1e-3,
        "leave-release persisted x",
    );
    assert_close(
        store.load().center_y,
        5.0,
        1e-3,
        "leave-release persisted y",
    );

    // No stickiness: later moves without a new middle press do not pan.
    rt.pointer_move(600.0, 420.0);
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.state.camera.view_transform(),
        finished,
        "moves after leave-release must not pan"
    );

    // A fresh middle drag from the new center still works.
    rt.pointer_move(480.0, 320.0);
    rt.button_down(480.0, 320.0, PointerButton::Middle);
    rt.pointer_move(500.0, 330.0);
    rt.button_up(500.0, 330.0, PointerButton::Middle);
    rt.frame(1.0 / 60.0);
    let fresh = rt.state.camera.view_transform();
    assert_close(fresh.center()[0], -20.0, 1e-3, "fresh middle drag x");
    assert_close(fresh.center()[1], 0.0, 1e-3, "fresh middle drag y");
}
