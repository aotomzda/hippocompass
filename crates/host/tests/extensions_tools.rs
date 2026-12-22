mod common;

use std::fs;
use std::path::Path;

use common::{TempDir, assert_close};
use hippocompass_host::camera::ViewStore;
use hippocompass_host::paths::Paths;
use hippocompass_host::tools::{
    CaptureKind, HOLD_MENU_TOOL, InputCapture, MENU_KEY, MIDDLE_PAN_TOOL, NAVIGATION_TOOL, ToolId,
};
use hippocompass_host::viewport::Rect;
use hippocompass_host::{State, poll, view};
use rune::{
    Color, Env, GesturePhase, MagnifyEvent, Phase, PointerButton, PointerKind, Runtime, WheelEvent,
};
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

fn set_mode(state: &State, mode: &str) {
    query_data(state, "setMode", vec![Data::from_json(&json!(mode))]);
}

#[track_caller]
fn assert_num(value: &Value, expected: f64) {
    let actual = value
        .as_f64()
        .unwrap_or_else(|| panic!("expected number, got {value:?}"));
    assert!(
        (actual - expected).abs() <= 1e-6,
        "expected number {expected}, got {actual}"
    );
}

fn log_count(state: &State, needle: &str) -> usize {
    state
        .logs()
        .iter()
        .filter(|line| line.contains(needle))
        .count()
}

