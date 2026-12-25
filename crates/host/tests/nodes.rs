mod common;

use std::fs;
use std::path::Path;
use std::rc::Rc;

use common::TempDir;
use hippocompass_host::paths::Paths;
use hippocompass_host::scene::{
    BACKGROUND_NODE_KEY, CAMERA_NODE_KEY, CONTENT_NODE_KEY, ControllerCommand, ControllerState,
    ElementPause, ElementRuntimeState, ElementState, ElementUpdate, GRID_NODE_KEY, GridState,
    LifecyclePhase, ManualPause, NodeId, NodeKind, NodeSpec, NodeState, NodeStateSnapshot,
    PauseMode, ROOT_NODE_KEY, RenderNode, SceneError, SceneHandle, generated_node_key,
};
use hippocompass_host::view::{BACKGROUND_KEY, CONTENT_KEY, GRID_KEY, VIEWPORT_KEY, grid_colors};
use hippocompass_host::viewport::Rect;
use hippocompass_host::{State, poll, view};
use rune::{Color, Env, Runtime, Tx};
use serde_json::json;

fn runtime(state: State) -> Runtime<State> {
    let mut rt = Runtime::new(state, view, (960.0, 640.0), Env::new(true, 1.0));
    rt.poll = Some(poll);
    rt
}

fn keys(rt: &Runtime<State>) -> Vec<String> {
    rt.elements()
        .into_iter()
        .filter_map(|element| element.key)
        .collect()
}

fn key_index(rt: &Runtime<State>, key: &str) -> usize {
    rt.elements()
        .into_iter()
        .position(|element| element.key.as_deref() == Some(key))
        .unwrap_or_else(|| panic!("missing element {key}; keys={:?}", keys(rt)))
}

fn trace_triples(scene: &SceneHandle) -> Vec<(NodeId, NodeKind, LifecyclePhase)> {
    scene
        .lifecycle_trace()
        .into_iter()
        .map(|event| (event.node, event.kind, event.phase))
        .collect()
}

fn log_count(state: &State, needle: &str) -> usize {
    state
        .logs()
        .iter()
        .filter(|line| line.contains(needle))
        .count()
}

fn controller_spec(key: &str, owner_content: Option<NodeId>) -> NodeSpec {
    NodeSpec::new(NodeState::Controller(ControllerState {
        owner_content,
        label: None,
    }))
    .with_key(key)
}

fn write_tool_script(dir: &Path, marker: &str) {
    fs::create_dir_all(dir).expect("create tool dir");
    fs::write(
        dir.join("init.js"),
        format!(
            r##"
const ui = require("@rune/ui");
module.exports = {{
  render() {{
    return ui.box({{ key: "probe.world", w: 1, h: 1 }}, [
      ui.box({{ key: "probe.box", pin: {{ left: 0, top: 0 }}, w: 20, h: 20, fill: ui.hex("#60a5fa") }}),
    ]);
  }},
  label() {{ return "{marker}"; }},
  enter() {{ console.log("probe:enter"); }},
  ready() {{ console.log("probe:ready"); }},
  exit() {{ console.log("probe:exit"); }},
}};
"##
        ),
    )
    .expect("write tool init.js");
}

fn paths_with_tool(temp: &TempDir, tool: &Path) -> Paths {
    let mut paths = temp.paths();
    paths.tool = Some(tool.to_path_buf());
    paths
}

#[test]
fn default_root_scene_nodes_order_world_reference_and_empty_view() {
    let temp = TempDir::new("scene-default");
    let paths = temp.paths();
    fs::write(&paths.config, "{}\n").unwrap();
    let state = State::with_paths(paths);
    let scene = &state.root_scene;

    let root = scene.root_id();
    let camera = scene.camera_id();
    let background = scene.background_id();
    let grid = scene.grid_id();
    assert_eq!(
        (root, camera, background, grid),
        (NodeId(1), NodeId(2), NodeId(3), NodeId(4))
    );
    assert_eq!(scene.root_id(), root);
    assert_eq!(scene.world(), state.world.id());
    assert_eq!(scene.borrow().world(), state.world.id());
    assert_eq!(scene.order(), vec![root, camera, background, grid]);
    assert_eq!(scene.children(root), Some(vec![camera, background, grid]));
    assert_eq!(scene.parent(root), None);
    assert_eq!(scene.parent(camera), Some(root));
    assert_eq!(scene.parent(background), Some(root));
    assert_eq!(scene.parent(grid), Some(root));
    assert_eq!(scene.content_id(), None);
    assert!(state.content().is_none());
    assert!(scene.revision() >= 1);

    assert_eq!(
        scene.borrow().render_nodes().len(),
        2,
        "default renderable nodes are background then grid"
    );
    let render_nodes = scene.borrow().render_nodes();
    assert!(matches!(render_nodes[0], RenderNode::Background { .. }));
    assert!(matches!(render_nodes[1], RenderNode::Grid { .. }));

    let root_snap = scene.node(root).expect("root snapshot");
    assert_eq!(root_snap.kind, NodeKind::RootScene);
    assert_eq!(root_snap.key, ROOT_NODE_KEY);
    assert_eq!(root_snap.parent, None);
    assert_eq!(root_snap.state, NodeStateSnapshot::RootScene);
    assert!(root_snap.lifecycle.entered && root_snap.lifecycle.ready);
    assert_eq!(root_snap.bounds, None);

    let camera_snap = scene.node(camera).expect("camera snapshot");
    assert_eq!(camera_snap.kind, NodeKind::Camera);
    assert_eq!(camera_snap.key, CAMERA_NODE_KEY);
    assert_eq!(camera_snap.parent, Some(root));
    assert_eq!(camera_snap.state, NodeStateSnapshot::Camera);
    assert!(camera_snap.lifecycle.entered && camera_snap.lifecycle.ready);

    let background_snap = scene.node(background).expect("background snapshot");
    assert_eq!(background_snap.kind, NodeKind::Background);
    assert_eq!(background_snap.key, BACKGROUND_NODE_KEY);
    assert_eq!(background_snap.key, BACKGROUND_KEY);
    assert_eq!(background_snap.parent, Some(root));
    assert_eq!(
        background_snap.state,
        NodeStateSnapshot::Background { color: None }
    );
    assert!(background_snap.lifecycle.entered && background_snap.lifecycle.ready);
    assert_eq!(background_snap.bounds, None);

    let grid_snap = scene.node(grid).expect("grid snapshot");
    assert_eq!(grid_snap.kind, NodeKind::Grid);
    assert_eq!(grid_snap.key, GRID_NODE_KEY);
    assert_eq!(grid_snap.key, GRID_KEY);
    assert_eq!(grid_snap.parent, Some(root));
    assert_eq!(
        grid_snap.state,
        NodeStateSnapshot::Grid {
            visible: true,
            minor_color: None,
            major_color: None,
        }
    );
    assert!(grid_snap.lifecycle.entered && grid_snap.lifecycle.ready);

    // Default construction runs enter top-down and ready bottom-up (reverse pre-order).
    assert_eq!(
        trace_triples(scene),
        vec![
            (root, NodeKind::RootScene, LifecyclePhase::Enter),
            (camera, NodeKind::Camera, LifecyclePhase::Enter),
            (background, NodeKind::Background, LifecyclePhase::Enter),
            (grid, NodeKind::Grid, LifecyclePhase::Enter),
            (grid, NodeKind::Grid, LifecyclePhase::Ready),
            (background, NodeKind::Background, LifecyclePhase::Ready),
            (camera, NodeKind::Camera, LifecyclePhase::Ready),
            (root, NodeKind::RootScene, LifecyclePhase::Ready),
        ]
    );
    scene.clear_lifecycle_trace();
    assert!(scene.lifecycle_trace().is_empty());

    // Snapshot JSON carries ids/kinds/keys/parents/children/lifecycle/bounds/state.
    let snapshot = scene.snapshot();
    assert_eq!(snapshot.world, state.world.id());
    assert_eq!(snapshot.root, root);
    assert_eq!(snapshot.revision, scene.revision());
    assert_eq!(snapshot.nodes.len(), 4);
    let json = snapshot.to_json();
    assert_eq!(json["world"], 1);
    assert_eq!(json["root"], root.0);
    assert_eq!(json["revision"], scene.revision());
    assert_eq!(json["nodes"][0]["key"], ROOT_NODE_KEY);
    assert_eq!(json["nodes"][1]["kind"], "camera");
    assert_eq!(json["nodes"][2]["key"], BACKGROUND_NODE_KEY);
    assert_eq!(json["nodes"][2]["parent"], root.0);
    assert_eq!(json["nodes"][2]["children"], serde_json::json!([]));
    assert_eq!(json["nodes"][2]["bounds"], serde_json::Value::Null);
    assert_eq!(json["nodes"][2]["lifecycle"]["entered"], true);
    assert_eq!(json["nodes"][2]["lifecycle"]["ready"], true);
    assert_eq!(json["nodes"][2]["state"]["kind"], "background");
    assert_eq!(json["nodes"][2]["state"]["color"], serde_json::Value::Null);
    assert_eq!(json["nodes"][3]["state"]["kind"], "grid");
    assert_eq!(json["nodes"][3]["state"]["visible"], true);
    assert_eq!(
        json["nodes"][3]["state"]["minorColor"],
        serde_json::Value::Null
    );

    // Empty workspace renders only the default three viewport/background/grid elements.
    let mut rt = runtime(state);
    rt.frame(0.0);
    assert_eq!(
        keys(&rt),
        vec![
            VIEWPORT_KEY.to_owned(),
            BACKGROUND_KEY.to_owned(),
            GRID_KEY.to_owned()
        ]
    );
    assert!(rt.state.content().is_none());
    assert!(rt.state.logs().is_empty());
}

