mod common;

use std::fs;

use common::{TempDir, assert_rect_close};
use hippocompass_host::bindings::{
    BindingButton, ClickAction, ClickBindings, DragAction, InputBindings, parse_input_bindings,
};
use hippocompass_host::paths::Paths;
use hippocompass_host::scene::{
    ElementRuntimeState, NodeId, NodeKind, NodeSpec, NodeState, NodeStateSnapshot, RenderNode,
};
use hippocompass_host::selection::{
    bounds_contain_point, hit_test_element, selectable_element_bounds, selection_outline_bounds,
};
use hippocompass_host::view::{
    BACKGROUND_KEY, GRID_KEY, MENU_ITEM1_KEY, MENU_KEY, SELECTION_KEY, VIEWPORT_KEY,
};
use hippocompass_host::viewport::{Rect, ViewTransform};
use hippocompass_host::{State, poll, view};
use rune::{Env, Key, KeyEvent, Mods, PointerButton, PointerKind, Runtime};
use rune_psychoscript::Data;
use serde_json::{Value, json};

const SELECTION_SOURCE: &str = include_str!("fixtures/selection.js");

fn write_config(path: &std::path::Path, text: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("create config dir");
    }
    fs::write(path, text).expect("write config");
}

fn paths_with_tool(temp: &TempDir, tool: std::path::PathBuf) -> Paths {
    let mut paths = temp.paths();
    paths.tool = Some(tool);
    paths
}

fn runtime(state: State) -> Runtime<State> {
    let mut rt = Runtime::new(state, view, (960.0, 640.0), Env::new(true, 1.0));
    rt.poll = Some(poll);
    rt
}

fn setup(tag: &str, config_text: &str) -> (TempDir, Runtime<State>) {
    let temp = TempDir::new(tag);
    let tool = temp.path().join("tool");
    common::write_fixture_tool(&tool, SELECTION_SOURCE);
    let paths = paths_with_tool(&temp, tool);
    write_config(&paths.config, config_text);
    let state = State::with_paths(paths);
    let mut rt = runtime(state);
    rt.frame(0.0);
    (temp, rt)
}

fn query_data(state: &State, export: &str, args: Vec<Data>) -> Data {
    state
        .content()
        .expect("mounted content")
        .query(export, args)
        .unwrap_or_else(|error| panic!("query {export} failed: {error}"))
}

fn query_json(state: &State, export: &str, args: Vec<Data>) -> Value {
    query_data(state, export, args).to_json()
}

fn content_id(rt: &Runtime<State>) -> NodeId {
    rt.state.root_scene.content_id().expect("content node")
}

fn rect_json(bounds: Rect) -> Value {
    json!({
        "x": bounds.x,
        "y": bounds.y,
        "width": bounds.width,
        "height": bounds.height,
    })
}

fn attach(
    rt: &Runtime<State>,
    parent: NodeId,
    export: &str,
    props: Value,
    bounds: Option<Rect>,
) -> NodeId {
    let bounds_value = bounds.map(rect_json).unwrap_or(Value::Null);
    let result = query_json(
        &rt.state,
        "attachElement",
        vec![
            Data::Integer(parent.0 as i64),
            Data::from(export),
            Data::from_json(&props),
            Data::from_json(&bounds_value),
        ],
    );
    NodeId(
        result
            .as_u64()
            .unwrap_or_else(|| panic!("attachElement({export}) failed: {result}")),
    )
}

fn remove(rt: &Runtime<State>, id: NodeId) -> bool {
    query_json(&rt.state, "remove", vec![Data::Integer(id.0 as i64)])
        .as_bool()
        .expect("remove boolean")
}

fn pause(rt: &Runtime<State>, id: NodeId, mode: &str) -> bool {
    query_json(
        &rt.state,
        "pause",
        vec![Data::Integer(id.0 as i64), Data::from(mode)],
    )
    .as_bool()
    .expect("pause boolean")
}

fn resume(rt: &Runtime<State>, id: NodeId) -> bool {
    query_json(&rt.state, "resume", vec![Data::Integer(id.0 as i64)])
        .as_bool()
        .expect("resume boolean")
}

fn world_screen(rt: &Runtime<State>, world: [f32; 2]) -> (f32, f32) {
    let point = rt.state.camera.view_transform().world_to_viewport(world);
    (point[0], point[1])
}

fn click_screen_primary(rt: &mut Runtime<State>, x: f32, y: f32) {
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
}

fn click_world_primary(rt: &mut Runtime<State>, world: [f32; 2]) {
    let (x, y) = world_screen(rt, world);
    click_screen_primary(rt, x, y);
}

fn click_world_button(rt: &mut Runtime<State>, button: PointerButton, world: [f32; 2]) {
    let (x, y) = world_screen(rt, world);
    rt.pointer_move(x, y);
    rt.button_down(x, y, button);
    rt.button_up(x, y, button);
    rt.frame(1.0 / 60.0);
}

fn selected(rt: &Runtime<State>) -> Option<NodeId> {
    rt.state.session().selected_node
}

fn key_index(rt: &Runtime<State>, key: &str) -> usize {
    rt.elements()
        .iter()
        .position(|element| element.key.as_deref() == Some(key))
        .unwrap_or_else(|| panic!("missing key {key}"))
}

fn has_key(rt: &Runtime<State>, key: &str) -> bool {
    rt.elements()
        .iter()
        .any(|element| element.key.as_deref() == Some(key))
}

fn expected_outline_rect(transform: &ViewTransform, bounds: Rect) -> [f32; 4] {
    let origin = transform.world_to_viewport([bounds.x, bounds.y]);
    let zoom = transform.zoom();
    [
        origin[0],
        origin[1],
        bounds.width * zoom,
        bounds.height * zoom,
    ]
}

fn binding_logs(rt: &Runtime<State>) -> Vec<String> {
    rt.state
        .logs()
        .into_iter()
        .filter(|line| line.contains("invalid input.bindings"))
        .collect()
}

