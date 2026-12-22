mod common;

use common::{TempDir, assert_close, assert_rect_close, wheel_factor};
use hippocompass_host::camera::{MAX_ZOOM, Rect, ViewStore};
use hippocompass_host::grid::{
    LINE_WIDTH, MAX_LINES_PER_AXIS, MAX_SCREEN_SPACING, MIN_SCREEN_SPACING, grid_geometry,
    world_step,
};
use hippocompass_host::view::{BACKGROUND_KEY, GRID_KEY, VIEWPORT_KEY};
use hippocompass_host::viewport::ViewTransform;
use hippocompass_host::world::World;
use hippocompass_host::{State, view};
use rune::{Env, GesturePhase, MagnifyEvent, Mods, PointerButton, Runtime, WheelEvent};

fn rect_of(rt: &Runtime<State>, key: &str) -> [f32; 4] {
    rt.elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some(key))
        .unwrap_or_else(|| panic!("missing element {key}"))
        .rect
}

#[test]
fn empty_workspace_renders_only_native_infrastructure() {
    let temp = TempDir::new("invariant");
    let paths = temp.paths();
    let state_file = paths.state.clone();
    let state = State::with_paths(paths);
    let mut rt = Runtime::new(state, view, (960.0, 640.0), Env::new(true, 1.0));
    rt.frame(0.0);

    let elements = rt.elements();
    let keys: Vec<&str> = elements
        .iter()
        .filter_map(|element| element.key.as_deref())
        .collect();
    for expected in [VIEWPORT_KEY, BACKGROUND_KEY, GRID_KEY] {
        assert!(
            keys.contains(&expected),
            "missing structural key {expected}; keys={keys:?}"
        );
    }
    assert_eq!(
        keys.len(),
        3,
        "empty workspace must emit only viewport/background/grid; keys={keys:?}"
    );

    for element in &elements {
        let key = element
            .key
            .as_deref()
            .unwrap_or_else(|| panic!("unexpected unkeyed element at {}", element.path));
        assert!(
            matches!(key, VIEWPORT_KEY | BACKGROUND_KEY | GRID_KEY),
            "unexpected element key {key}"
        );
        assert!(element.text.is_none(), "no text allowed on {key}");
        assert!(element.label.is_none(), "no label allowed on {key}");
        assert!(
            element.accessible_name.is_none(),
            "no accessible name allowed on {key}"
        );
        assert!(element.help.is_none() && element.description.is_none());
        assert!(!element.focusable, "no focusable control allowed on {key}");
        assert!(
            matches!(element.role, "group" | "none"),
            "unexpected role {} on {key}",
            element.role
        );
        assert!(!matches!(
            element.role,
            "button" | "textbox" | "link" | "menuitem" | "heading" | "switch" | "slider"
        ));
        let lower = key.to_lowercase();
        for forbidden in [
            "content",
            "overlay",
            "panel",
            "toolbar",
            "hud",
            "minimap",
            "inspector",
            "menu",
            "placeholder",
        ] {
            assert!(!lower.contains(forbidden), "forbidden key {key}");
        }
    }

    let find = |key: &str| {
        elements
            .iter()
            .find(|element| element.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("missing element {key}"))
    };

    let viewport = find(VIEWPORT_KEY);
    assert!(viewport.clips, "viewport clips its children");
    assert_rect_close(viewport.rect, [0.0, 0.0, 960.0, 640.0], 0.01);

    let background = find(BACKGROUND_KEY);
    assert_rect_close(background.rect, [0.0, 0.0, 960.0, 640.0], 0.01);
    assert!(background.fill.a > 0.0, "background fills the viewport");
    assert_eq!(background.role, "none");

    let grid = find(GRID_KEY);
    assert_rect_close(grid.rect, [0.0, 0.0, 960.0, 640.0], 0.01);
    assert_eq!(
        grid.role, "none",
        "grid is decorative/native infrastructure"
    );

    // Always-present RootScene defaults plus the id-only World record referenced by it.
    let state = &rt.state;
    assert!(
        state.content().is_none(),
        "empty workspace has no content node"
    );
    assert!(state.root_scene.content_id().is_none());
    assert_eq!(state.world.id(), World::FIRST_ID);
    assert_eq!(state.root_scene.world(), state.world.id());
    assert_eq!(
        state.root_scene.order(),
        vec![
            state.root_scene.root_id(),
            state.root_scene.camera_id(),
            state.root_scene.background_id(),
            state.root_scene.grid_id(),
        ]
    );
    assert!(state.paths.tool.is_none());

    // Viewport size comes from Cx::window_size() and is owned by the runtime Viewport;
    // resizing never persists view state.
    assert_eq!(rt.state.viewport.size(), [960.0, 640.0]);
    assert_eq!(rt.state.camera.viewport_size(), [960.0, 640.0]);
    assert!(!state_file.exists());
    rt.set_viewport((800.0, 500.0), 1.0);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.viewport.size(), [800.0, 500.0]);
    assert_eq!(rt.state.camera.viewport_size(), [800.0, 500.0]);
    assert_rect_close(rect_of(&rt, VIEWPORT_KEY), [0.0, 0.0, 800.0, 500.0], 0.01);
    assert_rect_close(rect_of(&rt, BACKGROUND_KEY), [0.0, 0.0, 800.0, 500.0], 0.01);
    assert_rect_close(rect_of(&rt, GRID_KEY), [0.0, 0.0, 800.0, 500.0], 0.01);
    assert!(
        !state_file.exists(),
        "viewport resize must not persist view state"
    );
    assert_eq!(rt.elements().len(), 3);
}

