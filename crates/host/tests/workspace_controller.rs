mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use common::{TempDir, assert_close, assert_rect_close, wheel_factor};
use hippocompass_host::camera::{MAX_ZOOM, MIN_ZOOM, ViewState, ViewStore};
use hippocompass_host::content::WATCH_INTERVAL;
use hippocompass_host::paths::Paths;
use hippocompass_host::view::{BACKGROUND_KEY, CONTENT_KEY, GRID_KEY, VIEWPORT_KEY};
use hippocompass_host::workspace::WorkspaceController;
use hippocompass_host::{State, poll, view};
use rune::{Env, GesturePhase, MagnifyEvent, Mods, Runtime, Tx, WheelEvent};
use rune_psychoscript::Sources;
use serde_json::Value;

fn write_config(path: &Path, text: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, text).unwrap();
}

fn paths_with_tool(temp: &TempDir, tool: PathBuf) -> Paths {
    let mut paths = temp.paths();
    paths.tool = Some(tool);
    paths
}

fn write_workspace_source(dir: &Path, source: &str) {
    fs::create_dir_all(dir).unwrap();
    fs::write(dir.join("init.js"), source).unwrap();
}

/// Minimal live workspace-controller source: every raw wheel event zooms at the cursor by
/// `factor`.
fn zoom_controller_source(factor: f32) -> String {
    format!(
        r#"
const input = require("@app/input");
const camera = require("@app/camera");
input.events.Connect((event) => {{
  camera.zoomAt(event.x, event.y, {factor});
}});
module.exports = {{}};
"#
    )
}

fn runtime(state: State, width: f32, height: f32) -> Runtime<State> {
    let mut rt = Runtime::new(state, view, (width, height), Env::new(true, 1.0));
    rt.poll = Some(poll);
    rt
}

fn assert_native_empty_view(rt: &Runtime<State>, label: &str) {
    let elements = rt.elements();
    let keys: Vec<String> = elements
        .iter()
        .filter_map(|element| element.key.clone())
        .collect();
    assert_eq!(
        keys.len(),
        3,
        "{label}: expected exactly three native layers: {keys:?}"
    );
    for expected in [VIEWPORT_KEY, BACKGROUND_KEY, GRID_KEY] {
        assert!(
            keys.iter().any(|key| key == expected),
            "{label}: missing {expected}"
        );
    }
    assert!(
        !keys.iter().any(|key| key == CONTENT_KEY),
        "{label}: no content layer without mounted content"
    );
    assert!(
        elements
            .iter()
            .all(|element| element.text.is_none() && element.label.is_none() && !element.focusable),
        "{label}: native empty workspace must have no text/labels/focusable controls"
    );
    let viewport = elements
        .iter()
        .find(|element| element.key.as_deref() == Some(VIEWPORT_KEY))
        .unwrap();
    assert!(viewport.clips, "{label}: viewport stays clipped");
    assert_rect_close(viewport.rect, [0.0, 0.0, 960.0, 640.0], 0.01);
}

fn install_controller(state: &mut State, source: &str) {
    state.workspace = WorkspaceController::from_sources(
        Rc::clone(&state.camera),
        state.config_store(),
        state.log_buffer(),
        Sources::single(source),
    );
}

fn assert_zoom_anchor(
    rt: &Runtime<State>,
    before: hippocompass_host::viewport::ViewTransform,
    cursor: [f32; 2],
    expected_zoom: f32,
    label: &str,
) {
    let after = rt.state.camera.view_transform();
    assert_close(after.zoom(), expected_zoom, 1e-4, label);
    let world_before = before.viewport_to_world(cursor);
    let world_after = after.viewport_to_world(cursor);
    assert_close(world_after[0], world_before[0], 2e-2, label);
    assert_close(world_after[1], world_before[1], 2e-2, label);
}

fn assert_camera_parity(controller: &Runtime<State>, fallback: &Runtime<State>, label: &str) {
    let c = controller.state.camera.view_transform();
    let f = fallback.state.camera.view_transform();
    assert_close(c.zoom(), f.zoom(), 1e-5, &format!("{label}: zoom parity"));
    assert_close(
        c.center()[0],
        f.center()[0],
        1e-3,
        &format!("{label}: center x parity"),
    );
    assert_close(
        c.center()[1],
        f.center()[1],
        1e-3,
        &format!("{label}: center y parity"),
    );
}

fn wheel_parity_step(
    controller: &mut Runtime<State>,
    fallback: &mut Runtime<State>,
    make: impl Fn() -> WheelEvent,
    label: &str,
) {
    controller.wheel_event(make());
    fallback.wheel_event(make());
    controller.frame(1.0 / 60.0);
    fallback.frame(1.0 / 60.0);
    assert_camera_parity(controller, fallback, label);
}

#[test]
fn default_controller_is_live_invisible_and_idle_work_does_not_enter_it() {
    let temp = TempDir::new("workspace-default");
    let paths = temp.paths();
    write_config(&paths.config, "{\"n\":1}\n");
    let state = State::with_paths(paths.clone());
    assert!(state.workspace.is_live());
    assert!(!state.workspace.is_error());
    assert!(state.workspace.error().is_none());
    assert_eq!(
        state.workspace.source_dir(),
        Some(paths.workspace.as_path()),
        "default controller loads from the temp workspace directory, not repo files"
    );
    assert_eq!(
        state.workspace.reload_count(),
        0,
        "initial disk load is not a reload"
    );
    assert!(state.world.is_empty());
    assert!(state.world.content().is_none());
    assert!(
        state
            .logs()
            .iter()
            .all(|line| !line.contains("workspace controller failed to start")),
        "default disk-loaded controller must start without errors: {:?}",
        state.logs()
    );
    assert_eq!(
        state.workspace.metrics().renders,
        0,
        "the workspace controller never renders"
    );
    let calls = state.workspace.vm_calls();

    let mut rt = runtime(state, 960.0, 640.0);
    rt.frame(0.0);
    assert_native_empty_view(&rt, "empty workspace");
    assert_eq!(
        rt.state.workspace.vm_calls(),
        calls,
        "initial render must not enter the workspace controller VM"
    );

    for _ in 0..8 {
        rt.frame(1.0 / 60.0);
    }
    assert_eq!(
        rt.state.workspace.vm_calls(),
        calls,
        "idle frames must not enter the workspace controller VM"
    );
    assert_eq!(rt.state.workspace.metrics().renders, 0);

    let mut tx = Tx::default();
    assert!(
        !poll(&mut rt.state, 0.5, &mut tx),
        "unchanged config and idle controller/camera poll false"
    );
    assert_eq!(rt.state.workspace.vm_calls(), calls);
    assert!(
        tx.wakes.iter().any(|wake| *wake == WATCH_INTERVAL),
        "poll keeps the 200 ms periodic file-watch wake armed"
    );

    // A valid config change updates the snapshot but does not enter the controller VM because
    // the default controller registers no config listener.
    let mut tx = Tx::default();
    write_config(&paths.config, "{\"n\":2}\n");
    assert!(
        poll(&mut rt.state, 1.0, &mut tx),
        "valid config change marks changed"
    );
    assert_eq!(rt.state.config()["n"], 2);
    assert_eq!(
        rt.state.workspace.vm_calls(),
        calls,
        "valid config change must not enter a controller without a config listener"
    );
    rt.frame(1.0 / 60.0);
    assert_native_empty_view(&rt, "after config change");
    assert_eq!(rt.state.workspace.vm_calls(), calls);
}

