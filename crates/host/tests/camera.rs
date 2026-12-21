mod common;

use std::path::PathBuf;

use common::{TempDir, assert_close};
use hippocompass_host::State;
use hippocompass_host::camera::{
    Camera, CameraHandle, MAX_ZOOM, MIN_ZOOM, Rect, VIEW_STATE_SCHEMA_VERSION, ViewState, ViewStore,
};
use hippocompass_host::input::{
    drag_begin, drag_end, drag_move, drag_pan_center, magnify_zoom_factor, wheel_is_zoom,
    wheel_zoom_factor,
};
use hippocompass_host::paths::Paths;
use rune::Mods;

#[test]
fn world_screen_roundtrip_and_pan() {
    let mut camera = Camera::new(960.0, 640.0);
    assert_eq!(camera.center(), [0.0, 0.0]);
    assert_eq!(camera.zoom(), 1.0);
    assert_eq!(camera.viewport(), [960.0, 640.0]);

    assert!(camera.focus_point([120.0, -40.0], Some(2.0)));
    let snapshot = camera.snapshot();
    let center_screen = snapshot.world_to_screen([120.0, -40.0]);
    assert_close(
        center_screen[0],
        480.0,
        1e-4,
        "center x maps to viewport center",
    );
    assert_close(
        center_screen[1],
        320.0,
        1e-4,
        "center y maps to viewport center",
    );

    let world = [177.5, -12.25];
    let screen = snapshot.world_to_screen(world);
    let back = snapshot.screen_to_world(screen);
    assert_close(back[0], world[0], 1e-4, "world -> screen -> world x");
    assert_close(back[1], world[1], 1e-4, "world -> screen -> world y");

    let screen = [13.0, 599.0];
    let world = snapshot.screen_to_world(screen);
    let back = snapshot.world_to_screen(world);
    assert_close(back[0], screen[0], 1e-4, "screen -> world -> screen x");
    assert_close(back[1], screen[1], 1e-4, "screen -> world -> screen y");

    // Screen delta (40, -20) moves content by that delta: center moves by negative delta / zoom.
    assert!(camera.pan_by_screen_delta(40.0, -20.0));
    assert_close(camera.center()[0], 100.0, 1e-4, "pan x");
    assert_close(camera.center()[1], -30.0, 1e-4, "pan y");
    assert!(
        !camera.pan_by_screen_delta(0.0, 0.0),
        "zero pan changes nothing"
    );

    let before = camera.snapshot().world_to_screen([150.0, 0.0]);
    assert!(camera.pan_by_screen_delta(25.0, -15.0));
    let after = camera.snapshot().world_to_screen([150.0, 0.0]);
    assert_close(
        after[0] - before[0],
        25.0,
        1e-3,
        "world content follows pan x",
    );
    assert_close(
        after[1] - before[1],
        -15.0,
        1e-3,
        "world content follows pan y",
    );
}

