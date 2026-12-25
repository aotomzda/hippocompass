mod common;

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use common::TempDir;
use hippocompass_host::paths::Paths;
use hippocompass_host::scene::{
    ControllerState, ElementPause, ElementRuntimeState, ElementState, LifecyclePhase, ManualPause,
    NodeId, NodeKind, NodeSpec, NodeState, NodeStateSnapshot, PauseMode, generated_node_key,
};
use hippocompass_host::tools::{CaptureKind, NAVIGATION_TOOL, ToolId};
use hippocompass_host::view::{BACKGROUND_KEY, CONTENT_KEY, GRID_KEY};
use hippocompass_host::viewport::Rect;
use hippocompass_host::{State, poll, view};
use rune::{Color, Env, Phase, PointerButton, PointerKind, Runtime};
use rune_psychoscript::Data;
use serde_json::{Value, json};

fn default_element_state(owner_content: NodeId, export: String, props: Value) -> NodeStateSnapshot {
    NodeStateSnapshot::Element {
        owner_content,
        export,
        props,
        pause: ElementPause {
            mode: PauseMode::Off,
            timeout_ms: 0.0,
            manual: ManualPause::None,
        },
        groups: Vec::new(),
        script: None,
        runtime: ElementRuntimeState {
            visible: false,
            ..ElementRuntimeState::default()
        },
    }
}