#[test]
fn raw_wheel_input_payload_and_input_module_shape() {
    let temp = TempDir::new("workspace-input-payload");
    let paths = temp.paths();
    write_config(&paths.config, "{\"n\":7}\n");
    let mut state = State::with_paths(paths);
    install_controller(
        &mut state,
        r#"
const input = require("@app/input");
const config = require("@app/config");
console.log("input-shape:" + typeof input.events.Connect + ":" + typeof input.events.Once + ":" + typeof input.events.Wait);
console.log("input-config:" + config.get().n);
input.events.Connect((event) => {
  console.log("input-event:" + JSON.stringify(event));
});
module.exports = {};
"#,
    );
    assert!(state.workspace.is_live());
    assert_eq!(
        state.workspace.source_dir(),
        None,
        "from_sources controllers are in-memory and watch no directory"
    );
    let calls = state.workspace.vm_calls();
    assert!(
        !state.workspace.poll_sources(),
        "in-memory controller never polls or reloads from disk"
    );
    assert_eq!(state.workspace.vm_calls(), calls);
    assert_eq!(state.workspace.reload_count(), 0);
    let mut rt = runtime(state, 960.0, 640.0);
    rt.frame(0.0);
    let logs = rt.state.logs();
    assert!(
        logs.iter()
            .any(|line| line == "input-shape:function:function:function"),
        "controller receives @app/input events signal: {logs:?}"
    );
    assert!(
        logs.iter().any(|line| line == "input-config:7"),
        "@app/config remains available to the controller: {logs:?}"
    );

    let mods = Mods {
        shift: true,
        cmd: true,
        alt: true,
        ctrl: true,
        logo: true,
    };
    rt.wheel_event(
        WheelEvent::new(12.5, -8.25)
            .at(300.25, 200.75)
            .mods(mods)
            .precise(true)
            .momentum(true),
    );
    rt.frame(1.0 / 60.0);
    let line = rt
        .state
        .logs()
        .into_iter()
        .find(|line| line.starts_with("input-event:"))
        .unwrap_or_else(|| panic!("missing input-event log: {:?}", rt.state.logs()));
    let payload: Value =
        serde_json::from_str(line.trim_start_matches("input-event:")).expect("payload JSON");
    assert_eq!(payload["kind"], "wheel");
    assert_close(
        payload["x"].as_f64().unwrap() as f32,
        300.25,
        1e-3,
        "payload x",
    );
    assert_close(
        payload["y"].as_f64().unwrap() as f32,
        200.75,
        1e-3,
        "payload y",
    );
    assert_close(
        payload["dx"].as_f64().unwrap() as f32,
        12.5,
        1e-3,
        "payload dx",
    );
    assert_close(
        payload["dy"].as_f64().unwrap() as f32,
        -8.25,
        1e-3,
        "payload dy",
    );
    assert_eq!(payload["mods"]["shift"], true);
    assert_eq!(payload["mods"]["alt"], true);
    assert_eq!(payload["mods"]["ctrl"], true);
    assert_eq!(payload["mods"]["cmd"], true);
    assert_eq!(payload["mods"]["logo"], true);
    assert_eq!(payload["touch"], false);
    assert_eq!(payload["precise"], true);
    assert_eq!(payload["phase"], "moved");
    assert_eq!(payload["cancelled"], false);
    assert_eq!(payload["momentum"], true);
    assert!(payload["notch"].is_boolean());
    // All numeric fields must be finite JSON numbers.
    for key in ["x", "y", "dx", "dy"] {
        assert!(payload[key].as_f64().is_some_and(f64::is_finite));
    }
    assert_eq!(rt.elements().len(), 3);
}