#[test]
fn grid_is_adaptive_world_aligned_and_bounded() {
    for zoom in [0.1_f32, 0.17, 0.25, 0.5, 1.0, 1.37, 2.0, 4.0, 8.0] {
        let step = world_step(zoom);
        let spacing = step * zoom;
        assert!(
            spacing >= MIN_SCREEN_SPACING - 1e-3 && spacing <= MAX_SCREEN_SPACING + 1e-3,
            "spacing {spacing} at zoom {zoom} outside [{MIN_SCREEN_SPACING}, {MAX_SCREEN_SPACING}]"
        );

        let transform = ViewTransform::new([960.0, 640.0], [37.25, -18.5], zoom);
        let geometry = grid_geometry(&transform);
        assert_eq!(geometry.line_width, LINE_WIDTH);
        assert_close(geometry.screen_spacing, step * zoom, 1e-3, "screen spacing");
        assert!(geometry.vertical.len() <= MAX_LINES_PER_AXIS);
        assert!(geometry.horizontal.len() <= MAX_LINES_PER_AXIS);
        let bound = (960.0 / MIN_SCREEN_SPACING).ceil() as usize + 2;
        assert!(
            geometry.vertical.len() <= bound,
            "vertical line count {} exceeds {bound} at zoom {zoom}",
            geometry.vertical.len()
        );
        let bound = (640.0 / MIN_SCREEN_SPACING).ceil() as usize + 2;
        assert!(
            geometry.horizontal.len() <= bound,
            "horizontal line count {} exceeds {bound} at zoom {zoom}",
            geometry.horizontal.len()
        );

        for line in &geometry.vertical {
            let ratio = line.world / step;
            assert!(
                (ratio - ratio.round()).abs() < 1e-3,
                "line world {} is not a multiple of step {step}",
                line.world
            );
            let expected = transform.world_to_viewport([line.world, 0.0])[0];
            assert_close(line.screen, expected, 1e-2, "vertical line screen position");
            assert!(
                line.screen >= -1e-2 && line.screen <= 960.0 + 1e-2,
                "vertical line {} outside viewport",
                line.screen
            );
        }
        for line in &geometry.horizontal {
            let ratio = line.world / step;
            assert!((ratio - ratio.round()).abs() < 1e-3);
            let expected = transform.world_to_viewport([0.0, line.world])[1];
            assert_close(
                line.screen,
                expected,
                1e-2,
                "horizontal line screen position",
            );
            assert!(
                line.screen >= -1e-2 && line.screen <= 640.0 + 1e-2,
                "horizontal line {} outside viewport",
                line.screen
            );
        }
        if let Some(origin) = geometry
            .vertical
            .iter()
            .find(|line| line.world.abs() < 1e-6)
        {
            assert!(origin.major, "world axis is a major line");
        }
        if let Some(origin) = geometry
            .horizontal
            .iter()
            .find(|line| line.world.abs() < 1e-6)
        {
            assert!(origin.major, "world axis is a major line");
        }
    }

    // Pathologically large viewports are capped per axis.
    let huge = grid_geometry(&ViewTransform::new([100_000.0, 100_000.0], [0.0, 0.0], 1.0));
    assert!(huge.vertical.len() <= MAX_LINES_PER_AXIS);
    assert!(huge.horizontal.len() <= MAX_LINES_PER_AXIS);

    // Zero or invalid viewports produce no lines and do not panic.
    let zero = grid_geometry(&ViewTransform::new([0.0, 0.0], [0.0, 0.0], 1.0));
    assert_eq!(zero.line_count(), 0);
    let invalid = grid_geometry(&ViewTransform::new(
        [f32::NAN, 400.0],
        [f32::NAN, f32::INFINITY],
        f32::NAN,
    ));
    assert_eq!(invalid.line_count(), 0);
}

#[test]
fn grid_pans_and_zooms_with_camera_and_background_stays_screen_space() {
    let temp = TempDir::new("grid");
    let paths = temp.paths();
    let state = State::with_paths(paths.clone());

    let base = state.camera.view_transform();
    let base_geom = grid_geometry(&base);
    assert!(base_geom.line_count() > 0);

    // Pan by screen delta: world step stays, lines shift by the exact screen delta.
    assert!(state.camera.pan_by_screen_delta(37.0, -19.0));
    let panned = state.camera.view_transform();
    let panned_geom = grid_geometry(&panned);
    assert_eq!(panned_geom.world_step, base_geom.world_step);
    for line in &base_geom.vertical {
        if let Some(moved) = panned_geom
            .vertical
            .iter()
            .find(|candidate| (candidate.world - line.world).abs() < 1e-3)
        {
            assert_close(moved.screen, line.screen + 37.0, 1e-2, "vertical grid pan");
        }
    }
    for line in &base_geom.horizontal {
        if let Some(moved) = panned_geom
            .horizontal
            .iter()
            .find(|candidate| (candidate.world - line.world).abs() < 1e-3)
        {
            assert_close(
                moved.screen,
                line.screen - 19.0,
                1e-2,
                "horizontal grid pan",
            );
        }
    }
    assert_ne!(
        panned_geom
            .vertical
            .iter()
            .map(|line| line.screen.to_bits())
            .collect::<Vec<_>>(),
        base_geom
            .vertical
            .iter()
            .map(|line| line.screen.to_bits())
            .collect::<Vec<_>>()
    );

    // Zooming at the cursor keeps anchor world position fixed and keeps spacing/width bounded.
    let cursor = [700.0, 200.0];
    let anchor_world = panned.viewport_to_world(cursor);
    assert!(state.camera.zoom_at_screen(cursor, 2.5));
    let zoomed = state.camera.view_transform();
    let zoomed_geom = grid_geometry(&zoomed);
    let anchor_after = zoomed.viewport_to_world(cursor);
    assert_close(anchor_after[0], anchor_world[0], 1e-2, "grid zoom anchor x");
    assert_close(anchor_after[1], anchor_world[1], 1e-2, "grid zoom anchor y");
    assert!(zoomed_geom.screen_spacing >= MIN_SCREEN_SPACING - 1e-3);
    assert!(zoomed_geom.screen_spacing <= MAX_SCREEN_SPACING + 1e-3);
    assert_eq!(zoomed_geom.line_width, LINE_WIDTH);
    assert!(zoomed_geom.vertical.len() <= (960.0 / MIN_SCREEN_SPACING).ceil() as usize + 2);
    assert_ne!(zoomed.zoom(), panned.zoom());
    for line in &zoomed_geom.vertical {
        let expected = zoomed.world_to_viewport([line.world, 0.0])[0];
        assert_close(
            line.screen,
            expected,
            1e-2,
            "grid uses canonical projection",
        );
    }

    // Headless: background stays screen-space while grid geometry responds to camera state.
    let fresh = State::with_paths(paths);
    assert!(fresh.camera.reset());
    let mut rt = Runtime::new(fresh, view, (960.0, 640.0), Env::new(true, 1.0));
    rt.frame(0.0);
    let background_before = rect_of(&rt, BACKGROUND_KEY);
    assert_rect_close(background_before, [0.0, 0.0, 960.0, 640.0], 0.01);
    let before_geom = grid_geometry(&rt.state.camera.view_transform());
    assert!(rt.state.camera.pan_by_screen_delta(48.0, -24.0));
    rt.frame(1.0 / 60.0);
    let after_geom = grid_geometry(&rt.state.camera.view_transform());
    assert_ne!(
        after_geom
            .vertical
            .iter()
            .map(|line| line.screen.to_bits())
            .collect::<Vec<_>>(),
        before_geom
            .vertical
            .iter()
            .map(|line| line.screen.to_bits())
            .collect::<Vec<_>>()
    );
    assert_eq!(
        rect_of(&rt, BACKGROUND_KEY),
        background_before,
        "background is screen-space and camera-independent"
    );
    assert_rect_close(rect_of(&rt, GRID_KEY), [0.0, 0.0, 960.0, 640.0], 0.01);
    assert_eq!(rt.elements().len(), 3);
}

