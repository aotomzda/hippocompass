mod common;

use std::fs;
use std::path::Path;

use common::TempDir;
use hippocompass_host::paths::Paths;
use hippocompass_host::scene::{GridState, LifecyclePhase, NodeId, NodeKind, NodeStateSnapshot};
use hippocompass_host::tools::{DEFAULT_ACTIVE_TOOL, InputCapture, NAVIGATION_TOOL, ToolId};
use hippocompass_host::{State, poll, view};
use rune::{Color, Env, GesturePhase, Phase, PointerButton, PointerKind, Runtime, WheelEvent};
use rune_psychoscript::Data;
use serde_json::{Value, json};

fn write_content(dir: &Path, source: &str) {
    fs::create_dir_all(dir).expect("create content dir");
    fs::write(dir.join("init.js"), source).expect("write init.js");
}

fn write_config(path: &Path, text: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("create config dir");
    }
    fs::write(path, text).expect("write config");
}

fn paths_with_tool(temp: &TempDir, tool: &Path) -> Paths {
    let mut paths = temp.paths();
    paths.tool = Some(tool.to_path_buf());
    paths
}

fn runtime(state: State) -> Runtime<State> {
    let mut rt = Runtime::new(state, view, (960.0, 640.0), Env::new(true, 1.0));
    rt.poll = Some(poll);
    rt
}

fn query_data(state: &State, export: &str, args: Vec<Data>) -> Data {
    state
        .content()
        .expect("mounted content")
        .query(export, args)
        .unwrap_or_else(|error| panic!("query {export} failed: {error}"))
}

fn query_json(state: &State, export: &str) -> Value {
    query_data(state, export, Vec::new()).to_json()
}

fn log_json(state: &State, prefix: &str) -> Value {
    let line = state
        .logs()
        .into_iter()
        .find(|line| line.contains(prefix))
        .unwrap_or_else(|| panic!("missing log prefix {prefix}: {:?}", state.logs()));
    let index = line.find(prefix).expect("prefix position") + prefix.len();
    serde_json::from_str(&line[index..])
        .unwrap_or_else(|error| panic!("invalid JSON after {prefix} in {line:?}: {error}"))
}

fn all_log_json(state: &State, prefix: &str) -> Vec<Value> {
    state
        .logs()
        .into_iter()
        .filter_map(|line| {
            let index = line.find(prefix)? + prefix.len();
            serde_json::from_str(&line[index..]).ok()
        })
        .collect()
}

fn node_color(state: &State, node: NodeId) -> Option<Color> {
    match state.root_scene.node(node).expect("node").state {
        NodeStateSnapshot::Background { color } => color,
        other => panic!("expected background, got {other:?}"),
    }
}

fn grid_state(state: &State) -> GridState {
    match state
        .root_scene
        .node(state.root_scene.grid_id())
        .unwrap()
        .state
    {
        NodeStateSnapshot::Grid {
            visible,
            minor_color,
            major_color,
        } => GridState {
            visible,
            minor_color,
            major_color,
        },
        other => panic!("expected grid, got {other:?}"),
    }
}

fn controllers_in_scene(state: &State) -> Vec<(NodeId, Option<String>)> {
    state
        .root_scene
        .nodes()
        .into_iter()
        .filter(|node| node.kind == NodeKind::Controller)
        .map(|node| {
            let label = match node.state {
                NodeStateSnapshot::Controller { label, .. } => label,
                _ => None,
            };
            (node.id, label)
        })
        .collect()
}

const SAME_NAME_V1: &str = r##"
const ui = require("@rune/ui");
const nodes = require("@app/nodes");
const tools = require("@app/tools");
let events = [];
let bgCtrl = null;
let gridCtrl = null;
let toolId = null;
nodes.events.Connect((ev) => { events.push({ phase: ev.phase, controller: ev.controller }); });
const draw = tools.register("draw");
module.exports = {
  render() {
    return ui.box({ key: "probe.world", w: 1, h: 1 }, [
      ui.box({ key: "probe.tile", pin: { left: 0, top: 0 }, w: 10, h: 10, fill: ui.hex("#60a5fa") }),
    ]);
  },
  enter() {
    const scene = nodes.list();
    const bg = scene.nodes.find((n) => n.kind === "background");
    const grid = scene.nodes.find((n) => n.kind === "grid");
    bgCtrl = nodes.attachController(bg.id, "v1-bg");
    gridCtrl = nodes.attachController(grid.id, "v1-grid");
    toolId = draw;
  },
  handleToolInput(ev) {
    if (ev.kind === "wheel") {
      nodes.command(bgCtrl, "setColor", [1, 0, 0, 1]);
      return { handled: true };
    }
    if (ev.kind === "drag" && ev.phase === "down") return true;
    return false;
  },
  info() { return { ids: { bgCtrl, gridCtrl }, draw, toolId, events, version: 1 }; },
};
"##;

const SAME_NAME_V2: &str = r##"
const ui = require("@rune/ui");
const nodes = require("@app/nodes");
const tools = require("@app/tools");
let events = [];
const sceneAtTop = nodes.list();
const sessionAtTop = tools.session();
const bgAtTop = sceneAtTop.nodes.find((n) => n.kind === "background");
const topView = {
  controllersAtTop: sceneAtTop.nodes.filter((n) => n.kind === "controller").map((n) => n.state.label),
  bgChildrenAtTop: bgAtTop.children.length,
  activeTool: sessionAtTop.activeTool,
  selectedNode: sessionAtTop.selectedNode,
  focusedNode: sessionAtTop.focusedNode,
  capture: sessionAtTop.capture,
  activeTools: sessionAtTop.activeTools.map((t) => t.name),
};
const draw = tools.register("draw");
const bgCtrl = nodes.attachController(bgAtTop.id, "v2-bg");
nodes.events.Connect((ev) => { events.push({ phase: ev.phase, controller: ev.controller }); });
module.exports = {
  render() {
    return ui.box({ key: "probe.world", w: 1, h: 1 }, [
      ui.box({ key: "probe.tile", pin: { left: 0, top: 0 }, w: 10, h: 10, fill: ui.hex("#60a5fa") }),
    ]);
  },
  enter() {
    const grid = nodes.list().nodes.find((n) => n.kind === "grid");
    events.push({ phase: "enter", gridChildren: grid.children.length });
  },
  handleToolInput(ev) {
    if (ev.kind !== "wheel") return false;
    nodes.command(bgCtrl, "setColor", [0, 0, 1, 1]);
    return { handled: true };
  },
  info() {
    return {
      topView,
      draw,
      bgCtrl,
      controllers: nodes.list().nodes
        .filter((n) => n.kind === "controller")
        .map((n) => ({ id: n.id, label: n.state.label })),
      events,
    };
  },
};
"##;

#[test]
fn top_level_same_name_registration_replaces_old_generation_with_candidate_view() {
    let temp = TempDir::new("ext-generation-same-name");
    let tool = temp.path().join("tool");
    write_content(&tool, SAME_NAME_V1);
    let paths = paths_with_tool(&temp, &tool);
    write_config(&paths.config, "{}\n");
    let mut state = State::with_paths(paths);
    let scene = state.root_scene.clone();
    let content_id = scene.content_id().expect("content node");
    let background = scene.background_id();
    let v1 = query_json(&state, "info");
    let v1_bg = NodeId(v1["ids"]["bgCtrl"].as_u64().unwrap());
    let v1_grid = NodeId(v1["ids"]["gridCtrl"].as_u64().unwrap());
    let v1_tool = ToolId(v1["draw"].as_u64().unwrap());
    assert_eq!(v1["draw"], v1["toolId"]);
    assert_eq!(v1_tool.0 > 3, true);
    assert!(scene.node(v1_bg).is_some());
    assert!(scene.node(v1_grid).is_some());

    state.select_tool("draw").expect("activate v1 draw");
    state.select_node(Some(v1_bg)).unwrap();
    state.focus_node(Some(v1_grid)).unwrap();
    assert!(state.handle_drag_event(
        PointerButton::Primary,
        false,
        PointerKind::Mouse,
        Phase::Down,
        1.0,
        2.0,
        0.0,
        0.0,
        false,
    ));
    assert_eq!(
        state.session().capture,
        Some(InputCapture::tool_drag(v1_tool))
    );

    write_content(&tool, SAME_NAME_V2);
    let mut tx = rune::Tx::default();
    assert!(poll(&mut state, 0.0, &mut tx));
    assert_eq!(state.content().unwrap().reload_count(), 1);
    let v2 = query_json(&state, "info");
    let top = &v2["topView"];
    assert_eq!(top["controllersAtTop"], json!([]));
    assert_eq!(top["bgChildrenAtTop"], json!(0));
    assert_eq!(top["activeTool"], json!(NAVIGATION_TOOL.0));
    assert!(top["selectedNode"].is_null());
    assert!(top["focusedNode"].is_null());
    assert!(top["capture"].is_null());
    assert_eq!(
        top["activeTools"],
        json!(["navigation", "middle-pan", "hold-menu"])
    );

    let v2_tool = ToolId(v2["draw"].as_u64().expect("v2 draw non-null"));
    let v2_bg = NodeId(v2["bgCtrl"].as_u64().unwrap());
    assert!(v2_tool.0 > v1_tool.0);
    assert_ne!(v2_bg, v1_bg);
    assert!(scene.node(v1_bg).is_none());
    assert!(scene.node(v1_grid).is_none());

    let tools = state.tools.list();
    assert_eq!(tools.len(), 4, "3 native + one draw");
    assert_eq!(state.tools.tool_by_name("draw").unwrap().id, v2_tool);
    assert_eq!(
        state.tools.tool_by_name("draw").unwrap().owner,
        Some(content_id)
    );
    assert!(state.tools.tool(v1_tool).is_none());
    let controllers = controllers_in_scene(&state);
    assert_eq!(controllers.len(), 1);
    assert_eq!(controllers[0].0, v2_bg);
    assert_eq!(controllers[0].1.as_deref(), Some("v2-bg"));

    assert_eq!(state.session().active_tool, DEFAULT_ACTIVE_TOOL);
    assert_eq!(state.session().selected_node, None);
    assert_eq!(state.session().focused_node, None);
    assert_eq!(state.session().capture, None);

    let events = v2["events"].as_array().unwrap();
    assert!(
        events
            .iter()
            .all(|event| { event["phase"] == json!("enter") || event["phase"] == json!("ready") })
    );
    assert!(events.iter().any(|event| {
        event["phase"] == json!("enter") && event.get("gridChildren") == Some(&json!(0))
    }));
    assert!(events.iter().any(|event| {
        event["phase"] == json!("enter") && event["controller"] == json!(v2_bg.0)
    }));
    assert!(events.iter().any(|event| {
        event["controller"] == json!(v2_bg.0) && event["phase"] == json!("ready")
    }));
    assert!(events.iter().all(|event| {
        event["controller"].as_u64() != Some(v1_bg.0)
            && event["controller"].as_u64() != Some(v1_grid.0)
    }));

    // New generation handler dispatches: background turns blue, camera untouched.
    assert!(
        state.handle_wheel(
            &WheelEvent::new(0.0, 40.0)
                .at(640.0, 220.0)
                .phase(GesturePhase::Ended)
        )
    );
    assert_eq!(
        node_color(&state, background),
        Some(Color {
            r: 0.0,
            g: 0.0,
            b: 1.0,
            a: 1.0,
        })
    );
    assert_eq!(state.camera.zoom(), 1.0);
}