#[test]
fn selection_hit_test_priority_bounds_and_non_element_noops() {
    let (_temp, mut rt) = setup("selection-hit", "{}\n");
    let content = content_id(&rt);
    let background = rt.state.root_scene.background_id();
    let camera = rt.state.root_scene.camera_id();
    let grid = rt.state.root_scene.grid_id();
    let root = rt.state.root_scene.root_id();

    let back = attach(
        &rt,
        content,
        "renderBox",
        json!({"tag": "back"}),
        Some(Rect::new(0.0, 0.0, 100.0, 100.0)),
    );
    let front = attach(
        &rt,
        content,
        "renderBox",
        json!({"tag": "front"}),
        Some(Rect::new(20.0, 20.0, 60.0, 60.0)),
    );
    let parent = attach(
        &rt,
        content,
        "renderBox",
        json!({"tag": "parent"}),
        Some(Rect::new(300.0, 0.0, 200.0, 200.0)),
    );
    let child = attach(
        &rt,
        parent,
        "renderBox",
        json!({"tag": "child"}),
        Some(Rect::new(350.0, 20.0, 50.0, 50.0)),
    );
    let missing = attach(&rt, content, "renderBox", json!({"tag": "missing"}), None);
    let zero = attach(
        &rt,
        content,
        "renderBox",
        json!({"tag": "zero"}),
        Some(Rect::new(-300.0, -300.0, 0.0, 0.0)),
    );
    let edge = attach(
        &rt,
        content,
        "renderBox",
        json!({"tag": "edge"}),
        Some(Rect::new(-200.0, -200.0, 50.0, 50.0)),
    );
    let controller = rt
        .state
        .root_scene
        .attach(
            root,
            NodeSpec::new(NodeState::controller(None)).with_key("test.selection.controller"),
        )
        .expect("attach controller");
    rt.frame(1.0 / 60.0);

    // Sibling paint order: the later sibling wins an overlap, while a non-overlapping point
    // selects the earlier sibling.
    click_world_primary(&mut rt, [50.0, 50.0]);
    assert_eq!(selected(&rt), Some(front), "topmost sibling wins overlap");
    click_world_primary(&mut rt, [10.0, 10.0]);
    assert_eq!(selected(&rt), Some(back));

    // Nested child wins over its ancestor; outside the child selects the parent.
    click_world_primary(&mut rt, [370.0, 30.0]);
    assert_eq!(selected(&rt), Some(child), "deepest child wins");
    click_world_primary(&mut rt, [450.0, 100.0]);
    assert_eq!(
        selected(&rt),
        Some(parent),
        "ancestor selects outside child"
    );

    // Missing bounds and zero-extent bounds are never selectable and preserve selection.
    click_world_primary(&mut rt, [-250.0, -250.0]);
    assert_eq!(
        selected(&rt),
        Some(parent),
        "missing/empty click is a no-op"
    );
    assert_eq!(
        rt.state.root_scene.node(missing).unwrap().bounds,
        None,
        "missing-bounds Element stays in the tree"
    );
    assert!(
        !rt.state
            .root_scene
            .node(zero)
            .unwrap()
            .bounds
            .unwrap()
            .is_valid()
            || rt
                .state
                .root_scene
                .node(zero)
                .unwrap()
                .bounds
                .unwrap()
                .width
                == 0.0
    );
    click_world_primary(&mut rt, [-300.0, -300.0]);
    assert_eq!(
        selected(&rt),
        Some(parent),
        "zero-extent bounds are not selectable"
    );

    // Closed finite bounds include their minimum/maximum edges; points just outside miss.
    click_world_primary(&mut rt, [-200.0, -200.0]);
    assert_eq!(selected(&rt), Some(edge), "min edge selects");
    click_world_primary(&mut rt, [-150.0, -150.0]);
    assert_eq!(selected(&rt), Some(edge), "max edge selects");
    click_world_primary(&mut rt, [-149.0, -150.0]);
    assert_eq!(selected(&rt), Some(edge), "miss leaves selection unchanged");
    click_world_primary(&mut rt, [-200.5, -200.0]);
    assert_eq!(selected(&rt), Some(edge), "miss leaves selection unchanged");
    assert!(!rt.state.select_at([f32::NAN, 0.0]));
    assert_eq!(selected(&rt), Some(edge), "non-finite point misses");

    // Non-Element nodes never select even when they carry covering bounds.
    let covering = Rect::new(350.0, -300.0, 100.0, 100.0);
    for id in [root, camera, background, grid, content, controller] {
        rt.state.root_scene.set_bounds(id, Some(covering)).unwrap();
    }
    click_world_primary(&mut rt, [400.0, -250.0]);
    assert_eq!(
        selected(&rt),
        Some(edge),
        "background/grid/content/controller/camera/root never select"
    );
    assert_eq!(
        rt.state.root_scene.node(background).unwrap().kind,
        NodeKind::Background
    );
    assert_eq!(rt.state.root_scene.node(grid).unwrap().kind, NodeKind::Grid);
    assert_eq!(
        rt.state.root_scene.node(controller).unwrap().kind,
        NodeKind::Controller
    );

    // Clicking empty/background/grid space keeps existing selection, and focus is untouched.
    rt.state.focus_node(Some(background)).unwrap();
    click_world_primary(&mut rt, [-400.0, 250.0]);
    assert_eq!(selected(&rt), Some(edge));
    click_world_primary(&mut rt, [10.0, 10.0]);
    assert_eq!(selected(&rt), Some(back));
    assert_eq!(
        rt.state.session().focused_node,
        Some(background),
        "click selection never changes focus"
    );

    // Selection bindings are mouse clicks: non-mouse pointer kinds are ignored.
    rt.state.select_node(None).unwrap();
    let screen = {
        let point = rt
            .state
            .camera
            .view_transform()
            .world_to_viewport([50.0, 50.0]);
        [point[0], point[1]]
    };
    assert!(
        !rt.state
            .handle_click(PointerButton::Primary, PointerKind::Touch, screen)
    );
    assert!(
        !rt.state
            .handle_click(PointerButton::Primary, PointerKind::Pen, screen)
    );
    assert_eq!(selected(&rt), None, "non-mouse pointer kinds never select");
    click_world_primary(&mut rt, [50.0, 50.0]);
    assert_eq!(selected(&rt), Some(front));

    // The existing @app/tools session reflects click selection.
    let session = query_json(&rt.state, "session", Vec::new());
    assert_eq!(session["selectedNode"], json!(front.0));
}