#[test]
fn native_wheel_default_and_magnify_drive_camera_and_redraw() {
    let temp = TempDir::new("wheel");
    let paths = temp.paths();
    let store = ViewStore::new(paths.state.clone());
    let state = State::with_paths(paths);
    let mut rt = Runtime::new(state, view, (960.0, 640.0), Env::new(true, 1.0));
    rt.frame(0.0);

    // Plain vertical wheel zooms at the cursor through the native default policy.
    let commits = rt.stats.commits;
    let cursor = [640.0, 220.0];
    let before = rt.state.camera.view_transform();
    let world_before = before.viewport_to_world(cursor);
    rt.wheel_event(WheelEvent::new(0.0, 40.0).at(cursor[0], cursor[1]));
    rt.frame(1.0 / 60.0);
    let after = rt.state.camera.view_transform();
    assert_close(
        after.zoom(),
        before.zoom() * wheel_factor(40.0),
        1e-4,
        "plain wheel zoom factor",
    );
    let world_after = after.viewport_to_world(cursor);
    assert_close(
        world_after[0],
        world_before[0],
        1e-2,
        "plain wheel anchor x",
    );
    assert_close(
        world_after[1],
        world_before[1],
        1e-2,
        "plain wheel anchor y",
    );
    assert!(rt.stats.commits > commits, "wheel zoom commits/redraws");
    assert!(
        rt.state.content().is_none(),
        "native wheel input creates no content VM"
    );
    assert_close(
        store.load().zoom,
        after.zoom(),
        1e-4,
        "wheel zoom persisted on frame",
    );
    assert!(!rt.state.camera.has_pending_persist());

    // Negative dy zooms out at the cursor.
    let before = rt.state.camera.view_transform();
    let world_before = before.viewport_to_world(cursor);
    rt.wheel_event(WheelEvent::new(0.0, -40.0).at(cursor[0], cursor[1]));
    rt.frame(1.0 / 60.0);
    let after = rt.state.camera.view_transform();
    assert_close(
        after.zoom(),
        before.zoom() * wheel_factor(-40.0),
        1e-4,
        "plain wheel zoom out factor",
    );
    let world_after = after.viewport_to_world(cursor);
    assert_close(world_after[0], world_before[0], 1e-2, "zoom out anchor x");
    assert_close(world_after[1], world_before[1], 1e-2, "zoom out anchor y");

    // Cmd/Ctrl plain wheel still zooms at the pointer (same default policy).
    let before = rt.state.camera.view_transform();
    let world_before = before.viewport_to_world(cursor);
    rt.wheel_event(
        WheelEvent::new(0.0, 40.0)
            .at(cursor[0], cursor[1])
            .mods(Mods::CMD),
    );
    rt.frame(1.0 / 60.0);
    let after = rt.state.camera.view_transform();
    assert_close(
        after.zoom(),
        before.zoom() * wheel_factor(40.0),
        1e-4,
        "cmd-wheel zoom factor",
    );
    let world_after = after.viewport_to_world(cursor);
    assert_close(world_after[0], world_before[0], 1e-2, "cmd-wheel anchor x");
    assert_close(world_after[1], world_before[1], 1e-2, "cmd-wheel anchor y");

    let before = rt.state.camera.view_transform();
    let world_before = before.viewport_to_world(cursor);
    rt.wheel_event(
        WheelEvent::new(0.0, 40.0)
            .at(cursor[0], cursor[1])
            .mods(Mods::CTRL),
    );
    rt.frame(1.0 / 60.0);
    let after = rt.state.camera.view_transform();
    assert_close(
        after.zoom(),
        before.zoom() * wheel_factor(40.0),
        1e-4,
        "ctrl-wheel zoom factor",
    );
    let world_after = after.viewport_to_world(cursor);
    assert_close(world_after[0], world_before[0], 1e-2, "ctrl-wheel anchor x");
    assert_close(world_after[1], world_before[1], 1e-2, "ctrl-wheel anchor y");

    // Shift/Alt wheel pans instead of zooming.
    let before = rt.state.camera.view_transform();
    rt.wheel_event(
        WheelEvent::new(0.0, -40.0)
            .at(480.0, 320.0)
            .mods(Mods::SHIFT),
    );
    rt.frame(1.0 / 60.0);
    let after = rt.state.camera.view_transform();
    assert_eq!(after.zoom(), before.zoom(), "shift wheel keeps zoom");
    assert_close(
        after.center()[0],
        before.center()[0],
        1e-4,
        "shift wheel keeps x",
    );
    assert_close(
        after.center()[1],
        before.center()[1] + 40.0 / before.zoom(),
        1e-3,
        "shift wheel pans y",
    );
    assert_close(
        store.load().center_y,
        after.center()[1],
        1e-4,
        "shift wheel pan persisted",
    );

    // Trackpad/touch and precise scroll pan.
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
    rt.wheel_event(WheelEvent::new(12.0, -8.0).at(480.0, 320.0).precise(true));
    rt.frame(1.0 / 60.0);
    let after = rt.state.camera.view_transform();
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

    // Trackpad/touch pinch reaches on_magnify (native) and zooms at the pointer.
    let before = rt.state.camera.view_transform();
    let cursor = [300.0, 420.0];
    let world_before = before.viewport_to_world(cursor);
    rt.magnify_event(
        MagnifyEvent::new(0.25)
            .at(cursor[0], cursor[1])
            .phase(GesturePhase::Began),
    );
    rt.magnify_event(
        MagnifyEvent::new(0.0)
            .at(cursor[0], cursor[1])
            .phase(GesturePhase::Moved),
    );
    rt.magnify_event(
        MagnifyEvent::new(0.0)
            .at(cursor[0], cursor[1])
            .phase(GesturePhase::Ended),
    );
    rt.frame(1.0 / 60.0);
    let after = rt.state.camera.view_transform();
    assert_close(
        after.zoom(),
        before.zoom() * 1.25,
        1e-4,
        "magnify zoom factor",
    );
    let world_after = after.viewport_to_world(cursor);
    assert_close(world_after[0], world_before[0], 1e-2, "magnify anchor x");
    assert_close(world_after[1], world_before[1], 1e-2, "magnify anchor y");
    assert!(
        rt.state.content().is_none(),
        "native magnify input creates no content VM"
    );

    // Native input never adds visible UI elements.
    assert_eq!(rt.elements().len(), 3);
    assert_eq!(
        rt.elements()
            .iter()
            .filter(|element| element.text.is_some() || element.label.is_some())
            .count(),
        0
    );
}