const FAILED_RELOAD_V1: &str = r##"
const ui = require("@rune/ui");
const nodes = require("@app/nodes");
const tools = require("@app/tools");
let events = [];
let bgCtrl = null;
let gridCtrl = null;
let toolId = null;
nodes.events.Connect((ev) => { events.push({ phase: ev.phase, controller: ev.controller }); });
const shared = tools.register("shared", "sharedHandler");
module.exports = {
  render() {
    return ui.box({ key: "probe.world", w: 1, h: 1 }, [
      ui.box({ key: "probe.tile", pin: { left: 0, top: 0 }, w: 10, h: 10, fill: ui.hex("#60a5fa") }),
    ]);
  },
  enter() {
    const scene = nodes.list();
    const bg = scene.nodes.find((n) => n.kind === "background");
    const grid = scene.nodes.find((n) => n.kind === "grid");
    bgCtrl = nodes.attachController(bg.id, "v1-bg");
    gridCtrl = nodes.attachController(grid.id, "v1-grid");
    nodes.command(bgCtrl, "setColor", [0.2, 0.4, 0.6, 1]);
    nodes.command(gridCtrl, "setColors", { minor: [1, 0, 0, 1], major: [0, 1, 0, 1] });
    toolId = shared;
  },
  sharedHandler(ev) {
    if (ev.kind === "wheel") return { handled: true };
    if (ev.kind === "drag" && ev.phase === "down") return true;
    return false;
  },
  info() { return { bgCtrl, gridCtrl, toolId, events }; },
};
"##;

const FAILED_RELOAD_V2: &str = r##"
const nodes = require("@app/nodes");
const tools = require("@app/tools");
const camera = require("@app/camera");
const scene = nodes.list();
const session = tools.session();
const bg = scene.nodes.find((n) => n.kind === "background");
const grid = scene.nodes.find((n) => n.kind === "grid");
console.log("candidate-view:" + JSON.stringify({
  controllerIds: scene.nodes.filter((n) => n.kind === "controller").map((n) => n.id),
  bgChildren: bg.children.length,
  gridChildren: grid.children.length,
  activeTool: session.activeTool,
  selectedNode: session.selectedNode,
  focusedNode: session.focusedNode,
  capture: session.capture,
  activeTools: session.activeTools.map((t) => t.name),
}));
const bgCtrl = nodes.attachController(bg.id, "v2-bad-bg");
const gridCtrl = nodes.attachController(grid.id, "v2-bad-grid");
const shared = tools.register("shared", "badHandler");
const extra = tools.register("v2-bad-tool");
const bgChanged = nodes.command(bgCtrl, "setColor", [1, 1, 0, 1]);
const gridChanged = nodes.command(gridCtrl, "setVisible", false);
const selectChanged = tools.selectNode(grid.id);
const focusChanged = tools.focusNode(null);
camera.focusPoint(-100, -200, 3.0);
console.log("candidate-mutations:" + JSON.stringify({
  bgCtrl, gridCtrl, shared, extra, bgChanged, gridChanged, selectChanged, focusChanged,
}));
throw new Error("candidate boom");
"##;

#[test]
fn failed_reload_rolls_back_candidate_mutations_and_preserves_last_good() {
    let temp = TempDir::new("ext-generation-failed-reload");
    let tool = temp.path().join("tool");
    write_content(&tool, FAILED_RELOAD_V1);
    let paths = paths_with_tool(&temp, &tool);
    write_config(&paths.config, "{}\n");
    let mut state = State::with_paths(paths.clone());
    let scene = state.root_scene.clone();
    let background = scene.background_id();
    let v1 = query_json(&state, "info");
    let old_bg = NodeId(v1["bgCtrl"].as_u64().unwrap());
    let old_grid = NodeId(v1["gridCtrl"].as_u64().unwrap());
    let old_tool = ToolId(v1["toolId"].as_u64().unwrap());
    assert!(state.camera.focus_point([10.0, 20.0], Some(1.5)));
    state.select_tool("shared").unwrap();
    state.select_node(Some(old_bg)).unwrap();
    state.focus_node(Some(old_grid)).unwrap();
    assert!(state.handle_drag_event(
        PointerButton::Primary,
        false,
        PointerKind::Mouse,
        Phase::Down,
        0.0,
        0.0,
        0.0,
        0.0,
        false,
    ));
    let baseline_capture = state.session().capture.expect("old capture");
    assert_eq!(baseline_capture.tool, old_tool);
    let baseline_bg_color = Color {
        r: 0.2,
        g: 0.4,
        b: 0.6,
        a: 1.0,
    };
    assert_eq!(node_color(&state, background), Some(baseline_bg_color));
    let baseline_grid = grid_state(&state);
    assert_eq!(
        baseline_grid.minor_color,
        Some(Color {
            r: 1.0,
            g: 0.0,
            b: 0.0,
            a: 1.0
        })
    );
    assert_eq!(
        baseline_grid.major_color,
        Some(Color {
            r: 0.0,
            g: 1.0,
            b: 0.0,
            a: 1.0
        })
    );
    let state_file_before = fs::read_to_string(&paths.state).expect("baseline state file");

    write_content(&tool, FAILED_RELOAD_V2);
    let mut tx = rune::Tx::default();
    let _ = poll(&mut state, 0.1, &mut tx);
    assert!(
        state
            .logs()
            .iter()
            .any(|line| line.contains("content reload failed"))
    );
    assert_eq!(state.content().unwrap().reload_count(), 0);

    let view = log_json(&state, "candidate-view:");
    assert_eq!(view["controllerIds"], json!([]));
    assert_eq!(view["bgChildren"], json!(0));
    assert_eq!(view["gridChildren"], json!(0));
    assert_eq!(view["activeTool"], json!(NAVIGATION_TOOL.0));
    assert!(view["selectedNode"].is_null());
    assert!(view["focusedNode"].is_null());
    assert!(view["capture"].is_null());
    assert_eq!(
        view["activeTools"],
        json!(["navigation", "middle-pan", "hold-menu"])
    );
    let mutations = log_json(&state, "candidate-mutations:");
    let cand_bg = NodeId(mutations["bgCtrl"].as_u64().expect("candidate bg ctrl"));
    let cand_grid = NodeId(mutations["gridCtrl"].as_u64().expect("candidate grid ctrl"));
    let cand_shared = ToolId(mutations["shared"].as_u64().expect("candidate shared tool"));
    let cand_extra = ToolId(mutations["extra"].as_u64().expect("candidate extra tool"));
    assert_eq!(mutations["bgChanged"], json!(true));
    assert_eq!(mutations["gridChanged"], json!(true));
    assert_eq!(mutations["selectChanged"], json!(true));
    assert_eq!(mutations["focusChanged"], json!(true));

    // Old generation preserved; candidate controllers/tools removed; state restored.
    assert!(scene.node(old_bg).is_some());
    assert!(scene.node(old_grid).is_some());
    assert!(scene.node(cand_bg).is_none());
    assert!(scene.node(cand_grid).is_none());
    assert_eq!(controllers_in_scene(&state).len(), 2);
    assert_eq!(node_color(&state, background), Some(baseline_bg_color));
    assert_eq!(grid_state(&state), baseline_grid);
    assert_eq!(state.camera.center(), [10.0, 20.0]);
    assert_eq!(state.camera.zoom(), 1.5);
    assert_eq!(
        fs::read_to_string(&paths.state).expect("state file after rollback"),
        state_file_before,
        "candidate camera command must not persist"
    );
    assert_eq!(state.tools.list().len(), 4);
    assert_eq!(state.tools.tool_by_name("shared").unwrap().id, old_tool);
    assert!(state.tools.tool(old_tool).is_some());
    assert!(state.tools.tool(cand_shared).is_none());
    assert!(state.tools.tool(cand_extra).is_none());
    assert_eq!(state.session().active_tool, Some(old_tool));
    assert_eq!(state.session().selected_node, Some(old_bg));
    assert_eq!(state.session().focused_node, Some(old_grid));
    assert_eq!(state.session().capture, Some(baseline_capture));

    // Old listener received no candidate events.
    let info = query_json(&state, "info");
    let old_events = info["events"].as_array().unwrap();
    assert!(old_events.iter().all(|event| {
        let id = event["controller"].as_u64().unwrap();
        id == old_bg.0 || id == old_grid.0
    }));
    assert!(
        old_events
            .iter()
            .all(|event| event["controller"] != json!(cand_bg.0))
    );
    assert!(
        old_events
            .iter()
            .all(|event| event["controller"] != json!(cand_grid.0))
    );
    assert!(!old_events.iter().any(|event| {
        event["controller"] == json!(cand_bg.0) || event["controller"] == json!(cand_grid.0)
    }));

    // Old handler still dispatches and consumes wheel without changing the camera.
    let zoom_before = state.camera.zoom();
    assert!(
        state.handle_wheel(
            &WheelEvent::new(0.0, 40.0)
                .at(640.0, 220.0)
                .phase(GesturePhase::Ended)
        )
    );
    assert_eq!(state.camera.zoom(), zoom_before);
    assert_eq!(state.session().capture, Some(baseline_capture));
    let _ = state.release_capture();
}