#[test]
fn controller_compile_failure_logs_and_native_fallback_keeps_input_usable() {
    let temp = TempDir::new("workspace-compile-fallback");
    let paths = temp.paths();
    write_config(&paths.config, "{}\n");
    let mut state = State::with_paths(paths.clone());
    install_controller(&mut state, "module.exports = { render() { const = ; } };");
    assert!(!state.workspace.is_live());
    assert!(state.workspace.is_error());
    assert!(state.workspace.error().is_some());
    assert_eq!(
        state
            .logs()
            .iter()
            .filter(|line| line.contains("workspace controller failed to start"))
            .count(),
        1,
        "compile failure logs one clear host error: {:?}",
        state.logs()
    );
    assert!(state.world.is_empty());
    assert!(state.world.content().is_none());

    let mut rt = runtime(state, 960.0, 640.0);
    rt.frame(0.0);
    assert_native_empty_view(&rt, "failed controller");
    let store = ViewStore::new(paths.state.clone());

    // Plain vertical wheel falls back to native zoom-at-cursor with the same default factor.
    let cursor = [640.0, 220.0];
    let before = rt.state.camera.view_transform();
    rt.wheel_event(WheelEvent::new(0.0, 40.0).at(cursor[0], cursor[1]));
    rt.frame(1.0 / 60.0);
    assert_zoom_anchor(
        &rt,
        before,
        cursor,
        before.zoom() * wheel_factor(40.0),
        "fallback zoom in",
    );
    assert_close(
        store.load().zoom,
        rt.state.camera.zoom(),
        1e-4,
        "fallback zoom persisted",
    );
    assert!(!rt.state.camera.has_pending_persist());
    assert_eq!(rt.state.workspace.vm_calls(), 0);

    let before = rt.state.camera.view_transform();
    rt.wheel_event(WheelEvent::new(0.0, -40.0).at(cursor[0], cursor[1]));
    rt.frame(1.0 / 60.0);
    assert_zoom_anchor(
        &rt,
        before,
        cursor,
        before.zoom() * wheel_factor(-40.0),
        "fallback zoom out",
    );

    // Fallback pan rules mirror the default controller: Shift/Alt/touch/precise/horizontal pan.
    let before = rt.state.camera.view_transform();
    rt.wheel_event(
        WheelEvent::new(0.0, -30.0)
            .at(480.0, 320.0)
            .mods(Mods::SHIFT),
    );
    rt.frame(1.0 / 60.0);
    let after = rt.state.camera.view_transform();
    assert_eq!(
        after.zoom(),
        before.zoom(),
        "fallback shift wheel keeps zoom"
    );
    assert_close(
        after.center()[1],
        before.center()[1] + 30.0 / before.zoom(),
        1e-3,
        "fallback shift wheel pans y",
    );

    let before = rt.state.camera.view_transform();
    rt.wheel_event(WheelEvent::new(0.0, -20.0).at(480.0, 320.0).touch(true));
    rt.frame(1.0 / 60.0);
    let after = rt.state.camera.view_transform();
    assert_eq!(
        after.zoom(),
        before.zoom(),
        "fallback touch wheel keeps zoom"
    );
    assert_close(
        after.center()[1],
        before.center()[1] + 20.0 / before.zoom(),
        1e-3,
        "fallback touch wheel pans y",
    );

    let before = rt.state.camera.view_transform();
    rt.wheel_event(WheelEvent::new(24.0, -10.0).at(480.0, 320.0));
    rt.frame(1.0 / 60.0);
    let after = rt.state.camera.view_transform();
    assert_eq!(
        after.zoom(),
        before.zoom(),
        "fallback horizontal wheel keeps zoom"
    );
    assert_close(
        after.center()[0],
        before.center()[0] - 24.0 / before.zoom(),
        1e-3,
        "fallback horizontal wheel pans x",
    );

    // Native drag still works with a failed controller.
    let before_drag = rt.state.camera.view_transform();
    rt.pointer_move(480.0, 320.0);
    rt.pointer_down(480.0, 320.0);
    rt.pointer_move(520.0, 350.0);
    rt.pointer_up(520.0, 350.0);
    rt.frame(1.0 / 60.0);
    let after_drag = rt.state.camera.view_transform();
    assert_close(
        after_drag.center()[0],
        before_drag.center()[0] - 40.0 / before_drag.zoom(),
        1e-3,
        "fallback native drag pans x",
    );
    assert_close(
        after_drag.center()[1],
        before_drag.center()[1] - 30.0 / before_drag.zoom(),
        1e-3,
        "fallback native drag pans y",
    );
    assert_close(
        store.load().center_x,
        after_drag.center()[0],
        1e-3,
        "drag persisted",
    );

    // Native magnify still works with a failed controller.
    let cursor = [300.0, 420.0];
    let before = rt.state.camera.view_transform();
    rt.magnify_event(
        MagnifyEvent::new(0.25)
            .at(cursor[0], cursor[1])
            .phase(GesturePhase::Began),
    );
    rt.magnify_event(
        MagnifyEvent::new(0.0)
            .at(cursor[0], cursor[1])
            .phase(GesturePhase::Ended),
    );
    rt.frame(1.0 / 60.0);
    assert_zoom_anchor(
        &rt,
        before,
        cursor,
        before.zoom() * 1.25,
        "fallback native magnify",
    );

    // Zoom clamps still apply in fallback.
    for _ in 0..16 {
        rt.wheel_event(WheelEvent::new(0.0, 1.0e9).at(cursor[0], cursor[1]));
        rt.frame(1.0 / 60.0);
    }
    assert_eq!(rt.state.camera.zoom(), MAX_ZOOM);
    for _ in 0..16 {
        rt.wheel_event(WheelEvent::new(0.0, -1.0e9).at(cursor[0], cursor[1]));
        rt.frame(1.0 / 60.0);
    }
    assert_eq!(rt.state.camera.zoom(), MIN_ZOOM);
    assert_native_empty_view(&rt, "fallback after input");
    assert!(rt.state.workspace.error().is_some());
}