fn log_positions(state: &State, needle: &str) -> Vec<usize> {
    state
        .logs()
        .iter()
        .enumerate()
        .filter_map(|(index, line)| line.contains(needle).then_some(index))
        .collect()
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

fn runtime(state: State) -> Runtime<State> {
    let mut rt = Runtime::new(state, view, (960.0, 640.0), Env::new(true, 1.0));
    rt.poll = Some(poll);
    rt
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

fn menu_present(rt: &Runtime<State>) -> bool {
    rt.elements()
        .iter()
        .any(|element| element.key.as_deref() == Some(MENU_KEY))
}

const SESSION_SCRIPT: &str = r##"
const ui = require("@rune/ui");
const nodes = require("@app/nodes");
const tools = require("@app/tools");
const alpha = tools.register("alpha");
const beta = tools.register("beta", "betaHandler");
const rejections = {
  empty: tools.register(""),
  blank: tools.register("   "),
  duplicate: tools.register("alpha"),
  nonString: tools.register(7),
  badHandler: tools.register("gamma", ""),
  badHandlerType: tools.register("delta", 9),
  nativeDuplicate: tools.register("navigation"),
};
module.exports = {
  render() { return ui.box({ key: "probe.world", w: 1, h: 1 }, []); },
  handleToolInput(ev) { return false; },
  betaHandler(ev) { return false; },
  registration() { return { alpha, beta, rejections }; },
  session() { return tools.session(); },
  selectId(id) { return tools.selectNode(id); },
  focusId(id) { return tools.focusNode(id); },
  boundsOf(id) { const node = nodes.get(id); return node ? node.bounds : null; },
  nodeOf(id) { return nodes.get(id); },
};
"##;

#[test]
fn scripted_tools_registration_session_and_node_selection() {
    let temp = TempDir::new("ext-tool-session");
    let tool = temp.path().join("tool");
    write_content(&tool, SESSION_SCRIPT);
    let paths = paths_with_tool(&temp, &tool);
    fs::write(&paths.config, "{}\n").unwrap();
    let mut state = State::with_paths(paths);
    let scene = state.root_scene.clone();
    let content_id = scene.content_id().expect("content node");
    let background = scene.background_id();
    let grid = scene.grid_id();

    let registration = query_json(&state, "registration");
    let alpha = ToolId(registration["alpha"].as_u64().expect("alpha id"));
    let beta = ToolId(registration["beta"].as_u64().expect("beta id"));
    assert!(alpha.0 > 3 && beta.0 > alpha.0);
    for key in [
        "empty",
        "blank",
        "duplicate",
        "nonString",
        "badHandler",
        "badHandlerType",
        "nativeDuplicate",
    ] {
        assert!(
            registration["rejections"][key].is_null(),
            "{key} must be rejected: {registration:?}"
        );
    }

    let descriptors = state.tools.list();
    assert_eq!(descriptors.len(), 5);
    let alpha_desc = state.tools.tool(alpha).expect("alpha descriptor");
    assert_eq!(alpha_desc.name, "alpha");
    assert!(alpha_desc.active);
    assert!(alpha_desc.scripted);
    assert_eq!(alpha_desc.owner, Some(content_id));
    assert_eq!(alpha_desc.handler.as_deref(), Some("handleToolInput"));
    let beta_desc = state.tools.tool(beta).expect("beta descriptor");
    assert_eq!(beta_desc.handler.as_deref(), Some("betaHandler"));
    let native = state.tools.tool(NAVIGATION_TOOL).unwrap();
    assert!(!native.scripted);
    assert_eq!(native.owner, None);
    assert_eq!(native.handler, None);
    assert_eq!(state.tools.tool_by_name("alpha").unwrap().id, alpha);

    let session = query_json(&state, "session");
    assert_eq!(session["activeTool"], json!(NAVIGATION_TOOL.0));
    let active_tools = session["activeTools"].as_array().unwrap();
    assert_eq!(active_tools.len(), 5);
    let alpha_json = active_tools
        .iter()
        .find(|tool| tool["id"] == json!(alpha.0))
        .expect("alpha in activeTools");
    assert_eq!(alpha_json["name"], json!("alpha"));
    assert_eq!(alpha_json["scripted"], json!(true));
    assert_eq!(alpha_json["owner"], json!(content_id.0));
    assert_eq!(alpha_json["handler"], json!("handleToolInput"));
    assert!(session["selectedNode"].is_null());
    assert!(session["focusedNode"].is_null());
    assert!(session["capture"].is_null());

    // Deactivation/activation reflected in descriptors and session activeTools.
    assert!(state.deactivate_tool(alpha).unwrap());
    let session = query_json(&state, "session");
    assert_eq!(session["activeTools"].as_array().unwrap().len(), 4);
    assert!(
        session["activeTools"]
            .as_array()
            .unwrap()
            .iter()
            .all(|tool| tool["id"] != json!(alpha.0))
    );
    assert!(state.activate_tool(alpha).unwrap());
    assert_eq!(
        query_json(&state, "session")["activeTools"]
            .as_array()
            .unwrap()
            .len(),
        5
    );
    let selected = state.select_tool("beta").unwrap();
    assert_eq!(selected.id, beta);
    assert_eq!(state.session().active_tool, Some(beta));
    assert_eq!(query_json(&state, "session")["activeTool"], json!(beta.0));
    state.set_active_tool(Some(NAVIGATION_TOOL)).unwrap();

    // Host-validated select/focus with null clearing and malformed rejection.
    let select = |state: &State, arg: Value| {
        query_data(state, "selectId", vec![Data::from_json(&arg)]).as_bool()
    };
    let focus = |state: &State, arg: Value| {
        query_data(state, "focusId", vec![Data::from_json(&arg)]).as_bool()
    };
    assert_eq!(select(&state, json!(background.0)), Some(true));
    assert_eq!(state.session().selected_node, Some(background));
    assert_eq!(
        query_json(&state, "session")["selectedNode"],
        json!(background.0)
    );
    assert_eq!(focus(&state, json!(grid.0)), Some(true));
    assert_eq!(state.session().focused_node, Some(grid));
    assert_eq!(query_json(&state, "session")["focusedNode"], json!(grid.0));
    assert_eq!(select(&state, json!(999999)), Some(false));
    assert_eq!(focus(&state, json!(999999)), Some(false));
    assert_eq!(select(&state, json!("nope")), Some(false));
    assert_eq!(select(&state, json!(-1)), Some(false));
    assert_eq!(select(&state, json!(1.5)), Some(false));
    assert_eq!(state.session().selected_node, Some(background));
    assert_eq!(state.session().focused_node, Some(grid));
    assert_eq!(select(&state, Value::Null), Some(true));
    assert_eq!(focus(&state, Value::Null), Some(true));
    assert_eq!(state.session().selected_node, None);
    assert_eq!(state.session().focused_node, None);

    // Bounds and state snapshots readable through @app/nodes.
    scene
        .set_bounds(background, Some(Rect::new(1.0, 2.0, 30.0, 40.0)))
        .unwrap();
    let bounds = query_data(
        &state,
        "boundsOf",
        vec![Data::from_json(&json!(background.0))],
    )
    .to_json();
    assert_num(&bounds["x"], 1.0);
    assert_num(&bounds["height"], 40.0);
    let node = query_data(
        &state,
        "nodeOf",
        vec![Data::from_json(&json!(background.0))],
    )
    .to_json();
    assert_eq!(node["kind"], json!("background"));
    assert_num(&node["bounds"]["width"], 30.0);
}

const DISPATCH_SCRIPT: &str = r##"
const ui = require("@rune/ui");
const nodes = require("@app/nodes");
const tools = require("@app/tools");
const camera = require("@app/camera");
let mode = "consume";
let calls = [];
let events = [];
let inspect = null;
let bgCtrl = null;
const consumer = tools.register("consumer");
const observer = tools.register("observer", "observerHandler");
module.exports = {
  render() { return ui.box({ key: "probe.world", w: 1, h: 1 }, []); },
  setMode(next) { mode = next; },
  registration() { return { consumer, observer }; },
  registerBroken() { return tools.register("broken", "noSuchExport"); },
  handleToolInput(ev) {
    calls.push("consumer:" + ev.kind + ":" + ev.phase);
    events.push(ev);
    if (mode === "consume") {
      if (ev.kind === "wheel") return { handled: true };
      if (ev.kind === "magnify") return true;
      if (ev.kind === "drag") return true;
      if (ev.kind === "long_press") return true;
    }
    if (mode === "pass") return false;
    if (mode === "throw") throw new Error("handler boom");
    if (mode === "invalid") return { handled: "yes" };
    if (mode === "number") return 1;
    if (mode === "drag_camera") {
      if (ev.kind === "drag" && ev.phase === "move") {
        camera.panBy(20, 0);
      }
      return ev.kind === "drag" && ev.phase === "down";
    }
    if (mode === "inspect") {
      const session = tools.session();
      const node = session.selectedNode !== null ? nodes.get(session.selectedNode) : null;
      const scene = nodes.list();
      const bg = scene.nodes.find((n) => n.kind === "background");
      if (bgCtrl === null) bgCtrl = nodes.attachController(bg.id, "tool-ctrl");
      const changed = nodes.command(bgCtrl, "setColor", [0, 1, 0, 1]);
      camera.focusPoint(12, 34, 2.0);
      inspect = { session, node, changed };
      return { handled: true };
    }
    return false;
  },
  observerHandler(ev) {
    calls.push("observer:" + ev.kind + ":" + ev.phase);
    return false;
  },
  calls() { return calls; },
  clearCalls() { calls = []; },
  events() { return events; },
  inspect() { return inspect; },
};
"##;

#[test]
fn scripted_tool_dispatch_events_capture_errors_and_long_press() {
    let temp = TempDir::new("ext-tool-dispatch");
    let tool = temp.path().join("tool");
    write_content(&tool, DISPATCH_SCRIPT);
    let paths = paths_with_tool(&temp, &tool);
    fs::write(&paths.config, "{}\n").unwrap();
    let mut state = State::with_paths(paths.clone());
    let store = ViewStore::new(paths.state.clone());
    let scene = state.root_scene.clone();
    let background = scene.background_id();
    let grid = scene.grid_id();
    let registration = query_json(&state, "registration");
    let consumer = ToolId(registration["consumer"].as_u64().unwrap());
    let _observer = ToolId(registration["observer"].as_u64().unwrap());

    // Wheel consume: scripted tool first, native zoom skipped, event payload complete.
    assert!(
        state.handle_wheel(
            &WheelEvent::new(0.0, 40.0)
                .at(640.0, 220.0)
                .phase(GesturePhase::Ended)
        )
    );
    assert_close(
        state.camera.zoom(),
        1.0,
        1e-4,
        "wheel consumed skips native zoom",
    );
    assert_eq!(query_json(&state, "calls"), json!(["consumer:wheel:ended"]));
    let events = query_json(&state, "events");
    let event = events
        .as_array()
        .unwrap()
        .last()
        .expect("wheel event recorded");
    assert_eq!(event["kind"], json!("wheel"));
    assert_eq!(event["toolId"], json!(consumer.0));
    assert_eq!(event["toolName"], json!("consumer"));
    assert_num(&event["x"], 640.0);
    assert_num(&event["y"], 220.0);
    assert_num(&event["dx"], 0.0);
    assert_num(&event["dy"], 40.0);
    assert_eq!(event["phase"], json!("ended"));
    assert_eq!(event["cancelled"], json!(false));
    assert_eq!(event["mods"]["shift"], json!(false));
    assert_eq!(event["touch"], json!(false));
    assert_eq!(event["precise"], json!(false));

    // Wheel pass: both tools run in registration order then native default once.
    set_mode(&state, "pass");
    query_data(&state, "clearCalls", vec![]);
    assert!(
        state.handle_wheel(
            &WheelEvent::new(0.0, 40.0)
                .at(640.0, 220.0)
                .phase(GesturePhase::Ended)
        )
    );
    assert_close(
        state.camera.zoom(),
        (0.2_f64.exp()) as f32,
        1e-4,
        "wheel pass runs native default once",
    );
    assert_eq!(
        query_json(&state, "calls"),
        json!(["consumer:wheel:ended", "observer:wheel:ended"])
    );

    // Magnify consume skips native magnify; pass runs native magnify.
    state.camera.reset();
    set_mode(&state, "consume");
    query_data(&state, "clearCalls", vec![]);
    assert!(
        state.handle_magnify(
            &MagnifyEvent::new(0.25)
                .at(300.0, 420.0)
                .phase(GesturePhase::Ended)
        )
    );
    assert_close(
        state.camera.zoom(),
        1.0,
        1e-4,
        "magnify consumed skips native",
    );
    assert_eq!(
        query_json(&state, "calls"),
        json!(["consumer:magnify:ended"])
    );
    let events = query_json(&state, "events");
    let event = events.as_array().unwrap().last().unwrap();
    assert_eq!(event["kind"], json!("magnify"));
    assert_num(&event["delta"], 0.25);
    assert_num(&event["x"], 300.0);
    assert_num(&event["y"], 420.0);
    assert_eq!(event["phase"], json!("ended"));
    assert_eq!(event["wheel"], json!(false));
    set_mode(&state, "pass");
    query_data(&state, "clearCalls", vec![]);
    assert!(
        state.handle_magnify(
            &MagnifyEvent::new(0.25)
                .at(300.0, 420.0)
                .phase(GesturePhase::Ended)
        )
    );
    assert_close(state.camera.zoom(), 1.25, 1e-4, "magnify pass native");
    assert_eq!(
        query_json(&state, "calls"),
        json!(["consumer:magnify:ended", "observer:magnify:ended"])
    );

    // Drag Down consume sets ToolDrag capture; Move/Up route only to capturing tool even when
    // inactive; Up clears capture and flushes pending camera state.
    state.camera.reset();
    set_mode(&state, "consume");
    query_data(&state, "clearCalls", vec![]);
    assert!(state.handle_drag_event(
        PointerButton::Primary,
        false,
        PointerKind::Mouse,
        Phase::Down,
        480.0,
        320.0,
        0.0,
        0.0,
        false,
    ));
    let capture = state.session().capture.expect("tool drag capture");
    assert_eq!(capture, InputCapture::tool_drag(consumer));
    assert_eq!(capture.kind, CaptureKind::ToolDrag);
    assert_eq!(state.camera.center(), [0.0, 0.0]);
    assert_eq!(query_json(&state, "calls"), json!(["consumer:drag:down"]));
    let event = query_json(&state, "events")
        .as_array()
        .unwrap()
        .last()
        .unwrap()
        .clone();
    assert_eq!(event["kind"], json!("drag"));
    assert_eq!(event["phase"], json!("down"));
    assert_num(&event["x"], 480.0);
    assert_num(&event["y"], 320.0);
    assert_num(&event["dx"], 0.0);
    assert_num(&event["dy"], 0.0);
    assert_eq!(event["button"], json!("primary"));
    assert_eq!(event["pointerKind"], json!("mouse"));
    assert_eq!(event["touch"], json!(false));
    assert_eq!(event["cancelled"], json!(false));

    assert!(state.deactivate_tool(consumer).unwrap());
    query_data(&state, "clearCalls", vec![]);
    assert!(state.handle_drag_event(
        PointerButton::Primary,
        false,
        PointerKind::Mouse,
        Phase::Move,
        500.0,
        340.0,
        20.0,
        20.0,
        false,
    ));
    assert_eq!(state.session().capture, Some(capture));
    assert_eq!(query_json(&state, "calls"), json!(["consumer:drag:move"]));
    let event = query_json(&state, "events")
        .as_array()
        .unwrap()
        .last()
        .unwrap()
        .clone();
    assert_eq!(event["phase"], json!("move"));
    assert_num(&event["dx"], 20.0);
    assert_num(&event["dy"], 20.0);
    assert!(state.handle_drag_event(
        PointerButton::Primary,
        false,
        PointerKind::Mouse,
        Phase::Up,
        500.0,
        340.0,
        20.0,
        20.0,
        true,
    ));
    assert_eq!(state.session().capture, None);
    let event = query_json(&state, "events")
        .as_array()
        .unwrap()
        .last()
        .unwrap()
        .clone();
    assert_eq!(event["phase"], json!("up"));
    assert_eq!(event["cancelled"], json!(true));
    assert!(!state.camera.has_pending_persist());
    assert!(state.activate_tool(consumer).unwrap());

    // Captured tool-drag camera commands stay deferred and flush on Up.
    state.camera.reset();
    query_data(&state, "clearCalls", vec![]);
    set_mode(&state, "drag_camera");
    assert!(state.handle_drag_event(
        PointerButton::Primary,
        false,
        PointerKind::Mouse,
        Phase::Down,
        100.0,
        100.0,
        0.0,
        0.0,
        false,
    ));
    assert_eq!(
        state.session().capture.map(|capture| capture.kind),
        Some(CaptureKind::ToolDrag)
    );
    assert!(state.handle_drag_event(
        PointerButton::Primary,
        false,
        PointerKind::Mouse,
        Phase::Move,
        120.0,
        100.0,
        20.0,
        0.0,
        false,
    ));
    assert!(
        state.camera.has_pending_persist(),
        "captured tool-drag camera command deferred until Up"
    );
    assert!(state.handle_drag_event(
        PointerButton::Primary,
        false,
        PointerKind::Mouse,
        Phase::Up,
        120.0,
        100.0,
        20.0,
        0.0,
        false,
    ));
    assert!(!state.camera.has_pending_persist());
    assert_eq!(state.session().capture, None);
    let saved = store.load();
    assert!(
        (saved.center_x + 20.0).abs() < 1e-3,
        "panBy persisted on drag Up"
    );
    assert!((saved.center_y).abs() < 1e-3);
    assert_eq!(
        query_json(&state, "calls"),
        json!([
            "consumer:drag:down",
            "consumer:drag:move",
            "consumer:drag:up"
        ])
    );

    // Passing Down lets native middle-pan capture and pan.
    state.camera.reset();
    set_mode(&state, "pass");
    query_data(&state, "clearCalls", vec![]);
    assert!(!state.handle_drag_event(
        PointerButton::Middle,
        false,
        PointerKind::Mouse,
        Phase::Down,
        480.0,
        320.0,
        0.0,
        0.0,
        false,
    ));
    assert_eq!(
        query_json(&state, "calls"),
        json!(["consumer:drag:down", "observer:drag:down"])
    );
    let capture = state.session().capture.expect("native pan capture");
    assert_eq!(capture.tool, MIDDLE_PAN_TOOL);
    assert_eq!(capture.kind, CaptureKind::Pan);
    assert!(state.handle_drag_event(
        PointerButton::Middle,
        false,
        PointerKind::Mouse,
        Phase::Move,
        520.0,
        350.0,
        40.0,
        30.0,
        false,
    ));
    assert_eq!(state.camera.center(), [-40.0, -30.0]);
    assert!(
        query_json(&state, "calls").as_array().unwrap().len() == 2,
        "captured native pan routes Move without calling scripted tools"
    );
    assert!(!state.handle_drag_event(
        PointerButton::Middle,
        false,
        PointerKind::Mouse,
        Phase::Up,
        520.0,
        350.0,
        40.0,
        30.0,
        false,
    ));
    assert_eq!(state.session().capture, None);

    // Long press consume suppresses the host menu; pass opens it; inactive hold-menu tool
    // disables both scripted long-press dispatch and the native gesture.
    state.camera.reset();
    set_mode(&state, "consume");
    query_data(&state, "clearCalls", vec![]);
    assert!(state.handle_long_press([300.0, 200.0], PointerKind::Mouse));
    assert!(!state.tools.menu_open());
    assert_eq!(
        query_json(&state, "calls"),
        json!(["consumer:long_press:undefined"])
    );
    let event = query_json(&state, "events")
        .as_array()
        .unwrap()
        .last()
        .unwrap()
        .clone();
    assert_eq!(event["kind"], json!("long_press"));
    assert_num(&event["x"], 300.0);
    assert_num(&event["y"], 200.0);
    assert_eq!(event["pointerKind"], json!("mouse"));
    assert!(event["worldX"].as_f64().is_some());
    assert!(event["worldY"].as_f64().is_some());

    set_mode(&state, "pass");
    query_data(&state, "clearCalls", vec![]);
    assert!(state.handle_long_press([300.0, 200.0], PointerKind::Mouse));
    assert!(state.tools.menu_open());
    assert_eq!(
        query_json(&state, "calls"),
        json!([
            "consumer:long_press:undefined",
            "observer:long_press:undefined"
        ])
    );
    assert!(state.tools.close_menu());

    state.deactivate_tool(HOLD_MENU_TOOL).unwrap();
    query_data(&state, "clearCalls", vec![]);
    assert!(!state.handle_long_press([300.0, 200.0], PointerKind::Mouse));
    assert!(!state.tools.menu_open());
    assert_eq!(query_json(&state, "calls"), json!([]));
    state.activate_tool(HOLD_MENU_TOOL).unwrap();

    // Handler errors / invalid results / missing handler log diagnostics once and pass through.
    state.camera.reset();
    set_mode(&state, "throw");
    assert!(
        state.handle_wheel(
            &WheelEvent::new(0.0, 40.0)
                .at(640.0, 220.0)
                .phase(GesturePhase::Ended)
        )
    );
    assert_close(
        state.camera.zoom(),
        (0.2_f64.exp()) as f32,
        1e-4,
        "throwing handler treated as pass -> native default runs",
    );
    let _ = state.handle_wheel(
        &WheelEvent::new(0.0, 40.0)
            .at(640.0, 220.0)
            .phase(GesturePhase::Ended),
    );
    assert_eq!(
        log_count(&state, "handler boom"),
        1,
        "error diagnostic deduplicated"
    );
    assert_eq!(log_count(&state, "treating as pass"), 1);

    set_mode(&state, "invalid");
    let _ = state.handle_wheel(
        &WheelEvent::new(0.0, 40.0)
            .at(640.0, 220.0)
            .phase(GesturePhase::Ended),
    );
    let _ = state.handle_wheel(
        &WheelEvent::new(0.0, 40.0)
            .at(640.0, 220.0)
            .phase(GesturePhase::Ended),
    );
    assert_eq!(log_count(&state, "invalid handler result"), 1);

    set_mode(&state, "number");
    let _ = state.handle_wheel(
        &WheelEvent::new(0.0, 40.0)
            .at(640.0, 220.0)
            .phase(GesturePhase::Ended),
    );
    assert_eq!(log_count(&state, "invalid handler result"), 2);

    let broken = ToolId(query_json(&state, "registerBroken").as_u64().unwrap());
    set_mode(&state, "pass");
    let _ = state.handle_wheel(
        &WheelEvent::new(0.0, 40.0)
            .at(640.0, 220.0)
            .phase(GesturePhase::Ended),
    );
    let _ = state.handle_wheel(
        &WheelEvent::new(0.0, 40.0)
            .at(640.0, 220.0)
            .phase(GesturePhase::Ended),
    );
    assert_eq!(log_count(&state, "scripted tool broken"), 1);
    assert!(state.tools.tool(broken).is_some());

    // Inspect mode: handler reads session/node bounds via @app/tools/@app/nodes and mutates
    // camera/background through capabilities; view/poll invalidation stays coherent.
    state.select_node(Some(background)).unwrap();
    state.focus_node(Some(grid)).unwrap();
    scene
        .set_bounds(background, Some(Rect::new(3.0, 4.0, 50.0, 60.0)))
        .unwrap();
    state.camera.reset();
    set_mode(&state, "inspect");
    let scene_revision = scene.revision();
    assert!(
        state.handle_wheel(
            &WheelEvent::new(0.0, 40.0)
                .at(640.0, 220.0)
                .phase(GesturePhase::Ended)
        )
    );
    assert!(scene.revision() > scene_revision);
    let inspect = query_json(&state, "inspect");
    assert_eq!(inspect["session"]["selectedNode"], json!(background.0));
    assert_eq!(inspect["session"]["focusedNode"], json!(grid.0));
    assert_num(&inspect["node"]["bounds"]["width"], 50.0);
    assert_num(&inspect["node"]["bounds"]["height"], 60.0);
    assert_eq!(inspect["changed"], json!(true));
    assert_eq!(
        scene.node(background).unwrap().state,
        hippocompass_host::scene::NodeStateSnapshot::Background {
            color: Some(Color {
                r: 0.0,
                g: 1.0,
                b: 0.0,
                a: 1.0,
            }),
        }
    );
    assert_eq!(state.camera.center(), [12.0, 34.0]);
    assert_close(state.camera.zoom(), 2.0, 1e-4, "handler camera focusPoint");
    let saved = store.load();
    assert_eq!(saved.center_x, 12.0);
    assert_eq!(saved.center_y, 34.0);
    assert_eq!(saved.zoom, 2.0);

    // Runtime redraw: tool handler camera/background mutations appear in the next view.
    let mut rt = runtime(state);
    rt.frame(0.0);
    let before = rt
        .elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some("editor.background"))
        .unwrap()
        .fill;
    assert_eq!(
        before,
        Color {
            r: 0.0,
            g: 1.0,
            b: 0.0,
            a: 1.0,
        }
    );
}

const GATE_SCRIPT: &str = r##"
const ui = require("@rune/ui");
const tools = require("@app/tools");
let mode = "consume";
const gate = tools.register("gate");
module.exports = {
  render() { return ui.box({ key: "probe.world", w: 1, h: 1 }, []); },
  setMode(next) { mode = next; },
  gateId() { return gate; },
  handleToolInput(ev) {
    console.log("scripted-tool:" + ev.kind + ":" + mode);
    if (mode === "consume") return { handled: true };
    return false;
  },
};
"##;

const HANDLING_HOOK: &str = r#"
const camera = require("@app/camera");
module.exports = {
  handleInput(event) {
    console.log("handling-hook");
    camera.zoomAt(event.event.x, event.event.y, 3.0);
    return true;
  },
};
"#;

const PASS_HOOK: &str = r#"
module.exports = {
  handleInput(event) {
    console.log("pass-hook");
    return false;
  },
};
"#;

#[test]
fn scripted_tools_precede_hooks_and_native_defaults() {
    // Scripted consume skips hooks and native default; deactivation restores hook behavior.
    let temp = TempDir::new("ext-precedence-consume");
    let tool = temp.path().join("tool");
    write_content(&tool, GATE_SCRIPT);
    let hooks = temp.path().join("hooks");
    write_hook_unit(&hooks, "handling", "handling", HANDLING_HOOK);
    let mut paths = paths_with_tool(&temp, &tool);
    paths.hooks = Some(hooks);
    fs::write(&paths.config, "{}\n").unwrap();
    let mut state = State::with_paths(paths);
    let gate = ToolId(query_json(&state, "gateId").as_u64().unwrap());
    let wheel = WheelEvent::new(0.0, 40.0)
        .at(640.0, 220.0)
        .phase(GesturePhase::Ended);
    assert!(state.handle_wheel(&wheel));
    assert_close(
        state.camera.zoom(),
        1.0,
        1e-4,
        "scripted consume skips hook",
    );
    assert_eq!(log_count(&state, "handling-hook"), 0);
    assert_eq!(log_count(&state, "scripted-tool:wheel:consume"), 1);
    assert!(state.deactivate_tool(gate).unwrap());
    assert!(state.handle_wheel(&wheel));
    assert_close(
        state.camera.zoom(),
        3.0,
        1e-4,
        "deactivated tool lets hook run",
    );
    assert_eq!(log_count(&state, "handling-hook"), 1);

    // Scripted pass runs before hook; hook handling still skips native default.
    let temp = TempDir::new("ext-precedence-pass-hook");
    let tool = temp.path().join("tool");
    write_content(&tool, GATE_SCRIPT);
    let hooks = temp.path().join("hooks");
    write_hook_unit(&hooks, "handling", "handling", HANDLING_HOOK);
    let mut paths = paths_with_tool(&temp, &tool);
    paths.hooks = Some(hooks);
    fs::write(&paths.config, "{}\n").unwrap();
    let mut state = State::with_paths(paths);
    set_mode(&state, "pass");
    assert!(state.handle_wheel(&wheel));
    assert_close(
        state.camera.zoom(),
        3.0,
        1e-4,
        "passing scripted tool lets hook handle and skip native",
    );
    let scripted = log_positions(&state, "scripted-tool:wheel:pass");
    let hook_pos = log_positions(&state, "handling-hook");
    assert!(!scripted.is_empty() && !hook_pos.is_empty());
    assert!(scripted[0] < hook_pos[0], "scripted tools run before hooks");

    // Scripted pass + pass-through hook -> native default runs once; inactive navigation means
    // no native fallback after hooks pass.
    let temp = TempDir::new("ext-precedence-pass-native");
    let tool = temp.path().join("tool");
    write_content(&tool, GATE_SCRIPT);
    let hooks = temp.path().join("hooks");
    write_hook_unit(&hooks, "pass", "pass", PASS_HOOK);
    let mut paths = paths_with_tool(&temp, &tool);
    paths.hooks = Some(hooks);
    fs::write(&paths.config, "{}\n").unwrap();
    let mut state = State::with_paths(paths);
    set_mode(&state, "pass");
    assert!(state.handle_wheel(&wheel));
    let expected_zoom = (0.2_f64.exp()) as f32;
    assert_close(
        state.camera.zoom(),
        expected_zoom,
        1e-4,
        "native default runs once after scripted+hook pass",
    );
    let scripted = log_positions(&state, "scripted-tool:wheel:pass");
    let hook_pos = log_positions(&state, "pass-hook");
    assert!(scripted[0] < hook_pos[0]);
    state.deactivate_tool(NAVIGATION_TOOL).unwrap();
    assert!(!state.handle_wheel(&wheel));
    assert_close(
        state.camera.zoom(),
        expected_zoom,
        1e-4,
        "inactive navigation has no native fallback after pass",
    );
    assert_eq!(log_count(&state, "scripted-tool:wheel:pass"), 2);
    assert_eq!(log_count(&state, "pass-hook"), 2);
}
#[test]
fn runtime_scripted_long_press_overrides_host_menu_and_view_gates_on_hold_menu() {
    let temp = TempDir::new("ext-tool-runtime-longpress");
    let tool = temp.path().join("tool");
    write_content(&tool, DISPATCH_SCRIPT);
    let paths = paths_with_tool(&temp, &tool);
    fs::write(&paths.config, "{}\n").unwrap();
    let state = State::with_paths(paths);
    let mut rt = runtime(state);
    let mut clock = 0.0;
    rt.frame(0.0);
    assert!(!menu_present(&rt));

    // Consuming scripted long press suppresses the host menu.
    rt.pointer_move(480.0, 320.0);
    rt.pointer_down(480.0, 320.0);
    advance(&mut rt, &mut clock, 0.45);
    assert!(!rt.state.tools.menu_open());
    assert!(!menu_present(&rt));
    assert!(
        query_json(&rt.state, "calls")
            .as_array()
            .unwrap()
            .iter()
            .any(|call| call == "consumer:long_press:undefined")
    );
    rt.pointer_up(480.0, 320.0);
    rt.frame(1.0 / 60.0);

    // Non-consuming scripted long press lets the host menu open.
    set_mode(&rt.state, "pass");
    query_data(&rt.state, "clearCalls", vec![]);
    rt.pointer_move(300.0, 200.0);
    rt.pointer_down(300.0, 200.0);
    advance(&mut rt, &mut clock, 0.45);
    assert!(rt.state.tools.menu_open());
    assert!(menu_present(&rt));
    assert!(
        query_json(&rt.state, "calls")
            .as_array()
            .unwrap()
            .iter()
            .any(|call| call == "consumer:long_press:undefined")
    );
    rt.pointer_up(300.0, 200.0);
    rt.frame(1.0 / 60.0);
    rt.state.tools.close_menu();
    rt.frame(1.0 / 60.0);

    // Deactivating the hold-menu tool disables the viewport long-press gesture, so scripted
    // long-press tools are not called and no menu opens.
    set_mode(&rt.state, "consume");
    query_data(&rt.state, "clearCalls", vec![]);
    rt.state.deactivate_tool(HOLD_MENU_TOOL).unwrap();
    rt.frame(1.0 / 60.0);
    rt.pointer_move(400.0, 240.0);
    rt.pointer_down(400.0, 240.0);
    advance(&mut rt, &mut clock, 0.45);
    assert!(!rt.state.tools.menu_open());
    assert!(!menu_present(&rt));
    let calls = query_json(&rt.state, "calls");
    assert!(
        calls.as_array().unwrap().iter().all(|call| call
            .as_str()
            .is_some_and(|call| !call.starts_with("consumer:long_press"))),
        "scripted long press must not be called with hold-menu inactive: {calls:?}"
    );
    rt.pointer_up(400.0, 240.0);
    rt.frame(1.0 / 60.0);
}