#[test]
fn repeated_equal_opposite_wheel_pairs_cancel_without_drift() {
    let temp = TempDir::new("wheel-cancel");
    let paths = temp.paths();
    let store = ViewStore::new(paths.state.clone());
    let state = State::with_paths(paths);
    let mut rt = Runtime::new(state, view, (960.0, 640.0), Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(rt.state.camera.focus_point([75.0, -45.0], Some(1.75)));
    rt.frame(1.0 / 60.0);

    let cursor = [700.0, 180.0];
    let start = rt.state.camera.view_transform();
    let start_zoom = start.zoom();
    let start_center = start.center();
    let start_world_anchor = start.viewport_to_world(cursor);

    // Equal opposite wheel pairs must cancel through the native default wheel policy. The old
    // linear factor drifted by (1 + a)(1 - a) = 0.96 per +40/-40 pair, losing most zoom quickly.
    for _ in 0..32 {
        rt.wheel_event(WheelEvent::new(0.0, 40.0).at(cursor[0], cursor[1]));
        rt.frame(1.0 / 60.0);
        rt.wheel_event(WheelEvent::new(0.0, -40.0).at(cursor[0], cursor[1]));
        rt.frame(1.0 / 60.0);
    }

    let end = rt.state.camera.view_transform();
    assert_close(
        end.zoom(),
        start_zoom,
        1e-4,
        "repeated up/down wheel pairs return zoom",
    );
    assert_close(
        end.center()[0],
        start_center[0],
        1e-3,
        "repeated up/down wheel pairs return center x",
    );
    assert_close(
        end.center()[1],
        start_center[1],
        1e-3,
        "repeated up/down wheel pairs return center y",
    );
    let end_world_anchor = end.viewport_to_world(cursor);
    assert_close(
        end_world_anchor[0],
        start_world_anchor[0],
        1e-3,
        "repeated up/down wheel pairs return world anchor x",
    );
    assert_close(
        end_world_anchor[1],
        start_world_anchor[1],
        1e-3,
        "repeated up/down wheel pairs return world anchor y",
    );
    assert_eq!(rt.elements().len(), 3);
    assert!(!rt.state.camera.has_pending_persist());
    let saved = store.load();
    assert_close(saved.zoom, end.zoom(), 1e-4, "persisted zoom matches");
    assert_close(
        saved.center_x,
        end.center()[0],
        1e-3,
        "persisted center x matches",
    );
    assert_close(
        saved.center_y,
        end.center()[1],
        1e-3,
        "persisted center y matches",
    );
}

#[test]
fn wheel_policy_modifiers_and_gesture_behavior() {
    let ctrl = Mods {
        ctrl: true,
        ..Mods::NONE
    };
    let ctrl_alt = Mods {
        ctrl: true,
        alt: true,
        ..Mods::NONE
    };
    let cmd_alt = Mods {
        cmd: true,
        alt: true,
        ..Mods::NONE
    };

    let temp = TempDir::new("wheel-mods");
    let paths = temp.paths();
    let store = ViewStore::new(paths.state.clone());
    let state = State::with_paths(paths);
    let mut rt = Runtime::new(state, view, (960.0, 640.0), Env::new(true, 1.0));
    rt.frame(0.0);

    // Shift + wheel pans.
    rt.wheel_event(
        WheelEvent::new(30.0, -50.0)
            .at(480.0, 320.0)
            .mods(Mods::SHIFT),
    );
    rt.frame(1.0 / 60.0);
    let transform = rt.state.camera.view_transform();
    let center = transform.center();
    assert_eq!(transform.zoom(), 1.0, "Shift wheel must not zoom");
    assert_close(center[0], -30.0, 1e-4, "Shift wheel pan x");
    assert_close(center[1], 50.0, 1e-4, "Shift wheel pan y");

    // Alt + wheel pans as well.
    rt.wheel_event(WheelEvent::new(0.0, 20.0).at(480.0, 320.0).mods(Mods::ALT));
    rt.frame(1.0 / 60.0);
    let transform = rt.state.camera.view_transform();
    let center = transform.center();
    assert_eq!(transform.zoom(), 1.0, "Alt wheel must not zoom");
    assert_close(center[0], -30.0, 1e-4, "Alt wheel leaves x");
    assert_close(center[1], 30.0, 1e-4, "Alt wheel pans y");

    // Ctrl/Cmd + Alt + wheel pans (Alt wins over Ctrl/Cmd).
    rt.wheel_event(WheelEvent::new(30.0, -50.0).at(480.0, 320.0).mods(ctrl_alt));
    rt.frame(1.0 / 60.0);
    let transform = rt.state.camera.view_transform();
    let center = transform.center();
    assert_eq!(transform.zoom(), 1.0, "Ctrl+Alt wheel must not zoom");
    assert_close(center[0], -60.0, 1e-4, "Ctrl+Alt wheel pans x");
    assert_close(center[1], 80.0, 1e-4, "Ctrl+Alt wheel pans y");
    assert_close(store.load().center_x, -60.0, 1e-4, "Ctrl+Alt pan persisted");

    rt.wheel_event(WheelEvent::new(0.0, 20.0).at(480.0, 320.0).mods(cmd_alt));
    rt.frame(1.0 / 60.0);
    let transform = rt.state.camera.view_transform();
    let center = transform.center();
    assert_eq!(transform.zoom(), 1.0, "Cmd+Alt wheel must not zoom");
    assert_close(center[0], -60.0, 1e-4, "Cmd+Alt wheel leaves x");
    assert_close(center[1], 60.0, 1e-4, "Cmd+Alt wheel pans y");

    // Touchscreen two-finger pans stay pans even with Cmd or Ctrl held.
    rt.wheel_event(
        WheelEvent::new(10.0, -20.0)
            .at(480.0, 320.0)
            .mods(Mods::CMD)
            .touch(true),
    );
    rt.frame(1.0 / 60.0);
    let transform = rt.state.camera.view_transform();
    let center = transform.center();
    assert_eq!(transform.zoom(), 1.0, "touch pan with Cmd must not zoom");
    assert_close(center[0], -70.0, 1e-4, "Cmd+touch pan x");
    assert_close(center[1], 80.0, 1e-4, "Cmd+touch pan y");

    rt.wheel_event(
        WheelEvent::new(0.0, 10.0)
            .at(480.0, 320.0)
            .mods(ctrl)
            .touch(true),
    );
    rt.frame(1.0 / 60.0);
    let transform = rt.state.camera.view_transform();
    let center = transform.center();
    assert_eq!(transform.zoom(), 1.0, "touch pan with Ctrl must not zoom");
    assert_close(center[0], -70.0, 1e-4, "Ctrl+touch pan leaves x");
    assert_close(center[1], 70.0, 1e-4, "Ctrl+touch pan y");

    // Precise trackpad scroll pans even when mostly vertical.
    rt.wheel_event(WheelEvent::new(12.0, -8.0).at(480.0, 320.0).precise(true));
    rt.frame(1.0 / 60.0);
    let transform = rt.state.camera.view_transform();
    let center = transform.center();
    assert_eq!(transform.zoom(), 1.0, "precise wheel must not zoom");
    assert_close(center[0], -82.0, 1e-4, "precise pan x");
    assert_close(center[1], 78.0, 1e-4, "precise pan y");

    // Horizontal-dominant wheel pans.
    rt.wheel_event(WheelEvent::new(24.0, -10.0).at(480.0, 320.0));
    rt.frame(1.0 / 60.0);
    let transform = rt.state.camera.view_transform();
    let center = transform.center();
    assert_eq!(transform.zoom(), 1.0, "horizontal wheel must not zoom");
    assert_close(center[0], -106.0, 1e-4, "horizontal wheel pans x");
    assert_close(center[1], 88.0, 1e-4, "horizontal wheel pans y");

    // Cancelled and zero-delta wheel events are ignored.
    let before = rt.state.camera.view_transform();
    rt.wheel_event(
        WheelEvent::new(0.0, 40.0)
            .at(480.0, 320.0)
            .phase(GesturePhase::Ended)
            .cancelled(true),
    );
    rt.wheel_event(WheelEvent::new(0.0, 0.0).at(480.0, 320.0));
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.state.camera.view_transform(),
        before,
        "cancelled and zero-delta wheel events change nothing"
    );

    // Ctrl/Cmd plain vertical wheel still zooms at the pointer.
    let cursor = [600.0, 240.0];
    let before = rt.state.camera.view_transform();
    let world_before = before.viewport_to_world(cursor);
    rt.wheel_event(
        WheelEvent::new(0.0, 40.0)
            .at(cursor[0], cursor[1])
            .mods(Mods::CMD),
    );
    rt.frame(1.0 / 60.0);
    let after = rt.state.camera.view_transform();
    assert_close(
        after.zoom(),
        before.zoom() * wheel_factor(40.0),
        1e-4,
        "Cmd+wheel zooms",
    );
    let world_after = after.viewport_to_world(cursor);
    assert_close(world_after[0], world_before[0], 1e-2, "zoom anchor x");
    assert_close(world_after[1], world_before[1], 1e-2, "zoom anchor y");

    let before = rt.state.camera.view_transform();
    let world_before = before.viewport_to_world(cursor);
    rt.wheel_event(
        WheelEvent::new(0.0, 40.0)
            .at(cursor[0], cursor[1])
            .mods(ctrl),
    );
    rt.frame(1.0 / 60.0);
    let after = rt.state.camera.view_transform();
    assert_close(
        after.zoom(),
        before.zoom() * wheel_factor(40.0),
        1e-4,
        "Ctrl+wheel zooms",
    );
    let world_after = after.viewport_to_world(cursor);
    assert_close(world_after[0], world_before[0], 1e-2, "ctrl zoom anchor x");
    assert_close(world_after[1], world_before[1], 1e-2, "ctrl zoom anchor y");
    assert_eq!(rt.elements().len(), 3);
}

