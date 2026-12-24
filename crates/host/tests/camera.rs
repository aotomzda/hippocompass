mod common;

use std::path::PathBuf;
use std::rc::Rc;

use common::{TempDir, assert_close, wheel_factor};
use hippocompass_host::State;
use hippocompass_host::camera::{
    Camera, CameraHandle, MAX_ZOOM, MIN_ZOOM, Rect, VIEW_STATE_SCHEMA_VERSION, ViewState, ViewStore,
};
use hippocompass_host::input::{
    drag_begin, drag_end, drag_move, magnify_zoom_factor, wheel_zoom_factor,
};
use hippocompass_host::paths::Paths;
use hippocompass_host::viewport::{ViewTransform, Viewport};

fn test_handle(width: f32, height: f32) -> Rc<CameraHandle> {
    let viewport = Rc::new(Viewport::new(width, height));
    CameraHandle::new(Camera::new(), None, viewport)
}

#[test]
fn world_viewport_roundtrip_and_pan() {
    let viewport = Rc::new(Viewport::new(960.0, 640.0));
    let camera = CameraHandle::new(Camera::new(), None, Rc::clone(&viewport));
    assert_eq!(camera.center(), [0.0, 0.0]);
    assert_eq!(camera.zoom(), 1.0);
    assert_eq!(camera.viewport_size(), [960.0, 640.0]);
    assert_eq!(viewport.size(), [960.0, 640.0]);

    assert!(camera.focus_point([120.0, -40.0], Some(2.0)));
    let transform = camera.view_transform();
    let center_screen = transform.world_to_viewport([120.0, -40.0]);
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
    let screen = transform.world_to_viewport(world);
    let back = transform.viewport_to_world(screen);
    assert_close(back[0], world[0], 1e-4, "world -> viewport -> world x");
    assert_close(back[1], world[1], 1e-4, "world -> viewport -> world y");

    let screen = [13.0, 599.0];
    let world = transform.viewport_to_world(screen);
    let back = transform.world_to_viewport(world);
    assert_close(back[0], screen[0], 1e-4, "viewport -> world -> viewport x");
    assert_close(back[1], screen[1], 1e-4, "viewport -> world -> viewport y");

    // Viewport delta (40, -20) moves content by that delta: center moves by negative delta / zoom.
    assert_eq!(
        transform.viewport_delta_to_world_delta([40.0, -20.0]),
        [20.0, -10.0]
    );
    assert!(camera.pan_by_screen_delta(40.0, -20.0));
    assert_close(camera.center()[0], 100.0, 1e-4, "pan x");
    assert_close(camera.center()[1], -30.0, 1e-4, "pan y");
    assert!(
        !camera.pan_by_screen_delta(0.0, 0.0),
        "zero pan changes nothing"
    );

    let before = camera.world_to_viewport([150.0, 0.0]);
    assert!(camera.pan_by_screen_delta(25.0, -15.0));
    let after = camera.world_to_viewport([150.0, 0.0]);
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
    let camera = test_handle(960.0, 640.0);
    camera.focus_point([12.0, -7.0], Some(1.5));
    let cursor = [700.0, 180.0];
    let transform_before = camera.view_transform();
    let world_before = transform_before.viewport_to_world(cursor);

    assert!(camera.zoom_at_screen(cursor, 1.25));
    assert_close(camera.zoom(), 1.875, 1e-4, "zoom multiplied");
    let transform = camera.view_transform();
    let world_after = transform.viewport_to_world(cursor);
    assert_close(world_after[0], world_before[0], 1e-3, "anchor world x");
    assert_close(world_after[1], world_before[1], 1e-3, "anchor world y");
    let screen_after = transform.world_to_viewport(world_before);
    assert_close(screen_after[0], cursor[0], 1e-3, "anchor screen x");
    assert_close(screen_after[1], cursor[1], 1e-3, "anchor screen y");

    // The new center matches the canonical inverse at the new zoom.
    let offset = ViewTransform::new([960.0, 640.0], [0.0, 0.0], 1.875).viewport_to_world(cursor);
    assert_close(
        camera.center()[0],
        world_before[0] - offset[0],
        1e-3,
        "canonical zoom center x",
    );
    assert_close(
        camera.center()[1],
        world_before[1] - offset[1],
        1e-3,
        "canonical zoom center y",
    );

    // Clamp in and out; the anchor remains fixed while zoom saturates.
    for _ in 0..64 {
        camera.zoom_at_screen(cursor, 2.0);
    }
    assert_eq!(camera.zoom(), MAX_ZOOM);
    let world_max = camera.viewport_to_world(cursor);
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
    let world_min = camera.viewport_to_world(cursor);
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
    let transform_before = camera.view_transform();
    assert!(!camera.zoom_at_screen(cursor, 0.0));
    assert!(!camera.zoom_at_screen(cursor, -1.0));
    assert!(!camera.zoom_at_screen(cursor, f32::NAN));
    assert!(!camera.zoom_at_screen(cursor, f32::INFINITY));
    assert!(!camera.zoom_at_screen(cursor, f32::NEG_INFINITY));
    assert_eq!(camera.view_transform(), transform_before);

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
    let camera = test_handle(800.0, 600.0);
    camera.focus_point([10.0, 20.0], Some(2.0));

    let transform = camera.view_transform();
    let rect = transform.visible_world_rect(0.0);
    assert_close(rect.x, -190.0, 1e-3, "visible x");
    assert_close(rect.y, -130.0, 1e-3, "visible y");
    assert_close(rect.width, 400.0, 1e-3, "visible width");
    assert_close(rect.height, 300.0, 1e-3, "visible height");

    // Visible rect is derived from inverse-mapping the viewport corners.
    let top_left = transform.viewport_to_world([0.0, 0.0]);
    let bottom_right = transform.viewport_to_world([800.0, 600.0]);
    assert_close(top_left[0], rect.x, 1e-3, "inverse top-left x");
    assert_close(top_left[1], rect.y, 1e-3, "inverse top-left y");
    assert_close(
        bottom_right[0] - top_left[0],
        rect.width,
        1e-3,
        "inverse width",
    );
    assert_close(
        bottom_right[1] - top_left[1],
        rect.height,
        1e-3,
        "inverse height",
    );

    let padded = transform.visible_world_rect(10.0);
    assert_close(padded.x, -195.0, 1e-3, "padded x");
    assert_close(padded.y, -135.0, 1e-3, "padded y");
    assert_close(padded.width, 410.0, 1e-3, "padded width");
    assert_close(padded.height, 310.0, 1e-3, "padded height");
    let pad_tl = transform.viewport_to_world([-10.0, -10.0]);
    let pad_br = transform.viewport_to_world([810.0, 610.0]);
    assert_close(padded.x, pad_tl[0], 1e-3, "padded inverse x");
    assert_close(padded.y, pad_tl[1], 1e-3, "padded inverse y");
    assert_close(
        padded.width,
        pad_br[0] - pad_tl[0],
        1e-3,
        "padded inverse width",
    );
    assert_close(
        padded.height,
        pad_br[1] - pad_tl[1],
        1e-3,
        "padded inverse height",
    );

    assert_eq!(transform.visible_world_rect(-50.0), rect);
    assert_eq!(transform.visible_world_rect(f32::NAN), rect);
    assert_eq!(transform.visible_world_rect(f32::INFINITY), rect);
}