#[test]
fn tree_lifecycle_attach_ready_detach_reorder_reparent_and_errors() {
    let temp = TempDir::new("scene-lifecycle");
    let paths = temp.paths();
    fs::write(&paths.config, "{}\n").unwrap();
    let state = State::with_paths(paths);
    let scene = state.root_scene.clone();
    let root = scene.root_id();
    let background = scene.background_id();
    let grid = scene.grid_id();
    scene.clear_lifecycle_trace();

    // Attach a parent + child subtree: enter pre-order, then ready reverse pre-order.
    let parent_bounds = Rect::new(10.0, 20.0, 30.0, 40.0);
    let child_bounds = Rect::new(-5.0, 6.0, 7.0, 8.0);
    let parent = scene
        .attach(
            root,
            NodeSpec::new(NodeState::Controller(ControllerState {
                owner_content: None,
                label: Some("parent".to_owned()),
            }))
            .with_key("test.parent")
            .with_bounds(parent_bounds)
            .with_child(controller_spec("test.child", None).with_bounds(child_bounds)),
        )
        .expect("attach subtree");
    let child = scene.children(parent).expect("parent children")[0];
    assert_eq!(scene.parent(parent), Some(root));
    assert_eq!(scene.parent(child), Some(parent));
    assert_eq!(scene.bounds(parent).unwrap(), Some(parent_bounds));
    assert_eq!(scene.bounds(child).unwrap(), Some(child_bounds));
    assert_eq!(
        trace_triples(&scene),
        vec![
            (parent, NodeKind::Controller, LifecyclePhase::Enter),
            (child, NodeKind::Controller, LifecyclePhase::Enter),
            (child, NodeKind::Controller, LifecyclePhase::Ready),
            (parent, NodeKind::Controller, LifecyclePhase::Ready),
        ]
    );
    assert_eq!(
        scene.node(parent).unwrap().state,
        NodeStateSnapshot::Controller {
            owner_content: None,
            label: Some("parent".to_owned()),
        }
    );

    // Attaching under an already-ready parent enters/readies only the new subtree.
    scene.clear_lifecycle_trace();
    let leaf = scene
        .attach(parent, controller_spec("test.leaf", None))
        .expect("attach under ready parent");
    assert_eq!(
        trace_triples(&scene),
        vec![
            (leaf, NodeKind::Controller, LifecyclePhase::Enter),
            (leaf, NodeKind::Controller, LifecyclePhase::Ready),
        ]
    );
    assert!(scene.node(parent).unwrap().lifecycle.ready);

    // Auto-generated unique key for keyless nodes.
    let keyless = scene
        .attach(root, NodeSpec::new(NodeState::background()))
        .expect("attach keyless background");
    assert_eq!(
        scene.node(keyless).unwrap().key,
        generated_node_key(keyless)
    );

    // Detach exits the whole subtree bottom-up (reverse pre-order), then removes it.
    scene.clear_lifecycle_trace();
    scene.detach(parent).expect("detach subtree");
    let exit_order: Vec<NodeId> = scene
        .lifecycle_trace()
        .into_iter()
        .filter(|event| event.phase == LifecyclePhase::Exit)
        .map(|event| event.node)
        .collect();
    assert_eq!(exit_order, vec![leaf, child, parent]);
    assert!(scene.node(parent).is_none());
    assert!(scene.node(child).is_none());
    assert!(scene.node(leaf).is_none());
    assert!(!scene.children(root).unwrap().contains(&parent));

    // Root and missing node operations are rejected without mutation.
    let revision = scene.revision();
    assert_eq!(scene.detach(root), Err(SceneError::CannotDetachRoot));
    assert_eq!(
        scene.detach(NodeId(9999)),
        Err(SceneError::MissingNode(NodeId(9999)))
    );
    assert_eq!(
        scene.reparent(root, background),
        Err(SceneError::CannotReparentRoot)
    );
    assert_eq!(scene.revision(), revision);

    // Reorder changes sibling order without lifecycle transitions; out-of-range index clamps.
    let extra_grid = scene
        .attach(
            root,
            NodeSpec::new(NodeState::grid()).with_key("test.grid2"),
        )
        .expect("attach extra grid");
    scene.clear_lifecycle_trace();
    let revision = scene.revision();
    scene
        .reorder(root, extra_grid, 0)
        .expect("reorder to front");
    assert!(scene.lifecycle_trace().is_empty());
    assert!(scene.revision() > revision);
    assert_eq!(scene.children(root).unwrap().first(), Some(&extra_grid));
    scene.reorder(root, extra_grid, 999).expect("clamp index");
    assert_eq!(scene.children(root).unwrap().last(), Some(&extra_grid));
    assert!(scene.lifecycle_trace().is_empty());
    assert_eq!(
        scene.reorder(root, NodeId(9999), 0),
        Err(SceneError::MissingNode(NodeId(9999)))
    );
    assert_eq!(
        scene.reorder(grid, extra_grid, 0),
        Err(SceneError::NotChild {
            parent: grid,
            child: extra_grid,
        })
    );
    assert_eq!(
        scene.reorder(NodeId(9999), grid, 0),
        Err(SceneError::MissingNode(NodeId(9999)))
    );
    assert_eq!(
        scene.reorder(root, root, 0),
        Err(SceneError::NotChild {
            parent: root,
            child: root,
        })
    );

    // Reparent to a different parent exits the moved subtree bottom-up, preserves ids/state/
    // key/bounds, then enters/readies it under the new parent.
    let moved_bounds = Rect::new(1.0, 2.0, 3.0, 4.0);
    let moved = scene
        .attach(
            root,
            NodeSpec::new(NodeState::controller(None))
                .with_key("test.moved")
                .with_bounds(moved_bounds)
                .with_child(controller_spec("test.moved.child", None)),
        )
        .expect("attach moved subtree");
    let moved_child = scene.children(moved).unwrap()[0];
    scene.clear_lifecycle_trace();
    scene.reparent(moved, background).expect("reparent");
    assert_eq!(
        trace_triples(&scene),
        vec![
            (moved_child, NodeKind::Controller, LifecyclePhase::Exit),
            (moved, NodeKind::Controller, LifecyclePhase::Exit),
            (moved, NodeKind::Controller, LifecyclePhase::Enter),
            (moved_child, NodeKind::Controller, LifecyclePhase::Enter),
            (moved_child, NodeKind::Controller, LifecyclePhase::Ready),
            (moved, NodeKind::Controller, LifecyclePhase::Ready),
        ]
    );
    assert_eq!(scene.parent(moved), Some(background));
    assert_eq!(scene.children(background).unwrap(), vec![moved]);
    assert_eq!(scene.parent(moved_child), Some(moved));
    assert_eq!(scene.children(moved).unwrap(), vec![moved_child]);
    let moved_snapshot = scene.node(moved).unwrap();
    assert_eq!(moved_snapshot.key, "test.moved");
    assert_eq!(moved_snapshot.bounds, Some(moved_bounds));
    assert!(moved_snapshot.lifecycle.entered && moved_snapshot.lifecycle.ready);
    assert!(!scene.children(root).unwrap().contains(&moved));

    // Same-parent reparent is a lifecycle-free no-op.
    scene.clear_lifecycle_trace();
    let order_before = scene.children(background).unwrap();
    scene
        .reparent(moved, background)
        .expect("same-parent reparent");
    assert!(scene.lifecycle_trace().is_empty());
    assert_eq!(scene.children(background).unwrap(), order_before);

    // Cycles, missing nodes, duplicate keys, and invalid bounds are rejected.
    let grandchild = scene
        .attach(moved_child, controller_spec("test.moved.grandchild", None))
        .unwrap();
    let revision = scene.revision();
    assert_eq!(
        scene.reparent(moved, moved_child),
        Err(SceneError::Cycle {
            node: moved,
            parent: moved_child,
        })
    );
    assert_eq!(
        scene.reparent(moved, grandchild),
        Err(SceneError::Cycle {
            node: moved,
            parent: grandchild,
        })
    );
    assert_eq!(
        scene.reparent(NodeId(9999), background),
        Err(SceneError::MissingNode(NodeId(9999)))
    );
    assert_eq!(
        scene.reparent(moved, NodeId(9999)),
        Err(SceneError::MissingNode(NodeId(9999)))
    );
    assert_eq!(
        scene.attach(root, controller_spec("test.moved", None)),
        Err(SceneError::DuplicateKey("test.moved".to_owned()))
    );
    assert_eq!(
        scene.set_bounds(moved, Some(Rect::new(0.0, 0.0, -1.0, 2.0))),
        Err(SceneError::InvalidBounds)
    );
    assert_eq!(scene.revision(), revision);
    assert_eq!(scene.bounds(moved).unwrap(), Some(moved_bounds));
}