#[test]
fn continuous_input_coalesces_view_persistence_and_gesture_end_flushes() {
    let temp = TempDir::new("coalesce-runtime");
    let paths = temp.paths();
    let store = ViewStore::new(paths.state.clone());
    let state = State::with_paths(paths.clone());
    let mut rt = Runtime::new(state, view, (960.0, 640.0), Env::new(true, 1.0));
    rt.frame(0.0);

    // Discrete host camera command persists immediately.
    assert!(rt.state.camera.focus_point([10.0, 20.0], Some(2.0)));
    let baseline = std::fs::read_to_string(&paths.state).unwrap();
    let baseline_state = store.load();
    rt.frame(1.0 / 60.0);
    assert_eq!(std::fs::read_to_string(&paths.state).unwrap(), baseline);

    // During a middle-button drag, frame commits update memory but do not write the view file.
    rt.pointer_move(480.0, 320.0);
    rt.button_down(480.0, 320.0, PointerButton::Middle);
    rt.pointer_move(520.0, 350.0);
    rt.frame(1.0 / 60.0);
    let center = rt.state.camera.center();
    assert_close(center[0], -10.0, 1e-3, "drag midpoint x");
    assert_close(center[1], 5.0, 1e-3, "drag midpoint y");
    assert!(rt.state.camera.has_pending_persist());
    assert_eq!(
        std::fs::read_to_string(&paths.state).unwrap(),
        baseline,
        "drag Move must not rewrite the state file while dragging"
    );
    assert_eq!(store.load(), baseline_state);

    // Middle-button drag Up flushes the final center.
    rt.button_up(520.0, 350.0, PointerButton::Middle);
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.camera.has_pending_persist());
    let after_drag = store.load();
    assert_close(after_drag.center_x, -10.0, 1e-3, "drag end persists x");
    assert_close(after_drag.center_y, 5.0, 1e-3, "drag end persists y");
    assert_eq!(after_drag.zoom, 2.0);

    // Several wheel zoom events queued in one frame run together under the native default wheel
    // policy and coalesce into one final persisted state after the frame; continuous-input scope
    // defers writes until the frame flush.
    let before_wheel_frame = std::fs::read_to_string(&paths.state).unwrap();
    let zoom_before_wheel = rt.state.camera.zoom();
    for _ in 0..3 {
        rt.wheel_event(WheelEvent::new(0.0, -10.0).at(480.0, 320.0));
    }
    rt.frame(1.0 / 60.0);
    let final_wheel_zoom = rt.state.camera.zoom();
    assert_close(
        final_wheel_zoom,
        zoom_before_wheel * wheel_factor(-10.0).powi(3),
        1e-4,
        "three wheel zooms in one frame",
    );
    assert_close(
        store.load().zoom,
        final_wheel_zoom,
        1e-4,
        "frame flush persists final wheel state",
    );
    assert_ne!(
        std::fs::read_to_string(&paths.state).unwrap(),
        before_wheel_frame
    );
    assert!(!rt.state.camera.has_pending_persist());
    let persisted: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&paths.state).unwrap()).unwrap();
    assert_eq!(
        persisted
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect::<Vec<_>>(),
        vec![
            "center".to_owned(),
            "schema_version".to_owned(),
            "zoom".to_owned()
        ],
        "state JSON shape is unchanged"
    );

    // A phased wheel gesture ending in Ended persists the final wheel-applied state.
    let before_end = std::fs::read_to_string(&paths.state).unwrap();
    let zoom_before_end = rt.state.camera.zoom();
    rt.wheel_event(
        WheelEvent::new(0.0, 10.0)
            .at(480.0, 320.0)
            .phase(GesturePhase::Began),
    );
    rt.wheel_event(
        WheelEvent::new(0.0, 10.0)
            .at(480.0, 320.0)
            .phase(GesturePhase::Moved),
    );
    rt.wheel_event(
        WheelEvent::new(0.0, 0.0)
            .at(480.0, 320.0)
            .phase(GesturePhase::Ended),
    );
    rt.frame(1.0 / 60.0);
    assert!(
        !rt.state.camera.has_pending_persist(),
        "wheel Ended flushes pending view state"
    );
    assert_close(
        rt.state.camera.zoom(),
        zoom_before_end * wheel_factor(10.0).powi(2),
        1e-4,
        "phased wheel zoom events apply",
    );
    assert_ne!(
        std::fs::read_to_string(&paths.state).unwrap(),
        before_end,
        "wheel Ended persists the coalesced state"
    );
    assert_close(
        store.load().zoom,
        rt.state.camera.zoom(),
        1e-4,
        "gesture end persists final zoom",
    );

    // Phased magnify events coalesce, and gesture end persists the final zoom.
    let zoom_before = rt.state.camera.zoom();
    rt.magnify_event(
        MagnifyEvent::new(0.25)
            .at(640.0, 200.0)
            .phase(GesturePhase::Began),
    );
    rt.magnify_event(
        MagnifyEvent::new(0.25)
            .at(640.0, 200.0)
            .phase(GesturePhase::Moved),
    );
    assert!(
        !paths.state.exists() || store.load().zoom == zoom_before,
        "magnify events before Ended do not rewrite persisted zoom"
    );
    rt.magnify_event(
        MagnifyEvent::new(0.0)
            .at(640.0, 200.0)
            .phase(GesturePhase::Ended),
    );
    rt.frame(1.0 / 60.0);
    let final_zoom = rt.state.camera.zoom();
    assert_close(final_zoom, zoom_before * 1.25 * 1.25, 1e-4, "magnify zoom");
    assert_close(
        store.load().zoom,
        final_zoom,
        1e-4,
        "magnify end persists zoom",
    );
    assert!(!rt.state.camera.has_pending_persist());

    // A direct discrete camera command outside input persists immediately, even before a frame.
    let before_direct = std::fs::read_to_string(&paths.state).unwrap();
    let zoom_before_direct = rt.state.camera.zoom();
    assert!(rt.state.camera.zoom_at_screen([300.0, 200.0], 2.0));
    assert!(!rt.state.camera.has_pending_persist());
    assert_ne!(
        std::fs::read_to_string(&paths.state).unwrap(),
        before_direct
    );
    assert_close(
        store.load().zoom,
        (zoom_before_direct * 2.0).min(MAX_ZOOM),
        1e-4,
        "discrete command persists full current state immediately",
    );
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.elements().len(), 3);
}