#[test]
fn zoom_at_cursor_keeps_world_point_fixed_and_clamps() {
    let mut camera = Camera::new(960.0, 640.0);
    camera.focus_point([12.0, -7.0], Some(1.5));
    let cursor = [700.0, 180.0];
    let world_before = camera.snapshot().screen_to_world(cursor);

    assert!(camera.zoom_at_screen(cursor, 1.25));
    assert_close(camera.zoom(), 1.875, 1e-4, "zoom multiplied");
    let snapshot = camera.snapshot();
    let world_after = snapshot.screen_to_world(cursor);
    assert_close(world_after[0], world_before[0], 1e-3, "anchor world x");
    assert_close(world_after[1], world_before[1], 1e-3, "anchor world y");
    let screen_after = snapshot.world_to_screen(world_before);
    assert_close(screen_after[0], cursor[0], 1e-3, "anchor screen x");
    assert_close(screen_after[1], cursor[1], 1e-3, "anchor screen y");

    // Clamp in and out; the anchor remains fixed while zoom saturates.
    for _ in 0..64 {
        camera.zoom_at_screen(cursor, 2.0);
    }
    assert_eq!(camera.zoom(), MAX_ZOOM);
    let world_max = camera.snapshot().screen_to_world(cursor);
    assert_close(
        world_max[0],
        world_before[0],
        5e-3,
        "anchor held at max zoom x",
    );
    assert_close(
        world_max[1],
        world_before[1],
        5e-3,
        "anchor held at max zoom y",
    );

    for _ in 0..64 {
        camera.zoom_at_screen(cursor, 0.5);
    }
    assert_eq!(camera.zoom(), MIN_ZOOM);
    let world_min = camera.snapshot().screen_to_world(cursor);
    assert_close(
        world_min[0],
        world_before[0],
        5e-3,
        "anchor held at min zoom x",
    );
    assert_close(
        world_min[1],
        world_before[1],
        5e-3,
        "anchor held at min zoom y",
    );

    // Invalid factors are ignored.
    let snapshot = camera.snapshot();
    assert!(!camera.zoom_at_screen(cursor, 0.0));
    assert!(!camera.zoom_at_screen(cursor, -1.0));
    assert!(!camera.zoom_at_screen(cursor, f32::NAN));
    assert!(!camera.zoom_at_screen(cursor, f32::INFINITY));
    assert!(!camera.zoom_at_screen(cursor, f32::NEG_INFINITY));
    assert_eq!(camera.snapshot(), snapshot);

    // A non-finite anchor falls back to the viewport center instead of failing.
    let zoom_before = camera.zoom();
    assert!(camera.zoom_at_screen([f32::NAN, f32::INFINITY], 2.0));
    assert_close(
        camera.zoom(),
        zoom_before * 2.0,
        1e-4,
        "fallback anchor zooms",
    );
    assert!(camera.center().iter().all(|value| value.is_finite()));
}

#[test]
fn visible_world_rect_and_padding() {
    let mut camera = Camera::new(800.0, 600.0);
    camera.focus_point([10.0, 20.0], Some(2.0));

    let rect = camera.snapshot().visible_world_rect(0.0);
    assert_close(rect.x, -190.0, 1e-3, "visible x");
    assert_close(rect.y, -130.0, 1e-3, "visible y");
    assert_close(rect.width, 400.0, 1e-3, "visible width");
    assert_close(rect.height, 300.0, 1e-3, "visible height");

    let padded = camera.snapshot().visible_world_rect(10.0);
    assert_close(padded.x, -195.0, 1e-3, "padded x");
    assert_close(padded.y, -135.0, 1e-3, "padded y");
    assert_close(padded.width, 410.0, 1e-3, "padded width");
    assert_close(padded.height, 310.0, 1e-3, "padded height");

    assert_eq!(camera.snapshot().visible_world_rect(-50.0), rect);
    assert_eq!(camera.snapshot().visible_world_rect(f32::NAN), rect);
    assert_eq!(camera.snapshot().visible_world_rect(f32::INFINITY), rect);
}