#[test]
fn tree_order_rendering_reorder_reparent_added_nodes_and_state_overrides() {
    let temp = TempDir::new("scene-render-order");
    let paths = temp.paths();
    fs::write(&paths.config, "{}\n").unwrap();
    let state = State::with_paths(paths);
    let scene = state.root_scene.clone();
    let root = scene.root_id();
    let background = scene.background_id();
    let grid = scene.grid_id();
    let mut rt = runtime(state);
    rt.frame(0.0);
    assert_eq!(
        keys(&rt),
        vec![
            VIEWPORT_KEY.to_owned(),
            BACKGROUND_KEY.to_owned(),
            GRID_KEY.to_owned()
        ]
    );

    // A newly attached Background renders in tree order with a unique generated key.
    let extra_background = scene
        .attach(root, NodeSpec::new(NodeState::background()))
        .expect("attach background");
    let extra_key = generated_node_key(extra_background);
    rt.frame(1.0 / 60.0);
    let extra_index = key_index(&rt, &extra_key);
    assert!(key_index(&rt, BACKGROUND_KEY) < key_index(&rt, GRID_KEY));
    assert!(key_index(&rt, GRID_KEY) < extra_index);

    // Reparenting that node under the default Background places it between background and grid
    // in pre-order rendering (no hardcoded layer slots).
    scene.reparent(extra_background, background).unwrap();
    rt.frame(1.0 / 60.0);
    assert!(key_index(&rt, BACKGROUND_KEY) < key_index(&rt, &extra_key));
    assert!(key_index(&rt, &extra_key) < key_index(&rt, GRID_KEY));

    // Reordering root children changes rendered order immediately.
    scene.reorder(root, grid, 0).unwrap();
    rt.frame(1.0 / 60.0);
    assert!(key_index(&rt, GRID_KEY) < key_index(&rt, BACKGROUND_KEY));
    assert!(key_index(&rt, BACKGROUND_KEY) < key_index(&rt, &extra_key));
    scene.reorder(root, grid, 2).unwrap();
    rt.frame(1.0 / 60.0);
    assert!(key_index(&rt, BACKGROUND_KEY) < key_index(&rt, &extra_key));
    assert!(key_index(&rt, &extra_key) < key_index(&rt, GRID_KEY));

    // Background color override via a controller child under Background reflects in the view.
    let bg_controller = scene
        .attach(background, controller_spec("test.bg.ctrl", None))
        .expect("attach background controller");
    let override_color = Color {
        r: 0.123,
        g: 0.456,
        b: 0.789,
        a: 1.0,
    };
    assert!(
        scene
            .apply_controller_command(
                bg_controller,
                ControllerCommand::SetColor([0.123, 0.456, 0.789, 1.0])
            )
            .unwrap()
    );
    rt.frame(1.0 / 60.0);
    let background_element = rt
        .elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some(BACKGROUND_KEY))
        .expect("background element");
    assert_eq!(background_element.fill, override_color);
    assert!(
        scene
            .apply_controller_command(bg_controller, ControllerCommand::ClearColor)
            .unwrap()
    );
    rt.frame(1.0 / 60.0);
    let theme = rune::tok::theme(true);
    let background_element = rt
        .elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some(BACKGROUND_KEY))
        .expect("background element");
    assert_eq!(background_element.fill, theme.bg);

    // Grid visibility hides the rendered element but keeps the node in the tree; overrides
    // resolve through the node state and `grid_colors`.
    let grid_controller = scene
        .attach(grid, controller_spec("test.grid.ctrl", None))
        .expect("attach grid controller");
    assert!(
        scene
            .apply_controller_command(grid_controller, ControllerCommand::SetVisible(false))
            .unwrap()
    );
    rt.frame(1.0 / 60.0);
    assert!(!keys(&rt).iter().any(|key| key == GRID_KEY));
    assert_eq!(
        scene.node(grid).unwrap().state,
        NodeStateSnapshot::Grid {
            visible: false,
            minor_color: None,
            major_color: None,
        }
    );
    assert!(
        scene
            .apply_controller_command(grid_controller, ControllerCommand::SetVisible(true))
            .unwrap()
    );
    rt.frame(1.0 / 60.0);
    assert!(keys(&rt).iter().any(|key| key == GRID_KEY));
    assert!(
        scene
            .apply_controller_command(
                grid_controller,
                ControllerCommand::SetColors {
                    minor: [0.11, 0.22, 0.33, 0.44],
                    major: [0.55, 0.66, 0.77, 0.88],
                },
            )
            .unwrap()
    );
    let grid_snapshot = scene.node(grid).unwrap();
    let NodeStateSnapshot::Grid {
        visible,
        minor_color,
        major_color,
    } = grid_snapshot.state
    else {
        panic!("grid state snapshot expected");
    };
    let resolved_state = GridState {
        visible,
        minor_color,
        major_color,
    };
    let (minor, major) = grid_colors(&resolved_state, &theme);
    assert_eq!(
        minor,
        Color {
            r: 0.11,
            g: 0.22,
            b: 0.33,
            a: 0.44,
        }
    );
    assert_eq!(
        major,
        Color {
            r: 0.55,
            g: 0.66,
            b: 0.77,
            a: 0.88,
        }
    );
    let (default_minor, default_major) = grid_colors(&GridState::default(), &theme);
    assert_eq!(default_minor, theme.separator);
    assert_eq!(default_major, theme.control_off);
    assert!(
        scene
            .apply_controller_command(grid_controller, ControllerCommand::ClearColors)
            .unwrap()
    );
    assert_eq!(
        scene.node(grid).unwrap().state,
        NodeStateSnapshot::Grid {
            visible: true,
            minor_color: None,
            major_color: None,
        }
    );
}

#[test]
fn controller_parent_commands_validate_and_only_mutate_matching_parent() {
    let temp = TempDir::new("scene-controller-cmds");
    let paths = temp.paths();
    fs::write(&paths.config, "{}\n").unwrap();
    let state = State::with_paths(paths);
    let scene = state.root_scene.clone();
    let root = scene.root_id();
    let background = scene.background_id();
    let grid = scene.grid_id();
    let camera = scene.camera_id();

    let bg_controller = scene
        .attach(background, controller_spec("test.bg.ctrl", None))
        .unwrap();
    let grid_controller = scene
        .attach(grid, controller_spec("test.grid.ctrl", None))
        .unwrap();
    let root_controller = scene
        .attach(root, controller_spec("test.root.ctrl", None))
        .unwrap();
    let camera_controller = scene
        .attach(camera, controller_spec("test.camera.ctrl", None))
        .unwrap();

    let bg_color = [0.1_f32, 0.2, 0.3, 0.4];
    let revision = scene.revision();
    assert!(
        scene
            .apply_controller_command(bg_controller, ControllerCommand::SetColor(bg_color))
            .unwrap()
    );
    assert!(scene.revision() > revision);
    assert_eq!(
        scene.node(background).unwrap().state,
        NodeStateSnapshot::Background {
            color: Some(Color {
                r: 0.1,
                g: 0.2,
                b: 0.3,
                a: 0.4,
            }),
        }
    );
    let revision = scene.revision();
    assert!(
        !scene
            .apply_controller_command(bg_controller, ControllerCommand::SetColor(bg_color))
            .unwrap()
    );
    assert_eq!(scene.revision(), revision);

    // Non-finite payloads and wrong parent kinds/categories are rejected without mutation.
    for bad in [
        [f32::NAN, 0.0, 0.0, 1.0],
        [0.0, f32::INFINITY, 0.0, 1.0],
        [0.0, 0.0, 0.0, f32::NAN],
    ] {
        let revision = scene.revision();
        assert_eq!(
            scene.apply_controller_command(bg_controller, ControllerCommand::SetColor(bad)),
            Err(SceneError::InvalidColor)
        );
        assert_eq!(scene.revision(), revision);
        assert_eq!(
            scene.node(background).unwrap().state,
            NodeStateSnapshot::Background {
                color: Some(Color {
                    r: 0.1,
                    g: 0.2,
                    b: 0.3,
                    a: 0.4,
                }),
            }
        );
    }
    let revision = scene.revision();
    assert_eq!(
        scene.apply_controller_command(bg_controller, ControllerCommand::SetVisible(false)),
        Err(SceneError::WrongParentKind {
            controller: bg_controller,
            parent: Some(background),
            actual: Some(NodeKind::Background),
            expected: NodeKind::Grid,
        })
    );
    assert_eq!(
        scene.apply_controller_command(grid_controller, ControllerCommand::SetColor(bg_color)),
        Err(SceneError::WrongParentKind {
            controller: grid_controller,
            parent: Some(grid),
            actual: Some(NodeKind::Grid),
            expected: NodeKind::Background,
        })
    );
    assert_eq!(
        scene.apply_controller_command(root_controller, ControllerCommand::ClearColor),
        Err(SceneError::WrongParentKind {
            controller: root_controller,
            parent: Some(root),
            actual: Some(NodeKind::RootScene),
            expected: NodeKind::Background,
        })
    );
    assert_eq!(
        scene.apply_controller_command(camera_controller, ControllerCommand::SetVisible(true)),
        Err(SceneError::WrongParentKind {
            controller: camera_controller,
            parent: Some(camera),
            actual: Some(NodeKind::Camera),
            expected: NodeKind::Grid,
        })
    );
    assert_eq!(
        scene.apply_controller_command(background, ControllerCommand::ClearColor),
        Err(SceneError::NotController(background))
    );
    assert_eq!(
        scene.apply_controller_command(grid, ControllerCommand::SetVisible(true)),
        Err(SceneError::NotController(grid))
    );
    assert_eq!(
        scene.apply_controller_command(NodeId(9999), ControllerCommand::ClearColor),
        Err(SceneError::MissingNode(NodeId(9999)))
    );
    assert_eq!(scene.revision(), revision);
    assert_eq!(
        scene.node(background).unwrap().state,
        NodeStateSnapshot::Background {
            color: Some(Color {
                r: 0.1,
                g: 0.2,
                b: 0.3,
                a: 0.4,
            }),
        }
    );

    assert!(
        scene
            .apply_controller_command(bg_controller, ControllerCommand::ClearColor)
            .unwrap()
    );
    assert_eq!(
        scene.node(background).unwrap().state,
        NodeStateSnapshot::Background { color: None }
    );
    assert!(
        !scene
            .apply_controller_command(bg_controller, ControllerCommand::ClearColor)
            .unwrap()
    );

    // Grid commands: setVisible, setColors (minor+major), clearColors.
    assert!(
        scene
            .apply_controller_command(grid_controller, ControllerCommand::SetVisible(false))
            .unwrap()
    );
    assert!(
        !scene
            .apply_controller_command(grid_controller, ControllerCommand::SetVisible(false))
            .unwrap()
    );
    assert_eq!(
        scene.node(grid).unwrap().state,
        NodeStateSnapshot::Grid {
            visible: false,
            minor_color: None,
            major_color: None,
        }
    );
    let minor = [0.2_f32, 0.3, 0.4, 0.5];
    let major = [0.6_f32, 0.7, 0.8, 0.9];
    assert!(
        scene
            .apply_controller_command(
                grid_controller,
                ControllerCommand::SetColors { minor, major }
            )
            .unwrap()
    );
    assert!(
        !scene
            .apply_controller_command(
                grid_controller,
                ControllerCommand::SetColors { minor, major }
            )
            .unwrap()
    );
    assert_eq!(
        scene.node(grid).unwrap().state,
        NodeStateSnapshot::Grid {
            visible: false,
            minor_color: Some(Color {
                r: 0.2,
                g: 0.3,
                b: 0.4,
                a: 0.5,
            }),
            major_color: Some(Color {
                r: 0.6,
                g: 0.7,
                b: 0.8,
                a: 0.9,
            }),
        }
    );
    let revision = scene.revision();
    assert_eq!(
        scene.apply_controller_command(
            grid_controller,
            ControllerCommand::SetColors {
                minor: [f32::NAN, 0.0, 0.0, 1.0],
                major,
            }
        ),
        Err(SceneError::InvalidColor)
    );
    assert_eq!(
        scene.apply_controller_command(
            grid_controller,
            ControllerCommand::SetColors {
                minor,
                major: [0.0, 0.0, 0.0, f32::INFINITY],
            }
        ),
        Err(SceneError::InvalidColor)
    );
    assert_eq!(scene.revision(), revision);
    assert!(
        scene
            .apply_controller_command(grid_controller, ControllerCommand::ClearColors)
            .unwrap()
    );
    assert!(
        !scene
            .apply_controller_command(grid_controller, ControllerCommand::ClearColors)
            .unwrap()
    );
    assert_eq!(
        scene.node(grid).unwrap().state,
        NodeStateSnapshot::Grid {
            visible: false,
            minor_color: None,
            major_color: None,
        }
    );
    assert!(
        scene
            .apply_controller_command(grid_controller, ControllerCommand::SetVisible(true))
            .unwrap()
    );
    assert_eq!(
        scene.node(grid).unwrap().state,
        NodeStateSnapshot::Grid {
            visible: true,
            minor_color: None,
            major_color: None,
        }
    );
}