#[test]
fn selection_outline_tracks_camera_visibility_culling_menu_and_cleanup() {
    let (_temp, mut rt) = setup("selection-outline", "{}\n");
    let content = content_id(&rt);
    let parent_bounds = Rect::new(-60.0, -50.0, 120.0, 100.0);
    let child_bounds = Rect::new(-10.0, -10.0, 20.0, 20.0);
    let parent = attach(
        &rt,
        content,
        "renderBox",
        json!({"tag": "parent"}),
        Some(parent_bounds),
    );
    let child = attach(
        &rt,
        parent,
        "renderBox",
        json!({"tag": "child"}),
        Some(child_bounds),
    );
    let extra = attach(
        &rt,
        content,
        "renderBox",
        json!({"tag": "extra"}),
        Some(Rect::new(200.0, 100.0, 50.0, 50.0)),
    );
    rt.frame(1.0 / 60.0);
    assert!(
        !has_key(&rt, SELECTION_KEY),
        "no selection means no outline"
    );

    // Click parent-only region: outline appears with the canonical transformed bounds.
    click_world_primary(&mut rt, [40.0, 30.0]);
    assert_eq!(selected(&rt), Some(parent));
    assert!(has_key(&rt, SELECTION_KEY));
    let outline = rt
        .elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some(SELECTION_KEY))
        .expect("selection outline");
    assert_eq!(outline.role, "none");
    assert!(!outline.focusable, "outline is non-focusable");
    assert!(outline.text.is_none() && outline.label.is_none());
    assert!(
        outline.path.starts_with("editor.viewport"),
        "outline lives inside viewport: {}",
        outline.path
    );
    let transform = rt.state.camera.view_transform();
    assert_rect_close(
        rt.presented(SELECTION_KEY).expect("outline presented").0,
        expected_outline_rect(&transform, parent_bounds),
        0.5,
    );

    // Camera pan/zoom moves the outline through the canonical transform.
    assert!(rt.state.camera.focus_point([15.0, 20.0], Some(2.0)));
    rt.frame(1.0 / 60.0);
    let transform = rt.state.camera.view_transform();
    assert_rect_close(
        rt.presented(SELECTION_KEY).expect("outline after camera").0,
        expected_outline_rect(&transform, parent_bounds),
        0.5,
    );

    // Off-screen target hides the outline without clearing selection; returning restores it.
    assert!(rt.state.camera.focus_point([5000.0, 5000.0], None));
    rt.frame(1.0 / 60.0);
    assert!(
        !has_key(&rt, SELECTION_KEY),
        "offscreen target hides outline"
    );
    assert_eq!(selected(&rt), Some(parent), "offscreen keeps selection");
    assert!(rt.state.camera.focus_point([0.0, 0.0], Some(1.0)));
    rt.frame(1.0 / 60.0);
    assert!(
        has_key(&rt, SELECTION_KEY),
        "on-screen target restores outline"
    );

    // Render-culled target hides the outline and cannot be selected, without clearing it.
    assert!(pause(&rt, parent, "render"));
    rt.frame(1.0 / 60.0);
    assert!(!has_key(&rt, SELECTION_KEY), "culled target hides outline");
    assert_eq!(selected(&rt), Some(parent), "culled keeps selection");
    click_world_primary(&mut rt, [40.0, 30.0]);
    assert_eq!(
        selected(&rt),
        Some(parent),
        "culled target cannot be selected"
    );
    assert!(resume(&rt, parent));
    rt.frame(1.0 / 60.0);
    assert!(
        has_key(&rt, SELECTION_KEY),
        "resumed target restores outline"
    );

    // The outline is non-blocking: clicking the nested child beneath/through it selects it.
    click_world_primary(&mut rt, [0.0, 0.0]);
    assert_eq!(
        selected(&rt),
        Some(child),
        "click through outline selects child"
    );
    rt.frame(1.0 / 60.0);
    let transform = rt.state.camera.view_transform();
    assert_rect_close(
        rt.presented(SELECTION_KEY).expect("child outline").0,
        expected_outline_rect(&transform, child_bounds),
        0.5,
    );

    // Menu remains above the selection outline.
    assert!(
        rt.state
            .handle_long_press([800.0, 600.0], PointerKind::Mouse)
    );
    rt.frame(1.0 / 60.0);
    assert!(
        key_index(&rt, SELECTION_KEY) < key_index(&rt, MENU_KEY),
        "selection outline must render below the host menu"
    );
    let _ = rt
        .state
        .handle_any_press(PointerButton::Primary, PointerKind::Mouse, [10.0, 10.0]);
    rt.frame(1.0 / 60.0);

    // Script-set selection via @app/tools draws the same host outline.
    rt.state.select_node(None).unwrap();
    assert!(
        query_json(
            &rt.state,
            "selectNode",
            vec![Data::Integer(parent.0 as i64)]
        )
        .as_bool()
        .unwrap()
    );
    rt.frame(1.0 / 60.0);
    assert_eq!(selected(&rt), Some(parent));
    assert!(has_key(&rt, SELECTION_KEY));
    let session = query_json(&rt.state, "session", Vec::new());
    assert_eq!(session["selectedNode"], json!(parent.0));

    // Removing a node host-side does not auto-prune selection (existing behavior), but the
    // absent target has no outline.
    click_world_primary(&mut rt, [225.0, 125.0]);
    assert_eq!(selected(&rt), Some(extra));
    assert!(remove(&rt, extra));
    rt.frame(1.0 / 60.0);
    assert_eq!(selected(&rt), Some(extra), "no new general auto-prune");
    assert!(!has_key(&rt, SELECTION_KEY), "absent target has no outline");

    // Existing generation-cleanup pruning still clears selection on content cleanup.
    click_world_primary(&mut rt, [40.0, 30.0]);
    assert_eq!(selected(&rt), Some(parent));
    rt.state.unmount_content();
    assert_eq!(
        selected(&rt),
        None,
        "generation cleanup still prunes selection"
    );
    rt.frame(1.0 / 60.0);
    assert!(!has_key(&rt, SELECTION_KEY));
}

#[test]
fn clickable_rune_control_keeps_click_and_does_not_select() {
    let (_temp, mut rt) = setup("selection-clickable", "{}\n");
    let content = content_id(&rt);
    let bounds = Rect::new(-120.0, 80.0, 220.0, 100.0);
    let clickable = attach(
        &rt,
        content,
        "renderClickable",
        json!({"bx": -20.0, "by": 100.0, "bw": 80.0, "bh": 40.0, "px": -100.0, "py": 100.0}),
        Some(bounds),
    );
    rt.frame(1.0 / 60.0);

    let (bx, by) = rt.find("click.button").expect("clickable Rune control");
    click_screen_primary(&mut rt, bx, by);
    assert_eq!(
        query_json(&rt.state, "pressCount", Vec::new()),
        json!(1),
        "clickable Rune control receives its press"
    );
    assert_eq!(selected(&rt), None, "claimed control click never selects");

    // Non-clickable part of the same Element area selects it.
    click_world_primary(&mut rt, [-90.0, 110.0]);
    assert_eq!(selected(&rt), Some(clickable));
    assert!(has_key(&rt, SELECTION_KEY));

    // The outline above the control does not block the control's own click.
    let (bx, by) = rt.find("click.button").expect("clickable Rune control");
    click_screen_primary(&mut rt, bx, by);
    assert_eq!(query_json(&rt.state, "pressCount", Vec::new()), json!(2));
    assert_eq!(
        selected(&rt),
        Some(clickable),
        "control click keeps selection"
    );
    assert!(has_key(&rt, SELECTION_KEY));
}