#[test]
fn fit_focus_reset_degenerate_and_invalid_inputs() {
    let camera = test_handle(960.0, 640.0);
    assert!(camera.fit_bounds(Rect::new(-100.0, -50.0, 200.0, 100.0), 20.0));
    assert_close(camera.zoom(), 4.6, 1e-4, "fit zoom uses smaller axis ratio");
    assert_eq!(camera.center(), [0.0, 0.0]);

    // A point bounds centers without dividing by zero and keeps the current zoom.
    let zoom_before = camera.zoom();
    assert!(camera.fit_bounds(Rect::new(50.0, 60.0, 0.0, 0.0), 20.0));
    assert_eq!(camera.center(), [50.0, 60.0]);
    assert_eq!(camera.zoom(), zoom_before);

    // A zero-height line fits only along its positive extent (height 10 in 640 -> 64 -> clamp).
    let line_camera = test_handle(960.0, 640.0);
    assert!(line_camera.fit_bounds(Rect::new(0.0, 0.0, 0.0, 10.0), 0.0));
    assert_eq!(line_camera.zoom(), MAX_ZOOM);
    assert_eq!(line_camera.center(), [0.0, 5.0]);
    assert!(line_camera.fit_bounds(Rect::new(0.0, 0.0, 10.0, 0.0), 0.0));
    assert_eq!(line_camera.zoom(), MAX_ZOOM);
    assert_eq!(line_camera.center(), [5.0, 0.0]);

    // Huge padding leaves a 1pt available box, so fitting zooms out to the clamp instead of
    // overflowing or dividing by zero.
    let padded = test_handle(200.0, 100.0);
    assert!(padded.fit_bounds(Rect::new(0.0, 0.0, 10.0, 10.0), 5000.0));
    assert_eq!(padded.zoom(), MIN_ZOOM);

    // Invalid bounds are ignored without panicking.
    let transform_before = camera.view_transform();
    assert!(!camera.fit_bounds(Rect::new(f32::NAN, 0.0, 10.0, 10.0), 0.0));
    assert!(!camera.fit_bounds(Rect::new(0.0, 0.0, -1.0, 10.0), 0.0));
    assert!(!camera.fit_bounds(Rect::new(0.0, 0.0, f32::INFINITY, 10.0), 0.0));
    assert_eq!(camera.view_transform(), transform_before);

    // Zero viewport: fitting centers on bounds but keeps zoom.
    let zero = test_handle(0.0, 0.0);
    assert!(zero.focus_point([3.0, 4.0], Some(1.5)));
    assert!(zero.fit_bounds(Rect::new(10.0, 20.0, 40.0, 60.0), 5.0));
    assert_eq!(zero.center(), [30.0, 50.0]);
    assert_eq!(zero.zoom(), 1.5);

    // focus_point with and without zoom; invalid zoom keeps current zoom.
    let focus = test_handle(300.0, 200.0);
    assert!(focus.focus_point([5.0, 6.0], Some(2.0)));
    assert_eq!(focus.center(), [5.0, 6.0]);
    assert_eq!(focus.zoom(), 2.0);
    assert!(focus.focus_point([7.0, 8.0], None));
    assert_eq!(focus.center(), [7.0, 8.0]);
    assert_eq!(focus.zoom(), 2.0);
    assert!(focus.focus_point([9.0, 10.0], Some(100.0)));
    assert_eq!(focus.zoom(), MAX_ZOOM);
    let transform_before = focus.view_transform();
    assert!(!focus.focus_point([f32::NAN, 0.0], Some(3.0)));
    assert!(!focus.focus_point([0.0, f32::INFINITY], None));
    assert_eq!(focus.view_transform(), transform_before);
    assert!(focus.focus_point([1.0, 2.0], Some(f32::NAN)));
    assert_eq!(focus.center(), [1.0, 2.0]);
    assert_eq!(focus.zoom(), MAX_ZOOM);

    // reset returns to origin/zoom 1 and is idempotent.
    assert!(focus.reset());
    assert_eq!(focus.center(), [0.0, 0.0]);
    assert_eq!(focus.zoom(), 1.0);
    assert!(!focus.reset());

    // Invalid viewport, center, and pan inputs are sanitized or ignored.
    let invalid_viewport = Rc::new(Viewport::new(f32::NAN, -10.0));
    let invalid = CameraHandle::new(Camera::new(), None, Rc::clone(&invalid_viewport));
    assert_eq!(invalid.viewport_size(), [0.0, 0.0]);
    assert_eq!(invalid.world_to_viewport([f32::NAN, 0.0]), [0.0, 0.0]);
    assert_eq!(invalid.viewport_to_world([f32::NAN, 0.0]), [0.0, 0.0]);
    assert!(invalid_viewport.set_size(f32::INFINITY, 50.0));
    assert_eq!(invalid.viewport_size(), [0.0, 50.0]);
    assert!(!invalid.pan_by_screen_delta(f32::NAN, 1.0));
    assert!(!invalid.pan_by_screen_delta(f32::INFINITY, 1.0));
    assert!(
        invalid
            .view_transform()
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

    let viewport = Rc::new(Viewport::new(800.0, 600.0));
    let camera = CameraHandle::from_store(Some(store.clone()), Rc::clone(&viewport));
    let transform = camera.view_transform();
    assert_eq!(transform.center(), [0.0, 0.0]);
    assert_eq!(transform.zoom(), 1.0);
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
    let restored_viewport = Rc::new(Viewport::new(1024.0, 768.0));
    let restored = CameraHandle::from_store(Some(store.clone()), Rc::clone(&restored_viewport));
    let transform = restored.view_transform();
    assert_eq!(transform.center(), [42.0, -17.5]);
    assert_eq!(transform.zoom(), 2.5);
    assert_eq!(transform.viewport_size(), [1024.0, 768.0]);

    // Viewport resize is not persisted: the file stays byte-identical.
    let before = std::fs::read_to_string(&paths.state).unwrap();
    assert!(restored_viewport.set_size(640.0, 480.0));
    assert_eq!(restored.viewport_size(), [640.0, 480.0]);
    assert_eq!(
        std::fs::read_to_string(&paths.state).unwrap(),
        before,
        "viewport resize must not rewrite view state"
    );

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
        let handle =
            CameraHandle::from_store(Some(store.clone()), Rc::new(Viewport::new(800.0, 600.0)));
        assert_eq!(handle.center(), [0.0, 0.0]);
        assert_eq!(handle.zoom(), 1.0);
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
    let broken = CameraHandle::from_store(Some(broken_store), Rc::new(Viewport::new(800.0, 600.0)));
    assert!(broken.pan_by_screen_delta(16.0, 0.0));
    assert_eq!(broken.center(), [-16.0, 0.0]);
    assert!(broken.apply_magnify(0.25, [0.0, 0.0]));
    assert!(broken.has_pending_persist());
    assert!(!broken.flush(), "failed flush reports failure");
    assert!(
        broken.has_pending_persist(),
        "failed flush keeps pending changes"
    );
}

#[test]
fn viewport_resize_changes_transform_without_changing_camera_pose() {
    let temp = TempDir::new("viewport-resize");
    let paths = temp.paths();
    let store = ViewStore::new(paths.state.clone());
    let viewport = Rc::new(Viewport::new(800.0, 600.0));
    let camera = CameraHandle::from_store(Some(store), Rc::clone(&viewport));
    assert!(camera.focus_point([42.0, -17.5], Some(2.0)));
    let state_before = camera.view_state();
    let file_before = std::fs::read_to_string(&paths.state).unwrap();
    let transform_before = camera.view_transform();
    let visible_before = transform_before.visible_world_rect(0.0);
    let layer_before = transform_before.layer_transform();
    assert_eq!(visible_before.width, 400.0);
    assert_eq!(visible_before.height, 300.0);

    assert!(!viewport.set_size(800.0, 600.0), "same size is unchanged");
    assert!(viewport.set_size(1000.0, 500.0));
    let transform_after = camera.view_transform();
    assert_eq!(transform_after.viewport_size(), [1000.0, 500.0]);
    assert_eq!(transform_after.center(), transform_before.center());
    assert_eq!(transform_after.zoom(), transform_before.zoom());
    assert_eq!(camera.view_state(), state_before, "pose is unchanged");

    let visible_after = transform_after.visible_world_rect(0.0);
    assert_eq!(visible_after.width, 500.0);
    assert_eq!(visible_after.height, 250.0);
    assert_ne!(visible_after, visible_before);

    let layer_after = transform_after.layer_transform();
    assert_close(
        layer_after.offset[0],
        500.0 - 42.0 * 2.0,
        1e-3,
        "resized layer offset x",
    );
    assert_close(
        layer_after.offset[1],
        250.0 - (-17.5) * 2.0,
        1e-3,
        "resized layer offset y",
    );
    assert_ne!(layer_after.offset, layer_before.offset);
    assert_eq!(
        std::fs::read_to_string(&paths.state).unwrap(),
        file_before,
        "viewport resize never rewrites persisted camera state"
    );
}

#[test]
fn view_transform_single_sources_inverse_layer_and_visible_rect() {
    // Viewport sanitizes invalid sizes and owns interior-mutable runtime surface geometry.
    assert_eq!(Viewport::new(f32::NAN, -10.0).size(), [0.0, 0.0]);
    let viewport = Viewport::new(960.0, 640.0);
    assert_eq!(viewport.width(), 960.0);
    assert_eq!(viewport.height(), 640.0);
    assert!(viewport.set_size(f32::INFINITY, 50.0));
    assert_eq!(viewport.size(), [0.0, 50.0]);
    assert!(viewport.set_size(f32::NAN, -1.0));
    assert_eq!(viewport.size(), [0.0, 0.0]);
    assert!(!viewport.set_size(0.0, 0.0));

    let transform = ViewTransform::new([960.0, 640.0], [12.5, -7.25], 2.5);
    assert_eq!(transform.center(), [12.5, -7.25]);
    assert_eq!(transform.zoom(), 2.5);
    assert_eq!(transform.viewport_size(), [960.0, 640.0]);
    assert_eq!(transform.width(), 960.0);
    assert_eq!(transform.height(), 640.0);

    let points = [[12.5, -7.25], [100.0, 50.0], [-333.25, 222.75], [0.0, 0.0]];
    let layer = transform.layer_transform();
    assert_eq!(layer.scale, transform.zoom());
    for world in points {
        let viewport_point = transform.world_to_viewport(world);
        let back = transform.viewport_to_world(viewport_point);
        assert_close(back[0], world[0], 1e-4, "world roundtrip x");
        assert_close(back[1], world[1], 1e-4, "world roundtrip y");

        // Layer placement (world * scale + offset) agrees with the canonical transform.
        let placed = layer.apply(world);
        assert_close(placed[0], viewport_point[0], 1e-3, "layer agrees x");
        assert_close(placed[1], viewport_point[1], 1e-3, "layer agrees y");
    }
    for viewport_point in [[0.0, 0.0], [777.25, 123.5], [960.0, 640.0]] {
        let world = transform.viewport_to_world(viewport_point);
        let back = transform.world_to_viewport(world);
        assert_close(back[0], viewport_point[0], 1e-4, "viewport roundtrip x");
        assert_close(back[1], viewport_point[1], 1e-4, "viewport roundtrip y");
    }

    let delta = transform.viewport_delta_to_world_delta([25.0, -10.0]);
    assert_close(delta[0], 10.0, 1e-5, "delta x scaled by inverse zoom");
    assert_close(delta[1], -4.0, 1e-5, "delta y scaled by inverse zoom");
    assert_eq!(
        transform.viewport_delta_to_world_delta([f32::NAN, 1.0]),
        [0.0, 0.0]
    );
    assert_eq!(
        transform.viewport_delta_to_world_delta([f32::INFINITY, 1.0]),
        [0.0, 0.0]
    );

    let visible = transform.visible_world_rect(0.0);
    let top_left = transform.viewport_to_world([0.0, 0.0]);
    let bottom_right = transform.viewport_to_world([960.0, 640.0]);
    assert_close(visible.x, top_left[0], 1e-4, "visible from inverse x");
    assert_close(visible.y, top_left[1], 1e-4, "visible from inverse y");
    assert_close(
        visible.width,
        bottom_right[0] - top_left[0],
        1e-4,
        "visible from inverse width",
    );
    assert_close(
        visible.height,
        bottom_right[1] - top_left[1],
        1e-4,
        "visible from inverse height",
    );
    let padded = transform.visible_world_rect(10.0);
    let pad_tl = transform.viewport_to_world([-10.0, -10.0]);
    let pad_br = transform.viewport_to_world([970.0, 650.0]);
    assert_close(padded.x, pad_tl[0], 1e-4, "padded inverse x");
    assert_close(padded.y, pad_tl[1], 1e-4, "padded inverse y");
    assert_close(
        padded.width,
        pad_br[0] - pad_tl[0],
        1e-4,
        "padded inverse width",
    );
    assert_close(
        padded.height,
        pad_br[1] - pad_tl[1],
        1e-4,
        "padded inverse height",
    );
    assert_eq!(transform.visible_world_rect(f32::NAN), visible);
    assert_eq!(transform.visible_world_rect(-1.0), visible);

    // Non-finite inputs sanitize consistently.
    let sanitized = ViewTransform::new([f32::NAN, -5.0], [f32::INFINITY, f32::NAN], f32::INFINITY);
    assert_eq!(sanitized.viewport_size(), [0.0, 0.0]);
    assert_eq!(sanitized.center(), [0.0, 0.0]);
    assert_eq!(sanitized.zoom(), 1.0);
    assert_eq!(sanitized.world_to_viewport([f32::NAN, 0.0]), [0.0, 0.0]);
    assert_eq!(sanitized.viewport_to_world([f32::NAN, 0.0]), [0.0, 0.0]);
    assert_eq!(
        ViewTransform::new([800.0, 600.0], [3.0, 4.0], 100.0).zoom(),
        MAX_ZOOM
    );
    assert_eq!(
        ViewTransform::new([800.0, 600.0], [3.0, 4.0], 0.0).zoom(),
        MIN_ZOOM
    );
    assert_eq!(
        Camera::from_view_state(&ViewState {
            schema_version: VIEW_STATE_SCHEMA_VERSION,
            center_x: f32::NAN,
            center_y: 3.0,
            zoom: f32::NAN,
        })
        .view_state(),
        ViewState {
            schema_version: VIEW_STATE_SCHEMA_VERSION,
            center_x: 0.0,
            center_y: 3.0,
            zoom: 1.0,
        }
    );
}

#[test]
fn input_math_and_handle_commands() {
    // Wheel zoom factor: clamp(exp(dy / 200), 0.05, 20); invalid/zero deltas are 1.
    assert_eq!(wheel_zoom_factor(0.0), 1.0);
    assert_eq!(wheel_zoom_factor(-0.0), 1.0);
    assert_eq!(wheel_zoom_factor(f32::NAN), 1.0);
    assert_eq!(wheel_zoom_factor(f32::INFINITY), 1.0);
    assert_eq!(wheel_zoom_factor(f32::NEG_INFINITY), 1.0);
    let up = wheel_factor(40.0);
    let down = wheel_factor(-40.0);
    assert!(up > 1.0 && down < 1.0, "wheel direction sign");
    assert_close(wheel_zoom_factor(40.0), up, 1e-6, "wheel zoom in");
    assert_close(wheel_zoom_factor(-40.0), down, 1e-6, "wheel zoom out");
    assert_close(
        wheel_zoom_factor(40.0) * wheel_zoom_factor(-40.0),
        1.0,
        1e-5,
        "equal opposite wheel factors are reciprocal",
    );
    assert_eq!(wheel_zoom_factor(1.0e9), 20.0);
    assert_eq!(wheel_zoom_factor(-1.0e9), 0.05);

    assert_eq!(magnify_zoom_factor(0.25), Some(1.25));
    assert_eq!(magnify_zoom_factor(0.0), Some(1.0));
    assert_eq!(magnify_zoom_factor(-1.0), None);
    assert_eq!(magnify_zoom_factor(f32::NAN), None);

    let temp = TempDir::new("input");
    let paths = temp.paths();
    let store = ViewStore::new(paths.state.clone());
    let viewport = Rc::new(Viewport::new(800.0, 600.0));
    let handle = CameraHandle::from_store(Some(store.clone()), Rc::clone(&viewport));
    assert!(handle.focus_point([10.0, 20.0], Some(2.0)));
    assert_eq!(handle.center(), [10.0, 20.0]);
    assert_eq!(handle.zoom(), 2.0);
    assert_eq!(handle.viewport_size(), [800.0, 600.0]);
    let screen = handle.world_to_viewport([12.0, 22.0]);
    assert_close(screen[0], 404.0, 1e-3, "handle world_to_viewport x");
    assert_close(screen[1], 304.0, 1e-3, "handle world_to_viewport y");
    let world = handle.viewport_to_world(screen);
    assert_close(world[0], 12.0, 1e-3, "handle viewport_to_world x");
    assert_close(world[1], 22.0, 1e-3, "handle viewport_to_world y");
    let visible = handle.visible_world_rect(0.0);
    assert_close(visible.width, 400.0, 1e-3, "handle visible width");
    assert_close(visible.height, 300.0, 1e-3, "handle visible height");

    let start = drag_begin(&handle);
    assert_eq!(start, [10.0, 20.0]);
    assert!(
        !handle.drag_to(start, f32::NAN, 0.0),
        "invalid drag delta keeps start"
    );
    assert_eq!(handle.center(), start);
    assert!(drag_end(&handle, start, 40.0, 30.0, false));
    assert_eq!(handle.center(), [-10.0, 5.0]);
    // Each drag event applies its incremental delta from the current center; after the drag
    // ended, this cumulative delta starts from the current center again.
    assert!(drag_move(&handle, start, 100.0, 60.0));
    assert_eq!(handle.center(), [-60.0, -25.0]);
    assert!(drag_end(&handle, start, 100.0, 60.0, true));
    assert_eq!(handle.center(), [10.0, 20.0]);
    assert_eq!(store.load().center_x, 10.0);
    let bad_start = handle.begin_drag();
    assert!(bad_start.iter().all(|value| value.is_finite()));

    // Discrete pan and zoom-at-cursor commands persist immediately.
    assert!(handle.pan_by_screen_delta(0.0, 40.0));
    assert_eq!(handle.center(), [10.0, 0.0]);
    assert_eq!(handle.zoom(), 2.0);

    let cursor = [650.0, 150.0];
    let world_before = handle.viewport_to_world(cursor);
    assert!(handle.zoom_at_screen(cursor, 1.2));
    assert_close(handle.zoom(), 2.4, 1e-4, "zoom_at_screen factor");
    let world_after = handle.viewport_to_world(cursor);
    assert_close(world_after[0], world_before[0], 1e-3, "zoom anchor x");
    assert_close(world_after[1], world_before[1], 1e-3, "zoom anchor y");

    assert!(handle.apply_magnify(0.25, [100.0, 100.0]));
    assert_close(handle.zoom(), 3.0, 1e-4, "magnify zoom");
    assert!(handle.fit_bounds(Rect::new(-50.0, -25.0, 100.0, 50.0), 10.0));
    assert_eq!(handle.center(), [0.0, 0.0]);
    assert!(handle.focus_point([33.0, -44.0], Some(1.5)));

    let persisted = store.load();
    assert_eq!(persisted.center_x, 33.0);
    assert_eq!(persisted.center_y, -44.0);
    assert_eq!(persisted.zoom, 1.5);

    // New State loads the restored view without a script.
    let state = State::with_paths(paths.clone());
    assert_eq!(state.camera.center(), [33.0, -44.0]);
    assert_eq!(state.camera.zoom(), 1.5);
    assert_eq!(state.viewport.size(), [960.0, 640.0]);
    assert!(state.camera.reset());
    assert_eq!(store.load(), ViewState::default());
}

#[test]
fn continuous_input_coalesces_persistence_and_flush_persists() {
    let temp = TempDir::new("coalesce");
    let paths = temp.paths();
    let store = ViewStore::new(paths.state.clone());
    let viewport = Rc::new(Viewport::new(800.0, 600.0));
    let handle = CameraHandle::from_store(Some(store.clone()), Rc::clone(&viewport));

    // Discrete command persists immediately.
    assert!(handle.focus_point([10.0, 20.0], Some(2.0)));
    let baseline = std::fs::read_to_string(&paths.state).unwrap();
    assert!(!handle.has_pending_persist());

    // Continuous magnify changes stay in memory until an explicit flush.
    assert!(handle.apply_magnify(0.25, [100.0, 100.0]));
    assert!(handle.has_pending_persist());
    assert_eq!(std::fs::read_to_string(&paths.state).unwrap(), baseline);
    assert_close(handle.zoom(), 2.5, 1e-4, "deferred zoom in memory");
    assert!(handle.apply_magnify(0.2, [650.0, 150.0]));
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
    assert!(handle.apply_magnify(0.25, [100.0, 100.0]));
    assert!(handle.has_pending_persist());
    let pending_zoom = handle.zoom();
    let before_reset = std::fs::read_to_string(&paths.state).unwrap();
    assert_ne!(store.load().zoom, pending_zoom);
    assert!(handle.reset());
    assert!(!handle.has_pending_persist());
    assert_ne!(std::fs::read_to_string(&paths.state).unwrap(), before_reset);
    assert_eq!(store.load(), ViewState::default());
}

#[test]
fn incremental_drag_composes_with_wheel_zoom_and_resets_per_drag() {
    let temp = TempDir::new("incremental-drag");
    let paths = temp.paths();
    let store = ViewStore::new(paths.state.clone());
    let viewport = Rc::new(Viewport::new(800.0, 600.0));
    let handle = CameraHandle::from_store(Some(store.clone()), Rc::clone(&viewport));
    assert!(handle.focus_point([10.0, 20.0], Some(2.0)));

    let start = drag_begin(&handle);
    assert!(drag_move(&handle, start, 40.0, 30.0));
    assert_eq!(handle.center(), [-10.0, 5.0]);

    // An invalid delta is ignored and must not corrupt the stored previous delta.
    assert!(!handle.drag_to(start, f32::NAN, 50.0));
    assert_eq!(handle.center(), [-10.0, 5.0]);

    // Wheel zoom during the drag changes center and zoom; the next incremental drag step uses
    // the current center and new zoom instead of snapping back to the Down center.
    let cursor = [600.0, 150.0];
    let world_before = handle.viewport_to_world(cursor);
    assert!(handle.zoom_at_screen(cursor, 1.5));
    assert_close(handle.zoom(), 3.0, 1e-4, "wheel zoom during drag");
    let world_after = handle.viewport_to_world(cursor);
    assert_close(world_after[0], world_before[0], 1e-3, "wheel anchor x");
    assert_close(world_after[1], world_before[1], 1e-3, "wheel anchor y");
    let after_zoom = handle.center();

    assert!(drag_move(&handle, start, 100.0, 60.0));
    assert_close(
        handle.center()[0],
        after_zoom[0] - 60.0 / 3.0,
        1e-4,
        "incremental drag after zoom x",
    );
    assert_close(
        handle.center()[1],
        after_zoom[1] - 30.0 / 3.0,
        1e-4,
        "incremental drag after zoom y",
    );
    let composed_center = handle.center();

    // Up at unchanged coordinates is a no-op that still flushes the composed state.
    assert!(!drag_end(&handle, start, 100.0, 60.0, false));
    assert_eq!(handle.center(), composed_center);
    assert!(!handle.has_pending_persist());
    let saved = store.load();
    assert_close(saved.center_x, composed_center[0], 1e-4, "composed saved x");
    assert_close(saved.center_y, composed_center[1], 1e-4, "composed saved y");
    assert_close(saved.zoom, 3.0, 1e-4, "composed saved zoom");

    // Ending the drag resets the stored cumulative delta for the next drag.
    let start2 = drag_begin(&handle);
    assert_eq!(start2, composed_center);
    assert!(drag_move(&handle, start2, 10.0, 0.0));
    assert_close(
        handle.center()[0],
        start2[0] - 10.0 / 3.0,
        1e-4,
        "new drag starts from a reset delta",
    );
    assert_close(handle.center()[1], start2[1], 1e-4, "new drag keeps y");

    // Cancellation restores the captured start center and also resets the stored delta.
    assert!(drag_end(&handle, start2, 10.0, 0.0, true));
    assert_eq!(handle.center(), start2);
    let start3 = drag_begin(&handle);
    assert!(drag_move(&handle, start3, 10.0, 0.0));
    assert_close(
        handle.center()[0],
        start2[0] - 10.0 / 3.0,
        1e-4,
        "drag after cancel starts from a reset delta",
    );
    assert!(drag_end(&handle, start3, 10.0, 0.0, true));
    assert_eq!(handle.center(), start2);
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

    let resolved = Paths::resolve(root, None, None, None);
    assert_eq!(resolved.config, root.join("config.json"));
    assert_eq!(
        resolved.state,
        root.join("state").join("workspace-view.json")
    );
    assert_eq!(resolved.tool, None);

    let repo = hippocompass_host::paths::repo_root();
    assert!(
        repo.join("Cargo.toml").is_file(),
        "repo_root should point at the workspace root, got {}",
        repo.display()
    );
    assert_eq!(Paths::for_root(&repo).config, repo.join("config.json"));
}

#[test]
fn paths_cli_tool_argument_parses_and_takes_precedence() {
    let args = vec!["--tool".to_owned(), "/tmp/tool-a".to_owned()];
    assert_eq!(
        hippocompass_host::paths::parse_tool_arg(&args),
        Some(PathBuf::from("/tmp/tool-a"))
    );
    let args = vec!["--other".to_owned(), "--tool=/tmp/tool-b".to_owned()];
    assert_eq!(
        hippocompass_host::paths::parse_tool_arg(&args),
        Some(PathBuf::from("/tmp/tool-b"))
    );
    assert_eq!(
        hippocompass_host::paths::parse_tool_arg(&["--tool".to_owned()]),
        None
    );
    assert_eq!(
        hippocompass_host::paths::parse_tool_arg(&["--tool=".to_owned()]),
        None
    );

    let root = std::path::Path::new("/tmp/hippocompass-tool-cli-root");
    let paths = Paths::from_env_at_and_args(
        root,
        &[
            "--tool".to_owned(),
            "/tmp/cli-tool".to_owned(),
            "--tree".to_owned(),
            "/tmp/tree.json".to_owned(),
        ],
    );
    assert_eq!(paths.tool, Some(PathBuf::from("/tmp/cli-tool")));
    assert_eq!(paths.config, root.join("config.json"));
    assert_eq!(paths.state, root.join("state").join("workspace-view.json"));
}
