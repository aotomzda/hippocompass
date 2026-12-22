mod common;

use std::fs;
use std::path::Path;

use common::TempDir;
use hippocompass_host::paths::Paths;
use hippocompass_host::scene::{
    ControllerState, NodeId, NodeKind, NodeSpec, NodeState, NodeStateSnapshot,
};
use hippocompass_host::tools::{CaptureKind, NAVIGATION_TOOL, ToolId};
use hippocompass_host::view::GRID_KEY;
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