#[test]
fn fit_focus_reset_degenerate_and_invalid_inputs() {
    let mut camera = Camera::new(960.0, 640.0);
    assert!(camera.fit_bounds(Rect::new(-100.0, -50.0, 200.0, 100.0), 20.0));
    assert_close(camera.zoom(), 4.6, 1e-4, "fit zoom uses smaller axis ratio");
    assert_eq!(camera.center(), [0.0, 0.0]);

    // A point bounds centers without dividing by zero and keeps the current zoom.
    let zoom_before = camera.zoom();
    assert!(camera.fit_bounds(Rect::new(50.0, 60.0, 0.0, 0.0), 20.0));
    assert_eq!(camera.center(), [50.0, 60.0]);
    assert_eq!(camera.zoom(), zoom_before);

    // A zero-height line fits only along its positive extent (height 10 in 640 -> 64 -> clamp).
    let mut line_camera = Camera::new(960.0, 640.0);
    assert!(line_camera.fit_bounds(Rect::new(0.0, 0.0, 0.0, 10.0), 0.0));
    assert_eq!(line_camera.zoom(), MAX_ZOOM);
    assert_eq!(line_camera.center(), [0.0, 5.0]);
    assert!(line_camera.fit_bounds(Rect::new(0.0, 0.0, 10.0, 0.0), 0.0));
    assert_eq!(line_camera.zoom(), MAX_ZOOM);
    assert_eq!(line_camera.center(), [5.0, 0.0]);

    // Huge padding leaves a 1pt available box, so fitting zooms out to the clamp instead of
    // overflowing or dividing by zero.
    let mut padded = Camera::new(200.0, 100.0);
    assert!(padded.fit_bounds(Rect::new(0.0, 0.0, 10.0, 10.0), 5000.0));
    assert_eq!(padded.zoom(), MIN_ZOOM);

    // Invalid bounds are ignored without panicking.
    let snapshot = camera.snapshot();
    assert!(!camera.fit_bounds(Rect::new(f32::NAN, 0.0, 10.0, 10.0), 0.0));
    assert!(!camera.fit_bounds(Rect::new(0.0, 0.0, -1.0, 10.0), 0.0));
    assert!(!camera.fit_bounds(Rect::new(0.0, 0.0, f32::INFINITY, 10.0), 0.0));
    assert_eq!(camera.snapshot(), snapshot);

    // Zero viewport: fitting centers on bounds but keeps zoom.
    let mut zero = Camera::new(0.0, 0.0);
    assert!(zero.focus_point([3.0, 4.0], Some(1.5)));
    assert!(zero.fit_bounds(Rect::new(10.0, 20.0, 40.0, 60.0), 5.0));
    assert_eq!(zero.center(), [30.0, 50.0]);
    assert_eq!(zero.zoom(), 1.5);

    // focus_point with and without zoom; invalid zoom keeps current zoom.
    let mut focus = Camera::new(300.0, 200.0);
    assert!(focus.focus_point([5.0, 6.0], Some(2.0)));
    assert_eq!(focus.center(), [5.0, 6.0]);
    assert_eq!(focus.zoom(), 2.0);
    assert!(focus.focus_point([7.0, 8.0], None));
    assert_eq!(focus.center(), [7.0, 8.0]);
    assert_eq!(focus.zoom(), 2.0);
    assert!(focus.focus_point([9.0, 10.0], Some(100.0)));
    assert_eq!(focus.zoom(), MAX_ZOOM);
    let snapshot = focus.snapshot();
    assert!(!focus.focus_point([f32::NAN, 0.0], Some(3.0)));
    assert!(!focus.focus_point([0.0, f32::INFINITY], None));
    assert_eq!(focus.snapshot(), snapshot);
    assert!(focus.focus_point([1.0, 2.0], Some(f32::NAN)));
    assert_eq!(focus.center(), [1.0, 2.0]);
    assert_eq!(focus.zoom(), MAX_ZOOM);

    // reset returns to origin/zoom 1 and is idempotent.
    assert!(focus.reset());
    assert_eq!(focus.center(), [0.0, 0.0]);
    assert_eq!(focus.zoom(), 1.0);
    assert!(!focus.reset());

    // Invalid viewport, center, and pan inputs are sanitized or ignored.
    let mut invalid = Camera::new(f32::NAN, -10.0);
    assert_eq!(invalid.viewport(), [0.0, 0.0]);
    assert_eq!(
        invalid.snapshot().world_to_screen([f32::NAN, 0.0]),
        [0.0, 0.0]
    );
    assert_eq!(
        invalid.snapshot().screen_to_world([f32::NAN, 0.0]),
        [0.0, 0.0]
    );
    assert!(invalid.set_viewport(f32::INFINITY, 50.0));
    assert_eq!(invalid.viewport(), [0.0, 50.0]);
    assert!(!invalid.set_center([f32::NAN, 1.0]));
    assert!(!invalid.pan_by_screen_delta(f32::NAN, 1.0));
    assert!(!invalid.pan_by_screen_delta(f32::INFINITY, 1.0));
    assert!(
        invalid
            .snapshot()
            .center()
            .iter()
            .all(|value| value.is_finite())
    );
}