#[test]
fn equal_opposite_wheel_within_frame_and_gesture_cancel_and_coalesce_persistence() {
    let temp = TempDir::new("wheel-cancel-persist");
    let paths = temp.paths();
    let store = ViewStore::new(paths.state.clone());
    let state = State::with_paths(paths.clone());
    let mut rt = Runtime::new(state, view, (960.0, 640.0), Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(rt.state.camera.focus_point([45.0, -30.0], Some(1.5)));
    rt.frame(1.0 / 60.0);

    let baseline_file = std::fs::read_to_string(&paths.state).unwrap();
    let cursor = [700.0, 180.0];
    let start = rt.state.camera.view_transform();
    let start_zoom = start.zoom();
    let start_center = start.center();
    let start_world_anchor = start.viewport_to_world(cursor);

    // Up then down queued before the next frame: both dispatch in one frame, the camera
    // returns, and coalesced persistence writes only the final state on the frame flush.
    rt.wheel_event(WheelEvent::new(0.0, 40.0).at(cursor[0], cursor[1]));
    assert_eq!(
        std::fs::read_to_string(&paths.state).unwrap(),
        baseline_file,
        "queued wheel up must not write before the frame"
    );
    rt.wheel_event(WheelEvent::new(0.0, -40.0).at(cursor[0], cursor[1]));
    assert_eq!(
        std::fs::read_to_string(&paths.state).unwrap(),
        baseline_file,
        "queued wheel down must not write before the frame"
    );
    rt.frame(1.0 / 60.0);
    let mid = rt.state.camera.view_transform();
    assert_close(mid.zoom(), start_zoom, 1e-4, "same-frame pair returns zoom");
    assert_close(
        mid.center()[0],
        start_center[0],
        1e-3,
        "same-frame pair returns center x",
    );
    assert_close(
        mid.center()[1],
        start_center[1],
        1e-3,
        "same-frame pair returns center y",
    );
    let mid_world_anchor = mid.viewport_to_world(cursor);
    assert_close(
        mid_world_anchor[0],
        start_world_anchor[0],
        1e-3,
        "same-frame pair returns world anchor x",
    );
    assert_close(
        mid_world_anchor[1],
        start_world_anchor[1],
        1e-3,
        "same-frame pair returns world anchor y",
    );
    assert!(
        !rt.state.camera.has_pending_persist(),
        "frame flush clears pending wheel persistence"
    );
    let flushed = store.load();
    assert_close(
        flushed.zoom,
        rt.state.camera.zoom(),
        1e-5,
        "frame flush persisted zoom",
    );
    assert_close(
        flushed.center_x,
        rt.state.camera.center()[0],
        1e-4,
        "frame flush persisted center x",
    );
    assert_close(
        flushed.center_y,
        rt.state.camera.center()[1],
        1e-4,
        "frame flush persisted center y",
    );

    // Phased wheel gesture (Began up, Moved down, Ended) in one frame: opposite deltas return
    // zoom/center and gesture-end/coalesced flush still leaves no pending state.
    let before_gesture_file = std::fs::read_to_string(&paths.state).unwrap();
    rt.wheel_event(
        WheelEvent::new(0.0, 40.0)
            .at(cursor[0], cursor[1])
            .phase(GesturePhase::Began),
    );
    assert_eq!(
        std::fs::read_to_string(&paths.state).unwrap(),
        before_gesture_file,
        "queued wheel Began must not write before the frame"
    );
    rt.wheel_event(
        WheelEvent::new(0.0, -40.0)
            .at(cursor[0], cursor[1])
            .phase(GesturePhase::Moved),
    );
    assert_eq!(
        std::fs::read_to_string(&paths.state).unwrap(),
        before_gesture_file,
        "queued wheel Moved must not write before the frame"
    );
    rt.wheel_event(
        WheelEvent::new(0.0, 0.0)
            .at(cursor[0], cursor[1])
            .phase(GesturePhase::Ended),
    );
    assert_eq!(
        std::fs::read_to_string(&paths.state).unwrap(),
        before_gesture_file,
        "queued wheel Ended must not write before the frame"
    );
    rt.frame(1.0 / 60.0);
    let phased = rt.state.camera.view_transform();
    assert_close(phased.zoom(), start_zoom, 1e-4, "phased pair returns zoom");
    assert_close(
        phased.center()[0],
        start_center[0],
        1e-3,
        "phased pair returns center x",
    );
    assert_close(
        phased.center()[1],
        start_center[1],
        1e-3,
        "phased pair returns center y",
    );
    assert!(
        !rt.state.camera.has_pending_persist(),
        "wheel Ended/frame flush leaves no pending persistence"
    );
    let ended = store.load();
    assert_close(
        ended.zoom,
        rt.state.camera.zoom(),
        1e-5,
        "wheel Ended persisted zoom",
    );
    assert_close(
        ended.center_x,
        rt.state.camera.center()[0],
        1e-4,
        "wheel Ended persisted center x",
    );
    assert_close(
        ended.center_y,
        rt.state.camera.center()[1],
        1e-4,
        "wheel Ended persisted center y",
    );
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.camera.has_pending_persist());
    assert_eq!(rt.elements().len(), 3);
}