#[test]
fn default_controller_and_native_fallback_wheel_behavior_parity() {
    let controller_temp = TempDir::new("wheel-parity-controller");
    let controller_paths = controller_temp.paths();
    write_config(&controller_paths.config, "{}\n");
    let controller_state = State::with_paths(controller_paths.clone());

    let fallback_temp = TempDir::new("wheel-parity-fallback");
    let fallback_paths = fallback_temp.paths();
    write_config(&fallback_paths.config, "{}\n");
    let mut fallback_state = State::with_paths(fallback_paths.clone());
    install_controller(
        &mut fallback_state,
        "module.exports = { render() { const = ; } };",
    );
    assert!(!fallback_state.workspace.is_live());

    let mut controller = runtime(controller_state, 960.0, 640.0);
    let mut fallback = runtime(fallback_state, 960.0, 640.0);
    controller.frame(0.0);
    fallback.frame(0.0);
    let controller_calls_before = controller.state.workspace.vm_calls();
    assert_eq!(fallback.state.workspace.vm_calls(), 0);

    let cursor = [640.0, 220.0];
    let start_zoom = controller.state.camera.zoom();
    let start_center = controller.state.camera.center();
    let expected_in = start_zoom * wheel_factor(40.0);

    // Plain vertical wheel zoom in/out: same exponential factor, anchor, and center both ways.
    wheel_parity_step(
        &mut controller,
        &mut fallback,
        || WheelEvent::new(0.0, 40.0).at(cursor[0], cursor[1]),
        "plain wheel zoom in",
    );
    assert_close(
        controller.state.camera.zoom(),
        expected_in,
        1e-4,
        "controller exponential zoom in",
    );
    assert_close(
        fallback.state.camera.zoom(),
        expected_in,
        1e-4,
        "fallback exponential zoom in",
    );
    assert!(
        controller.state.workspace.vm_calls() > controller_calls_before,
        "normal runtime routes wheel through the live controller"
    );

    wheel_parity_step(
        &mut controller,
        &mut fallback,
        || WheelEvent::new(0.0, -40.0).at(cursor[0], cursor[1]),
        "plain wheel zoom out",
    );
    assert_close(
        controller.state.camera.zoom(),
        start_zoom,
        1e-4,
        "controller zoom returns",
    );
    assert_close(
        fallback.state.camera.zoom(),
        start_zoom,
        1e-4,
        "fallback zoom returns",
    );
    assert_close(
        controller.state.camera.center()[0],
        start_center[0],
        1e-3,
        "controller center x returns",
    );
    assert_close(
        controller.state.camera.center()[1],
        start_center[1],
        1e-3,
        "controller center y returns",
    );

    // Ctrl/Cmd plain vertical wheel follows the same zoom branch.
    wheel_parity_step(
        &mut controller,
        &mut fallback,
        || {
            WheelEvent::new(0.0, 40.0)
                .at(cursor[0], cursor[1])
                .mods(Mods::CMD)
        },
        "cmd-wheel zoom",
    );

    // Modifier, touch/precise, and horizontal-dominant pan rules match.
    wheel_parity_step(
        &mut controller,
        &mut fallback,
        || {
            WheelEvent::new(0.0, -30.0)
                .at(480.0, 320.0)
                .mods(Mods::SHIFT)
        },
        "shift-wheel pan",
    );
    wheel_parity_step(
        &mut controller,
        &mut fallback,
        || WheelEvent::new(0.0, 20.0).at(480.0, 320.0).mods(Mods::ALT),
        "alt-wheel pan",
    );
    wheel_parity_step(
        &mut controller,
        &mut fallback,
        || {
            WheelEvent::new(10.0, -20.0)
                .at(480.0, 320.0)
                .mods(Mods::CMD)
                .touch(true)
        },
        "touch-wheel pan",
    );
    wheel_parity_step(
        &mut controller,
        &mut fallback,
        || WheelEvent::new(12.0, -8.0).at(480.0, 320.0).precise(true),
        "precise-wheel pan",
    );
    wheel_parity_step(
        &mut controller,
        &mut fallback,
        || WheelEvent::new(24.0, -10.0).at(480.0, 320.0),
        "horizontal-wheel pan",
    );

    // Extreme deltas saturate factor and camera clamps identically on both paths.
    wheel_parity_step(
        &mut controller,
        &mut fallback,
        || WheelEvent::new(0.0, 1.0e9).at(cursor[0], cursor[1]),
        "huge zoom-in clamp",
    );
    assert_eq!(controller.state.camera.zoom(), MAX_ZOOM);
    assert_eq!(fallback.state.camera.zoom(), MAX_ZOOM);
    wheel_parity_step(
        &mut controller,
        &mut fallback,
        || WheelEvent::new(0.0, -1.0e9).at(cursor[0], cursor[1]),
        "huge zoom-out first step",
    );
    wheel_parity_step(
        &mut controller,
        &mut fallback,
        || WheelEvent::new(0.0, -1.0e9).at(cursor[0], cursor[1]),
        "huge zoom-out clamp to min",
    );
    assert_eq!(controller.state.camera.zoom(), MIN_ZOOM);
    assert_eq!(fallback.state.camera.zoom(), MIN_ZOOM);

    // Non-finite deltas are ignored on both paths.
    let before_controller = controller.state.camera.view_transform();
    let before_fallback = fallback.state.camera.view_transform();
    controller.wheel_event(WheelEvent::new(0.0, f32::NAN).at(cursor[0], cursor[1]));
    fallback.wheel_event(WheelEvent::new(0.0, f32::NAN).at(cursor[0], cursor[1]));
    controller.frame(1.0 / 60.0);
    fallback.frame(1.0 / 60.0);
    assert_eq!(
        controller.state.camera.view_transform(),
        before_controller,
        "controller ignores non-finite wheel dy"
    );
    assert_eq!(
        fallback.state.camera.view_transform(),
        before_fallback,
        "fallback ignores non-finite wheel dy"
    );
    assert_camera_parity(&controller, &fallback, "non-finite wheel");

    let controller_saved = ViewStore::new(controller_paths.state.clone()).load();
    let fallback_saved = ViewStore::new(fallback_paths.state.clone()).load();
    assert_close(
        controller_saved.zoom,
        fallback_saved.zoom,
        1e-5,
        "persisted zoom parity",
    );
    assert_close(
        controller_saved.center_x,
        fallback_saved.center_x,
        1e-3,
        "persisted center x parity",
    );
    assert_close(
        controller_saved.center_y,
        fallback_saved.center_y,
        1e-3,
        "persisted center y parity",
    );
    assert_native_empty_view(&controller, "parity controller");
    assert_native_empty_view(&fallback, "parity fallback");
}

#[test]
fn controller_listener_throw_before_action_logs_and_falls_back_to_native_wheel() {
    let temp = TempDir::new("workspace-listener-throw");
    let paths = temp.paths();
    write_config(&paths.config, "{}\n");
    let mut state = State::with_paths(paths.clone());
    install_controller(
        &mut state,
        r#"
const input = require("@app/input");
input.events.Connect(() => {
  throw new Error("controller listener boom");
});
module.exports = {};
"#,
    );
    assert!(state.workspace.is_live());
    assert!(state.workspace.error().is_none());
    let mut rt = runtime(state, 960.0, 640.0);
    rt.frame(0.0);
    assert_native_empty_view(&rt, "listener throw");

    let store = ViewStore::new(paths.state.clone());
    let cursor = [640.0, 220.0];
    let before = rt.state.camera.view_transform();
    rt.wheel_event(WheelEvent::new(0.0, 40.0).at(cursor[0], cursor[1]));
    rt.frame(1.0 / 60.0);
    assert_zoom_anchor(
        &rt,
        before,
        cursor,
        before.zoom() * wheel_factor(40.0),
        "listener throw falls back to native zoom",
    );
    assert!(
        rt.state
            .logs()
            .iter()
            .any(|line| line.contains("controller listener boom")),
        "listener exception must be logged, not swallowed: {:?}",
        rt.state.logs()
    );
    assert_close(
        store.load().zoom,
        rt.state.camera.zoom(),
        1e-4,
        "fallback wheel persisted",
    );
    assert_eq!(rt.state.workspace.vm_calls() > 0, true);
    assert_native_empty_view(&rt, "listener throw after wheel");
}