#[test]
fn bounds_snapshot_json_and_scene_revision_invalidation() {
    let temp = TempDir::new("scene-bounds-revision");
    let paths = temp.paths();
    fs::write(&paths.config, "{}\n").unwrap();
    let state = State::with_paths(paths);
    let scene = state.root_scene.clone();
    let grid = scene.grid_id();
    let background = scene.background_id();

    assert_eq!(scene.bounds(grid).unwrap(), None);
    assert_eq!(
        scene.bounds(NodeId(9999)),
        Err(SceneError::MissingNode(NodeId(9999)))
    );
    let bounds = Rect::new(-10.5, 20.25, 100.0, 50.5);
    let revision = scene.revision();
    scene.set_bounds(grid, Some(bounds)).expect("set bounds");
    assert!(scene.revision() > revision);
    assert_eq!(scene.bounds(grid).unwrap(), Some(bounds));
    let snapshot = scene.node(grid).unwrap();
    assert_eq!(snapshot.bounds, Some(bounds));
    let json = snapshot.to_json();
    assert_eq!(json["bounds"]["x"], -10.5);
    assert_eq!(json["bounds"]["y"], 20.25);
    assert_eq!(json["bounds"]["width"], 100.0);
    assert_eq!(json["bounds"]["height"], 50.5);

    let revision = scene.revision();
    assert_eq!(
        scene.set_bounds(grid, Some(Rect::new(0.0, 0.0, -1.0, 1.0))),
        Err(SceneError::InvalidBounds)
    );
    assert_eq!(
        scene.set_bounds(grid, Some(Rect::new(0.0, 0.0, 1.0, f32::NAN))),
        Err(SceneError::InvalidBounds)
    );
    assert_eq!(scene.revision(), revision);
    assert_eq!(scene.bounds(grid).unwrap(), Some(bounds));

    scene.set_bounds(grid, None).expect("clear bounds");
    assert_eq!(scene.bounds(grid).unwrap(), None);
    assert_eq!(
        scene.node(grid).unwrap().to_json()["bounds"],
        serde_json::Value::Null
    );

    // Bounds on a native node are visible in the full scene snapshot JSON.
    let bg_bounds = Rect::new(1.0, 2.0, 3.0, 4.0);
    scene.set_bounds(background, Some(bg_bounds)).unwrap();
    let scene_json = scene.snapshot().to_json();
    let background_json = scene_json["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|node| node["id"] == background.0)
        .expect("background node json");
    assert_eq!(background_json["bounds"]["width"], 3.0);

    // Scene revision changes invalidate State::poll once and then clear.
    let mut rt = runtime(state);
    rt.frame(0.0);
    let mut tx = Tx::default();
    assert!(!poll(&mut rt.state, 0.0, &mut tx));
    scene
        .set_bounds(grid, Some(Rect::new(5.0, 6.0, 7.0, 8.0)))
        .unwrap();
    assert!(poll(&mut rt.state, 1.0 / 60.0, &mut tx));
    assert!(!poll(&mut rt.state, 2.0 / 60.0, &mut tx));
}

#[test]
fn controller_lifecycle_and_poll_events_queue_and_native_poll_is_noop() {
    let temp = TempDir::new("scene-controller-events");
    let paths = temp.paths();
    fs::write(&paths.config, "{}\n").unwrap();
    let state = State::with_paths(paths);
    let scene = state.root_scene.clone();
    let root = scene.root_id();
    let owner_content = NodeId(77);

    let mut tx = Tx::default();
    assert!(!scene.poll(0.0, &mut tx), "native-only poll is a no-op");
    assert!(scene.controller_events().is_empty());

    let parent = scene
        .attach(
            root,
            controller_spec("test.event.parent", Some(owner_content))
                .with_child(controller_spec("test.event.child", Some(owner_content))),
        )
        .unwrap();
    let child = scene.children(parent).unwrap()[0];
    let attach_events = scene.take_controller_events();
    let phases: Vec<(NodeId, LifecyclePhase)> = attach_events
        .iter()
        .map(|event| (event.controller, event.phase))
        .collect();
    assert_eq!(
        phases,
        vec![
            (parent, LifecyclePhase::Enter),
            (child, LifecyclePhase::Enter),
            (child, LifecyclePhase::Ready),
            (parent, LifecyclePhase::Ready),
        ]
    );
    for event in &attach_events {
        assert_eq!(event.owner_content, Some(owner_content));
        assert_eq!(event.snapshot.id, event.controller);
        assert_eq!(event.snapshot.kind, NodeKind::Controller);
    }
    assert!(scene.controller_events().is_empty());

    // Per-frame poll queues controller poll events in tree order (no VM involved).
    assert!(!scene.poll(0.0, &mut tx));
    let poll_events = scene.take_controller_events();
    let phases: Vec<(NodeId, LifecyclePhase)> = poll_events
        .iter()
        .map(|event| (event.controller, event.phase))
        .collect();
    assert_eq!(
        phases,
        vec![
            (parent, LifecyclePhase::Poll),
            (child, LifecyclePhase::Poll),
        ]
    );
    for event in &poll_events {
        assert_eq!(event.owner_content, Some(owner_content));
        assert!(event.snapshot.lifecycle.entered && event.snapshot.lifecycle.ready);
    }
    assert!(!scene.poll(0.0, &mut tx));
    let _ = scene.take_controller_events();

    // Detach emits bottom-up exit controller events and removes the nodes.
    scene.detach(parent).unwrap();
    let exit_events = scene.take_controller_events();
    let phases: Vec<(NodeId, LifecyclePhase)> = exit_events
        .iter()
        .map(|event| (event.controller, event.phase))
        .collect();
    assert_eq!(
        phases,
        vec![
            (child, LifecyclePhase::Exit),
            (parent, LifecyclePhase::Exit),
        ]
    );
}

#[test]
fn content_node_mount_hot_reload_cleanup_unmount_and_remount() {
    let temp = TempDir::new("scene-content");
    let tool = temp.path().join("tool");
    write_tool_script(&tool, "v1");
    let paths = paths_with_tool(&temp, &tool);
    fs::write(&paths.config, "{}\n").unwrap();
    let mut state = State::with_paths(paths);
    let scene = state.root_scene.clone();
    let root = scene.root_id();
    let camera = scene.camera_id();
    let background = scene.background_id();
    let grid = scene.grid_id();

    // Content mounts as a real Content node after the defaults.
    let content_id = scene.content_id().expect("content node id");
    let content_node = scene.node(content_id).expect("content node");
    assert_eq!(content_node.kind, NodeKind::Content);
    assert_eq!(content_node.key, CONTENT_NODE_KEY);
    assert_eq!(content_node.key, CONTENT_KEY);
    assert_eq!(content_node.parent, Some(root));
    assert!(content_node.lifecycle.entered && content_node.lifecycle.ready);
    assert_eq!(
        content_node.state,
        NodeStateSnapshot::Content {
            source_dir: tool.clone(),
            owner_node: content_id,
        }
    );
    assert_eq!(
        scene.order(),
        vec![root, camera, background, grid, content_id]
    );
    assert_eq!(
        scene.children(root).unwrap(),
        vec![camera, background, grid, content_id]
    );
    let content = state.content().expect("mounted content");
    assert_eq!(content.owner_node_id(), content_id);
    assert_eq!(content.reload_count(), 0);
    assert_eq!(log_count(&state, "probe:enter"), 1);
    assert_eq!(log_count(&state, "probe:ready"), 1);
    assert_eq!(log_count(&state, "probe:exit"), 0);
    let trace = scene.lifecycle_trace();
    assert_eq!(
        trace[trace.len() - 2..],
        [
            hippocompass_host::scene::LifecycleEvent {
                node: content_id,
                kind: NodeKind::Content,
                phase: LifecyclePhase::Enter,
            },
            hippocompass_host::scene::LifecycleEvent {
                node: content_id,
                kind: NodeKind::Content,
                phase: LifecyclePhase::Ready,
            },
        ]
    );
    scene.clear_lifecycle_trace();

    // Owned controllers under Background/Grid plus an unowned controller.
    let owned_bg = scene
        .attach(
            background,
            controller_spec("test.owned.bg", Some(content_id)),
        )
        .unwrap();
    let owned_grid = scene
        .attach(grid, controller_spec("test.owned.grid", Some(content_id)))
        .unwrap();
    let unowned = scene
        .attach(root, controller_spec("test.unowned", None))
        .unwrap();
    let content_child = scene
        .attach(content_id, controller_spec("test.content.child", None))
        .unwrap();
    let _ = scene.take_controller_events();
    scene.clear_lifecycle_trace();
    let revision_before_reload = scene.revision();
    let mut tx = Tx::default();

    // Successful hot reload keeps RootScene/native/content node ids and removes owned
    // controllers (bottom-up exit) before rerunning content enter/ready.
    write_tool_script(&tool, "v2");
    assert!(poll(&mut state, 0.25, &mut tx));
    assert_eq!(scene.root_id(), root);
    assert_eq!(scene.camera_id(), camera);
    assert_eq!(scene.background_id(), background);
    assert_eq!(scene.grid_id(), grid);
    assert_eq!(scene.content_id(), Some(content_id));
    assert_eq!(scene.parent(content_id), Some(root));
    assert!(scene.revision() > revision_before_reload);
    assert!(scene.node(owned_bg).is_none());
    assert!(scene.node(owned_grid).is_none());
    assert!(scene.node(content_child).is_none());
    assert!(scene.node(unowned).is_some());
    assert_eq!(scene.children(background).unwrap(), vec![]);
    assert_eq!(scene.children(grid).unwrap(), vec![]);
    assert_eq!(scene.children(content_id).unwrap(), vec![]);
    assert_eq!(log_count(&state, "probe:enter"), 2);
    assert_eq!(log_count(&state, "probe:ready"), 2);
    assert_eq!(log_count(&state, "probe:exit"), 0);
    let content = state.content().unwrap();
    assert_eq!(content.reload_count(), 1);
    assert_eq!(content.query("label", []).unwrap().as_str(), Some("v2"));
    let trace_exit_ids: Vec<NodeId> = scene
        .lifecycle_trace()
        .into_iter()
        .filter(|event| event.phase == LifecyclePhase::Exit && event.kind == NodeKind::Controller)
        .map(|event| event.node)
        .collect();
    assert_eq!(trace_exit_ids, vec![owned_grid, owned_bg, content_child]);
    assert!(
        scene.controller_events().is_empty(),
        "State::poll drains or purges queued controller events"
    );
    assert!(scene.node(content_id).unwrap().lifecycle.ready);
    assert!(
        !scene
            .lifecycle_trace()
            .iter()
            .any(|event| event.node == content_id && event.phase == LifecyclePhase::Exit),
        "content node itself does not exit on hot reload"
    );

    // Failed reload keeps the last-good VM and controllers alive; fixing the source recovers.
    let owned_after = scene
        .attach(
            background,
            controller_spec("test.owned.after", Some(content_id)),
        )
        .unwrap();
    let failed_content_child = scene
        .attach(
            content_id,
            controller_spec("test.content.failed.child", None),
        )
        .unwrap();
    let _ = scene.take_controller_events();
    fs::write(
        tool.join("init.js"),
        "module.exports = { render() { const = ; } };",
    )
    .unwrap();
    let _ = poll(&mut state, 0.50, &mut tx);
    assert!(
        state
            .logs()
            .iter()
            .any(|line| line.contains("content reload failed"))
    );
    assert_eq!(state.content().unwrap().reload_count(), 1);
    assert_eq!(
        state
            .content()
            .unwrap()
            .query("label", [])
            .unwrap()
            .as_str(),
        Some("v2")
    );
    assert!(scene.node(owned_after).is_some());
    assert!(scene.node(failed_content_child).is_some());
    assert_eq!(log_count(&state, "probe:enter"), 2);
    assert_eq!(log_count(&state, "probe:exit"), 0);
    assert_eq!(scene.content_id(), Some(content_id));

    write_tool_script(&tool, "v3");
    assert!(poll(&mut state, 0.75, &mut tx));
    assert!(scene.node(owned_after).is_none());
    assert!(scene.node(failed_content_child).is_none());
    assert_eq!(state.content().unwrap().reload_count(), 2);
    assert_eq!(
        state
            .content()
            .unwrap()
            .query("label", [])
            .unwrap()
            .as_str(),
        Some("v3")
    );
    assert_eq!(log_count(&state, "probe:enter"), 3);
    assert_eq!(log_count(&state, "probe:ready"), 3);
    assert_eq!(log_count(&state, "probe:exit"), 0);

    // Unmount removes owned controllers across the tree before content exit, leaves defaults
    // and unowned controllers intact, and exits once.
    let owned_unmount = scene
        .attach(
            grid,
            controller_spec("test.owned.unmount", Some(content_id)),
        )
        .unwrap();
    let _ = scene.take_controller_events();
    scene.clear_lifecycle_trace();
    assert!(state.unmount_content());
    assert!(scene.content_id().is_none());
    assert!(scene.node(content_id).is_none());
    assert!(scene.node(owned_unmount).is_none());
    assert!(scene.node(unowned).is_some());
    assert_eq!(scene.root_id(), root);
    assert_eq!(scene.camera_id(), camera);
    assert_eq!(scene.background_id(), background);
    assert_eq!(scene.grid_id(), grid);
    assert!(scene.node(camera).is_some());
    assert!(scene.node(background).is_some());
    assert!(scene.node(grid).is_some());
    assert_eq!(log_count(&state, "probe:exit"), 1);
    let trace = scene.lifecycle_trace();
    let owned_exit = trace
        .iter()
        .position(|event| event.node == owned_unmount && event.phase == LifecyclePhase::Exit)
        .expect("owned controller exit trace");
    let content_exit = trace
        .iter()
        .position(|event| event.node == content_id && event.phase == LifecyclePhase::Exit)
        .expect("content exit trace");
    assert!(
        owned_exit < content_exit,
        "owned controllers exit before content exit: {trace:?}"
    );
    assert!(state.content().is_none());

    // Remount creates a new Content node id while defaults stay intact.
    write_tool_script(&tool, "v4");
    assert!(state.mount_content(&tool));
    let new_content_id = scene.content_id().expect("remounted content id");
    assert_ne!(new_content_id, content_id);
    assert_eq!(scene.root_id(), root);
    assert_eq!(scene.camera_id(), camera);
    assert_eq!(scene.background_id(), background);
    assert_eq!(scene.grid_id(), grid);
    assert!(scene.node(unowned).is_some());
    assert_eq!(scene.parent(new_content_id), Some(root));
    assert_eq!(scene.node(new_content_id).unwrap().key, CONTENT_NODE_KEY);
    assert_eq!(state.content().unwrap().owner_node_id(), new_content_id);
    assert_eq!(log_count(&state, "probe:exit"), 1);
    assert_eq!(log_count(&state, "probe:enter"), 4);
    assert_eq!(log_count(&state, "probe:ready"), 4);

    // Explicit remount while mounted also replaces the Content node id.
    assert!(state.mount_content(&tool));
    let remounted_id = scene.content_id().expect("remounted content id");
    assert_ne!(remounted_id, new_content_id);
    assert!(scene.node(new_content_id).is_none());
    assert_eq!(scene.parent(remounted_id), Some(root));
    assert_eq!(log_count(&state, "probe:exit"), 2);
    assert_eq!(log_count(&state, "probe:enter"), 5);
    assert_eq!(log_count(&state, "probe:ready"), 5);
}

#[test]
fn content_node_reorder_and_reparent_drive_tree_order_rendering() {
    let temp = TempDir::new("scene-content-order");
    let tool = temp.path().join("tool");
    write_tool_script(&tool, "v1");
    let paths = paths_with_tool(&temp, &tool);
    fs::write(&paths.config, "{}\n").unwrap();
    let state = State::with_paths(paths);
    let scene = state.root_scene.clone();
    let root = scene.root_id();
    let background = scene.background_id();
    let content_id = scene.content_id().expect("content node");
    let mut rt = runtime(state);
    rt.frame(0.0);
    assert!(rt.presented("probe.box").is_some());
    assert!(key_index(&rt, BACKGROUND_KEY) < key_index(&rt, GRID_KEY));
    assert!(key_index(&rt, GRID_KEY) < key_index(&rt, CONTENT_KEY));

    // Reordering the Content node before the defaults moves its rendered wrapper in view order.
    scene.reorder(root, content_id, 0).unwrap();
    rt.frame(1.0 / 60.0);
    assert!(key_index(&rt, CONTENT_KEY) < key_index(&rt, BACKGROUND_KEY));
    assert!(key_index(&rt, BACKGROUND_KEY) < key_index(&rt, GRID_KEY));
    assert!(rt.presented("probe.box").is_some());

    // Reparenting Content under Background flattens pre-order after background and before grid.
    scene.reparent(content_id, background).unwrap();
    rt.frame(1.0 / 60.0);
    assert_eq!(scene.parent(content_id), Some(background));
    assert!(key_index(&rt, BACKGROUND_KEY) < key_index(&rt, CONTENT_KEY));
    assert!(key_index(&rt, CONTENT_KEY) < key_index(&rt, GRID_KEY));
    assert!(
        rt.presented("probe.box").is_some(),
        "content remains functional after reparent enter/ready"
    );

    // Reparent back to root restores the default background -> grid -> content order.
    scene.reparent(content_id, root).unwrap();
    rt.frame(1.0 / 60.0);
    assert_eq!(scene.parent(content_id), Some(root));
    assert!(key_index(&rt, BACKGROUND_KEY) < key_index(&rt, GRID_KEY));
    assert!(key_index(&rt, GRID_KEY) < key_index(&rt, CONTENT_KEY));
}

#[test]
fn error_card_reconcile_cleans_up_owned_controllers_after_reload() {
    let temp = TempDir::new("scene-card-reload");
    let tool = temp.path().join("tool");
    fs::create_dir_all(&tool).unwrap();
    fs::write(
        tool.join("init.js"),
        r#"
const config = require("@app/config");
if (!config.get() || config.get().allow !== true) {
  throw new Error("blocked until config");
}
const ui = require("@rune/ui");
module.exports = {
  render() {
    return ui.box({ key: "probe.card", w: 10, h: 10 }, [
      ui.text("ok", { key: "probe.ok" }),
    ]);
  },
  enter() { console.log("card:enter"); },
  ready() { console.log("card:ready"); },
  exit() { console.log("card:exit"); },
};
"#,
    )
    .unwrap();
    let paths = paths_with_tool(&temp, &tool);
    fs::write(&paths.config, "{\"allow\":false}\n").unwrap();
    let state = State::with_paths(paths.clone());
    let scene = state.root_scene.clone();
    let content_id = scene.content_id().expect("content node");
    let content_node = scene.node(content_id).expect("content node snapshot");
    assert_eq!(content_node.kind, NodeKind::Content);
    assert_eq!(content_node.key, CONTENT_NODE_KEY);
    assert!(content_node.lifecycle.entered && content_node.lifecycle.ready);
    let background = scene.background_id();
    assert!(state.content().unwrap().error().is_some());
    let owned = scene
        .attach(
            background,
            controller_spec("test.card.owned", Some(content_id)),
        )
        .unwrap();
    let _ = scene.take_controller_events();
    let mut rt = runtime(state);
    rt.frame(0.0);
    assert!(rt.presented("js-reload").is_some());
    assert_eq!(log_count(&rt.state, "card:enter"), 0);

    write_config(&paths.config, "{\"allow\":true}\n");
    rt.frame(0.25);
    let (x, y) = rt.find("js-reload").expect("reload button");
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);

    assert_eq!(scene.content_id(), Some(content_id));
    let content = rt.state.content().expect("content");
    assert!(content.error().is_none());
    assert_eq!(content.reload_count(), 1);
    assert_eq!(log_count(&rt.state, "card:enter"), 1);
    assert_eq!(log_count(&rt.state, "card:ready"), 1);
    assert_eq!(log_count(&rt.state, "card:exit"), 0);
    assert!(scene.node(owned).is_none());
    assert!(scene.node(content_id).unwrap().lifecycle.ready);
    assert!(
        scene
            .lifecycle_trace()
            .iter()
            .any(|event| event.node == owned && event.phase == LifecyclePhase::Exit)
    );
    assert!(scene.controller_events().is_empty());
    assert!(rt.presented("probe.ok").is_some());
}

