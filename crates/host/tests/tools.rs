mod common;

use std::fs;
use std::path::Path;

use common::{TempDir, assert_close, assert_rect_close};
use hippocompass_host::camera::ViewStore;
use hippocompass_host::paths::{Paths, repo_root};
use hippocompass_host::scene::{NodeId, NodeKind, NodeStateSnapshot, generated_node_key};
use hippocompass_host::tools::{
    CaptureKind, DEFAULT_ACTIVE_TOOL, HOLD_MENU_TOOL, HOLD_MENU_TOOL_NAME, InputCapture,
    MENU_CONTAINER_LABEL, MENU_HEIGHT_PT, MENU_ITEM_LABELS, MENU_ITEM1_ACTION, MENU_ITEM1_KEY,
    MENU_ITEM2_ACTION, MENU_ITEM2_KEY, MENU_KEY, MENU_PADDING_PT, MENU_WIDTH_PT, MIDDLE_PAN_TOOL,
    MIDDLE_PAN_TOOL_NAME, NAVIGATION_TOOL, NAVIGATION_TOOL_NAME, ToolError, ToolId,
};
use hippocompass_host::view::{BACKGROUND_KEY, CONTENT_KEY, GRID_KEY, VIEWPORT_KEY};
use hippocompass_host::{State, poll, view};
use rune::{
    Env, GesturePhase, MagnifyEvent, Phase, PointerButton, PointerKind, PointerMetrics, Runtime,
    TouchPhase, WheelEvent,
};

fn copy_dir(src: &Path, dst: &Path) {
    fs::create_dir_all(dst).expect("create copy dir");
    for entry in fs::read_dir(src).expect("read source dir") {
        let entry = entry.expect("dir entry");
        let target = dst.join(entry.file_name());
        if entry.file_type().expect("file type").is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), &target).expect("copy file");
        }
    }
}

fn config_text(label: &str, accent: &str, spin_seconds: f32) -> String {
    format!(
        "{{\"proof\":{{\"label\":\"{label}\",\"accent\":\"{accent}\",\"spinSeconds\":{spin_seconds}}}}}\n"
    )
}

fn proof_state(temp: &TempDir, label: &str) -> State {
    let tool = temp.path().join("proof");
    copy_dir(&repo_root().join("scripts/proof"), &tool);
    let mut paths = temp.paths();
    paths.tool = Some(tool);
    if let Some(parent) = paths.config.parent() {
        fs::create_dir_all(parent).expect("create config dir");
    }
    fs::write(&paths.config, config_text(label, "#4ade80", 4.0)).expect("write config");
    State::with_paths(paths)
}