#[test]
fn input_binding_schema_defaults_replacement_and_rejections() {
    let default = InputBindings::defaults();
    assert_eq!(
        default.click_action(BindingButton::Primary),
        ClickAction::Select
    );
    assert_eq!(
        default.click_action(BindingButton::Secondary),
        ClickAction::None
    );
    assert_eq!(
        default.click_action(BindingButton::Middle),
        ClickAction::None
    );
    assert_eq!(
        default.drag_action(BindingButton::Primary),
        DragAction::Draw
    );
    assert_eq!(
        default.drag_action(BindingButton::Secondary),
        DragAction::None
    );
    assert_eq!(default.drag_action(BindingButton::Middle), DragAction::None);
    assert_eq!(InputBindings::default(), default);

    for config in [
        json!({}),
        json!({"input": {}}),
        json!({"input": {"other": 1}}),
        json!({"opaque": {"input": {"bindings": {"primary": {"click": "none"}}}}}),
    ] {
        assert_eq!(
            parse_input_bindings(&config).unwrap(),
            default,
            "absent input.bindings uses built-in defaults for {config}"
        );
    }

    let all_none = InputBindings::all_none();
    for config in [
        json!({"input": {"bindings": {}}}),
        json!({"input": {"bindings": {"primary": {}}}}),
        json!({"input": {"bindings": {"primary": {"click": "none", "drag": "none"}}}}),
    ] {
        assert_eq!(
            parse_input_bindings(&config).unwrap(),
            all_none,
            "present map replaces defaults in full for {config}"
        );
    }

    // Click-only replacement drops the default primary drag draw.
    let click_only = parse_input_bindings(&json!({"input": {"bindings": {
        "middle": {"click": "select"},
    }}}))
    .unwrap();
    assert_eq!(
        click_only.click_action(BindingButton::Primary),
        ClickAction::None
    );
    assert_eq!(
        click_only.click_action(BindingButton::Secondary),
        ClickAction::None
    );
    assert_eq!(
        click_only.click_action(BindingButton::Middle),
        ClickAction::Select
    );
    assert_eq!(
        click_only.drag_action(BindingButton::Primary),
        DragAction::None
    );
    assert_eq!(
        click_only.drag_action(BindingButton::Middle),
        DragAction::None
    );

    // Drag-only replacement drops all click bindings.
    let drag_only = parse_input_bindings(&json!({"input": {"bindings": {
        "primary": {"drag": "draw"},
        "secondary": {"drag": "draw"},
        "middle": {"drag": "draw"},
    }}}))
    .unwrap();
    for button in BindingButton::ALL {
        assert_eq!(drag_only.click_action(button), ClickAction::None);
        assert_eq!(drag_only.drag_action(button), DragAction::Draw);
    }

    let multi = parse_input_bindings(&json!({
        "input": {"bindings": {
            "primary": {"click": "select", "drag": "draw"},
            "secondary": {"click": "select", "drag": "draw"},
            "middle": {"click": "select", "drag": "draw"},
        }}
    }))
    .unwrap();
    for button in BindingButton::ALL {
        assert_eq!(multi.click_action(button), ClickAction::Select);
        assert_eq!(multi.drag_action(button), DragAction::Draw);
    }
    let non_bindable = parse_input_bindings(&json!({"input": {"bindings": {
        "primary": {"click": "select", "drag": "draw"},
    }}}))
    .unwrap();
    assert_eq!(
        non_bindable.click().action_for_pointer(PointerButton::Back),
        None
    );
    assert_eq!(
        non_bindable.drag().action_for_pointer(PointerButton::Back),
        None
    );
    assert_eq!(
        non_bindable
            .click()
            .action_for_pointer(PointerButton::Forward),
        None
    );
    assert_eq!(
        non_bindable
            .drag()
            .action_for_pointer(PointerButton::Forward),
        None
    );
    assert!(non_bindable.selects_on_click(PointerButton::Primary));
    assert!(!non_bindable.selects_on_click(PointerButton::Middle));
    assert!(non_bindable.draws_on_drag(PointerButton::Primary));
    assert!(!non_bindable.draws_on_drag(PointerButton::Middle));

    let opaque_other = parse_input_bindings(&json!({
        "input": {
            "bindings": {"primary": {"click": "select", "drag": "draw"}},
            "other": true,
        },
        "extra": [1, 2, 3],
    }))
    .unwrap();
    assert_eq!(
        opaque_other.click_action(BindingButton::Primary),
        ClickAction::Select
    );
    assert_eq!(
        opaque_other.drag_action(BindingButton::Primary),
        DragAction::Draw
    );

    let invalid = [
        json!({"input": 5}),
        json!({"input": {"bindings": []}}),
        json!({"input": {"bindings": null}}),
        json!({"input": {"bindings": {"primary": "select"}}}),
        json!({"input": {"bindings": {"back": {"click": "select"}}}}),
        json!({"input": {"bindings": {"primary": {"click": true}}}}),
        json!({"input": {"bindings": {"primary": {"drag": true}}}}),
        json!({"input": {"bindings": {"primary": {"click": "draw"}}}}),
        json!({"input": {"bindings": {"primary": {"drag": "select"}}}}),
        json!({"input": {"bindings": {"primary": {"click": "select", "extra": 1}}}}),
        json!({"input": {"bindings": {"primary": {"click": "select", "drag": "draw", "wheel": "draw"}}}}),
    ];
    for config in invalid {
        assert!(
            parse_input_bindings(&config).is_err(),
            "invalid section must be rejected: {config}"
        );
    }
}

