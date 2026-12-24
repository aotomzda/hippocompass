mod common;

use std::fs;
use std::path::Path;

use common::TempDir;
use hippocompass_host::paths::Paths;
use hippocompass_host::scene::{
    ControllerState, ElementState, NodeId, NodeKind, NodeSpec, NodeState, NodeStateSnapshot,
    generated_node_key,
};
use hippocompass_host::tools::{CaptureKind, NAVIGATION_TOOL, ToolId};
use hippocompass_host::view::{BACKGROUND_KEY, CONTENT_KEY, GRID_KEY};
use hippocompass_host::viewport::Rect;
use hippocompass_host::{State, poll, view};
use rune::{Color, Env, Phase, PointerButton, PointerKind, Runtime};
use rune_psychoscript::Data;
use serde_json::{Value, json};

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
    assert!(poll(&mut state, 0.0, &mut tx));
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
    let _ = poll(&mut state, 0.1, &mut tx);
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
    let _ = poll(&mut state, 0.2, &mut tx);
    assert!(
        query_json(&state, "info")["events"]
            .as_array()
            .unwrap()
            .len()
            >= before_events,
        "last-good listener stays alive across failed reload"
    );

    write_content(&tool, RELOAD_V3);
    assert!(poll(&mut state, 0.3, &mut tx));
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
    let _ = poll(&mut state, 0.4, &mut tx);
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
        NodeStateSnapshot::Element {
            owner_content: content_id,
            export: "renderCard".to_owned(),
            props: json!({"color": "#ff0000", "w": 30, "h": 20}),
        }
    );
    assert_eq!(
        root_snapshot.state.to_json(),
        json!({
            "kind": "element",
            "ownerContent": content_id.0,
            "export": "renderCard",
            "props": {"color": "#ff0000", "w": 30, "h": 20},
        })
    );
    assert_eq!(
        scene.node(string_props_el).unwrap().state,
        NodeStateSnapshot::Element {
            owner_content: content_id,
            export: "renderCard".to_owned(),
            props: json!("opaque"),
        }
    );
    assert_eq!(
        scene.node(null_props_el).unwrap().state,
        NodeStateSnapshot::Element {
            owner_content: content_id,
            export: "renderCard".to_owned(),
            props: json!(null),
        }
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
        NodeStateSnapshot::Element {
            owner_content: content_id,
            export: "renderCard".to_owned(),
            props: json!({"color": "#ff0000", "w": 30, "h": 20}),
        }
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
        NodeStateSnapshot::Element {
            owner_content: content_id,
            export: "renderAlt".to_owned(),
            props: json!({"color": "#ff0000", "w": 30, "h": 20}),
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
        NodeStateSnapshot::Element {
            owner_content: content_id,
            export: "renderAlt".to_owned(),
            props: json!(null),
        }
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