const INITIAL_ERROR_SCRIPT: &str = r##"
const ui = require("@rune/ui");
const nodes = require("@app/nodes");
const tools = require("@app/tools");
const camera = require("@app/camera");
const config = require("@app/config");
const allowed = config.get() && config.get().allow === true;
if (!allowed) {
  const scene = nodes.list();
  const bg = scene.nodes.find((n) => n.kind === "background");
  const grid = scene.nodes.find((n) => n.kind === "grid");
  const bgCtrl = nodes.attachController(bg.id, "bad-bg");
  const gridCtrl = nodes.attachController(grid.id, "bad-grid");
  nodes.command(bgCtrl, "setColor", [1, 0, 0, 1]);
  nodes.command(gridCtrl, "setColors", { minor: [1, 0, 0, 1], major: [0, 0, 1, 1] });
  nodes.command(gridCtrl, "setVisible", false);
  tools.register("bad-tool");
  tools.selectNode(bg.id);
  camera.focusPoint(50, 60, 2.0);
  throw new Error("startup candidate boom");
}
module.exports = {
  render() {
    return ui.box({ key: "probe.world", w: 1, h: 1 }, [
      ui.box({ key: "probe.ok", pin: { left: 0, top: 0 }, w: 20, h: 20, fill: ui.hex("#60a5fa") }),
    ]);
  },
  enter() { console.log("recovered:enter"); },
  ready() { console.log("recovered:ready"); },
  registerGood() {
    const scene = nodes.list();
    const bg = scene.nodes.find((n) => n.kind === "background");
    const ctrl = nodes.attachController(bg.id, "good-ctrl");
    const id = tools.register("good-tool");
    return { ctrl, id };
  },
};
"##;

#[test]
fn initial_runtime_error_rolls_back_top_level_mutations_and_recovers() {
    let temp = TempDir::new("ext-generation-initial-error");
    let tool = temp.path().join("tool");
    write_content(&tool, INITIAL_ERROR_SCRIPT);
    let paths = paths_with_tool(&temp, &tool);
    write_config(&paths.config, "{\"allow\":false}\n");
    let state = State::with_paths(paths.clone());
    let scene = state.root_scene.clone();
    let background = scene.background_id();
    assert!(state.content().unwrap().error().is_some());
    assert_eq!(node_color(&state, background), None);
    assert_eq!(grid_state(&state), GridState::default());
    assert!(controllers_in_scene(&state).is_empty());
    assert_eq!(state.tools.list().len(), 3);
    assert_eq!(state.session().active_tool, DEFAULT_ACTIVE_TOOL);
    assert_eq!(state.session().selected_node, None);
    assert_eq!(state.session().focused_node, None);
    assert_eq!(state.session().capture, None);
    assert_eq!(state.camera.center(), [0.0, 0.0]);
    assert_eq!(state.camera.zoom(), 1.0);
    assert!(
        !paths.state.exists(),
        "failed initial camera command must not persist"
    );
    assert!(scene.controller_events().is_empty());

    let mut rt = runtime(state);
    rt.frame(0.0);
    assert!(rt.presented("js-reload").is_some());
    write_config(&paths.config, "{\"allow\":true}\n");
    rt.frame(1.0 / 60.0);
    let (x, y) = rt.find("js-reload").expect("reload button");
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.content().unwrap().error().is_none());
    assert_eq!(rt.state.content().unwrap().reload_count(), 1);
    assert_eq!(
        rt.state
            .logs()
            .iter()
            .filter(|l| *l == "recovered:enter")
            .count(),
        1
    );
    assert_eq!(
        rt.state
            .logs()
            .iter()
            .filter(|l| *l == "recovered:ready")
            .count(),
        1
    );
    assert_eq!(node_color(&rt.state, background), None);
    assert_eq!(grid_state(&rt.state), GridState::default());
    assert_eq!(rt.state.camera.center(), [0.0, 0.0]);
    assert_eq!(rt.state.camera.zoom(), 1.0);
    assert!(controllers_in_scene(&rt.state).is_empty());
    assert_eq!(rt.state.tools.list().len(), 3);

    let good = query_json(&rt.state, "registerGood");
    let good_ctrl = NodeId(good["ctrl"].as_u64().unwrap());
    let good_tool = ToolId(good["id"].as_u64().unwrap());
    assert!(rt.state.root_scene.node(good_ctrl).is_some());
    assert_eq!(
        rt.state.tools.tool_by_name("good-tool").unwrap().id,
        good_tool
    );
}

const RENDER_CREATE_SCRIPT: &str = r##"
const ui = require("@rune/ui");
const nodes = require("@app/nodes");
const tools = require("@app/tools");
let created = false;
let enters = 0;
module.exports = {
  render() {
    if (!created) {
      created = true;
      const bg = nodes.list().nodes.find((n) => n.kind === "background");
      const ctrl = nodes.attachController(bg.id, "render-ctrl");
      const tool = tools.register("render-tool", "renderTool");
      console.log("render-created:" + JSON.stringify({ ctrl, tool }));
    }
    throw new Error("render boom");
  },
  renderTool() { return false; },
  enter() {
    enters += 1;
    console.log("render-card:enter:" + enters);
  },
};
"##;

#[test]
fn render_created_extensions_are_removed_on_error_card_reload() {
    let temp = TempDir::new("ext-generation-render-card");
    let tool = temp.path().join("tool");
    write_content(&tool, RENDER_CREATE_SCRIPT);
    let paths = paths_with_tool(&temp, &tool);
    write_config(&paths.config, "{}\n");
    let state = State::with_paths(paths);
    let mut rt = runtime(state);
    rt.frame(0.0);
    assert!(rt.presented("js-reload").is_some());
    let first = log_json(&rt.state, "render-created:");
    let old_ctrl = NodeId(first["ctrl"].as_u64().unwrap());
    let old_tool = ToolId(first["tool"].as_u64().unwrap());
    assert!(rt.state.root_scene.node(old_ctrl).is_some());
    assert!(rt.state.tools.tool(old_tool).is_some());
    assert_eq!(controllers_in_scene(&rt.state).len(), 1);

    let (x, y) = rt.find("js-reload").expect("reload button");
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.content().unwrap().reload_count(), 1);

    let created = all_log_json(&rt.state, "render-created:");
    assert!(
        created.len() >= 2,
        "render creates again in new generation: {created:?}"
    );
    let new_ctrl = NodeId(created.last().unwrap()["ctrl"].as_u64().unwrap());
    let new_tool = ToolId(created.last().unwrap()["tool"].as_u64().unwrap());
    assert_ne!(new_ctrl, old_ctrl);
    assert_ne!(new_tool, old_tool);
    assert!(rt.state.root_scene.node(old_ctrl).is_none());
    assert!(rt.state.root_scene.node(new_ctrl).is_some());
    assert!(rt.state.tools.tool(old_tool).is_none());
    assert!(rt.state.tools.tool(new_tool).is_some());
    let controllers = controllers_in_scene(&rt.state);
    assert_eq!(controllers.len(), 1);
    assert_eq!(controllers[0].0, new_ctrl);
    assert_eq!(controllers[0].1.as_deref(), Some("render-ctrl"));
    assert_eq!(rt.state.tools.list().len(), 4);
    assert_eq!(
        rt.state.tools.tool_by_name("render-tool").unwrap().id,
        new_tool
    );
    assert_eq!(
        rt.state
            .tools
            .tool_by_name("render-tool")
            .unwrap()
            .handler
            .as_deref(),
        Some("renderTool")
    );
    // One enter per generation: old VM and reloaded VM each logged enter:1.
    assert_eq!(
        rt.state
            .logs()
            .iter()
            .filter(|l| l.as_str() == "render-card:enter:1")
            .count(),
        2
    );
    assert_eq!(
        rt.state
            .logs()
            .iter()
            .filter(|l| l.starts_with("render-card:enter:"))
            .count(),
        2
    );
}

const SAVE_HOT_V1: &str = r##"
const ui = require("@rune/ui");
const nodes = require("@app/nodes");
const tools = require("@app/tools");
let created = false;
module.exports = {
  render() {
    if (!created) {
      created = true;
      const bg = nodes.list().nodes.find((n) => n.kind === "background");
      const ctrl = nodes.attachController(bg.id, "v1-render-ctrl");
      const tool = tools.register("v1-render-tool");
      console.log("v1-render:" + JSON.stringify({ ctrl, tool }));
    }
    return ui.box({ key: "probe.world", w: 1, h: 1 }, [
      ui.box({ key: "probe.tile", pin: { left: 0, top: 0 }, w: 10, h: 10, fill: ui.hex("#60a5fa") }),
    ]);
  },
  saveHotState() {
    const bg = nodes.list().nodes.find((n) => n.kind === "background");
    const ctrl = nodes.attachController(bg.id, "save-ctrl");
    const tool = tools.register("save-tool");
    console.log("save-hot:" + JSON.stringify({ ctrl, tool }));
    return { ok: true };
  },
};
"##;

const SAVE_HOT_V2: &str = r##"
const ui = require("@rune/ui");
const nodes = require("@app/nodes");
const tools = require("@app/tools");
module.exports = {
  render() {
    return ui.box({ key: "probe.world", w: 1, h: 1 }, [
      ui.box({ key: "probe.tile", pin: { left: 0, top: 0 }, w: 10, h: 10, fill: ui.hex("#60a5fa") }),
    ]);
  },
  enter() {
    const bg = nodes.list().nodes.find((n) => n.kind === "background");
    const ctrl = nodes.attachController(bg.id, "v2-enter-ctrl");
    const tool = tools.register("v2-enter-tool");
    console.log("v2-enter:" + JSON.stringify({ ctrl, tool }));
  },
};
"##;