#[test]
fn initial_invalid_binding_section_keeps_defaults_logs_and_preserves_raw_config() {
    let temp = TempDir::new("selection-initial-invalid");
    let tool = temp.path().join("tool");
    common::write_fixture_tool(&tool, SELECTION_SOURCE);
    let paths = paths_with_tool(&temp, tool);
    let raw = json!({
        "input": {"bindings": {"primary": {"click": "select"}, "middle": {"drag": "select"}}},
        "opaque": {"keep": true},
    });
    write_config(&paths.config, &raw.to_string());
    let state = State::with_paths(paths);
    assert_eq!(state.click_bindings(), ClickBindings::default());
    assert_eq!(state.config(), raw, "raw config snapshot remains unchanged");
    let binding_logs: Vec<_> = state
        .logs()
        .into_iter()
        .filter(|line| line.contains("invalid input.bindings"))
        .collect();
    assert_eq!(
        binding_logs.len(),
        1,
        "one diagnostic for the invalid section"
    );
    assert!(binding_logs[0].contains("unknown drag operation"));

    let mut rt = runtime(state);
    rt.frame(0.0);
    let got = query_json(&rt.state, "currentConfig", Vec::new());
    assert_eq!(got, raw, "content sees the raw valid config");
}

#[test]
fn live_config_poll_applies_valid_bindings_retains_on_invalid_and_delivers_raw() {
    let (temp, mut rt) = setup("selection-live-config", "{}\n");
    let config_path = rt.state.paths.config.clone();
    let content = content_id(&rt);
    let a = attach(
        &rt,
        content,
        "renderBox",
        json!({"tag": "a"}),
        Some(Rect::new(-100.0, -50.0, 80.0, 100.0)),
    );
    let b = attach(
        &rt,
        content,
        "renderBox",
        json!({"tag": "b"}),
        Some(Rect::new(20.0, -50.0, 80.0, 100.0)),
    );
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.click_bindings(), ClickBindings::default());
    click_world_primary(&mut rt, [-60.0, 0.0]);
    assert_eq!(selected(&rt), Some(a));

    // Valid live update: primary + middle select.
    let both = json!({"input": {"bindings": {
        "primary": {"click": "select"},
        "middle": {"click": "select"},
    }}});
    write_config(&config_path, &both.to_string());
    rt.frame(0.25);
    assert_eq!(
        rt.state.click_bindings().action(BindingButton::Primary),
        ClickAction::Select
    );
    assert_eq!(
        rt.state.click_bindings().action(BindingButton::Middle),
        ClickAction::Select
    );
    assert_eq!(
        rt.state.click_bindings().action(BindingButton::Secondary),
        ClickAction::None
    );
    click_world_primary(&mut rt, [60.0, 0.0]);
    assert_eq!(
        selected(&rt),
        Some(b),
        "live primary binding applies next click"
    );
    click_world_button(&mut rt, PointerButton::Middle, [-60.0, 0.0]);
    assert_eq!(
        selected(&rt),
        Some(a),
        "live middle binding applies next click"
    );

    // Empty map unbinds all clicks.
    let empty = json!({"input": {"bindings": {}}});
    write_config(&config_path, &empty.to_string());
    rt.frame(0.25);
    assert_eq!(rt.state.click_bindings(), ClickBindings::all_none());
    click_world_primary(&mut rt, [60.0, 0.0]);
    assert_eq!(selected(&rt), Some(a));
    click_world_button(&mut rt, PointerButton::Middle, [60.0, 0.0]);
    assert_eq!(selected(&rt), Some(a));

    // Secondary-only replacement: omitted primary/middle are unbound.
    let secondary = json!({"input": {"bindings": {"secondary": {"click": "select"}}}});
    write_config(&config_path, &secondary.to_string());
    rt.frame(0.25);
    assert_eq!(
        rt.state.click_bindings().action(BindingButton::Secondary),
        ClickAction::Select
    );
    assert_eq!(
        rt.state.click_bindings().action(BindingButton::Primary),
        ClickAction::None
    );
    click_world_button(&mut rt, PointerButton::Secondary, [60.0, 0.0]);
    assert_eq!(selected(&rt), Some(b), "secondary click selects");
    click_world_primary(&mut rt, [-60.0, 0.0]);
    assert_eq!(selected(&rt), Some(b), "unbound primary does not select");

    // Invalid section: whole section rejected, last accepted bindings retained, one bounded
    // diagnostic per distinct invalid snapshot, raw config still reaches scripts.
    let invalid = json!({"input": {"bindings": {
        "primary": {"click": "select"},
        "middle": {"drag": "select"},
    }}});
    let fires_before = query_json(&rt.state, "configSeen", Vec::new())
        .as_array()
        .map(Vec::len)
        .unwrap_or(0);
    write_config(&config_path, &invalid.to_string());
    rt.frame(0.25);
    assert_eq!(
        binding_logs(&rt).len(),
        1,
        "one diagnostic for invalid section"
    );
    assert_eq!(
        rt.state.click_bindings().action(BindingButton::Secondary),
        ClickAction::Select,
        "last accepted bindings retained"
    );
    assert_eq!(
        rt.state.click_bindings().action(BindingButton::Primary),
        ClickAction::None
    );
    assert_eq!(rt.state.config(), invalid, "raw config snapshot unchanged");
    assert_eq!(
        query_json(&rt.state, "currentConfig", Vec::new()),
        invalid,
        "content reads raw invalid-binding config"
    );
    let seen = query_json(&rt.state, "configSeen", Vec::new());
    let seen = seen.as_array().expect("configSeen array");
    assert!(
        seen.len() > fires_before && seen.last() == Some(&invalid),
        "config-changed delivers raw invalid-binding config: {seen:?}"
    );
    click_world_button(&mut rt, PointerButton::Secondary, [-60.0, 0.0]);
    assert_eq!(
        selected(&rt),
        Some(a),
        "retained secondary binding still works"
    );

    // Same serialized config snapshot with only whitespace text change: no new diagnostic.
    let reformatted = serde_json::to_string_pretty(&invalid).unwrap();
    write_config(&config_path, &format!("{reformatted}\n"));
    rt.frame(0.25);
    assert_eq!(binding_logs(&rt).len(), 1, "same snapshot logs once");

    // Distinct invalid snapshot logs once more.
    let invalid2 = json!({"opaque": 1, "input": {"bindings": {
        "primary": {"click": "select"},
        "middle": {"drag": "select"},
    }}});
    write_config(&config_path, &invalid2.to_string());
    rt.frame(0.25);
    assert_eq!(
        binding_logs(&rt).len(),
        2,
        "distinct invalid snapshot logs once"
    );

    // Invalid section diagnostics are bounded in length even with a huge unknown key.
    let huge =
        json!({"input": {"bindings": {format!("x{}", "y".repeat(600)): {"click": "select"}}}});
    write_config(&config_path, &huge.to_string());
    rt.frame(0.25);
    let logs = binding_logs(&rt);
    assert_eq!(logs.len(), 3);
    assert!(
        logs[2].chars().count() <= 256,
        "diagnostic must be bounded, got {} chars",
        logs[2].chars().count()
    );
    assert!(logs[2].starts_with("hippocompass-host: invalid input.bindings:"));

    // Whole config file invalid JSON keeps last good config and bindings unchanged.
    write_config(&config_path, "{ definitely not json");
    rt.frame(0.25);
    assert_eq!(
        rt.state.config(),
        huge,
        "invalid whole file keeps last good config"
    );
    assert_eq!(
        rt.state.click_bindings().action(BindingButton::Secondary),
        ClickAction::Select,
        "invalid file keeps accepted bindings"
    );
    assert!(
        rt.state
            .logs()
            .iter()
            .any(|line| line.contains("invalid config")),
        "existing whole-file invalid-config diagnostic preserved"
    );

    // Removing input.bindings restores built-in defaults.
    write_config(&config_path, "{}\n");
    rt.frame(0.25);
    assert_eq!(rt.state.config(), json!({}));
    assert_eq!(rt.state.click_bindings(), ClickBindings::default());
    click_world_primary(&mut rt, [60.0, 0.0]);
    assert_eq!(
        selected(&rt),
        Some(b),
        "default primary restores after removal"
    );
    click_world_button(&mut rt, PointerButton::Middle, [-60.0, 0.0]);
    assert_eq!(selected(&rt), Some(b), "default middle stays unbound");
    let _ = temp;
}