fn runtime(state: State) -> Runtime<State> {
    let mut rt = Runtime::new(state, view, (960.0, 640.0), Env::new(true, 1.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    rt
}

fn element(rt: &Runtime<State>, key: &str) -> rune::ElementInfo {
    rt.elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some(key))
        .unwrap_or_else(|| panic!("missing element {key}; keys: {:?}", keys(rt)))
}

fn keys(rt: &Runtime<State>) -> Vec<String> {
    rt.elements()
        .into_iter()
        .filter_map(|element| element.key)
        .collect()
}

fn element_text(rt: &Runtime<State>, key: &str) -> String {
    element(rt, key).text.unwrap_or_default()
}

fn menu_keys_present(rt: &Runtime<State>) -> bool {
    let keys = keys(rt);
    [MENU_KEY, MENU_ITEM1_KEY, MENU_ITEM2_KEY]
        .iter()
        .all(|key| keys.iter().any(|candidate| candidate == key))
}

fn advance(rt: &mut Runtime<State>, clock: &mut f64, dt: f64) {
    let mut remaining = dt;
    while remaining > 1e-9 {
        let step = remaining.min(0.05);
        rt.frame(step);
        *clock += step;
        remaining -= step;
    }
}

fn hold_pointer(rt: &mut Runtime<State>, clock: &mut f64, x: f32, y: f32, hold_secs: f64) {
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    advance(rt, clock, hold_secs);
}

fn click_pointer(rt: &mut Runtime<State>, clock: &mut f64, x: f32, y: f32) {
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    advance(rt, clock, 1.0 / 60.0);
}

fn write_hook_unit(root: &Path, name: &str, id: &str, source: &str) {
    let unit = root.join(name);
    fs::create_dir_all(&unit).expect("create hook dir");
    let manifest =
        format!("{{\"schema_version\":1,\"id\":\"{id}\",\"priority\":0,\"points\":[\"wheel\"]}}\n");
    fs::write(unit.join("hook.json"), manifest).expect("write hook manifest");
    fs::write(unit.join("init.js"), source).expect("write hook source");
}

#[test]
fn built_in_tools_session_defaults_and_api_validation() {
    let temp = TempDir::new("tools-api");
    let paths = temp.paths();
    fs::write(&paths.config, "{}").unwrap();
    let mut state = State::with_paths(paths);

    let tools = state.tools.list();
    assert_eq!(tools.len(), 3, "only built-in native tools exist");
    assert_eq!(
        tools
            .iter()
            .map(|tool| tool.name.as_str())
            .collect::<Vec<_>>(),
        vec![
            NAVIGATION_TOOL_NAME,
            MIDDLE_PAN_TOOL_NAME,
            HOLD_MENU_TOOL_NAME
        ]
    );
    assert!(
        tools.iter().all(|tool| tool.active),
        "all native tools default active"
    );
    assert_eq!(tools[0].id, NAVIGATION_TOOL);
    assert_eq!(tools[1].id, MIDDLE_PAN_TOOL);
    assert_eq!(tools[2].id, HOLD_MENU_TOOL);
    assert_eq!(
        state.tools.tool(NAVIGATION_TOOL).unwrap().name,
        "navigation"
    );
    assert_eq!(
        state.tools.tool_by_name("hold-menu").unwrap().id,
        HOLD_MENU_TOOL
    );
    assert!(state.tools.tool(ToolId(999)).is_none());
    assert!(state.tools.tool_by_name("missing").is_none());

    let session = state.session();
    assert_eq!(session.active_tool, DEFAULT_ACTIVE_TOOL);
    assert_eq!(session.active_tool, Some(NAVIGATION_TOOL));
    assert_eq!(session.selected_node, None);
    assert_eq!(session.focused_node, None);
    assert_eq!(session.capture, None);

    // Active-tool selection and name lookup.
    state.set_active_tool(Some(MIDDLE_PAN_TOOL)).unwrap();
    assert_eq!(state.tools.active_tool(), Some(MIDDLE_PAN_TOOL));
    let selected = state.select_tool("hold-menu").unwrap();
    assert_eq!(selected.id, HOLD_MENU_TOOL);
    assert_eq!(state.session().active_tool, Some(HOLD_MENU_TOOL));
    assert_eq!(
        state.select_tool("missing"),
        Err(ToolError::UnknownToolName("missing".to_owned()))
    );
    assert_eq!(state.session().active_tool, Some(HOLD_MENU_TOOL));
    assert_eq!(
        state.set_active_tool(Some(ToolId(999))),
        Err(ToolError::UnknownTool(ToolId(999)))
    );
    assert_eq!(state.session().active_tool, Some(HOLD_MENU_TOOL));
    state.set_active_tool(None).unwrap();
    assert_eq!(state.session().active_tool, None);

    // Activation/deactivation.
    assert!(state.deactivate_tool(MIDDLE_PAN_TOOL).unwrap());
    assert!(!state.tools.tool(MIDDLE_PAN_TOOL).unwrap().active);
    assert!(!state.deactivate_tool(MIDDLE_PAN_TOOL).unwrap());
    assert!(state.activate_tool(MIDDLE_PAN_TOOL).unwrap());
    assert!(state.tools.tool(MIDDLE_PAN_TOOL).unwrap().active);
    assert_eq!(
        state.deactivate_tool(ToolId(999)),
        Err(ToolError::UnknownTool(ToolId(999)))
    );

    // Selection/focus store node ids validated against RootScene; None clears.
    let root = state.root_scene.root_id();
    let background = state.root_scene.background_id();
    let grid = state.root_scene.grid_id();
    state.select_node(Some(background)).unwrap();
    state.focus_node(Some(grid)).unwrap();
    let session = state.session();
    assert_eq!(session.selected_node, Some(background));
    assert_eq!(session.focused_node, Some(grid));
    assert_eq!(
        state.select_node(Some(NodeId(999))),
        Err(ToolError::MissingNode(NodeId(999)))
    );
    assert_eq!(
        state.focus_node(Some(NodeId(999))),
        Err(ToolError::MissingNode(NodeId(999)))
    );
    assert_eq!(state.session().selected_node, Some(background));
    assert_eq!(state.session().focused_node, Some(grid));
    assert!(
        state
            .tools
            .select_node(&state.root_scene, Some(root))
            .is_ok()
    );
    assert_eq!(state.session().selected_node, Some(root));
    state.select_node(None).unwrap();
    state.focus_node(None).unwrap();
    assert_eq!(state.session().selected_node, None);
    assert_eq!(state.session().focused_node, None);

    // Capture set/release lifecycle API.
    state
        .tools
        .set_capture(Some(InputCapture::tool_drag(MIDDLE_PAN_TOOL)));
    assert_eq!(
        state.session().capture,
        Some(InputCapture {
            tool: MIDDLE_PAN_TOOL,
            kind: CaptureKind::ToolDrag,
            start_center: None,
        })
    );
    assert_eq!(
        state.release_capture(),
        Some(InputCapture {
            tool: MIDDLE_PAN_TOOL,
            kind: CaptureKind::ToolDrag,
            start_center: None,
        })
    );
    assert_eq!(state.session().capture, None);
    assert_eq!(state.release_capture(), None);
}

#[test]
fn middle_pan_capture_lifecycle_and_tool_dispatch() {
    let temp = TempDir::new("tools-pan");
    let paths = temp.paths();
    fs::write(&paths.config, "{}").unwrap();
    let store = ViewStore::new(paths.state.clone());
    let mut state = State::with_paths(paths.clone());
    assert!(state.camera.focus_point([10.0, 20.0], Some(2.0)));
    let baseline = fs::read_to_string(&paths.state).unwrap();

    // Middle Down captures the start center in the editor session; no camera change yet.
    assert!(!state.handle_drag(
        PointerButton::Middle,
        false,
        PointerKind::Mouse,
        Phase::Down,
        0.0,
        0.0,
        false,
    ));
    let session = state.session();
    let capture = session.capture.expect("pan capture set on Down");
    assert_eq!(capture.tool, MIDDLE_PAN_TOOL);
    assert_eq!(capture.kind, CaptureKind::Pan);
    assert_eq!(capture.start_center, Some([10.0, 20.0]));
    assert_eq!(state.camera.center(), [10.0, 20.0]);
    assert_eq!(fs::read_to_string(&paths.state).unwrap(), baseline);

    // Move pans with deferred persistence (file untouched while captured).
    assert!(state.handle_drag(
        PointerButton::Middle,
        false,
        PointerKind::Mouse,
        Phase::Move,
        40.0,
        30.0,
        false,
    ));
    assert_eq!(state.session().capture, Some(capture));
    assert_close(state.camera.center()[0], -10.0, 1e-3, "middle pan x");
    assert_close(state.camera.center()[1], 5.0, 1e-3, "middle pan y");
    assert!(state.camera.has_pending_persist());
    assert_eq!(fs::read_to_string(&paths.state).unwrap(), baseline);

    // Up routes to the captured tool, releases the capture, flushes persistence (the pose
    // was already applied on Move, so Up itself reports no further pose change).
    assert!(!state.handle_drag(
        PointerButton::Middle,
        false,
        PointerKind::Mouse,
        Phase::Up,
        40.0,
        30.0,
        false,
    ));
    assert_eq!(state.session().capture, None);
    assert!(!state.camera.has_pending_persist());
    assert_close(store.load().center_x, -10.0, 1e-3, "pan end persists x");
    assert_close(store.load().center_y, 5.0, 1e-3, "pan end persists y");
    assert_eq!(store.load().zoom, 2.0);

    // Middle click without movement is a no-op and leaves no capture or file change.
    let before_click = fs::read_to_string(&paths.state).unwrap();
    assert!(!state.handle_drag(
        PointerButton::Middle,
        false,
        PointerKind::Mouse,
        Phase::Down,
        0.0,
        0.0,
        false,
    ));
    assert!(state.session().capture.is_some());
    assert!(!state.handle_drag(
        PointerButton::Middle,
        false,
        PointerKind::Mouse,
        Phase::Up,
        0.0,
        0.0,
        false,
    ));
    assert_eq!(state.session().capture, None);
    assert!(!state.camera.has_pending_persist());
    assert_eq!(
        fs::read_to_string(&paths.state).unwrap(),
        before_click,
        "middle click must not rewrite persisted state"
    );

    // Cancelled Up restores the start center and persists it.
    let start = state.camera.center();
    let before_cancel = fs::read_to_string(&paths.state).unwrap();
    assert!(!state.handle_drag(
        PointerButton::Middle,
        false,
        PointerKind::Mouse,
        Phase::Down,
        0.0,
        0.0,
        false,
    ));
    assert!(state.handle_drag(
        PointerButton::Middle,
        false,
        PointerKind::Mouse,
        Phase::Move,
        100.0,
        100.0,
        false,
    ));
    assert_ne!(state.camera.center(), start);
    assert!(state.handle_drag(
        PointerButton::Middle,
        false,
        PointerKind::Mouse,
        Phase::Up,
        100.0,
        100.0,
        true,
    ));
    assert_eq!(state.session().capture, None);
    assert_eq!(state.camera.center(), start);
    assert!(!state.camera.has_pending_persist());
    assert_eq!(fs::read_to_string(&paths.state).unwrap(), before_cancel);

    // Explicit capture release stops Move/Up routing; nothing pans after release.
    assert!(!state.handle_drag(
        PointerButton::Middle,
        false,
        PointerKind::Mouse,
        Phase::Down,
        0.0,
        0.0,
        false,
    ));
    assert!(state.release_capture().is_some());
    let frozen = state.camera.center();
    assert!(!state.handle_drag(
        PointerButton::Middle,
        false,
        PointerKind::Mouse,
        Phase::Move,
        80.0,
        80.0,
        false,
    ));
    assert!(!state.handle_drag(
        PointerButton::Middle,
        false,
        PointerKind::Mouse,
        Phase::Up,
        80.0,
        80.0,
        false,
    ));
    assert_eq!(state.camera.center(), frozen);
    assert_eq!(state.session().capture, None);

    // Non-middle buttons, touch and pen never start a capture or pan.
    let cases = [
        (PointerButton::Primary, false, PointerKind::Mouse),
        (PointerButton::Secondary, false, PointerKind::Mouse),
        (PointerButton::Back, false, PointerKind::Mouse),
        (PointerButton::Forward, false, PointerKind::Mouse),
        (PointerButton::Middle, true, PointerKind::Mouse),
        (PointerButton::Middle, false, PointerKind::Touch),
        (PointerButton::Primary, false, PointerKind::Pen),
    ];
    for (button, touch, kind) in cases {
        let before = state.camera.view_transform();
        assert!(!state.handle_drag(button, touch, kind, Phase::Down, 0.0, 0.0, false));
        assert_eq!(
            state.session().capture,
            None,
            "{button:?}/{touch}/{kind:?} must not start a capture"
        );
        assert!(!state.handle_drag(button, touch, kind, Phase::Move, 50.0, 50.0, false));
        assert!(!state.handle_drag(button, touch, kind, Phase::Up, 50.0, 50.0, false));
        assert_eq!(
            state.camera.view_transform(),
            before,
            "{button:?}/{touch}/{kind:?} must not pan"
        );
    }

    // Deactivating the middle-pan tool before Down disables panning.
    state.deactivate_tool(MIDDLE_PAN_TOOL).unwrap();
    let before = state.camera.view_transform();
    assert!(!state.handle_drag(
        PointerButton::Middle,
        false,
        PointerKind::Mouse,
        Phase::Down,
        0.0,
        0.0,
        false,
    ));
    assert_eq!(state.session().capture, None);
    assert!(!state.handle_drag(
        PointerButton::Middle,
        false,
        PointerKind::Mouse,
        Phase::Move,
        40.0,
        30.0,
        false,
    ));
    assert_eq!(state.camera.view_transform(), before);

    // Deactivating mid-drag does not break the captured pan; Move/Up still route to it.
    state.activate_tool(MIDDLE_PAN_TOOL).unwrap();
    assert!(!state.handle_drag(
        PointerButton::Middle,
        false,
        PointerKind::Mouse,
        Phase::Down,
        0.0,
        0.0,
        false,
    ));
    state.deactivate_tool(MIDDLE_PAN_TOOL).unwrap();
    let start = state.camera.center();
    assert!(state.handle_drag(
        PointerButton::Middle,
        false,
        PointerKind::Mouse,
        Phase::Move,
        20.0,
        10.0,
        false,
    ));
    assert_ne!(state.camera.center(), start);
    assert!(!state.handle_drag(
        PointerButton::Middle,
        false,
        PointerKind::Mouse,
        Phase::Up,
        20.0,
        10.0,
        false,
    ));
    assert_eq!(state.session().capture, None);
    assert!(!state.camera.has_pending_persist());
}

#[test]
fn wheel_and_magnify_route_through_navigation_tool_and_inactive_has_no_fallback() {
    let temp = TempDir::new("tools-nav");
    let paths = temp.paths();
    fs::write(&paths.config, "{}").unwrap();
    let store = ViewStore::new(paths.state.clone());
    let mut state = State::with_paths(paths.clone());

    // Active navigation: plain vertical wheel zooms at the cursor and Ended persists.
    let cursor = [640.0, 220.0];
    let before = state.camera.view_transform();
    let world_before = before.viewport_to_world(cursor);
    assert!(
        state.handle_wheel(
            &WheelEvent::new(0.0, 40.0)
                .at(cursor[0], cursor[1])
                .phase(GesturePhase::Ended)
        )
    );
    let after = state.camera.view_transform();
    assert_close(
        after.zoom(),
        before.zoom() * (0.2_f64.exp() as f32),
        1e-4,
        "navigation wheel zoom",
    );
    let world_after = after.viewport_to_world(cursor);
    assert_close(world_after[0], world_before[0], 1e-2, "wheel anchor x");
    assert_close(world_after[1], world_before[1], 1e-2, "wheel anchor y");
    assert_close(store.load().zoom, after.zoom(), 1e-4, "wheel persisted");
    assert!(!state.camera.has_pending_persist());

    // Active navigation: magnify zooms at the pointer and Ended persists.
    let cursor = [300.0, 420.0];
    let before = state.camera.view_transform();
    let world_before = before.viewport_to_world(cursor);
    assert!(
        state.handle_magnify(
            &MagnifyEvent::new(0.25)
                .at(cursor[0], cursor[1])
                .phase(GesturePhase::Began)
        )
    );
    assert!(
        !state.handle_magnify(
            &MagnifyEvent::new(0.0)
                .at(cursor[0], cursor[1])
                .phase(GesturePhase::Ended)
        )
    );
    let after = state.camera.view_transform();
    assert_close(after.zoom(), before.zoom() * 1.25, 1e-4, "magnify zoom");
    let world_after = after.viewport_to_world(cursor);
    assert_close(world_after[0], world_before[0], 1e-2, "magnify anchor x");
    assert_close(world_after[1], world_before[1], 1e-2, "magnify anchor y");
    assert_close(store.load().zoom, after.zoom(), 1e-4, "magnify persisted");

    // Inactive navigation: no wheel native fallback, no magnify, no persistence change.
    state.deactivate_tool(NAVIGATION_TOOL).unwrap();
    let before = state.camera.view_transform();
    let file_before = fs::read_to_string(&paths.state).unwrap();
    assert!(
        !state.handle_wheel(
            &WheelEvent::new(0.0, 40.0)
                .at(cursor[0], cursor[1])
                .phase(GesturePhase::Ended)
        )
    );
    assert!(
        !state.handle_magnify(
            &MagnifyEvent::new(0.25)
                .at(cursor[0], cursor[1])
                .phase(GesturePhase::Ended)
        )
    );
    assert_eq!(state.camera.view_transform(), before);
    assert_eq!(fs::read_to_string(&paths.state).unwrap(), file_before);

    // Runtime redraw path: inactive navigation leaves wheel/magnify events harmless.
    state.activate_tool(NAVIGATION_TOOL).unwrap();
    let mut rt = runtime(state);
    rt.state.deactivate_tool(NAVIGATION_TOOL).unwrap();
    let before = rt.state.camera.view_transform();
    rt.wheel_event(WheelEvent::new(0.0, 40.0).at(640.0, 220.0));
    rt.magnify_event(
        MagnifyEvent::new(0.25)
            .at(300.0, 420.0)
            .phase(GesturePhase::Ended),
    );
    rt.frame(0.1);
    assert_eq!(rt.state.camera.view_transform(), before);
}

#[test]
fn inactive_navigation_runs_wheel_hooks_only_without_native_fallback() {
    let temp = TempDir::new("tools-inactive-hooks");
    let hooks = temp.path().join("hooks");
    fs::create_dir_all(&hooks).unwrap();
    write_hook_unit(
        &hooks,
        "pass",
        "pass-through",
        "module.exports = { handleInput(event) { return false; } };\n",
    );
    let mut paths = temp.paths();
    paths.hooks = Some(hooks.clone());
    fs::write(&paths.config, "{}").unwrap();
    let mut state = State::with_paths(paths);
    state.deactivate_tool(NAVIGATION_TOOL).unwrap();
    let event = WheelEvent::new(0.0, 40.0)
        .at(640.0, 220.0)
        .phase(GesturePhase::Ended);

    // Navigation inactive + pass-through hook: hook runs, no native fallback.
    assert!(!state.handle_wheel(&event));
    assert_close(state.camera.zoom(), 1.0, 1e-4, "inactive nav no fallback");
    assert!(!state.camera.has_pending_persist());

    // Navigation active + pass-through hook: native default runs once.
    state.activate_tool(NAVIGATION_TOOL).unwrap();
    assert!(state.handle_wheel(&event));
    assert_close(
        state.camera.zoom(),
        0.2_f64.exp() as f32,
        1e-4,
        "active nav native default after pass-through hook",
    );

    // Navigation inactive + handling hook: the explicit hook still consumes and mutates.
    let temp2 = TempDir::new("tools-inactive-handling-hook");
    let hooks2 = temp2.path().join("hooks");
    fs::create_dir_all(&hooks2).unwrap();
    write_hook_unit(
        &hooks2,
        "handles",
        "handles",
        "const camera = require(\"@app/camera\");\nmodule.exports = { handleInput(event) { camera.zoomAt(event.event.x, event.event.y, 2.0); return true; } };\n",
    );
    let mut paths2 = temp2.paths();
    paths2.hooks = Some(hooks2);
    fs::write(&paths2.config, "{}").unwrap();
    let mut state2 = State::with_paths(paths2);
    state2.deactivate_tool(NAVIGATION_TOOL).unwrap();
    assert!(state2.handle_wheel(&event));
    assert_close(state2.camera.zoom(), 2.0, 1e-4, "handling hook runs");
    assert!(!state2.camera.has_pending_persist());
}

#[test]
fn hold_menu_opens_on_long_mouse_hold_stays_after_release_and_is_host_ui() {
    let temp = TempDir::new("tools-hold");
    let paths = temp.paths();
    fs::write(&paths.config, "{}").unwrap();
    let state = State::with_paths(paths);
    let mut rt = runtime(state);
    let mut clock = 0.0;
    assert_eq!(rt.elements().len(), 3);
    assert!(!menu_keys_present(&rt));

    rt.pointer_move(480.0, 320.0);
    rt.pointer_down(480.0, 320.0);
    advance(&mut rt, &mut clock, 0.32);
    assert!(
        !rt.state.tools.menu_open(),
        "menu must not open before the 350 ms hold threshold"
    );

    advance(&mut rt, &mut clock, 0.04);
    assert!(
        rt.state.tools.menu_open(),
        "350 ms mouse hold opens the menu"
    );
    assert!(menu_keys_present(&rt));

    let menu_state = rt.state.tools.menu().expect("menu state");
    assert_eq!(menu_state.anchor_world, [0.0, 0.0]);
    assert_rect_close(
        [
            menu_state.rect.x,
            menu_state.rect.y,
            menu_state.rect.width,
            menu_state.rect.height,
        ],
        [12.0, 12.0, MENU_WIDTH_PT, MENU_HEIGHT_PT],
        1e-3,
    );
    let menu = element(&rt, MENU_KEY);
    assert_eq!(menu.role, "menu");
    assert_eq!(menu.label.as_deref(), Some(MENU_CONTAINER_LABEL));
    assert_rect_close(
        menu.rect,
        [492.0, 332.0, MENU_WIDTH_PT, MENU_HEIGHT_PT],
        0.5,
    );
    let item1 = element(&rt, MENU_ITEM1_KEY);
    let item2 = element(&rt, MENU_ITEM2_KEY);
    for (item, label) in [(&item1, MENU_ITEM_LABELS[0]), (&item2, MENU_ITEM_LABELS[1])] {
        assert_eq!(item.role, "menuitem");
        assert_eq!(item.label.as_deref(), Some(label));
        assert!(
            rt.elements()
                .iter()
                .any(|element| element.text.as_deref() == Some(label)),
            "missing item text {label}"
        );
        assert!(
            item.rect[0] >= menu.rect[0] - 0.5
                && item.rect[1] >= menu.rect[1] - 0.5
                && item.rect[0] + item.rect[2] <= menu.rect[0] + menu.rect[2] + 0.5
                && item.rect[1] + item.rect[3] <= menu.rect[1] + menu.rect[3] + 0.5,
            "item {label} rect {:?} must fit inside menu rect {:?}",
            item.rect,
            menu.rect
        );
    }
    assert_rect_close(
        item1.rect,
        [
            492.0 + MENU_PADDING_PT,
            332.0 + MENU_PADDING_PT,
            MENU_WIDTH_PT - 2.0 * MENU_PADDING_PT,
            (MENU_HEIGHT_PT - 2.0 * MENU_PADDING_PT - 6.0) / 2.0,
        ],
        0.5,
    );

    // Menu UI is rendered after every scene-node child (UI/menus first).
    let elements = rt.elements();
    let key_index = |key: &str| {
        elements
            .iter()
            .position(|element| element.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("missing {key}"))
    };
    let menu_index = key_index(MENU_KEY);
    assert!(key_index(VIEWPORT_KEY) < key_index(BACKGROUND_KEY));
    assert!(key_index(BACKGROUND_KEY) < key_index(GRID_KEY));
    assert!(
        key_index(GRID_KEY) < menu_index,
        "menu after scene children"
    );
    assert!(menu_index < key_index(MENU_ITEM1_KEY));
    assert!(key_index(MENU_ITEM1_KEY) < key_index(MENU_ITEM2_KEY));

    // The menu is not a RootScene node: tree unchanged.
    assert_eq!(rt.state.root_scene.len(), 4);
    assert_eq!(
        rt.state.root_scene.order(),
        vec![
            rt.state.root_scene.root_id(),
            rt.state.root_scene.camera_id(),
            rt.state.root_scene.background_id(),
            rt.state.root_scene.grid_id(),
        ]
    );

    // Release keeps the menu open.
    rt.pointer_up(480.0, 320.0);
    advance(&mut rt, &mut clock, 0.1);
    assert!(rt.state.tools.menu_open());
    assert!(menu_keys_present(&rt));
    assert_rect_close(
        element(&rt, MENU_KEY).rect,
        [492.0, 332.0, 190.0, 84.0],
        0.5,
    );

    // The rendered menu stays world-anchored across later pan and zoom: its world rect is
    // unchanged while the Rune element rect follows the canonical screen layout.
    let world_rect = rt.state.tools.menu().unwrap().rect;
    assert!(rt.state.camera.pan_by_screen_delta(40.0, 30.0));
    advance(&mut rt, &mut clock, 0.02);
    assert!(rt.state.tools.menu_open());
    let pan_layout = rt.state.tools.menu_screen_layout(&rt.state.camera).unwrap();
    assert_rect_close(
        element(&rt, MENU_KEY).rect,
        [
            pan_layout.rect.x,
            pan_layout.rect.y,
            pan_layout.rect.width,
            pan_layout.rect.height,
        ],
        0.5,
    );
    assert_rect_close(
        element(&rt, MENU_KEY).rect,
        [532.0, 362.0, 190.0, 84.0],
        0.5,
    );
    assert_eq!(rt.state.tools.menu().unwrap().rect, world_rect);

    assert!(rt.state.camera.zoom_at_screen([480.0, 320.0], 2.0));
    advance(&mut rt, &mut clock, 0.02);
    assert!(rt.state.tools.menu_open());
    assert!(menu_keys_present(&rt));
    let zoom_layout = rt.state.tools.menu_screen_layout(&rt.state.camera).unwrap();
    assert_rect_close(
        element(&rt, MENU_KEY).rect,
        [
            zoom_layout.rect.x,
            zoom_layout.rect.y,
            zoom_layout.rect.width,
            zoom_layout.rect.height,
        ],
        0.5,
    );
    assert_close(zoom_layout.rect.width, 380.0, 1e-2, "zoomed menu width");
    assert_close(zoom_layout.rect.height, 168.0, 1e-2, "zoomed menu height");
    assert_eq!(rt.state.tools.menu().unwrap().rect, world_rect);
}

#[test]
fn hold_menu_short_click_movement_and_non_mouse_do_not_open() {
    let temp = TempDir::new("tools-hold-cancel");
    let paths = temp.paths();
    fs::write(&paths.config, "{}").unwrap();
    let state = State::with_paths(paths);
    let mut rt = runtime(state);
    let mut clock = 0.0;

    // Short click does not open the menu.
    click_pointer(&mut rt, &mut clock, 480.0, 320.0);
    assert!(!rt.state.tools.menu_open());
    assert!(!menu_keys_present(&rt));

    // Movement beyond the 6 pt click slop cancels the hold.
    rt.pointer_move(480.0, 320.0);
    rt.pointer_down(480.0, 320.0);
    rt.pointer_move(487.0, 320.0);
    advance(&mut rt, &mut clock, 0.5);
    assert!(
        !rt.state.tools.menu_open(),
        "movement past 6pt cancels the hold"
    );
    rt.pointer_up(487.0, 320.0);
    advance(&mut rt, &mut clock, 0.1);
    assert!(!rt.state.tools.menu_open());

    // Touch and pen holds do not open the menu.
    rt.touch(1, TouchPhase::Started, 480.0, 320.0, clock);
    advance(&mut rt, &mut clock, 0.7);
    assert!(
        !rt.state.tools.menu_open(),
        "touch hold must not open the menu"
    );
    rt.touch(1, TouchPhase::Ended, 480.0, 320.0, clock);
    advance(&mut rt, &mut clock, 0.1);
    assert!(!rt.state.tools.menu_open());

    let pen_metrics = Some(PointerMetrics::new().with_pressure(0.4));
    rt.pointer_move_with(480.0, 320.0, PointerKind::Pen, 7, pen_metrics);
    rt.pointer_down_with(480.0, 320.0, PointerKind::Pen, 7, pen_metrics);
    advance(&mut rt, &mut clock, 0.7);
    assert!(
        !rt.state.tools.menu_open(),
        "pen hold must not open the menu"
    );
    rt.pointer_up_with(480.0, 320.0, PointerKind::Pen, 7, pen_metrics);
    advance(&mut rt, &mut clock, 0.1);
    assert!(!rt.state.tools.menu_open());

    // Inactive hold-menu tool opens no menu on a valid mouse hold.
    rt.state.deactivate_tool(HOLD_MENU_TOOL).unwrap();
    advance(&mut rt, &mut clock, 0.05);
    hold_pointer(&mut rt, &mut clock, 480.0, 320.0, 0.5);
    assert!(
        !rt.state.tools.menu_open(),
        "inactive hold-menu tool opens no menu"
    );
    rt.pointer_up(480.0, 320.0);
    advance(&mut rt, &mut clock, 0.1);
    assert!(!rt.state.tools.menu_open());

    // Direct handler also rejects non-mouse kinds and an inactive tool.
    let mut direct = State::with_paths(temp.paths());
    direct.deactivate_tool(HOLD_MENU_TOOL).unwrap();
    assert!(!direct.handle_long_press([480.0, 320.0], PointerKind::Mouse));
    direct.activate_tool(HOLD_MENU_TOOL).unwrap();
    assert!(!direct.handle_long_press([480.0, 320.0], PointerKind::Touch));
    assert!(!direct.handle_long_press([480.0, 320.0], PointerKind::Pen));
    assert!(!direct.tools.menu_open());
    assert!(direct.handle_long_press([480.0, 320.0], PointerKind::Mouse));
    assert!(direct.tools.menu_open());
}

#[test]
fn hold_menu_over_proof_press_suppresses_press_and_quick_click_increments() {
    let temp = TempDir::new("tools-hold-proof");
    let state = proof_state(&temp, "Tool test");
    let mut rt = runtime(state);
    let mut clock = 0.0;
    let press = element(&rt, "proof.press").rect;
    let press_center = [press[0] + press[2] * 0.5, press[1] + press[3] * 0.5];
    let label = "Tool test \u{00b7} presses 0";
    assert_eq!(element_text(&rt, "proof.label"), label);

    // Quick click on the proof button still reaches its local onPress.
    click_pointer(&mut rt, &mut clock, press_center[0], press_center[1]);
    assert!(!rt.state.tools.menu_open());
    assert_eq!(
        element_text(&rt, "proof.label"),
        "Tool test \u{00b7} presses 1"
    );

    // Long hold over the proof button opens the host menu and suppresses that press on release.
    hold_pointer(&mut rt, &mut clock, press_center[0], press_center[1], 0.45);
    assert!(
        rt.state.tools.menu_open(),
        "long hold over proof press opens menu"
    );
    rt.pointer_up(press_center[0], press_center[1]);
    advance(&mut rt, &mut clock, 0.1);
    assert!(rt.state.tools.menu_open(), "release keeps the menu open");
    assert_eq!(
        element_text(&rt, "proof.label"),
        "Tool test \u{00b7} presses 1",
        "held press must not activate the proof button on release"
    );
    rt.state.tools.close_menu();
    advance(&mut rt, &mut clock, 0.02);

    // Long hold over the proof card opens the menu too.
    let card = element(&rt, "proof.card").rect;
    let card_point = [card[0] + 20.0, card[1] + 20.0];
    hold_pointer(&mut rt, &mut clock, card_point[0], card_point[1], 0.45);
    assert!(
        rt.state.tools.menu_open(),
        "long hold over proof card opens menu"
    );
    rt.pointer_up(card_point[0], card_point[1]);
    advance(&mut rt, &mut clock, 0.1);
    rt.state.tools.close_menu();
    advance(&mut rt, &mut clock, 0.02);

    // Long hold over the workspace background opens the menu too.
    hold_pointer(&mut rt, &mut clock, 100.0, 100.0, 0.45);
    assert!(
        rt.state.tools.menu_open(),
        "long hold over background opens menu"
    );
    rt.pointer_up(100.0, 100.0);
    advance(&mut rt, &mut clock, 0.1);
    assert!(rt.state.tools.menu_open());
}

#[test]
fn hold_menu_padding_outside_and_item_clicks() {
    let temp = TempDir::new("tools-hold-clicks");
    let state = proof_state(&temp, "Tool test");
    let mut rt = runtime(state);
    let mut clock = 0.0;
    let press = element(&rt, "proof.press").rect;
    let press_center = [press[0] + press[2] * 0.5, press[1] + press[3] * 0.5];

    // Padding click on the menu container keeps the menu open and logs no item action.
    hold_pointer(&mut rt, &mut clock, 100.0, 100.0, 0.45);
    rt.pointer_up(100.0, 100.0);
    advance(&mut rt, &mut clock, 0.05);
    let menu = element(&rt, MENU_KEY);
    let padding_point = [menu.rect[0] + 3.0, menu.rect[1] + 3.0];
    click_pointer(&mut rt, &mut clock, padding_point[0], padding_point[1]);
    assert!(rt.state.tools.menu_open(), "padding click keeps menu open");
    assert!(
        !rt.state
            .logs()
            .iter()
            .any(|line| line.starts_with("tool:menu:item")),
        "padding click must not log a menu item action"
    );

    // Primary press outside the menu closes it without consuming the press: the proof button
    // beneath receives the click.
    click_pointer(&mut rt, &mut clock, press_center[0], press_center[1]);
    assert!(!rt.state.tools.menu_open(), "outside press closes the menu");
    assert_eq!(
        element_text(&rt, "proof.label"),
        "Tool test \u{00b7} presses 1",
        "outside press is not consumed and still reaches the proof button"
    );
    assert!(!menu_keys_present(&rt));

    // Re-open the menu over the proof button and click an overlapping item: the item click
    // consumes the press, logs the generic host action, closes the menu, and does not press
    // the proof button beneath it.
    hold_pointer(&mut rt, &mut clock, press_center[0], press_center[1], 0.45);
    rt.pointer_up(press_center[0], press_center[1]);
    advance(&mut rt, &mut clock, 0.05);
    assert!(rt.state.tools.menu_open());
    let item1 = element(&rt, MENU_ITEM1_KEY).rect;
    let overlap = [item1[0].max(press[0]) + 10.0, item1[1].max(press[1]) + 4.0];
    assert!(
        overlap[0] > press[0]
            && overlap[0] < press[0] + press[2]
            && overlap[1] > press[1]
            && overlap[1] < press[1] + press[3]
            && overlap[0] > item1[0]
            && overlap[0] < item1[0] + item1[2]
            && overlap[1] > item1[1]
            && overlap[1] < item1[1] + item1[3],
        "test overlap point {overlap:?} must lie in both item1 {item1:?} and press {press:?}"
    );
    let presses_before = element_text(&rt, "proof.label");
    click_pointer(&mut rt, &mut clock, overlap[0], overlap[1]);
    assert!(!rt.state.tools.menu_open(), "item click closes the menu");
    assert!(!menu_keys_present(&rt));
    assert_eq!(
        rt.state
            .logs()
            .iter()
            .filter(|line| line.as_str() == MENU_ITEM1_ACTION)
            .count(),
        1,
        "item1 click logs the generic host action"
    );
    assert_eq!(
        element_text(&rt, "proof.label"),
        presses_before,
        "item click must not fall through to the proof button"
    );

    // The second item logs its own action via the host handler and closes the menu.
    rt.state.tools.open_menu(&rt.state.camera, [0.0, 0.0]);
    advance(&mut rt, &mut clock, 0.05);
    assert!(rt.state.tools.menu_open());
    let item2 = element(&rt, MENU_ITEM2_KEY).rect;
    let item2_point = [item2[0] + item2[2] * 0.5, item2[1] + item2[3] * 0.5];
    click_pointer(&mut rt, &mut clock, item2_point[0], item2_point[1]);
    assert!(!rt.state.tools.menu_open());
    assert_eq!(
        rt.state
            .logs()
            .iter()
            .filter(|line| line.as_str() == MENU_ITEM2_ACTION)
            .count(),
        1,
        "item2 click logs the generic host action"
    );
    assert!(
        rt.state
            .logs()
            .iter()
            .filter(|line| line.as_str() == MENU_ITEM1_ACTION)
            .count()
            == 1
    );
}

#[test]
fn hold_menu_slow_press_stays_inside_menu_and_activates_items() {
    let temp = TempDir::new("tools-menu-slow-press");
    let state = proof_state(&temp, "Tool test");
    let mut rt = runtime(state);
    let mut clock = 0.0;
    let press = element(&rt, "proof.press").rect;
    let press_center = [press[0] + press[2] * 0.5, press[1] + press[3] * 0.5];

    // Open the host menu with a long hold over the proof button, then release.
    hold_pointer(&mut rt, &mut clock, press_center[0], press_center[1], 0.45);
    rt.pointer_up(press_center[0], press_center[1]);
    advance(&mut rt, &mut clock, 0.05);
    assert!(rt.state.tools.menu_open());
    let menu_before = rt.state.tools.menu().unwrap();
    let menu_rect_before = element(&rt, MENU_KEY).rect;

    // A slow press (>=350 ms) on a menu item must not climb to the viewport hold-menu
    // trigger: the menu stays put while held and the item activates on release.
    let item1 = element(&rt, MENU_ITEM1_KEY).rect;
    let item1_center = [item1[0] + item1[2] * 0.5, item1[1] + item1[3] * 0.5];
    rt.pointer_move(item1_center[0], item1_center[1]);
    rt.pointer_down(item1_center[0], item1_center[1]);
    advance(&mut rt, &mut clock, 0.5);
    assert_eq!(
        rt.state.tools.menu(),
        Some(menu_before),
        "slow menu item press must not reposition the menu"
    );
    assert_rect_close(element(&rt, MENU_KEY).rect, menu_rect_before, 0.5);
    assert!(
        !rt.state.logs().iter().any(|line| line == MENU_ITEM1_ACTION),
        "item action runs on release, not while held"
    );
    rt.pointer_up(item1_center[0], item1_center[1]);
    advance(&mut rt, &mut clock, 0.05);
    assert!(
        !rt.state.tools.menu_open(),
        "releasing a slow item press activates the item and closes the menu"
    );
    assert_eq!(
        rt.state
            .logs()
            .iter()
            .filter(|line| line.as_str() == MENU_ITEM1_ACTION)
            .count(),
        1,
        "slow item press logs the item action on release"
    );
    assert_eq!(
        element_text(&rt, "proof.label"),
        "Tool test · presses 0",
        "the opening hold and menu item click must not press the proof button"
    );

    // A normal quick item click still works on a freshly opened menu.
    rt.state.tools.open_menu(&rt.state.camera, [0.0, 0.0]);
    advance(&mut rt, &mut clock, 0.05);
    assert!(rt.state.tools.menu_open());
    let quick_item = element(&rt, MENU_ITEM1_KEY).rect;
    let quick_center = [
        quick_item[0] + quick_item[2] * 0.5,
        quick_item[1] + quick_item[3] * 0.5,
    ];
    click_pointer(&mut rt, &mut clock, quick_center[0], quick_center[1]);
    assert!(!rt.state.tools.menu_open());
    assert_eq!(
        rt.state
            .logs()
            .iter()
            .filter(|line| line.as_str() == MENU_ITEM1_ACTION)
            .count(),
        2,
        "quick item click still activates after the slow-press regression"
    );

    // A slow press on the menu container padding keeps the menu open and unchanged, consumes
    // the press (no proof press beneath), and logs no item action.
    rt.state.tools.open_menu(&rt.state.camera, [0.0, 0.0]);
    advance(&mut rt, &mut clock, 0.05);
    assert!(rt.state.tools.menu_open());
    let menu_before = rt.state.tools.menu().unwrap();
    let menu_rect_before = element(&rt, MENU_KEY).rect;
    let padding_point = [menu_rect_before[0] + 3.0, menu_rect_before[1] + 3.0];
    rt.pointer_move(padding_point[0], padding_point[1]);
    rt.pointer_down(padding_point[0], padding_point[1]);
    advance(&mut rt, &mut clock, 0.5);
    assert_eq!(
        rt.state.tools.menu(),
        Some(menu_before),
        "slow padding press must not reposition the menu"
    );
    assert_rect_close(element(&rt, MENU_KEY).rect, menu_rect_before, 0.5);
    rt.pointer_up(padding_point[0], padding_point[1]);
    advance(&mut rt, &mut clock, 0.05);
    assert!(
        rt.state.tools.menu_open(),
        "slow padding press keeps the menu open"
    );
    assert_eq!(
        rt.state.tools.menu(),
        Some(menu_before),
        "slow padding press leaves the menu rect unchanged"
    );
    assert_rect_close(element(&rt, MENU_KEY).rect, menu_rect_before, 0.5);
    assert_eq!(
        rt.state
            .logs()
            .iter()
            .filter(|line| line.as_str() == MENU_ITEM1_ACTION)
            .count(),
        2,
        "padding press logs no item action"
    );
    assert_eq!(
        element_text(&rt, "proof.label"),
        "Tool test · presses 0",
        "slow padding press must not fall through to the proof button"
    );
}

#[test]
fn inactive_hold_menu_does_not_suppress_proof_press_and_reactivation_restores() {
    let temp = TempDir::new("tools-hold-inactive-press");
    let state = proof_state(&temp, "Tool test");
    let mut rt = runtime(state);
    let mut clock = 0.0;
    let press = element(&rt, "proof.press").rect;
    let press_center = [press[0] + press[2] * 0.5, press[1] + press[3] * 0.5];

    // Deactivate hold-menu and rebuild the view: the viewport must not arm long-press, so a
    // long primary hold/release over proof.press behaves as an ordinary content press.
    rt.state.deactivate_tool(HOLD_MENU_TOOL).unwrap();
    assert!(!rt.state.tools.tool(HOLD_MENU_TOOL).unwrap().active);
    advance(&mut rt, &mut clock, 0.05);
    rt.pointer_move(press_center[0], press_center[1]);
    rt.pointer_down(press_center[0], press_center[1]);
    advance(&mut rt, &mut clock, 0.5);
    assert!(
        !rt.state.tools.menu_open(),
        "inactive hold-menu opens no menu on a long hold"
    );
    rt.pointer_up(press_center[0], press_center[1]);
    advance(&mut rt, &mut clock, 0.05);
    assert_eq!(
        element_text(&rt, "proof.label"),
        "Tool test · presses 1",
        "inactive hold-menu must not suppress the proof press"
    );
    assert!(!rt.state.tools.menu_open());
    assert!(!menu_keys_present(&rt));

    // Reactivate hold-menu and rebuild: long mouse hold opens the menu and suppresses the
    // held proof press again.
    rt.state.activate_tool(HOLD_MENU_TOOL).unwrap();
    assert!(rt.state.tools.tool(HOLD_MENU_TOOL).unwrap().active);
    advance(&mut rt, &mut clock, 0.05);
    hold_pointer(&mut rt, &mut clock, press_center[0], press_center[1], 0.45);
    assert!(
        rt.state.tools.menu_open(),
        "reactivated hold-menu opens the menu on a long mouse hold"
    );
    rt.pointer_up(press_center[0], press_center[1]);
    advance(&mut rt, &mut clock, 0.05);
    assert!(rt.state.tools.menu_open());
    assert_eq!(
        element_text(&rt, "proof.label"),
        "Tool test · presses 1",
        "reactivated hold-menu suppresses the held press again"
    );
}

#[test]
fn hold_menu_placement_is_constant_screen_size_clamped_and_world_anchored() {
    let temp = TempDir::new("tools-menu-geo");
    let paths = temp.paths();
    fs::write(&paths.config, "{}").unwrap();

    // Open at default zoom 1: screen-constant 190x84 at the pointer + 12 pt.
    let mut state = State::with_paths(paths.clone());
    assert!(state.handle_long_press([480.0, 320.0], PointerKind::Mouse));
    let menu = state.tools.menu().unwrap();
    assert_eq!(menu.anchor_world, [0.0, 0.0]);
    assert_rect_close(
        [menu.rect.x, menu.rect.y, menu.rect.width, menu.rect.height],
        [12.0, 12.0, 190.0, 84.0],
        1e-3,
    );
    let layout = state.tools.menu_screen_layout(&state.camera).unwrap();
    assert_rect_close(
        [
            layout.rect.x,
            layout.rect.y,
            layout.rect.width,
            layout.rect.height,
        ],
        [492.0, 332.0, 190.0, 84.0],
        1e-3,
    );

    // Screen size stays ~190x84 pt at open across zoom levels; world rect divides by zoom.
    for zoom in [2.0_f32, 0.5, 3.25] {
        state.tools.close_menu();
        assert!(state.camera.focus_point([0.0, 0.0], Some(zoom)));
        assert!(state.handle_long_press([480.0, 320.0], PointerKind::Mouse));
        let menu = state.tools.menu().unwrap();
        assert_rect_close(
            [menu.rect.x, menu.rect.y, menu.rect.width, menu.rect.height],
            [
                12.0 / zoom,
                12.0 / zoom,
                MENU_WIDTH_PT / zoom,
                MENU_HEIGHT_PT / zoom,
            ],
            1e-2,
        );
        let layout = state.tools.menu_screen_layout(&state.camera).unwrap();
        assert_rect_close(
            [
                layout.rect.x,
                layout.rect.y,
                layout.rect.width,
                layout.rect.height,
            ],
            [492.0, 332.0, MENU_WIDTH_PT, MENU_HEIGHT_PT],
            1e-2,
        );
    }

    // Near the visible edge, the menu clamps inside with an 8 pt margin (screen points).
    state.tools.close_menu();
    assert!(state.camera.focus_point([0.0, 0.0], Some(1.0)));
    assert!(state.handle_long_press([950.0, 630.0], PointerKind::Mouse));
    let menu = state.tools.menu().unwrap();
    assert_eq!(menu.anchor_world, [470.0, 310.0]);
    assert_rect_close(
        [menu.rect.x, menu.rect.y, menu.rect.width, menu.rect.height],
        [282.0, 228.0, 190.0, 84.0],
        1e-2,
    );
    let layout = state.tools.menu_screen_layout(&state.camera).unwrap();
    assert_rect_close(
        [
            layout.rect.x,
            layout.rect.y,
            layout.rect.width,
            layout.rect.height,
        ],
        [762.0, 548.0, 190.0, 84.0],
        1e-2,
    );

    // World-anchored across later pan and zoom: world rect is fixed; screen rect maps it
    // through the current transform and scales with zoom.
    state.tools.close_menu();
    state.camera.focus_point([0.0, 0.0], Some(1.0));
    assert!(state.handle_long_press([480.0, 320.0], PointerKind::Mouse));
    let world_rect = state.tools.menu().unwrap().rect;
    let screen_before = state.tools.menu_screen_rect(&state.camera).unwrap();
    assert_rect_close(
        [
            screen_before.x,
            screen_before.y,
            screen_before.width,
            screen_before.height,
        ],
        [492.0, 332.0, 190.0, 84.0],
        1e-3,
    );

    assert!(state.camera.pan_by_screen_delta(40.0, 30.0));
    let pan_transform = state.camera.view_transform();
    let screen_after_pan = state.tools.menu_screen_rect(&state.camera).unwrap();
    let expected_tl = pan_transform.world_to_viewport([world_rect.x, world_rect.y]);
    assert_close(screen_after_pan.x, expected_tl[0], 1e-2, "menu pan x");
    assert_close(screen_after_pan.y, expected_tl[1], 1e-2, "menu pan y");
    assert_close(
        screen_after_pan.width,
        world_rect.width,
        1e-2,
        "menu pan width",
    );
    assert_close(
        screen_after_pan.height,
        world_rect.height,
        1e-2,
        "menu pan height",
    );
    assert_eq!(state.tools.menu().unwrap().rect, world_rect);

    assert!(state.camera.zoom_at_screen([480.0, 320.0], 2.0));
    let zoom_transform = state.camera.view_transform();
    let screen_after_zoom = state.tools.menu_screen_rect(&state.camera).unwrap();
    let expected_tl = zoom_transform.world_to_viewport([world_rect.x, world_rect.y]);
    assert_close(screen_after_zoom.x, expected_tl[0], 1e-2, "menu zoom x");
    assert_close(screen_after_zoom.y, expected_tl[1], 1e-2, "menu zoom y");
    assert_close(
        screen_after_zoom.width,
        world_rect.width * zoom_transform.zoom(),
        1e-2,
        "menu zoom width",
    );
    assert_close(
        screen_after_zoom.height,
        world_rect.height * zoom_transform.zoom(),
        1e-2,
        "menu zoom height",
    );
    assert_eq!(state.tools.menu().unwrap().rect, world_rect);

    // When the menu is larger than the visible world it centers instead of inverting the clamp.
    let small_paths = temp.path().join("small").join("paths");
    let mut small_paths_obj = Paths::for_root(&small_paths);
    small_paths_obj.config = small_paths.join("config.json");
    small_paths_obj.state = small_paths.join("state.json");
    fs::create_dir_all(&small_paths).unwrap();
    fs::write(&small_paths_obj.config, "{}").unwrap();
    let mut small = State::with_paths_and_viewport(small_paths_obj, 120.0, 70.0);
    assert!(small.handle_long_press([60.0, 35.0], PointerKind::Mouse));
    let menu = small.tools.menu().unwrap();
    assert_rect_close(
        [menu.rect.x, menu.rect.y, menu.rect.width, menu.rect.height],
        [-95.0, -42.0, 190.0, 84.0],
        1e-2,
    );
    let layout = small.tools.menu_screen_layout(&small.camera).unwrap();
    let center = layout.rect.center();
    assert_close(center[0], 60.0, 1e-2, "centered menu x");
    assert_close(center[1], 35.0, 1e-2, "centered menu y");
}

#[test]
fn proof_mount_has_host_and_proof_keys_without_script_menu_workaround() {
    let temp = TempDir::new("tools-proof-keys");
    let state = proof_state(&temp, "Tool test");
    let mut rt = runtime(state);
    let all = keys(&rt);
    for expected in [
        VIEWPORT_KEY,
        BACKGROUND_KEY,
        GRID_KEY,
        CONTENT_KEY,
        "js:content:render",
        "proof.world",
        "proof.card",
        "proof.spinner",
        "proof.press",
        "proof.label",
        "proof.copy.world",
        "proof.copy.card",
        "proof.copy.spinner",
        "proof.copy.press",
        "proof.copy.label",
    ] {
        assert!(
            all.iter().any(|key| key == expected),
            "missing {expected}: {all:?}"
        );
    }

    // One content-owned Element node under the Content node renders the proof visual; the
    // view order is editor.content, js:content:render, wrapper, export root, proof.world.
    let content_id = rt.state.root_scene.content_id().expect("content node");
    let element_nodes: Vec<_> = rt
        .state
        .root_scene
        .nodes()
        .into_iter()
        .filter(|node| node.kind == NodeKind::Element)
        .collect();
    assert_eq!(
        element_nodes.len(),
        1,
        "expected one content-owned Element node: {element_nodes:?}"
    );
    let element_node = &element_nodes[0];
    assert_eq!(element_node.parent, Some(content_id));
    assert_eq!(element_node.key, generated_node_key(element_node.id));
    let NodeStateSnapshot::Element {
        owner_content,
        export,
        props,
    } = &element_node.state
    else {
        panic!("expected element state, got {:?}", element_node.state);
    };
    assert_eq!(*owner_content, content_id);
    assert_eq!(export, "renderProof");
    assert_eq!(
        props.get("label").and_then(|value| value.as_str()),
        Some("Tool test")
    );
    assert_eq!(
        props.get("accent").and_then(|value| value.as_str()),
        Some("#4ade80")
    );
    assert_eq!(
        props.get("spinSeconds").and_then(|value| value.as_f64()),
        Some(4.0)
    );
    assert_eq!(
        props.get("presses").and_then(|value| value.as_u64()),
        Some(0)
    );
    assert_eq!(
        props.get("copyPresses").and_then(|value| value.as_u64()),
        Some(0)
    );
    let wrapper_key = generated_node_key(element_node.id);
    let export_key = format!("js:content:element-{}", element_node.id.0);
    let index_of = |key: &str| {
        all.iter()
            .position(|candidate| candidate == key)
            .unwrap_or_else(|| panic!("missing {key}: {all:?}"))
    };
    assert_eq!(
        all.iter()
            .filter(|key| key.starts_with("editor.node."))
            .count(),
        1,
        "exactly one Element wrapper key: {all:?}"
    );
    assert!(index_of(CONTENT_KEY) < index_of("js:content:render"));
    assert!(index_of("js:content:render") < index_of(&wrapper_key));
    assert!(index_of(&wrapper_key) < index_of(&export_key));
    assert!(index_of(&export_key) < index_of("proof.world"));
    let proof_order = [
        "proof.world",
        "proof.card",
        "proof.spinner",
        "proof.press",
        "proof.label",
        "proof.copy.world",
        "proof.copy.card",
        "proof.copy.spinner",
        "proof.copy.press",
        "proof.copy.label",
    ];
    for pair in proof_order.windows(2) {
        assert!(
            index_of(pair[0]) < index_of(pair[1]),
            "{} must precede {}: {all:?}",
            pair[0],
            pair[1]
        );
    }

    assert!(
        !all.iter()
            .any(|key| key == "proof.surface" || key == "proof.menu"),
        "proof script must not render the retired surface/menu workaround: {all:?}"
    );
    assert!(!menu_keys_present(&rt), "host menu is absent until opened");
    assert_eq!(
        element(&rt, "proof.press").label.as_deref(),
        Some("Press proof")
    );
    assert_eq!(element(&rt, "proof.press").role, "button");
    assert_eq!(
        element(&rt, "proof.copy.press").label.as_deref(),
        Some("Press proof")
    );
    assert_eq!(element(&rt, "proof.copy.press").role, "button");
    assert_eq!(
        element(&rt, "proof.label").text.as_deref(),
        Some("Tool test \u{00b7} presses 0")
    );
    assert_eq!(
        element(&rt, "proof.copy.label").text.as_deref(),
        Some("Tool test \u{00b7} presses 0")
    );
    let press_text_count = rt
        .elements()
        .into_iter()
        .filter(|candidate| candidate.text.as_deref() == Some("Press"))
        .count();
    assert_eq!(
        press_text_count, 2,
        "original and copy press buttons both render Press text"
    );
    assert!(rt.state.content().is_some());

    // Long hold over the proof press opens host editor menu elements, still no proof menu.
    let mut clock = 0.0;
    let press = element(&rt, "proof.press").rect;
    let press_center = [press[0] + press[2] * 0.5, press[1] + press[3] * 0.5];
    hold_pointer(&mut rt, &mut clock, press_center[0], press_center[1], 0.45);
    rt.pointer_up(press_center[0], press_center[1]);
    advance(&mut rt, &mut clock, 0.05);
    assert!(menu_keys_present(&rt));
    let all = keys(&rt);
    assert!(
        !all.iter()
            .any(|key| key == "proof.surface" || key == "proof.menu")
    );
    assert_eq!(
        element(&rt, "proof.label").text.as_deref(),
        Some("Tool test \u{00b7} presses 0")
    );
}

#[test]
fn empty_workspace_remains_native_only_and_menu_is_not_default_ui() {
    let temp = TempDir::new("tools-empty");
    let paths = temp.paths();
    fs::write(&paths.config, "{}").unwrap();
    let state = State::with_paths(paths);
    let rt = runtime(state);
    let keys = keys(&rt);
    assert_eq!(keys, vec![VIEWPORT_KEY, BACKGROUND_KEY, GRID_KEY]);
    assert!(rt.state.content().is_none());
    assert!(rt.state.tools.list().len() == 3);
    for element in rt.elements() {
        assert!(element.text.is_none(), "no default text in empty workspace");
        assert!(
            element.label.is_none(),
            "no default label in empty workspace"
        );
        assert!(!element.focusable, "no default focusable UI");
    }
    assert!(!menu_keys_present(&rt));
}