#[test]
fn middle_drag_pans_camera_cancels_and_redraws() {
    let temp = TempDir::new("drag");
    let paths = temp.paths();
    let store = ViewStore::new(paths.state.clone());
    let state = State::with_paths(paths);
    let mut rt = Runtime::new(state, view, (960.0, 640.0), Env::new(true, 1.0));
    rt.frame(0.0);

    // Zoom to 2 via host camera command before dragging: travel divides by zoom.
    assert!(rt.state.camera.focus_point([0.0, 0.0], Some(2.0)));
    rt.frame(1.0 / 60.0);

    let commits = rt.stats.commits;
    rt.pointer_move(480.0, 320.0);
    rt.button_down(480.0, 320.0, PointerButton::Middle);
    rt.pointer_move(520.0, 350.0);
    rt.button_up(520.0, 350.0, PointerButton::Middle);
    rt.frame(1.0 / 60.0);
    let transform = rt.state.camera.view_transform();
    let center = transform.center();
    assert_close(center[0], -20.0, 1e-3, "middle drag pan x = -40 / zoom");
    assert_close(center[1], -15.0, 1e-3, "middle drag pan y = -30 / zoom");
    assert_eq!(transform.zoom(), 2.0);
    assert!(
        rt.stats.commits > commits,
        "middle drag pan commits/redraws"
    );
    assert_close(
        store.load().center_x,
        -20.0,
        1e-3,
        "middle drag pan x persisted",
    );
    assert_close(
        store.load().center_y,
        -15.0,
        1e-3,
        "middle drag pan y persisted",
    );

    // A cancelled middle-button drag restores the center captured on Down.
    let start = rt.state.camera.center();
    rt.pointer_move(480.0, 320.0);
    rt.button_down(480.0, 320.0, PointerButton::Middle);
    rt.pointer_move(580.0, 420.0);
    rt.frame(1.0 / 60.0);
    assert_ne!(rt.state.camera.center(), start);
    rt.cancel_pointer();
    rt.frame(1.0 / 60.0);
    let restored = rt.state.camera.center();
    assert_close(restored[0], start[0], 1e-3, "cancelled drag restores x");
    assert_close(restored[1], start[1], 1e-3, "cancelled drag restores y");
    assert_close(
        store.load().center_x,
        start[0],
        1e-3,
        "restored x persisted",
    );
    assert_close(
        store.load().center_y,
        start[1],
        1e-3,
        "restored y persisted",
    );
    assert_eq!(rt.elements().len(), 3);
}