#[test]
fn middle_click_bound_selects_without_pan_and_middle_drag_pans_without_select() {
    let (_temp, mut rt) = setup(
        "selection-middle-bound",
        "{\"input\":{\"bindings\":{\"primary\":{\"click\":\"none\"},\"middle\":{\"click\":\"select\"}}}}\n",
    );
    let content = content_id(&rt);
    let element = attach(
        &rt,
        content,
        "renderBox",
        json!({"tag": "middle"}),
        Some(Rect::new(-100.0, -80.0, 200.0, 160.0)),
    );
    rt.frame(1.0 / 60.0);

    let before = rt.state.camera.view_transform();
    let file_before = fs::read(&rt.state.paths.state).ok();
    click_world_button(&mut rt, PointerButton::Middle, [0.0, 0.0]);
    assert_eq!(selected(&rt), Some(element), "bound middle click selects");
    assert_eq!(
        rt.state.camera.view_transform(),
        before,
        "middle click without movement must not pan"
    );
    assert!(!rt.state.camera.has_pending_persist());
    assert_eq!(
        fs::read(&rt.state.paths.state).ok(),
        file_before,
        "middle click does not rewrite persisted view"
    );

    // Middle drag still pans and never selects, even with middle bound to select.
    rt.state.select_node(None).unwrap();
    rt.frame(1.0 / 60.0);
    rt.pointer_move(480.0, 320.0);
    rt.button_down(480.0, 320.0, PointerButton::Middle);
    rt.pointer_move(540.0, 360.0);
    rt.frame(1.0 / 60.0);
    rt.button_up(540.0, 360.0, PointerButton::Middle);
    rt.frame(1.0 / 60.0);
    assert_eq!(selected(&rt), None, "middle drag never selects");
    let after = rt.state.camera.view_transform();
    assert_eq!(after.zoom(), before.zoom(), "middle drag keeps zoom");
    assert!(
        (after.center()[0] - (before.center()[0] - 60.0 / before.zoom())).abs() < 1e-3
            && (after.center()[1] - (before.center()[1] - 40.0 / before.zoom())).abs() < 1e-3,
        "middle drag pans by the same delta: before {:?} after {:?}",
        before.center(),
        after.center()
    );
    assert!(!rt.state.camera.has_pending_persist());
    assert!(
        fs::read(&rt.state.paths.state).is_ok(),
        "middle drag persists final view state"
    );

    // Unbound primary stays unbound in this config.
    click_world_primary(&mut rt, [0.0, 0.0]);
    assert_eq!(selected(&rt), None);
}

#[test]
fn default_middle_click_unbound_and_drag_never_selects_but_still_pans() {
    let (_temp, mut rt) = setup("selection-middle-default", "{}\n");
    let content = content_id(&rt);
    let element = attach(
        &rt,
        content,
        "renderBox",
        json!({"tag": "middle-default"}),
        Some(Rect::new(-100.0, -80.0, 200.0, 160.0)),
    );
    rt.frame(1.0 / 60.0);
    let before = rt.state.camera.view_transform();
    click_world_button(&mut rt, PointerButton::Middle, [0.0, 0.0]);
    assert_eq!(selected(&rt), None, "default middle click does not select");
    assert_eq!(
        rt.state.camera.view_transform(),
        before,
        "middle click does not pan"
    );
    assert!(!rt.state.camera.has_pending_persist());

    rt.pointer_move(480.0, 320.0);
    rt.button_down(480.0, 320.0, PointerButton::Middle);
    rt.pointer_move(520.0, 350.0);
    rt.button_up(520.0, 350.0, PointerButton::Middle);
    rt.frame(1.0 / 60.0);
    assert_eq!(selected(&rt), None, "default middle drag never selects");
    assert_ne!(
        rt.state.camera.view_transform(),
        before,
        "middle drag still pans by default"
    );
    assert!(!rt.state.camera.has_pending_persist());

    click_world_primary(&mut rt, [0.0, 0.0]);
    assert_eq!(
        selected(&rt),
        Some(element),
        "default primary click selects"
    );
}

#[test]
fn untouched_empty_workspace_still_emits_exact_native_view_and_click_is_noop() {
    let temp = TempDir::new("selection-empty");
    let paths = temp.paths();
    write_config(&paths.config, "{}\n");
    let state = State::with_paths(paths);
    let mut rt = runtime(state);
    rt.frame(0.0);
    let keys = |rt: &Runtime<State>| -> Vec<String> {
        rt.elements()
            .into_iter()
            .filter_map(|element| element.key)
            .collect()
    };
    assert_eq!(keys(&rt), vec![VIEWPORT_KEY, BACKGROUND_KEY, GRID_KEY]);
    assert!(rt.state.logs().is_empty());

    click_screen_primary(&mut rt, 480.0, 320.0);
    assert_eq!(keys(&rt), vec![VIEWPORT_KEY, BACKGROUND_KEY, GRID_KEY]);
    assert_eq!(selected(&rt), None);
    assert!(rt.state.logs().is_empty());
}