#[test]
fn persistence_roundtrip_and_fallbacks() {
    let temp = TempDir::new("persistence");
    let paths = temp.paths();
    let store = ViewStore::new(paths.state.clone());
    assert_eq!(
        store.load(),
        ViewState::default(),
        "missing state falls back"
    );

    let camera = CameraHandle::from_store(Some(store.clone()), 800.0, 600.0);
    assert_eq!(camera.snapshot().center(), [0.0, 0.0]);
    assert_eq!(camera.snapshot().zoom, 1.0);
    assert!(
        !paths.state.exists(),
        "loading defaults does not create a file"
    );
    assert!(!camera.pan_by_screen_delta(0.0, 0.0));
    assert!(!paths.state.exists(), "no-op commands do not persist");

    assert!(camera.focus_point([42.0, -17.5], Some(2.5)));
    assert!(paths.state.exists(), "camera changes persist immediately");
    let text = std::fs::read_to_string(&paths.state).unwrap();
    let value: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(value["schema_version"], VIEW_STATE_SCHEMA_VERSION);
    assert_eq!(value["center"][0].as_f64().unwrap(), 42.0);
    assert_eq!(value["center"][1].as_f64().unwrap(), -17.5);
    assert_eq!(value["zoom"].as_f64().unwrap(), 2.5);
    assert!(value.get("viewport").is_none());
    assert!(value.get("viewport_width").is_none());
    assert!(value.get("viewport_height").is_none());

    let entries: Vec<String> = std::fs::read_dir(paths.state.parent().unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        entries,
        vec!["workspace-view.json".to_owned()],
        "atomic save leaves no temp file"
    );

    // New handle restores center/zoom, never viewport.
    let restored = CameraHandle::from_store(Some(store.clone()), 1024.0, 768.0);
    let snapshot = restored.snapshot();
    assert_eq!(snapshot.center(), [42.0, -17.5]);
    assert_eq!(snapshot.zoom, 2.5);
    assert_eq!(snapshot.viewport(), [1024.0, 768.0]);

    // Viewport resize is not persisted: the file stays byte-identical.
    let before = std::fs::read_to_string(&paths.state).unwrap();
    assert!(restored.set_viewport(640.0, 480.0));
    assert_eq!(restored.snapshot().viewport(), [640.0, 480.0]);
    assert_eq!(std::fs::read_to_string(&paths.state).unwrap(), before);

    // Camera commands persist.
    assert!(restored.pan_by_screen_delta(50.0, -25.0));
    let state = store.load();
    assert_close(state.center_x, 42.0 - 50.0 / 2.5, 1e-4, "persisted pan x");
    assert_close(state.center_y, -17.5 + 25.0 / 2.5, 1e-4, "persisted pan y");
    assert!(restored.fit_bounds(Rect::new(0.0, 0.0, 100.0, 100.0), 10.0));
    assert_eq!(store.load().center_x, 50.0);
    assert!(restored.reset());
    assert_eq!(store.load(), ViewState::default());

    // Corrupt or invalid state falls back to defaults without failing.
    let bad_states = [
        "not json",
        "[]",
        "{\"schema_version\":99,\"center\":[1,2],\"zoom\":2}",
        "{\"schema_version\":1,\"center\":[1],\"zoom\":2}",
        "{\"schema_version\":1,\"center\":[1,2],\"zoom\":\"2\"}",
        "{\"schema_version\":1,\"center\":[1e999,2],\"zoom\":2}",
        "{\"schema_version\":1,\"center\":[1,2],\"zoom\":-5}",
        "{\"schema_version\":1,\"center\":[1,2],\"zoom\":0}",
        "{\"center\":[1,2],\"zoom\":2}",
    ];
    for bad in bad_states {
        std::fs::write(&paths.state, bad).unwrap();
        assert_eq!(
            store.load(),
            ViewState::default(),
            "bad state falls back: {bad}"
        );
        let handle = CameraHandle::from_store(Some(store.clone()), 800.0, 600.0);
        assert_eq!(handle.snapshot().center(), [0.0, 0.0]);
        assert_eq!(handle.snapshot().zoom, 1.0);
    }

    // A finite out-of-range zoom is clamped instead of rejected.
    std::fs::write(
        &paths.state,
        "{\"schema_version\":1,\"center\":[3,4],\"zoom\":100}",
    )
    .unwrap();
    let clamped = store.load();
    assert_eq!(clamped.zoom, MAX_ZOOM);
    assert_eq!(clamped.center_x, 3.0);
    assert_eq!(clamped.center_y, 4.0);

    // Saving creates nested parent directories.
    let nested_path = temp.path().join("deep/nested/view.json");
    let nested_store = ViewStore::new(nested_path.clone());
    let mut nested_state = ViewState::default();
    nested_state.center_x = 7.0;
    nested_state.zoom = 1.5;
    nested_store.save(&nested_state).unwrap();
    assert_eq!(nested_store.load().center_x, 7.0);
    assert_eq!(nested_store.load().zoom, 1.5);

    // Saving logs errors without panicking, and camera state still changes in memory.
    let blocker = temp.path().join("blocker");
    std::fs::write(&blocker, "file").unwrap();
    let broken_store = ViewStore::new(blocker.join("workspace-view.json"));
    assert!(broken_store.save(&nested_state).is_err());
    let broken = CameraHandle::from_store(Some(broken_store), 800.0, 600.0);
    assert!(broken.pan_by_screen_delta(16.0, 0.0));
    assert_eq!(broken.snapshot().center(), [-16.0, 0.0]);
    assert!(broken.apply_wheel(0.0, 16.0, false, [0.0, 0.0]));
    assert!(broken.has_pending_persist());
    assert!(!broken.flush(), "failed flush reports failure");
    assert!(
        broken.has_pending_persist(),
        "failed flush keeps pending changes"
    );
}