#[test]
fn element_node_host_attach_snapshot_lifecycle_render_and_missing_owner_log() {
    let temp = TempDir::new("scene-element");
    let paths = temp.paths();
    fs::write(&paths.config, "{}\n").unwrap();
    let state = State::with_paths(paths);
    let scene = state.root_scene.clone();
    let root = scene.root_id();
    let mut rt = runtime(state);
    rt.frame(0.0);
    assert_eq!(
        keys(&rt),
        vec![
            VIEWPORT_KEY.to_owned(),
            BACKGROUND_KEY.to_owned(),
            GRID_KEY.to_owned()
        ]
    );
    assert!(
        scene
            .borrow()
            .render_nodes()
            .iter()
            .all(|node| !matches!(node, RenderNode::Element { .. }))
    );

    let owner_missing = NodeId(777);
    let bounds = Rect::new(10.0, 20.0, 30.0, 40.0);
    scene.clear_lifecycle_trace();
    let element = scene
        .attach(
            root,
            NodeSpec::new(NodeState::Element(ElementState::new(
                owner_missing,
                "renderCard",
                json!({"label": "x", "count": 2}),
            )))
            .with_key("test.element")
            .with_bounds(bounds),
        )
        .expect("attach element");
    assert_eq!(scene.parent(element), Some(root));
    assert_eq!(scene.bounds(element).unwrap(), Some(bounds));
    assert_eq!(
        trace_triples(&scene),
        vec![
            (element, NodeKind::Element, LifecyclePhase::Enter),
            (element, NodeKind::Element, LifecyclePhase::Ready),
        ]
    );
    let snapshot = scene.node(element).expect("element snapshot");
    assert_eq!(snapshot.kind, NodeKind::Element);
    assert_eq!(snapshot.key, "test.element");
    assert_eq!(
        snapshot.state,
        NodeStateSnapshot::Element {
            owner_content: owner_missing,
            export: "renderCard".to_owned(),
            props: json!({"label": "x", "count": 2}),
            pause: ElementPause {
                mode: PauseMode::Off,
                timeout_ms: 0.0,
                manual: ManualPause::None,
            },
            groups: Vec::new(),
            script: None,
            runtime: ElementRuntimeState::default(),
        }
    );
    assert_eq!(
        snapshot.state.to_json(),
        json!({
            "kind": "element",
            "ownerContent": owner_missing.0,
            "export": "renderCard",
            "props": {"label": "x", "count": 2},
            "pause": {"mode": "off", "timeoutMs": 0.0, "manual": "none"},
            "groups": [],
            "runtime": {
                "visible": true,
                "renderCulled": false,
                "logicPaused": false,
                "backgroundWake": false,
                "effectiveMode": "off",
            },
        })
    );
    assert_eq!(snapshot.to_json()["kind"], json!("element"));
    let render_nodes = scene.borrow().render_nodes();
    let render_element = render_nodes
        .iter()
        .find(|node| matches!(node, RenderNode::Element { id, .. } if *id == element))
        .expect("element render node");
    match render_element {
        RenderNode::Element {
            key,
            unit,
            export,
            props,
            state_version,
            ..
        } => {
            assert_eq!(key, "test.element");
            assert!(unit.is_none(), "missing owner resolves to no unit");
            assert_eq!(export, "renderCard");
            assert_eq!(props, &json!({"label": "x", "count": 2}));
            assert!(*state_version >= 1);
        }
        _ => unreachable!(),
    }

    // Poll queues a poll event to the owner content id with the element snapshot.
    let _ = scene.take_controller_events();
    let mut tx = Tx::default();
    let _ = scene.poll(0.0, &mut tx);
    let poll_events = scene.take_controller_events();
    assert_eq!(poll_events.len(), 1);
    assert_eq!(poll_events[0].phase, LifecyclePhase::Poll);
    assert_eq!(poll_events[0].controller, element);
    assert_eq!(poll_events[0].owner_content, Some(owner_missing));
    assert_eq!(poll_events[0].snapshot.kind, NodeKind::Element);
    assert_eq!(poll_events[0].snapshot.state.kind(), NodeKind::Element);

    // Missing owner still renders the host wrapper in tree order, logs one bounded
    // diagnostic, and does not spam it on unchanged frames.
    rt.frame(1.0 / 60.0);
    assert!(key_index(&rt, "test.element") > key_index(&rt, GRID_KEY));
    let missing_logs = |state: &State| {
        state
            .logs()
            .into_iter()
            .filter(|line| {
                line.contains(&format!("element node#{}", element.0))
                    && line.contains("owning content is not mounted")
            })
            .collect::<Vec<_>>()
    };
    let logs = missing_logs(&rt.state);
    assert_eq!(logs.len(), 1, "one diagnostic: {:?}", rt.state.logs());
    assert!(
        logs[0].chars().count() <= 256,
        "bounded diagnostic: {} chars",
        logs[0].chars().count()
    );
    rt.frame(2.0 / 60.0);
    assert_eq!(missing_logs(&rt.state).len(), 1);
    assert!(key_index(&rt, "test.element") > key_index(&rt, GRID_KEY));

    // Detaching exits the element and queues its exit event to the owner.
    scene.clear_lifecycle_trace();
    scene.detach(element).unwrap();
    assert!(scene.node(element).is_none());
    assert_eq!(
        trace_triples(&scene),
        vec![(element, NodeKind::Element, LifecyclePhase::Exit)]
    );
    let exit_events = scene.take_controller_events();
    assert_eq!(exit_events.len(), 1);
    assert_eq!(exit_events[0].phase, LifecyclePhase::Exit);
    assert_eq!(exit_events[0].controller, element);
    assert_eq!(exit_events[0].owner_content, Some(owner_missing));
}