#[test]
fn render_and_save_hot_state_extensions_are_removed_on_successful_reload() {
    let temp = TempDir::new("ext-generation-save-hot");
    let tool = temp.path().join("tool");
    write_content(&tool, SAVE_HOT_V1);
    let paths = paths_with_tool(&temp, &tool);
    write_config(&paths.config, "{}\n");
    let mut state = State::with_paths(paths);
    let mut tx = rune::Tx::default();
    let _ = poll(&mut state, 0.0, &mut tx);
    let mut rt = runtime(state);
    rt.frame(0.0);
    let v1_render = log_json(&rt.state, "v1-render:");
    let old_ctrl = NodeId(v1_render["ctrl"].as_u64().unwrap());
    let old_tool = ToolId(v1_render["tool"].as_u64().unwrap());
    assert!(rt.state.root_scene.node(old_ctrl).is_some());
    assert!(rt.state.tools.tool(old_tool).is_some());

    write_content(&tool, SAVE_HOT_V2);
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.content().unwrap().reload_count(), 1);
    let save = log_json(&rt.state, "save-hot:");
    let save_ctrl = NodeId(save["ctrl"].as_u64().unwrap());
    let save_tool = ToolId(save["tool"].as_u64().unwrap());
    let v2 = log_json(&rt.state, "v2-enter:");
    let v2_ctrl = NodeId(v2["ctrl"].as_u64().unwrap());
    let v2_tool = ToolId(v2["tool"].as_u64().unwrap());

    assert!(rt.state.root_scene.node(old_ctrl).is_none());
    assert!(rt.state.root_scene.node(save_ctrl).is_none());
    assert!(rt.state.root_scene.node(v2_ctrl).is_some());
    let controllers = controllers_in_scene(&rt.state);
    assert_eq!(controllers.len(), 1);
    assert_eq!(controllers[0].0, v2_ctrl);
    assert_eq!(controllers[0].1.as_deref(), Some("v2-enter-ctrl"));
    assert!(rt.state.tools.tool(old_tool).is_none());
    assert!(rt.state.tools.tool(save_tool).is_none());
    assert!(rt.state.tools.tool(v2_tool).is_some());
    assert_eq!(rt.state.tools.list().len(), 4);
    assert_eq!(
        rt.state.tools.tool_by_name("v2-enter-tool").unwrap().id,
        v2_tool
    );
}

const ELEMENT_RELOAD_V1: &str = r##"
const ui = require("@rune/ui");
const nodes = require("@app/nodes");
let events = [];
let ids = {};
let rendered = false;
nodes.events.Connect((ev) => {
  events.push({ phase: ev.phase, node: ev.controller, kind: ev.snapshot.kind });
});
module.exports = {
  render() {
    if (!rendered) {
      rendered = true;
      const bg = nodes.list().nodes.find((n) => n.kind === "background");
      ids.render = nodes.attachElement(bg.id, "renderCard", { color: "#ff00ff", w: 8, h: 8 });
      console.log("v1-render-el:" + JSON.stringify({ id: ids.render }));
    }
    return ui.box({ key: "probe.world", w: 1, h: 1 }, []);
  },
  renderCard(view, props) {
    return ui.box({ w: 8, h: 8, fill: ui.hex((props && props.color) || "#60a5fa") });
  },
  enter() {
    const bg = nodes.list().nodes.find((n) => n.kind === "background");
    const parent = nodes.attachElement(bg.id, "renderCard", { color: "#ff0000", w: 8, h: 8 });
    const child = nodes.attachElement(parent, "renderCard", { color: "#00ff00", w: 8, h: 8 });
    ids.parent = parent;
    ids.child = child;
    console.log("v1-enter-el:" + JSON.stringify({ parent, child }));
  },
  info() { return { ids, events }; },
};
"##;

const ELEMENT_RELOAD_V2: &str = r##"
const ui = require("@rune/ui");
const nodes = require("@app/nodes");
const tools = require("@app/tools");
const OLD_PARENT = __OLD_PARENT__;
const OLD_CHILD = __OLD_CHILD__;
const OLD_RENDER = __OLD_RENDER__;
let events = [];
let ids = {};
let rendered = false;
nodes.events.Connect((ev) => events.push({ phase: ev.phase, node: ev.controller, kind: ev.snapshot.kind }));
const sceneAtTop = nodes.list();
const bg = sceneAtTop.nodes.find((n) => n.kind === "background");
const visibleOld = sceneAtTop.nodes.filter((n) => n.kind === "element").map((n) => n.id);
const oldGet = nodes.get(OLD_CHILD);
const oldParentInBg = bg.children.includes(OLD_PARENT);
const oldRenderInBg = bg.children.includes(OLD_RENDER);
const oldSet = nodes.setElement(OLD_CHILD, { props: { color: "#000000" } });
const oldRemove = nodes.removeElement(OLD_CHILD);
const oldAttach = nodes.attachElement(OLD_PARENT, "renderCard", { color: "#000000" });
const selectOld = tools.selectNode(OLD_PARENT);
const focusOld = tools.focusNode(OLD_CHILD);
const sessionAtTop = tools.session();
ids.top = nodes.attachElement(bg.id, "renderCard", { color: "#0000ff", w: 8, h: 8 });
console.log("v2-top:" + JSON.stringify({
  visibleOld,
  oldGet,
  oldParentInBg,
  oldRenderInBg,
  oldSet,
  oldRemove,
  oldAttach,
  selectOld,
  focusOld,
  selectedNode: sessionAtTop.selectedNode,
  focusedNode: sessionAtTop.focusedNode,
  top: ids.top,
}));
module.exports = {
  render() {
    if (!rendered) {
      rendered = true;
      const bg = nodes.list().nodes.find((n) => n.kind === "background");
      ids.render = nodes.attachElement(bg.id, "renderCard", { color: "#00ffff", w: 8, h: 8 });
      console.log("v2-render-el:" + JSON.stringify({ id: ids.render }));
    }
    return ui.box({ key: "probe.world", w: 1, h: 1 }, []);
  },
  renderCard(view, props) {
    return ui.box({ w: 8, h: 8, fill: ui.hex((props && props.color) || "#60a5fa") });
  },
  enter() {
    const root = nodes.root();
    ids.enter = nodes.attachElement(root.id, "renderCard", { color: "#ffffff", w: 8, h: 8 });
    console.log("v2-enter-el:" + JSON.stringify({ id: ids.enter }));
  },
  info() { return { ids, events }; },
};
"##;

const ELEMENT_RELOAD_V3: &str = r##"
const nodes = require("@app/nodes");
const OLD_TOP = __V2_TOP__;
const OLD_ENTER = __V2_ENTER__;
const scene = nodes.list();
const bg = scene.nodes.find((n) => n.kind === "background");
const visibleOld = scene.nodes.filter((n) => n.kind === "element").map((n) => n.id);
const setOld = nodes.setElement(OLD_TOP, { props: { color: "#111111" } });
const removeOld = nodes.removeElement(OLD_ENTER);
const bad = nodes.attachElement(bg.id, "renderCard", { color: "#222222", w: 8, h: 8 });
console.log("v3-candidate:" + JSON.stringify({ visibleOld, setOld, removeOld, bad }));
throw new Error("v3 element candidate boom");
"##;

#[test]
fn element_generation_visibility_reload_cleanup_rollback_and_unmount() {
    let temp = TempDir::new("ext-generation-elements");
    let tool = temp.path().join("tool");
    write_content(&tool, ELEMENT_RELOAD_V1);
    let paths = paths_with_tool(&temp, &tool);
    write_config(&paths.config, "{}\n");
    let state = State::with_paths(paths.clone());
    let scene = state.root_scene.clone();
    let mut rt = runtime(state);
    rt.frame(0.0);
    let v1_enter = log_json(&rt.state, "v1-enter-el:");
    let old_parent = NodeId(v1_enter["parent"].as_u64().unwrap());
    let old_child = NodeId(v1_enter["child"].as_u64().unwrap());
    let v1_render = log_json(&rt.state, "v1-render-el:");
    let old_render = NodeId(v1_render["id"].as_u64().unwrap());
    for id in [old_parent, old_child, old_render] {
        assert_eq!(scene.node(id).unwrap().kind, NodeKind::Element);
    }
    assert_eq!(scene.parent(old_parent), Some(scene.background_id()));
    assert_eq!(scene.parent(old_child), Some(old_parent));
    assert!(rt.state.select_node(Some(old_parent)).is_ok());
    assert!(rt.state.focus_node(Some(old_child)).is_ok());

    let v2_source = ELEMENT_RELOAD_V2
        .replace("__OLD_PARENT__", &old_parent.0.to_string())
        .replace("__OLD_CHILD__", &old_child.0.to_string())
        .replace("__OLD_RENDER__", &old_render.0.to_string());
    write_content(&tool, &v2_source);
    scene.clear_lifecycle_trace();
    rt.frame(1.0 / 60.0);
    rt.frame(2.0 / 60.0);
    assert_eq!(rt.state.content().unwrap().reload_count(), 1);
    let v2_top = log_json(&rt.state, "v2-top:");
    assert_eq!(v2_top["visibleOld"], json!([]));
    assert!(v2_top["oldGet"].is_null());
    assert_eq!(v2_top["oldParentInBg"], json!(false));
    assert_eq!(v2_top["oldRenderInBg"], json!(false));
    assert_eq!(v2_top["oldSet"], json!(false));
    assert_eq!(v2_top["oldRemove"], json!(false));
    assert!(v2_top["oldAttach"].is_null());
    assert_eq!(v2_top["selectOld"], json!(false));
    assert_eq!(v2_top["focusOld"], json!(false));
    assert!(v2_top["selectedNode"].is_null());
    assert!(v2_top["focusedNode"].is_null());
    let v2_enter = log_json(&rt.state, "v2-enter-el:");
    let v2_render = log_json(&rt.state, "v2-render-el:");
    let v2_top_id = NodeId(v2_top["top"].as_u64().unwrap());
    let v2_enter_id = NodeId(v2_enter["id"].as_u64().unwrap());
    let v2_render_id = NodeId(v2_render["id"].as_u64().unwrap());
    for id in [old_parent, old_child, old_render] {
        assert!(
            scene.node(id).is_none(),
            "old generation element {:?} removed",
            id
        );
    }
    for id in [v2_top_id, v2_enter_id, v2_render_id] {
        assert_eq!(scene.node(id).unwrap().kind, NodeKind::Element);
    }
    assert_eq!(scene.parent(v2_top_id), Some(scene.background_id()));
    assert_eq!(scene.parent(v2_render_id), Some(scene.background_id()));
    assert_eq!(scene.parent(v2_enter_id), Some(scene.root_id()));
    assert_eq!(rt.state.session().selected_node, None);
    assert_eq!(rt.state.session().focused_node, None);
    let v2_info = query_json(&rt.state, "info");
    let old_ids = [old_parent, old_child, old_render];
    assert!(
        v2_info["events"].as_array().unwrap().iter().all(|event| {
            let node = NodeId(event["node"].as_u64().unwrap());
            !old_ids.contains(&node)
        }),
        "stale old-generation element events are purged: {v2_info:?}"
    );

    let trace = scene.lifecycle_trace();
    let child_exit = trace
        .iter()
        .position(|event| event.node == old_child && event.phase == LifecyclePhase::Exit)
        .expect("old child exit");
    let parent_exit = trace
        .iter()
        .position(|event| event.node == old_parent && event.phase == LifecyclePhase::Exit)
        .expect("old parent exit");
    assert!(
        child_exit < parent_exit,
        "old nested elements exit bottom-up: {trace:?}"
    );
    assert!(
        trace
            .iter()
            .any(|event| event.node == old_render && event.phase == LifecyclePhase::Exit),
        "render-time element exits: {trace:?}"
    );
    assert!(
        !trace.iter().any(|event| {
            event.phase == LifecyclePhase::Exit
                && [v2_top_id, v2_enter_id, v2_render_id].contains(&event.node)
        }),
        "candidate elements are preserved: {trace:?}"
    );

    // Failed reload candidate elements are rolled back; last-good elements stay.
    let v3_source = ELEMENT_RELOAD_V3
        .replace("__V2_TOP__", &v2_top_id.0.to_string())
        .replace("__V2_ENTER__", &v2_enter_id.0.to_string());
    write_content(&tool, &v3_source);
    rt.frame(3.0 / 60.0);
    rt.frame(4.0 / 60.0);
    assert_eq!(rt.state.content().unwrap().reload_count(), 1);
    assert!(
        rt.state
            .logs()
            .iter()
            .any(|line| line.contains("content reload failed"))
    );
    let v3 = log_json(&rt.state, "v3-candidate:");
    assert_eq!(v3["visibleOld"], json!([]));
    assert_eq!(v3["setOld"], json!(false));
    assert_eq!(v3["removeOld"], json!(false));
    let bad = NodeId(v3["bad"].as_u64().unwrap());
    assert!(scene.node(bad).is_none(), "candidate element rolled back");
    for id in [v2_top_id, v2_enter_id, v2_render_id] {
        assert!(
            scene.node(id).is_some(),
            "last-good element {:?} preserved",
            id
        );
    }
    assert!(scene.controller_events().is_empty());

    // Unmount removes all remaining owned element nodes across the tree and purges events.
    assert!(rt.state.unmount_content());
    assert!(scene.content_id().is_none());
    for id in [v2_top_id, v2_enter_id, v2_render_id] {
        assert!(scene.node(id).is_none(), "unmount removed element {:?}", id);
    }
    assert!(
        scene
            .nodes()
            .iter()
            .all(|node| node.kind != NodeKind::Element),
        "no owned elements remain after unmount"
    );
    assert!(scene.controller_events().is_empty());
}