#[test]
fn controller_listener_that_logs_error_and_returns_applies_wheel_once() {
    let temp = TempDir::new("workspace-listener-log-error");
    let paths = temp.paths();
    write_config(&paths.config, "{}\n");
    let mut state = State::with_paths(paths.clone());
    install_controller(
        &mut state,
        r#"
const input = require("@app/input");
const camera = require("@app/camera");
input.events.Connect((event) => {
  if (event.mods.shift) {
    camera.panBy(event.dx, event.dy);
  } else {
    camera.zoomAt(event.x, event.y, 1.5);
  }
  console.error("controller logged recoverable error");
});
module.exports = {};
"#,
    );
    assert!(state.workspace.is_live());
    let mut rt = runtime(state, 960.0, 640.0);
    rt.frame(0.0);
    let store = ViewStore::new(paths.state.clone());

    // Logging an error from a normally returning listener must not make dispatch look
    // unhandled or trigger the native fallback on top of the listener's own zoom.
    let cursor = [640.0, 220.0];
    let before = rt.state.camera.view_transform();
    rt.wheel_event(WheelEvent::new(0.0, 40.0).at(cursor[0], cursor[1]));
    rt.frame(1.0 / 60.0);
    assert_zoom_anchor(
        &rt,
        before,
        cursor,
        before.zoom() * 1.5,
        "listener zoom applies exactly once despite error log",
    );
    assert!(
        rt.state
            .logs()
            .iter()
            .any(|line| line.contains("controller logged recoverable error")),
        "listener error-level log must be forwarded: {:?}",
        rt.state.logs()
    );
    assert_close(
        store.load().zoom,
        rt.state.camera.zoom(),
        1e-4,
        "single listener zoom persisted",
    );

    // The same applies to a panning listener: no fallback pan is added on top.
    let before = rt.state.camera.view_transform();
    rt.wheel_event(
        WheelEvent::new(0.0, -20.0)
            .at(480.0, 320.0)
            .mods(Mods::SHIFT),
    );
    rt.frame(1.0 / 60.0);
    let after = rt.state.camera.view_transform();
    assert_eq!(after.zoom(), before.zoom(), "listener pan keeps zoom");
    assert_close(
        after.center()[1],
        before.center()[1] + 20.0 / before.zoom(),
        1e-3,
        "listener pan applies exactly once despite error log",
    );
    assert!(
        rt.state
            .logs()
            .iter()
            .filter(|line| line.contains("controller logged recoverable error"))
            .count()
            >= 2,
        "each error-level listener log is forwarded: {:?}",
        rt.state.logs()
    );
    assert_native_empty_view(&rt, "listener error log");
}

#[test]
fn controller_listener_that_mutates_camera_then_throws_does_not_double_apply_fallback() {
    let temp = TempDir::new("workspace-listener-throw-after-action");
    let paths = temp.paths();
    write_config(&paths.config, "{}\n");
    let mut state = State::with_paths(paths.clone());
    install_controller(
        &mut state,
        r#"
const input = require("@app/input");
const camera = require("@app/camera");
input.events.Connect((event) => {
  camera.zoomAt(event.x, event.y, 1.5);
  throw new Error("listener failed after zoom");
});
module.exports = {};
"#,
    );
    assert!(state.workspace.is_live());
    let mut rt = runtime(state, 960.0, 640.0);
    rt.frame(0.0);
    let store = ViewStore::new(paths.state.clone());

    // The listener changes the camera before throwing. Dispatch fails (fire returns false),
    // but the camera pose already changed, so the native fallback must not apply a second zoom.
    let cursor = [640.0, 220.0];
    let before = rt.state.camera.view_transform();
    rt.wheel_event(WheelEvent::new(0.0, 40.0).at(cursor[0], cursor[1]));
    rt.frame(1.0 / 60.0);
    assert_zoom_anchor(
        &rt,
        before,
        cursor,
        before.zoom() * 1.5,
        "camera command before listener throw applies at most once",
    );
    assert!(
        rt.state
            .logs()
            .iter()
            .any(|line| line.contains("listener failed after zoom")),
        "listener exception must be logged: {:?}",
        rt.state.logs()
    );
    assert_close(
        store.load().zoom,
        rt.state.camera.zoom(),
        1e-4,
        "single post-mutation zoom persisted",
    );
    assert_native_empty_view(&rt, "listener throw after action");
}

#[test]
fn content_units_do_not_receive_app_input_capability() {
    let temp = TempDir::new("content-no-input-cap");
    let tool = temp.path().join("tool");
    fs::create_dir_all(&tool).unwrap();
    fs::write(
        tool.join("init.js"),
        r#"
const input = require("@app/input");
const ui = require("@rune/ui");
module.exports = {
  render() {
    return ui.box({ key: "probe.world", w: 1, h: 1 }, []);
  },
  events() { return typeof input.events.Connect; },
};
"#,
    )
    .unwrap();
    let paths = paths_with_tool(&temp, tool);
    write_config(&paths.config, "{}\n");
    let state = State::with_paths(paths);
    assert!(
        state.workspace.is_live(),
        "controller still receives @app/input"
    );
    let content = state.world.content().expect("mounted content");
    assert!(
        content.error().is_some(),
        "content VM must not be granted @app/input"
    );
    assert!(
        state.logs().iter().any(|line| line.contains("@app/input")),
        "content failure should mention the unavailable module: {:?}",
        state.logs()
    );
    let mut rt = runtime(state, 960.0, 640.0);
    rt.frame(0.0);
    assert!(rt.presented("js-error").is_some());
    assert!(
        rt.presented(CONTENT_KEY).is_some(),
        "mounted content layer holds the error card"
    );
    for key in [VIEWPORT_KEY, BACKGROUND_KEY, GRID_KEY] {
        assert!(
            rt.presented(key).is_some(),
            "native layer {key} remains present"
        );
    }
    assert!(
        rt.elements().iter().any(|element| element
            .text
            .as_deref()
            .is_some_and(|text| text.contains("Stopped drawing"))),
        "content error card is shown instead of content"
    );
}

#[test]
fn controller_config_listener_enters_vm_only_when_connected() {
    let temp = TempDir::new("workspace-config-listener");
    let paths = temp.paths();
    write_config(&paths.config, "{\"n\":1}\n");
    let mut state = State::with_paths(paths.clone());
    install_controller(
        &mut state,
        r#"
const config = require("@app/config");
config.changed.Connect((next) => {
  console.log("controller-config:" + next.n);
});
module.exports = {};
"#,
    );
    let mut rt = runtime(state, 960.0, 640.0);
    rt.frame(0.0);
    let calls = rt.state.workspace.vm_calls();
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.state.workspace.vm_calls(),
        calls,
        "unchanged config does not enter controller"
    );

    write_config(&paths.config, "{\"n\":2}\n");
    rt.frame(1.0 / 60.0);
    assert!(
        rt.state
            .logs()
            .iter()
            .any(|line| line == "controller-config:2"),
        "controller config listener receives valid config: {:?}",
        rt.state.logs()
    );
    assert!(
        rt.state.workspace.vm_calls() > calls,
        "connected config listener enters controller VM on valid config change"
    );
    let calls_after = rt.state.workspace.vm_calls();
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.state.workspace.vm_calls(),
        calls_after,
        "unchanged config stays idle"
    );
}