#[test]
fn detach_content_removes_owned_elements_bottom_up_and_cleans_events() {
    let temp = TempDir::new("scene-element-detach");
    let tool = temp.path().join("tool");
    write_tool_script(&tool, "v1");
    let paths = paths_with_tool(&temp, &tool);
    fs::write(&paths.config, "{}\n").unwrap();
    let state = State::with_paths(paths);
    let scene = state.root_scene.clone();
    let content_id = scene.content_id().expect("content node");
    let background = scene.background_id();
    let parent = scene
        .attach(
            background,
            NodeSpec::new(NodeState::Element(ElementState::new(
                content_id,
                "renderCard",
                json!({"p": 1}),
            )))
            .with_key("test.elem.parent"),
        )
        .unwrap();
    let child = scene
        .attach(
            parent,
            NodeSpec::new(NodeState::Element(ElementState::new(
                content_id,
                "renderCard",
                json!({"p": 2}),
            )))
            .with_key("test.elem.child"),
        )
        .unwrap();
    let unowned = scene
        .attach(
            background,
            NodeSpec::new(NodeState::Element(ElementState::new(
                NodeId(9999),
                "renderCard",
                json!(null),
            )))
            .with_key("test.elem.unowned"),
        )
        .unwrap();
    let _ = scene.take_controller_events();
    scene.clear_lifecycle_trace();

    let unit = scene.detach_content().expect("content unit");
    assert!(scene.content_id().is_none());
    assert!(scene.node(content_id).is_none());
    assert!(scene.node(parent).is_none());
    assert!(scene.node(child).is_none());
    assert!(scene.node(unowned).is_some());
    let trace = scene.lifecycle_trace();
    let child_exit = trace
        .iter()
        .position(|event| event.node == child && event.phase == LifecyclePhase::Exit)
        .expect("child exit");
    let parent_exit = trace
        .iter()
        .position(|event| event.node == parent && event.phase == LifecyclePhase::Exit)
        .expect("parent exit");
    let content_exit = trace
        .iter()
        .position(|event| event.node == content_id && event.phase == LifecyclePhase::Exit)
        .expect("content exit");
    assert!(
        child_exit < parent_exit && parent_exit < content_exit,
        "owned elements exit bottom-up before content exit: {trace:?}"
    );

    unit.unmount();
    assert!(scene.controller_events().is_empty());
    assert!(scene.node(unowned).is_some());
}

fn write_config(path: &Path, text: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("create config dir");
    }
    fs::write(path, text).expect("write config");
}