#[test]
fn host_camera_commands_persist_and_reload_without_content() {
    let temp = TempDir::new("commands");
    let paths = temp.paths();
    let store = ViewStore::new(paths.state.clone());
    let state = State::with_paths(paths.clone());
    assert_eq!(state.camera.center(), [0.0, 0.0]);
    assert_eq!(state.camera.zoom(), 1.0);

    let cursor = [700.0, 200.0];
    let anchor_before = state.camera.viewport_to_world(cursor);
    assert!(state.camera.zoom_at_screen(cursor, 2.0));
    assert!(paths.state.exists());
    let after_zoom = state.camera.view_transform();
    assert_eq!(after_zoom.zoom(), 2.0);
    let anchor_after = after_zoom.viewport_to_world(cursor);
    assert_close(
        anchor_after[0],
        anchor_before[0],
        1e-3,
        "host zoom anchor x",
    );
    assert_close(
        anchor_after[1],
        anchor_before[1],
        1e-3,
        "host zoom anchor y",
    );

    assert!(state.camera.focus_point([250.0, -125.0], Some(1.5)));
    let saved = store.load();
    assert_eq!(saved.center_x, 250.0);
    assert_eq!(saved.center_y, -125.0);
    assert_eq!(saved.zoom, 1.5);

    // A new State (as init would build on next launch) restores the saved view.
    let reloaded = State::with_paths(paths.clone());
    assert_eq!(reloaded.camera.center(), [250.0, -125.0]);
    assert_eq!(reloaded.camera.zoom(), 1.5);

    // fit_bounds and reset are host commands too, and each persists.
    assert!(
        state
            .camera
            .fit_bounds(Rect::new(-50.0, -25.0, 100.0, 50.0), 10.0)
    );
    assert_eq!(state.camera.center(), [0.0, 0.0]);
    assert_eq!(state.camera.zoom(), MAX_ZOOM);
    assert_eq!(store.load().center_x, 0.0);
    assert_eq!(store.load().zoom, MAX_ZOOM);

    assert!(state.camera.reset());
    let reloaded = State::with_paths(paths);
    assert_eq!(reloaded.camera.center(), [0.0, 0.0]);
    assert_eq!(reloaded.camera.zoom(), 1.0);
    assert_eq!(reloaded.camera.viewport_size(), [960.0, 640.0]);
    assert_eq!(reloaded.viewport.size(), [960.0, 640.0]);
}
#[test]
fn app_spec_is_wired_with_setup_and_poll() {
    let spec = hippocompass_host::spec();
    assert_eq!(spec.title, "Hippocompass");
    assert_eq!(spec.size, (960.0, 640.0));
    assert!(
        spec.setup.is_some(),
        "setup attaches the waker to mounted content"
    );
    assert!(
        spec.poll.is_some(),
        "poll drives content, camera redraw, and file watchers"
    );
    assert!(spec.scenes.is_empty());
}

#[test]
fn zero_size_viewport_does_not_panic_and_recovers_on_resize() {
    let temp = TempDir::new("zero");
    let state = State::with_paths(temp.paths());
    let mut rt = Runtime::new(state, view, (0.0, 0.0), Env::new(true, 1.0));
    rt.frame(0.0);
    assert_eq!(rt.state.viewport.size(), [0.0, 0.0]);
    assert_eq!(rt.state.camera.viewport_size(), [0.0, 0.0]);
    assert_eq!(rt.elements().len(), 3);
    assert_eq!(
        grid_geometry(&rt.state.camera.view_transform()).line_count(),
        0
    );

    rt.set_viewport((640.0, 480.0), 1.0);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.viewport.size(), [640.0, 480.0]);
    assert_eq!(rt.state.camera.viewport_size(), [640.0, 480.0]);
    assert!(grid_geometry(&rt.state.camera.view_transform()).line_count() > 0);

    rt.wheel_event(WheelEvent::new(0.0, -20.0).at(320.0, 240.0));
    rt.frame(1.0 / 60.0);
    assert_close(
        rt.state.camera.zoom(),
        wheel_factor(-20.0),
        1e-4,
        "plain wheel zoom after zero viewport",
    );
    assert_eq!(
        rt.state.camera.center(),
        [0.0, 0.0],
        "center-anchored wheel zoom keeps center"
    );
}