#[test]
fn shutdown_flushes_pending_camera_state() {
    let temp = TempDir::new("workspace-shutdown-flush");
    let paths = temp.paths();
    write_config(&paths.config, "{}\n");
    let mut state = State::with_paths(paths.clone());
    assert!(state.workspace.is_live());
    assert!(state.camera.apply_magnify(0.25, [100.0, 120.0]));
    assert!(state.camera.has_pending_persist());
    assert!(!paths.state.exists(), "continuous input defers file writes");
    let zoom = state.camera.zoom();
    state.shutdown();
    assert!(!state.camera.has_pending_persist());
    let saved = ViewStore::new(paths.state.clone()).load();
    assert_close(
        saved.zoom,
        zoom,
        1e-4,
        "shutdown flush persists pending zoom",
    );
    assert_close(saved.zoom, 1.25, 1e-4, "shutdown persisted magnify result");
}

#[test]
fn disk_loaded_controller_hot_reloads_and_preserves_camera_and_view() {
    let temp = TempDir::new("workspace-disk-reload");
    let mut paths = temp.paths();
    write_config(&paths.config, "{}\n");
    let workspace_dir = temp.path().join("custom-workspace");
    write_workspace_source(&workspace_dir, &zoom_controller_source(2.0));
    paths.workspace = workspace_dir.clone();
    assert_ne!(
        workspace_dir,
        hippocompass_host::paths::repo_root()
            .join("scripts")
            .join("workspace")
    );

    let state = State::with_paths(paths.clone());
    assert!(state.workspace.is_live());
    assert!(!state.workspace.is_error());
    assert!(state.workspace.error().is_none());
    assert_eq!(
        state.workspace.source_dir(),
        Some(workspace_dir.as_path()),
        "controller loads from the configured workspace directory"
    );
    assert_eq!(state.workspace.reload_count(), 0);
    assert!(state.world.is_empty());
    assert!(state.world.content().is_none());

    let mut rt = runtime(state, 960.0, 640.0);
    rt.frame(0.0);
    assert_native_empty_view(&rt, "disk-loaded custom controller");

    let cursor = [640.0, 220.0];
    let before = rt.state.camera.view_transform();
    rt.wheel_event(WheelEvent::new(0.0, 40.0).at(cursor[0], cursor[1]));
    rt.frame(1.0 / 60.0);
    assert_zoom_anchor(
        &rt,
        before,
        cursor,
        before.zoom() * 2.0,
        "custom controller factor 2",
    );
    assert!(
        rt.state.workspace.vm_calls() > 0,
        "live custom controller handles wheel input"
    );
    let pose_before_reload = rt.state.camera.view_state();
    let transform_before_reload = rt.state.camera.view_transform();
    let saved_before_reload = ViewStore::new(paths.state.clone()).load();
    assert_ne!(
        pose_before_reload,
        ViewState::default(),
        "wheel input produced a non-default camera pose worth preserving"
    );

    // Unchanged source + config: scan/compare only, no VM entry, no reload.
    let calls_after_wheel = rt.state.workspace.vm_calls();
    let mut tx = Tx::default();
    assert!(
        !poll(&mut rt.state, 0.75, &mut tx),
        "unchanged workspace source and config poll false"
    );
    assert_eq!(
        rt.state.workspace.vm_calls(),
        calls_after_wheel,
        "unchanged source snapshot must not enter the controller VM"
    );
    assert_eq!(rt.state.workspace.reload_count(), 0);
    assert_eq!(rt.state.camera.view_state(), pose_before_reload);

    // Distinct source snapshot: live reload swaps VM/listener, keeps camera and view intact.
    fs::write(workspace_dir.join("init.js"), zoom_controller_source(3.0)).unwrap();
    let mut tx = Tx::default();
    assert!(
        poll(&mut rt.state, 1.0, &mut tx),
        "successful workspace source reload marks changed"
    );
    assert!(rt.state.workspace.is_live());
    assert!(!rt.state.workspace.is_error());
    assert!(rt.state.workspace.error().is_none());
    assert_eq!(rt.state.workspace.reload_count(), 1);
    assert!(
        rt.state
            .logs()
            .iter()
            .all(|line| !line.contains("workspace controller reload failed")),
        "successful reload logs no reload failure: {:?}",
        rt.state.logs()
    );
    assert_eq!(
        rt.state.camera.view_state(),
        pose_before_reload,
        "reload preserves camera pose"
    );
    assert_eq!(
        rt.state.camera.view_transform(),
        transform_before_reload,
        "reload preserves camera transform"
    );
    assert_eq!(
        ViewStore::new(paths.state.clone()).load(),
        saved_before_reload,
        "reload does not rewrite persisted camera state"
    );
    rt.frame(1.0 / 60.0);
    assert_native_empty_view(&rt, "after workspace controller reload");

    let before = rt.state.camera.view_transform();
    rt.wheel_event(WheelEvent::new(0.0, 40.0).at(cursor[0], cursor[1]));
    rt.frame(1.0 / 60.0);
    assert_zoom_anchor(
        &rt,
        before,
        cursor,
        before.zoom() * 3.0,
        "reloaded controller factor 3 replaces the old factor 2 listener",
    );

    let calls_after_reloaded_wheel = rt.state.workspace.vm_calls();
    let mut tx = Tx::default();
    assert!(
        !poll(&mut rt.state, 1.5, &mut tx),
        "unchanged reloaded source stays idle"
    );
    assert_eq!(rt.state.workspace.vm_calls(), calls_after_reloaded_wheel);
    assert_eq!(rt.state.workspace.reload_count(), 1);
    assert_eq!(rt.state.workspace.metrics().renders, 0);
}