#[test]
fn host_scene_render_culling_omits_subtree_and_poll_skips_logic_paused_elements() {
    let temp = TempDir::new("scene-element-culling");
    let paths = temp.paths();
    fs::write(&paths.config, "{}\n").unwrap();
    let state = State::with_paths(paths);
    let scene = state.root_scene.clone();
    let root = scene.root_id();
    let mut culled_state = ElementState::new(NodeId(999), "renderCard", json!({}));
    culled_state.runtime = ElementRuntimeState {
        visible: false,
        render_culled: true,
        logic_paused: true,
        background_wake: false,
        effective_mode: PauseMode::Full,
    };
    let culled = scene
        .attach(
            root,
            NodeSpec::new(NodeState::Element(culled_state)).with_key("test.culled"),
        )
        .unwrap();
    let mut child_state = ElementState::new(NodeId(999), "renderCard", json!({}));
    child_state.runtime.logic_paused = true;
    let child = scene
        .attach(
            culled,
            NodeSpec::new(NodeState::Element(child_state)).with_key("test.culled.child"),
        )
        .unwrap();
    let visible = scene
        .attach(
            root,
            NodeSpec::new(NodeState::Element(ElementState::new(
                NodeId(999),
                "renderCard",
                json!({}),
            )))
            .with_key("test.visible"),
        )
        .unwrap();
    let mut paused_state = ElementState::new(NodeId(999), "renderCard", json!({}));
    paused_state.runtime.logic_paused = true;
    let paused = scene
        .attach(
            root,
            NodeSpec::new(NodeState::Element(paused_state)).with_key("test.paused"),
        )
        .unwrap();
    let enter_ready: Vec<(NodeId, LifecyclePhase)> = scene
        .take_controller_events()
        .into_iter()
        .map(|event| (event.controller, event.phase))
        .collect();
    assert!(enter_ready.contains(&(paused, LifecyclePhase::Enter)));
    assert!(enter_ready.contains(&(paused, LifecyclePhase::Ready)));
    assert!(enter_ready.contains(&(culled, LifecyclePhase::Enter)));
    assert!(enter_ready.contains(&(culled, LifecyclePhase::Ready)));
    assert!(enter_ready.contains(&(child, LifecyclePhase::Enter)));
    assert!(enter_ready.contains(&(child, LifecyclePhase::Ready)));

    // A render-culled Element omits itself and its entire subtree from render_nodes.
    let rendered_ids: Vec<NodeId> = scene
        .borrow()
        .render_nodes()
        .into_iter()
        .filter_map(|node| match node {
            RenderNode::Element { id, .. } => Some(id),
            _ => None,
        })
        .collect();
    assert!(!rendered_ids.contains(&culled));
    assert!(!rendered_ids.contains(&child));
    assert!(rendered_ids.contains(&visible));
    assert!(rendered_ids.contains(&paused));

    // Per-frame poll events skip logic-paused Elements (enter/ready/exit still queue).
    let mut tx = Tx::default();
    let _ = scene.poll(0.0, &mut tx);
    let polled: Vec<NodeId> = scene
        .take_controller_events()
        .into_iter()
        .filter(|event| event.phase == LifecyclePhase::Poll)
        .map(|event| event.controller)
        .collect();
    assert_eq!(polled, vec![visible]);
}

fn poll_snapshots_match(scene: &SceneHandle, ids: &[NodeId], label: &str) {
    let mut tx = Tx::default();
    let _ = scene.poll(0.0, &mut tx);
    let events = scene.take_controller_events();
    for id in ids {
        let event = events
            .iter()
            .find(|event| event.phase == LifecyclePhase::Poll && event.controller == *id)
            .unwrap_or_else(|| panic!("{label}: missing poll event for {id:?}"));
        assert_eq!(
            *event.snapshot,
            scene.node(*id).expect("node snapshot"),
            "{label}: poll snapshot must reflect current node state"
        );
    }
}