#[test]
fn input_math_and_handle_commands() {
    // Wheel classification: Ctrl/Cmd zooms; Alt/Option or touch pans.
    let ctrl = Mods {
        ctrl: true,
        ..Mods::NONE
    };
    let cmd_alt = Mods {
        cmd: true,
        alt: true,
        ..Mods::NONE
    };
    let ctrl_alt = Mods {
        ctrl: true,
        alt: true,
        ..Mods::NONE
    };
    assert!(wheel_is_zoom(&Mods::CMD, false));
    assert!(wheel_is_zoom(&ctrl, false));
    assert!(!wheel_is_zoom(&Mods::NONE, false));
    assert!(!wheel_is_zoom(&Mods::SHIFT, false));
    assert!(!wheel_is_zoom(&ctrl_alt, false), "Ctrl+Alt pans");
    assert!(!wheel_is_zoom(&cmd_alt, false), "Cmd+Alt pans");
    assert!(
        !wheel_is_zoom(&Mods::CMD, true),
        "touch pan with Cmd stays a pan"
    );
    assert!(
        !wheel_is_zoom(&ctrl, true),
        "touch pan with Ctrl stays a pan"
    );
    assert_eq!(wheel_zoom_factor(0.0), 1.0);
    assert_eq!(wheel_zoom_factor(f32::NAN), 1.0);
    assert_eq!(wheel_zoom_factor(f32::INFINITY), 1.0);
    assert_close(wheel_zoom_factor(40.0), 1.2, 1e-5, "wheel zoom in");
    assert_close(wheel_zoom_factor(-40.0), 0.8, 1e-5, "wheel zoom out");
    assert_eq!(wheel_zoom_factor(1.0e9), 20.0);
    assert_eq!(wheel_zoom_factor(-1.0e9), 0.05);

    assert_eq!(magnify_zoom_factor(0.25), Some(1.25));
    assert_eq!(magnify_zoom_factor(0.0), Some(1.0));
    assert_eq!(magnify_zoom_factor(-1.0), None);
    assert_eq!(magnify_zoom_factor(f32::NAN), None);

    let center = drag_pan_center([100.0, 50.0], 40.0, -20.0, 2.0);
    assert_close(center[0], 80.0, 1e-4, "drag center x");
    assert_close(center[1], 60.0, 1e-4, "drag center y");
    assert_eq!(
        drag_pan_center([100.0, 50.0], f32::NAN, 0.0, 2.0),
        [100.0, 50.0]
    );
    let bad_start = drag_pan_center([f32::NAN, f32::INFINITY], 10.0, 10.0, 1.0);
    assert!(bad_start.iter().all(|value| value.is_finite()));

    let temp = TempDir::new("input");
    let paths = temp.paths();
    let store = ViewStore::new(paths.state.clone());
    let handle = CameraHandle::from_store(Some(store.clone()), 800.0, 600.0);
    assert!(handle.focus_point([10.0, 20.0], Some(2.0)));
    assert_eq!(handle.center(), [10.0, 20.0]);
    assert_eq!(handle.zoom(), 2.0);
    assert_eq!(handle.viewport(), [800.0, 600.0]);
    let screen = handle.world_to_screen([12.0, 22.0]);
    assert_close(screen[0], 404.0, 1e-3, "handle world_to_screen x");
    assert_close(screen[1], 304.0, 1e-3, "handle world_to_screen y");
    let world = handle.screen_to_world(screen);
    assert_close(world[0], 12.0, 1e-3, "handle screen_to_world x");
    assert_close(world[1], 22.0, 1e-3, "handle screen_to_world y");
    let visible = handle.visible_world_rect(0.0);
    assert_close(visible.width, 400.0, 1e-3, "handle visible width");
    assert_close(visible.height, 300.0, 1e-3, "handle visible height");

    let start = drag_begin(&handle);
    assert_eq!(start, [10.0, 20.0]);
    assert!(drag_end(&handle, start, 40.0, 30.0, false));
    assert_eq!(handle.snapshot().center(), [-10.0, 5.0]);
    assert!(drag_move(&handle, start, 100.0, 60.0));
    assert_eq!(handle.snapshot().center(), [-40.0, -10.0]);
    assert!(drag_end(&handle, start, 100.0, 60.0, true));
    assert_eq!(handle.snapshot().center(), [10.0, 20.0]);
    assert_eq!(store.load().center_x, 10.0);

    // Plain wheel pans by the wheel delta; zoom modifier zooms at the cursor.
    assert!(handle.apply_wheel(0.0, 40.0, false, [0.0, 0.0]));
    assert_eq!(handle.snapshot().center(), [10.0, 0.0]);
    assert_eq!(handle.snapshot().zoom, 2.0);

    let cursor = [650.0, 150.0];
    let world_before = handle.snapshot().screen_to_world(cursor);
    assert!(handle.apply_wheel(0.0, 40.0, true, cursor));
    assert_close(handle.snapshot().zoom, 2.4, 1e-4, "ctrl-wheel zoom");
    let world_after = handle.snapshot().screen_to_world(cursor);
    assert_close(world_after[0], world_before[0], 1e-3, "ctrl-wheel anchor x");
    assert_close(world_after[1], world_before[1], 1e-3, "ctrl-wheel anchor y");

    assert!(handle.apply_magnify(0.25, [100.0, 100.0]));
    assert_close(handle.snapshot().zoom, 3.0, 1e-4, "magnify zoom");
    assert!(handle.fit_bounds(Rect::new(-50.0, -25.0, 100.0, 50.0), 10.0));
    assert_eq!(handle.snapshot().center(), [0.0, 0.0]);
    assert!(handle.focus_point([33.0, -44.0], Some(1.5)));

    let persisted = store.load();
    assert_eq!(persisted.center_x, 33.0);
    assert_eq!(persisted.center_y, -44.0);
    assert_eq!(persisted.zoom, 1.5);

    // New State loads the restored view without a script.
    let state = State::with_paths(paths.clone());
    assert_eq!(state.camera.snapshot().center(), [33.0, -44.0]);
    assert_eq!(state.camera.snapshot().zoom, 1.5);
    assert!(state.camera.reset());
    assert_eq!(store.load(), ViewState::default());
}