const CARD_CANDIDATE_SCRIPT: &str = r##"
const ui = require("@rune/ui");
const nodes = require("@app/nodes");
const tools = require("@app/tools");
const camera = require("@app/camera");
const config = require("@app/config");
const allowed = config.get() && config.get().allow === true;
if (!allowed) {
  const scene = nodes.list();
  const bg = scene.nodes.find((n) => n.kind === "background");
  const ctrl = nodes.attachController(bg.id, "card-bad-ctrl");
  nodes.command(ctrl, "setColor", [1, 0, 0, 1]);
  tools.register("card-bad-tool");
  tools.selectNode(bg.id);
  camera.focusPoint(33, 44, 2.5);
  throw new Error("card candidate boom");
}
let events = [];
let ctrl = null;
let tool = null;
nodes.events.Connect((ev) => { events.push({ phase: ev.phase, controller: ev.controller }); });
module.exports = {
  render() { throw new Error("render boom"); },
  enter() {
    const bg = nodes.list().nodes.find((n) => n.kind === "background");
    ctrl = nodes.attachController(bg.id, "card-old-ctrl");
    tool = tools.register("card-old-tool");
  },
  info() { return { ctrl, tool, events }; },
};
"##;

#[test]
fn failed_error_card_candidate_top_level_rolls_back_and_recovers() {
    let temp = TempDir::new("ext-generation-card-fail");
    let tool = temp.path().join("tool");
    write_content(&tool, CARD_CANDIDATE_SCRIPT);
    let paths = paths_with_tool(&temp, &tool);
    write_config(&paths.config, "{\"allow\":true}\n");
    let state = State::with_paths(paths.clone());
    let mut rt = runtime(state);
    rt.frame(0.0);
    assert!(rt.presented("js-reload").is_some());
    let scene = rt.state.root_scene.clone();
    let background = scene.background_id();
    let old = query_json(&rt.state, "info");
    let old_ctrl = NodeId(old["ctrl"].as_u64().unwrap());
    let old_tool = ToolId(old["tool"].as_u64().unwrap());
    assert!(scene.node(old_ctrl).is_some());
    assert!(rt.state.tools.tool(old_tool).is_some());

    // A failing error-card reload candidate mutates extensions/scene/camera/session then throws.
    write_config(&paths.config, "{\"allow\":false}\n");
    rt.frame(1.0 / 60.0);
    let (x, y) = rt.find("js-reload").expect("reload button");
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);
    assert!(
        rt.state
            .logs()
            .iter()
            .any(|line| line.contains("card candidate boom"))
    );
    assert_eq!(rt.state.content().unwrap().reload_count(), 0);
    assert!(scene.node(old_ctrl).is_some());
    assert!(rt.state.tools.tool(old_tool).is_some());
    assert_eq!(controllers_in_scene(&rt.state).len(), 1);
    assert_eq!(rt.state.tools.list().len(), 4);
    assert_eq!(node_color(&rt.state, background), None);
    assert_eq!(grid_state(&rt.state), GridState::default());
    assert_eq!(rt.state.camera.center(), [0.0, 0.0]);
    assert_eq!(rt.state.camera.zoom(), 1.0);
    assert_eq!(rt.state.session().selected_node, None);
    assert!(
        !paths.state.exists(),
        "failed card candidate camera must not persist"
    );
    let after_fail = query_json(&rt.state, "info");
    let events = after_fail["events"].as_array().unwrap();
    assert!(
        events
            .iter()
            .all(|event| event["controller"] == json!(old_ctrl.0))
    );
    assert!(scene.controller_events().is_empty());

    // Fixing the config and reloading from the card succeeds and cleans up the old generation.
    write_config(&paths.config, "{\"allow\":true}\n");
    rt.frame(1.0 / 60.0);
    let (x, y) = rt.find("js-reload").expect("reload button");
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.content().unwrap().reload_count(), 1);
    assert!(rt.state.content().unwrap().error().is_none());
    let recovered = query_json(&rt.state, "info");
    let new_ctrl = NodeId(recovered["ctrl"].as_u64().unwrap());
    let new_tool = ToolId(recovered["tool"].as_u64().unwrap());
    assert_ne!(new_ctrl, old_ctrl);
    assert_ne!(new_tool, old_tool);
    assert!(scene.node(old_ctrl).is_none());
    assert!(scene.node(new_ctrl).is_some());
    assert!(rt.state.tools.tool(old_tool).is_none());
    assert!(rt.state.tools.tool(new_tool).is_some());
    assert_eq!(node_color(&rt.state, background), None);
    assert_eq!(rt.state.camera.center(), [0.0, 0.0]);
    assert_eq!(rt.state.camera.zoom(), 1.0);
    assert_eq!(rt.state.session().selected_node, None);
    let events = recovered["events"].as_array().unwrap();
    assert!(
        events
            .iter()
            .all(|event| event["controller"] == json!(new_ctrl.0))
    );
    assert!(events.iter().any(|event| event["phase"] == json!("enter")));
    assert!(events.iter().any(|event| event["phase"] == json!("ready")));
}

const GEN_NODE_CARD_SOURCE: &str = include_str!("fixtures/node_card.js");
const GEN_NODE_TIMER_SOURCE: &str = include_str!("fixtures/node_timer.js");
const GEN_NODE_SCOPE_SOURCE: &str = include_str!("fixtures/node_scope.js");

fn write_tool_file(dir: &Path, name: &str, text: &str) {
    fs::create_dir_all(dir).expect("create tool dir");
    fs::write(dir.join(name), text).unwrap_or_else(|error| panic!("write {name}: {error}"));
}

fn gen_element_nodes(state: &State) -> Vec<NodeId> {
    state
        .root_scene
        .nodes()
        .into_iter()
        .filter(|node| node.kind == NodeKind::Element)
        .map(|node| node.id)
        .collect()
}

fn gen_log_count(state: &State, needle: &str) -> usize {
    state
        .logs()
        .iter()
        .filter(|line| line.contains(needle))
        .count()
}

const GEN_NODE_V1: &str = r##"
const ui = require("@rune/ui");
const nodes = require("@app/nodes");
let ids = {};
module.exports = {
  render() { return ui.box({ key: "probe.world", w: 1, h: 1 }, []); },
  renderCard(view, props) { return ui.box({ w: 2, h: 2 }); },
  enter() {
    const scene = nodes.list();
    const bg = scene.nodes.find((n) => n.kind === "background");
    ids.card = nodes.attachElement(bg.id, "renderCard", { color: "#ff0000", v: 1 }, {
      script: "node_card.js",
      bounds: { x: -20, y: -20, width: 40, height: 40 },
      groups: ["keep"],
      pause: { mode: "render", timeoutMs: 50 },
    });
    console.log("gen-v1-enter:" + JSON.stringify({ card: ids.card }));
  },
  info() { return ids; },
  setKeep(id) { return nodes.setElement(id, { pause: { mode: "full", timeoutMs: 500 }, groups: ["kept"] }); },
};
"##;

const GEN_NODE_V2: &str = r##"
const ui = require("@rune/ui");
const nodes = require("@app/nodes");
let ids = {};
module.exports = {
  render() { return ui.box({ key: "probe.world", w: 1, h: 1 }, []); },
  renderCard(view, props) { return ui.box({ w: 2, h: 2 }); },
  enter() {
    const scene = nodes.list();
    const bg = scene.nodes.find((n) => n.kind === "background");
    ids.timer = nodes.attachElement(bg.id, "renderCard", { v: 2 }, {
      script: "node_timer.js",
      bounds: { x: -10, y: -10, width: 20, height: 20 },
      groups: ["tgroup"],
    });
    console.log("gen-v2-enter:" + JSON.stringify({ timer: ids.timer }));
  },
  info() { return ids; },
  setKeep(id) { return nodes.setElement(id, { pause: { mode: "full", timeoutMs: 500 }, groups: ["tkeep"] }); },
};
"##;