#[test]
fn poll_and_lifecycle_events_share_cached_snapshots_and_refresh_after_mutations() {
    let temp = TempDir::new("scene-snapshot-cache");
    let paths = temp.paths();
    fs::write(&paths.config, "{}\n").unwrap();
    let state = State::with_paths(paths);
    let scene = state.root_scene.clone();
    let root = scene.root_id();
    let background = scene.background_id();
    let grid = scene.grid_id();
    let owner = NodeId(77);

    let controller = scene
        .attach(
            background,
            controller_spec("test.cache.controller", Some(owner)),
        )
        .unwrap();
    let element = scene
        .attach(
            root,
            NodeSpec::new(NodeState::Element(ElementState::new(
                owner,
                "renderCard",
                json!({"n": 1}),
            )))
            .with_key("test.cache.element"),
        )
        .unwrap();
    assert!(scene.node_exists(controller));
    assert!(scene.node_exists(element));
    assert!(scene.node_exists(background));
    assert!(!scene.node_exists(NodeId(999_999)));

    // controller_events clones events (sharing snapshot handles) without clearing;
    // take_controller_events empties the queue.
    let peek = scene.controller_events();
    let attach_events = scene.take_controller_events();
    assert_eq!(peek, attach_events);
    assert!(Rc::ptr_eq(&peek[0].snapshot, &attach_events[0].snapshot));
    assert!(scene.controller_events().is_empty());
    let phases: Vec<(NodeId, LifecyclePhase)> = attach_events
        .iter()
        .map(|event| (event.controller, event.phase))
        .collect();
    assert_eq!(
        phases,
        vec![
            (controller, LifecyclePhase::Enter),
            (controller, LifecyclePhase::Ready),
            (element, LifecyclePhase::Enter),
            (element, LifecyclePhase::Ready),
        ]
    );
    // Lifecycle transitions change the cache key without a revision bump: enter snapshots
    // carry entered/!ready while ready snapshots carry entered/ready.
    let controller_current = scene.node(controller).unwrap();
    let mut expected_enter = controller_current.clone();
    expected_enter.lifecycle.ready = false;
    assert!(attach_events[0].snapshot.lifecycle.entered);
    assert!(!attach_events[0].snapshot.lifecycle.ready);
    assert_eq!(*attach_events[0].snapshot, expected_enter);
    assert_eq!(*attach_events[1].snapshot, controller_current);
    assert!(!Rc::ptr_eq(
        &attach_events[0].snapshot,
        &attach_events[1].snapshot
    ));
    let element_current = scene.node(element).unwrap();
    let mut expected_element_enter = element_current.clone();
    expected_element_enter.lifecycle.ready = false;
    assert_eq!(*attach_events[2].snapshot, expected_element_enter);
    assert_eq!(*attach_events[3].snapshot, element_current);
    assert!(!Rc::ptr_eq(
        &attach_events[2].snapshot,
        &attach_events[3].snapshot
    ));

    // Poll events in pre-order share cached snapshots across unchanged frames.
    let mut tx = Tx::default();
    let _ = scene.poll(0.0, &mut tx);
    let first_poll = scene.take_controller_events();
    let _ = scene.poll(1.0 / 60.0, &mut tx);
    let second_poll = scene.take_controller_events();
    assert_eq!(
        first_poll
            .iter()
            .map(|event| (event.controller, event.phase))
            .collect::<Vec<_>>(),
        vec![
            (controller, LifecyclePhase::Poll),
            (element, LifecyclePhase::Poll),
        ]
    );
    assert_eq!(
        second_poll
            .iter()
            .map(|event| (event.controller, event.phase))
            .collect::<Vec<_>>(),
        vec![
            (controller, LifecyclePhase::Poll),
            (element, LifecyclePhase::Poll),
        ]
    );
    for index in 0..2 {
        assert!(Rc::ptr_eq(
            &first_poll[index].snapshot,
            &second_poll[index].snapshot
        ));
    }
    assert_eq!(*first_poll[0].snapshot, controller_current);
    assert_eq!(*first_poll[1].snapshot, element_current);

    // A poll event captures snapshot-at-poll-time: mutations between queueing and drain do
    // not alter the queued snapshot, and a later poll builds fresh cached snapshots.
    let _ = scene.poll(2.0 / 60.0, &mut tx);
    let before_mutation = scene.node(element).unwrap();
    let revision = scene.revision();
    assert!(scene.set_element_payload(element, None, Some(json!({"n": 2}))));
    scene
        .set_bounds(element, Some(Rect::new(5.0, 6.0, 7.0, 8.0)))
        .unwrap();
    assert!(scene.revision() > revision);
    let after_mutation = scene.node(element).unwrap();
    let stale = scene.take_controller_events();
    assert_eq!(stale.len(), 2);
    assert_eq!(stale[1].controller, element);
    assert_eq!(*stale[1].snapshot, before_mutation);
    assert_eq!(
        stale[1].snapshot.bounds, before_mutation.bounds,
        "queued snapshot keeps poll-time bounds"
    );
    assert_eq!(stale[1].snapshot.state, before_mutation.state);
    assert_ne!(stale[1].snapshot.bounds, after_mutation.bounds);
    let _ = scene.poll(3.0 / 60.0, &mut tx);
    let refreshed = scene.take_controller_events();
    assert_eq!(*refreshed[1].snapshot, after_mutation);
    assert!(!Rc::ptr_eq(&stale[1].snapshot, &refreshed[1].snapshot));
    assert!(!Rc::ptr_eq(
        &second_poll[1].snapshot,
        &refreshed[1].snapshot
    ));
    // Any revision change invalidates the whole per-revision cache, including nodes whose
    // own state did not change.
    assert!(!Rc::ptr_eq(
        &second_poll[0].snapshot,
        &refreshed[0].snapshot
    ));
    assert_eq!(*refreshed[0].snapshot, controller_current);

    // Every non-lifecycle mutation bumps the revision and produces fresh matching snapshots.
    let revision = scene.revision();
    scene
        .set_bounds(element, Some(Rect::new(1.0, 2.0, 3.0, 4.0)))
        .unwrap();
    assert!(scene.revision() > revision);
    poll_snapshots_match(&scene, &[controller, element], "set_bounds");
    assert_eq!(
        scene.node(element).unwrap().bounds,
        Some(Rect::new(1.0, 2.0, 3.0, 4.0))
    );

    let revision = scene.revision();
    assert!(scene.update_element(
        element,
        ElementUpdate {
            export: Some("renderAlt".to_owned()),
            ..ElementUpdate::default()
        }
    ));
    assert!(scene.revision() > revision);
    poll_snapshots_match(&scene, &[controller, element], "update export");
    let snapshot = scene.node(element).unwrap();
    let NodeStateSnapshot::Element { export, .. } = &snapshot.state else {
        panic!("element snapshot");
    };
    assert_eq!(export, "renderAlt");

    let revision = scene.revision();
    assert!(scene.update_element(
        element,
        ElementUpdate {
            props: Some(json!({"n": 3, "tag": "new"})),
            ..ElementUpdate::default()
        }
    ));
    assert!(scene.revision() > revision);
    poll_snapshots_match(&scene, &[controller, element], "update props");
    let snapshot = scene.node(element).unwrap();
    let NodeStateSnapshot::Element { props, .. } = &snapshot.state else {
        panic!("element snapshot");
    };
    assert_eq!(props, &json!({"n": 3, "tag": "new"}));

    let revision = scene.revision();
    assert!(scene.update_element(
        element,
        ElementUpdate {
            bounds: Some(Some(Rect::new(9.0, 8.0, 7.0, 6.0))),
            ..ElementUpdate::default()
        }
    ));
    assert!(scene.revision() > revision);
    poll_snapshots_match(&scene, &[controller, element], "update bounds");
    assert_eq!(
        scene.node(element).unwrap().bounds,
        Some(Rect::new(9.0, 8.0, 7.0, 6.0))
    );

    let revision = scene.revision();
    assert!(scene.update_element(
        element,
        ElementUpdate {
            pause_mode: Some(PauseMode::Full),
            ..ElementUpdate::default()
        }
    ));
    assert!(scene.revision() > revision);
    poll_snapshots_match(&scene, &[controller, element], "update pause mode");
    let snapshot = scene.node(element).unwrap();
    let NodeStateSnapshot::Element { pause, .. } = &snapshot.state else {
        panic!("element snapshot");
    };
    assert_eq!(pause.mode, PauseMode::Full);

    let revision = scene.revision();
    assert!(scene.update_element(
        element,
        ElementUpdate {
            pause_timeout_ms: Some(250.0),
            ..ElementUpdate::default()
        }
    ));
    assert!(scene.revision() > revision);
    poll_snapshots_match(&scene, &[controller, element], "update pause timeout");
    let snapshot = scene.node(element).unwrap();
    let NodeStateSnapshot::Element { pause, .. } = &snapshot.state else {
        panic!("element snapshot");
    };
    assert_eq!(pause.timeout_ms, 250.0);

    let revision = scene.revision();
    assert!(scene.update_element(
        element,
        ElementUpdate {
            manual_pause: Some(ManualPause::Render),
            ..ElementUpdate::default()
        }
    ));
    assert!(scene.revision() > revision);
    poll_snapshots_match(&scene, &[controller, element], "update manual pause");
    let snapshot = scene.node(element).unwrap();
    let NodeStateSnapshot::Element { pause, .. } = &snapshot.state else {
        panic!("element snapshot");
    };
    assert_eq!(pause.manual, ManualPause::Render);

    let revision = scene.revision();
    assert!(scene.update_element(
        element,
        ElementUpdate {
            groups: Some(vec!["g1".to_owned(), "g2".to_owned()]),
            ..ElementUpdate::default()
        }
    ));
    assert!(scene.revision() > revision);
    poll_snapshots_match(&scene, &[controller, element], "update groups");
    let snapshot = scene.node(element).unwrap();
    let NodeStateSnapshot::Element { groups, .. } = &snapshot.state else {
        panic!("element snapshot");
    };
    assert_eq!(groups, &vec!["g1".to_owned(), "g2".to_owned()]);

    let revision = scene.revision();
    assert!(scene.set_element_payload(
        element,
        Some("renderCard".to_owned()),
        Some(json!({"n": 9}))
    ));
    assert!(scene.revision() > revision);
    poll_snapshots_match(&scene, &[controller, element], "set_element_payload");
    let snapshot = scene.node(element).unwrap();
    let NodeStateSnapshot::Element { export, props, .. } = &snapshot.state else {
        panic!("element snapshot");
    };
    assert_eq!(export, "renderCard");
    assert_eq!(props, &json!({"n": 9}));

    let revision = scene.revision();
    assert!(scene.set_element_manual_pause(element, ManualPause::Full));
    assert!(scene.revision() > revision);
    poll_snapshots_match(&scene, &[controller, element], "set_element_manual_pause");
    let snapshot = scene.node(element).unwrap();
    let NodeStateSnapshot::Element { pause, .. } = &snapshot.state else {
        panic!("element snapshot");
    };
    assert_eq!(pause.manual, ManualPause::Full);

    let runtime = ElementRuntimeState {
        visible: false,
        render_culled: true,
        logic_paused: false,
        background_wake: true,
        effective_mode: PauseMode::Render,
    };
    let revision = scene.revision();
    assert!(scene.apply_element_runtimes(&[(element, runtime)]));
    assert!(scene.revision() > revision);
    poll_snapshots_match(&scene, &[controller, element], "apply_element_runtimes");
    let snapshot = scene.node(element).unwrap();
    let NodeStateSnapshot::Element {
        runtime: applied, ..
    } = &snapshot.state
    else {
        panic!("element snapshot");
    };
    assert_eq!(applied, &runtime);

    // Logic-paused Elements skip poll events, but the runtime mutation still bumps the
    // revision and updates the node snapshot; restoring the awake runtime resumes poll events.
    let paused_runtime = ElementRuntimeState {
        logic_paused: true,
        ..runtime
    };
    let revision = scene.revision();
    assert!(scene.apply_element_runtimes(&[(element, paused_runtime)]));
    assert!(scene.revision() > revision);
    let snapshot = scene.node(element).unwrap();
    let NodeStateSnapshot::Element {
        runtime: applied, ..
    } = &snapshot.state
    else {
        panic!("element snapshot");
    };
    assert_eq!(applied, &paused_runtime);
    let _ = scene.poll(0.0, &mut tx);
    let paused_events = scene.take_controller_events();
    assert!(
        paused_events
            .iter()
            .all(|event| event.controller != element),
        "logic-paused Element must not queue poll events"
    );
    let revision = scene.revision();
    assert!(scene.apply_element_runtimes(&[(element, runtime)]));
    assert!(scene.revision() > revision);
    poll_snapshots_match(&scene, &[controller, element], "restore runtime");

    let revision = scene.revision();
    assert!(
        scene
            .apply_controller_command(
                controller,
                ControllerCommand::SetColor([0.2, 0.3, 0.4, 1.0])
            )
            .unwrap()
    );
    assert!(scene.revision() > revision);
    poll_snapshots_match(&scene, &[controller, element], "apply_controller_command");
    let backgrounds = scene.node(background).unwrap();
    assert_eq!(
        backgrounds.state,
        NodeStateSnapshot::Background {
            color: Some(Color {
                r: 0.2,
                g: 0.3,
                b: 0.4,
                a: 1.0,
            }),
        }
    );

    // Unchanged updates return false, keep the revision, and reuse cached snapshots.
    let _ = scene.take_controller_events();
    let _ = scene.poll(0.0, &mut tx);
    let before_noops = scene.take_controller_events();
    let revision = scene.revision();
    assert!(!scene.update_element(element, ElementUpdate::default()));
    assert!(!scene.set_element_manual_pause(element, ManualPause::Full));
    assert!(!scene.apply_element_runtimes(&[(element, runtime)]));
    assert!(
        !scene
            .apply_controller_command(
                controller,
                ControllerCommand::SetColor([0.2, 0.3, 0.4, 1.0])
            )
            .unwrap()
    );
    assert_eq!(scene.revision(), revision);
    let _ = scene.poll(1.0 / 60.0, &mut tx);
    let after_noops = scene.take_controller_events();
    assert!(Rc::ptr_eq(
        &before_noops[0].snapshot,
        &after_noops[0].snapshot
    ));
    assert!(Rc::ptr_eq(
        &before_noops[1].snapshot,
        &after_noops[1].snapshot
    ));

    // Reorder bumps the revision and changes poll pre-order immediately.
    let revision = scene.revision();
    scene.reorder(root, element, 0).unwrap();
    assert!(scene.revision() > revision);
    poll_snapshots_match(&scene, &[controller, element], "reorder");
    let _ = scene.poll(0.0, &mut tx);
    let reordered = scene.take_controller_events();
    assert_eq!(
        reordered
            .iter()
            .map(|event| event.controller)
            .collect::<Vec<_>>(),
        vec![element, controller]
    );

    // Reparent exits bottom-up and enters/readies under the new parent, with the cache
    // reflecting old parent at exit and new parent at enter/ready.
    let before_reparent = scene.node(controller).unwrap();
    scene.reparent(controller, grid).unwrap();
    let reparent_events = scene.take_controller_events();
    assert_eq!(
        reparent_events
            .iter()
            .map(|event| event.phase)
            .collect::<Vec<_>>(),
        vec![
            LifecyclePhase::Exit,
            LifecyclePhase::Enter,
            LifecyclePhase::Ready,
        ]
    );
    let mut expected_exit = before_reparent.clone();
    expected_exit.lifecycle.entered = false;
    expected_exit.lifecycle.ready = false;
    assert_eq!(*reparent_events[0].snapshot, expected_exit);
    let after_reparent = scene.node(controller).unwrap();
    let mut expected_reparent_enter = after_reparent.clone();
    expected_reparent_enter.lifecycle.ready = false;
    assert_eq!(*reparent_events[1].snapshot, expected_reparent_enter);
    assert_eq!(*reparent_events[2].snapshot, after_reparent);
    assert!(!Rc::ptr_eq(
        &reparent_events[0].snapshot,
        &reparent_events[1].snapshot
    ));
    assert!(!Rc::ptr_eq(
        &reparent_events[1].snapshot,
        &reparent_events[2].snapshot
    ));

    // Detach exits with the exited snapshot and removes the node from existence checks.
    let before_detach = scene.node(controller).unwrap();
    scene.detach(controller).unwrap();
    let detach_events = scene.take_controller_events();
    assert_eq!(detach_events.len(), 1);
    assert_eq!(detach_events[0].phase, LifecyclePhase::Exit);
    let mut expected_detach_exit = before_detach.clone();
    expected_detach_exit.lifecycle.entered = false;
    expected_detach_exit.lifecycle.ready = false;
    assert_eq!(*detach_events[0].snapshot, expected_detach_exit);
    assert!(!scene.node_exists(controller));
    assert!(scene.node_exists(element));
}