#[test]
fn continuous_input_coalesces_persistence_and_flush_persists() {
    let temp = TempDir::new("coalesce");
    let paths = temp.paths();
    let store = ViewStore::new(paths.state.clone());
    let handle = CameraHandle::from_store(Some(store.clone()), 800.0, 600.0);

    // Discrete command persists immediately.
    assert!(handle.focus_point([10.0, 20.0], Some(2.0)));
    let baseline = std::fs::read_to_string(&paths.state).unwrap();
    assert!(!handle.has_pending_persist());

    // Continuous wheel/magnify changes stay in memory until an explicit flush.
    assert!(handle.apply_wheel(0.0, 40.0, false, [0.0, 0.0]));
    assert_eq!(handle.center(), [10.0, 0.0]);
    assert!(handle.has_pending_persist());
    assert_eq!(std::fs::read_to_string(&paths.state).unwrap(), baseline);
    assert!(handle.apply_wheel(0.0, 40.0, true, [650.0, 150.0]));
    assert!(handle.has_pending_persist());
    assert_eq!(std::fs::read_to_string(&paths.state).unwrap(), baseline);
    assert!(handle.apply_magnify(0.25, [100.0, 100.0]));
    assert!(handle.has_pending_persist());
    assert_eq!(std::fs::read_to_string(&paths.state).unwrap(), baseline);
    assert_close(handle.zoom(), 3.0, 1e-4, "deferred zoom in memory");

    assert!(handle.flush(), "explicit flush writes pending state");
    assert!(!handle.has_pending_persist());
    let flushed = store.load();
    assert_eq!(flushed.center_x, handle.center()[0]);
    assert_eq!(flushed.center_y, handle.center()[1]);
    assert_eq!(flushed.zoom, handle.zoom());
    let after_flush = std::fs::read_to_string(&paths.state).unwrap();
    assert!(!handle.flush(), "second flush has nothing to write");
    assert_eq!(std::fs::read_to_string(&paths.state).unwrap(), after_flush);

    // Drag movement is deferred; per-frame flushes wait for drag Up, which persists final state.
    let start = drag_begin(&handle);
    assert!(drag_move(&handle, start, 40.0, 30.0));
    assert!(handle.has_pending_persist());
    assert_eq!(std::fs::read_to_string(&paths.state).unwrap(), after_flush);
    assert!(
        !handle.flush_frame(),
        "frame flush is suppressed during a drag"
    );
    assert_eq!(std::fs::read_to_string(&paths.state).unwrap(), after_flush);
    let dragged_center = handle.center();
    assert_eq!(
        dragged_center,
        [start[0] - 40.0 / 3.0, start[1] - 30.0 / 3.0]
    );
    // Move to same target on Up (no new camera change), but Up still flushes the final state.
    assert!(!drag_end(&handle, start, 40.0, 30.0, false));
    assert!(!handle.has_pending_persist());
    let saved_drag = store.load();
    assert_eq!(saved_drag.center_x, dragged_center[0]);
    assert_eq!(saved_drag.center_y, dragged_center[1]);
    assert_eq!(saved_drag.zoom, 3.0);

    // Cancelled drag restores the start center and flushes that restored state on Up.
    let before_cancel = std::fs::read_to_string(&paths.state).unwrap();
    let start = drag_begin(&handle);
    assert!(drag_move(&handle, start, 100.0, 100.0));
    assert_eq!(
        std::fs::read_to_string(&paths.state).unwrap(),
        before_cancel
    );
    assert!(drag_end(&handle, start, 100.0, 100.0, true));
    assert!(!handle.has_pending_persist());
    assert_eq!(handle.center(), start);
    let restored = store.load();
    assert_eq!(restored.center_x, start[0]);
    assert_eq!(restored.center_y, start[1]);

    // A discrete command flushes pending deferred changes immediately as part of its write.
    assert!(handle.apply_wheel(25.0, 0.0, false, [0.0, 0.0]));
    assert!(handle.has_pending_persist());
    let pending_center = handle.center();
    let before_reset = std::fs::read_to_string(&paths.state).unwrap();
    assert_ne!(store.load().center_x, pending_center[0]);
    assert!(handle.reset());
    assert!(!handle.has_pending_persist());
    assert_ne!(std::fs::read_to_string(&paths.state).unwrap(), before_reset);
    assert_eq!(store.load(), ViewState::default());
}

#[test]
fn paths_default_to_repo_root_and_accept_overrides() {
    let root = std::path::Path::new("/tmp/hippocompass-root");
    let defaults = Paths::for_root(root);
    assert_eq!(defaults.config, root.join("config.json"));
    assert_eq!(
        defaults.state,
        root.join("state").join("workspace-view.json")
    );
    assert_eq!(defaults.tool, None);

    let resolved = Paths::resolve(
        root,
        Some(PathBuf::from("/x/config.json")),
        Some(PathBuf::from("/x/state.json")),
        Some(PathBuf::from("/x/tool")),
    );
    assert_eq!(resolved.config, PathBuf::from("/x/config.json"));
    assert_eq!(resolved.state, PathBuf::from("/x/state.json"));
    assert_eq!(resolved.tool, Some(PathBuf::from("/x/tool")));

    let repo = hippocompass_host::paths::repo_root();
    assert!(
        repo.join("Cargo.toml").is_file(),
        "repo_root should point at the workspace root, got {}",
        repo.display()
    );
    assert_eq!(Paths::for_root(&repo).config, repo.join("config.json"));
}