#[test]
fn controller_reload_compile_error_keeps_old_policy_and_recovers() {
    let temp = TempDir::new("workspace-reload-error");
    let mut paths = temp.paths();
    write_config(&paths.config, "{}\n");
    let workspace_dir = temp.path().join("custom-workspace");
    write_workspace_source(&workspace_dir, &zoom_controller_source(2.0));
    paths.workspace = workspace_dir.clone();

    let state = State::with_paths(paths.clone());
    assert!(state.workspace.is_live());
    let mut rt = runtime(state, 960.0, 640.0);
    rt.frame(0.0);
    assert_native_empty_view(&rt, "initial live controller");

    let cursor = [640.0, 220.0];
    let before = rt.state.camera.view_transform();
    rt.wheel_event(WheelEvent::new(0.0, 40.0).at(cursor[0], cursor[1]));
    rt.frame(1.0 / 60.0);
    assert_zoom_anchor(&rt, before, cursor, before.zoom() * 2.0, "initial factor 2");

    let reload_prefix = format!(
        "hippocompass-host: workspace controller reload failed for {}: ",
        workspace_dir.display()
    );
    let failure_count = |state: &State| {
        state
            .logs()
            .iter()
            .filter(|line| line.starts_with(&reload_prefix))
            .count()
    };

    let pose_before_bad = rt.state.camera.view_state();
    fs::write(
        workspace_dir.join("init.js"),
        "module.exports = { render() { const = ; } };",
    )
    .unwrap();
    let mut tx = Tx::default();
    assert!(
        !poll(&mut rt.state, 1.0, &mut tx),
        "failed reload marks nothing changed"
    );
    assert!(
        rt.state.workspace.is_live(),
        "failed reload keeps the old VM live"
    );
    assert!(
        !rt.state.workspace.is_error(),
        "failed reload is not a startup error state"
    );
    assert!(rt.state.workspace.error().is_none());
    assert_eq!(rt.state.workspace.reload_count(), 0);
    assert_eq!(
        rt.state.camera.view_state(),
        pose_before_bad,
        "failed reload preserves camera pose"
    );
    assert_eq!(
        failure_count(&rt.state),
        1,
        "failed reload logs once: {:?}",
        rt.state.logs()
    );
    assert!(
        rt.state
            .logs()
            .iter()
            .any(|line| line.starts_with(&reload_prefix) && line.len() > reload_prefix.len()),
        "reload failure includes an error summary: {:?}",
        rt.state.logs()
    );

    // Old listener and policy remain active after the failed reload.
    let before = rt.state.camera.view_transform();
    rt.wheel_event(WheelEvent::new(0.0, 40.0).at(cursor[0], cursor[1]));
    rt.frame(1.0 / 60.0);
    assert_zoom_anchor(
        &rt,
        before,
        cursor,
        before.zoom() * 2.0,
        "old controller policy stays live after failed reload",
    );

    // Unchanged bad snapshot is not retried, re-logged, or VM-entered on idle polls.
    let calls = rt.state.workspace.vm_calls();
    let pose_while_bad = rt.state.camera.view_state();
    for step in 0..3 {
        let mut tx = Tx::default();
        assert!(
            !poll(&mut rt.state, 1.5 + f64::from(step), &mut tx),
            "unchanged bad source poll stays false"
        );
    }
    assert_eq!(
        rt.state.workspace.vm_calls(),
        calls,
        "unchanged bad snapshot must not enter the VM"
    );
    assert_eq!(rt.state.workspace.reload_count(), 0);
    assert_eq!(
        failure_count(&rt.state),
        1,
        "unchanged bad snapshot is not re-logged"
    );
    assert_eq!(rt.state.camera.view_state(), pose_while_bad);

    // Lower zoom so the recovered factor-3 step remains below MAX_ZOOM and exposes any
    // double application from leftover listeners.
    assert!(rt.state.camera.zoom_at_screen([480.0, 320.0], 0.5));
    let pose_before_recovery = rt.state.camera.view_state();
    assert_close(pose_before_recovery.zoom, 2.0, 1e-3, "pre-recovery zoom");

    fs::write(workspace_dir.join("init.js"), zoom_controller_source(3.0)).unwrap();
    let mut tx = Tx::default();
    assert!(
        poll(&mut rt.state, 3.0, &mut tx),
        "distinct fixed source snapshot recovers live"
    );
    assert!(rt.state.workspace.is_live());
    assert!(!rt.state.workspace.is_error());
    assert!(rt.state.workspace.error().is_none());
    assert_eq!(rt.state.workspace.reload_count(), 1);
    assert_eq!(
        failure_count(&rt.state),
        1,
        "successful recovery adds no reload failure"
    );
    assert_eq!(
        rt.state.camera.view_state(),
        pose_before_recovery,
        "recovery preserves camera pose"
    );

    let before = rt.state.camera.view_transform();
    rt.wheel_event(WheelEvent::new(0.0, 40.0).at(cursor[0], cursor[1]));
    rt.frame(1.0 / 60.0);
    assert_zoom_anchor(
        &rt,
        before,
        cursor,
        before.zoom() * 3.0,
        "recovered controller uses the new factor 3 listener",
    );
    assert_native_empty_view(&rt, "after reload recovery");
}