const GEN_NODE_V3_FAIL: &str = r##"
const ui = require("@rune/ui");
const nodes = require("@app/nodes");
const scene = nodes.list();
const bg = scene.nodes.find((n) => n.kind === "background");
const bad = nodes.attachElement(bg.id, "renderCard", { v: 3 }, {
  script: "node_scope.js",
  bounds: { x: -5, y: -5, width: 10, height: 10 },
});
console.log("gen-v3-candidate:" + JSON.stringify({ bad }));
throw new Error("gen-v3 reload boom");
module.exports = {
  render() { return ui.box({ key: "probe.world", w: 1, h: 1 }, []); },
  renderCard(view, props) { return ui.box({ w: 2, h: 2 }); },
};
"##;

#[test]
fn node_runtime_reload_rollback_and_unmount_cleanup() {
    let temp = TempDir::new("ext-generation-node-runtime");
    let tool = temp.path().join("tool");
    write_content(&tool, GEN_NODE_V1);
    write_tool_file(&tool, "node_card.js", GEN_NODE_CARD_SOURCE);
    let paths = paths_with_tool(&temp, &tool);
    write_config(&paths.config, "{}\n");
    let state = State::with_paths(paths.clone());
    let scene = state.root_scene.clone();
    let mut rt = runtime(state);
    rt.frame(0.0);
    let v1 = log_json(&rt.state, "gen-v1-enter:");
    let old_card = NodeId(v1["card"].as_u64().unwrap());
    assert_eq!(
        scene.node(old_card).map(|node| node.kind),
        Some(NodeKind::Element)
    );
    assert_eq!(gen_log_count(&rt.state, "node-card-enter"), 1);
    assert_eq!(gen_log_count(&rt.state, "node-card-ready"), 1);
    let before_render = gen_log_count(&rt.state, "node-card-render:");
    assert!(before_render >= 1);
    rt.frame(1.0 / 60.0);
    assert_eq!(gen_log_count(&rt.state, "node-card-render:"), before_render);
    assert_eq!(
        query_data(&rt.state, "setKeep", vec![Data::Integer(old_card.0 as i64)]).to_json(),
        json!(true)
    );

    // Successful content reload with new sources removes old Elements/node VMs and creates
    // new node VMs from the new source snapshot.
    write_content(&tool, GEN_NODE_V2);
    write_tool_file(&tool, "node_timer.js", GEN_NODE_TIMER_SOURCE);
    let _ = fs::remove_file(tool.join("node_card.js"));
    rt.frame(2.0 / 60.0);
    assert_eq!(rt.state.content().unwrap().reload_count(), 1);
    assert!(
        scene.node(old_card).is_none(),
        "old generation element removed"
    );
    assert!(gen_log_count(&rt.state, "node-card-exit") >= 1);
    let v2 = log_json(&rt.state, "gen-v2-enter:");
    let timer_node = NodeId(v2["timer"].as_u64().unwrap());
    assert_eq!(
        scene.node(timer_node).map(|node| node.kind),
        Some(NodeKind::Element)
    );
    assert_eq!(gen_log_count(&rt.state, "node-timer-enter"), 1);
    assert_eq!(gen_log_count(&rt.state, "node-timer-ready"), 1);
    // New node VM uses the new sources: timer JS module loaded in its node VM.
    let timer_renders = gen_log_count(&rt.state, "node-timer-render");
    assert!(timer_renders >= 1);
    rt.frame(3.0 / 60.0);
    assert_eq!(gen_log_count(&rt.state, "node-timer-render"), timer_renders);

    // Failed reload keeps the last-good Element, node VM, pause/groups, and rendered state;
    // candidate Element/node VM is rolled back.
    assert_eq!(
        query_data(
            &rt.state,
            "setKeep",
            vec![Data::Integer(timer_node.0 as i64)]
        )
        .to_json(),
        json!(true)
    );
    let timer_state = scene.node(timer_node).unwrap().state.to_json();
    assert_eq!(timer_state["groups"], json!(["tkeep"]));
    assert_eq!(timer_state["pause"]["mode"], json!("full"));
    assert_eq!(timer_state["pause"]["timeoutMs"], json!(500.0));
    write_content(&tool, GEN_NODE_V3_FAIL);
    write_tool_file(&tool, "node_scope.js", GEN_NODE_SCOPE_SOURCE);
    rt.frame(4.0 / 60.0);
    assert_eq!(rt.state.content().unwrap().reload_count(), 1);
    assert!(
        rt.state
            .logs()
            .iter()
            .any(|line| line.contains("content reload failed"))
    );
    let v3 = log_json(&rt.state, "gen-v3-candidate:");
    let bad = NodeId(v3["bad"].as_u64().unwrap());
    assert!(
        scene.node(bad).is_none(),
        "candidate node removed on rollback"
    );
    assert!(gen_log_count(&rt.state, "node-scope-exit") >= 1);
    assert!(scene.node(timer_node).is_some(), "last-good node preserved");
    let after_fail_state = scene.node(timer_node).unwrap().state.to_json();
    assert_eq!(after_fail_state["groups"], json!(["tkeep"]));
    assert_eq!(after_fail_state["pause"]["mode"], json!("full"));
    assert_eq!(after_fail_state["pause"]["timeoutMs"], json!(500.0));
    let keys: Vec<String> = rt
        .elements()
        .into_iter()
        .filter_map(|element| element.key)
        .collect();
    assert!(
        keys.iter()
            .any(|key| key == &format!("editor.node.{}", timer_node.0))
    );
    assert!(
        !keys
            .iter()
            .any(|key| key == &format!("editor.node.{}", bad.0))
    );
    assert!(scene.controller_events().is_empty());

    // Unmount removes all owned Elements/node VMs and exits awake VMs once; no node VM runs
    // after unmount. Pause/groups live only in memory (never durable state).
    assert!(
        !paths.state.exists(),
        "runtime pause/groups must not persist state"
    );
    let exits_before = gen_log_count(&rt.state, "node-timer-exit");
    assert!(rt.state.unmount_content());
    assert!(gen_element_nodes(&rt.state).is_empty());
    assert_eq!(
        gen_log_count(&rt.state, "node-timer-exit"),
        exits_before + 1
    );
    let logs_after_unmount = rt.state.logs().len();
    let mut tx = rune::Tx::default();
    let _ = poll(&mut rt.state, 5.0, &mut tx);
    let _ = poll(&mut rt.state, 5.1, &mut tx);
    assert_eq!(
        rt.state.logs().len(),
        logs_after_unmount,
        "no node VM work after unmount"
    );
    assert!(!paths.state.exists());
}

#[test]
fn failed_initial_start_leaves_no_live_scripted_node_vms() {
    let temp = TempDir::new("ext-generation-node-initial-fail");
    let tool = temp.path().join("tool");
    let script = r##"
const ui = require("@rune/ui");
const nodes = require("@app/nodes");
const scene = nodes.list();
const bg = scene.nodes.find((n) => n.kind === "background");
const bad = nodes.attachElement(bg.id, "renderCard", {}, {
  script: "node_card.js",
  bounds: { x: -10, y: -10, width: 20, height: 20 },
});
console.log("initial-fail-element:" + JSON.stringify({ bad }));
throw new Error("initial fail after attach");
module.exports = {
  render() { return ui.box({ key: "probe.world", w: 1, h: 1 }, []); },
  renderCard(view, props) { return ui.box({ w: 2, h: 2 }); },
};
"##;
    write_content(&tool, script);
    write_tool_file(&tool, "node_card.js", GEN_NODE_CARD_SOURCE);
    let paths = paths_with_tool(&temp, &tool);
    write_config(&paths.config, "{}\n");
    let state = State::with_paths(paths);
    let scene = state.root_scene.clone();
    let mut rt = runtime(state);
    assert!(rt.state.content().unwrap().error().is_some());
    rt.frame(0.0);
    assert!(
        gen_element_nodes(&rt.state).is_empty(),
        "failed initial candidate Elements removed"
    );
    let logs = rt.state.logs().len();
    let mut tx = rune::Tx::default();
    let _ = poll(&mut rt.state, 0.1, &mut tx);
    let _ = poll(&mut rt.state, 0.2, &mut tx);
    assert_eq!(
        rt.state.logs().len(),
        logs,
        "no live node VM work after failed initial start"
    );
    assert!(scene.content_id().is_some());
    assert!(scene.node(scene.content_id().unwrap()).is_some());
}

const GEN_NODE_NESTED_SOURCE: &str = include_str!("fixtures/node_nested.js");
const GEN_NODE_CHILD_SOURCE: &str = include_str!("fixtures/node_child.js");

fn write_content_files(dir: &Path, source: &str, files: &[(&str, &str)]) {
    fs::create_dir_all(dir).expect("create content dir");
    fs::write(dir.join("init.js"), source).expect("write init.js");
    for (name, body) in files {
        fs::write(dir.join(name), body).unwrap_or_else(|error| panic!("write {name}: {error}"));
    }
}

#[test]
fn failed_initial_paused_scripted_element_skips_exit_and_leaves_no_live_vms() {
    let temp = TempDir::new("ext-generation-node-paused-initial");
    let tool = temp.path().join("tool");
    let script = r##"
const ui = require("@rune/ui");
const nodes = require("@app/nodes");
const scene = nodes.list();
const bg = scene.nodes.find((n) => n.kind === "background");
const card = nodes.attachElement(bg.id, "renderCard", {}, {
  script: "node_card.js",
  bounds: { x: -10, y: -10, width: 20, height: 20 },
});
const paused = nodes.pauseElement(card);
console.log("paused-fail:" + JSON.stringify({ card, paused }));
throw new Error("initial fail after pause");
module.exports = {
  render() { return ui.box({ key: "probe.world", w: 1, h: 1 }, []); },
  renderCard(view, props) { return ui.box({ w: 2, h: 2 }); },
};
"##;
    write_content_files(&tool, script, &[("node_card.js", GEN_NODE_CARD_SOURCE)]);
    let paths = paths_with_tool(&temp, &tool);
    write_config(&paths.config, "{}\n");
    let state = State::with_paths(paths);
    let scene = state.root_scene.clone();
    let mut rt = runtime(state);
    assert!(rt.state.content().unwrap().error().is_some());
    rt.frame(0.0);
    let info = log_json(&rt.state, "paused-fail:");
    assert_eq!(info["paused"], json!(true));
    assert!(gen_element_nodes(&rt.state).is_empty());
    assert_eq!(gen_log_count(&rt.state, "node-card-enter"), 1);
    assert_eq!(
        gen_log_count(&rt.state, "node-card-exit"),
        0,
        "paused cleanup skips the VM exit export"
    );
    let logs = rt.state.logs().len();
    let mut tx = rune::Tx::default();
    let _ = poll(&mut rt.state, 0.1, &mut tx);
    let _ = poll(&mut rt.state, 0.2, &mut tx);
    assert_eq!(
        rt.state.logs().len(),
        logs,
        "no live node VM work after failed start"
    );
    assert!(scene.content_id().is_some());
}