#[test]
fn keyboard_context_menu_and_host_menu_block_secondary_selection() {
    let (_temp, mut rt) = setup(
        "selection-secondary-blockers",
        "{\"input\":{\"bindings\":{\"secondary\":{\"click\":\"select\"}}}}\n",
    );
    let content = content_id(&rt);
    let covering = attach(
        &rt,
        content,
        "renderBox",
        json!({"tag": "cover"}),
        Some(Rect::new(-400.0, -300.0, 800.0, 600.0)),
    );
    attach(
        &rt,
        content,
        "renderClickable",
        json!({"bx": -20.0, "by": 100.0, "bw": 80.0, "bh": 40.0, "px": -100.0, "py": 100.0}),
        Some(Rect::new(-120.0, 80.0, 220.0, 100.0)),
    );
    rt.frame(1.0 / 60.0);

    // Focus a focusable Rune control by clicking it; primary click is unbound in this config.
    let (bx, by) = rt.find("click.button").expect("focusable control");
    click_screen_primary(&mut rt, bx, by);
    assert_eq!(query_json(&rt.state, "pressCount", Vec::new()), json!(1));
    assert_eq!(selected(&rt), None);

    // Keyboard Menu and Shift+F10 context-menu activation must not run click selection.
    rt.key(KeyEvent {
        key: Key::ContextMenu,
        mods: Mods::default(),
    });
    rt.frame(1.0 / 60.0);
    assert_eq!(selected(&rt), None, "Menu key must not select");
    rt.key(KeyEvent {
        key: Key::Function(10),
        mods: Mods::SHIFT,
    });
    rt.frame(1.0 / 60.0);
    assert_eq!(selected(&rt), None, "Shift+F10 must not select");
    assert!(!has_key(&rt, SELECTION_KEY));

    // Open the host menu over the covering Element and secondary-click menu padding and item:
    // host menu UI blocks click selection underneath it.
    assert!(
        rt.state
            .handle_long_press([300.0, 200.0], PointerKind::Mouse)
    );
    rt.frame(1.0 / 60.0);
    assert!(has_key(&rt, MENU_KEY));
    let menu_rect = rt.presented(MENU_KEY).expect("menu rect").0;
    let (item_x, item_y) = rt.find(MENU_ITEM1_KEY).expect("menu item");
    for (x, y, label) in [
        (menu_rect[0] + 2.0, menu_rect[1] + 2.0, "menu padding"),
        (item_x, item_y, "menu item"),
    ] {
        rt.pointer_move(x, y);
        rt.button_down(x, y, PointerButton::Secondary);
        rt.button_up(x, y, PointerButton::Secondary);
        rt.frame(1.0 / 60.0);
        assert_eq!(
            selected(&rt),
            None,
            "secondary click on {label} must not select"
        );
        assert!(!has_key(&rt, SELECTION_KEY));
    }

    // Close the menu, then verify a normal mouse secondary click still selects.
    let _ = rt
        .state
        .handle_any_press(PointerButton::Primary, PointerKind::Mouse, [10.0, 10.0]);
    rt.frame(1.0 / 60.0);
    click_world_button(&mut rt, PointerButton::Secondary, [-300.0, -200.0]);
    assert_eq!(
        selected(&rt),
        Some(covering),
        "normal secondary mouse click still selects"
    );
}

#[test]
fn zero_extent_elements_with_visible_children_are_not_selectable_or_outlined() {
    let (_temp, mut rt) = setup("selection-zero-extent", "{}\n");
    let content = content_id(&rt);
    let zero_width = attach(
        &rt,
        content,
        "renderBox",
        json!({"tag": "zw"}),
        Some(Rect::new(250.0, -50.0, 0.0, 100.0)),
    );
    let child = attach(
        &rt,
        zero_width,
        "renderBox",
        json!({"tag": "zwchild"}),
        Some(Rect::new(300.0, -20.0, 40.0, 40.0)),
    );
    let zero_height = attach(
        &rt,
        content,
        "renderBox",
        json!({"tag": "zh"}),
        Some(Rect::new(-400.0, 250.0, 100.0, 0.0)),
    );
    attach(
        &rt,
        zero_height,
        "renderBox",
        json!({"tag": "zhchild"}),
        Some(Rect::new(-390.0, 280.0, 20.0, 20.0)),
    );
    rt.frame(1.0 / 60.0);

    assert!(!bounds_contain_point(
        Rect::new(0.0, 0.0, 0.0, 10.0),
        [0.0, 5.0]
    ));
    assert!(!bounds_contain_point(
        Rect::new(0.0, 0.0, 10.0, 0.0),
        [5.0, 0.0]
    ));
    assert!(bounds_contain_point(
        Rect::new(0.0, 0.0, 1.0, 1.0),
        [0.5, 0.5]
    ));

    for (id, label) in [(zero_width, "zero-width"), (zero_height, "zero-height")] {
        let snapshot = rt.state.root_scene.node(id).expect("zero-extent node");
        let NodeStateSnapshot::Element { runtime, .. } = &snapshot.state else {
            panic!("{label} must be an Element");
        };
        assert!(
            runtime.visible,
            "{label} parent is visible via its visible child"
        );
        assert!(!runtime.render_culled);
        assert!(
            selectable_element_bounds(&rt.state.root_scene, id).is_none(),
            "{label} bounds must be excluded from selection"
        );
    }

    // Clicking on degenerate zero-width/zero-height edges must miss and preserve selection.
    rt.state.select_node(Some(child)).unwrap();
    assert!(
        !rt.state.select_at([250.0, 0.0]),
        "zero-width edge must miss"
    );
    assert_eq!(selected(&rt), Some(child));
    assert!(
        !rt.state.select_at([-350.0, 250.0]),
        "zero-height edge must miss"
    );
    assert_eq!(selected(&rt), Some(child));

    // Selecting a zero-extent parent explicitly still produces no outline.
    rt.state.select_node(Some(zero_width)).unwrap();
    rt.frame(1.0 / 60.0);
    assert_eq!(selected(&rt), Some(zero_width));
    assert!(
        !has_key(&rt, SELECTION_KEY),
        "zero-extent selection must have no outline"
    );

    // Sanity: the visible child remains selectable.
    rt.state.select_node(None).unwrap();
    rt.frame(1.0 / 60.0);
    click_world_primary(&mut rt, [320.0, 0.0]);
    assert_eq!(selected(&rt), Some(child));
}