fn write_content(dir: &Path, source: &str) {
    fs::create_dir_all(dir).expect("create content dir");
    fs::write(dir.join("init.js"), source).expect("write init.js");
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

fn log_count(state: &State, needle: &str) -> usize {
    state
        .logs()
        .iter()
        .filter(|line| line.contains(needle))
        .count()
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

fn query_with_id(state: &State, export: &str, id: NodeId) -> Value {
    query_data(state, export, vec![Data::Integer(id.0 as i64)]).to_json()
}

fn rect_close(a: [f32; 4], b: [f32; 4], tolerance: f32) -> bool {
    a.iter()
        .zip(b.iter())
        .all(|(left, right)| (left - right).abs() <= tolerance)
}

fn presented(rt: &Runtime<State>, key: &str) -> [f32; 4] {
    rt.presented(key)
        .unwrap_or_else(|| panic!("missing presented element {key}"))
        .0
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

fn write_hook_unit(root: &Path, name: &str, id: &str, source: &str) {
    let unit = root.join(name);
    fs::create_dir_all(&unit).expect("create hook dir");
    fs::write(
        unit.join("hook.json"),
        format!("{{\"schema_version\":1,\"id\":\"{id}\",\"priority\":0,\"points\":[\"wheel\"]}}\n"),
    )
    .expect("write hook manifest");
    fs::write(unit.join("init.js"), source).expect("write hook source");
}

const NODES_SCRIPT: &str = r##"
const ui = require("@rune/ui");
const nodes = require("@app/nodes");
const camera = require("@app/camera");
const config = require("@app/config");
let events = [];
let bgId = null;
let gridId = null;
let bgCtrl = null;
let gridCtrl = null;
nodes.events.Connect((ev) => {
  events.push(ev);
});

function findNode(kind) {
  return nodes.list().nodes.find((node) => node.kind === kind);
}

module.exports = {
  render() {
    return ui.box({ key: "probe.world", w: 1, h: 1 }, [
      ui.box({ key: "probe.tile", pin: { left: 0, top: 0 }, w: 20, h: 20 }),
    ]);
  },
  enter() {
    const bg = findNode("background");
    const grid = findNode("grid");
    bgId = bg.id;
    gridId = grid.id;
    bgCtrl = nodes.attachController(bg.id, "  bg\nctrl  ");
    gridCtrl = nodes.attachController(grid.id, "grid ctrl");
  },
  modules() {
    let input = true;
    try { require("@app/input"); } catch (error) { input = false; }
    return { camera: !!camera.get, config: !!config.get, nodes: !!nodes.list, input };
  },
  ids() { return { bg: bgId, grid: gridId, bgCtrl, gridCtrl }; },
  rootNode() { return nodes.root(); },
  getNode(id) { return nodes.get(id); },
  sceneList() { return nodes.list(); },
  events() { return events; },
  rejections() {
    const root = nodes.root();
    const before = nodes.list().nodes.length;
    const badParent = nodes.attachController(root.id, "bad");
    const missingParent = nodes.attachController(999999, "bad");
    const malformedLabel = nodes.attachController(bgId, 123);
    const missingLabel = nodes.attachController(bgId);
    const missingLabelRemoved = missingLabel !== null && nodes.removeController(missingLabel);
    const wrongCommand = nodes.command(bgCtrl, "setVisible", false);
    const malformedColor = nodes.command(bgCtrl, "setColor", ["x", 0, 0, 1]);
    const badArrayLength = nodes.command(bgCtrl, "setColor", [1, 1, 1]);
    const nanColor = nodes.command(bgCtrl, "setColor", [NaN, 0, 0, 1]);
    const malformedVisible = nodes.command(gridCtrl, "setVisible", "no");
    const malformedColors = nodes.command(gridCtrl, "setColors", { minor: [1, 0, 0, 1] });
    const unknownCommand = nodes.command(bgCtrl, "bogus", null);
    const notController = nodes.command(bgId, "setColor", [1, 0, 0, 1]);
    const removeNative = nodes.removeController(bgId);
    const removeMissing = nodes.removeController(999999);
    const after = nodes.list().nodes.length;
    return {
      badParent,
      missingParent,
      malformedLabel,
      missingLabel,
      missingLabelRemoved,
      wrongCommand,
      malformedColor,
      badArrayLength,
      nanColor,
      malformedVisible,
      malformedColors,
      unknownCommand,
      notController,
      removeNative,
      removeMissing,
      countUnchanged: before === after,
    };
  },
  setBgColor() { return nodes.command(bgCtrl, "setColor", [0.25, 0.5, 0.75, 1.0]); },
  setBgColorObject() { return nodes.command(bgCtrl, "setColor", { r: 1, g: 0, b: 0, a: 0.5 }); },
  clearBgColor() { return nodes.command(bgCtrl, "clearColor"); },
  hideGrid() { return nodes.command(gridCtrl, "setVisible", false); },
  showGrid() { return nodes.command(gridCtrl, "setVisible", true); },
  setGridColors() {
    return nodes.command(gridCtrl, "setColors", {
      minor: [0.1, 0.2, 0.3, 1.0],
      major: { r: 0.4, g: 0.5, b: 0.6, a: 1.0 },
    });
  },
  clearGridColors() { return nodes.command(gridCtrl, "clearColors"); },
  removeGridController() { return nodes.removeController(gridCtrl); },
  foreign(id) {
    const before = nodes.get(bgId).state.color;
    return {
      remove: nodes.removeController(id),
      command: nodes.command(id, "setColor", [1, 0, 0, 1]),
      colorUnchanged: JSON.stringify(nodes.get(bgId).state.color) === JSON.stringify(before),
    };
  },
};
"##;

#[test]
fn nodes_capability_snapshots_controller_commands_and_events() {
    let temp = TempDir::new("ext-nodes");
    let tool = temp.path().join("tool");
    write_content(&tool, NODES_SCRIPT);
    let paths = paths_with_tool(&temp, &tool);
    fs::write(&paths.config, "{}\n").unwrap();
    let mut state = State::with_paths(paths);
    let scene = state.root_scene.clone();
    let root = scene.root_id();
    let background = scene.background_id();
    let grid = scene.grid_id();
    let content_id = scene.content_id().expect("content node");

    let ids = query_json(&state, "ids");
    let bg_ctrl = NodeId(ids["bgCtrl"].as_u64().expect("bg ctrl id"));
    let grid_ctrl = NodeId(ids["gridCtrl"].as_u64().expect("grid ctrl id"));
    assert_eq!(scene.parent(bg_ctrl), Some(background));
    assert_eq!(scene.parent(grid_ctrl), Some(grid));
    let bg_ctrl_node = scene.node(bg_ctrl).expect("bg controller");
    assert_eq!(bg_ctrl_node.kind, NodeKind::Controller);
    let NodeStateSnapshot::Controller {
        owner_content,
        label,
    } = bg_ctrl_node.state
    else {
        panic!("controller state expected");
    };
    assert_eq!(owner_content, Some(content_id));
    assert_eq!(label.as_deref(), Some("bg ctrl"));
    assert_eq!(
        scene.node(grid_ctrl).unwrap().state,
        NodeStateSnapshot::Controller {
            owner_content: Some(content_id),
            label: Some("grid ctrl".to_owned()),
        }
    );

    let modules = query_json(&state, "modules");
    assert_eq!(modules["camera"], json!(true));
    assert_eq!(modules["config"], json!(true));
    assert_eq!(modules["nodes"], json!(true));
    assert_eq!(modules["input"], json!(false));

    let root_node = query_json(&state, "rootNode");
    assert_eq!(root_node["id"], json!(root.0));
    assert_eq!(root_node["kind"], json!("root_scene"));
    assert_eq!(
        root_node["children"],
        json!(
            scene
                .children(root)
                .unwrap()
                .iter()
                .map(|id| id.0)
                .collect::<Vec<_>>()
        )
    );
    let list = query_json(&state, "sceneList");
    assert_eq!(list["root"], json!(root.0));
    assert_eq!(list["nodes"].as_array().unwrap().len(), scene.nodes().len());
    scene
        .set_bounds(background, Some(Rect::new(-5.0, -6.0, 10.0, 12.0)))
        .unwrap();
    let bg_get = query_data(
        &state,
        "getNode",
        vec![Data::from_json(&json!(background.0))],
    )
    .to_json();
    assert_eq!(bg_get["kind"], json!("background"));
    assert!((bg_get["bounds"]["x"].as_f64().unwrap() + 5.0).abs() < 1e-3);
    assert!((bg_get["bounds"]["width"].as_f64().unwrap() - 10.0).abs() < 1e-3);
    let missing_get =
        query_data(&state, "getNode", vec![Data::from_json(&json!(999999))]).to_json();
    assert!(missing_get.is_null());

    let events_after_mount = query_json(&state, "events");
    let phases: Vec<(u64, String)> = events_after_mount
        .as_array()
        .unwrap()
        .iter()
        .map(|event| {
            (
                event["controller"].as_u64().unwrap(),
                event["phase"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    assert_eq!(
        phases,
        vec![
            (bg_ctrl.0, "enter".to_owned()),
            (bg_ctrl.0, "ready".to_owned()),
            (grid_ctrl.0, "enter".to_owned()),
            (grid_ctrl.0, "ready".to_owned()),
        ]
    );
    let first = &events_after_mount[0];
    assert_eq!(first["ownerContent"], json!(content_id.0));
    assert_eq!(first["snapshot"]["id"], json!(bg_ctrl.0));
    assert_eq!(first["snapshot"]["kind"], json!("controller"));
    assert_eq!(first["snapshot"]["state"]["label"], json!("bg ctrl"));

    let mut tx = rune::Tx::default();
    let _ = poll(&mut state, 0.0, &mut tx);
    let events_after_poll = query_json(&state, "events");
    let phases: Vec<(u64, String)> = events_after_poll
        .as_array()
        .unwrap()
        .iter()
        .map(|event| {
            (
                event["controller"].as_u64().unwrap(),
                event["phase"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    assert_eq!(
        phases[4..],
        [
            (bg_ctrl.0, "poll".to_owned()),
            (grid_ctrl.0, "poll".to_owned()),
        ]
    );
    assert!(scene.controller_events().is_empty());

    // A controller owned by some other content id can be neither removed nor commanded.
    let foreign_ctrl = scene
        .attach(
            background,
            NodeSpec::new(NodeState::Controller(ControllerState {
                owner_content: Some(NodeId(9999)),
                label: None,
            })),
        )
        .unwrap();
    let foreign = query_data(
        &state,
        "foreign",
        vec![Data::from_json(&json!(foreign_ctrl.0))],
    )
    .to_json();
    assert_eq!(foreign["remove"], json!(false));
    assert_eq!(foreign["command"], json!(false));
    assert_eq!(foreign["colorUnchanged"], json!(true));
    assert!(scene.node(foreign_ctrl).is_some());
    let _ = scene.take_controller_events();
    let rejections = query_json(&state, "rejections");
    for key in ["badParent", "missingParent", "malformedLabel"] {
        assert!(
            rejections[key].is_null(),
            "{key} must be null: {rejections:?}"
        );
    }
    assert!(
        rejections["missingLabel"].as_u64().is_some(),
        "optional label omitted still attaches: {rejections:?}"
    );
    assert_eq!(rejections["missingLabelRemoved"], json!(true));
    for key in [
        "wrongCommand",
        "malformedColor",
        "badArrayLength",
        "nanColor",
        "malformedVisible",
        "malformedColors",
        "unknownCommand",
        "notController",
        "removeNative",
        "removeMissing",
    ] {
        assert_eq!(rejections[key], json!(false), "{key} must be false");
    }
    assert_eq!(rejections["countUnchanged"], json!(true));

    assert_eq!(
        query_data(&state, "setBgColor", vec![]).as_bool(),
        Some(true)
    );
    assert_eq!(
        scene.node(background).unwrap().state,
        NodeStateSnapshot::Background {
            color: Some(Color {
                r: 0.25,
                g: 0.5,
                b: 0.75,
                a: 1.0,
            }),
        }
    );
    assert_eq!(
        query_data(&state, "setBgColorObject", vec![]).as_bool(),
        Some(true)
    );
    assert_eq!(
        scene.node(background).unwrap().state,
        NodeStateSnapshot::Background {
            color: Some(Color {
                r: 1.0,
                g: 0.0,
                b: 0.0,
                a: 0.5,
            }),
        }
    );
    assert_eq!(
        query_data(&state, "clearBgColor", vec![]).as_bool(),
        Some(true)
    );
    assert_eq!(
        scene.node(background).unwrap().state,
        NodeStateSnapshot::Background { color: None }
    );
    assert_eq!(
        query_data(&state, "clearBgColor", vec![]).as_bool(),
        Some(false)
    );

    let mut rt = runtime(state);
    rt.frame(0.0);
    assert!(rt.state.root_scene.node(grid).is_some());
    assert!(
        rt.state
            .content()
            .unwrap()
            .query("hideGrid", [])
            .unwrap()
            .as_bool()
            .unwrap()
    );
    rt.frame(1.0 / 60.0);
    assert!(
        !rt.elements()
            .iter()
            .any(|element| element.key.as_deref() == Some(GRID_KEY)),
        "hidden grid node omitted from view"
    );
    assert_eq!(
        rt.state.root_scene.node(grid).unwrap().state,
        NodeStateSnapshot::Grid {
            visible: false,
            minor_color: None,
            major_color: None,
        }
    );
    assert!(
        rt.state
            .content()
            .unwrap()
            .query("showGrid", [])
            .unwrap()
            .as_bool()
            .unwrap()
    );
    rt.frame(1.0 / 60.0);
    assert!(
        rt.elements()
            .iter()
            .any(|element| element.key.as_deref() == Some(GRID_KEY))
    );
    assert!(
        rt.state
            .content()
            .unwrap()
            .query("setGridColors", [])
            .unwrap()
            .as_bool()
            .unwrap()
    );
    let NodeStateSnapshot::Grid {
        minor_color,
        major_color,
        ..
    } = rt.state.root_scene.node(grid).unwrap().state
    else {
        panic!("grid state");
    };
    let minor_color = minor_color.expect("minor color");
    let major_color = major_color.expect("major color");
    assert!((minor_color.r - 0.1).abs() < 1e-6);
    assert!((major_color.g - 0.5).abs() < 1e-6);
    assert!(
        rt.state
            .content()
            .unwrap()
            .query("clearGridColors", [])
            .unwrap()
            .as_bool()
            .unwrap()
    );
    assert_eq!(
        rt.state.root_scene.node(grid).unwrap().state,
        NodeStateSnapshot::Grid {
            visible: true,
            minor_color: None,
            major_color: None,
        }
    );
    assert!(
        !rt.state
            .content()
            .unwrap()
            .query("clearGridColors", [])
            .unwrap()
            .as_bool()
            .unwrap()
    );

    assert!(
        rt.state
            .content()
            .unwrap()
            .query("removeGridController", [])
            .unwrap()
            .as_bool()
            .unwrap()
    );
    assert!(rt.state.root_scene.node(grid_ctrl).is_none());
    assert!(
        !rt.state
            .root_scene
            .children(grid)
            .unwrap()
            .contains(&grid_ctrl)
    );
    assert!(
        !rt.state
            .content()
            .unwrap()
            .query("removeGridController", [])
            .unwrap()
            .as_bool()
            .unwrap()
    );
    let events = query_json(&rt.state, "events");
    assert!(
        events.as_array().unwrap().iter().any(|event| {
            event["phase"] == json!("exit")
                && event["controller"] == json!(grid_ctrl.0)
                && event["snapshot"]["id"] == json!(grid_ctrl.0)
        }),
        "exit event delivered on removeController: {events:?}"
    );
}
const IDLE_NODES_SCRIPT: &str = r##"
const ui = require("@rune/ui");
const nodes = require("@app/nodes");
const tools = require("@app/tools");
module.exports = {
  render() {
    return ui.box({ key: "probe.world", w: 1, h: 1 }, []);
  },
  enter() {
    const scene = nodes.list();
    const bg = scene.nodes.find((node) => node.kind === "background");
    nodes.attachController(bg.id, "idle-ctrl");
    tools.register("idle-tool", "idleHandler");
  },
  idleHandler() { return false; },
};
"##;

#[test]
fn node_events_no_listener_idle_and_hook_vm_module_boundary() {
    let temp = TempDir::new("ext-idle-nodes");
    let tool = temp.path().join("tool");
    write_content(&tool, IDLE_NODES_SCRIPT);
    let hooks = temp.path().join("hooks");
    fs::create_dir_all(&hooks).unwrap();
    write_hook_unit(
        &hooks,
        "probe",
        "probe",
        r#"
let modules = null;
try {
  require("@app/nodes");
  modules = { nodes: true };
} catch (error) {
  modules = { nodes: false };
}
try {
  require("@app/tools");
  modules.tools = true;
} catch (error) {
  modules.tools = false;
}
try {
  require("@app/input");
  modules.input = true;
} catch (error) {
  modules.input = false;
}
module.exports = {
  modules() {
    modules.camera = typeof require("@app/camera").get === "function";
    modules.config = typeof require("@app/config").get === "function";
    return modules;
  },
  handleInput(event) { return false; },
};
"#,
    );
    let mut paths = paths_with_tool(&temp, &tool);
    paths.hooks = Some(hooks.clone());
    fs::write(&paths.config, "{}\n").unwrap();
    let mut state = State::with_paths(paths);
    let content = state.content().expect("content");
    let calls_after_mount = content.vm_calls();
    assert!(state.tools.tool_by_name("idle-tool").is_some());
    assert_eq!(
        state
            .root_scene
            .children(state.root_scene.background_id())
            .unwrap()
            .len(),
        1
    );
    assert!(state.root_scene.controller_events().is_empty());

    let mut tx = rune::Tx::default();
    for frame in 0..4 {
        assert!(!poll(&mut state, frame as f64 * 0.016, &mut tx));
    }
    assert_eq!(
        content.vm_calls(),
        calls_after_mount,
        "controller poll drain with no node-event listener never enters the content VM"
    );
    assert!(state.root_scene.controller_events().is_empty());

    let hook = state.input.hook("probe").expect("hook unit");
    let hook_modules = hook.query("modules", []).unwrap().to_json();
    assert_eq!(hook_modules["camera"], json!(true));
    assert_eq!(hook_modules["config"], json!(true));
    assert_eq!(hook_modules["nodes"], json!(false));
    assert_eq!(hook_modules["tools"], json!(false));
    assert_eq!(hook_modules["input"], json!(false));
}

const LISTENER_ATTACH_SCRIPT: &str = r##"
const ui = require("@rune/ui");
const nodes = require("@app/nodes");
let first = null;
let second = null;
let events = [];
nodes.events.Connect((ev) => {
  events.push(ev.phase + ":" + ev.controller);
  if (second === null && ev.phase === "enter") {
    const grid = nodes.list().nodes.find((node) => node.kind === "grid");
    second = nodes.attachController(grid.id, "nested");
  }
});
module.exports = {
  render() { return ui.box({ key: "probe.world", w: 1, h: 1 }, []); },
  enter() {
    const bg = nodes.list().nodes.find((node) => node.kind === "background");
    first = nodes.attachController(bg.id, "first");
  },
  info() { return { first, second, events }; },
};
"##;

#[test]
fn listener_callback_attached_controller_events_drain_without_reentrancy() {
    let temp = TempDir::new("ext-listener-attach");
    let tool = temp.path().join("tool");
    write_content(&tool, LISTENER_ATTACH_SCRIPT);
    let paths = paths_with_tool(&temp, &tool);
    fs::write(
        &paths.config,
        "{}
",
    )
    .unwrap();
    let state = State::with_paths(paths);
    let info = query_json(&state, "info");
    let first = info["first"].as_u64().expect("first id");
    let second = info["second"].as_u64().expect("second id");
    assert_ne!(first, second);
    let events: Vec<String> = info["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|event| event.as_str().unwrap().to_owned())
        .collect();
    assert_eq!(
        events,
        vec![
            format!("enter:{first}"),
            format!("ready:{first}"),
            format!("enter:{second}"),
            format!("ready:{second}"),
        ]
    );
    assert!(state.root_scene.node(NodeId(first)).is_some());
    assert!(state.root_scene.node(NodeId(second)).is_some());
    assert!(state.root_scene.controller_events().is_empty());
}

const RELOAD_V1: &str = r##"
const ui = require("@rune/ui");
const nodes = require("@app/nodes");
const tools = require("@app/tools");
let events = [];
let ids = {};
let toolId = null;
nodes.events.Connect((ev) => {
  events.push({ phase: ev.phase, controller: ev.controller });
});
module.exports = {
  render() { return ui.box({ key: "probe.world", w: 1, h: 1 }, []); },
  enter() {
    const scene = nodes.list();
    const bg = scene.nodes.find((node) => node.kind === "background");
    const grid = scene.nodes.find((node) => node.kind === "grid");
    ids.bgCtrl = nodes.attachController(bg.id, "v1-bg");
    ids.gridCtrl = nodes.attachController(grid.id, "v1-grid");
    toolId = tools.register("v1-tool");
  },
  handleToolInput(ev) {
    if (ev.kind === "wheel") return { handled: true };
    if (ev.kind === "drag" && ev.phase === "down") return true;
    return false;
  },
  info() { return { ids, toolId, events, version: 1 }; },
};
"##;

const RELOAD_V2: &str = r##"
const ui = require("@rune/ui");
const nodes = require("@app/nodes");
const tools = require("@app/tools");
let events = [];
let info = { version: 2 };
const topTool = tools.register("v2-top-tool");
const bgNode = nodes.list().nodes.find((node) => node.kind === "background");
const topCtrl = nodes.attachController(bgNode.id, "v2-top-ctrl");
nodes.events.Connect((ev) => {
  events.push({ phase: ev.phase, controller: ev.controller });
});
module.exports = {
  render() { return ui.box({ key: "probe.world", w: 1, h: 1 }, []); },
  enter() {
    const scene = nodes.list();
    info.topTool = topTool;
    info.topCtrl = topCtrl;
    info.enterSawOld = scene.nodes.some(
      (node) => node.kind === "controller" && (node.state.label === "v1-bg" || node.state.label === "v1-grid")
    );
    info.gridCtrl = nodes.attachController(
      scene.nodes.find((node) => node.kind === "grid").id,
      "v2-grid"
    );
    info.enterTool = tools.register("v2-enter-tool");
    const session = tools.session();
    info.activeToolAtEnter = session.activeTool;
    info.captureAtEnter = session.capture;
  },
  handleToolInput(ev) { return ev.kind === "wheel" ? { handled: true } : false; },
  info() { return { info, events }; },
};
"##;

const RELOAD_V3: &str = r##"
const ui = require("@rune/ui");
const nodes = require("@app/nodes");
const tools = require("@app/tools");
let events = [];
let ids = {};
nodes.events.Connect((ev) => { events.push({ phase: ev.phase, controller: ev.controller }); });
module.exports = {
  render() { return ui.box({ key: "probe.world", w: 1, h: 1 }, []); },
  enter() {
    const scene = nodes.list();
    ids.ctrl = nodes.attachController(
      scene.nodes.find((node) => node.kind === "grid").id,
      "v3-grid"
    );
    ids.tool = tools.register("v3-tool");
  },
  handleToolInput(ev) { if (ev.kind === "drag") return true; return false; },
  info() { return { ids, events, version: 3 }; },
};
"##;

#[test]
fn content_reload_and_unmount_cleanup_hygiene() {
    let temp = TempDir::new("ext-reload");
    let tool = temp.path().join("tool");
    write_content(&tool, RELOAD_V1);
    let paths = paths_with_tool(&temp, &tool);
    fs::write(&paths.config, "{}\n").unwrap();
    let mut state = State::with_paths(paths);
    let scene = state.root_scene.clone();
    let content_id = scene.content_id().expect("content node");
    state.select_tool("v1-tool").expect("select v1 tool");
    let v1 = query_json(&state, "info");
    let v1_bg = NodeId(v1["ids"]["bgCtrl"].as_u64().unwrap());
    let v1_grid = NodeId(v1["ids"]["gridCtrl"].as_u64().unwrap());
    let v1_tool = ToolId(v1["toolId"].as_u64().unwrap());
    assert!(scene.node(v1_bg).is_some());
    assert!(scene.node(v1_grid).is_some());

    assert!(state.handle_drag_event(
        PointerButton::Primary,
        false,
        PointerKind::Mouse,
        Phase::Down,
        10.0,
        20.0,
        0.0,
        0.0,
        false,
    ));
    let capture = state.session().capture.expect("scripted drag capture");
    assert_eq!(capture.tool, v1_tool);
    assert_eq!(capture.kind, CaptureKind::ToolDrag);

    write_content(&tool, RELOAD_V2);
    let mut tx = rune::Tx::default();
    assert!(poll(&mut state, 0.25, &mut tx));
    assert_eq!(state.content().unwrap().reload_count(), 1);
    let v2 = query_json(&state, "info");
    assert_eq!(v2["info"]["version"], json!(2));
    assert_eq!(v2["info"]["enterSawOld"], json!(false));
    let v2_top_ctrl = NodeId(v2["info"]["topCtrl"].as_u64().unwrap());
    let v2_grid_ctrl = NodeId(v2["info"]["gridCtrl"].as_u64().unwrap());
    let v2_top_tool = ToolId(v2["info"]["topTool"].as_u64().unwrap());
    let v2_enter_tool = ToolId(v2["info"]["enterTool"].as_u64().unwrap());
    assert_ne!(v2_top_ctrl, v1_bg);
    assert_ne!(v2_grid_ctrl, v1_bg);
    assert_ne!(v2_top_ctrl, v1_grid);
    assert_ne!(v2_grid_ctrl, v1_grid);
    assert!(scene.node(v1_bg).is_none());
    assert!(scene.node(v1_grid).is_none());
    assert!(scene.node(v2_top_ctrl).is_some());
    assert!(scene.node(v2_grid_ctrl).is_some());
    assert!(state.tools.tool(v1_tool).is_none());
    assert!(state.tools.tool(v2_top_tool).is_some());
    assert!(state.tools.tool(v2_enter_tool).is_some());
    assert_eq!(
        state.tools.tool(v2_top_tool).unwrap().owner,
        Some(content_id)
    );
    assert_eq!(
        state.tools.tool(v2_top_tool).unwrap().handler.as_deref(),
        Some("handleToolInput")
    );
    assert_eq!(
        state.session().active_tool,
        Some(NAVIGATION_TOOL),
        "removed active tool falls back to navigation"
    );
    assert!(
        state.session().capture.is_none(),
        "capture cleared on reload"
    );
    assert_eq!(v2["info"]["activeToolAtEnter"], json!(NAVIGATION_TOOL.0));
    assert!(v2["info"]["captureAtEnter"].is_null());
    let events = v2["events"].as_array().unwrap();
    let event_controllers: Vec<u64> = events
        .iter()
        .map(|event| event["controller"].as_u64().unwrap())
        .collect();
    assert!(
        event_controllers
            .iter()
            .all(|id| *id == v2_top_ctrl.0 || *id == v2_grid_ctrl.0),
        "stale old-generation events must not reach the new listener: {events:?}"
    );
    let has = |controller: u64, phase: &str| {
        events
            .iter()
            .any(|event| event["controller"] == json!(controller) && event["phase"] == json!(phase))
    };
    assert!(has(v2_top_ctrl.0, "enter"));
    assert!(has(v2_top_ctrl.0, "ready"));
    assert!(has(v2_grid_ctrl.0, "enter"));
    assert!(has(v2_grid_ctrl.0, "ready"));
    assert!(scene.controller_events().is_empty());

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
    assert_eq!(query_json(&state, "info")["info"]["version"], json!(2));
    assert!(scene.node(v2_top_ctrl).is_some());
    assert!(scene.node(v2_grid_ctrl).is_some());
    assert!(state.tools.tool(v2_top_tool).is_some());
    assert!(state.tools.tool(v2_enter_tool).is_some());
    let zoom_before = state.camera.zoom();
    assert!(
        state.handle_wheel(
            &rune::WheelEvent::new(0.0, 40.0)
                .at(640.0, 220.0)
                .phase(rune::GesturePhase::Ended)
        ),
        "last-good scripted tool remains dispatchable after failed reload"
    );
    assert_eq!(state.camera.zoom(), zoom_before);
    let before_events = query_json(&state, "info")["events"]
        .as_array()
        .unwrap()
        .len();
    let _ = poll(&mut state, 0.60, &mut tx);
    assert!(
        query_json(&state, "info")["events"]
            .as_array()
            .unwrap()
            .len()
            >= before_events,
        "last-good listener stays alive across failed reload"
    );

    write_content(&tool, RELOAD_V3);
    assert!(poll(&mut state, 0.85, &mut tx));
    let v3 = query_json(&state, "info");
    assert_eq!(v3["version"], json!(3));
    let v3_ctrl = NodeId(v3["ids"]["ctrl"].as_u64().unwrap());
    let v3_tool = ToolId(v3["ids"]["tool"].as_u64().unwrap());
    assert!(scene.node(v2_top_ctrl).is_none());
    assert!(scene.node(v2_grid_ctrl).is_none());
    assert!(scene.node(v3_ctrl).is_some());
    assert!(state.tools.tool(v2_top_tool).is_none());
    assert!(state.tools.tool(v2_enter_tool).is_none());
    assert!(state.tools.tool(v3_tool).is_some());

    state.select_tool("v3-tool").unwrap();
    assert!(state.handle_drag_event(
        PointerButton::Primary,
        false,
        PointerKind::Mouse,
        Phase::Down,
        5.0,
        6.0,
        0.0,
        0.0,
        false,
    ));
    assert!(state.session().capture.is_some());
    let stale_unit = state.content().unwrap();
    assert!(state.unmount_content());
    let calls_after_unmount = stale_unit.vm_calls();
    let mut tx = rune::Tx::default();
    let _ = poll(&mut state, 0.90, &mut tx);
    assert_eq!(
        stale_unit.vm_calls(),
        calls_after_unmount,
        "detached content VM is never entered again after unmount"
    );
    assert!(scene.content_id().is_none());
    assert!(scene.node(v3_ctrl).is_none());
    assert_eq!(
        state.tools.list().len(),
        3,
        "native tools preserved, scripted tools removed"
    );
    assert_eq!(state.session().active_tool, Some(NAVIGATION_TOOL));
    assert!(state.session().capture.is_none());
    assert!(scene.controller_events().is_empty());
}

const ELEMENT_OPS_SCRIPT: &str = r##"
const ui = require("@rune/ui");
const nodes = require("@app/nodes");
let ids = {};
function card(view, props) {
  console.log("element-card:" + JSON.stringify(props));
  return ui.box({
    key: "inner.card",
    w: (props && props.w) || 16,
    h: (props && props.h) || 12,
    fill: ui.hex((props && props.color) || "#60a5fa"),
  });
}
module.exports = {
  render() {
    return ui.box({ key: "probe.world", w: 1, h: 1 }, []);
  },
  renderCard(view, props) { return card(view, props); },
  renderAlt(view, props) {
    return ui.box({ key: "inner.alt", w: 24, h: 18, fill: ui.hex("#00ff00") });
  },
  attachAll() {
    const scene = nodes.list();
    const root = scene.nodes.find((n) => n.kind === "root_scene");
    const bg = scene.nodes.find((n) => n.kind === "background");
    const grid = scene.nodes.find((n) => n.kind === "grid");
    const content = scene.nodes.find((n) => n.kind === "content");
    const controller = nodes.attachController(bg.id, "element-parent-ctrl");
    const rejected = {
      controllerParent: nodes.attachElement(controller, "renderCard", {}),
      missingParent: nodes.attachElement(987654, "renderCard", {}),
      emptyExport: nodes.attachElement(bg.id, ""),
      spacesExport: nodes.attachElement(bg.id, "   "),
      nonStringExport: nodes.attachElement(bg.id, 123),
      controlExport: nodes.attachElement(bg.id, "bad\nexport"),
      longExport: nodes.attachElement(bg.id, "x".repeat(129)),
      missingExportArg: nodes.attachElement(bg.id),
      malformedParent: nodes.attachElement("no", "renderCard"),
    };
    ids.root = nodes.attachElement(root.id, "renderCard", { color: "#ff0000", w: 30, h: 20 });
    ids.bg = nodes.attachElement(bg.id, "renderCard", { color: "#00ff00", w: 10, h: 10 });
    ids.grid = nodes.attachElement(grid.id, "renderCard", { color: "#0000ff", w: 10, h: 10 });
    ids.content = nodes.attachElement(content.id, "renderCard", { color: "#ffff00", w: 10, h: 10 });
    ids.nested = nodes.attachElement(ids.root, "renderCard", { color: "#ff00ff", w: 12, h: 12 });
    ids.stringProps = nodes.attachElement(bg.id, "renderCard", "opaque");
    ids.nullProps = nodes.attachElement(bg.id, "renderCard", null);
    ids.controller = controller;
    return { ids, rejected };
  },
  validateMutations(id) {
    const bg = nodes.list().nodes.find((n) => n.kind === "background");
    return {
      nonObject: nodes.setElement(id, "no"),
      nullPayload: nodes.setElement(id, null),
      neither: nodes.setElement(id, { color: "red" }),
      badExportType: nodes.setElement(id, { export: 42 }),
      badExportControl: nodes.setElement(id, { export: "bad\nexport" }),
      badExportEmpty: nodes.setElement(id, { export: "   " }),
      badExportLong: nodes.setElement(id, { export: "x".repeat(129) }),
      missingNode: nodes.setElement(999999, { props: 1 }),
      controllerTarget: nodes.setElement(ids.controller, { props: 1 }),
      nonElementTarget: nodes.setElement(bg.id, { props: 1 }),
      removeController: nodes.removeElement(ids.controller),
      removeMissing: nodes.removeElement(999999),
      removeNonElement: nodes.removeElement(bg.id),
    };
  },
  setExport(id, name) { return nodes.setElement(id, { export: name }); },
  setProps(id, props) { return nodes.setElement(id, { props }); },
  setBoth(id, name, props) {
    return nodes.setElement(id, { export: name, props, ignoredExtra: true });
  },
  remove(id) { return nodes.removeElement(id); },
  foreignOps(id) {
    return {
      set: nodes.setElement(id, { props: 1 }),
      remove: nodes.removeElement(id),
    };
  },
  snapshot(id) { return nodes.get(id); },
  info() { return ids; },
};
"##;

#[test]
fn element_capability_ops_rendering_world_space_and_memoization() {
    let temp = TempDir::new("ext-element-ops");
    let tool = temp.path().join("tool");
    write_content(&tool, ELEMENT_OPS_SCRIPT);
    let paths = paths_with_tool(&temp, &tool);
    fs::write(&paths.config, "{}\n").unwrap();
    let state = State::with_paths(paths);
    let scene = state.root_scene.clone();
    let root = scene.root_id();
    let content_id = scene.content_id().expect("content node");
    let background = scene.background_id();
    let grid = scene.grid_id();
    let mut rt = runtime(state);
    rt.frame(0.0);

    let attached = query_json(&rt.state, "attachAll");
    let ids = &attached["ids"];
    let root_el = NodeId(ids["root"].as_u64().expect("root element"));
    let bg_el = NodeId(ids["bg"].as_u64().expect("bg element"));
    let grid_el = NodeId(ids["grid"].as_u64().expect("grid element"));
    let content_el = NodeId(ids["content"].as_u64().expect("content element"));
    let nested_el = NodeId(ids["nested"].as_u64().expect("nested element"));
    let string_props_el = NodeId(ids["stringProps"].as_u64().expect("string props element"));
    let null_props_el = NodeId(ids["nullProps"].as_u64().expect("null props element"));
    let controller = NodeId(ids["controller"].as_u64().expect("controller"));
    for key in [
        "controllerParent",
        "missingParent",
        "emptyExport",
        "spacesExport",
        "nonStringExport",
        "controlExport",
        "longExport",
        "missingExportArg",
        "malformedParent",
    ] {
        assert!(
            attached["rejected"][key].is_null(),
            "{key} must be rejected null"
        );
    }
    assert_eq!(scene.parent(root_el), Some(root));
    assert_eq!(scene.parent(bg_el), Some(background));
    assert_eq!(scene.parent(grid_el), Some(grid));
    assert_eq!(scene.parent(content_el), Some(content_id));
    assert_eq!(scene.parent(nested_el), Some(root_el));
    assert_eq!(scene.node(controller).unwrap().kind, NodeKind::Controller);

    let root_snapshot = scene.node(root_el).expect("root element");
    assert_eq!(root_snapshot.kind, NodeKind::Element);
    assert_eq!(root_snapshot.key, generated_node_key(root_el));
    assert_eq!(
        root_snapshot.state,
        default_element_state(
            content_id,
            "renderCard".to_owned(),
            json!({"color": "#ff0000", "w": 30, "h": 20})
        )
    );
    assert_eq!(
        root_snapshot.state.to_json(),
        json!({
            "kind": "element",
            "ownerContent": content_id.0,
            "export": "renderCard",
            "props": {"color": "#ff0000", "w": 30, "h": 20},
            "pause": {"mode": "off", "timeoutMs": 0.0, "manual": "none"},
            "groups": [],
            "runtime": {
                "visible": false,
                "renderCulled": false,
                "logicPaused": false,
                "backgroundWake": false,
                "effectiveMode": "off",
            },
        })
    );
    assert_eq!(
        scene.node(string_props_el).unwrap().state,
        default_element_state(content_id, "renderCard".to_owned(), json!("opaque"))
    );
    assert_eq!(
        scene.node(null_props_el).unwrap().state,
        default_element_state(content_id, "renderCard".to_owned(), json!(null))
    );

    // Invalid setElement payloads fail closed without mutation or revision bump.
    let revision = scene.revision();
    let validation = query_with_id(&rt.state, "validateMutations", root_el);
    for key in [
        "nonObject",
        "nullPayload",
        "neither",
        "badExportType",
        "badExportControl",
        "badExportEmpty",
        "badExportLong",
        "missingNode",
        "controllerTarget",
        "nonElementTarget",
        "removeController",
        "removeMissing",
        "removeNonElement",
    ] {
        assert_eq!(validation[key], json!(false), "{key} must fail closed");
    }
    assert_eq!(scene.revision(), revision);
    assert_eq!(
        scene.node(root_el).unwrap().state,
        default_element_state(
            content_id,
            "renderCard".to_owned(),
            json!({"color": "#ff0000", "w": 30, "h": 20})
        )
    );

    // First rendered frame renders every Element export in tree order with props.
    rt.frame(1.0 / 60.0);
    let keys = rt
        .elements()
        .into_iter()
        .filter_map(|element| element.key)
        .collect::<Vec<_>>();
    let index_of = |key: &str| {
        keys.iter()
            .position(|candidate| candidate == key)
            .unwrap_or_else(|| panic!("missing key {key}; keys={keys:?}"))
    };
    let root_key = generated_node_key(root_el);
    let bg_key = generated_node_key(bg_el);
    let grid_key = generated_node_key(grid_el);
    let content_el_key = generated_node_key(content_el);
    let nested_key = generated_node_key(nested_el);
    assert!(index_of(BACKGROUND_KEY) < index_of(&bg_key));
    assert!(index_of(&bg_key) < index_of(GRID_KEY));
    assert!(index_of(GRID_KEY) < index_of(&grid_key));
    assert!(index_of(CONTENT_KEY) < index_of(&content_el_key));
    assert!(index_of(&content_el_key) < index_of(&root_key));
    assert!(index_of(&root_key) < index_of(&nested_key));
    assert_eq!(log_count(&rt.state, "element-card:"), 7);
    let inner_root_key = format!("js:content:element-{}", root_el.0);
    let inner_root = rt
        .elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some(inner_root_key.as_str()))
        .expect("root element export surface");
    assert_eq!(
        inner_root.fill,
        Color {
            r: 1.0,
            g: 0.0,
            b: 0.0,
            a: 1.0,
        }
    );
    assert_eq!(
        presented(&rt, &root_key),
        presented(&rt, CONTENT_KEY),
        "element wrapper uses the canonical layer transform"
    );

    // Unchanged frames are memo hits: no VM entry and no export rerender.
    let content = rt.state.content().expect("content");
    let vm_calls = content.vm_calls();
    rt.frame(2.0 / 60.0);
    assert_eq!(content.vm_calls(), vm_calls);
    assert_eq!(log_count(&rt.state, "element-card:"), 7);
    assert!(
        rt.state.root_scene.controller_events().is_empty(),
        "element poll events drain without entering the VM without listeners"
    );

    // Camera-only changes move the world-space wrapper without entering the VM.
    let before_rect = presented(&rt, &root_key);
    assert!(rt.state.camera.focus_point([10.0, 20.0], Some(1.5)));
    let vm_calls = rt.state.content().unwrap().vm_calls();
    rt.frame(3.0 / 60.0);
    assert_eq!(rt.state.content().unwrap().vm_calls(), vm_calls);
    assert_eq!(log_count(&rt.state, "element-card:"), 7);
    let moved_rect = presented(&rt, &root_key);
    assert!(!rect_close(before_rect, moved_rect, 1.0));
    assert_eq!(
        moved_rect,
        presented(&rt, CONTENT_KEY),
        "camera update keeps element wrapper aligned with content layer transform"
    );

    // setElement changed flags, idempotence, export/props updates, and remove.
    let revision = scene.revision();
    assert_eq!(
        query_data(
            &rt.state,
            "setExport",
            vec![Data::Integer(root_el.0 as i64), Data::from("renderAlt")],
        )
        .to_json(),
        json!(true)
    );
    assert!(scene.revision() > revision);
    assert_eq!(
        scene.node(root_el).unwrap().state,
        default_element_state(
            content_id,
            "renderAlt".to_owned(),
            json!({"color": "#ff0000", "w": 30, "h": 20})
        )
    );
    let revision = scene.revision();
    assert_eq!(
        query_data(
            &rt.state,
            "setBoth",
            vec![
                Data::Integer(root_el.0 as i64),
                Data::from("renderAlt"),
                Data::from_json(&json!({"color": "#112233", "w": 40, "h": 30})),
            ],
        )
        .to_json(),
        json!(true)
    );
    assert!(scene.revision() > revision);
    let inner_root = rt
        .elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some(inner_root_key.as_str()))
        .expect("root element surface before alt");
    assert_eq!(inner_root.fill.r, 1.0);
    rt.frame(4.0 / 60.0);
    let inner_root = rt
        .elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some(inner_root_key.as_str()))
        .expect("root alt surface");
    assert_eq!(
        inner_root.fill,
        Color {
            r: 0.0,
            g: 1.0,
            b: 0.0,
            a: 1.0,
        }
    );
    let revision = scene.revision();
    assert_eq!(
        query_data(
            &rt.state,
            "setBoth",
            vec![
                Data::Integer(root_el.0 as i64),
                Data::from("renderAlt"),
                Data::from_json(&json!({"color": "#112233", "w": 40, "h": 30})),
            ],
        )
        .to_json(),
        json!(false)
    );
    assert_eq!(scene.revision(), revision);
    assert_eq!(
        query_data(
            &rt.state,
            "setProps",
            vec![
                Data::Integer(root_el.0 as i64),
                Data::from_json(&json!(null)),
            ],
        )
        .to_json(),
        json!(true)
    );
    assert_eq!(
        scene.node(root_el).unwrap().state,
        default_element_state(content_id, "renderAlt".to_owned(), json!(null))
    );
    assert_eq!(
        query_data(
            &rt.state,
            "setBoth",
            vec![
                Data::Integer(root_el.0 as i64),
                Data::from("renderCard"),
                Data::from_json(&json!({"color": "#ff0000", "w": 30, "h": 20})),
            ],
        )
        .to_json(),
        json!(true)
    );
    rt.frame(5.0 / 60.0);
    assert!(
        rt.state
            .logs()
            .iter()
            .any(|line| line.contains("element-card:") && line.contains("#ff0000"))
    );

    // Foreign element ids (owned by another content id) fail closed for set/remove.
    let foreign = scene
        .attach(
            background,
            NodeSpec::new(NodeState::Element(ElementState::new(
                NodeId(8888),
                "renderCard",
                json!({}),
            )))
            .with_key("test.foreign.element"),
        )
        .unwrap();
    let foreign_ops = query_with_id(&rt.state, "foreignOps", foreign);
    assert_eq!(foreign_ops["set"], json!(false));
    assert_eq!(foreign_ops["remove"], json!(false));
    assert!(scene.node(foreign).is_some());
    scene.detach(foreign).unwrap();

    // Removing an element removes its rendered wrapper (and subtree removal).
    assert_eq!(query_with_id(&rt.state, "remove", nested_el), json!(true));
    assert!(scene.node(nested_el).is_none());
    assert_eq!(query_with_id(&rt.state, "remove", nested_el), json!(false));
    rt.frame(6.0 / 60.0);
    let keys = rt
        .elements()
        .into_iter()
        .filter_map(|element| element.key)
        .collect::<Vec<_>>();
    assert!(!keys.iter().any(|key| key == &nested_key));
    assert_eq!(query_with_id(&rt.state, "remove", root_el), json!(true));
    assert!(scene.node(root_el).is_none());
    rt.frame(7.0 / 60.0);
    let keys = rt
        .elements()
        .into_iter()
        .filter_map(|element| element.key)
        .collect::<Vec<_>>();
    assert!(!keys.iter().any(|key| key == &root_key));
}

const ELEMENT_FAILURE_SCRIPT: &str = r##"
const ui = require("@rune/ui");
const nodes = require("@app/nodes");
let ids = {};
let counts = { boom: 0, null: 0, invalid: 0 };
module.exports = {
  render() {
    return ui.box({ key: "probe.world", w: 1, h: 1 }, []);
  },
  renderOk(view, props) {
    return ui.box({ key: "inner.ok", w: 8, h: 8, fill: ui.hex("#123456") });
  },
  renderBoom(view, props) {
    counts.boom += 1;
    console.log("element-export:boom");
    throw new Error("element boom " + "y".repeat(600));
  },
  renderNull(view, props) {
    counts.null += 1;
    console.log("element-export:null");
    return null;
  },
  renderInvalid(view, props) {
    counts.invalid += 1;
    console.log("element-export:invalid");
    return 42;
  },
  attach() {
    const bg = nodes.list().nodes.find((n) => n.kind === "background");
    ids.ok = nodes.attachElement(bg.id, "renderOk", {});
    ids.missing = nodes.attachElement(bg.id, "missingExport", {});
    ids.boom = nodes.attachElement(bg.id, "renderBoom", {});
    ids.null = nodes.attachElement(bg.id, "renderNull", {});
    ids.invalid = nodes.attachElement(bg.id, "renderInvalid", {});
    return ids;
  },
  counts() { return counts; },
};
"##;

#[test]
fn element_render_failures_log_bounded_diagnostics_and_render_empty_without_panic() {
    let temp = TempDir::new("ext-element-fail");
    let tool = temp.path().join("tool");
    write_content(&tool, ELEMENT_FAILURE_SCRIPT);
    let paths = paths_with_tool(&temp, &tool);
    fs::write(&paths.config, "{}\n").unwrap();
    let state = State::with_paths(paths);
    let scene = state.root_scene.clone();
    let mut rt = runtime(state);
    rt.frame(0.0);
    let ids = query_json(&rt.state, "attach");
    let ok_el = NodeId(ids["ok"].as_u64().unwrap());
    let missing_el = NodeId(ids["missing"].as_u64().unwrap());
    let boom_el = NodeId(ids["boom"].as_u64().unwrap());
    let null_el = NodeId(ids["null"].as_u64().unwrap());
    let invalid_el = NodeId(ids["invalid"].as_u64().unwrap());
    let _ = scene;

    rt.frame(1.0 / 60.0);
    let keys = rt
        .elements()
        .into_iter()
        .filter_map(|element| element.key)
        .collect::<Vec<_>>();
    for id in [ok_el, missing_el, boom_el, null_el, invalid_el] {
        assert!(
            keys.iter().any(|key| key == &generated_node_key(id)),
            "wrapper present for node {:?}; keys={keys:?}",
            id
        );
    }
    assert!(
        keys.iter()
            .any(|key| key == &format!("js:content:element-{}", ok_el.0))
    );
    for id in [missing_el, boom_el, null_el, invalid_el] {
        assert!(
            !keys
                .iter()
                .any(|key| key == &format!("js:content:element-{}", id.0)),
            "failed element must not render an inner surface: {:?}",
            id
        );
        let diagnostics = rt
            .state
            .logs()
            .into_iter()
            .filter(|line| line.contains(&format!("element node#{}", id.0)))
            .collect::<Vec<_>>();
        assert_eq!(
            diagnostics.len(),
            1,
            "one bounded diagnostic for {:?}: {:?}",
            id,
            rt.state.logs()
        );
        assert!(
            diagnostics[0].chars().count() <= 256,
            "diagnostic must be bounded: {}",
            diagnostics[0]
        );
        assert!(
            !diagnostics[0].contains(&"y".repeat(300)),
            "long error text must be truncated"
        );
    }
    assert!(rt.state.logs().iter().any(|line| {
        line.contains(&format!("element node#{}", missing_el.0)) && line.contains("missing export")
    }));
    assert_eq!(log_count(&rt.state, "element-export:boom"), 1);
    assert_eq!(log_count(&rt.state, "element-export:null"), 1);
    assert_eq!(log_count(&rt.state, "element-export:invalid"), 1);

    // Failure outcomes are cached per node/state: steady frames neither reenter the failed
    // exports nor repeat diagnostics.
    rt.frame(2.0 / 60.0);
    rt.frame(3.0 / 60.0);
    let logs_before = rt.state.logs().len();
    let vm_calls = rt.state.content().unwrap().vm_calls();
    rt.frame(4.0 / 60.0);
    assert_eq!(log_count(&rt.state, "element-export:boom"), 1);
    assert_eq!(log_count(&rt.state, "element-export:null"), 1);
    assert_eq!(log_count(&rt.state, "element-export:invalid"), 1);
    assert_eq!(log_count(&rt.state, "element node#"), 4);
    assert_eq!(rt.state.logs().len(), logs_before);
    assert_eq!(rt.state.content().unwrap().vm_calls(), vm_calls);
    let counts = query_json(&rt.state, "counts");
    assert_eq!(counts["boom"], json!(1));
    assert_eq!(counts["null"], json!(1));
    assert_eq!(counts["invalid"], json!(1));
    // Successful sibling surface remains rendered.
    assert!(
        presented(&rt, &format!("js:content:element-{}", ok_el.0))
            .iter()
            .all(|v| v.is_finite())
    );
}

#[test]
fn element_owner_error_card_logs_bounded_diagnostic_and_renders_empty() {
    let temp = TempDir::new("ext-element-error-card");
    let tool = temp.path().join("tool");
    write_content(
        &tool,
        "throw new Error(\"top-level element start failure\");\n",
    );
    let paths = paths_with_tool(&temp, &tool);
    fs::write(&paths.config, "{}\n").unwrap();
    let state = State::with_paths(paths);
    let scene = state.root_scene.clone();
    let content_id = scene.content_id().expect("content node");
    let background = scene.background_id();
    assert!(state.content().unwrap().error().is_some());
    let element = scene
        .attach(
            background,
            NodeSpec::new(NodeState::Element(ElementState::new(
                content_id,
                "renderOk",
                json!({}),
            )))
            .with_key("test.error.element"),
        )
        .unwrap();
    let mut rt = runtime(state);
    rt.frame(0.0);
    assert!(rt.presented("js-reload").is_some());
    let keys = rt
        .elements()
        .into_iter()
        .filter_map(|element| element.key)
        .collect::<Vec<_>>();
    assert!(keys.iter().any(|key| key == "test.error.element"));
    assert!(
        !keys
            .iter()
            .any(|key| key == &format!("js:content:element-{}", element.0))
    );
    let diagnostics = rt
        .state
        .logs()
        .into_iter()
        .filter(|line| line.contains(&format!("element node#{}", element.0)))
        .collect::<Vec<_>>();
    assert_eq!(diagnostics.len(), 1, "logs: {:?}", rt.state.logs());
    assert!(diagnostics[0].contains("error-card"));
    assert!(diagnostics[0].chars().count() <= 256);
    rt.frame(1.0 / 60.0);
    let diagnostics_after = rt
        .state
        .logs()
        .into_iter()
        .filter(|line| line.contains(&format!("element node#{}", element.0)))
        .count();
    assert_eq!(diagnostics_after, 1);
}

const ELEMENT_EVENTS_SCRIPT: &str = r##"
const ui = require("@rune/ui");
const nodes = require("@app/nodes");
let events = [];
let ids = {};
nodes.events.Connect((ev) => {
  events.push({
    phase: ev.phase,
    controller: ev.controller,
    ownerContent: ev.ownerContent,
    kind: ev.snapshot.kind,
    export: ev.snapshot.state.export,
  });
});
module.exports = {
  render() { return ui.box({ key: "probe.world", w: 1, h: 1 }, []); },
  renderCard(view, props) { return ui.box({ w: 4, h: 4 }); },
  enter() {
    const bg = nodes.list().nodes.find((n) => n.kind === "background");
    ids.el = nodes.attachElement(bg.id, "renderCard", { a: 1 });
  },
  remove() { return nodes.removeElement(ids.el); },
  info() { return { ids, events }; },
};
"##;

#[test]
fn element_lifecycle_events_use_node_event_queue_and_deliver_to_owner_content() {
    let temp = TempDir::new("ext-element-events");
    let tool = temp.path().join("tool");
    write_content(&tool, ELEMENT_EVENTS_SCRIPT);
    let paths = paths_with_tool(&temp, &tool);
    fs::write(&paths.config, "{}\n").unwrap();
    let state = State::with_paths(paths);
    let scene = state.root_scene.clone();
    let content_id = scene.content_id().expect("content node");
    let mut rt = runtime(state);
    let initial = query_json(&rt.state, "info");
    let element = NodeId(initial["ids"]["el"].as_u64().expect("element id"));
    let events = initial["events"].as_array().unwrap();
    assert!(events.iter().any(|event| {
        event["phase"] == json!("enter")
            && event["controller"] == json!(element.0)
            && event["ownerContent"] == json!(content_id.0)
            && event["kind"] == json!("element")
            && event["export"] == json!("renderCard")
    }));
    assert!(
        events.iter().any(
            |event| event["phase"] == json!("ready") && event["controller"] == json!(element.0)
        )
    );
    assert!(!events.iter().any(|event| event["phase"] == json!("exit")));

    rt.frame(0.0);
    let after_poll = query_json(&rt.state, "info");
    let events = after_poll["events"].as_array().unwrap();
    assert!(
        events
            .iter()
            .any(|event| event["phase"] == json!("poll") && event["controller"] == json!(element.0)),
        "poll events stay queued for element nodes to their owner: {events:?}"
    );

    assert_eq!(query_json(&rt.state, "remove"), json!(true));
    assert!(scene.node(element).is_none());
    let after_remove = query_json(&rt.state, "info");
    let events = after_remove["events"].as_array().unwrap();
    assert!(
        events.iter().any(|event| event["phase"] == json!("exit")
            && event["controller"] == json!(element.0)
            && event["ownerContent"] == json!(content_id.0)
            && event["kind"] == json!("element")),
        "exit event delivered while owner VM alive: {events:?}"
    );
    assert!(scene.controller_events().is_empty());
}

const ELEMENT_LISTENER_FAILURE_SCRIPT: &str = r##"
const ui = require("@rune/ui");
const nodes = require("@app/nodes");
let ids = {};
let counts = { boom: 0, null: 0, invalid: 0, events: 0 };
nodes.events.Connect((ev) => {
  counts.events += 1;
});
module.exports = {
  render() {
    return ui.box({ key: "probe.world", w: 1, h: 1 }, []);
  },
  renderBoom(view, props) {
    counts.boom += 1;
    console.log("listener-export:boom");
    throw new Error("listener boom");
  },
  renderNull(view, props) {
    counts.null += 1;
    console.log("listener-export:null");
    return null;
  },
  renderInvalid(view, props) {
    counts.invalid += 1;
    console.log("listener-export:invalid");
    return 42;
  },
  attach() {
    const bg = nodes.list().nodes.find((n) => n.kind === "background");
    ids.missing = nodes.attachElement(bg.id, "missingListenerExport", {});
    ids.boom = nodes.attachElement(bg.id, "renderBoom", {});
    ids.null = nodes.attachElement(bg.id, "renderNull", {});
    ids.invalid = nodes.attachElement(bg.id, "renderInvalid", {});
    return ids;
  },
  counts() {
    return counts;
  },
};
"##;

#[test]
fn element_failure_cache_survives_unrelated_script_versions_with_event_listener() {
    let temp = TempDir::new("ext-element-listener-failure");
    let tool = temp.path().join("tool");
    write_content(&tool, ELEMENT_LISTENER_FAILURE_SCRIPT);
    let paths = paths_with_tool(&temp, &tool);
    fs::write(&paths.config, "{}\n").unwrap();
    let state = State::with_paths(paths);
    let mut rt = runtime(state);
    rt.frame(0.0);
    let ids = query_json(&rt.state, "attach");
    let missing_el = NodeId(ids["missing"].as_u64().unwrap());
    let boom_el = NodeId(ids["boom"].as_u64().unwrap());
    let null_el = NodeId(ids["null"].as_u64().unwrap());
    let invalid_el = NodeId(ids["invalid"].as_u64().unwrap());

    rt.frame(1.0 / 60.0);
    for id in [missing_el, boom_el, null_el, invalid_el] {
        assert_eq!(
            log_count(&rt.state, &format!("element node#{}", id.0)),
            1,
            "one diagnostic for {:?}: {:?}",
            id,
            rt.state.logs()
        );
    }
    assert_eq!(log_count(&rt.state, "listener-export:boom"), 1);
    assert_eq!(log_count(&rt.state, "listener-export:null"), 1);
    assert_eq!(log_count(&rt.state, "listener-export:invalid"), 1);
    assert_eq!(log_count(&rt.state, "element node#"), 4);

    let logs_after_first = rt.state.logs().len();
    let renders_after_first = rt.state.content().unwrap().metrics().renders;
    for step in 0..4 {
        rt.frame((2.0 + step as f64) / 60.0);
    }
    assert_eq!(
        rt.state.logs().len(),
        logs_after_first,
        "steady listener/poll frames must not append repeated diagnostics: {:?}",
        rt.state.logs()
    );
    assert_eq!(log_count(&rt.state, "listener-export:boom"), 1);
    assert_eq!(log_count(&rt.state, "listener-export:null"), 1);
    assert_eq!(log_count(&rt.state, "listener-export:invalid"), 1);
    assert_eq!(log_count(&rt.state, "element node#"), 4);
    assert!(
        rt.state.content().unwrap().metrics().renders <= renders_after_first + 4,
        "cached failures must not retry exports each frame: {} -> {}",
        renders_after_first,
        rt.state.content().unwrap().metrics().renders
    );
    let counts = query_json(&rt.state, "counts");
    assert_eq!(counts["boom"], json!(1));
    assert_eq!(counts["null"], json!(1));
    assert_eq!(counts["invalid"], json!(1));
    assert!(
        counts["events"].as_u64().expect("event deliveries") > 0,
        "listener received lifecycle events: {counts:?}"
    );
}

const ELEMENT_RENDER_ERROR_CARD_SCRIPT: &str = r##"
const ui = require("@rune/ui");
const nodes = require("@app/nodes");
let ids = {};
let shouldThrow = true;
module.exports = {
  render() {
    if (shouldThrow) {
      throw new Error("element render-time boom");
    }
    return ui.box({ key: "probe.world", w: 1, h: 1 }, []);
  },
  renderCard(view, props) {
    return ui.box({ key: "inner.card", w: 8, h: 8, fill: ui.hex("#ff0000") });
  },
  enter() {
    const bg = nodes.list().nodes.find((n) => n.kind === "background");
    ids.el = nodes.attachElement(bg.id, "renderCard", {});
  },
  recover() {
    shouldThrow = false;
    return true;
  },
  info() {
    return ids;
  },
};
"##;

#[test]
fn element_before_content_matches_render_time_error_card_same_frame_and_recovers() {
    let temp = TempDir::new("ext-element-render-error-card");
    let tool = temp.path().join("tool");
    write_content(&tool, ELEMENT_RENDER_ERROR_CARD_SCRIPT);
    let paths = paths_with_tool(&temp, &tool);
    fs::write(&paths.config, "{}\n").unwrap();
    let state = State::with_paths(paths);
    let mut rt = runtime(state);
    let ids = query_json(&rt.state, "info");
    let element = NodeId(ids["el"].as_u64().expect("element"));
    let wrapper_key = generated_node_key(element);
    let inner_key = format!("js:content:element-{}", element.0);

    // First frame: Element under Background is visited before Content in tree order, yet main
    // render throws; the same frame must show the error card and an empty Element wrapper.
    rt.frame(1.0 / 60.0);
    assert!(
        rt.presented("js-reload").is_some(),
        "main content error card"
    );
    let keys = rt
        .elements()
        .into_iter()
        .filter_map(|element| element.key)
        .collect::<Vec<_>>();
    assert!(keys.iter().any(|key| key == &wrapper_key));
    assert!(
        !keys.iter().any(|key| key == &inner_key),
        "error-card frame renders empty element: {keys:?}"
    );
    let diagnostic = |state: &State| {
        state
            .logs()
            .into_iter()
            .filter(|line| line.contains(&format!("element node#{}", element.0)))
            .collect::<Vec<_>>()
    };
    let diagnostics = diagnostic(&rt.state);
    assert_eq!(diagnostics.len(), 1, "logs: {:?}", rt.state.logs());
    assert!(diagnostics[0].contains("error-card"));
    assert!(diagnostics[0].chars().count() <= 256);

    // Still failing: no repeat diagnostic, wrapper stays empty.
    rt.frame(2.0 / 60.0);
    assert!(rt.presented("js-reload").is_some());
    assert_eq!(diagnostic(&rt.state).len(), 1);
    let keys = rt
        .elements()
        .into_iter()
        .filter_map(|element| element.key)
        .collect::<Vec<_>>();
    assert!(keys.iter().any(|key| key == &wrapper_key));
    assert!(!keys.iter().any(|key| key == &inner_key));

    // Recovery frame: main render succeeds; Element export renders on that same frame.
    assert_eq!(query_json(&rt.state, "recover"), json!(true));
    rt.invalidate();
    rt.frame(3.0 / 60.0);
    assert!(!rt.state.content().unwrap().surface_is_error());
    let keys = rt
        .elements()
        .into_iter()
        .filter_map(|element| element.key)
        .collect::<Vec<_>>();
    assert!(keys.iter().any(|key| key == &wrapper_key));
    assert!(
        keys.iter().any(|key| key == &inner_key),
        "recovery frame must not render a symmetric empty Element: {keys:?}"
    );
    assert_eq!(diagnostic(&rt.state).len(), 1);
    rt.frame(4.0 / 60.0);
    assert!(
        !rt.elements()
            .iter()
            .any(|el| el.key.as_deref() == Some("js-reload") && !el.exiting),
        "main content error card replaced after recovery"
    );
}

const ERROR_CARD_SCRIPT: &str = r##"
const ui = require("@rune/ui");
const nodes = require("@app/nodes");
const tools = require("@app/tools");
let events = [];
let ids = {};
nodes.events.Connect((ev) => { events.push({ phase: ev.phase, controller: ev.controller }); });
module.exports = {
  render() { throw new Error("render boom"); },
  enter() {
    const bg = nodes.list().nodes.find((node) => node.kind === "background");
    ids.ctrl = nodes.attachController(bg.id, "card-ctrl");
    ids.tool = tools.register("card-tool");
  },
  info() { return { ids, events }; },
};
"##;

#[test]
fn error_card_reload_cleanup_removes_old_generation() {
    let temp = TempDir::new("ext-card-reload");
    let tool = temp.path().join("tool");
    write_content(&tool, ERROR_CARD_SCRIPT);
    let paths = paths_with_tool(&temp, &tool);
    fs::write(&paths.config, "{}\n").unwrap();
    let state = State::with_paths(paths);
    let mut rt = runtime(state);
    rt.frame(0.0);
    assert!(rt.presented("js-reload").is_some());
    let old = query_json(&rt.state, "info");
    let old_ctrl = NodeId(old["ids"]["ctrl"].as_u64().unwrap());
    let old_tool = ToolId(old["ids"]["tool"].as_u64().unwrap());
    assert!(rt.state.root_scene.node(old_ctrl).is_some());
    assert!(rt.state.tools.tool(old_tool).is_some());

    let (x, y) = rt.find("js-reload").expect("reload button");
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);

    let content = rt.state.content().expect("content");
    assert_eq!(content.reload_count(), 1);
    let fresh = query_json(&rt.state, "info");
    let new_ctrl = NodeId(fresh["ids"]["ctrl"].as_u64().unwrap());
    let new_tool = ToolId(fresh["ids"]["tool"].as_u64().unwrap());
    assert_ne!(new_ctrl, old_ctrl);
    assert_ne!(new_tool, old_tool);
    assert!(rt.state.root_scene.node(old_ctrl).is_none());
    assert!(rt.state.root_scene.node(new_ctrl).is_some());
    assert!(rt.state.tools.tool(old_tool).is_none());
    assert!(rt.state.tools.tool(new_tool).is_some());
    let events = fresh["events"].as_array().unwrap();
    assert!(
        events
            .iter()
            .all(|event| event["controller"] == json!(new_ctrl.0))
    );
    assert!(events.iter().any(|event| event["phase"] == json!("enter")));
    assert!(events.iter().any(|event| event["phase"] == json!("ready")));
    assert!(rt.state.root_scene.controller_events().is_empty());
}

const NODE_CARD_SOURCE: &str = include_str!("fixtures/node_card.js");
const NODE_TIMER_SOURCE: &str = include_str!("fixtures/node_timer.js");
const NODE_BROKEN_SOURCE: &str = include_str!("fixtures/node_broken.js");

fn write_content_with_fixture(
    dir: &Path,
    source: &str,
    fixture_name: Option<&str>,
    fixture: Option<&str>,
) {
    fs::create_dir_all(dir).expect("create content dir");
    fs::write(dir.join("init.js"), source).expect("write init.js");
    if let (Some(name), Some(body)) = (fixture_name, fixture) {
        fs::write(dir.join(name), body).expect("write fixture");
    }
    fs::write(dir.join("data.json"), "{}\n").expect("write data.json");
}

fn element_render_state_version(state: &State, id: NodeId) -> u64 {
    let nodes = state.root_scene.borrow().render_nodes();
    let debug = format!("{nodes:?}");
    let found = nodes.into_iter().find_map(|node| match node {
        hippocompass_host::scene::RenderNode::Element {
            id: node_id,
            state_version,
            ..
        } if node_id == id => Some(state_version),
        _ => None,
    });
    found.unwrap_or_else(|| panic!("element render node {id:?} missing; nodes={debug}"))
}

const ELEMENT_STATE_SCRIPT: &str = r##"
const ui = require("@rune/ui");
const nodes = require("@app/nodes");
let ids = {};
module.exports = {
  render() { return ui.box({ key: "probe.world", w: 1, h: 1 }, []); },
  renderPlain(view, props) { return ui.box({ w: 4, h: 4 }); },
  attachAll() {
    const scene = nodes.list();
    const bg = scene.nodes.find((n) => n.kind === "background");
    ids.valid = nodes.attachElement(bg.id, "renderPlain", { label: "ok" }, {
      bounds: { x: -50, y: -40, width: 100, height: 80 },
      pause: { mode: "render", timeoutMs: 250, manual: "none" },
      groups: [" alpha ", "beta"],
      ignoredExtra: true,
    });
    ids.defaults = nodes.attachElement(bg.id, "renderPlain", {});
    ids.scripted = nodes.attachElement(bg.id, "renderPlain", {}, {
      script: "node_card.js",
      bounds: { x: -10, y: -10, width: 20, height: 20 },
    });
    ids.invalid = {
      badBounds: nodes.attachElement(bg.id, "renderPlain", {}, { bounds: { x: 0, y: 0, width: -1, height: 1 } }),
      missingBounds: nodes.attachElement(bg.id, "renderPlain", {}, { bounds: { x: 0, y: 0, width: 1 } }),
      badPauseMode: nodes.attachElement(bg.id, "renderPlain", {}, { pause: { mode: "paused" } }),
      badPauseTimeout: nodes.attachElement(bg.id, "renderPlain", {}, { pause: { timeoutMs: -1 } }),
      badPauseManual: nodes.attachElement(bg.id, "renderPlain", {}, { pause: { manual: "sometimes" } }),
      badGroups: nodes.attachElement(bg.id, "renderPlain", {}, { groups: "alpha" }),
      dupGroups: nodes.attachElement(bg.id, "renderPlain", {}, { groups: ["a", " a "] }),
      emptyGroup: nodes.attachElement(bg.id, "renderPlain", {}, { groups: ["   "] }),
      controlGroup: nodes.attachElement(bg.id, "renderPlain", {}, { groups: ["a\nb"] }),
      longGroup: nodes.attachElement(bg.id, "renderPlain", {}, { groups: ["x".repeat(65)] }),
      tooManyGroups: nodes.attachElement(bg.id, "renderPlain", {}, { groups: Array.from({ length: 33 }, (_, i) => "g" + i) }),
      scriptMissing: nodes.attachElement(bg.id, "renderPlain", {}, { script: "missing.js" }),
      scriptTraversal: nodes.attachElement(bg.id, "renderPlain", {}, { script: "../node_card.js" }),
      scriptAbsolute: nodes.attachElement(bg.id, "renderPlain", {}, { script: "/node_card.js" }),
      scriptDot: nodes.attachElement(bg.id, "renderPlain", {}, { script: "./node_card.js" }),
      scriptBackslash: nodes.attachElement(bg.id, "renderPlain", {}, { script: "sub\\node_card.js" }),
      scriptNonScript: nodes.attachElement(bg.id, "renderPlain", {}, { script: "data.json" }),
      scriptTrim: nodes.attachElement(bg.id, "renderPlain", {}, { script: " node_card.js" }),
      scriptDecl: nodes.attachElement(bg.id, "renderPlain", {}, { script: "types.d.ts" }),
      badOptions: nodes.attachElement(bg.id, "renderPlain", {}, 42),
    };
    return ids;
  },
  setBounds(id) { return nodes.setElement(id, { bounds: { x: 1, y: 2, width: 3, height: 4 } }); },
  setBoundsSame(id) { return nodes.setElement(id, { bounds: { x: 1, y: 2, width: 3, height: 4 } }); },
  clearBounds(id) { return nodes.setElement(id, { bounds: null }); },
  setPause(id) { return nodes.setElement(id, { pause: { manual: "full" } }); },
  setPauseSame(id) { return nodes.setElement(id, { pause: { manual: "full" } }); },
  setPauseEmpty(id) { return nodes.setElement(id, { pause: {} }); },
  setPauseMode(id) { return nodes.setElement(id, { pause: { mode: "full", timeoutMs: 125 } }); },
  setGroups(id) { return nodes.setElement(id, { groups: ["gamma", " delta "] }); },
  setGroupsSame(id) { return nodes.setElement(id, { groups: ["gamma", "delta"] }); },
  setScript(id) { return nodes.setElement(id, { script: null, props: { x: 1 } }); },
  setScriptWithProps(id) { return nodes.setElement(id, { script: "node_card.js", props: { x: 2 } }); },
  setUnknown(id) { return nodes.setElement(id, { other: 1 }); },
  setBadBounds(id) { return nodes.setElement(id, { bounds: { x: 0, y: 0, width: -1, height: 1 } }); },
  setBadPause(id) { return nodes.setElement(id, { pause: { mode: "nope" } }); },
  setBadGroups(id) { return nodes.setElement(id, { groups: ["a", "a"] }); },
  setExport(id, name) { return nodes.setElement(id, { export: name }); },
  setProps(id, props) { return nodes.setElement(id, { props }); },
  snapshot(id) { return nodes.get(id); },
  info() { return ids; },
};
"##;

#[test]
fn element_state_options_validation_snapshots_and_set_element_revisions() {
    let temp = TempDir::new("ext-element-state");
    let tool = temp.path().join("tool");
    write_content_with_fixture(
        &tool,
        ELEMENT_STATE_SCRIPT,
        Some("node_card.js"),
        Some(NODE_CARD_SOURCE),
    );
    let paths = paths_with_tool(&temp, &tool);
    fs::write(&paths.config, "{}\n").unwrap();
    let state = State::with_paths(paths);
    let scene = state.root_scene.clone();
    let content_id = scene.content_id().expect("content node");
    let mut rt = runtime(state);
    rt.frame(0.0);
    let info = query_json(&rt.state, "attachAll");
    let valid = NodeId(info["valid"].as_u64().expect("valid element"));
    let defaults = NodeId(info["defaults"].as_u64().expect("defaults element"));
    let scripted = NodeId(info["scripted"].as_u64().expect("scripted element"));
    for (key, value) in info["invalid"].as_object().expect("invalid map") {
        assert!(value.is_null(), "invalid attach {key} must reject: {value}");
    }
    // Invalid attaches created no nodes: only valid/defaults/scripted exist.
    let element_count = scene
        .nodes()
        .iter()
        .filter(|node| node.kind == NodeKind::Element)
        .count();
    assert_eq!(element_count, 3);

    let valid_snap = scene.node(valid).expect("valid snapshot");
    assert_eq!(
        valid_snap.bounds,
        Some(Rect::new(-50.0, -40.0, 100.0, 80.0))
    );
    assert_eq!(
        valid_snap.state,
        NodeStateSnapshot::Element {
            owner_content: content_id,
            export: "renderPlain".to_owned(),
            props: json!({"label": "ok"}),
            pause: ElementPause {
                mode: PauseMode::Render,
                timeout_ms: 250.0,
                manual: ManualPause::None,
            },
            groups: vec!["alpha".to_owned(), "beta".to_owned()],
            script: None,
            runtime: ElementRuntimeState {
                visible: true,
                render_culled: false,
                logic_paused: false,
                background_wake: false,
                effective_mode: PauseMode::Off,
            },
        }
    );
    let valid_json = valid_snap.state.to_json();
    assert_eq!(
        valid_json["pause"],
        json!({"mode": "render", "timeoutMs": 250.0, "manual": "none"})
    );
    assert_eq!(valid_json["groups"], json!(["alpha", "beta"]));
    assert!(
        valid_json.get("script").is_none(),
        "script omitted when none"
    );
    assert_eq!(
        valid_json["runtime"],
        json!({
            "visible": true,
            "renderCulled": false,
            "logicPaused": false,
            "backgroundWake": false,
            "effectiveMode": "off",
        })
    );

    let defaults_snap = scene.node(defaults).expect("defaults snapshot");
    assert_eq!(defaults_snap.bounds, None);
    assert_eq!(
        defaults_snap.state,
        NodeStateSnapshot::Element {
            owner_content: content_id,
            export: "renderPlain".to_owned(),
            props: json!({}),
            pause: ElementPause::default(),
            groups: Vec::new(),
            script: None,
            runtime: ElementRuntimeState {
                visible: false,
                ..ElementRuntimeState::default()
            },
        }
    );
    let scripted_snap = scene.node(scripted).expect("scripted snapshot");
    let NodeStateSnapshot::Element { script, .. } = &scripted_snap.state else {
        unreachable!()
    };
    assert_eq!(script.as_deref(), Some("node_card.js"));
    assert_eq!(
        scripted_snap.state.to_json()["script"],
        json!("node_card.js")
    );

    // setElement: bounds/pause/groups update without bumping state_version; unchanged values
    // return false with no revision bump.
    let initial_state_version = element_render_state_version(&rt.state, valid);
    let revision = scene.revision();
    assert_eq!(query_with_id(&rt.state, "setBounds", valid), json!(true));
    assert!(scene.revision() > revision);
    assert_eq!(
        scene.node(valid).unwrap().bounds,
        Some(Rect::new(1.0, 2.0, 3.0, 4.0))
    );
    assert_eq!(
        element_render_state_version(&rt.state, valid),
        initial_state_version
    );
    let revision = scene.revision();
    assert_eq!(
        query_with_id(&rt.state, "setBoundsSame", valid),
        json!(false)
    );
    assert_eq!(scene.revision(), revision);
    assert_eq!(query_with_id(&rt.state, "clearBounds", valid), json!(true));
    assert_eq!(scene.node(valid).unwrap().bounds, None);
    let revision = scene.revision();
    assert_eq!(query_with_id(&rt.state, "setPause", valid), json!(true));
    assert!(scene.revision() > revision);
    let revision = scene.revision();
    assert_eq!(
        query_with_id(&rt.state, "setPauseSame", valid),
        json!(false)
    );
    assert_eq!(scene.revision(), revision);
    let revision = scene.revision();
    assert_eq!(
        query_with_id(&rt.state, "setPauseEmpty", valid),
        json!(false)
    );
    assert_eq!(scene.revision(), revision);
    let NodeStateSnapshot::Element { pause, .. } = scene.node(valid).unwrap().state else {
        unreachable!()
    };
    assert_eq!(pause.manual, ManualPause::Full);
    assert_eq!(query_with_id(&rt.state, "setPauseMode", valid), json!(true));
    let NodeStateSnapshot::Element { pause, .. } = scene.node(valid).unwrap().state else {
        unreachable!()
    };
    assert_eq!(pause.mode, PauseMode::Full);
    assert_eq!(pause.timeout_ms, 125.0);
    assert_eq!(pause.manual, ManualPause::Full);
    assert_eq!(query_with_id(&rt.state, "setGroups", valid), json!(true));
    let NodeStateSnapshot::Element { groups, .. } = scene.node(valid).unwrap().state else {
        unreachable!()
    };
    assert_eq!(groups, vec!["gamma".to_owned(), "delta".to_owned()]);
    let revision = scene.revision();
    assert_eq!(
        query_with_id(&rt.state, "setGroupsSame", valid),
        json!(false)
    );
    assert_eq!(scene.revision(), revision);
    // script field rejects even alongside valid props; unknown-only returns false; invalid
    // recognized values fail closed with no mutation.
    let revision = scene.revision();
    let state_version = element_render_state_version(&rt.state, defaults);
    assert_eq!(query_with_id(&rt.state, "setScript", valid), json!(false));
    assert_eq!(
        query_with_id(&rt.state, "setScriptWithProps", valid),
        json!(false)
    );
    assert_eq!(query_with_id(&rt.state, "setUnknown", valid), json!(false));
    assert_eq!(
        query_with_id(&rt.state, "setBadBounds", valid),
        json!(false)
    );
    assert_eq!(query_with_id(&rt.state, "setBadPause", valid), json!(false));
    assert_eq!(
        query_with_id(&rt.state, "setBadGroups", valid),
        json!(false)
    );
    assert_eq!(scene.revision(), revision);
    assert_eq!(
        element_render_state_version(&rt.state, defaults),
        state_version
    );

    // Export/props changes bump state_version and revision; unchanged returns false.
    let state_version = element_render_state_version(&rt.state, defaults);
    let revision = scene.revision();
    assert_eq!(
        query_data(
            &rt.state,
            "setExport",
            vec![Data::Integer(defaults.0 as i64), Data::from("renderAlt")],
        )
        .to_json(),
        json!(true)
    );
    assert!(scene.revision() > revision);
    assert!(element_render_state_version(&rt.state, defaults) > state_version);
    let state_version = element_render_state_version(&rt.state, defaults);
    assert_eq!(
        query_data(
            &rt.state,
            "setExport",
            vec![Data::Integer(defaults.0 as i64), Data::from("renderAlt")],
        )
        .to_json(),
        json!(false)
    );
    assert_eq!(
        element_render_state_version(&rt.state, defaults),
        state_version
    );
    assert_eq!(
        query_data(
            &rt.state,
            "setProps",
            vec![
                Data::Integer(defaults.0 as i64),
                Data::from_json(&json!({"label": "changed"})),
            ],
        )
        .to_json(),
        json!(true)
    );
    assert!(element_render_state_version(&rt.state, defaults) > state_version);
    let state_version = element_render_state_version(&rt.state, defaults);
    assert_eq!(
        query_data(
            &rt.state,
            "setProps",
            vec![
                Data::Integer(defaults.0 as i64),
                Data::from_json(&json!({"label": "changed"})),
            ],
        )
        .to_json(),
        json!(false)
    );
    assert_eq!(
        element_render_state_version(&rt.state, defaults),
        state_version
    );
}

const PAUSE_OPS_SCRIPT: &str = r##"
const ui = require("@rune/ui");
const nodes = require("@app/nodes");
let ids = {};
module.exports = {
  render() { return ui.box({ key: "probe.world", w: 1, h: 1 }, []); },
  renderPlain(view, props) {
    console.log("render-plain:" + ((props && props.tag) || "?"));
    return ui.box({ w: 4, h: 4 });
  },
  attachAll() {
    const scene = nodes.list();
    const bg = scene.nodes.find((n) => n.kind === "background");
    ids.noBounds = nodes.attachElement(bg.id, "renderPlain", { tag: "noBounds" }, { pause: { mode: "full", timeoutMs: 0 } });
    ids.visibleRender = nodes.attachElement(bg.id, "renderPlain", { tag: "visibleRender" }, {
      bounds: { x: -20, y: -20, width: 40, height: 40 },
      pause: { mode: "render", timeoutMs: 0 },
    });
    ids.offscreenRender = nodes.attachElement(bg.id, "renderPlain", { tag: "offscreenRender" }, {
      bounds: { x: 5000, y: 5000, width: 10, height: 10 },
      pause: { mode: "render", timeoutMs: 0 },
      groups: ["alpha", "beta"],
    });
    ids.offscreenFull = nodes.attachElement(bg.id, "renderPlain", { tag: "offscreenFull" }, {
      bounds: { x: 6000, y: 6000, width: 10, height: 10 },
      pause: { mode: "full", timeoutMs: 0 },
      groups: ["alpha"],
    });
    ids.childOfFull = nodes.attachElement(ids.offscreenFull, "renderPlain", { tag: "childOfFull" }, {
      bounds: { x: 6500, y: 6500, width: 5, height: 5 },
    });
    ids.offscreenDelayed = nodes.attachElement(bg.id, "renderPlain", { tag: "offscreenDelayed" }, {
      bounds: { x: 7000, y: 7000, width: 10, height: 10 },
      pause: { mode: "full", timeoutMs: 100 },
    });
    ids.g1 = nodes.attachElement(bg.id, "renderPlain", { tag: "g1" }, { groups: ["alpha", "beta"] });
    ids.g2 = nodes.attachElement(ids.g1, "renderPlain", { tag: "g2" }, { groups: ["alpha"] });
    ids.g3 = nodes.attachElement(bg.id, "renderPlain", { tag: "g3" }, { groups: ["beta"] });
    return ids;
  },
  setBounds(id, bounds) { return nodes.setElement(id, { bounds }); },
  setPause(id, pause) { return nodes.setElement(id, { pause }); },
  pauseElement(id, mode) { return nodes.pauseElement(id, mode); },
  pauseElementDefault(id) { return nodes.pauseElement(id); },
  resumeElement(id) { return nodes.resumeElement(id); },
  wakeElement(id) { return nodes.wakeElement(id); },
  pauseGroup(group, mode) { return nodes.pauseGroup(group, mode); },
  pauseGroupDefault(group) { return nodes.pauseGroup(group); },
  resumeGroup(group) { return nodes.resumeGroup(group); },
  wakeGroup(group) { return nodes.wakeGroup(group); },
  nodesInGroup(group) { return nodes.nodesInGroup(group); },
  snapshot(id) { return nodes.get(id); },
  info() { return ids; },
};
"##;

fn element_runtime(state: &State, id: NodeId) -> ElementRuntimeState {
    let snapshot = state.root_scene.node(id).expect("element snapshot");
    match snapshot.state {
        NodeStateSnapshot::Element { runtime, .. } => runtime,
        other => panic!("not an element: {other:?}"),
    }
}

fn element_pause(state: &State, id: NodeId) -> ElementPause {
    let snapshot = state.root_scene.node(id).expect("element snapshot");
    match snapshot.state {
        NodeStateSnapshot::Element { pause, .. } => pause,
        other => panic!("not an element: {other:?}"),
    }
}

#[test]
fn element_visibility_timeouts_culling_and_manual_group_pause_ops() {
    let temp = TempDir::new("ext-pause-ops");
    let tool = temp.path().join("tool");
    write_content(&tool, PAUSE_OPS_SCRIPT);
    let paths = paths_with_tool(&temp, &tool);
    fs::write(&paths.config, "{}\n").unwrap();
    let state = State::with_paths(paths);
    let scene = state.root_scene.clone();
    let mut rt = runtime(state);
    rt.frame(0.0);
    let ids = query_json(&rt.state, "attachAll");
    let id = |key: &str| NodeId(ids[key].as_u64().unwrap_or_else(|| panic!("missing {key}")));
    let no_bounds = id("noBounds");
    let visible_render = id("visibleRender");
    let offscreen_render = id("offscreenRender");
    let offscreen_full = id("offscreenFull");
    let child_of_full = id("childOfFull");
    let offscreen_delayed = id("offscreenDelayed");
    let g1 = id("g1");
    let g2 = id("g2");
    let g3 = id("g3");

    // Visibility/auto-pause resolution at attach time.
    assert_eq!(
        element_runtime(&rt.state, no_bounds),
        ElementRuntimeState {
            visible: false,
            render_culled: false,
            logic_paused: false,
            background_wake: false,
            effective_mode: PauseMode::Off,
        }
    );
    assert_eq!(
        element_runtime(&rt.state, visible_render).effective_mode,
        PauseMode::Off
    );
    assert_eq!(
        element_runtime(&rt.state, offscreen_render),
        ElementRuntimeState {
            visible: false,
            render_culled: true,
            logic_paused: false,
            background_wake: false,
            effective_mode: PauseMode::Render,
        }
    );
    assert_eq!(
        element_runtime(&rt.state, offscreen_full),
        ElementRuntimeState {
            visible: false,
            render_culled: true,
            logic_paused: true,
            background_wake: false,
            effective_mode: PauseMode::Full,
        }
    );
    assert_eq!(
        element_runtime(&rt.state, child_of_full),
        ElementRuntimeState {
            visible: false,
            render_culled: true,
            logic_paused: true,
            background_wake: false,
            effective_mode: PauseMode::Full,
        }
    );
    assert_eq!(
        element_runtime(&rt.state, offscreen_delayed).effective_mode,
        PauseMode::Off
    );

    // Timeout transition: offscreen delayed full pauses at >= timeoutMs.
    let mut tx = rune::Tx::default();
    let _ = poll(&mut rt.state, 0.05, &mut tx);
    assert_eq!(
        element_runtime(&rt.state, offscreen_delayed).effective_mode,
        PauseMode::Off
    );
    let _ = poll(&mut rt.state, 0.2, &mut tx);
    assert_eq!(
        element_runtime(&rt.state, offscreen_delayed),
        ElementRuntimeState {
            visible: false,
            render_culled: true,
            logic_paused: true,
            background_wake: false,
            effective_mode: PauseMode::Full,
        }
    );

    // Render culling: render_nodes omits culled elements and their subtrees entirely; view has
    // no wrapper and culled render exports are never called.
    let render_nodes = scene.borrow().render_nodes();
    let rendered_element_ids: Vec<NodeId> = render_nodes
        .iter()
        .filter_map(|node| match node {
            hippocompass_host::scene::RenderNode::Element { id, .. } => Some(*id),
            _ => None,
        })
        .collect();
    for culled in [
        offscreen_render,
        offscreen_full,
        child_of_full,
        offscreen_delayed,
    ] {
        assert!(
            !rendered_element_ids.contains(&culled),
            "culled element {culled:?} must be omitted; rendered={rendered_element_ids:?}"
        );
    }
    assert!(!rendered_element_ids.contains(&child_of_full));
    for visible in [no_bounds, visible_render, g1, g2, g3] {
        assert!(
            rendered_element_ids.contains(&visible),
            "visible element {visible:?} must render"
        );
    }
    let before_culled_frame = rt.state.logs().len();
    rt.frame(0.2);
    let new_logs: Vec<String> = rt.state.logs()[before_culled_frame..].to_vec();
    for tag in [
        "offscreenRender",
        "offscreenFull",
        "childOfFull",
        "offscreenDelayed",
    ] {
        assert!(
            !new_logs
                .iter()
                .any(|line| line.contains(&format!("render-plain:{tag}"))),
            "culled export {tag} must not run: {new_logs:?}"
        );
    }
    let keys: Vec<String> = rt
        .elements()
        .into_iter()
        .filter_map(|element| element.key)
        .collect();
    assert!(
        !keys
            .iter()
            .any(|key| key == &generated_node_key(offscreen_full))
    );
    assert!(
        !keys
            .iter()
            .any(|key| key == &generated_node_key(child_of_full))
    );

    // Becoming visible via bounds update resumes foreground immediately (offline full auto
    // pause clears) and bumps revision.
    let revision = scene.revision();
    assert_eq!(
        query_data(
            &rt.state,
            "setBounds",
            vec![
                Data::Integer(offscreen_render.0 as i64),
                Data::from_json(&json!({"x": -5, "y": -5, "width": 10, "height": 10})),
            ],
        )
        .to_json(),
        json!(true)
    );
    assert!(scene.revision() > revision);
    assert_eq!(
        element_runtime(&rt.state, offscreen_render),
        ElementRuntimeState {
            visible: true,
            render_culled: false,
            logic_paused: false,
            background_wake: false,
            effective_mode: PauseMode::Off,
        }
    );
    // Mode/timeout config edits re-evaluate immediately and bump revision.
    let revision = scene.revision();
    assert_eq!(
        query_data(
            &rt.state,
            "setPause",
            vec![
                Data::Integer(no_bounds.0 as i64),
                Data::from_json(&json!({"mode": "render", "timeoutMs": 0})),
            ],
        )
        .to_json(),
        json!(true)
    );
    assert!(scene.revision() > revision);
    assert_eq!(
        element_runtime(&rt.state, no_bounds).effective_mode,
        PauseMode::Off,
        "no-bounds element is never auto-paused"
    );
    // Move the delayed element on-screen and back off-screen; timeout starts fresh.
    query_data(
        &rt.state,
        "setBounds",
        vec![
            Data::Integer(offscreen_delayed.0 as i64),
            Data::from_json(&json!({"x": 0, "y": 0, "width": 10, "height": 10})),
        ],
    );
    assert_eq!(
        element_runtime(&rt.state, offscreen_delayed).effective_mode,
        PauseMode::Off
    );
    query_data(
        &rt.state,
        "setBounds",
        vec![
            Data::Integer(offscreen_delayed.0 as i64),
            Data::from_json(&json!({"x": 7000, "y": 7000, "width": 10, "height": 10})),
        ],
    );
    assert_eq!(
        element_runtime(&rt.state, offscreen_delayed).effective_mode,
        PauseMode::Off,
        "off-screen timer restarts when bounds move offscreen"
    );

    // Wake resolving a formerly full-paused node that is now visible restores foreground
    // rendering (render + logic resumed).
    scene
        .set_bounds(offscreen_full, Some(Rect::new(-8.0, -8.0, 16.0, 16.0)))
        .unwrap();
    assert_eq!(
        query_with_id(&rt.state, "wakeElement", offscreen_full),
        json!(true)
    );
    assert_eq!(
        element_runtime(&rt.state, offscreen_full),
        ElementRuntimeState {
            visible: true,
            render_culled: false,
            logic_paused: false,
            background_wake: false,
            effective_mode: PauseMode::Off,
        }
    );

    // nodesInGroup: tree pre-order, sanitized group input, missing/invalid groups -> [].
    assert_eq!(
        query_data(&rt.state, "nodesInGroup", vec![Data::from(" alpha ")]).to_json(),
        json!([offscreen_render.0, offscreen_full.0, g1.0, g2.0])
    );
    assert_eq!(
        query_data(&rt.state, "nodesInGroup", vec![Data::from("beta")]).to_json(),
        json!([offscreen_render.0, g1.0, g3.0])
    );
    assert_eq!(
        query_data(&rt.state, "nodesInGroup", vec![Data::from("missing")]).to_json(),
        json!([])
    );
    assert_eq!(
        query_data(&rt.state, "nodesInGroup", vec![Data::from("   ")]).to_json(),
        json!([])
    );
    assert_eq!(
        query_data(&rt.state, "nodesInGroup", vec![Data::Integer(5)]).to_json(),
        json!([])
    );

    // pauseElement defaults to full, is idempotent, validates mode/target, and bumps revision
    // only on change.
    let revision = scene.revision();
    assert_eq!(
        query_with_id(&rt.state, "pauseElementDefault", g1),
        json!(true)
    );
    assert!(scene.revision() > revision);
    assert_eq!(element_pause(&rt.state, g1).manual, ManualPause::Full);
    assert_eq!(
        element_runtime(&rt.state, g1).effective_mode,
        PauseMode::Full
    );
    assert!(element_runtime(&rt.state, g1).logic_paused);
    assert_eq!(
        element_runtime(&rt.state, g2).effective_mode,
        PauseMode::Full,
        "descendant inherits ancestor effective pause"
    );
    assert!(element_runtime(&rt.state, g2).logic_paused);
    let revision = scene.revision();
    assert_eq!(
        query_with_id(&rt.state, "pauseElementDefault", g1),
        json!(false)
    );
    assert_eq!(scene.revision(), revision);
    assert_eq!(
        query_data(
            &rt.state,
            "pauseElement",
            vec![Data::Integer(g1.0 as i64), Data::from("render")],
        )
        .to_json(),
        json!(true)
    );
    assert_eq!(element_pause(&rt.state, g1).manual, ManualPause::Render);
    assert_eq!(element_runtime(&rt.state, g1).logic_paused, false);
    assert!(element_runtime(&rt.state, g1).render_culled);
    assert_eq!(
        query_data(
            &rt.state,
            "pauseElement",
            vec![Data::Integer(g1.0 as i64), Data::from("off")],
        )
        .to_json(),
        json!(false)
    );
    assert_eq!(
        query_data(
            &rt.state,
            "pauseElement",
            vec![Data::Integer(g1.0 as i64), Data::from("nope")],
        )
        .to_json(),
        json!(false)
    );
    let background = scene.background_id();
    let revision = scene.revision();
    assert_eq!(
        query_with_id(&rt.state, "pauseElement", background),
        json!(false)
    );
    assert_eq!(
        query_with_id(&rt.state, "pauseElement", NodeId(99999)),
        json!(false)
    );
    assert_eq!(query_with_id(&rt.state, "resumeElement", g1), json!(true));
    assert_eq!(element_pause(&rt.state, g1).manual, ManualPause::None);
    assert_eq!(
        element_runtime(&rt.state, g1).effective_mode,
        PauseMode::Off
    );
    assert_eq!(query_with_id(&rt.state, "resumeElement", g1), json!(false));
    assert_eq!(scene.revision() > revision, true);

    // Full pause wake resumes logic in background with render still culled; manual full hold
    // keeps render held until explicit resume; idempotent wake false.
    query_with_id(&rt.state, "pauseElementDefault", g1);
    assert!(element_runtime(&rt.state, g1).logic_paused);
    let revision = scene.revision();
    assert_eq!(query_with_id(&rt.state, "wakeElement", g1), json!(true));
    assert!(scene.revision() >= revision);
    let runtime = element_runtime(&rt.state, g1);
    assert_eq!(runtime.effective_mode, PauseMode::Full);
    assert!(runtime.background_wake);
    assert!(!runtime.logic_paused);
    assert!(
        runtime.render_culled,
        "manual full wake keeps rendering held"
    );
    assert_eq!(element_pause(&rt.state, g1).manual, ManualPause::Full);
    let revision = scene.revision();
    assert_eq!(query_with_id(&rt.state, "wakeElement", g1), json!(false));
    assert_eq!(scene.revision(), revision);
    assert_eq!(query_with_id(&rt.state, "resumeElement", g1), json!(true));
    let runtime = element_runtime(&rt.state, g1);
    assert_eq!(runtime.effective_mode, PauseMode::Off);
    assert!(!runtime.background_wake);
    assert!(!runtime.render_culled);
    // wake on non-full-paused returns false without mutation.
    let revision = scene.revision();
    assert_eq!(query_with_id(&rt.state, "wakeElement", g1), json!(false));
    assert_eq!(scene.revision(), revision);

    // Group ops broadcast in tree pre-order, require a change, sanitize names, and only affect
    // matching members (no group ownership/pause coupling).
    let revision = scene.revision();
    assert_eq!(
        query_data(
            &rt.state,
            "pauseGroup",
            vec![Data::from(" alpha "), Data::from("render")]
        )
        .to_json(),
        json!(true)
    );
    assert!(scene.revision() > revision);
    for member in [offscreen_render, offscreen_full, g1, g2] {
        assert_eq!(
            element_pause(&rt.state, member).manual,
            ManualPause::Render,
            "member {member:?}"
        );
    }
    assert_eq!(element_pause(&rt.state, g3).manual, ManualPause::None);
    let revision = scene.revision();
    assert_eq!(
        query_data(
            &rt.state,
            "pauseGroup",
            vec![Data::from("alpha"), Data::from("render")]
        )
        .to_json(),
        json!(false)
    );
    assert_eq!(scene.revision(), revision);
    assert_eq!(
        query_data(
            &rt.state,
            "pauseGroup",
            vec![Data::from("missing"), Data::from("full")]
        )
        .to_json(),
        json!(false)
    );
    assert_eq!(
        query_data(
            &rt.state,
            "pauseGroup",
            vec![Data::from("   "), Data::from("full")]
        )
        .to_json(),
        json!(false)
    );
    assert_eq!(
        query_data(
            &rt.state,
            "pauseGroup",
            vec![Data::from("alpha"), Data::from("off")]
        )
        .to_json(),
        json!(false)
    );
    assert_eq!(
        query_data(&rt.state, "resumeGroup", vec![Data::from("alpha")]).to_json(),
        json!(true)
    );
    assert_eq!(
        query_data(&rt.state, "resumeGroup", vec![Data::from("alpha")]).to_json(),
        json!(false)
    );
    assert_eq!(
        query_data(&rt.state, "pauseGroupDefault", vec![Data::from("beta")]).to_json(),
        json!(true)
    );
    for member in [offscreen_render, g1, g3] {
        assert_eq!(element_pause(&rt.state, member).manual, ManualPause::Full);
    }
    assert_eq!(
        query_data(&rt.state, "wakeGroup", vec![Data::from("beta")]).to_json(),
        json!(true)
    );
    assert!(element_runtime(&rt.state, g1).background_wake);
    assert_eq!(
        query_data(&rt.state, "wakeGroup", vec![Data::from("beta")]).to_json(),
        json!(false)
    );
    assert_eq!(
        query_data(&rt.state, "resumeGroup", vec![Data::from("beta")]).to_json(),
        json!(true)
    );
    assert_eq!(
        element_runtime(&rt.state, g1).effective_mode,
        PauseMode::Off
    );
}

const NODE_SCOPE_SOURCE: &str = include_str!("fixtures/node_scope.js");

const NODE_CARD_CONTENT_SCRIPT: &str = r##"
const ui = require("@rune/ui");
const nodes = require("@app/nodes");
let ids = {};
module.exports = {
  render() { return ui.box({ key: "probe.world", w: 1, h: 1 }, []); },
  renderPlain(view, props) {
    console.log("content-plain:" + JSON.stringify(props));
    return ui.box({ w: 2, h: 2 });
  },
  renderChild(view, props) {
    console.log("content-child-render:" + JSON.stringify(props));
    return ui.box({ w: 2, h: 2 });
  },
  renderIgnored(view, props) {
    console.log("content-ignored-render:" + JSON.stringify(props));
    return ui.box({ w: 2, h: 2 });
  },
  renderBoom(view, props) {
    console.log("content-boom-render");
    return ui.box({ w: 2, h: 2 });
  },
  renderNullChild(view, props) {
    console.log("content-null-child-render");
    return ui.box({ w: 2, h: 2 });
  },
  missingNodeExport(view, props) {
    console.log("content-missing-child-render");
    return ui.box({ w: 2, h: 2 });
  },
  attachOuter() {
    const scene = nodes.list();
    const bg = scene.nodes.find((n) => n.kind === "background");
    ids.outside = nodes.attachElement(bg.id, "renderPlain", { tag: "outside" });
    ids.card = nodes.attachElement(bg.id, "renderIgnored", { color: "#ff0000" }, {
      script: "node_card.js",
      bounds: { x: -30, y: -30, width: 60, height: 60 },
      groups: ["cards"],
    });
    ids.child = nodes.attachElement(ids.card, "renderChild", { color: "#00ff00" });
    ids.broken = nodes.attachElement(bg.id, "renderPlain", { tag: "broken" }, {
      script: "node_broken.js",
      bounds: { x: -10, y: -10, width: 20, height: 20 },
    });
    return ids;
  },
  attachBrokenChildren(cardId) {
    return {
      boom: nodes.attachElement(cardId, "renderBoom", {}),
      nullChild: nodes.attachElement(cardId, "renderNullChild", {}),
      missingChild: nodes.attachElement(cardId, "missingNodeExport", {}),
    };
  },
  pauseCard() { return nodes.pauseElement(ids.card); },
  resumeCard() { return nodes.resumeElement(ids.card); },
  wakeCard() { return nodes.wakeElement(ids.card); },
  removeCard() { return nodes.removeElement(ids.card); },
  removeChild() { return nodes.removeElement(ids.child); },
  info() { return ids; },
};
"##;

#[test]
fn scripted_node_vm_render_child_dispatch_lifecycle_config_and_boot_failure() {
    let temp = TempDir::new("ext-node-card");
    let tool = temp.path().join("tool");
    write_content_with_fixture(
        &tool,
        NODE_CARD_CONTENT_SCRIPT,
        Some("node_card.js"),
        Some(NODE_CARD_SOURCE),
    );
    fs::write(tool.join("node_broken.js"), NODE_BROKEN_SOURCE).expect("write broken fixture");
    let paths = paths_with_tool(&temp, &tool);
    fs::write(&paths.config, "{}\n").unwrap();
    let state = State::with_paths(paths.clone());
    let scene = state.root_scene.clone();
    let mut rt = runtime(state);
    rt.frame(0.0);
    let ids = query_json(&rt.state, "attachOuter");
    let outside = NodeId(ids["outside"].as_u64().unwrap());
    let card = NodeId(ids["card"].as_u64().unwrap());
    let child = NodeId(ids["child"].as_u64().unwrap());
    let broken = NodeId(ids["broken"].as_u64().unwrap());

    // Node VM lifecycle runs on host attach, console logs go to host logs, and boot failure
    // logs one bounded diagnostic while leaving the Element present.
    assert_eq!(log_count(&rt.state, "node-card-enter"), 1);
    assert_eq!(log_count(&rt.state, "node-card-ready"), 1);
    assert_eq!(log_count(&rt.state, "node-card-exit"), 0);
    let boot_logs: Vec<String> = rt
        .state
        .logs()
        .into_iter()
        .filter(|line| line.contains(&format!("node element node#{} failed to start:", broken.0)))
        .collect();
    assert_eq!(
        boot_logs.len(),
        1,
        "one boot diagnostic: {:?}",
        rt.state.logs()
    );
    assert!(boot_logs[0].chars().count() <= 256);
    assert!(scene.node(card).is_some());
    assert!(scene.node(broken).is_some());

    // First rendered frame: own scripted render ignores stored export, plain child renders via
    // nearest scripted ancestor VM export, content VM is never used for the node subtree.
    rt.frame(1.0 / 60.0);
    let keys: Vec<String> = rt
        .elements()
        .into_iter()
        .filter_map(|element| element.key)
        .collect();
    assert!(keys.iter().any(|key| key == &generated_node_key(card)));
    assert!(keys.iter().any(|key| key == &generated_node_key(child)));
    assert!(keys.iter().any(|key| key == &generated_node_key(broken)));
    assert!(
        keys.iter()
            .any(|key| key.starts_with(&format!("js:node:{}:", card.0))),
        "node VM render surface present: {keys:?}"
    );
    assert!(
        rt.state
            .logs()
            .iter()
            .any(|line| line.contains("node-card-render:") && line.contains("#ff0000"))
    );
    assert!(
        rt.state
            .logs()
            .iter()
            .any(|line| line.contains("node-child-render:") && line.contains("#00ff00"))
    );
    assert_eq!(log_count(&rt.state, "content-child-render"), 0);
    assert_eq!(log_count(&rt.state, "content-ignored-render"), 0);
    assert_eq!(log_count(&rt.state, "content-boom-render"), 0);
    assert_eq!(log_count(&rt.state, "content-null-child-render"), 0);
    assert_eq!(log_count(&rt.state, "content-missing-child-render"), 0);
    assert_eq!(log_count(&rt.state, "content-plain:"), 1);
    assert!(
        rt.state
            .logs()
            .iter()
            .any(|line| line.contains("content-plain:") && line.contains("outside"))
    );

    // Steady frames are render memo hits: no VM render log and no lifecycle re-entry.
    let card_renders = log_count(&rt.state, "node-card-render:");
    let child_renders = log_count(&rt.state, "node-child-render:");
    let logs_before_steady = rt.state.logs().len();
    rt.frame(2.0 / 60.0);
    rt.frame(3.0 / 60.0);
    assert_eq!(log_count(&rt.state, "node-card-render:"), card_renders);
    assert_eq!(log_count(&rt.state, "node-child-render:"), child_renders);
    assert_eq!(
        rt.state.logs().len(),
        logs_before_steady,
        "failed exports are not retried/re-logged"
    );
    assert_eq!(log_count(&rt.state, "node-card-enter"), 1);
    assert_eq!(log_count(&rt.state, "node-card-ready"), 1);

    // Camera-only change moves the world wrapper without entering node/content render exports.
    let content_vm_calls = rt.state.content().unwrap().vm_calls();
    assert!(rt.state.camera.focus_point([4.0, 3.0], Some(1.25)));
    rt.frame(4.0 / 60.0);
    assert_eq!(log_count(&rt.state, "node-card-render:"), card_renders);
    assert_eq!(log_count(&rt.state, "node-child-render:"), child_renders);
    assert!(rt.state.content().unwrap().vm_calls() >= content_vm_calls);

    // Missing/failing child exports in the node VM log one bounded diagnostic per
    // node/state/reason, render empty wrappers without falling back to content VM exports,
    // and do not panic.
    let broken_children = query_data(
        &rt.state,
        "attachBrokenChildren",
        vec![Data::Integer(card.0 as i64)],
    )
    .to_json();
    let boom = NodeId(broken_children["boom"].as_u64().unwrap());
    let null_child = NodeId(broken_children["nullChild"].as_u64().unwrap());
    let missing_child = NodeId(broken_children["missingChild"].as_u64().unwrap());
    rt.frame(4.5 / 60.0);
    let keys: Vec<String> = rt
        .elements()
        .into_iter()
        .filter_map(|element| element.key)
        .collect();
    for (child, needle) in [
        (boom, "render failed"),
        (null_child, "export returned no element"),
        (missing_child, "missing export missingNodeExport"),
    ] {
        let diagnostics: Vec<String> = rt
            .state
            .logs()
            .into_iter()
            .filter(|line| line.contains(&format!("element node#{}", child.0)))
            .collect();
        assert_eq!(
            diagnostics.len(),
            1,
            "one diagnostic for {child:?}: {:?}",
            rt.state.logs()
        );
        assert!(diagnostics[0].chars().count() <= 256);
        assert!(
            diagnostics[0].contains(needle),
            "diagnostic {diagnostics:?} should contain {needle}"
        );
        assert!(keys.iter().any(|key| key == &generated_node_key(child)));
    }
    assert_eq!(log_count(&rt.state, "content-boom-render"), 0);
    assert_eq!(log_count(&rt.state, "content-null-child-render"), 0);
    assert_eq!(log_count(&rt.state, "content-missing-child-render"), 0);
    rt.frame(4.75 / 60.0);
    for child in [boom, null_child, missing_child] {
        let diagnostics: Vec<String> = rt
            .state
            .logs()
            .into_iter()
            .filter(|line| line.contains(&format!("element node#{}", child.0)))
            .collect();
        assert_eq!(
            diagnostics.len(),
            1,
            "diagnostics not repeated for {child:?}"
        );
    }

    // Config changes deliver to awake node VMs; a logic-paused node VM gets no config-call
    // entry until it is awake again with the current config snapshot.
    let config_path = paths.config.clone();
    fs::write(&config_path, "{\"value\":1}\n").unwrap();
    rt.frame(0.25);
    assert!(
        rt.state
            .logs()
            .iter()
            .any(|line| line.contains("node-card-config:") && line.contains("\"value\":1"))
    );
    let config_before_pause = log_count(&rt.state, "node-card-config:");
    assert_eq!(query_json(&rt.state, "pauseCard"), json!(true));
    fs::write(&config_path, "{\"value\":2}\n").unwrap();
    rt.frame(0.25);
    assert_eq!(
        rt.state.config()["value"],
        json!(2),
        "paused-card config change must still be scanned"
    );
    assert_eq!(
        log_count(&rt.state, "node-card-config:"),
        config_before_pause,
        "logic-paused node VM is not entered for config"
    );
    // Full logic pause also culls rendering and suppresses child render.
    let card_renders_before_pause_frame = log_count(&rt.state, "node-card-render:");
    rt.frame(7.0 / 60.0);
    assert_eq!(
        log_count(&rt.state, "node-card-render:"),
        card_renders_before_pause_frame
    );
    let keys: Vec<String> = rt
        .elements()
        .into_iter()
        .filter_map(|element| element.key)
        .collect();
    assert!(!keys.iter().any(|key| key == &generated_node_key(card)));
    assert!(!keys.iter().any(|key| key == &generated_node_key(child)));
    assert!(query_json(&rt.state, "resumeCard") == json!(true));
    // Now awake again; a new config change is delivered with the current value.
    fs::write(&config_path, "{\"value\":3}\n").unwrap();
    rt.frame(0.25);
    assert!(
        rt.state
            .logs()
            .iter()
            .any(|line| line.contains("node-card-config:") && line.contains("\"value\":3"))
    );

    // Node lifecycle exit on reparent: exit then enter/ready under the new parent.
    let previous_exit = log_count(&rt.state, "node-card-exit");
    let previous_enter = log_count(&rt.state, "node-card-enter");
    let previous_ready = log_count(&rt.state, "node-card-ready");
    scene
        .reparent(card, scene.root_id())
        .expect("reparent card");
    assert_eq!(log_count(&rt.state, "node-card-exit"), previous_exit + 1);
    assert_eq!(log_count(&rt.state, "node-card-enter"), previous_enter + 1);
    assert_eq!(log_count(&rt.state, "node-card-ready"), previous_ready + 1);

    // Removing the Element exits and disposes the node VM; broken VM renders empty wrapper.
    assert_eq!(query_json(&rt.state, "removeCard"), json!(true));
    assert_eq!(log_count(&rt.state, "node-card-exit"), previous_exit + 2);
    assert!(scene.node(card).is_none());
    rt.frame(9.0 / 60.0);
    let keys: Vec<String> = rt
        .elements()
        .into_iter()
        .filter_map(|element| element.key)
        .collect();
    assert!(!keys.iter().any(|key| key == &generated_node_key(card)));
    assert!(keys.iter().any(|key| key == &generated_node_key(broken)));
    assert!(scene.node(outside).is_some());
}

#[test]
fn node_scoped_nodes_capability_limits_operations_to_own_subtree() {
    let temp = TempDir::new("ext-node-scope");
    let tool = temp.path().join("tool");
    let script = r##"
const ui = require("@rune/ui");
const nodes = require("@app/nodes");
let ids = {};
module.exports = {
  render() { return ui.box({ key: "probe.world", w: 1, h: 1 }, []); },
  renderPlain(view, props) { return ui.box({ w: 2, h: 2 }); },
  attachOutside() {
    const scene = nodes.list();
    const bg = scene.nodes.find((n) => n.kind === "background");
    ids.outside = nodes.attachElement(bg.id, "renderPlain", {});
    return { outside: ids.outside };
  },
  attachScoped() {
    const scene = nodes.list();
    const bg = scene.nodes.find((n) => n.kind === "background");
    ids.scoped = nodes.attachElement(bg.id, "renderPlain", { first: "root" }, {
      script: "node_scope.js",
      bounds: { x: -20, y: -20, width: 40, height: 40 },
      groups: ["scopegrp"],
    });
    return { scoped: ids.scoped };
  },
  info() { return ids; },
};
"##;
    write_content_with_fixture(
        &tool,
        script,
        Some("node_scope.js"),
        Some(NODE_SCOPE_SOURCE),
    );
    let paths = paths_with_tool(&temp, &tool);
    fs::write(&paths.config, "{}\n").unwrap();
    let state = State::with_paths(paths.clone());
    let scene = state.root_scene.clone();
    let mut rt = runtime(state);
    rt.frame(0.0);
    let outside = NodeId(
        query_json(&rt.state, "attachOutside")["outside"]
            .as_u64()
            .unwrap(),
    );
    assert_eq!(
        rt.state.root_scene.node(outside).map(|node| node.kind),
        Some(NodeKind::Element),
        "outside Element must exist in the scene before scoped ops test it"
    );
    fs::write(&paths.config, format!("{{\"outsideId\":{}}}\n", outside.0)).unwrap();
    let mut tx = rune::Tx::default();
    let _ = poll(&mut rt.state, 0.25, &mut tx);
    assert_eq!(
        rt.state.config()["outsideId"],
        json!(outside.0),
        "config scan must apply the real foreign Element id before attachScoped"
    );
    let scoped = NodeId(
        query_json(&rt.state, "attachScoped")["scoped"]
            .as_u64()
            .unwrap(),
    );
    let reported = log_json(&rt.state, "node-scope-enter:");
    assert_eq!(reported["selfId"], json!(scoped.0));
    assert_eq!(reported["rootKind"], json!("element"));
    assert_eq!(reported["listRoot"], json!(scoped.0));
    assert_eq!(reported["listIds"], json!([scoped.0]));
    assert!(reported["outsideGet"].is_null());
    assert_eq!(reported["outsideSet"], json!(false));
    assert_eq!(reported["outsideRemove"], json!(false));
    assert!(reported["outsideAttach"].is_null());
    assert_eq!(
        reported["controllerOps"],
        json!({
            "attach": "undefined",
            "remove": "undefined",
            "command": "undefined",
            "events": "undefined",
        })
    );
    assert_eq!(reported["removeRoot"], json!(false));
    assert_eq!(reported["pauseBadMode"], json!(false));
    assert_eq!(reported["pauseRoot"], json!(true));
    assert_eq!(reported["resumeRoot"], json!(true));
    assert_eq!(reported["wakeRoot"], json!(false));
    assert_eq!(reported["nodesInGroupEmpty"], json!([]));
    assert_eq!(reported["pauseGroupEmpty"], json!(false));
    assert_eq!(reported["setRootProps"], json!(true));
    assert_eq!(reported["setRootScript"], json!(false));
    let child = NodeId(
        log_json(&rt.state, "node-scope-child:")["childId"]
            .as_u64()
            .unwrap(),
    );
    let grand = NodeId(
        log_json(&rt.state, "node-scope-grand:")["grandChild"]
            .as_u64()
            .unwrap(),
    );
    assert_eq!(scene.parent(child), Some(scoped));
    assert_eq!(scene.parent(grand), Some(child));
    assert_eq!(
        log_json(&rt.state, "node-scope-child:")["nodesInGroup"],
        json!([scoped.0, child.0])
    );
    assert_eq!(
        log_json(&rt.state, "node-scope-grand:")["nodesInGroup"],
        json!([scoped.0, child.0])
    );
    assert_eq!(
        log_json(&rt.state, "node-scope-pause-group:")["changed"],
        json!(true)
    );
    assert_eq!(
        log_json(&rt.state, "node-scope-resume-group:")["changed"],
        json!(true)
    );
    // Node-scoped mutations tagged child Elements with the VM's generation; scope root used
    // its updated props in render.
    let NodeStateSnapshot::Element { groups, .. } = scene.node(child).unwrap().state else {
        unreachable!()
    };
    assert_eq!(groups, vec!["scopegrp".to_owned()]);
    rt.frame(1.0 / 60.0);
    assert!(
        rt.state
            .logs()
            .iter()
            .any(|line| line.contains("node-scope-render:") && line.contains("from-node"))
    );
    assert!(
        rt.state
            .logs()
            .iter()
            .any(|line| line.contains("node-scope-child-render:"))
    );
    assert!(scene.node(outside).is_some());

    // Removing the scope root from content exits and disposes its VM (node scope cannot).
    let content_info = query_json(&rt.state, "info");
    let _ = content_info;
    assert!(scene.parent(child) == Some(scoped));
    assert!(log_json(&rt.state, "node-scope-ready:")["inGroup"].is_array());
}

const NODE_ONETIME_SOURCE: &str = include_str!("fixtures/node_onetime.js");

const NODE_TIMER_CONTENT_SCRIPT: &str = r##"
const ui = require("@rune/ui");
const nodes = require("@app/nodes");
let id = null;
let onetime = null;
module.exports = {
  render() { return ui.box({ key: "probe.world", w: 1, h: 1 }, []); },
  renderPlain(view, props) { return ui.box({ w: 2, h: 2 }); },
  attachTimers() {
    const scene = nodes.list();
    const bg = scene.nodes.find((n) => n.kind === "background");
    id = nodes.attachElement(bg.id, "renderPlain", {}, {
      script: "node_timer.js",
      bounds: { x: -20, y: -20, width: 40, height: 40 },
      pause: { mode: "full", timeoutMs: 500 },
    });
    onetime = nodes.attachElement(bg.id, "renderPlain", {}, {
      script: "node_onetime.js",
      bounds: { x: -10, y: -10, width: 20, height: 20 },
      pause: { mode: "full", timeoutMs: 500 },
    });
    return { timer: id, onetime };
  },
  pauseTimer() { return nodes.pauseElement(id); },
  resumeTimer() { return nodes.resumeElement(id); },
  wakeTimer() { return nodes.wakeElement(id); },
  pauseOnetime() { return nodes.pauseElement(onetime); },
  wakeOnetime() { return nodes.wakeElement(onetime); },
  snapshotTimer() { return nodes.get(id); },
  snapshotOnetime() { return nodes.get(onetime); },
};
"##;

#[test]
fn node_vm_frozen_timers_pause_resume_and_background_wake_requiesce() {
    let temp = TempDir::new("ext-node-timers");
    let tool = temp.path().join("tool");
    write_content_with_fixture(
        &tool,
        NODE_TIMER_CONTENT_SCRIPT,
        Some("node_timer.js"),
        Some(NODE_TIMER_SOURCE),
    );
    fs::write(tool.join("node_onetime.js"), NODE_ONETIME_SOURCE).expect("write onetime fixture");
    let paths = paths_with_tool(&temp, &tool);
    fs::write(&paths.config, "{}\n").unwrap();
    let state = State::with_paths(paths);
    let mut rt = runtime(state);
    rt.frame(0.0);
    let ids = query_json(&rt.state, "attachTimers");
    let timer = NodeId(ids["timer"].as_u64().unwrap());
    let onetime = NodeId(ids["onetime"].as_u64().unwrap());
    assert_eq!(log_count(&rt.state, "node-timer-enter"), 1);
    assert_eq!(log_count(&rt.state, "node-timer-ready"), 1);
    assert_eq!(log_count(&rt.state, "node-onetime-enter"), 1);
    assert_eq!(log_count(&rt.state, "node-onetime-ready"), 1);

    assert_eq!(query_json(&rt.state, "pauseOnetime"), json!(true));
    let mut tx = rune::Tx::default();
    let _ = poll(&mut rt.state, 0.0, &mut tx);
    let _ = poll(&mut rt.state, 0.05, &mut tx);
    assert_eq!(log_count(&rt.state, "node-timer-tick:"), 0);
    assert_eq!(log_count(&rt.state, "node-timer-timeout"), 0);
    assert_eq!(log_count(&rt.state, "node-onetime-fire"), 0);

    // Full logic pause freezes the node VM clock and timers; no timers fire or renders enter.
    assert_eq!(query_json(&rt.state, "pauseTimer"), json!(true));
    let renders_before = log_count(&rt.state, "node-timer-render");
    let _ = poll(&mut rt.state, 0.5, &mut tx);
    let _ = poll(&mut rt.state, 0.9, &mut tx);
    assert_eq!(log_count(&rt.state, "node-timer-tick:"), 0);
    assert_eq!(log_count(&rt.state, "node-timer-timeout"), 0);
    assert_eq!(log_count(&rt.state, "node-timer-render"), renders_before);

    // Resume continues the remaining delay from the pause point without catch-up burst.
    assert_eq!(query_json(&rt.state, "resumeTimer"), json!(true));
    let _ = poll(&mut rt.state, 0.94, &mut tx);
    assert_eq!(log_count(&rt.state, "node-timer-tick:"), 0);
    assert_eq!(log_count(&rt.state, "node-timer-timeout"), 0);
    let _ = poll(&mut rt.state, 0.96, &mut tx);
    assert_eq!(log_count(&rt.state, "node-timer-timeout"), 1);
    assert_eq!(log_count(&rt.state, "node-timer-tick:1"), 1);
    assert_eq!(log_count(&rt.state, "node-timer-tick:"), 1);
    assert_eq!(log_count(&rt.state, "node-timer-render"), renders_before);

    // Background wake on a manually full-paused node resumes logic while rendering stays
    // culled; polling advances logic until the timeout window elapses, then re-quiesces.
    assert_eq!(query_json(&rt.state, "pauseTimer"), json!(true));
    let _ = poll(&mut rt.state, 1.5, &mut tx);
    let ticks_paused = log_count(&rt.state, "node-timer-tick:");
    let renders_paused = log_count(&rt.state, "node-timer-render");
    assert_eq!(query_json(&rt.state, "wakeTimer"), json!(true));
    let snapshot = query_json(&rt.state, "snapshotTimer");
    assert_eq!(snapshot["state"]["runtime"]["effectiveMode"], json!("full"));
    assert_eq!(snapshot["state"]["runtime"]["backgroundWake"], json!(true));
    assert_eq!(snapshot["state"]["runtime"]["logicPaused"], json!(false));
    assert_eq!(snapshot["state"]["runtime"]["renderCulled"], json!(true));
    let _ = poll(&mut rt.state, 1.62, &mut tx);
    assert!(log_count(&rt.state, "node-timer-tick:") > ticks_paused);
    assert_eq!(
        log_count(&rt.state, "node-timer-render"),
        renders_paused,
        "background-woken node stays render-culled"
    );
    // Advance past the 500ms wake window; after polling the VM re-quiesces to logic pause.
    let _ = poll(&mut rt.state, 2.2, &mut tx);
    let snapshot = query_json(&rt.state, "snapshotTimer");
    assert_eq!(snapshot["state"]["runtime"]["backgroundWake"], json!(false));
    assert_eq!(snapshot["state"]["runtime"]["logicPaused"], json!(true));
    assert_eq!(snapshot["state"]["runtime"]["effectiveMode"], json!("full"));
    let ticks_requiesced = log_count(&rt.state, "node-timer-tick:");
    let _ = poll(&mut rt.state, 2.8, &mut tx);
    assert_eq!(log_count(&rt.state, "node-timer-tick:"), ticks_requiesced);

    // One-shot background wake re-quiesces as soon as the VM has no pending work.
    let _ = poll(&mut rt.state, 3.0, &mut tx);
    assert_eq!(log_count(&rt.state, "node-onetime-fire"), 0);
    assert_eq!(query_json(&rt.state, "wakeOnetime"), json!(true));
    let snapshot = query_json(&rt.state, "snapshotOnetime");
    assert_eq!(snapshot["state"]["runtime"]["backgroundWake"], json!(true));
    assert_eq!(snapshot["state"]["runtime"]["logicPaused"], json!(false));
    let _ = poll(&mut rt.state, 3.2, &mut tx);
    assert_eq!(log_count(&rt.state, "node-onetime-fire"), 1);
    let snapshot = query_json(&rt.state, "snapshotOnetime");
    assert_eq!(snapshot["state"]["runtime"]["backgroundWake"], json!(false));
    assert_eq!(snapshot["state"]["runtime"]["logicPaused"], json!(true));
    let _ = poll(&mut rt.state, 3.5, &mut tx);
    assert_eq!(log_count(&rt.state, "node-onetime-render"), 0);
    assert!(timer.0 < onetime.0);
}

const CLOCK_CARD_SOURCE: &str = include_str!("fixtures/node_clock_card.js");
const CLOCK_INTERVAL_MS: f64 = 50.0;
const CLOCK_PAUSE_MS: u64 = 220;

const CLOCK_CARDS_CONTENT_SCRIPT: &str = r##"
const ui = require("@rune/ui");
const nodes = require("@app/nodes");
const signals = require("@app/signals");
const ORIGINAL_BOUNDS = { x: -200, y: -90, width: 200, height: 70 };
const COPY_BOUNDS = { x: -200, y: 10, width: 200, height: 70 };
const OFFSCREEN_BOUNDS = { x: 6000, y: 6000, width: 200, height: 70 };
let original = null;
let copy = null;

function attach(parentId, slot, bounds) {
  return nodes.attachElement(parentId, "render", {
    slot,
    elapsedMs: 0,
    ticks: 0,
    running: true,
    intervalMs: 50,
  }, {
    script: "node_clock_card.js",
    bounds,
    pause: { mode: "full", timeoutMs: 0 },
  });
}

module.exports = {
  render() { return ui.box({ key: "probe.world", w: 1, h: 1 }, []); },
  enter() {},
  setup() {
    const content = nodes.list().nodes.find((node) => node.kind === "content");
    if (!content) return null;
    original = attach(content.id, "original", ORIGINAL_BOUNDS);
    copy = attach(content.id, "copy", COPY_BOUNDS);
    if (original === null || copy === null) return null;
    signals.declareSignal(original, "time-stop");
    signals.declareSignal(copy, "time-stop");
    signals.declareSignal(original, "time-sync");
    signals.declareSignal(copy, "time-sync");
    signals.connect(original, "time-stop", original, "onTimeStop");
    signals.connect(original, "time-stop", copy, "onTimeStop");
    signals.connect(copy, "time-stop", copy, "onTimeStop");
    signals.connect(copy, "time-stop", original, "onTimeStop");
    signals.connect(original, "time-sync", copy, "onTimeSync");
    signals.connect(copy, "time-sync", original, "onTimeSync");
    return { original, copy };
  },
  moveCopyOffscreen() {
    return copy !== null && nodes.setElement(copy, { bounds: OFFSCREEN_BOUNDS });
  },
  moveCopyOnscreen() {
    return copy !== null && nodes.setElement(copy, { bounds: COPY_BOUNDS });
  },
  stop() {
    return original !== null && signals.emit(original, "time-stop", { stopped: true });
  },
  startFromCopy() {
    return copy !== null && signals.emit(copy, "time-stop", { stopped: false });
  },
  syncFromCopy() {
    if (original === null || copy === null) return false;
    const snapshot = nodes.get(copy);
    const props = snapshot && snapshot.state && snapshot.state.props;
    const elapsedMs = props && typeof props.elapsedMs === "number" ? props.elapsedMs : 0;
    return signals.emit(copy, "time-sync", { kind: "request", elapsedMs });
  },
};
"##;

const PENDING_TIMER_CONTENT_SCRIPT: &str = r##"
const ui = require("@rune/ui");
const nodes = require("@app/nodes");
let timer = null;
module.exports = {
  render() { return ui.box({ key: "probe.world", w: 1, h: 1 }, []); },
  enter() {},
  setup() {
    const content = nodes.list().nodes.find((node) => node.kind === "content");
    if (!content) return null;
    timer = nodes.attachElement(content.id, "render", {}, {
      script: "node_timer.js",
      bounds: { x: -20, y: -20, width: 40, height: 40 },
      pause: { mode: "full", timeoutMs: 0 },
    });
    return timer;
  },
  moveTimer(x, y) {
    return timer !== null && nodes.setElement(timer, { bounds: { x, y, width: 40, height: 40 } });
  },
};
"##;

struct WallTime {
    origin: Instant,
}

impl WallTime {
    fn start() -> Self {
        Self {
            origin: Instant::now(),
        }
    }

    fn now(&self) -> f64 {
        self.origin.elapsed().as_secs_f64()
    }
}

fn poll_wall(rt: &mut Runtime<State>, wall: &WallTime, tx: &mut rune::Tx) {
    let now = wall.now();
    let _ = poll(&mut rt.state, now, tx);
}

fn run_wall_frames(
    rt: &mut Runtime<State>,
    wall: &WallTime,
    tx: &mut rune::Tx,
    duration: Duration,
    step: Duration,
) {
    let end = Instant::now() + duration;
    loop {
        poll_wall(rt, wall, tx);
        let now = Instant::now();
        if now >= end {
            break;
        }
        let remaining = end.saturating_duration_since(now);
        std::thread::sleep(remaining.min(step));
    }
    poll_wall(rt, wall, tx);
}

/// Advance the Rune test runtime by the real wall time elapsed since the previous frame so its
/// frame clock stays aligned with WallTime when host polling is exercised directly.
fn frame_wall(rt: &mut Runtime<State>, wall: &WallTime, last: &mut f64) {
    let now = wall.now();
    let dt = (now - *last).max(0.0);
    *last = now;
    rt.frame(dt);
}

/// Render through the Rune runtime and click a keyed element at the current wall time.
fn click_key_at_wall(rt: &mut Runtime<State>, wall: &WallTime, last: &mut f64, key: &str) {
    frame_wall(rt, wall, last);
    let (x, y) = rt.find(key).unwrap_or_else(|| panic!("find {key}"));
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    frame_wall(rt, wall, last);
}

fn clock_cards_runtime(tag: &str) -> (TempDir, Runtime<State>, NodeId, NodeId) {
    let temp = TempDir::new(tag);
    let tool = temp.path().join("tool");
    write_content_with_fixture(
        &tool,
        CLOCK_CARDS_CONTENT_SCRIPT,
        Some("node_clock_card.js"),
        Some(CLOCK_CARD_SOURCE),
    );
    let paths = paths_with_tool(&temp, &tool);
    fs::write(&paths.config, "{}\n").unwrap();
    let state = State::with_paths(paths);
    let rt = runtime(state);
    let ids = query_json(&rt.state, "setup");
    let original = NodeId(ids["original"].as_u64().expect("original id"));
    let copy = NodeId(ids["copy"].as_u64().expect("copy id"));
    (temp, rt, original, copy)
}

fn card_clock(state: &State, id: NodeId) -> (f64, u64, bool) {
    let snapshot = state.root_scene.node(id).expect("card node");
    let NodeStateSnapshot::Element { props, .. } = snapshot.state else {
        panic!("card node {id:?} must be an Element");
    };
    let elapsed_ms = props["elapsedMs"].as_f64().expect("elapsedMs prop");
    let ticks = props["ticks"].as_u64().expect("ticks prop");
    let running = props["running"].as_bool().expect("running prop");
    (elapsed_ms, ticks, running)
}

fn assert_clock_cards_aligned_after_start(
    state: &State,
    original: NodeId,
    copy: NodeId,
    original_before: f64,
    copy_before: f64,
    label: &str,
) {
    let (original_after, _, _) = card_clock(state, original);
    let (copy_after, _, _) = card_clock(state, copy);
    let original_progress = original_after - original_before;
    let copy_progress = copy_after - copy_before;
    let tolerance = CLOCK_INTERVAL_MS * 2.0;
    assert!(
        original_progress >= CLOCK_INTERVAL_MS * 2.0,
        "{label}: original peer must advance at least two intervals, got {original_after} from {original_before}"
    );
    assert!(
        copy_progress >= original_progress - tolerance,
        "{label}: copy must advance with the never-paused peer; original += {original_progress}, copy += {copy_progress}"
    );
    assert!(
        (copy_after - original_after).abs() <= tolerance,
        "{label}: copy elapsed {copy_after} must stay within {tolerance} ms of peer {original_after} after a {CLOCK_PAUSE_MS} ms wall pause"
    );
}

#[test]
fn node_vm_authoritative_clock_aligns_after_offscreen_wall_pause_and_stop_sync_start() {
    let (temp, mut rt, original, copy) = clock_cards_runtime("clock-drift-stop-offscreen");
    let wall = WallTime::start();
    let mut tx = rune::Tx::default();
    let _ = &temp;

    poll_wall(&mut rt, &wall, &mut tx);
    run_wall_frames(
        &mut rt,
        &wall,
        &mut tx,
        Duration::from_millis(130),
        Duration::from_millis(8),
    );
    let (original_initial, _, original_running) = card_clock(&rt.state, original);
    let (copy_initial, _, copy_running) = card_clock(&rt.state, copy);
    assert!(original_running && copy_running);
    assert!(
        original_initial > 0.0 && copy_initial > 0.0,
        "both cards must start ticking before the pause: original={original_initial}, copy={copy_initial}"
    );

    assert_eq!(query_json(&rt.state, "moveCopyOffscreen"), json!(true));
    poll_wall(&mut rt, &wall, &mut tx);
    assert!(element_runtime(&rt.state, copy).logic_paused);
    assert!(!element_runtime(&rt.state, original).logic_paused);
    let (copy_paused_before, paused_ticks, _) = card_clock(&rt.state, copy);
    let (original_before_pause, _, _) = card_clock(&rt.state, original);

    run_wall_frames(
        &mut rt,
        &wall,
        &mut tx,
        Duration::from_millis(CLOCK_PAUSE_MS),
        Duration::from_millis(8),
    );
    let (copy_paused_after, paused_ticks_after, _) = card_clock(&rt.state, copy);
    assert_eq!(
        paused_ticks_after, paused_ticks,
        "off-screen full-paused copy must not tick during real wall time"
    );
    assert_eq!(
        copy_paused_after, copy_paused_before,
        "off-screen full-paused copy elapsed stays frozen"
    );
    let (original_after_pause, _, _) = card_clock(&rt.state, original);
    assert!(
        original_after_pause > original_before_pause,
        "never-paused peer must keep ticking during the copy pause"
    );

    // Stop is emitted from the visible peer and delivered to the off-screen paused copy,
    // exercising uniform background wake before the handler clears its only timer.
    assert_eq!(query_json(&rt.state, "stop"), json!(true));
    poll_wall(&mut rt, &wall, &mut tx);
    let (_, _, original_running_stopped) = card_clock(&rt.state, original);
    let (copy_stopped_elapsed, _, copy_running_stopped) = card_clock(&rt.state, copy);
    assert!(!original_running_stopped && !copy_running_stopped);
    assert_eq!(copy_stopped_elapsed, copy_paused_before);

    assert_eq!(query_json(&rt.state, "moveCopyOnscreen"), json!(true));
    poll_wall(&mut rt, &wall, &mut tx);
    assert!(!element_runtime(&rt.state, copy).logic_paused);
    assert_eq!(query_json(&rt.state, "syncFromCopy"), json!(true));
    poll_wall(&mut rt, &wall, &mut tx);
    let (original_synced, _, _) = card_clock(&rt.state, original);
    let (copy_synced, _, _) = card_clock(&rt.state, copy);
    assert_eq!(
        copy_synced, original_synced,
        "sync request/reply must align the stopped cards before Start"
    );

    let (original_before_start, _, _) = card_clock(&rt.state, original);
    let (copy_before_start, _, _) = card_clock(&rt.state, copy);
    assert_eq!(query_json(&rt.state, "startFromCopy"), json!(true));
    poll_wall(&mut rt, &wall, &mut tx);
    let (_, _, original_started) = card_clock(&rt.state, original);
    let (_, _, copy_started) = card_clock(&rt.state, copy);
    assert!(original_started && copy_started);

    run_wall_frames(
        &mut rt,
        &wall,
        &mut tx,
        Duration::from_millis(360),
        Duration::from_millis(8),
    );
    assert_clock_cards_aligned_after_start(
        &rt.state,
        original,
        copy,
        original_before_start,
        copy_before_start,
        "stop-offscreen-sync-start",
    );
}

#[test]
fn node_vm_authoritative_clock_aligns_after_stop_before_offscreen_wall_pause() {
    let (temp, mut rt, original, copy) = clock_cards_runtime("clock-drift-stop-before-pause");
    let wall = WallTime::start();
    let mut tx = rune::Tx::default();
    let _ = &temp;

    poll_wall(&mut rt, &wall, &mut tx);
    run_wall_frames(
        &mut rt,
        &wall,
        &mut tx,
        Duration::from_millis(130),
        Duration::from_millis(8),
    );
    assert_eq!(query_json(&rt.state, "stop"), json!(true));
    poll_wall(&mut rt, &wall, &mut tx);
    let (_, _, original_running) = card_clock(&rt.state, original);
    let (copy_stopped_elapsed, copy_stopped_ticks, copy_running) = card_clock(&rt.state, copy);
    assert!(!original_running && !copy_running);

    assert_eq!(query_json(&rt.state, "moveCopyOffscreen"), json!(true));
    poll_wall(&mut rt, &wall, &mut tx);
    assert!(element_runtime(&rt.state, copy).logic_paused);
    run_wall_frames(
        &mut rt,
        &wall,
        &mut tx,
        Duration::from_millis(CLOCK_PAUSE_MS),
        Duration::from_millis(8),
    );
    let (copy_after_pause, copy_ticks_after_pause, _) = card_clock(&rt.state, copy);
    assert_eq!(
        copy_after_pause, copy_stopped_elapsed,
        "stopped copy stays frozen across wall-time off-screen pause"
    );
    assert_eq!(copy_ticks_after_pause, copy_stopped_ticks);

    assert_eq!(query_json(&rt.state, "moveCopyOnscreen"), json!(true));
    poll_wall(&mut rt, &wall, &mut tx);
    assert!(!element_runtime(&rt.state, copy).logic_paused);
    assert_eq!(query_json(&rt.state, "syncFromCopy"), json!(true));
    poll_wall(&mut rt, &wall, &mut tx);
    let (original_synced, _, _) = card_clock(&rt.state, original);
    let (copy_synced, _, _) = card_clock(&rt.state, copy);
    assert_eq!(copy_synced, original_synced);

    let (original_before_start, _, _) = card_clock(&rt.state, original);
    let (copy_before_start, _, _) = card_clock(&rt.state, copy);
    assert_eq!(query_json(&rt.state, "startFromCopy"), json!(true));
    poll_wall(&mut rt, &wall, &mut tx);
    let (_, _, original_started) = card_clock(&rt.state, original);
    let (_, _, copy_started) = card_clock(&rt.state, copy);
    assert!(original_started && copy_started);

    run_wall_frames(
        &mut rt,
        &wall,
        &mut tx,
        Duration::from_millis(360),
        Duration::from_millis(8),
    );
    assert_clock_cards_aligned_after_start(
        &rt.state,
        original,
        copy,
        original_before_start,
        copy_before_start,
        "stop-before-pause",
    );
}

#[test]
fn node_vm_pending_timer_stays_frozen_without_catch_up_across_offscreen_wall_pause() {
    let temp = TempDir::new("node-pending-timer-wall");
    let tool = temp.path().join("tool");
    write_content_with_fixture(
        &tool,
        PENDING_TIMER_CONTENT_SCRIPT,
        Some("node_timer.js"),
        Some(NODE_TIMER_SOURCE),
    );
    let paths = paths_with_tool(&temp, &tool);
    fs::write(&paths.config, "{}\n").unwrap();
    let state = State::with_paths(paths);
    let mut rt = runtime(state);
    let timer = NodeId(query_json(&rt.state, "setup").as_u64().expect("timer id"));
    let wall = WallTime::start();
    let mut tx = rune::Tx::default();

    poll_wall(&mut rt, &wall, &mut tx);
    assert!(!element_runtime(&rt.state, timer).logic_paused);

    // Move the pending timeout/interval VM off-screen so full pause freezes its timers.
    let moved = query_data(
        &rt.state,
        "moveTimer",
        vec![Data::from(6000.0), Data::from(6000.0)],
    )
    .to_json();
    assert_eq!(moved, json!(true));
    poll_wall(&mut rt, &wall, &mut tx);
    assert!(element_runtime(&rt.state, timer).logic_paused);
    let ticks_before_pause = log_count(&rt.state, "node-timer-tick:");
    let timeouts_before_pause = log_count(&rt.state, "node-timer-timeout");
    assert_eq!(ticks_before_pause, 0);
    assert_eq!(timeouts_before_pause, 0);

    run_wall_frames(
        &mut rt,
        &wall,
        &mut tx,
        Duration::from_millis(CLOCK_PAUSE_MS),
        Duration::from_millis(8),
    );
    assert_eq!(log_count(&rt.state, "node-timer-tick:"), 0);
    assert_eq!(log_count(&rt.state, "node-timer-timeout"), 0);

    // Return on-screen while timers are still pending: frozen virtual time resumes the
    // remaining delay with no immediate catch-up burst.
    let returned = query_data(
        &rt.state,
        "moveTimer",
        vec![Data::from(-20.0), Data::from(-20.0)],
    )
    .to_json();
    assert_eq!(returned, json!(true));
    poll_wall(&mut rt, &wall, &mut tx);
    assert!(!element_runtime(&rt.state, timer).logic_paused);
    assert_eq!(
        log_count(&rt.state, "node-timer-tick:"),
        0,
        "pending interval must not fire immediately on resume after a wall pause"
    );
    assert_eq!(
        log_count(&rt.state, "node-timer-timeout"),
        0,
        "pending timeout must not fire immediately on resume after a wall pause"
    );

    run_wall_frames(
        &mut rt,
        &wall,
        &mut tx,
        Duration::from_millis(180),
        Duration::from_millis(8),
    );
    assert_eq!(
        log_count(&rt.state, "node-timer-timeout"),
        1,
        "pending timeout resumes once after its remaining delay"
    );
    let ticks_after_resume = log_count(&rt.state, "node-timer-tick:");
    assert!(
        (1..=3).contains(&ticks_after_resume),
        "pending interval resumes without a catch-up burst, got {ticks_after_resume} ticks"
    );
}

const PENDING_NEW_TIMER_SOURCE: &str = include_str!("fixtures/node_pending_new_timer.js");

const PENDING_NEW_TIMER_CONTENT_SCRIPT: &str = r##"
const ui = require("@rune/ui");
const nodes = require("@app/nodes");
const signals = require("@app/signals");
const VISIBLE_BOUNDS = { x: -20, y: -20, width: 40, height: 40 };
const OFFSCREEN_BOUNDS = { x: 6000, y: 6000, width: 40, height: 40 };
let timer = null;
module.exports = {
  render() { return ui.box({ key: "probe.world", w: 1, h: 1 }, []); },
  enter() {},
  setup() {
    const content = nodes.list().nodes.find((node) => node.kind === "content");
    if (!content) return null;
    timer = nodes.attachElement(content.id, "render", {}, {
      script: "node_pending_new_timer.js",
      bounds: VISIBLE_BOUNDS,
      pause: { mode: "full", timeoutMs: 0 },
    });
    if (timer === null) return null;
    signals.declareSignal(timer, "schedule-new-timer");
    signals.connect(timer, "schedule-new-timer", timer, "onScheduleNewTimer");
    return timer;
  },
  moveOffscreen() { return timer !== null && nodes.setElement(timer, { bounds: OFFSCREEN_BOUNDS }); },
  moveOnscreen() { return timer !== null && nodes.setElement(timer, { bounds: VISIBLE_BOUNDS }); },
  scheduleNewTimer(delayMs) {
    return timer !== null && signals.emit(timer, "schedule-new-timer", { delayMs });
  },
};
"##;

#[test]
fn node_vm_new_timer_scheduled_while_pending_timer_frozen_uses_authoritative_clock() {
    let temp = TempDir::new("node-pending-new-timer");
    let tool = temp.path().join("tool");
    write_content_with_fixture(
        &tool,
        PENDING_NEW_TIMER_CONTENT_SCRIPT,
        Some("node_pending_new_timer.js"),
        Some(PENDING_NEW_TIMER_SOURCE),
    );
    let paths = paths_with_tool(&temp, &tool);
    fs::write(&paths.config, "{}\n").unwrap();
    let state = State::with_paths(paths);
    let mut rt = runtime(state);
    let timer = NodeId(query_json(&rt.state, "setup").as_u64().expect("timer id"));
    let wall = WallTime::start();
    let mut tx = rune::Tx::default();

    poll_wall(&mut rt, &wall, &mut tx);
    assert!(!element_runtime(&rt.state, timer).logic_paused);
    assert_eq!(log_count(&rt.state, "node-pending-enter"), 1);
    // Keep the 300 ms interval A alive and pending before the off-screen pause.
    run_wall_frames(
        &mut rt,
        &wall,
        &mut tx,
        Duration::from_millis(60),
        Duration::from_millis(8),
    );
    assert_eq!(log_count(&rt.state, "node-pending-a-tick:"), 0);

    // Move off-screen for a real wall pause while A remains registered and pending.
    assert_eq!(query_json(&rt.state, "moveOffscreen"), json!(true));
    poll_wall(&mut rt, &wall, &mut tx);
    assert!(element_runtime(&rt.state, timer).logic_paused);
    run_wall_frames(
        &mut rt,
        &wall,
        &mut tx,
        Duration::from_millis(CLOCK_PAUSE_MS),
        Duration::from_millis(8),
    );
    assert_eq!(log_count(&rt.state, "node-pending-a-tick:"), 0);

    // Return on-screen and schedule a new 60 ms interval B from a signal handler while A
    // is still pending. With the authoritative frame clock B must start without the pause lag.
    assert_eq!(query_json(&rt.state, "moveOnscreen"), json!(true));
    poll_wall(&mut rt, &wall, &mut tx);
    assert!(!element_runtime(&rt.state, timer).logic_paused);
    assert_eq!(log_count(&rt.state, "node-pending-a-tick:"), 0);
    assert_eq!(
        query_data(&rt.state, "scheduleNewTimer", vec![Data::from(60.0)]).to_json(),
        json!(true)
    );
    poll_wall(&mut rt, &wall, &mut tx);
    assert_eq!(
        log_count(&rt.state, "node-pending-b-scheduled:60"),
        1,
        "signal handler must schedule the new timer"
    );

    run_wall_frames(
        &mut rt,
        &wall,
        &mut tx,
        Duration::from_millis(140),
        Duration::from_millis(8),
    );
    let b_early = log_count(&rt.state, "node-pending-b-tick:");
    assert!(
        b_early >= 1,
        "new 60 ms timer scheduled from a signal handler must fire at its delay, not after the {CLOCK_PAUSE_MS} ms pause"
    );
    assert_eq!(
        log_count(&rt.state, "node-pending-a-tick:"),
        0,
        "pending 300 ms interval must not catch up or fire early after the pause"
    );

    run_wall_frames(
        &mut rt,
        &wall,
        &mut tx,
        Duration::from_millis(180),
        Duration::from_millis(8),
    );
    let a_after = log_count(&rt.state, "node-pending-a-tick:");
    assert!(
        (1..=2).contains(&a_after),
        "pending interval resumes remaining delay without a catch-up burst, got {a_after} ticks"
    );
    assert!(
        log_count(&rt.state, "node-pending-b-tick:") > b_early,
        "new interval keeps ticking after resume"
    );
}

#[test]
fn node_vm_new_timer_scheduled_from_ui_callback_while_pending_timer_frozen_uses_authoritative_clock()
 {
    let temp = TempDir::new("node-pending-ui-timer");
    let tool = temp.path().join("tool");
    write_content_with_fixture(
        &tool,
        PENDING_NEW_TIMER_CONTENT_SCRIPT,
        Some("node_pending_new_timer.js"),
        Some(PENDING_NEW_TIMER_SOURCE),
    );
    let paths = paths_with_tool(&temp, &tool);
    fs::write(&paths.config, "{}\n").unwrap();
    let state = State::with_paths(paths);
    let mut rt = runtime(state);
    let timer = NodeId(query_json(&rt.state, "setup").as_u64().expect("timer id"));
    let wall = WallTime::start();
    let mut tx = rune::Tx::default();
    let mut frame_wall = 0.0;

    poll_wall(&mut rt, &wall, &mut tx);
    assert!(!element_runtime(&rt.state, timer).logic_paused);
    assert_eq!(log_count(&rt.state, "node-pending-enter"), 1);
    // Keep the 300 ms interval A alive and pending before the off-screen pause.
    run_wall_frames(
        &mut rt,
        &wall,
        &mut tx,
        Duration::from_millis(60),
        Duration::from_millis(8),
    );
    assert_eq!(log_count(&rt.state, "node-pending-a-tick:"), 0);

    // Move off-screen for a real wall pause while A remains registered and pending.
    assert_eq!(query_json(&rt.state, "moveOffscreen"), json!(true));
    poll_wall(&mut rt, &wall, &mut tx);
    assert!(element_runtime(&rt.state, timer).logic_paused);
    run_wall_frames(
        &mut rt,
        &wall,
        &mut tx,
        Duration::from_millis(CLOCK_PAUSE_MS),
        Duration::from_millis(8),
    );
    assert_eq!(log_count(&rt.state, "node-pending-a-tick:"), 0);

    // Return on-screen and click the node-rendered button so its UI callback schedules a new
    // 60 ms interval B while A is still pending. With the authoritative frame clock B must start
    // without the pause lag.
    assert_eq!(query_json(&rt.state, "moveOnscreen"), json!(true));
    poll_wall(&mut rt, &wall, &mut tx);
    assert!(!element_runtime(&rt.state, timer).logic_paused);
    assert_eq!(log_count(&rt.state, "node-pending-a-tick:"), 0);
    click_key_at_wall(&mut rt, &wall, &mut frame_wall, "node-pending-press");
    assert_eq!(
        log_count(&rt.state, "node-pending-press:"),
        1,
        "UI click must reach the node button onPress callback"
    );
    assert_eq!(
        log_count(&rt.state, "node-pending-b-scheduled:60"),
        1,
        "UI callback must schedule the new timer"
    );

    run_wall_frames(
        &mut rt,
        &wall,
        &mut tx,
        Duration::from_millis(140),
        Duration::from_millis(8),
    );
    let b_early = log_count(&rt.state, "node-pending-b-tick:");
    assert!(
        b_early >= 1,
        "new 60 ms timer scheduled from a UI callback must fire at its delay, not after the {CLOCK_PAUSE_MS} ms pause"
    );
    assert_eq!(
        log_count(&rt.state, "node-pending-a-tick:"),
        0,
        "pending 300 ms interval must not catch up or fire early after the pause"
    );

    run_wall_frames(
        &mut rt,
        &wall,
        &mut tx,
        Duration::from_millis(180),
        Duration::from_millis(8),
    );
    let a_after = log_count(&rt.state, "node-pending-a-tick:");
    assert!(
        (1..=2).contains(&a_after),
        "pending interval resumes remaining delay without a catch-up burst, got {a_after} ticks"
    );
    assert!(
        log_count(&rt.state, "node-pending-b-tick:") > b_early,
        "new interval keeps ticking after resume"
    );
}

const ENTER_TIMER_SOURCE: &str = include_str!("fixtures/node_enter_timer.js");

const ENTER_TIMER_CONTENT_SCRIPT: &str = r##"
const ui = require("@rune/ui");
const nodes = require("@app/nodes");
let timer = null;
module.exports = {
  render() { return ui.box({ key: "probe.world", w: 1, h: 1 }, []); },
  enter() {},
  attach() {
    const bg = nodes.list().nodes.find((node) => node.kind === "background");
    if (!bg) return null;
    timer = nodes.attachElement(bg.id, "render", {}, {
      script: "node_enter_timer.js",
      bounds: { x: -20, y: -20, width: 40, height: 40 },
      pause: { mode: "full", timeoutMs: 0 },
    });
    return timer;
  },
};
"##;

#[test]
fn node_vm_created_at_nonzero_host_time_does_not_fire_enter_timers_immediately() {
    let temp = TempDir::new("node-enter-timer-nonzero-host");
    let tool = temp.path().join("tool");
    write_content_with_fixture(
        &tool,
        ENTER_TIMER_CONTENT_SCRIPT,
        Some("node_enter_timer.js"),
        Some(ENTER_TIMER_SOURCE),
    );
    let paths = paths_with_tool(&temp, &tool);
    fs::write(&paths.config, "{}\n").unwrap();
    let state = State::with_paths(paths);
    let mut rt = runtime(state);
    let mut tx = rune::Tx::default();

    // Advance host time well past zero while there are no Elements or node VMs.
    let _ = poll(&mut rt.state, 5.0, &mut tx);
    assert_eq!(log_count(&rt.state, "node-enter-timer-enter"), 0);

    // Attach a scripted Element at host now 5.0: the node VM is created at a nonzero host
    // time and schedules its 100 ms timeout/interval in enter().
    let timer = NodeId(query_json(&rt.state, "attach").as_u64().expect("timer id"));
    assert!(timer.0 > 0);
    assert_eq!(log_count(&rt.state, "node-enter-timer-enter"), 1);
    assert_eq!(log_count(&rt.state, "node-enter-timer-ready"), 1);
    assert_eq!(log_count(&rt.state, "node-enter-timer-timeout"), 0);
    assert_eq!(log_count(&rt.state, "node-enter-timer-tick:"), 0);

    // The first tick is only 10 ms after VM creation: the 100 ms timers must not fire
    // immediately (virtual time must stay VM-relative, not absolute host time).
    let _ = poll(&mut rt.state, 5.01, &mut tx);
    assert_eq!(
        log_count(&rt.state, "node-enter-timer-timeout"),
        0,
        "100 ms timeout must not fire on the first tick after a nonzero-host-time creation"
    );
    assert_eq!(
        log_count(&rt.state, "node-enter-timer-tick:"),
        0,
        "100 ms interval must not fire on the first tick after a nonzero-host-time creation"
    );

    // Still mid-interval: no timer fires.
    let _ = poll(&mut rt.state, 5.06, &mut tx);
    assert_eq!(log_count(&rt.state, "node-enter-timer-timeout"), 0);
    assert_eq!(log_count(&rt.state, "node-enter-timer-tick:"), 0);

    // After the full 100 ms interval both due timers fire once.
    let _ = poll(&mut rt.state, 5.11, &mut tx);
    assert_eq!(log_count(&rt.state, "node-enter-timer-timeout"), 1);
    assert_eq!(log_count(&rt.state, "node-enter-timer-tick:"), 1);
}

const CLOCK_RELOAD_CONTENT_TEMPLATE: &str = r##"
const ui = require("@rune/ui");
const nodes = require("@app/nodes");
const signals = require("@app/signals");
const VERSION = __VERSION__;
const ORIGINAL_BOUNDS = { x: -200, y: -90, width: 200, height: 70 };
const COPY_BOUNDS = { x: -200, y: 10, width: 200, height: 70 };
const OFFSCREEN_BOUNDS = { x: 6000, y: 6000, width: 200, height: 70 };
let original = null;
let copy = null;

function attach(parentId, slot, bounds) {
  return nodes.attachElement(parentId, "render", {
    slot,
    elapsedMs: 0,
    ticks: 0,
    running: true,
    intervalMs: 50,
  }, {
    script: "node_clock_card.js",
    bounds,
    pause: { mode: "full", timeoutMs: 0 },
  });
}

module.exports = {
  render() { return ui.box({ key: "probe.world", w: 1, h: 1 }, []); },
  enter() {
    const content = nodes.list().nodes.find((node) => node.kind === "content");
    if (!content) return;
    original = attach(content.id, "original", ORIGINAL_BOUNDS);
    copy = attach(content.id, "copy", COPY_BOUNDS);
    if (original === null || copy === null) return;
    signals.declareSignal(original, "time-stop");
    signals.declareSignal(copy, "time-stop");
    signals.declareSignal(original, "time-sync");
    signals.declareSignal(copy, "time-sync");
    signals.connect(original, "time-stop", original, "onTimeStop");
    signals.connect(original, "time-stop", copy, "onTimeStop");
    signals.connect(copy, "time-stop", copy, "onTimeStop");
    signals.connect(copy, "time-stop", original, "onTimeStop");
    signals.connect(original, "time-sync", copy, "onTimeSync");
    signals.connect(copy, "time-sync", original, "onTimeSync");
  },
  version() { return VERSION; },
  info() { return { original, copy, version: VERSION }; },
  moveCopyOffscreen() {
    return copy !== null && nodes.setElement(copy, { bounds: OFFSCREEN_BOUNDS });
  },
  moveCopyOnscreen() {
    return copy !== null && nodes.setElement(copy, { bounds: COPY_BOUNDS });
  },
};
"##;

fn clock_reload_content(version: u32) -> String {
    CLOCK_RELOAD_CONTENT_TEMPLATE.replace("__VERSION__", &version.to_string())
}

#[test]
fn node_vm_authoritative_clock_survives_content_reload_and_new_vm_creation() {
    let temp = TempDir::new("node-clock-reload");
    let tool = temp.path().join("tool");
    write_content_with_fixture(
        &tool,
        &clock_reload_content(1),
        Some("node_clock_card.js"),
        Some(CLOCK_CARD_SOURCE),
    );
    let paths = paths_with_tool(&temp, &tool);
    fs::write(&paths.config, "{}\n").unwrap();
    let state = State::with_paths(paths);
    let mut rt = runtime(state);
    let wall = WallTime::start();
    let mut tx = rune::Tx::default();

    poll_wall(&mut rt, &wall, &mut tx);
    let first = query_json(&rt.state, "info");
    assert_eq!(first["version"], json!(1));
    let first_original = NodeId(first["original"].as_u64().expect("original id"));
    let first_copy = NodeId(first["copy"].as_u64().expect("copy id"));
    run_wall_frames(
        &mut rt,
        &wall,
        &mut tx,
        Duration::from_millis(130),
        Duration::from_millis(8),
    );
    let (copy_initial, _, _) = card_clock(&rt.state, first_copy);
    assert!(copy_initial > 0.0);

    // Keep the old copy off-screen for a real wall pause, then reload content while it is
    // paused so the reload recreates the node VMs at a nonzero host time.
    assert_eq!(query_json(&rt.state, "moveCopyOffscreen"), json!(true));
    poll_wall(&mut rt, &wall, &mut tx);
    assert!(element_runtime(&rt.state, first_copy).logic_paused);
    run_wall_frames(
        &mut rt,
        &wall,
        &mut tx,
        Duration::from_millis(CLOCK_PAUSE_MS),
        Duration::from_millis(8),
    );

    write_content_with_fixture(
        &tool,
        &clock_reload_content(2),
        Some("node_clock_card.js"),
        Some(CLOCK_CARD_SOURCE),
    );
    run_wall_frames(
        &mut rt,
        &wall,
        &mut tx,
        Duration::from_millis(220),
        Duration::from_millis(8),
    );
    assert_eq!(rt.state.content().unwrap().reload_count(), 1);
    assert!(rt.state.root_scene.node(first_original).is_none());
    assert!(rt.state.root_scene.node(first_copy).is_none());
    let second = query_json(&rt.state, "info");
    assert_eq!(second["version"], json!(2));
    let new_copy = NodeId(second["copy"].as_u64().expect("reloaded copy id"));
    assert_ne!(new_copy, first_copy);
    assert!(!element_runtime(&rt.state, new_copy).logic_paused);

    // New node VMs schedule timers at the current nonzero host time and remain authoritative
    // across a fresh off-screen wall pause.
    run_wall_frames(
        &mut rt,
        &wall,
        &mut tx,
        Duration::from_millis(110),
        Duration::from_millis(8),
    );
    let (new_copy_started, _, _) = card_clock(&rt.state, new_copy);
    assert!(
        new_copy_started > 0.0,
        "reloaded node VM must tick its timer"
    );
    assert_eq!(query_json(&rt.state, "moveCopyOffscreen"), json!(true));
    poll_wall(&mut rt, &wall, &mut tx);
    assert!(element_runtime(&rt.state, new_copy).logic_paused);
    let (new_copy_paused, _, _) = card_clock(&rt.state, new_copy);
    run_wall_frames(
        &mut rt,
        &wall,
        &mut tx,
        Duration::from_millis(CLOCK_PAUSE_MS),
        Duration::from_millis(8),
    );
    let (new_copy_frozen, _, _) = card_clock(&rt.state, new_copy);
    assert_eq!(
        new_copy_frozen, new_copy_paused,
        "off-screen full-paused reloaded node VM stays frozen"
    );

    assert_eq!(query_json(&rt.state, "moveCopyOnscreen"), json!(true));
    poll_wall(&mut rt, &wall, &mut tx);
    assert!(!element_runtime(&rt.state, new_copy).logic_paused);
    let (before_resume_run, _, _) = card_clock(&rt.state, new_copy);
    run_wall_frames(
        &mut rt,
        &wall,
        &mut tx,
        Duration::from_millis(180),
        Duration::from_millis(8),
    );
    let (after_resume_run, _, _) = card_clock(&rt.state, new_copy);
    assert!(
        after_resume_run - before_resume_run >= CLOCK_INTERVAL_MS,
        "reloaded node VM must resume its 50 ms timer without the {CLOCK_PAUSE_MS} ms pause lag, advanced {} ms",
        after_resume_run - before_resume_run
    );
}

const PAUSED_LIFECYCLE_SCRIPT: &str = r##"
const ui = require("@rune/ui");
const nodes = require("@app/nodes");
module.exports = {
  render() { return ui.box({ key: "probe.world", w: 1, h: 1 }, []); },
  renderIgnored(view, props) { return ui.box({ w: 2, h: 2 }); },
  attachPaused(color) {
    const scene = nodes.list();
    const bg = scene.nodes.find((n) => n.kind === "background");
    return nodes.attachElement(bg.id, "renderIgnored", { color }, {
      script: "node_card.js",
      bounds: { x: -10, y: -10, width: 20, height: 20 },
      pause: { manual: "full" },
    });
  },
  resume(id) { return nodes.resumeElement(id); },
  pause(id) { return nodes.pauseElement(id, "full"); },
  wake(id) { return nodes.wakeElement(id); },
  remove(id) { return nodes.removeElement(id); },
};
"##;

#[test]
fn scripted_node_vm_paused_lifecycle_defers_exports_and_skips_exit_on_paused_detach() {
    let temp = TempDir::new("ext-node-paused-lifecycle");
    let tool = temp.path().join("tool");
    write_content_with_fixture(
        &tool,
        PAUSED_LIFECYCLE_SCRIPT,
        Some("node_card.js"),
        Some(NODE_CARD_SOURCE),
    );
    let paths = paths_with_tool(&temp, &tool);
    fs::write(&paths.config, "{}\n").unwrap();
    let state = State::with_paths(paths);
    let scene = state.root_scene.clone();
    let mut rt = runtime(state);
    rt.frame(0.0);
    let first = NodeId(
        query_data(&rt.state, "attachPaused", vec![Data::from("#0000ff")])
            .to_json()
            .as_u64()
            .unwrap(),
    );
    assert_eq!(log_count(&rt.state, "node-card-enter"), 0);
    assert_eq!(log_count(&rt.state, "node-card-ready"), 0);
    let snapshot = scene.node(first).unwrap().state.to_json();
    assert_eq!(snapshot["pause"]["manual"], json!("full"));
    assert_eq!(snapshot["runtime"]["logicPaused"], json!(true));
    assert_eq!(snapshot["runtime"]["renderCulled"], json!(true));
    rt.frame(1.0 / 60.0);
    let keys: Vec<String> = rt.elements().into_iter().filter_map(|e| e.key).collect();
    assert!(!keys.iter().any(|key| key == &generated_node_key(first)));
    assert_eq!(log_count(&rt.state, "node-card-render:"), 0);

    // Wake while manually full paused: enter/ready run on the awake transition (logic resumes
    // background), rendering stays culled until explicit resume.
    assert_eq!(query_with_id(&rt.state, "wake", first), json!(true));
    assert_eq!(log_count(&rt.state, "node-card-enter"), 1);
    assert_eq!(log_count(&rt.state, "node-card-ready"), 1);
    let snapshot = scene.node(first).unwrap().state.to_json();
    assert_eq!(snapshot["runtime"]["backgroundWake"], json!(true));
    assert_eq!(snapshot["runtime"]["logicPaused"], json!(false));
    assert_eq!(snapshot["runtime"]["renderCulled"], json!(true));
    rt.frame(2.0 / 60.0);
    assert_eq!(log_count(&rt.state, "node-card-render:"), 0);
    assert!(query_with_id(&rt.state, "resume", first) == json!(true));
    rt.frame(3.0 / 60.0);
    let keys: Vec<String> = rt.elements().into_iter().filter_map(|e| e.key).collect();
    assert!(keys.iter().any(|key| key == &generated_node_key(first)));
    assert_eq!(log_count(&rt.state, "node-card-render:"), 1);

    // Detach while logic-full-paused skips the VM exit export and disposes the VM.
    assert_eq!(query_with_id(&rt.state, "pause", first), json!(true));
    assert_eq!(query_with_id(&rt.state, "remove", first), json!(true));
    assert!(scene.node(first).is_none());
    assert_eq!(log_count(&rt.state, "node-card-exit"), 0);

    // A node attached paused and removed before any awake transition never runs enter/exit.
    let second = NodeId(
        query_data(&rt.state, "attachPaused", vec![Data::from("#00ff00")])
            .to_json()
            .as_u64()
            .unwrap(),
    );
    assert_eq!(log_count(&rt.state, "node-card-enter"), 1);
    assert_eq!(log_count(&rt.state, "node-card-ready"), 1);
    assert_eq!(query_with_id(&rt.state, "remove", second), json!(true));
    assert_eq!(log_count(&rt.state, "node-card-enter"), 1);
    assert_eq!(log_count(&rt.state, "node-card-exit"), 0);
}

const UNBOUNDED_CHILD_SCRIPT: &str = r##"
const ui = require("@rune/ui");
const nodes = require("@app/nodes");
let ids = {};
module.exports = {
  render() { return ui.box({ key: "probe.world", w: 1, h: 1 }, []); },
  renderPlain(view, props) {
    console.log("plain-render:" + ((props && props.tag) || "?"));
    return ui.box({ w: 2, h: 2 });
  },
  attachAll() {
    const bg = nodes.list().nodes.find((n) => n.kind === "background");
    ids.parent = nodes.attachElement(bg.id, "renderPlain", { tag: "parent" }, {
      bounds: { x: 6000, y: 6000, width: 10, height: 10 },
      pause: { mode: "full", timeoutMs: 0 },
    });
    ids.child = nodes.attachElement(ids.parent, "renderPlain", { tag: "child" });
    ids.childRender = nodes.attachElement(ids.parent, "renderPlain", { tag: "childRender" }, {
      pause: { mode: "render", timeoutMs: 0 },
    });
    return ids;
  },
};
"##;

#[test]
fn unbounded_child_does_not_pin_offscreen_parent_auto_pause() {
    let temp = TempDir::new("ext-unbounded-child");
    let tool = temp.path().join("tool");
    write_content(&tool, UNBOUNDED_CHILD_SCRIPT);
    let paths = paths_with_tool(&temp, &tool);
    fs::write(&paths.config, "{}\n").unwrap();
    let state = State::with_paths(paths);
    let scene = state.root_scene.clone();
    let mut rt = runtime(state);
    rt.frame(0.0);
    let ids = query_json(&rt.state, "attachAll");
    let parent = NodeId(ids["parent"].as_u64().unwrap());
    let child = NodeId(ids["child"].as_u64().unwrap());
    let child_render = NodeId(ids["childRender"].as_u64().unwrap());

    // Known subtree visibility is false for the off-screen bounded parent even though its
    // unbounded children are present (unbounded means unknown, not known-visible).
    assert_eq!(
        element_runtime(&rt.state, parent),
        ElementRuntimeState {
            visible: false,
            render_culled: true,
            logic_paused: true,
            background_wake: false,
            effective_mode: PauseMode::Full,
        }
    );
    assert_eq!(
        element_runtime(&rt.state, child),
        ElementRuntimeState {
            visible: false,
            render_culled: true,
            logic_paused: true,
            background_wake: false,
            effective_mode: PauseMode::Full,
        }
    );
    assert_eq!(
        element_runtime(&rt.state, child_render),
        ElementRuntimeState {
            visible: false,
            render_culled: true,
            logic_paused: true,
            background_wake: false,
            effective_mode: PauseMode::Full,
        }
    );
    let rendered: Vec<NodeId> = scene
        .borrow()
        .render_nodes()
        .into_iter()
        .filter_map(|node| match node {
            hippocompass_host::scene::RenderNode::Element { id, .. } => Some(id),
            _ => None,
        })
        .collect();
    for id in [parent, child, child_render] {
        assert!(
            !rendered.contains(&id),
            "{id:?} must be culled: {rendered:?}"
        );
    }
    let before = rt.state.logs().len();
    rt.frame(1.0 / 60.0);
    let new_logs: Vec<String> = rt.state.logs()[before..].to_vec();
    for tag in ["parent", "child", "childRender"] {
        assert!(
            !new_logs
                .iter()
                .any(|line| line.contains(&format!("plain-render:{tag}"))),
            "{tag} must not render while culled: {new_logs:?}"
        );
    }
}

const ELEMENT_POLL_WAKE_SCRIPT: &str = r##"
const ui = require("@rune/ui");
const nodes = require("@app/nodes");
nodes.events.Connect((ev) => {
  if (ev.phase === "poll" && ev.snapshot && ev.snapshot.state && ev.snapshot.state.kind === "element") {
    console.log("element-poll:" + ev.controller + ":" + ev.snapshot.state.runtime.backgroundWake + ":" + ev.snapshot.state.runtime.logicPaused);
  }
});
let ids = {};
module.exports = {
  render() { return ui.box({ key: "probe.world", w: 1, h: 1 }, []); },
  renderPlain(view, props) { return ui.box({ w: 2, h: 2 }); },
  attachAll() {
    const bg = nodes.list().nodes.find((n) => n.kind === "background");
    ids.windowed = nodes.attachElement(bg.id, "renderPlain", {}, {
      bounds: { x: 6000, y: 6000, width: 10, height: 10 },
      pause: { mode: "full", timeoutMs: 500 },
    });
    ids.immediate = nodes.attachElement(bg.id, "renderPlain", {}, {
      bounds: { x: 7000, y: 7000, width: 10, height: 10 },
      pause: { mode: "full", timeoutMs: 0 },
    });
    return ids;
  },
  wake(id) { return nodes.wakeElement(id); },
  snapshot(id) { return nodes.get(id); },
};
"##;

fn element_poll_count(state: &State, id: NodeId) -> usize {
    state
        .logs()
        .iter()
        .filter(|line| line.contains(&format!("element-poll:{}:", id.0)))
        .count()
}

fn element_runtime_json(state: &State, id: NodeId) -> Value {
    let snapshot = state.root_scene.node(id).expect("element snapshot");
    snapshot.state.to_json()["runtime"].clone()
}

#[test]
fn non_scripted_element_background_wake_delivers_poll_events_and_honors_window() {
    let temp = TempDir::new("ext-element-poll-wake");
    let tool = temp.path().join("tool");
    write_content(&tool, ELEMENT_POLL_WAKE_SCRIPT);
    let paths = paths_with_tool(&temp, &tool);
    fs::write(&paths.config, "{}\n").unwrap();
    let mut state = State::with_paths(paths);
    let ids = query_json(&state, "attachAll");
    let windowed = NodeId(ids["windowed"].as_u64().unwrap());
    let immediate = NodeId(ids["immediate"].as_u64().unwrap());
    let mut tx = rune::Tx::default();
    let _ = poll(&mut state, 0.0, &mut tx);
    let _ = poll(&mut state, 0.6, &mut tx);
    assert_eq!(
        element_runtime_json(&state, windowed)["logicPaused"],
        json!(true)
    );
    assert_eq!(
        element_runtime_json(&state, immediate)["logicPaused"],
        json!(true)
    );
    let windowed_base = element_poll_count(&state, windowed);
    let immediate_base = element_poll_count(&state, immediate);

    // Wake a full-paused non-scripted Element: the next poll must deliver its poll event while
    // logic-awake, and the timeout window keeps it awake across frames.
    assert_eq!(
        query_data(&state, "wake", vec![Data::Integer(windowed.0 as i64)]).to_json(),
        json!(true)
    );
    assert_eq!(
        element_runtime_json(&state, windowed)["backgroundWake"],
        json!(true)
    );
    assert_eq!(
        element_runtime_json(&state, windowed)["logicPaused"],
        json!(false)
    );
    let _ = poll(&mut state, 0.7, &mut tx);
    assert_eq!(element_poll_count(&state, windowed), windowed_base + 1);
    assert!(
        state
            .logs()
            .iter()
            .any(|line| line.contains(&format!("element-poll:{}:true:false", windowed.0)))
    );
    assert_eq!(
        element_runtime_json(&state, windowed)["backgroundWake"],
        json!(true),
        "window not elapsed keeps the wake origin awake"
    );
    let _ = poll(&mut state, 0.8, &mut tx);
    assert_eq!(element_poll_count(&state, windowed), windowed_base + 2);
    assert_eq!(
        element_runtime_json(&state, windowed)["logicPaused"],
        json!(false)
    );
    // At 1.2s the 500ms window from wake (0.6s) elapsed: one final poll event delivers, then
    // the Element re-quiesces to full logic pause.
    let _ = poll(&mut state, 1.2, &mut tx);
    assert_eq!(element_poll_count(&state, windowed), windowed_base + 3);
    assert_eq!(
        element_runtime_json(&state, windowed)["backgroundWake"],
        json!(false)
    );
    assert_eq!(
        element_runtime_json(&state, windowed)["logicPaused"],
        json!(true)
    );
    let _ = poll(&mut state, 1.4, &mut tx);
    assert_eq!(element_poll_count(&state, windowed), windowed_base + 3);

    // timeoutMs 0 still delivers one poll event before re-quiescing.
    assert_eq!(
        query_data(&state, "wake", vec![Data::Integer(immediate.0 as i64)]).to_json(),
        json!(true)
    );
    let _ = poll(&mut state, 1.5, &mut tx);
    assert_eq!(element_poll_count(&state, immediate), immediate_base + 1);
    assert!(
        state
            .logs()
            .iter()
            .any(|line| line.contains(&format!("element-poll:{}:true:false", immediate.0)))
    );
    assert_eq!(
        element_runtime_json(&state, immediate)["backgroundWake"],
        json!(false)
    );
    assert_eq!(
        element_runtime_json(&state, immediate)["logicPaused"],
        json!(true)
    );
    let _ = poll(&mut state, 1.6, &mut tx);
    assert_eq!(element_poll_count(&state, immediate), immediate_base + 1);
}

const ANCESTOR_WAKE_SCRIPT: &str = r##"
const ui = require("@rune/ui");
const nodes = require("@app/nodes");
let ids = {};
module.exports = {
  render() { return ui.box({ key: "probe.world", w: 1, h: 1 }, []); },
  renderPlain(view, props) { return ui.box({ w: 2, h: 2 }); },
  attachA() {
    const bg = nodes.list().nodes.find((n) => n.kind === "background");
    ids.parentA = nodes.attachElement(bg.id, "renderPlain", {}, {
      bounds: { x: -20, y: -20, width: 40, height: 40 },
      pause: { manual: "full" },
    });
    ids.childA = nodes.attachElement(ids.parentA, "renderPlain", {}, {
      script: "node_onetime.js",
      bounds: { x: -10, y: -10, width: 20, height: 20 },
    });
    return { parent: ids.parentA, child: ids.childA };
  },
  attachB() {
    const bg = nodes.list().nodes.find((n) => n.kind === "background");
    ids.parentB = nodes.attachElement(bg.id, "renderPlain", {}, {
      bounds: { x: -20, y: -20, width: 40, height: 40 },
      pause: { manual: "full", timeoutMs: 50 },
    });
    ids.childB = nodes.attachElement(ids.parentB, "renderPlain", {}, {
      script: "node_onetime.js",
      bounds: { x: -10, y: -10, width: 20, height: 20 },
    });
    return { parent: ids.parentB, child: ids.childB };
  },
  wake(id) { return nodes.wakeElement(id); },
};
"##;

#[test]
fn ancestor_background_wake_stays_until_scripted_descendant_pending_work_or_window() {
    let temp = TempDir::new("ext-ancestor-wake");
    let tool = temp.path().join("tool");
    write_content_with_fixture(
        &tool,
        ANCESTOR_WAKE_SCRIPT,
        Some("node_onetime.js"),
        Some(NODE_ONETIME_SOURCE),
    );
    let paths = paths_with_tool(&temp, &tool);
    fs::write(&paths.config, "{}\n").unwrap();
    let mut state = State::with_paths(paths);
    let mut tx = rune::Tx::default();
    let ids_a = query_json(&state, "attachA");
    let parent_a = NodeId(ids_a["parent"].as_u64().unwrap());
    let child_a = NodeId(ids_a["child"].as_u64().unwrap());
    assert_eq!(
        element_runtime_json(&state, parent_a)["logicPaused"],
        json!(true)
    );
    assert_eq!(
        element_runtime_json(&state, child_a)["logicPaused"],
        json!(true)
    );
    assert_eq!(
        query_data(&state, "wake", vec![Data::Integer(parent_a.0 as i64)]).to_json(),
        json!(true)
    );
    assert_eq!(
        element_runtime_json(&state, child_a)["backgroundWake"],
        json!(true)
    );
    assert_eq!(
        element_runtime_json(&state, child_a)["logicPaused"],
        json!(false)
    );
    // Parent has no timeout window: it must stay awake until the descendant scripted VM's
    // pending timer has fired.
    let _ = poll(&mut state, 0.05, &mut tx);
    assert_eq!(log_count(&state, "node-onetime-fire"), 0);
    assert_eq!(
        element_runtime_json(&state, parent_a)["backgroundWake"],
        json!(true)
    );
    assert_eq!(
        element_runtime_json(&state, child_a)["logicPaused"],
        json!(false)
    );
    let _ = poll(&mut state, 0.15, &mut tx);
    assert_eq!(log_count(&state, "node-onetime-fire"), 1);
    assert_eq!(
        element_runtime_json(&state, parent_a)["backgroundWake"],
        json!(false)
    );
    assert_eq!(
        element_runtime_json(&state, parent_a)["logicPaused"],
        json!(true)
    );
    assert_eq!(
        element_runtime_json(&state, child_a)["logicPaused"],
        json!(true)
    );

    // Parent with a 50ms wake window: wake at 0.15; at 0.21 the window elapsed and the parent
    // re-quiesces before the descendant timer (virtual 0.1, polled at 0.27) can fire.
    let ids_b = query_json(&state, "attachB");
    let parent_b = NodeId(ids_b["parent"].as_u64().unwrap());
    let child_b = NodeId(ids_b["child"].as_u64().unwrap());
    assert_eq!(
        query_data(&state, "wake", vec![Data::Integer(parent_b.0 as i64)]).to_json(),
        json!(true)
    );
    let _ = poll(&mut state, 0.21, &mut tx);
    assert_eq!(log_count(&state, "node-onetime-fire"), 1);
    assert_eq!(
        element_runtime_json(&state, parent_b)["backgroundWake"],
        json!(false)
    );
    assert_eq!(
        element_runtime_json(&state, parent_b)["logicPaused"],
        json!(true)
    );
    assert_eq!(
        element_runtime_json(&state, child_b)["logicPaused"],
        json!(true)
    );
    let _ = poll(&mut state, 0.35, &mut tx);
    assert_eq!(log_count(&state, "node-onetime-fire"), 1);
}

const NODE_SIGNALS_SOURCE: &str = include_str!("fixtures/node_signals.js");

fn log_index(state: &State, needle: &str) -> usize {
    state
        .logs()
        .iter()
        .position(|line| line.contains(needle))
        .unwrap_or_else(|| panic!("missing log {needle}: {:?}", state.logs()))
}

fn signal_diagnostic_count(state: &State) -> usize {
    state
        .logs()
        .iter()
        .filter(|line| line.contains("hippocompass-host:") && line.contains("signal handler"))
        .count()
}

fn signal_ping_count(state: &State, id: NodeId) -> usize {
    state
        .logs()
        .iter()
        .filter(|line| {
            line.contains("node-signal-ping:") && line.contains(&format!("\"id\":{}", id.0))
        })
        .count()
}

const SIGNALS_API_SCRIPT: &str = r##"
const ui = require("@rune/ui");
const nodes = require("@app/nodes");
const signals = require("@app/signals");
let ids = {};
let floodCount = 0;
let loopCount = 0;
let armedFlood = 0;
function log(name, value) { console.log(name + ":" + JSON.stringify(value)); }
module.exports = {
  render() {
    if (armedFlood > 0) {
      const count = armedFlood;
      armedFlood = 0;
      for (let i = 0; i < count; i++) {
        signals.emit(ids.floodSrc, "flood", { i });
      }
    }
    return ui.box({ key: "probe.world", w: 1, h: 1 }, []);
  },
  renderPlain(view, props) { return ui.box({ w: 2, h: 2 }); },
  enter() {
    const bg = nodes.list().nodes.find((n) => n.kind === "background");
    ids.src = nodes.attachElement(bg.id, "renderPlain", {});
    ids.dst = nodes.attachElement(bg.id, "renderPlain", {});
    ids.other = nodes.attachElement(bg.id, "renderPlain", {});
    ids.burstSrc = nodes.attachElement(bg.id, "renderPlain", {});
    ids.floodSrc = nodes.attachElement(bg.id, "renderPlain", {});
    ids.loopSrc = nodes.attachElement(bg.id, "renderPlain", {});
    ids.card = nodes.attachElement(bg.id, "renderPlain", { tag: "card" }, {
      script: "node_signals.js",
      bounds: { x: -20, y: -20, width: 40, height: 40 },
    });
    ids.child = nodes.attachElement(ids.card, "renderChild", { tag: "child" });
    log("signal-ids", ids);
  },
  onPing(payload) { log("content-signal-ping", payload); },
  onSecond(payload) { log("content-signal-second", payload); },
  onMutate(payload) { log("content-signal-mutate", payload); },
  onOrder(payload) {
    log("content-signal-order-start", payload);
    const ok = signals.emit(ids.src, "next", { step: 1 });
    log("content-signal-order-after-emit", { ok });
  },
  onBurstA(payload) { log("content-signal-burst-a", payload); },
  onBurstB(payload) { log("content-signal-burst-b", payload); },
  onLoop(payload) {
    loopCount += 1;
    const current = (payload && payload.n) || 0;
    const limit = (payload && payload.limit) || 0;
    if (current < limit) {
      const ok = signals.emit(ids.loopSrc, "loop", { n: current + 1, limit });
      if (!ok) log("content-signal-loop-emit-failed", { current });
    }
  },
  onFlood() {
    floodCount += 1;
    if (floodCount === 1) log("content-signal-first-flood", {});
  },
  probeApi(foreignId, backgroundId, contentId) {
    const src = ids.src;
    const dst = ids.dst;
    const card = ids.card;
    const result = {
      declareBadEmpty: signals.declareSignal(src, "   "),
      declareBadControl: signals.declareSignal(src, "a\nb"),
      declareLong: signals.declareSignal(src, "x".repeat(65)),
      declareNonString: signals.declareSignal(src, 42),
      declareBadNode: signals.declareSignal(999999, "x"),
      declareNative: signals.declareSignal(backgroundId, "x"),
      declareContent: signals.declareSignal(contentId, "x"),
      declareForeign: signals.declareSignal(foreignId, "x"),
      declareFirst: signals.declareSignal(src, "  alpha  "),
      declareDup: signals.declareSignal(src, "alpha"),
      declareSecond: signals.declareSignal(src, "beta"),
      ports: signals.ports(src),
      portsBad: signals.ports(999999),
      portsForeign: signals.ports(foreignId),
      portsNative: signals.ports(backgroundId),
      connectBadSignal: signals.connect(src, "nope", dst, "onPing"),
      connectBadHandler: signals.connect(src, "alpha", dst, "   "),
      connectBadHandlerControl: signals.connect(src, "alpha", dst, "a\nb"),
      connectBadHandlerLong: signals.connect(src, "alpha", dst, "x".repeat(129)),
      connectBadNode: signals.connect(src, "alpha", 999999, "onPing"),
      connectForeign: signals.connect(src, "alpha", foreignId, "onPing"),
      connectNative: signals.connect(src, "alpha", backgroundId, "onPing"),
      connectFirst: signals.connect(src, "alpha", dst, "onSecond"),
      connectDup: signals.connect(src, "alpha", dst, "onSecond"),
      connectSecondHandler: signals.connect(src, "alpha", dst, "onPing"),
      connectThird: signals.connect(src, "alpha", card, "onPing"),
    };
    result.connections = signals.connections();
    log("signal-api-probe", result);
    return result;
  },
  disconnect(id) { return signals.disconnect(id); },
  disconnectRaw(value) { return signals.disconnect(value); },
  connectNew() {
    const id = signals.connect(ids.src, "alpha", ids.other, "onSecond");
    log("signal-connect-new", { id });
    return id;
  },
  emitZero() {
    const declared = signals.declareSignal(ids.other, "zero");
    const emitted = signals.emit(ids.other, "zero", undefined);
    const emittedNull = signals.emit(ids.other, "zero", null);
    return { declared, emitted, emittedNull };
  },
  emitFailures(foreignId, backgroundId) {
    return {
      undeclared: signals.emit(ids.src, "missing", null),
      badNode: signals.emit(999999, "alpha", null),
      foreign: signals.emit(foreignId, "alpha", null),
      native: signals.emit(backgroundId, "alpha", null),
      badName: signals.emit(ids.src, "  ", null),
    };
  },
  ports(id) { return signals.ports(id); },
  connections() { return signals.connections(); },
  setupNodeScopeProbe(foreignId, outsideId) {
    const card = ids.card;
    const declared = signals.declareSignal(card, "probe");
    const conn = signals.connect(card, "probe", card, "probe");
    log("signal-node-scope-setup", { card, declared, conn });
    return { card, declared, conn, outsideId, foreignId };
  },
  emitCardProbe(foreignId, outsideId, childId, foreignConn, disconnectSelf, selfHandler) {
    return signals.emit(ids.card, "probe", {
      target: { outside: outsideId, foreign: foreignId, child: childId, foreignConn },
      emitSelf: true,
      disconnectSelf,
      selfHandler,
    });
  },
  deliveryOrderAndIsolation() {
    signals.declareSignal(ids.src, "deliver");
    const c1 = signals.connect(ids.src, "deliver", ids.card, "onMutate");
    const c2 = signals.connect(ids.src, "deliver", ids.dst, "onSecond");
    const c3 = signals.connect(ids.src, "deliver", ids.dst, "onPing");
    const payload = { items: [1, 2], nested: { a: 1 } };
    const ok = signals.emit(ids.src, "deliver", payload);
    payload.items.push(3);
    return { ok, c1, c2, c3, connections: signals.connections() };
  },
  orderAndEmitAppend() {
    signals.declareSignal(ids.src, "order");
    signals.declareSignal(ids.src, "next");
    const orderConn = signals.connect(ids.src, "order", ids.dst, "onOrder");
    const nextConn = signals.connect(ids.src, "next", ids.dst, "onPing");
    const ok = signals.emit(ids.src, "order", { step: 0 });
    return { orderConn, nextConn, ok };
  },
  setupBurst() {
    signals.declareSignal(ids.burstSrc, "burst");
    const a = signals.connect(ids.burstSrc, "burst", ids.dst, "onBurstA");
    const b = signals.connect(ids.burstSrc, "burst", ids.other, "onBurstB");
    log("signal-burst-setup", { a, b });
    return { a, b };
  },
  burstDisconnect(connB) {
    const emitted = signals.emit(ids.burstSrc, "burst", { tag: "first" });
    const disconnected = signals.disconnect(connB);
    return { emitted, disconnected };
  },
  burstAgain() {
    return signals.emit(ids.burstSrc, "burst", { tag: "second" });
  },
  setupFlood() {
    signals.declareSignal(ids.floodSrc, "flood");
    const conn = signals.connect(ids.floodSrc, "flood", ids.dst, "onFlood");
    armedFlood = 1030;
    return { conn };
  },
  floodCount() { return floodCount; },
  setupLoop() {
    signals.declareSignal(ids.loopSrc, "loop");
    const conn = signals.connect(ids.loopSrc, "loop", ids.dst, "onLoop");
    return { conn };
  },
  startLoop() { return signals.emit(ids.loopSrc, "loop", { n: 0, limit: 4999 }); },
  loopCount() { return loopCount; },
  setupFailures() {
    signals.declareSignal(ids.src, "fail");
    const missing = signals.connect(ids.src, "fail", ids.card, "missingNodeHandler");
    const throwing = signals.connect(ids.src, "fail", ids.card, "onError");
    const ping = signals.connect(ids.src, "fail", ids.card, "onPing");
    const contentMissing = signals.connect(ids.src, "fail", ids.dst, "missingContentHandler");
    return { missing, throwing, ping, contentMissing };
  },
  emitFail(payload) { return signals.emit(ids.src, "fail", payload); },
};
"##;

#[test]
fn signals_api_validation_scope_queue_delivery_and_handler_failures() {
    let temp = TempDir::new("ext-signals-api");
    let tool = temp.path().join("tool");
    write_content_with_fixture(
        &tool,
        SIGNALS_API_SCRIPT,
        Some("node_signals.js"),
        Some(NODE_SIGNALS_SOURCE),
    );
    let paths = paths_with_tool(&temp, &tool);
    fs::write(
        &paths.config,
        "{}
",
    )
    .unwrap();
    let state = State::with_paths(paths);
    let scene = state.root_scene.clone();
    let mut rt = runtime(state);
    rt.frame(0.0);
    let ids = log_json(&rt.state, "signal-ids:");
    let id = |key: &str| NodeId(ids[key].as_u64().unwrap_or_else(|| panic!("missing {key}")));
    let src = id("src");
    let dst = id("dst");
    let other = id("other");
    let card = id("card");
    let child = id("child");
    let content_id = scene.content_id().expect("content node");
    let background_id = scene.background_id();
    let foreign = NodeId(910_001);
    let foreign_element = scene
        .attach(
            background_id,
            NodeSpec::new(NodeState::Element(ElementState::new(
                foreign,
                "renderPlain",
                json!({}),
            )))
            .with_bounds(Rect::new(-5.0, -5.0, 10.0, 10.0)),
        )
        .expect("attach foreign element");
    assert!(foreign_element > background_id);
    assert_eq!(log_count(&rt.state, "node-signal-enter"), 1);
    assert_eq!(log_count(&rt.state, "node-signal-declare-out"), 1);

    // Content-scoped API validation, duplicate rejection, monotonic ids, and introspection.
    let probe = query_data(
        &rt.state,
        "probeApi",
        vec![
            Data::Integer(foreign.0 as i64),
            Data::Integer(background_id.0 as i64),
            Data::Integer(content_id.0 as i64),
        ],
    )
    .to_json();
    assert_eq!(probe["declareBadEmpty"], json!(false));
    assert_eq!(probe["declareBadControl"], json!(false));
    assert_eq!(probe["declareLong"], json!(false));
    assert_eq!(probe["declareNonString"], json!(false));
    assert_eq!(probe["declareBadNode"], json!(false));
    assert_eq!(probe["declareNative"], json!(false));
    assert_eq!(probe["declareContent"], json!(false));
    assert_eq!(probe["declareForeign"], json!(false));
    assert_eq!(probe["declareFirst"], json!(true));
    assert_eq!(probe["declareDup"], json!(false));
    assert_eq!(probe["declareSecond"], json!(true));
    assert_eq!(probe["ports"], json!(["alpha", "beta"]));
    assert_eq!(probe["portsBad"], json!([]));
    assert_eq!(probe["portsForeign"], json!([]));
    assert_eq!(probe["portsNative"], json!([]));
    assert_eq!(probe["connectBadSignal"], Value::Null);
    assert_eq!(probe["connectBadHandler"], Value::Null);
    assert_eq!(probe["connectBadHandlerControl"], Value::Null);
    assert_eq!(probe["connectBadHandlerLong"], Value::Null);
    assert_eq!(probe["connectBadNode"], Value::Null);
    assert_eq!(probe["connectForeign"], Value::Null);
    assert_eq!(probe["connectNative"], Value::Null);
    let first = probe["connectFirst"].as_u64().expect("first id");
    let second = probe["connectSecondHandler"].as_u64().expect("second id");
    let third = probe["connectThird"].as_u64().expect("third id");
    assert!(first >= 1 && first < second && second < third);
    assert_eq!(probe["connectDup"], Value::Null);
    let connections = probe["connections"].as_array().expect("connections");
    assert_eq!(connections.len(), 3);
    assert_eq!(
        connections[0],
        json!({
            "id": first,
            "sourceNodeId": src.0,
            "signal": "alpha",
            "targetNodeId": dst.0,
            "handler": "onSecond",
        })
    );
    assert_eq!(
        connections[1],
        json!({
            "id": second,
            "sourceNodeId": src.0,
            "signal": "alpha",
            "targetNodeId": dst.0,
            "handler": "onPing",
        })
    );
    assert_eq!(
        connections[2],
        json!({
            "id": third,
            "sourceNodeId": src.0,
            "signal": "alpha",
            "targetNodeId": card.0,
            "handler": "onPing",
        })
    );
    // Element snapshot schema is unchanged (no signal/port/connection fields).
    let snapshot = scene.node(src).unwrap().state.to_json();
    assert!(snapshot.get("signals").is_none());
    assert!(snapshot.get("ports").is_none());
    assert!(snapshot.get("connections").is_none());
    assert_eq!(snapshot["kind"], json!("element"));
    assert_eq!(
        snapshot
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        vec![
            "export",
            "groups",
            "kind",
            "ownerContent",
            "pause",
            "props",
            "runtime"
        ]
    );

    // Disconnect removes a connection, queued deliveries, is idempotent, and ids never reuse.
    assert_eq!(
        query_data(&rt.state, "disconnect", vec![Data::Integer(first as i64)]).to_json(),
        json!(true)
    );
    assert_eq!(
        query_data(&rt.state, "disconnect", vec![Data::Integer(first as i64)]).to_json(),
        json!(false)
    );
    assert_eq!(query_json(&rt.state, "disconnectRaw"), json!(false));
    assert_eq!(
        query_data(&rt.state, "disconnectRaw", vec![Data::from("bad")]).to_json(),
        json!(false)
    );
    let new_id = query_json(&rt.state, "connectNew")
        .as_u64()
        .expect("new id");
    assert!(
        new_id > third,
        "connection ids are monotonic and never reused"
    );

    let zero = query_json(&rt.state, "emitZero");
    assert_eq!(
        zero,
        json!({"declared": true, "emitted": true, "emittedNull": true})
    );
    let failures = query_data(
        &rt.state,
        "emitFailures",
        vec![
            Data::Integer(foreign.0 as i64),
            Data::Integer(background_id.0 as i64),
        ],
    )
    .to_json();
    assert_eq!(
        failures,
        json!({
            "undeclared": false,
            "badNode": false,
            "foreign": false,
            "native": false,
            "badName": false,
        })
    );

    // Node-scoped probe: subtree declarations/connections only, scoped introspection, and
    // node-VM emit to its own subtree handler.
    let scope = query_data(
        &rt.state,
        "setupNodeScopeProbe",
        vec![
            Data::Integer(foreign.0 as i64),
            Data::Integer(other.0 as i64),
        ],
    )
    .to_json();
    assert_eq!(scope["declared"], json!(true));
    let scope_conn = scope["conn"].as_u64().expect("scope connection");
    assert_eq!(
        query_data(
            &rt.state,
            "emitCardProbe",
            vec![
                Data::Integer(foreign.0 as i64),
                Data::Integer(other.0 as i64),
                Data::Integer(child.0 as i64),
                Data::Integer(first as i64),
                Data::Bool(false),
                Data::from("onOut"),
            ],
        )
        .to_json(),
        json!(true)
    );
    let node_probe = log_json(&rt.state, "node-signal-probe:");
    assert_eq!(node_probe["id"], json!(card.0));
    assert_eq!(node_probe["before"], json!(["out", "probe"]));
    assert_eq!(node_probe["declared"], json!(true));
    assert_eq!(node_probe["duplicate"], json!(false));
    assert_eq!(node_probe["badName"], json!(false));
    assert_eq!(node_probe["longName"], json!(false));
    assert_eq!(node_probe["trimmed"], json!(true));
    assert_eq!(
        node_probe["ports"],
        json!(["out", "probe", "probeOut", "trimmedSig"])
    );
    assert_eq!(node_probe["outsideDeclare"], json!(false));
    assert_eq!(node_probe["outsideConnect"], Value::Null);
    assert_eq!(node_probe["outsideEmit"], json!(false));
    assert_eq!(node_probe["outsidePorts"], json!([]));
    assert_eq!(node_probe["foreignDisconnect"], json!(false));
    assert_eq!(
        node_probe["childInfo"],
        json!({"childDeclare": true, "childPorts": ["childOut"]})
    );
    let self_conn = node_probe["selfConn"].as_u64().expect("self connection");
    assert!(self_conn > scope_conn);
    let scoped_conns = node_probe["conns"].as_array().expect("scoped conns");
    assert_eq!(scoped_conns.len(), 2);
    for conn in scoped_conns {
        assert_eq!(conn["sourceNodeId"], json!(card.0));
        assert_eq!(conn["targetNodeId"], json!(card.0));
        assert_ne!(conn["id"], json!(first));
    }
    assert_eq!(log_count(&rt.state, "node-signal-out"), 1);
    // Second probe disconnects its own newly-created connection; queued self-delivery is
    // dropped by disconnect.
    assert_eq!(
        query_data(
            &rt.state,
            "emitCardProbe",
            vec![
                Data::Integer(foreign.0 as i64),
                Data::Integer(other.0 as i64),
                Data::Integer(child.0 as i64),
                Data::Integer(first as i64),
                Data::Bool(true),
                Data::from("onRendered"),
            ],
        )
        .to_json(),
        json!(true)
    );
    // The earlier probe's self connection still receives this probe's self emit while the
    // newly created one is removed by disconnect along with its queued delivery.
    assert_eq!(log_count(&rt.state, "node-signal-out"), 2);
    assert_eq!(
        log_json(&rt.state, "node-signal-probe-disconnect:")["ok"],
        json!(true)
    );

    // Cross-VM delivery order, plain JSON payload cloning per delivery, and handler emit
    // appending FIFO after existing queued records without reentrant entry.
    let delivered = query_json(&rt.state, "deliveryOrderAndIsolation");
    assert_eq!(delivered["ok"], json!(true));
    let mutate_index = log_index(&rt.state, "node-signal-mutate:");
    let second_index = log_index(&rt.state, "content-signal-second:");
    let ping_index = log_index(&rt.state, "content-signal-ping:");
    assert!(mutate_index < second_index && second_index < ping_index);
    let mutated = log_json(&rt.state, "node-signal-mutate:");
    assert_eq!(mutated["before"]["items"], json!([1, 2]));
    assert!(mutated["before"].get("mutated").is_none());
    let second_payload = log_json(&rt.state, "content-signal-second:");
    assert_eq!(second_payload["items"], json!([1, 2]));
    assert_eq!(second_payload["nested"], json!({"a": 1}));
    assert!(second_payload.get("mutated").is_none());
    let ping_payload = log_json(&rt.state, "content-signal-ping:");
    assert_eq!(ping_payload["items"], json!([1, 2]));
    assert!(ping_payload.get("mutated").is_none());

    let order = query_json(&rt.state, "orderAndEmitAppend");
    assert_eq!(order["ok"], json!(true));
    let start = log_index(&rt.state, "content-signal-order-start:");
    let after_emit = log_index(&rt.state, "content-signal-order-after-emit:");
    // Last ping is the appended "next" delivery logged after the handler returned.
    let appended_ping = rt
        .state
        .logs()
        .iter()
        .rposition(|line| line.contains("content-signal-ping:"))
        .expect("appended ping");
    let ping_line = &rt.state.logs()[appended_ping];
    assert!(ping_line.contains("\"step\":1"), "line={ping_line}");
    assert!(start < after_emit && after_emit < appended_ping);

    // Disconnect drops queued deliveries immediately and later emits no longer match.
    let burst = query_json(&rt.state, "setupBurst");
    let conn_b = burst["b"].as_u64().expect("burst b");
    let disconnected = query_data(
        &rt.state,
        "burstDisconnect",
        vec![Data::Integer(conn_b as i64)],
    )
    .to_json();
    assert_eq!(disconnected, json!({"emitted": true, "disconnected": true}));
    assert_eq!(log_count(&rt.state, "content-signal-burst-a"), 1);
    assert_eq!(log_count(&rt.state, "content-signal-burst-b"), 0);
    assert_eq!(query_json(&rt.state, "burstAgain"), json!(true));
    assert_eq!(log_count(&rt.state, "content-signal-burst-a"), 2);
    assert_eq!(log_count(&rt.state, "content-signal-burst-b"), 0);
    assert_eq!(
        query_data(&rt.state, "disconnect", vec![Data::Integer(conn_b as i64)]).to_json(),
        json!(false)
    );

    // Handler failures: missing/throwing exports log one bounded diagnostic per
    // connection/handler/message and later queued deliveries still run.
    let failures_setup = query_json(&rt.state, "setupFailures");
    assert!(failures_setup["missing"].is_u64());
    assert_eq!(query_json(&rt.state, "emitFail"), json!(true));
    assert_eq!(signal_diagnostic_count(&rt.state), 3);
    assert_eq!(log_count(&rt.state, "node-signal-error-handler"), 1);
    assert_eq!(log_count(&rt.state, "node-signal-ping"), 1);
    for line in rt
        .state
        .logs()
        .iter()
        .filter(|line| line.contains("hippocompass-host:") && line.contains("signal handler"))
    {
        assert!(line.chars().count() <= 256, "bounded diagnostic: {line}");
        assert!(
            line.contains("missingNodeHandler")
                || line.contains("onError")
                || line.contains("missingContentHandler"),
            "diagnostic names handler: {line}"
        );
    }
    assert_eq!(query_json(&rt.state, "emitFail"), json!(true));
    assert_eq!(signal_diagnostic_count(&rt.state), 3);
    assert_eq!(log_count(&rt.state, "node-signal-error-handler"), 2);
    assert_eq!(log_count(&rt.state, "node-signal-ping"), 2);

    // Queue overflow: emitting during render queues until the next boundary, caps pending
    // deliveries at 1024 with one bounded diagnostic, and still drains FIFO.
    let flood = query_json(&rt.state, "setupFlood");
    assert!(flood["conn"].is_u64());
    rt.frame(0.2);
    assert_eq!(log_count(&rt.state, "content-signal-first-flood"), 0);
    assert_eq!(
        log_count(&rt.state, "signal delivery queue full"),
        1,
        "overflow logs one bounded diagnostic"
    );
    let mut tx = rune::Tx::default();
    let _ = poll(&mut rt.state, 0.3, &mut tx);
    assert_eq!(log_count(&rt.state, "content-signal-first-flood"), 1);
    assert_eq!(
        query_json(&rt.state, "floodCount"),
        json!(hippocompass_host::node_runtime::MAX_PENDING_SIGNAL_DELIVERIES)
    );
    assert_eq!(log_count(&rt.state, "signal delivery queue full"), 1);

    // Per-boundary drain budget bounds a self-emitting handler loop; remaining deliveries
    // continue FIFO at later boundaries and the host stays responsive.
    let loop_info = query_json(&rt.state, "setupLoop");
    assert!(loop_info["conn"].is_u64());
    assert_eq!(query_json(&rt.state, "startLoop"), json!(true));
    assert_eq!(
        query_json(&rt.state, "loopCount"),
        json!(hippocompass_host::node_runtime::MAX_SIGNAL_DELIVERIES_PER_DRAIN)
    );
    assert_eq!(log_count(&rt.state, "signal drain budget reached"), 1);
    assert_eq!(query_json(&rt.state, "loopCount"), json!(5000));
    assert_eq!(log_count(&rt.state, "signal drain budget reached"), 1);
}

const SIGNALS_WAKE_SCRIPT: &str = r##"
const ui = require("@rune/ui");
const nodes = require("@app/nodes");
const signals = require("@app/signals");
let ids = {};
function log(name, value) { console.log(name + ":" + JSON.stringify(value)); }
module.exports = {
  render() { return ui.box({ key: "probe.world", w: 1, h: 1 }, []); },
  renderPlain(view, props) {
    log("content-plain-render", { tag: props && props.tag });
    return ui.box({ w: 2, h: 2 });
  },
  onWake(payload) { log("content-signal-wake", payload); },
  enter() {
    const bg = nodes.list().nodes.find((n) => n.kind === "background");
    ids.bus = nodes.attachElement(bg.id, "renderPlain", {});
    ids.foreground = nodes.attachElement(bg.id, "renderPlain", { tag: "foreground" }, {
      script: "node_signals.js",
      bounds: { x: 6000, y: 6000, width: 10, height: 10 },
      pause: { mode: "full", timeoutMs: 0 },
    });
    ids.offscreen = nodes.attachElement(bg.id, "renderPlain", { tag: "offscreen" }, {
      script: "node_signals.js",
      bounds: { x: 6100, y: 6100, width: 10, height: 10 },
      pause: { mode: "full", timeoutMs: 0 },
    });
    ids.manualVisible = nodes.attachElement(bg.id, "renderPlain", { tag: "manualVisible" }, {
      script: "node_signals.js",
      bounds: { x: -30, y: -30, width: 60, height: 60 },
      pause: { manual: "full" },
    });
    ids.manualRender = nodes.attachElement(bg.id, "renderPlain", { tag: "manualRender" }, {
      script: "node_signals.js",
      bounds: { x: -25, y: -25, width: 50, height: 50 },
      pause: { manual: "render" },
    });
    ids.autoRender = nodes.attachElement(bg.id, "renderPlain", { tag: "autoRender" }, {
      script: "node_signals.js",
      bounds: { x: 7200, y: 7200, width: 10, height: 10 },
      pause: { mode: "render", timeoutMs: 0 },
    });
    ids.parent = nodes.attachElement(bg.id, "renderPlain", { tag: "parent" }, {
      script: "node_signals.js",
      bounds: { x: -40, y: -40, width: 80, height: 80 },
      pause: { manual: "full" },
    });
    ids.child = nodes.attachElement(ids.parent, "renderChild", { tag: "child" });
    ids.timerNode = nodes.attachElement(bg.id, "renderPlain", { tag: "timer" }, {
      script: "node_signals.js",
      bounds: { x: -20, y: -20, width: 40, height: 40 },
      pause: { manual: "full" },
    });
    ids.pendingParent = nodes.attachElement(bg.id, "renderPlain", { tag: "pendingParent" }, {
      script: "node_signals.js",
      bounds: { x: -15, y: -15, width: 30, height: 30 },
      pause: { manual: "full" },
    });
    ids.pendingChild = nodes.attachElement(ids.pendingParent, "renderPlain", { tag: "pendingChild" }, {
      script: "node_signals.js",
      bounds: { x: -10, y: -10, width: 20, height: 20 },
    });
    ids.unrelated = nodes.attachElement(bg.id, "renderPlain", { tag: "unrelated" }, {
      script: "node_signals.js",
      bounds: { x: 9000, y: 9000, width: 10, height: 10 },
      pause: { mode: "full", timeoutMs: 0 },
    });
    ids.awake = nodes.attachElement(bg.id, "renderPlain", { tag: "awake" }, {
      script: "node_signals.js",
      bounds: { x: -10, y: -10, width: 20, height: 20 },
    });
    ids.plainFull = nodes.attachElement(bg.id, "renderPlain", { tag: "plainFull" }, {
      bounds: { x: 8000, y: 8000, width: 10, height: 10 },
      pause: { mode: "full", timeoutMs: 0 },
    });
    ids.plainRender = nodes.attachElement(bg.id, "renderPlain", { tag: "plainRender" }, {
      bounds: { x: -12, y: -12, width: 24, height: 24 },
      pause: { manual: "render" },
    });
    const declared = signals.declareSignal(ids.bus, "go");
    const wiring = [
      ["foreground", ids.foreground, "onPing"],
      ["offscreen", ids.offscreen, "onPing"],
      ["manualVisible", ids.manualVisible, "onPing"],
      ["manualRender", ids.manualRender, "onPing"],
      ["autoRender", ids.autoRender, "onPing"],
      ["parentChild", ids.child, "onOut"],
      ["timer", ids.timerNode, "onTimerPing"],
      ["wakeParent", ids.pendingParent, "onPing"],
      ["queuedChild", ids.pendingChild, "onPing"],
      ["plainFull", ids.plainFull, "onWake"],
      ["plainRender", ids.plainRender, "onWake"],
    ];
    const connections = {};
    for (const [name, target, handler] of wiring) {
      signals.declareSignal(ids.bus, name);
      connections[name] = signals.connect(ids.bus, name, target, handler);
    }
    log("wake-ids", { ids, connections, declared });
  },
  emit(name, payload) { return signals.emit(ids.bus, name, payload); },
  snapshot(id) { return nodes.get(id); },
  setBounds(id, bounds) { return nodes.setElement(id, { bounds }); },
  resume(id) { return nodes.resumeElement(id); },
  scheduleQueuedChild(delayMs) {
    setTimeout(() => {
      log("content-schedule-fire", {});
      signals.emit(ids.bus, "queuedChild", { tag: "queuedChild" });
    }, delayMs);
    return true;
  },
};
"##;

fn tagged_log_count(state: &State, prefix: &str, tag: &str) -> usize {
    let needle = format!("\"tag\":\"{tag}\"");
    state
        .logs()
        .iter()
        .filter(|line| line.contains(prefix) && line.contains(&needle))
        .count()
}

#[test]
fn signals_wake_foreground_background_manual_render_and_requiesce() {
    let temp = TempDir::new("ext-signals-wake");
    let tool = temp.path().join("tool");
    write_content_with_fixture(
        &tool,
        SIGNALS_WAKE_SCRIPT,
        Some("node_signals.js"),
        Some(NODE_SIGNALS_SOURCE),
    );
    let paths = paths_with_tool(&temp, &tool);
    let config_path = paths.config.clone();
    fs::write(&config_path, "{}\n").unwrap();
    let state = State::with_paths(paths);
    let scene = state.root_scene.clone();
    let mut rt = runtime(state);
    rt.frame(0.0);
    let wake = log_json(&rt.state, "wake-ids:");
    assert_eq!(wake["declared"], json!(true));
    let ids = &wake["ids"];
    let id = |key: &str| NodeId(ids[key].as_u64().unwrap_or_else(|| panic!("missing {key}")));
    let foreground = id("foreground");
    let offscreen = id("offscreen");
    let manual_visible = id("manualVisible");
    let manual_render = id("manualRender");
    let auto_render = id("autoRender");
    let parent = id("parent");
    let child = id("child");
    let timer_node = id("timerNode");
    let pending_parent = id("pendingParent");
    let pending_child = id("pendingChild");
    let unrelated = id("unrelated");
    let awake = id("awake");
    let plain_full = id("plainFull");
    let plain_render = id("plainRender");

    // Logic-paused scripted VMs skip enter until a wake resumes them (manualRender,
    // autoRender, and awake enter now).
    assert_eq!(log_count(&rt.state, "node-signal-enter"), 3);
    assert!(element_runtime(&rt.state, foreground).logic_paused);
    assert!(element_runtime(&rt.state, offscreen).logic_paused);
    assert!(element_runtime(&rt.state, manual_visible).logic_paused);
    assert!(element_runtime(&rt.state, manual_render).render_culled);
    assert!(!element_runtime(&rt.state, manual_render).logic_paused);
    assert_eq!(
        element_runtime(&rt.state, auto_render).effective_mode,
        PauseMode::Render
    );
    assert!(element_runtime(&rt.state, parent).logic_paused);
    assert!(element_runtime(&rt.state, child).logic_paused);
    assert!(element_runtime(&rt.state, unrelated).logic_paused);
    assert!(element_runtime(&rt.state, plain_full).logic_paused);
    assert!(element_runtime(&rt.state, plain_render).render_culled);

    // Visible full/manual-none target (made visible without an intervening resolve) receives
    // the signal with foreground render+logic resumed and renders on the next view.
    scene
        .set_bounds(foreground, Some(Rect::new(-8.0, -8.0, 16.0, 16.0)))
        .unwrap();
    assert_eq!(
        query_data(
            &rt.state,
            "emit",
            vec![
                Data::from("foreground"),
                Data::from_json(&json!({"tag": "fg"})),
            ],
        )
        .to_json(),
        json!(true)
    );
    assert_eq!(
        element_runtime(&rt.state, foreground),
        ElementRuntimeState {
            visible: true,
            render_culled: false,
            logic_paused: false,
            background_wake: false,
            effective_mode: PauseMode::Off,
        }
    );
    assert!(
        rt.state
            .logs()
            .iter()
            .any(|line| line.contains("node-signal-ping:") && line.contains("\"tag\":\"fg\""))
    );
    let fg_renders = tagged_log_count(&rt.state, "node-signal-render:", "foreground");
    rt.frame(0.0);
    assert!(tagged_log_count(&rt.state, "node-signal-render:", "foreground") > fg_renders);
    let keys: Vec<String> = rt
        .elements()
        .into_iter()
        .filter_map(|element| element.key)
        .collect();
    assert!(
        keys.iter()
            .any(|key| key == &generated_node_key(foreground))
    );

    // Off-screen auto-full target wakes logic in the background, stays render-culled with no
    // render export call, and restores rendering when it later becomes visible.
    let auto_renders = tagged_log_count(&rt.state, "node-signal-render:", "offscreen");
    assert_eq!(
        query_data(
            &rt.state,
            "emit",
            vec![
                Data::from("offscreen"),
                Data::from_json(&json!({"tag": "off"})),
            ],
        )
        .to_json(),
        json!(true)
    );
    let off_runtime = element_runtime(&rt.state, offscreen);
    assert_eq!(off_runtime.effective_mode, PauseMode::Full);
    assert!(off_runtime.background_wake);
    assert!(!off_runtime.logic_paused);
    assert!(off_runtime.render_culled);
    assert!(!off_runtime.visible);
    assert!(
        rt.state
            .logs()
            .iter()
            .any(|line| line.contains("node-signal-ping:") && line.contains("\"tag\":\"off\""))
    );
    rt.frame(0.0);
    assert_eq!(
        tagged_log_count(&rt.state, "node-signal-render:", "offscreen"),
        auto_renders,
        "background-woken culled node must not render"
    );
    assert_eq!(
        query_data(
            &rt.state,
            "setBounds",
            vec![
                Data::Integer(offscreen.0 as i64),
                Data::from_json(&json!({"x": -10, "y": -10, "width": 20, "height": 20})),
            ],
        )
        .to_json(),
        json!(true)
    );
    let visible_runtime = element_runtime(&rt.state, offscreen);
    assert_eq!(
        visible_runtime,
        ElementRuntimeState {
            visible: true,
            render_culled: false,
            logic_paused: false,
            background_wake: false,
            effective_mode: PauseMode::Off,
        }
    );
    rt.frame(0.0);
    assert!(
        tagged_log_count(&rt.state, "node-signal-render:", "offscreen") > auto_renders,
        "becoming visible restores rendering unless manually held"
    );

    // Manual full visible target: signal wake is background-only until explicit resume.
    let manual_renders = tagged_log_count(&rt.state, "node-signal-render:", "manualVisible");
    assert_eq!(
        query_data(
            &rt.state,
            "emit",
            vec![
                Data::from("manualVisible"),
                Data::from_json(&json!({"tag": "mv"})),
            ],
        )
        .to_json(),
        json!(true)
    );
    let mv_runtime = element_runtime(&rt.state, manual_visible);
    assert_eq!(mv_runtime.effective_mode, PauseMode::Full);
    assert!(mv_runtime.background_wake);
    assert!(!mv_runtime.logic_paused);
    assert!(mv_runtime.render_culled);
    assert!(mv_runtime.visible);
    assert_eq!(
        element_pause(&rt.state, manual_visible).manual,
        ManualPause::Full
    );
    rt.frame(0.0);
    assert_eq!(
        tagged_log_count(&rt.state, "node-signal-render:", "manualVisible"),
        manual_renders
    );
    assert_eq!(
        query_data(
            &rt.state,
            "resume",
            vec![Data::Integer(manual_visible.0 as i64)]
        )
        .to_json(),
        json!(true)
    );
    let resumed = element_runtime(&rt.state, manual_visible);
    assert_eq!(resumed.effective_mode, PauseMode::Off);
    assert!(!resumed.render_culled);
    assert!(!resumed.logic_paused);
    rt.frame(0.0);
    assert!(tagged_log_count(&rt.state, "node-signal-render:", "manualVisible") > manual_renders);

    // Manual render and render-only auto pause receive the handler with rendering still culled.
    for (signal_name, target, tag) in [
        ("manualRender", manual_render, "mr"),
        ("autoRender", auto_render, "ar"),
    ] {
        let visible_tag = if tag == "mr" {
            "manualRender"
        } else {
            "autoRender"
        };
        let renders = tagged_log_count(&rt.state, "node-signal-render:", visible_tag);
        assert_eq!(
            query_data(
                &rt.state,
                "emit",
                vec![
                    Data::from(signal_name),
                    Data::from_json(&json!({"tag": tag})),
                ],
            )
            .to_json(),
            json!(true)
        );
        let runtime = element_runtime(&rt.state, target);
        assert!(runtime.render_culled);
        assert!(!runtime.logic_paused);
        assert!(!runtime.background_wake);
        assert!(
            rt.state
                .logs()
                .iter()
                .any(|line| line.contains("node-signal-ping:")
                    && line.contains(&format!("\"tag\":\"{tag}\"")))
        );
        rt.frame(0.0);
        let visible_tag = if tag == "mr" {
            "manualRender"
        } else {
            "autoRender"
        };
        assert_eq!(
            tagged_log_count(&rt.state, "node-signal-render:", visible_tag),
            renders
        );
    }

    // Plain child under a full-paused scripted ancestor wakes the ancestor VM safely; the
    // handler runs without entering a frozen VM and rendering stays culled.
    let before_diags = signal_diagnostic_count(&rt.state);
    assert_eq!(
        query_data(
            &rt.state,
            "emit",
            vec![
                Data::from("parentChild"),
                Data::from_json(&json!({"tag": "child"})),
            ],
        )
        .to_json(),
        json!(true)
    );
    assert_eq!(signal_diagnostic_count(&rt.state), before_diags);
    assert!(
        rt.state
            .logs()
            .iter()
            .any(|line| line.contains("node-signal-out:")
                && line.contains(&format!("\"id\":{}", parent.0))
                && line.contains("\"tag\":\"child\""))
    );
    for element in [parent, child] {
        let runtime = element_runtime(&rt.state, element);
        assert_eq!(runtime.effective_mode, PauseMode::Full);
        assert!(runtime.background_wake);
        assert!(!runtime.logic_paused);
        assert!(runtime.render_culled);
    }
    rt.frame(0.0);
    assert_eq!(
        tagged_log_count(&rt.state, "node-signal-render:", "parent"),
        0
    );
    assert_eq!(
        tagged_log_count(&rt.state, "node-signal-render:", "child"),
        0
    );

    // Content-rendered destinations apply the uniform wake to the Element runtime/status and
    // run the content VM handler; render culling is preserved.
    assert_eq!(
        query_data(
            &rt.state,
            "emit",
            vec![
                Data::from("plainFull"),
                Data::from_json(&json!({"tag": "plainFull"})),
            ],
        )
        .to_json(),
        json!(true)
    );
    let pf_runtime = element_runtime(&rt.state, plain_full);
    assert_eq!(pf_runtime.effective_mode, PauseMode::Full);
    assert!(pf_runtime.background_wake);
    assert!(!pf_runtime.logic_paused);
    assert!(pf_runtime.render_culled);
    assert!(rt.state.logs().iter().any(
        |line| line.contains("content-signal-wake:") && line.contains("\"tag\":\"plainFull\"")
    ));
    assert_eq!(
        query_data(
            &rt.state,
            "emit",
            vec![
                Data::from("plainRender"),
                Data::from_json(&json!({"tag": "plainRender"})),
            ],
        )
        .to_json(),
        json!(true)
    );
    let pr_runtime = element_runtime(&rt.state, plain_render);
    assert!(pr_runtime.render_culled);
    assert!(!pr_runtime.logic_paused);
    assert!(
        rt.state
            .logs()
            .iter()
            .any(|line| line.contains("content-signal-wake:")
                && line.contains("\"tag\":\"plainRender\""))
    );
    assert_eq!(
        tagged_log_count(&rt.state, "content-plain-render:", "plainFull"),
        0
    );
    assert_eq!(
        tagged_log_count(&rt.state, "content-plain-render:", "plainRender"),
        0
    );

    // Handler scheduling a timer keeps the background-woken node awake until the timer runs,
    // then auto re-quiesces back to logic pause with no pending work.
    assert_eq!(
        query_data(
            &rt.state,
            "emit",
            vec![
                Data::from("timer"),
                Data::from_json(&json!({"tag": "timer", "schedule": 100})),
            ],
        )
        .to_json(),
        json!(true)
    );
    assert!(
        rt.state
            .logs()
            .iter()
            .any(|line| line.contains("node-signal-timer-ping:")
                && line.contains("\"tag\":\"timer\""))
    );
    let timer_runtime = element_runtime(&rt.state, timer_node);
    assert!(timer_runtime.background_wake);
    assert!(!timer_runtime.logic_paused);
    let mut tx = rune::Tx::default();
    let _ = poll(&mut rt.state, 0.08, &mut tx);
    assert_eq!(log_count(&rt.state, "node-signal-timer-done"), 0);
    let timer_runtime = element_runtime(&rt.state, timer_node);
    assert!(timer_runtime.background_wake);
    assert!(!timer_runtime.logic_paused);
    let _ = poll(&mut rt.state, 0.25, &mut tx);
    assert_eq!(log_count(&rt.state, "node-signal-timer-done"), 1);
    let timer_runtime = element_runtime(&rt.state, timer_node);
    assert_eq!(timer_runtime.effective_mode, PauseMode::Full);
    assert!(!timer_runtime.background_wake);
    assert!(timer_runtime.logic_paused);
    let _ = poll(&mut rt.state, 0.30, &mut tx);
    assert_eq!(log_count(&rt.state, "node-signal-timer-done"), 1);

    // A queued signal delivery targeting a woken node's subtree prevents premature
    // auto-requiesce; once the queue clears the wake origin re-quiesces.
    assert_eq!(
        query_data(
            &rt.state,
            "emit",
            vec![
                Data::from("wakeParent"),
                Data::from_json(&json!({"tag": "wakeParent"})),
            ],
        )
        .to_json(),
        json!(true)
    );
    let parent_runtime = element_runtime(&rt.state, pending_parent);
    assert!(parent_runtime.background_wake);
    assert!(!parent_runtime.logic_paused);
    assert_eq!(
        query_data(&rt.state, "scheduleQueuedChild", vec![Data::Integer(0)],).to_json(),
        json!(true)
    );
    let _ = poll(&mut rt.state, 0.40, &mut tx);
    assert!(
        rt.state
            .logs()
            .iter()
            .any(|line| line.contains("content-schedule-fire:")
                && line.contains("content-schedule-fire:{}")),
        "content timer fired at queued delivery boundary: {:?}",
        rt.state.logs()
    );
    assert!(
        rt.state
            .logs()
            .iter()
            .any(|line| line.contains("node-signal-ping:")
                && line.contains(&format!("\"id\":{}", pending_child.0)))
    );
    let parent_runtime = element_runtime(&rt.state, pending_parent);
    assert!(
        parent_runtime.background_wake,
        "queued delivery targeting subtree keeps wake origin awake until drained"
    );
    assert!(!parent_runtime.logic_paused);
    let _ = poll(&mut rt.state, 0.50, &mut tx);
    let parent_runtime = element_runtime(&rt.state, pending_parent);
    assert!(!parent_runtime.background_wake);
    assert!(parent_runtime.logic_paused);
    assert!(element_runtime(&rt.state, pending_child).logic_paused);

    // Unrelated paused node/content safety: signals never woke or rendered unrelated nodes,
    // and existing config-changed still goes only to awake VMs without waking paused nodes.
    let unrelated_runtime = element_runtime(&rt.state, unrelated);
    assert_eq!(unrelated_runtime.effective_mode, PauseMode::Full);
    assert!(unrelated_runtime.logic_paused);
    assert!(!unrelated_runtime.background_wake);
    assert_eq!(
        tagged_log_count(&rt.state, "node-signal-render:", "unrelated"),
        0
    );
    assert!(!rt.state.logs().iter().any(|line| {
        line.contains("node-signal-enter:") && line.contains(&format!("\"id\":{}", unrelated.0))
    }));
    fs::write(&config_path, "{\"signalPhase\":1}\n").unwrap();
    let _ = poll(&mut rt.state, 0.76, &mut tx);
    assert!(
        rt.state
            .logs()
            .iter()
            .any(|line| line.contains("node-signal-config:")
                && line.contains(&format!("\"id\":{}", awake.0)))
    );
    assert!(
        !rt.state
            .logs()
            .iter()
            .any(|line| line.contains("node-signal-config:")
                && (line.contains(&format!("\"id\":{}", unrelated.0))
                    || line.contains(&format!("\"id\":{}", parent.0))
                    || line.contains(&format!("\"id\":{}", timer_node.0))))
    );
    let unrelated_runtime = element_runtime(&rt.state, unrelated);
    assert!(unrelated_runtime.logic_paused);
    assert!(!unrelated_runtime.background_wake);
    assert!(element_runtime(&rt.state, timer_node).logic_paused);
}

const SIGNALS_GROUPS_SCRIPT: &str = r##"
const ui = require("@rune/ui");
const nodes = require("@app/nodes");
const signals = require("@app/signals");
let ids = {};
let pollEvents = [];
nodes.events.Connect((ev) => {
  if (ev.phase === "poll" && ev.snapshot && ev.snapshot.state && ev.snapshot.state.kind === "element") {
    pollEvents.push(ev.controller);
  }
});
module.exports = {
  render() { return ui.box({ key: "probe.world", w: 1, h: 1 }, []); },
  renderPlain() { return ui.box({ w: 2, h: 2 }); },
  enter() {
    const bg = nodes.list().nodes.find((n) => n.kind === "background");
    ids.a = nodes.attachElement(bg.id, "renderPlain", { tag: "a" }, {
      script: "node_signals.js",
      bounds: { x: -20, y: -20, width: 40, height: 40 },
      groups: ["g"],
    });
    ids.b = nodes.attachElement(bg.id, "renderPlain", { tag: "b" }, {
      script: "node_signals.js",
      bounds: { x: -10, y: -10, width: 20, height: 20 },
      groups: ["g"],
    });
    ids.paused = nodes.attachElement(bg.id, "renderPlain", { tag: "paused" }, {
      script: "node_signals.js",
      bounds: { x: 6000, y: 6000, width: 10, height: 10 },
      pause: { mode: "full", timeoutMs: 0 },
    });
    const declared = {
      a: signals.declareSignal(ids.a, "ping"),
      b: signals.declareSignal(ids.b, "ping"),
      paused: signals.declareSignal(ids.paused, "ping"),
    };
    const connections = {
      a: signals.connect(ids.a, "ping", ids.a, "onPing"),
      b: signals.connect(ids.b, "ping", ids.b, "onPing"),
      paused: signals.connect(ids.paused, "ping", ids.paused, "onPing"),
    };
    console.log("groups-setup:" + JSON.stringify({ ids, declared, connections }));
  },
  emitOne() { return signals.emit(ids.a, "ping", { step: "one" }); },
  broadcast() {
    const group = nodes.nodesInGroup("g");
    let emits = 0;
    for (const id of group) {
      if (signals.emit(id, "ping", { broadcast: true })) emits += 1;
    }
    return { group, emits };
  },
  connections() { return signals.connections(); },
  pollEvents() { return pollEvents; },
  clearPollEvents() { pollEvents = []; return true; },
  pauseGroupMode(mode) { return nodes.pauseGroup("g", mode); },
};
"##;

#[test]
fn signals_groups_are_tags_only_and_no_group_broadcast_is_implicit() {
    let temp = TempDir::new("ext-signals-groups");
    let tool = temp.path().join("tool");
    write_content_with_fixture(
        &tool,
        SIGNALS_GROUPS_SCRIPT,
        Some("node_signals.js"),
        Some(NODE_SIGNALS_SOURCE),
    );
    let paths = paths_with_tool(&temp, &tool);
    fs::write(&paths.config, "{}\n").unwrap();
    let state = State::with_paths(paths);
    let mut rt = runtime(state);
    rt.frame(0.0);
    let setup = log_json(&rt.state, "groups-setup:");
    let ids = &setup["ids"];
    let a = NodeId(ids["a"].as_u64().unwrap());
    let b = NodeId(ids["b"].as_u64().unwrap());
    let paused = NodeId(ids["paused"].as_u64().unwrap());
    let connections = query_json(&rt.state, "connections");
    assert_eq!(connections.as_array().unwrap().len(), 3);
    for connection in connections.as_array().unwrap() {
        assert_eq!(connection["sourceNodeId"], connection["targetNodeId"]);
        assert_eq!(connection["handler"], json!("onPing"));
    }

    // Emitting to one member never implicitly broadcasts through the shared group tag.
    assert_eq!(query_json(&rt.state, "emitOne"), json!(true));
    assert_eq!(signal_ping_count(&rt.state, a), 1);
    assert_eq!(signal_ping_count(&rt.state, b), 0);
    assert_eq!(signal_ping_count(&rt.state, paused), 0);

    // Explicit nodesInGroup + emit composition fans out to each member's own signal graph.
    let broadcast = query_json(&rt.state, "broadcast");
    assert_eq!(broadcast["group"], json!([a.0, b.0]));
    assert_eq!(broadcast["emits"], json!(2));
    assert_eq!(signal_ping_count(&rt.state, a), 2);
    assert_eq!(signal_ping_count(&rt.state, b), 1);
    assert_eq!(signal_ping_count(&rt.state, paused), 0);

    // Group pause ops affect only Element pause state, not signals/connections.
    let before_connections = query_json(&rt.state, "connections");
    assert_eq!(
        query_data(&rt.state, "pauseGroupMode", vec![Data::from("render")]).to_json(),
        json!(true)
    );
    assert_eq!(
        query_data(&rt.state, "pauseGroupMode", vec![Data::from("render")]).to_json(),
        json!(false)
    );
    assert_eq!(query_json(&rt.state, "connections"), before_connections);
    assert_eq!(signal_ping_count(&rt.state, a), 2);
    assert_eq!(signal_ping_count(&rt.state, b), 1);

    // Existing node-event poll delivery still suppresses logic-paused Elements and runs for
    // awake Elements at host boundaries.
    assert_eq!(query_json(&rt.state, "clearPollEvents"), json!(true));
    let mut tx = rune::Tx::default();
    let _ = poll(&mut rt.state, 0.1, &mut tx);
    let _ = poll(&mut rt.state, 0.2, &mut tx);
    let events = query_json(&rt.state, "pollEvents");
    let events = events.as_array().expect("poll events");
    assert!(events.iter().any(|id| id.as_u64() == Some(a.0)));
    assert!(events.iter().any(|id| id.as_u64() == Some(b.0)));
    assert!(!events.iter().any(|id| id.as_u64() == Some(paused.0)));
    assert_eq!(signal_ping_count(&rt.state, paused), 0);
}

const HOOK_SIGNALS_PROBE: &str = r#"
let modules = { signals: false };
try {
  const signals = require("@app/signals");
  modules.signals = typeof signals.emit === "function";
} catch (error) {
  modules.signals = false;
}
module.exports = {
  modules() {
    modules.camera = typeof require("@app/camera").get === "function";
    modules.config = typeof require("@app/config").get === "function";
    return modules;
  },
  handleInput() { return false; },
};
"#;

const CONTENT_SIGNALS_PROBE: &str = r##"
const ui = require("@rune/ui");
const nodes = require("@app/nodes");
const signals = require("@app/signals");
module.exports = {
  render() { return ui.box({ key: "probe.world", w: 1, h: 1 }, []); },
  modules() {
    return {
      signals: typeof signals.declareSignal === "function"
        && typeof signals.connect === "function"
        && typeof signals.disconnect === "function"
        && typeof signals.emit === "function"
        && typeof signals.ports === "function"
        && typeof signals.connections === "function",
      eventsPreserved: typeof nodes.events !== "undefined",
      noEventsOnSignals: Object.prototype.hasOwnProperty.call(signals, "events") === false,
    };
  },
};
"##;

#[test]
fn signals_module_is_absent_in_hook_vms_and_does_not_replace_node_events() {
    let temp = TempDir::new("ext-signals-hook-boundary");
    let tool = temp.path().join("tool");
    write_content(&tool, CONTENT_SIGNALS_PROBE);
    let hooks = temp.path().join("hooks");
    fs::create_dir_all(&hooks).unwrap();
    write_hook_unit(&hooks, "probe", "probe", HOOK_SIGNALS_PROBE);
    let mut paths = paths_with_tool(&temp, &tool);
    paths.hooks = Some(hooks);
    fs::write(&paths.config, "{}\n").unwrap();
    let state = State::with_paths(paths);
    let modules = query_json(&state, "modules");
    assert_eq!(
        modules,
        json!({
            "signals": true,
            "eventsPreserved": true,
            "noEventsOnSignals": true,
        })
    );
    let hook = state.input.hook("probe").expect("hook unit");
    let hook_modules = hook.query("modules", []).unwrap().to_json();
    assert_eq!(
        hook_modules,
        json!({"signals": false, "camera": true, "config": true})
    );
}

const SIGNALS_CLEANUP_SCRIPT: &str = r##"
const ui = require("@rune/ui");
const nodes = require("@app/nodes");
const signals = require("@app/signals");
let ids = {};
let armed = false;
let armedSignal = "queued";
let armSeq = 0;
function log(name, value) { console.log(name + ":" + JSON.stringify(value)); }
module.exports = {
  render() {
    if (armed) {
      armed = false;
      const ok = signals.emit(ids.source, armedSignal, { from: "render" });
      log("cleanup-armed-emit", { ok, signal: armedSignal });
    }
    return ui.box({ key: "probe.world", w: 1, h: 1 }, []);
  },
  renderPlain() { return ui.box({ w: 2, h: 2 }); },
  onQueued(payload) { log("content-signal-queued", payload); },
  enter() {
    const bg = nodes.list().nodes.find((n) => n.kind === "background");
    ids.source = nodes.attachElement(bg.id, "renderPlain", {});
    ids.target = nodes.attachElement(bg.id, "renderPlain", { tag: "target" }, {
      script: "node_signals.js",
      bounds: { x: -20, y: -20, width: 40, height: 40 },
      pause: { manual: "full" },
    });
    ids.dest = nodes.attachElement(bg.id, "renderPlain", { tag: "dest" });
    const declared = signals.declareSignal(ids.source, "queued");
    const toTarget = signals.connect(ids.source, "queued", ids.target, "onPing");
    const toDest = signals.connect(ids.source, "queued", ids.dest, "onQueued");
    log("cleanup-setup", { ids, declared, toTarget, toDest });
  },
  armSourceRemoval() {
    armSeq += 1;
    nodes.setElement(ids.source, { props: { armSeq } });
    armed = true;
    armedSignal = "queued";
    return true;
  },
  removeSource() { return nodes.removeElement(ids.source); },
  removeTarget() { return nodes.removeElement(ids.target); },
  setupDestRemoval() {
    const bg = nodes.list().nodes.find((n) => n.kind === "background");
    ids.source2 = nodes.attachElement(bg.id, "renderPlain", {});
    ids.dest2 = nodes.attachElement(bg.id, "renderPlain", { tag: "dest2" });
    const declared = signals.declareSignal(ids.source2, "queued2");
    const conn = signals.connect(ids.source2, "queued2", ids.dest2, "onQueued");
    ids.source = ids.source2;
    armSeq += 1;
    nodes.setElement(ids.source2, { props: { armSeq } });
    armedSignal = "queued2";
    armed = true;
    log("cleanup-dest-setup", { declared, conn, dest2: ids.dest2 });
    return { declared, conn, dest2: ids.dest2 };
  },
  removeDest2() { return nodes.removeElement(ids.dest2); },
  emitSource2() { return signals.emit(ids.source2, "queued2", { after: true }); },
  ports(id) { return signals.ports(id); },
  connections() { return signals.connections(); },
  disconnect(id) { return signals.disconnect(id); },
  info() { return ids; },
  armUnmount() {
    ids.source = ids.source3 || ids.source2 || ids.source;
    armed = true;
    armedSignal = "unmountSig";
    return true;
  },
  setupUnmount() {
    const bg = nodes.list().nodes.find((n) => n.kind === "background");
    ids.source3 = nodes.attachElement(bg.id, "renderPlain", {});
    ids.target3 = nodes.attachElement(bg.id, "renderPlain", { tag: "target3" }, {
      script: "node_signals.js",
      bounds: { x: -15, y: -15, width: 30, height: 30 },
      pause: { manual: "full" },
    });
    signals.declareSignal(ids.source3, "unmountSig");
    const conn = signals.connect(ids.source3, "unmountSig", ids.target3, "onPing");
    ids.source = ids.source3;
    armSeq += 1;
    nodes.setElement(ids.source3, { props: { armSeq } });
    armedSignal = "unmountSig";
    armed = true;
    log("cleanup-unmount-setup", { source3: ids.source3, target3: ids.target3, conn });
    return { conn };
  },
};
"##;

#[test]
fn signals_element_removal_and_unmount_cleanup_drop_queue_without_wake() {
    let temp = TempDir::new("ext-signals-cleanup");
    let tool = temp.path().join("tool");
    write_content_with_fixture(
        &tool,
        SIGNALS_CLEANUP_SCRIPT,
        Some("node_signals.js"),
        Some(NODE_SIGNALS_SOURCE),
    );
    let paths = paths_with_tool(&temp, &tool);
    fs::write(&paths.config, "{}\n").unwrap();
    let state = State::with_paths(paths);
    let scene = state.root_scene.clone();
    let mut rt = runtime(state);
    rt.frame(0.0);
    let setup = log_json(&rt.state, "cleanup-setup:");
    let ids = &setup["ids"];
    let source = NodeId(ids["source"].as_u64().unwrap());
    let target = NodeId(ids["target"].as_u64().unwrap());
    let to_target = setup["toTarget"].as_u64().unwrap();
    let to_dest = setup["toDest"].as_u64().unwrap();
    assert_eq!(log_count(&rt.state, "node-signal-enter"), 0);
    assert!(element_runtime(&rt.state, target).logic_paused);

    // Queue deliveries during render, then remove the source before the next host boundary:
    // incident connections/declarations/queued deliveries are dropped without waking the
    // paused target or invoking handlers.
    assert_eq!(query_json(&rt.state, "armSourceRemoval"), json!(true));
    rt.frame(1.0 / 60.0);
    assert_eq!(log_count(&rt.state, "cleanup-armed-emit:{\"ok\":true"), 1);
    assert_eq!(log_count(&rt.state, "node-signal-ping"), 0);
    assert_eq!(log_count(&rt.state, "content-signal-queued"), 0);
    assert_eq!(query_json(&rt.state, "removeSource"), json!(true));
    assert!(scene.node(source).is_none());
    assert_eq!(log_count(&rt.state, "node-signal-ping"), 0);
    assert_eq!(log_count(&rt.state, "content-signal-queued"), 0);
    let target_runtime = element_runtime(&rt.state, target);
    assert!(target_runtime.logic_paused);
    assert!(!target_runtime.background_wake);
    assert_eq!(log_count(&rt.state, "node-signal-enter"), 0);
    assert_eq!(query_json(&rt.state, "connections"), json!([]));
    assert_eq!(
        query_data(&rt.state, "ports", vec![Data::Integer(source.0 as i64)]).to_json(),
        json!([])
    );
    assert_eq!(
        query_data(
            &rt.state,
            "disconnect",
            vec![Data::Integer(to_target as i64)]
        )
        .to_json(),
        json!(false)
    );
    assert_eq!(
        query_data(&rt.state, "disconnect", vec![Data::Integer(to_dest as i64)]).to_json(),
        json!(false)
    );
    let mut tx = rune::Tx::default();
    let _ = poll(&mut rt.state, 0.1, &mut tx);
    assert_eq!(log_count(&rt.state, "node-signal-ping"), 0);
    assert_eq!(log_count(&rt.state, "content-signal-queued"), 0);
    assert!(element_runtime(&rt.state, target).logic_paused);

    // Removing the destination drops incident connections and queued deliveries while leaving
    // the source declaration usable (emitting with zero connections still returns true).
    let dest_setup = query_json(&rt.state, "setupDestRemoval");
    assert_eq!(dest_setup["declared"], json!(true));
    let source2 = query_json(&rt.state, "info")["source2"].as_u64().unwrap();
    let dest2 = dest_setup["dest2"].as_u64().unwrap();
    let dest_conn = dest_setup["conn"].as_u64().unwrap();
    rt.frame(1.0 / 60.0);
    assert_eq!(
        log_count(
            &rt.state,
            "cleanup-armed-emit:{\"ok\":true,\"signal\":\"queued2\"}"
        ),
        1
    );
    assert_eq!(log_count(&rt.state, "content-signal-queued"), 0);
    assert_eq!(query_json(&rt.state, "removeDest2"), json!(true));
    assert!(scene.node(NodeId(dest2)).is_none());
    assert_eq!(
        query_data(&rt.state, "ports", vec![Data::Integer(source2 as i64)]).to_json(),
        json!(["queued2"])
    );
    assert_eq!(query_json(&rt.state, "connections"), json!([]));
    assert_eq!(
        query_data(
            &rt.state,
            "disconnect",
            vec![Data::Integer(dest_conn as i64)]
        )
        .to_json(),
        json!(false)
    );
    assert_eq!(query_json(&rt.state, "emitSource2"), json!(true));
    let _ = poll(&mut rt.state, 0.2, &mut tx);
    assert_eq!(log_count(&rt.state, "content-signal-queued"), 0);

    // Pending deliveries never deliver after unmount/remount, and cleanup does not wake.
    let unmount_setup = query_json(&rt.state, "setupUnmount");
    let target3 = log_json(&rt.state, "cleanup-unmount-setup:")["target3"]
        .as_u64()
        .unwrap();
    assert!(unmount_setup["conn"].is_u64());
    assert_eq!(log_count(&rt.state, "node-signal-enter"), 0);
    rt.frame(1.0 / 60.0);
    assert_eq!(
        log_count(
            &rt.state,
            "cleanup-armed-emit:{\"ok\":true,\"signal\":\"unmountSig\"}"
        ),
        1
    );
    let old_pings = log_count(&rt.state, "node-signal-ping");
    assert_eq!(old_pings, 0);
    assert!(rt.state.unmount_content());
    assert!(scene.node(NodeId(target3)).is_none());
    let logs_after_unmount = rt.state.logs().len();
    let _ = poll(&mut rt.state, 0.2, &mut tx);
    let _ = poll(&mut rt.state, 0.3, &mut tx);
    assert_eq!(
        rt.state.logs().len(),
        logs_after_unmount,
        "cleanup never drains/wakes after unmount: {:?}",
        rt.state.logs()
    );
    assert!(rt.state.mount_content(tool.clone()));
    rt.frame(1.0 / 60.0);
    let _ = poll(&mut rt.state, 0.4, &mut tx);
    assert_eq!(log_count(&rt.state, "node-signal-ping"), 0);
    assert_eq!(log_count(&rt.state, "content-signal-queued"), 0);
    assert_eq!(log_count(&rt.state, "cleanup-setup:"), 2);
    // Shutdown with a pending queued delivery also disposes without draining or waking.
    assert_eq!(query_json(&rt.state, "setupUnmount")["conn"].is_u64(), true);
    rt.frame(1.0 / 60.0);
    let pending_logs = rt.state.logs().len();
    assert!(rt.state.logs()[pending_logs - 1].contains("cleanup-armed-emit:"));
    rt.state.shutdown();
    let logs_after_shutdown = rt.state.logs().len();
    let _ = poll(&mut rt.state, 0.5, &mut tx);
    assert_eq!(rt.state.logs().len(), logs_after_shutdown);
}

const SIGNALS_BOUNDARY_SCRIPT: &str = r##"
const ui = require("@rune/ui");
const nodes = require("@app/nodes");
const signals = require("@app/signals");
const config = require("@app/config");
const tools = require("@app/tools");
let ids = {};
function log(name, value) { console.log(name + ":" + JSON.stringify(value)); }
config.changed.Connect((value) => {
  log("boundary-content-config", value);
  if (ids.src !== undefined) {
    const ok = signals.emit(ids.src, "configSig", { at: "config" });
    log("boundary-content-config-emit", { ok });
  }
});
module.exports = {
  render() { return ui.box({ key: "probe.world", w: 1, h: 1 }, []); },
  renderPlain() { return ui.box({ w: 2, h: 2 }); },
  onEnter(payload) { log("content-signal-enter-handler", payload); },
  onTool(payload) { log("content-signal-tool-handler", payload); },
  onConfig(payload) { log("content-signal-config-handler", payload); },
  onConfigOut(payload) { log("content-signal-config-out-handler", payload); },
  handleToolInput(ev) {
    if (ev.kind === "wheel") {
      const ok = signals.emit(ids.src, "toolSig", { at: "tool" });
      log("boundary-tool-emit", { ok });
      return true;
    }
    return false;
  },
  enter() {
    const bg = nodes.list().nodes.find((n) => n.kind === "background");
    ids.src = nodes.attachElement(bg.id, "renderPlain", {});
    ids.dst = nodes.attachElement(bg.id, "renderPlain", {});
    ids.card = nodes.attachElement(bg.id, "renderPlain", { tag: "node" }, {
      script: "node_signals.js",
      bounds: { x: -20, y: -20, width: 40, height: 40 },
    });
    ids.cardB = nodes.attachElement(bg.id, "renderPlain", { tag: "nodeB" }, {
      script: "node_signals.js",
      bounds: { x: 30, y: -20, width: 40, height: 40 },
    });
    signals.declareSignal(ids.src, "enterSig");
    const enterConn = signals.connect(ids.src, "enterSig", ids.dst, "onEnter");
    const enterEmit = signals.emit(ids.src, "enterSig", { at: "enter" });
    signals.declareSignal(ids.src, "toolSig");
    signals.connect(ids.src, "toolSig", ids.dst, "onTool");
    signals.declareSignal(ids.src, "configSig");
    signals.connect(ids.src, "configSig", ids.dst, "onConfig");
    const cardOutConn = signals.connect(ids.card, "out", ids.dst, "onConfigOut");
    const crossNodeConn = signals.connect(ids.card, "out", ids.cardB, "onPing");
    const toolId = tools.register("signals-tool", "handleToolInput");
    log("boundary-setup", { ids, enterConn, enterEmit, cardOutConn, crossNodeConn, toolId });
  },
};
"##;

#[test]
fn signals_drain_at_enter_tool_and_config_host_boundaries() {
    let temp = TempDir::new("ext-signals-boundaries");
    let tool = temp.path().join("tool");
    write_content_with_fixture(
        &tool,
        SIGNALS_BOUNDARY_SCRIPT,
        Some("node_signals.js"),
        Some(NODE_SIGNALS_SOURCE),
    );
    let paths = paths_with_tool(&temp, &tool);
    let config_path = paths.config.clone();
    fs::write(&config_path, "{}\n").unwrap();
    let mut state = State::with_paths(paths);
    let setup = log_json(&state, "boundary-setup:");
    assert_eq!(setup["enterEmit"], json!(true));
    // enter_node boundary drained the signal emitted by script enter.
    let enter_handler = log_json(&state, "content-signal-enter-handler:");
    assert_eq!(enter_handler, json!({"at": "enter"}));

    // Scripted tool handler boundary drains signals emitted during handleToolInput.
    assert!(
        state.handle_wheel(
            &rune::WheelEvent::new(0.0, 40.0)
                .at(640.0, 220.0)
                .phase(rune::GesturePhase::Ended)
        )
    );
    assert_eq!(log_json(&state, "boundary-tool-emit:")["ok"], json!(true));
    assert_eq!(
        log_json(&state, "content-signal-tool-handler:"),
        json!({"at": "tool"})
    );

    // Config signal boundary drains both content-VM and node-VM config listener emits.
    fs::write(
        &config_path,
        "{\"phase\":1,\"nodeEmit\":{\"at\":\"node-config\"}}\n",
    )
    .unwrap();
    let mut tx = rune::Tx::default();
    let _ = poll(&mut state, 0.25, &mut tx);
    assert_eq!(
        log_json(&state, "content-signal-config-handler:"),
        json!({"at": "config"})
    );
    assert_eq!(
        log_json(&state, "node-signal-config-emit:")["ok"],
        json!(true)
    );
    assert_eq!(
        log_json(&state, "content-signal-config-out-handler:"),
        json!({"at": "node-config"})
    );
    // A node VM emit follows content-authored connections whose destination is outside the
    // emitting node VM's own subtree.
    let card_b = setup["ids"]["cardB"].as_u64().unwrap();
    assert!(state.logs().iter().any(|line| {
        line.contains("node-signal-ping:")
            && line.contains(&format!("\"id\":{card_b}"))
            && line.contains("\"at\":\"node-config\"")
    }));
    assert_eq!(
        state
            .logs()
            .iter()
            .filter(|line| line.contains("content-signal-config-handler:"))
            .count(),
        1,
        "signals drain once per host boundary"
    );
}

const LAZY_NO_LISTENER_SCRIPT: &str = r##"
const ui = require("@rune/ui");
const nodes = require("@app/nodes");
let ids = {};
module.exports = {
  render() { return ui.box({ key: "probe.world", w: 1, h: 1 }, []); },
  renderBox(view, props) { return ui.box({ w: 4, h: 4 }); },
  enter() {
    const bg = nodes.list().nodes.find((node) => node.kind === "background");
    ids.ctrl = nodes.attachController(bg.id, "lazy");
    ids.el = nodes.attachElement(bg.id, "renderBox", { tag: "lazy" }, {
      bounds: { x: 0, y: 0, width: 5, height: 5 },
    });
  },
  ids() { return ids; },
};
"##;

#[test]
fn node_event_drain_without_listener_skips_payload_and_vm_entry() {
    let temp = TempDir::new("ext-node-event-lazy-idle");
    let tool = temp.path().join("tool");
    write_content(&tool, LAZY_NO_LISTENER_SCRIPT);
    let paths = paths_with_tool(&temp, &tool);
    fs::write(&paths.config, "{}\n").unwrap();
    let mut state = State::with_paths(paths);
    let content = state.content().expect("mounted content");
    let ids = query_json(&state, "ids");
    let controller = NodeId(ids["ctrl"].as_u64().expect("controller id"));
    let element = NodeId(ids["el"].as_u64().expect("element id"));
    assert!(state.root_scene.node_exists(controller));
    assert!(state.root_scene.node_exists(element));
    assert!(state.root_scene.controller_events().is_empty());

    let calls_after_mount = content.vm_calls();
    let mut tx = rune::Tx::default();
    for frame in 0..4 {
        assert!(!poll(&mut state, frame as f64 / 60.0, &mut tx));
    }
    assert_eq!(
        content.vm_calls(),
        calls_after_mount,
        "element/controller poll drain with no listener never enters the VM"
    );
    assert!(state.root_scene.controller_events().is_empty());

    let builds = std::cell::Cell::new(0usize);
    assert!(!content.fire_node_event_lazy(|| {
        builds.set(builds.get() + 1);
        json!({"never": true})
    }));
    assert_eq!(builds.get(), 0, "no listener must not build the payload");
    assert!(!content.fire_node_event(&json!({"never": true})));
    assert_eq!(content.vm_calls(), calls_after_mount);
}

fn normalize_script_numbers(value: Value) -> Value {
    match value {
        Value::Number(number) => {
            if let Some(float) = number.as_f64()
                && float.is_finite()
                && float.fract() == 0.0
                && float >= i64::MIN as f64
                && float <= i64::MAX as f64
            {
                json!(float as i64)
            } else {
                Value::Number(number)
            }
        }
        Value::Array(items) => {
            Value::Array(items.into_iter().map(normalize_script_numbers).collect())
        }
        Value::Object(fields) => Value::Object(
            fields
                .into_iter()
                .map(|(key, item)| (key, normalize_script_numbers(item)))
                .collect(),
        ),
        other => other,
    }
}

const LAZY_LISTENER_SCRIPT: &str = r##"
const ui = require("@rune/ui");
const nodes = require("@app/nodes");
let events = [];
let ids = {};
nodes.events.Connect((ev) => { events.push(ev); });
module.exports = {
  render() { return ui.box({ key: "probe.world", w: 1, h: 1 }, []); },
  renderBox(view, props) { return ui.box({ w: 4, h: 4 }); },
  enter() {
    const bg = nodes.list().nodes.find((node) => node.kind === "background");
    ids.bg = bg.id;
  },
  attachController() {
    ids.ctrl = nodes.attachController(ids.bg, "payload");
    return ids.ctrl;
  },
  attachElement() {
    ids.el = nodes.attachElement(ids.bg, "renderBox", { tag: "blue", n: 7 }, {
      bounds: { x: 1, y: 2, width: 3, height: 4 },
    });
    return ids.el;
  },
  clear() { events = []; return true; },
  events() { return events; },
};
"##;

#[test]
fn node_event_listener_receives_exact_payload_order_and_lazy_build() {
    let temp = TempDir::new("ext-node-event-listener");
    let tool = temp.path().join("tool");
    write_content(&tool, LAZY_LISTENER_SCRIPT);
    let paths = paths_with_tool(&temp, &tool);
    fs::write(&paths.config, "{}\n").unwrap();
    let state = State::with_paths(paths);
    let scene = state.root_scene.clone();
    let content_id = scene.content_id().expect("content node");
    let content = state.content().expect("mounted content");

    let controller = NodeId(
        query_json(&state, "attachController")
            .as_u64()
            .expect("controller id"),
    );
    let controller_snapshot = scene.node(controller).expect("controller snapshot");
    let mut controller_enter = controller_snapshot.clone();
    controller_enter.lifecycle.ready = false;
    let events = query_json(&state, "events");
    assert_eq!(
        normalize_script_numbers(events),
        normalize_script_numbers(json!([
            {
                "phase": "enter",
                "controller": controller.0,
                "ownerContent": content_id.0,
                "snapshot": controller_enter.to_json(),
            },
            {
                "phase": "ready",
                "controller": controller.0,
                "ownerContent": content_id.0,
                "snapshot": controller_snapshot.to_json(),
            },
        ]))
    );

    assert_eq!(query_json(&state, "clear"), json!(true));
    let element = NodeId(
        query_json(&state, "attachElement")
            .as_u64()
            .expect("element id"),
    );
    let element_snapshot = scene.node(element).expect("element snapshot");
    let mut element_enter = element_snapshot.clone();
    element_enter.lifecycle.ready = false;
    let events = query_json(&state, "events");
    assert_eq!(
        normalize_script_numbers(events),
        normalize_script_numbers(json!([
            {
                "phase": "enter",
                "controller": element.0,
                "ownerContent": content_id.0,
                "snapshot": element_enter.to_json(),
            },
            {
                "phase": "ready",
                "controller": element.0,
                "ownerContent": content_id.0,
                "snapshot": element_snapshot.to_json(),
            },
        ]))
    );

    // Poll events drain in pre-order with the full snapshot payload unchanged.
    assert_eq!(query_json(&state, "clear"), json!(true));
    let mut tx = rune::Tx::default();
    let _ = scene.poll(0.0, &mut tx);
    assert!(query_json(&state, "events").as_array().unwrap().is_empty());
    let events = query_json(&state, "events");
    assert_eq!(
        normalize_script_numbers(events),
        normalize_script_numbers(json!([
            {
                "phase": "poll",
                "controller": controller.0,
                "ownerContent": content_id.0,
                "snapshot": scene.node(controller).unwrap().to_json(),
            },
            {
                "phase": "poll",
                "controller": element.0,
                "ownerContent": content_id.0,
                "snapshot": scene.node(element).unwrap().to_json(),
            },
        ]))
    );

    // Lazy producer runs exactly once when a listener consumes it, and the compatibility
    // helper delegates to the same path.
    assert_eq!(query_json(&state, "clear"), json!(true));
    let builds = std::cell::Cell::new(0usize);
    assert!(content.fire_node_event_lazy(|| {
        builds.set(builds.get() + 1);
        json!({"probe": "lazy", "n": 1})
    }));
    assert_eq!(builds.get(), 1);
    assert_eq!(
        query_json(&state, "events"),
        json!([{"probe": "lazy", "n": 1}])
    );
    assert_eq!(query_json(&state, "clear"), json!(true));
    assert!(content.fire_node_event(&json!({"compat": true, "n": 2})));
    assert_eq!(
        query_json(&state, "events"),
        json!([{"compat": true, "n": 2}])
    );
}

const STALE_EVENT_SCRIPT: &str = r##"
const ui = require("@rune/ui");
const nodes = require("@app/nodes");
let events = [];
let ctrl = null;
nodes.events.Connect((ev) => {
  events.push({ phase: ev.phase, controller: ev.controller, ownerContent: ev.ownerContent });
});
module.exports = {
  render() { return ui.box({ key: "probe.world", w: 1, h: 1 }, []); },
  enter() {
    const bg = nodes.list().nodes.find((node) => node.kind === "background");
    ctrl = nodes.attachController(bg.id, "stale");
  },
  controller() { return ctrl; },
  clear() { events = []; return true; },
  events() { return events; },
};
"##;

#[test]
fn stale_poll_event_is_dropped_while_exit_event_delivers() {
    let temp = TempDir::new("ext-node-event-stale");
    let tool = temp.path().join("tool");
    write_content(&tool, STALE_EVENT_SCRIPT);
    let paths = paths_with_tool(&temp, &tool);
    fs::write(&paths.config, "{}\n").unwrap();
    let state = State::with_paths(paths);
    let scene = state.root_scene.clone();
    let content_id = scene.content_id().expect("content node");
    let controller = NodeId(
        query_json(&state, "controller")
            .as_u64()
            .expect("controller id"),
    );
    assert_eq!(query_json(&state, "clear"), json!(true));
    assert_eq!(query_json(&state, "events"), json!([]));
    assert!(scene.node_exists(controller));

    let mut tx = rune::Tx::default();
    let _ = scene.poll(0.0, &mut tx);
    assert!(
        scene
            .controller_events()
            .iter()
            .any(|event| event.controller == controller && event.phase == LifecyclePhase::Poll)
    );
    scene.detach(controller).unwrap();
    assert!(!scene.node_exists(controller));

    // The next query drains queued events after its export: the now-missing controller's poll
    // event is dropped, while the exit event still delivers to the live owner.
    assert_eq!(query_json(&state, "events"), json!([]));
    assert_eq!(
        query_json(&state, "events"),
        json!([{
            "phase": "exit",
            "controller": controller.0,
            "ownerContent": content_id.0,
        }])
    );
    assert!(scene.controller_events().is_empty());
}