#[test]
fn failed_initial_nested_scripted_element_cleanup_exits_bottom_up() {
    let temp = TempDir::new("ext-generation-node-nested-initial");
    let tool = temp.path().join("tool");
    let script = r##"
const ui = require("@rune/ui");
const nodes = require("@app/nodes");
const scene = nodes.list();
const bg = scene.nodes.find((n) => n.kind === "background");
const parent = nodes.attachElement(bg.id, "renderParent", {}, {
  script: "node_nested.js",
  bounds: { x: -20, y: -20, width: 40, height: 40 },
});
console.log("nested-fail:" + JSON.stringify({ parent }));
throw new Error("initial nested fail");
module.exports = {
  render() { return ui.box({ key: "probe.world", w: 1, h: 1 }, []); },
  renderParent(view, props) { return ui.box({ w: 2, h: 2 }); },
};
"##;
    write_content_files(
        &tool,
        script,
        &[
            ("node_nested.js", GEN_NODE_NESTED_SOURCE),
            ("node_child.js", GEN_NODE_CHILD_SOURCE),
        ],
    );
    let paths = paths_with_tool(&temp, &tool);
    write_config(&paths.config, "{}\n");
    let state = State::with_paths(paths);
    let scene = state.root_scene.clone();
    let mut rt = runtime(state);
    assert!(rt.state.content().unwrap().error().is_some());
    rt.frame(0.0);
    assert!(gen_element_nodes(&rt.state).is_empty());
    assert_eq!(gen_log_count(&rt.state, "nested-parent-enter"), 1);
    assert_eq!(gen_log_count(&rt.state, "nested-child-enter"), 1);
    assert_eq!(gen_log_count(&rt.state, "nested-child-ready"), 1);
    let logs = rt.state.logs();
    let child_exit = logs
        .iter()
        .position(|line| line.contains("nested-child-exit"))
        .expect("child exit cleanup");
    let parent_exit = logs
        .iter()
        .position(|line| line.contains("nested-parent-exit"))
        .expect("parent exit cleanup");
    assert!(
        child_exit < parent_exit,
        "nested stale VM cleanup exits bottom-up: {logs:?}"
    );
    let log_len = logs.len();
    let mut tx = rune::Tx::default();
    let _ = poll(&mut rt.state, 0.1, &mut tx);
    let _ = poll(&mut rt.state, 0.2, &mut tx);
    assert_eq!(
        rt.state.logs().len(),
        log_len,
        "no live nested VMs after failed start"
    );
    assert!(scene.content_id().is_some());
}

const GEN_NODE_SIGNALS_SOURCE: &str = include_str!("fixtures/node_signals.js");

const SIGNALS_GEN_V1: &str = r##"
const ui = require("@rune/ui");
const nodes = require("@app/nodes");
const signals = require("@app/signals");
let ids = {};
function log(name, value) { console.log(name + ":" + JSON.stringify(value)); }
module.exports = {
  render() {
    const ok = signals.emit(ids.src, "tick", { from: "v1-render" });
    log("sig-v1-render-emit", { ok });
    return ui.box({ key: "probe.world", w: 1, h: 1 }, []);
  },
  renderPlain() { return ui.box({ w: 2, h: 2 }); },
  onV1Tick(payload) { log("sig-v1-tick", payload); },
  enter() {
    const bg = nodes.list().nodes.find((n) => n.kind === "background");
    ids.src = nodes.attachElement(bg.id, "renderPlain", {});
    ids.dst = nodes.attachElement(bg.id, "renderPlain", {});
    ids.card = nodes.attachElement(bg.id, "renderPlain", { tag: "old-card" }, {
      script: "node_signals.js",
      bounds: { x: -20, y: -20, width: 40, height: 40 },
    });
    const d1 = signals.declareSignal(ids.src, "tick");
    const c1 = signals.connect(ids.src, "tick", ids.dst, "onV1Tick");
    const c2 = signals.connect(ids.src, "tick", ids.card, "onPing");
    ids.connTick = c1;
    ids.connCard = c2;
    log("sig-v1-enter", { ids, d1, c1, c2 });
  },
  saveHotState() {
    return { src: ids.src, dst: ids.dst, card: ids.card, connTick: ids.connTick, connCard: ids.connCard };
  },
};
"##;

const SIGNALS_GEN_V2: &str = r##"
const ui = require("@rune/ui");
const nodes = require("@app/nodes");
const signals = require("@app/signals");
let ids = {};
let armedV2 = false;
let armSeq = 0;
function log(name, value) { console.log(name + ":" + JSON.stringify(value)); }
const bg = nodes.list().nodes.find((n) => n.kind === "background");
ids.src = nodes.attachElement(bg.id, "renderPlain", {});
ids.dst = nodes.attachElement(bg.id, "renderPlain", {});
module.exports = {
  loadHotState(old) {
    const declaredTop = signals.declareSignal(ids.src, "top");
    const hidden = {
      ports: signals.ports(old.src),
      cardPorts: signals.ports(old.card),
      declare: signals.declareSignal(old.src, "hidden"),
      emit: signals.emit(old.src, "tick", null),
      connect: signals.connect(ids.src, "top", old.dst, "onV2Top"),
      disconnect: signals.disconnect(old.connTick),
      connectionsBefore: signals.connections(),
    };
    const connTop = signals.connect(ids.src, "top", ids.dst, "onV2Top");
    const emittedTop = signals.emit(ids.src, "top", { top: true });
    log("sig-v2-top", { src: ids.src, dst: ids.dst, declaredTop, connTop, emittedTop, hidden });
  },
  render() {
    if (armedV2) {
      armedV2 = false;
      const ok = signals.emit(ids.src, "tick2", { from: "v2-render" });
      log("sig-v2-armed-emit", { ok });
    }
    return ui.box({ key: "probe.world", w: 1, h: 1 }, []);
  },
  renderPlain() { return ui.box({ w: 2, h: 2 }); },
  onV2Top(payload) { log("sig-v2-top-handler", payload); },
  onV2Tick(payload) { log("sig-v2-tick", payload); },
  enter() {
    const bg = nodes.list().nodes.find((n) => n.kind === "background");
    ids.card2 = nodes.attachElement(bg.id, "renderPlain", { tag: "new-card" }, {
      script: "node_signals.js",
      bounds: { x: -20, y: -20, width: 40, height: 40 },
    });
    const declaredTick2 = signals.declareSignal(ids.src, "tick2");
    const connTick2 = signals.connect(ids.src, "tick2", ids.dst, "onV2Tick");
    const connCard2 = signals.connect(ids.src, "tick2", ids.card2, "onPing");
    log("sig-v2-enter", { ids, declaredTick2, connTick2, connCard2 });
  },
  armV2() {
    armSeq += 1;
    nodes.setElement(ids.src, { props: { armSeq } });
    armedV2 = true;
    return true;
  },
  info() {
    return {
      ids,
      connections: signals.connections(),
      portsSrc: signals.ports(ids.src),
      portsCard: ids.card2 ? signals.ports(ids.card2) : [],
    };
  },
  disconnect(id) { return signals.disconnect(id); },
  emitTick2() { return signals.emit(ids.src, "tick2", { from: "query" }); },
};
"##;

const SIGNALS_GEN_V3_FAIL: &str = r##"
const ui = require("@rune/ui");
const nodes = require("@app/nodes");
const signals = require("@app/signals");
const bg = nodes.list().nodes.find((n) => n.kind === "background");
const src = nodes.attachElement(bg.id, "renderPlain", {});
const dst = nodes.attachElement(bg.id, "renderPlain", {});
const declared = signals.declareSignal(src, "v3sig");
const conn = signals.connect(src, "v3sig", dst, "onV3Candidate");
const emitted = signals.emit(src, "v3sig", { from: "v3" });
console.log("sig-v3-candidate:" + JSON.stringify({ src, dst, declared, conn, emitted }));
throw new Error("sig v3 reload boom");
module.exports = {
  render() { return ui.box({ key: "probe.world", w: 1, h: 1 }, []); },
  renderPlain() { return ui.box({ w: 2, h: 2 }); },
  onV3Candidate(payload) { console.log("sig-v3-handler:" + JSON.stringify(payload)); },
};
"##;