#[test]
fn missing_workspace_directory_falls_back_then_recovers_from_disk() {
    let temp = TempDir::new("workspace-missing-dir");
    let mut paths = temp.paths();
    write_config(&paths.config, "{}\n");
    let workspace_dir = temp.path().join("missing-workspace");
    paths.workspace = workspace_dir.clone();
    assert!(!workspace_dir.exists());

    let state = State::with_paths(paths.clone());
    assert!(!state.workspace.is_live());
    assert!(state.workspace.is_error());
    assert!(state.workspace.error().is_some());
    assert_eq!(state.workspace.source_dir(), Some(workspace_dir.as_path()));
    assert_eq!(state.workspace.reload_count(), 0);
    assert_eq!(state.workspace.sources(), Sources::new());
    assert!(state.world.is_empty());
    assert!(state.world.content().is_none());
    let dir_prefix = format!(
        "hippocompass-host: could not read workspace controller directory {}: ",
        workspace_dir.display()
    );
    let logs = state.logs();
    assert_eq!(
        logs.iter()
            .filter(|line| line.starts_with(&dir_prefix))
            .count(),
        1,
        "missing directory error logs once: {logs:?}"
    );
    assert_eq!(
        logs.iter()
            .filter(|line| line.contains("workspace controller failed to start"))
            .count(),
        1,
        "missing directory follows the startup failure path: {logs:?}"
    );

    let mut rt = runtime(state, 960.0, 640.0);
    rt.frame(0.0);
    assert_native_empty_view(&rt, "missing workspace controller");
    let store = ViewStore::new(paths.state.clone());
    let cursor = [640.0, 220.0];
    let before = rt.state.camera.view_transform();
    rt.wheel_event(WheelEvent::new(0.0, 40.0).at(cursor[0], cursor[1]));
    rt.frame(1.0 / 60.0);
    assert_zoom_anchor(
        &rt,
        before,
        cursor,
        before.zoom() * wheel_factor(40.0),
        "native fallback zoom with missing controller",
    );
    assert_eq!(
        rt.state.workspace.vm_calls(),
        0,
        "failed startup enters no controller VM"
    );
    assert_close(
        store.load().zoom,
        rt.state.camera.zoom(),
        1e-4,
        "fallback zoom persisted",
    );

    // Unreadable directory during polling logs once per distinct message and stays fallback.
    for step in 0..3 {
        let mut tx = Tx::default();
        assert!(!poll(&mut rt.state, 1.0 + f64::from(step), &mut tx));
    }
    let logs = rt.state.logs();
    assert_eq!(
        logs.iter()
            .filter(|line| line.starts_with(&dir_prefix))
            .count(),
        1,
        "unreadable directory error is not re-logged every poll: {logs:?}"
    );
    assert_eq!(rt.state.workspace.vm_calls(), 0);

    let pose_before_recovery = rt.state.camera.view_state();
    let transform_before_recovery = rt.state.camera.view_transform();
    let saved_before_recovery = store.load();

    write_workspace_source(&workspace_dir, &zoom_controller_source(2.0));
    let mut tx = Tx::default();
    assert!(
        poll(&mut rt.state, 2.0, &mut tx),
        "creating a valid workspace directory recovers live"
    );
    assert!(rt.state.workspace.is_live());
    assert!(!rt.state.workspace.is_error());
    assert!(rt.state.workspace.error().is_none());
    assert_eq!(rt.state.workspace.reload_count(), 1);
    assert_eq!(
        rt.state.camera.view_state(),
        pose_before_recovery,
        "recovery preserves camera pose"
    );
    assert_eq!(
        rt.state.camera.view_transform(),
        transform_before_recovery,
        "recovery preserves camera transform"
    );
    assert_eq!(
        store.load(),
        saved_before_recovery,
        "recovery does not rewrite camera state"
    );
    let logs = rt.state.logs();
    assert_eq!(
        logs.iter()
            .filter(|line| line.contains("workspace controller failed to start"))
            .count(),
        1,
        "recovery adds no new startup failure log: {logs:?}"
    );
    rt.frame(1.0 / 60.0);
    assert_native_empty_view(&rt, "after disk controller recovery");

    let before = rt.state.camera.view_transform();
    rt.wheel_event(WheelEvent::new(0.0, 40.0).at(cursor[0], cursor[1]));
    rt.frame(1.0 / 60.0);
    assert_zoom_anchor(
        &rt,
        before,
        cursor,
        before.zoom() * 2.0,
        "recovered controller policy applies once with no fallback double-apply",
    );
    assert!(
        rt.state.workspace.vm_calls() > 0,
        "recovered controller handles wheel input"
    );

    // The directory scan error was cleared when readable again: a later unreadable scan logs
    // anew and keeps the live VM/policy intact.
    fs::remove_dir_all(&workspace_dir).unwrap();
    let mut tx = Tx::default();
    assert!(!poll(&mut rt.state, 3.0, &mut tx));
    let logs = rt.state.logs();
    assert_eq!(
        logs.iter()
            .filter(|line| line.starts_with(&dir_prefix))
            .count(),
        2,
        "directory error logs again after becoming unreadable following recovery: {logs:?}"
    );
    assert!(rt.state.workspace.is_live());
    assert!(rt.state.workspace.error().is_none());
    let before = rt.state.camera.view_transform();
    rt.wheel_event(WheelEvent::new(0.0, 40.0).at(cursor[0], cursor[1]));
    rt.frame(1.0 / 60.0);
    assert_zoom_anchor(
        &rt,
        before,
        cursor,
        before.zoom() * 2.0,
        "old VM policy remains live while the directory is unreadable",
    );
}

#[test]
fn disk_controller_invalid_source_at_start_falls_back_then_recovers() {
    let temp = TempDir::new("workspace-disk-start-error");
    let mut paths = temp.paths();
    write_config(&paths.config, "{}\n");
    let workspace_dir = temp.path().join("broken-workspace");
    fs::create_dir_all(&workspace_dir).unwrap();
    let init = workspace_dir.join("init.js");
    fs::write(&init, "module.exports = { render() { const = ; } };").unwrap();
    paths.workspace = workspace_dir.clone();

    let state = State::with_paths(paths.clone());
    assert!(!state.workspace.is_live());
    assert!(state.workspace.is_error());
    assert!(state.workspace.error().is_some());
    assert_eq!(state.workspace.reload_count(), 0);
    let logs = state.logs();
    assert_eq!(
        logs.iter()
            .filter(|line| line.contains("workspace controller failed to start"))
            .count(),
        1,
        "invalid startup source logs once: {logs:?}"
    );
    assert!(
        !logs
            .iter()
            .any(|line| line.contains("could not read workspace controller directory")),
        "readable invalid directory logs no directory error: {logs:?}"
    );

    let mut rt = runtime(state, 960.0, 640.0);
    rt.frame(0.0);
    assert_native_empty_view(&rt, "invalid workspace source at startup");
    let store = ViewStore::new(paths.state.clone());
    let cursor = [640.0, 220.0];
    let before = rt.state.camera.view_transform();
    rt.wheel_event(WheelEvent::new(0.0, 40.0).at(cursor[0], cursor[1]));
    rt.frame(1.0 / 60.0);
    assert_zoom_anchor(
        &rt,
        before,
        cursor,
        before.zoom() * wheel_factor(40.0),
        "native fallback with startup compile failure",
    );
    assert_eq!(rt.state.workspace.vm_calls(), 0);
    assert_close(
        store.load().zoom,
        rt.state.camera.zoom(),
        1e-4,
        "fallback zoom persisted",
    );

    let pose_before_recovery = rt.state.camera.view_state();
    let calls = rt.state.workspace.vm_calls();
    for step in 0..2 {
        let mut tx = Tx::default();
        assert!(!poll(&mut rt.state, 1.0 + f64::from(step), &mut tx));
    }
    assert_eq!(rt.state.workspace.vm_calls(), calls);
    assert_eq!(rt.state.camera.view_state(), pose_before_recovery);

    fs::write(&init, zoom_controller_source(3.0)).unwrap();
    let mut tx = Tx::default();
    assert!(
        poll(&mut rt.state, 2.0, &mut tx),
        "fixed source recovers from startup compile failure"
    );
    assert!(rt.state.workspace.is_live());
    assert!(!rt.state.workspace.is_error());
    assert!(rt.state.workspace.error().is_none());
    assert_eq!(rt.state.workspace.reload_count(), 1);
    assert_eq!(
        rt.state.camera.view_state(),
        pose_before_recovery,
        "recovery preserves camera pose"
    );
    rt.frame(1.0 / 60.0);
    assert_native_empty_view(&rt, "after startup failure recovery");

    let before = rt.state.camera.view_transform();
    rt.wheel_event(WheelEvent::new(0.0, 40.0).at(cursor[0], cursor[1]));
    rt.frame(1.0 / 60.0);
    assert_zoom_anchor(
        &rt,
        before,
        cursor,
        before.zoom() * 3.0,
        "recovered controller applies factor 3 once with no fallback double-apply",
    );
}