#[test]
fn direct_selection_probes_preserve_hit_order_eligibility_and_outline() {
    let (_temp, mut rt) = setup("selection-direct-probes", "{}\n");
    let scene = rt.state.root_scene.clone();
    let content = content_id(&rt);
    let parent_bounds = Rect::new(0.0, 0.0, 100.0, 100.0);
    let nested_bounds = Rect::new(10.0, 20.0, 20.0, 20.0);
    let sibling_bounds = Rect::new(15.0, 15.0, 40.0, 40.0);
    let culled_parent_bounds = Rect::new(200.0, 200.0, 30.0, 30.0);
    let culled_child_bounds = Rect::new(205.0, 205.0, 30.0, 30.0);
    let parent = attach(
        &rt,
        content,
        "renderBox",
        json!({"tag": "parent"}),
        Some(parent_bounds),
    );
    let nested = attach(
        &rt,
        parent,
        "renderBox",
        json!({"tag": "nested"}),
        Some(nested_bounds),
    );
    let sibling = attach(
        &rt,
        content,
        "renderBox",
        json!({"tag": "sibling"}),
        Some(sibling_bounds),
    );
    let culled_parent = attach(
        &rt,
        content,
        "renderBox",
        json!({"tag": "culled-parent"}),
        Some(culled_parent_bounds),
    );
    let culled_child = attach(
        &rt,
        culled_parent,
        "renderBox",
        json!({"tag": "culled-child"}),
        Some(culled_child_bounds),
    );
    let hidden = attach(
        &rt,
        content,
        "renderBox",
        json!({"tag": "hidden"}),
        Some(Rect::new(-50.0, -50.0, 20.0, 20.0)),
    );
    let no_bounds = attach(&rt, content, "renderBox", json!({"tag": "no-bounds"}), None);
    let zero = attach(
        &rt,
        content,
        "renderBox",
        json!({"tag": "zero"}),
        Some(Rect::new(300.0, 300.0, 0.0, 10.0)),
    );

    let visible = ElementRuntimeState::default();
    assert!(scene.apply_element_runtimes(&[
        (parent, visible),
        (nested, visible),
        (sibling, visible),
        (
            culled_parent,
            ElementRuntimeState {
                render_culled: true,
                ..visible
            }
        ),
        // Deliberately mark only the culled parent; the walker must still suppress the whole
        // render-culled subtree like render_nodes.
        (culled_child, visible),
        (
            hidden,
            ElementRuntimeState {
                visible: false,
                ..visible
            }
        ),
        (no_bounds, visible),
        (zero, visible),
    ]));

    // Probe order mirrors render_nodes pre-order with render-culled subtrees omitted.
    let rendered_ids: Vec<NodeId> = scene
        .render_nodes()
        .into_iter()
        .filter_map(|node| match node {
            RenderNode::Element { id, .. } => Some(id),
            _ => None,
        })
        .collect();
    assert_eq!(
        rendered_ids,
        vec![parent, nested, sibling, hidden, no_bounds, zero]
    );

    // Last matching pre-order Element wins: overlapping sibling beats nested/parent, and a
    // nested child beats its ancestor.
    assert_eq!(hit_test_element(&scene, [20.0, 20.0]), Some(sibling));
    assert_eq!(hit_test_element(&scene, [12.0, 22.0]), Some(nested));
    assert_eq!(hit_test_element(&scene, [5.0, 5.0]), Some(parent));
    // Render-culled parent and its child subtree are suppressed even though the child's own
    // runtime bits say visible/not-culled; hidden, zero-extent, missing, and empty points miss.
    assert_eq!(hit_test_element(&scene, [210.0, 210.0]), None);
    assert_eq!(hit_test_element(&scene, [-45.0, -45.0]), None);
    assert_eq!(hit_test_element(&scene, [300.0, 305.0]), None);
    assert_eq!(hit_test_element(&scene, [500.0, 500.0]), None);

    // Direct bounds/outline probes use the same eligibility predicate and non-Element misses.
    assert_eq!(
        selectable_element_bounds(&scene, parent),
        Some(parent_bounds)
    );
    assert_eq!(
        selectable_element_bounds(&scene, nested),
        Some(nested_bounds)
    );
    assert_eq!(
        selectable_element_bounds(&scene, sibling),
        Some(sibling_bounds)
    );
    assert_eq!(selectable_element_bounds(&scene, hidden), None);
    assert_eq!(selectable_element_bounds(&scene, culled_parent), None);
    assert_eq!(selectable_element_bounds(&scene, no_bounds), None);
    assert_eq!(selectable_element_bounds(&scene, zero), None);
    for non_element in [
        scene.root_id(),
        scene.camera_id(),
        scene.background_id(),
        scene.grid_id(),
        content,
    ] {
        assert_eq!(selectable_element_bounds(&scene, non_element), None);
        assert_eq!(selection_outline_bounds(&scene, Some(non_element)), None);
    }
    assert_eq!(selection_outline_bounds(&scene, None), None);
    assert_eq!(
        selection_outline_bounds(&scene, Some(sibling)),
        Some(sibling_bounds)
    );
    assert_eq!(selection_outline_bounds(&scene, Some(hidden)), None);
    assert_eq!(selection_outline_bounds(&scene, Some(culled_parent)), None);
    assert_eq!(selection_outline_bounds(&scene, Some(no_bounds)), None);
    assert_eq!(selection_outline_bounds(&scene, Some(zero)), None);
    assert_eq!(
        selection_outline_bounds(&scene, Some(NodeId(999_999))),
        None
    );

    // Hidden/culled/absent outlines do not clear or mutate the selected node id.
    rt.state.select_node(Some(culled_parent)).unwrap();
    assert_eq!(selected(&rt), Some(culled_parent));
    assert_eq!(
        selection_outline_bounds(&scene, selected(&rt)),
        None,
        "culled selection has no outline"
    );
    assert_eq!(selected(&rt), Some(culled_parent));
    let absent = attach(
        &rt,
        content,
        "renderBox",
        json!({"tag": "absent"}),
        Some(Rect::new(400.0, 400.0, 20.0, 20.0)),
    );
    rt.state.select_node(Some(absent)).unwrap();
    scene.detach(absent).unwrap();
    assert_eq!(selected(&rt), Some(absent));
    assert_eq!(selection_outline_bounds(&scene, selected(&rt)), None);
    assert_eq!(selected(&rt), Some(absent));
}