#[test]
fn signals_reload_commit_rollback_hidden_generation_and_node_vm_lockstep() {
    let temp = TempDir::new("ext-generation-signals");
    let tool = temp.path().join("tool");
    write_content(&tool, SIGNALS_GEN_V1);
    write_tool_file(&tool, "node_signals.js", GEN_NODE_SIGNALS_SOURCE);
    let paths = paths_with_tool(&temp, &tool);
    write_config(&paths.config, "{}\n");
    let state = State::with_paths(paths.clone());
    let scene = state.root_scene.clone();
    let mut rt = runtime(state);
    rt.frame(0.0);
    let v1 = log_json(&rt.state, "sig-v1-enter:");
    let v1_ids = &v1["ids"];
    let old_src = NodeId(v1_ids["src"].as_u64().unwrap());
    let old_dst = NodeId(v1_ids["dst"].as_u64().unwrap());
    let old_card = NodeId(v1_ids["card"].as_u64().unwrap());
    let old_conn_tick = v1["c1"].as_u64().unwrap();
    let old_conn_card = v1["c2"].as_u64().unwrap();
    assert!(scene.node(old_card).is_some());
    assert_eq!(gen_log_count(&rt.state, "sig-v1-render-emit"), 1);

    // Old-generation queued deliveries (from render) are pending here; V1 saveHotState passes
    // the old ids into V2 loadHotState, where candidate hidden-generation probes run before
    // commit while old elements still exist in the scene but are hidden from the candidate.
    write_content(&tool, SIGNALS_GEN_V2);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.content().unwrap().reload_count(), 1);
    assert!(scene.node(old_src).is_none());
    assert!(scene.node(old_dst).is_none());
    assert!(scene.node(old_card).is_none());

    // Old-generation queued deliveries and declarations/connections are gone; candidate
    // top-level declarations/connections/queued deliveries survive commit and deliver once.
    assert_eq!(gen_log_count(&rt.state, "sig-v1-tick"), 0);
    assert!(
        !rt.state
            .logs()
            .iter()
            .any(|line| { line.contains("node-signal-ping:") && line.contains("v1-render") })
    );
    let v2_top = log_json(&rt.state, "sig-v2-top:");
    let hidden = &v2_top["hidden"];
    assert_eq!(hidden["ports"], json!([]));
    assert_eq!(hidden["cardPorts"], json!([]));
    assert_eq!(hidden["declare"], json!(false));
    assert_eq!(hidden["emit"], json!(false));
    assert_eq!(hidden["connect"], Value::Null);
    assert_eq!(hidden["disconnect"], json!(false));
    assert_eq!(hidden["connectionsBefore"], json!([]));
    assert_eq!(v2_top["declaredTop"], json!(true));
    assert_eq!(v2_top["emittedTop"], json!(true));
    let conn_top = v2_top["connTop"].as_u64().unwrap();
    assert!(conn_top > old_conn_card);
    let top_handler = log_json(&rt.state, "sig-v2-top-handler:");
    assert_eq!(top_handler, json!({"top": true}));

    let v2_enter = log_json(&rt.state, "sig-v2-enter:");
    let v2_ids = &v2_enter["ids"];
    let new_src = NodeId(v2_ids["src"].as_u64().unwrap());
    let new_dst = NodeId(v2_ids["dst"].as_u64().unwrap());
    let new_card = NodeId(v2_ids["card2"].as_u64().unwrap());
    assert_ne!(new_card, old_card);
    let conn_tick2 = v2_enter["connTick2"].as_u64().unwrap();
    let conn_card2 = v2_enter["connCard2"].as_u64().unwrap();
    assert!(conn_top < conn_tick2 && conn_tick2 < conn_card2);
    let info = query_json(&rt.state, "info");
    assert_eq!(info["portsSrc"], json!(["tick2", "top"]));
    assert_eq!(info["portsCard"], json!(["out"]));
    let connections = info["connections"].as_array().expect("connections");
    assert_eq!(connections.len(), 3);
    for connection in connections {
        let id = connection["id"].as_u64().unwrap();
        assert!(id > old_conn_card, "old connection ids are not reused");
        assert_ne!(connection["sourceNodeId"], json!(old_src.0));
        assert_ne!(connection["targetNodeId"], json!(old_card.0));
    }
    assert_eq!(
        query_data(
            &rt.state,
            "disconnect",
            vec![Data::Integer(old_conn_tick as i64)],
        )
        .to_json(),
        json!(false)
    );
    assert_eq!(
        query_data(
            &rt.state,
            "disconnect",
            vec![Data::Integer(old_conn_card as i64)],
        )
        .to_json(),
        json!(false)
    );

    // Queue last-good generation deliveries during render, then attempt a failing reload.
    assert_eq!(query_json(&rt.state, "armV2"), json!(true));
    rt.frame(1.0 / 60.0);
    assert_eq!(gen_log_count(&rt.state, "sig-v2-armed-emit"), 1);
    assert_eq!(gen_log_count(&rt.state, "sig-v2-tick"), 0);
    assert_eq!(gen_log_count(&rt.state, "node-signal-ping"), 0);
    write_content(&tool, SIGNALS_GEN_V3_FAIL);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.content().unwrap().reload_count(), 1);
    assert!(
        rt.state
            .logs()
            .iter()
            .any(|line| line.contains("content reload failed"))
    );
    let v3 = log_json(&rt.state, "sig-v3-candidate:");
    let candidate_src = NodeId(v3["src"].as_u64().unwrap());
    let candidate_dst = NodeId(v3["dst"].as_u64().unwrap());
    let candidate_conn = v3["conn"].as_u64().unwrap();
    assert_eq!(v3["emitted"], json!(true));
    assert!(scene.node(candidate_src).is_none());
    assert!(scene.node(candidate_dst).is_none());
    assert_eq!(gen_log_count(&rt.state, "sig-v3-handler"), 0);
    // Rollback removes candidate-generation signal state and preserves last-good declarations,
    // connections, and the queued deliveries, which drain at the failed reload boundary.
    assert_eq!(gen_log_count(&rt.state, "sig-v2-tick"), 1);
    let tick_line = rt
        .state
        .logs()
        .into_iter()
        .find(|line| line.contains("sig-v2-tick:"))
        .unwrap();
    assert!(tick_line.contains("\"from\":\"v2-render\""), "{tick_line}");
    assert_eq!(gen_log_count(&rt.state, "node-signal-ping"), 1);
    let ping_line = rt
        .state
        .logs()
        .into_iter()
        .find(|line| line.contains("node-signal-ping:"))
        .unwrap();
    assert!(ping_line.contains(&format!("\"id\":{}", new_card.0)));
    assert!(ping_line.contains("\"from\":\"v2-render\""));
    assert!(
        !rt.state
            .logs()
            .iter()
            .any(|line| { line.contains("node-signal-ping:") && line.contains("v1-render") })
    );
    let info_after = query_json(&rt.state, "info");
    assert_eq!(info_after["portsSrc"], json!(["tick2", "top"]));
    assert_eq!(info_after["portsCard"], json!(["out"]));
    let ids_after: Vec<u64> = info_after["connections"]
        .as_array()
        .unwrap()
        .iter()
        .map(|connection| connection["id"].as_u64().unwrap())
        .collect();
    assert_eq!(ids_after, vec![conn_top, conn_tick2, conn_card2]);
    assert_eq!(
        query_data(
            &rt.state,
            "disconnect",
            vec![Data::Integer(candidate_conn as i64)],
        )
        .to_json(),
        json!(false)
    );
    assert_eq!(query_json(&rt.state, "emitTick2"), json!(true));
    assert_eq!(gen_log_count(&rt.state, "sig-v2-tick"), 2);
    assert_eq!(gen_log_count(&rt.state, "node-signal-ping"), 2);
    assert_eq!(
        gen_log_count(&rt.state, "node-signal-ping"),
        2,
        "old card VM never receives post-reload deliveries"
    );
    assert!(scene.node(new_src).is_some());
    assert!(scene.node(new_dst).is_some());
    assert!(scene.node(new_card).is_some());
}

const SIGNALS_GEN_INIT_FAIL: &str = r##"
const ui = require("@rune/ui");
const nodes = require("@app/nodes");
const signals = require("@app/signals");
const bg = nodes.list().nodes.find((n) => n.kind === "background");
const src = nodes.attachElement(bg.id, "renderPlain", {});
const dst = nodes.attachElement(bg.id, "renderPlain", {});
const declared = signals.declareSignal(src, "failInit");
const conn = signals.connect(src, "failInit", dst, "onFailInit");
const emitted = signals.emit(src, "failInit", { init: true });
console.log("sig-init-fail-candidate:" + JSON.stringify({ src, dst, declared, conn, emitted }));
throw new Error("sig init fail boom");
module.exports = {
  render() { return ui.box({ key: "probe.world", w: 1, h: 1 }, []); },
  renderPlain() { return ui.box({ w: 2, h: 2 }); },
  onFailInit(payload) { console.log("sig-init-fail-handler:" + JSON.stringify(payload)); },
};
"##;

const SIGNALS_GEN_RECOVERED: &str = r##"
const ui = require("@rune/ui");
const nodes = require("@app/nodes");
const signals = require("@app/signals");
let ids = {};
module.exports = {
  render() { return ui.box({ key: "probe.world", w: 1, h: 1 }, []); },
  renderPlain() { return ui.box({ w: 2, h: 2 }); },
  onRecovered(payload) { console.log("sig-recovered-handler:" + JSON.stringify(payload)); },
  enter() {
    const bg = nodes.list().nodes.find((n) => n.kind === "background");
    ids.src = nodes.attachElement(bg.id, "renderPlain", {});
    ids.dst = nodes.attachElement(bg.id, "renderPlain", {});
    const declared = signals.declareSignal(ids.src, "recovered");
    const conn = signals.connect(ids.src, "recovered", ids.dst, "onRecovered");
    const emitted = signals.emit(ids.src, "recovered", { recovered: true });
    console.log("sig-recovered-setup:" + JSON.stringify({
      ids, declared, conn, emitted, connections: signals.connections(),
    }));
  },
};
"##;

#[test]
fn signals_failed_initial_start_leaves_no_live_signal_state_and_recovers() {
    let temp = TempDir::new("ext-generation-signals-initial");
    let tool = temp.path().join("tool");
    write_content(&tool, SIGNALS_GEN_INIT_FAIL);
    let paths = paths_with_tool(&temp, &tool);
    write_config(&paths.config, "{}\n");
    let state = State::with_paths(paths);
    let scene = state.root_scene.clone();
    let mut rt = runtime(state);
    rt.frame(0.0);
    assert!(rt.state.content().unwrap().error().is_some());
    assert!(gen_element_nodes(&rt.state).is_empty());
    let candidate = log_json(&rt.state, "sig-init-fail-candidate:");
    assert_eq!(candidate["declared"], json!(true));
    assert_eq!(candidate["conn"].is_u64(), true);
    assert_eq!(candidate["emitted"], json!(true));
    assert_eq!(gen_log_count(&rt.state, "sig-init-fail-handler"), 0);
    let mut tx = rune::Tx::default();
    let _ = poll(&mut rt.state, 0.1, &mut tx);
    let _ = poll(&mut rt.state, 0.2, &mut tx);
    assert_eq!(gen_log_count(&rt.state, "sig-init-fail-handler"), 0);

    // Fixing the initial source reloads cleanly: the failed candidate's declarations,
    // connections, and queued delivery never deliver or leak into the new generation.
    write_content(&tool, SIGNALS_GEN_RECOVERED);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.content().unwrap().reload_count(), 1);
    assert_eq!(gen_log_count(&rt.state, "sig-init-fail-handler"), 0);
    let setup = log_json(&rt.state, "sig-recovered-setup:");
    assert_eq!(setup["declared"], json!(true));
    assert_eq!(setup["emitted"], json!(true));
    assert_eq!(setup["connections"].as_array().unwrap().len(), 1);
    assert_eq!(gen_log_count(&rt.state, "sig-recovered-handler"), 1);
    assert_eq!(gen_element_nodes(&rt.state).len(), 2);
    let _ = poll(&mut rt.state, 0.3, &mut tx);
    assert_eq!(gen_log_count(&rt.state, "sig-init-fail-handler"), 0);
    assert_eq!(gen_log_count(&rt.state, "sig-recovered-handler"), 1);
    assert!(scene.content_id().is_some());
}
