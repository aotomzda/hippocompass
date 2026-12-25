mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::{TempDir, assert_close, wheel_factor};
use hippocompass_host::camera::ViewStore;
use hippocompass_host::input_hooks::{
    HOOK_MANIFEST_FILE, HookManifest, INPUT_ENVELOPE_SCHEMA, interpret_hook_result,
};
use hippocompass_host::paths::{Paths, parse_hooks_arg};
use hippocompass_host::view::{BACKGROUND_KEY, GRID_KEY, VIEWPORT_KEY};
use hippocompass_host::{State, poll, view};
use rune::{Env, GesturePhase, Mods, Runtime, WheelEvent};
use rune_psychoscript::Data;
use serde_json::{Value, json};

fn write_config(path: &Path, text: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("create config dir");
    }
    fs::write(path, text).expect("write config");
}

fn hooks_paths(temp: &TempDir, root: PathBuf) -> Paths {
    let mut paths = temp.paths();
    paths.hooks = Some(root);
    paths
}

fn manifest_json(id: &str, priority: i64, points: &[&str]) -> String {
    json!({
        "schema_version": 1,
        "id": id,
        "priority": priority,
        "points": points,
    })
    .to_string()
}

fn write_hook_unit(root: &Path, dir_name: &str, manifest: &str, source: &str) -> PathBuf {
    let dir = root.join(dir_name);
    fs::create_dir_all(&dir).expect("create hook dir");
    fs::write(dir.join(HOOK_MANIFEST_FILE), manifest).expect("write hook manifest");
    fs::write(dir.join("init.js"), source).expect("write hook source");
    dir
}

fn runtime(state: State, width: f32, height: f32) -> Runtime<State> {
    let mut rt = Runtime::new(state, view, (width, height), Env::new(true, 1.0));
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

fn json_logs(state: &State, prefix: &str) -> Vec<Value> {
    state
        .logs()
        .iter()
        .filter_map(|line| line.strip_prefix(prefix))
        .map(|rest| {
            serde_json::from_str(rest)
                .unwrap_or_else(|error| panic!("invalid JSON log {rest:?}: {error}"))
        })
        .collect()
}

fn order_logs(state: &State) -> Vec<String> {
    state
        .logs()
        .into_iter()
        .filter(|line| line.starts_with("order:"))
        .collect()
}

fn assert_native_layers(rt: &Runtime<State>, label: &str) {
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
        elements
            .iter()
            .all(|element| element.text.is_none() && element.label.is_none() && !element.focusable),
        "{label}: hook units must never add text/labels/focusable controls"
    );
}

fn assert_json_close(value: &Value, expected: f32, tolerance: f32, label: &str) {
    let actual = value
        .as_f64()
        .unwrap_or_else(|| panic!("{label}: expected number, got {value:?}"))
        as f32;
    assert!(
        (actual - expected).abs() <= tolerance,
        "{label}: expected {expected} +/- {tolerance}, got {actual}"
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

#[test]
fn hooks_paths_defaults_resolution_and_cli_parsing() {
    let root = Path::new("/tmp/hippocompass-hooks-root");
    let defaults = Paths::for_root(root);
    assert_eq!(defaults.hooks, None, "no hooks are mounted by default");
    assert_eq!(defaults.tool, None);
    assert_eq!(defaults.config, root.join("config.json"));
    assert_eq!(
        defaults.state,
        root.join("state").join("workspace-view.json")
    );

    // Compatibility resolve keeps hooks None; resolve_with_hooks sets it.
    let resolved = Paths::resolve(
        root,
        Some(PathBuf::from("/tmp/config.json")),
        Some(PathBuf::from("/tmp/view.json")),
        Some(PathBuf::from("/tmp/tool")),
    );
    assert_eq!(resolved.config, PathBuf::from("/tmp/config.json"));
    assert_eq!(resolved.state, PathBuf::from("/tmp/view.json"));
    assert_eq!(resolved.tool, Some(PathBuf::from("/tmp/tool")));
    assert_eq!(resolved.hooks, None);

    let with_hooks = Paths::resolve_with_hooks(
        root,
        None,
        None,
        Some(PathBuf::from("/tmp/tool")),
        Some(PathBuf::from("/tmp/hooks")),
    );
    assert_eq!(with_hooks.tool, Some(PathBuf::from("/tmp/tool")));
    assert_eq!(with_hooks.hooks, Some(PathBuf::from("/tmp/hooks")));
    assert_eq!(with_hooks.config, root.join("config.json"));

    // --hooks DIR and --hooks=DIR parse; empty values are ignored.
    assert_eq!(
        parse_hooks_arg(&["--hooks".to_owned(), "/tmp/hooks-a".to_owned()]),
        Some(PathBuf::from("/tmp/hooks-a"))
    );
    assert_eq!(
        parse_hooks_arg(&["--other".to_owned(), "--hooks=/tmp/hooks-b".to_owned()]),
        Some(PathBuf::from("/tmp/hooks-b"))
    );
    assert_eq!(parse_hooks_arg(&["--hooks".to_owned()]), None);
    assert_eq!(parse_hooks_arg(&["--hooks=".to_owned()]), None);
    assert_eq!(
        parse_hooks_arg(&["--hooks".to_owned(), String::new()]),
        None
    );
    assert_eq!(
        parse_hooks_arg(&[
            "--hooks".to_owned(),
            "/tmp/hooks-c".to_owned(),
            "--hooks=/tmp/hooks-d".to_owned(),
        ]),
        Some(PathBuf::from("/tmp/hooks-d")),
        "the last explicit hooks value wins"
    );

    // CLI --tool and --hooks coexist and explicit CLI values win over env values; no process
    // environment is mutated by this parallel test.
    let paths = Paths::from_env_at_and_args(
        root,
        &[
            "--tool".to_owned(),
            "/tmp/cli-tool".to_owned(),
            "--hooks=/tmp/cli-hooks".to_owned(),
            "--tree".to_owned(),
            "/tmp/tree.json".to_owned(),
        ],
    );
    assert_eq!(paths.tool, Some(PathBuf::from("/tmp/cli-tool")));
    assert_eq!(paths.hooks, Some(PathBuf::from("/tmp/cli-hooks")));
    assert_eq!(paths.config, root.join("config.json"));
    assert_eq!(paths.state, root.join("state").join("workspace-view.json"));
    assert_eq!(
        parse_hooks_arg(&[
            "--tool".to_owned(),
            "/tmp/tool".to_owned(),
            "--hooks".to_owned(),
            "/tmp/hooks with space".to_owned(),
        ]),
        Some(PathBuf::from("/tmp/hooks with space"))
    );
}

#[test]
fn hook_manifest_validation_is_strict_and_result_interpretation_is_explicit() {
    let good = HookManifest::parse(
        &json!({
            "schema_version": 1,
            "id": "wheel-shake",
            "priority": -5,
            "points": ["wheel"],
        })
        .to_string(),
    )
    .expect("valid manifest");
    assert_eq!(good.schema_version, 1);
    assert_eq!(good.id, "wheel-shake");
    assert_eq!(good.priority, -5);
    assert_eq!(good.points, vec!["wheel".to_owned()]);
    assert!(good.handles_point("wheel"));
    assert!(!good.handles_point("other"));

    let invalid_manifests = [
        "not json",
        "[]",
        "{}",
        r#"{"schema_version":2,"id":"a","priority":1,"points":["wheel"]}"#,
        r#"{"schema_version":"1","id":"a","priority":1,"points":["wheel"]}"#,
        r#"{"schema_version":true,"id":"a","priority":1,"points":["wheel"]}"#,
        r#"{"schema_version":1.5,"id":"a","priority":1,"points":["wheel"]}"#,
        r#"{"schema_version":1,"id":"","priority":1,"points":["wheel"]}"#,
        r#"{"schema_version":1,"id":5,"priority":1,"points":["wheel"]}"#,
        r#"{"schema_version":1,"id":"a","priority":1.5,"points":["wheel"]}"#,
        r#"{"schema_version":1,"id":"a","priority":true,"points":["wheel"]}"#,
        r#"{"schema_version":1,"id":"a","priority":"1","points":["wheel"]}"#,
        r#"{"schema_version":1,"id":"a","points":["wheel"]}"#,
        r#"{"schema_version":1,"id":"a","priority":1,"points":[]}"#,
        r#"{"schema_version":1,"id":"a","priority":1,"points":"wheel"}"#,
        r#"{"schema_version":1,"id":"a","priority":1,"points":[1]}"#,
        r#"{"schema_version":1,"id":"a","priority":1,"points":["other"]}"#,
        r#"{"schema_version":1,"id":"a","priority":1,"points":[""]}"#,
        r#"{"schema_version":1,"id":"a","priority":1,"points":["wheel","wheel"]}"#,
        r#"{"schema_version":1,"id":"a","priority":1,"points":["wheel","other"]}"#,
    ];
    for bad in invalid_manifests {
        assert!(
            HookManifest::parse(bad).is_err(),
            "manifest must be rejected: {bad}"
        );
    }

    // Explicit result interpretation.
    assert_eq!(interpret_hook_result(&Data::Nil), Ok(false));
    assert_eq!(interpret_hook_result(&Data::Bool(false)), Ok(false));
    assert_eq!(interpret_hook_result(&Data::Bool(true)), Ok(true));
    assert_eq!(interpret_hook_result(&Data::Integer(0)), Ok(false));
    assert_eq!(interpret_hook_result(&Data::Integer(-2)), Ok(true));
    assert_eq!(interpret_hook_result(&Data::Number(0.0)), Ok(false));
    assert_eq!(interpret_hook_result(&Data::Number(0.5)), Ok(true));
    assert!(interpret_hook_result(&Data::Number(f64::NAN)).is_err());
    assert!(interpret_hook_result(&Data::Number(f64::INFINITY)).is_err());
    assert_eq!(
        interpret_hook_result(&Data::String(String::new())),
        Ok(false)
    );
    assert_eq!(
        interpret_hook_result(&Data::String("yes".to_owned())),
        Ok(true)
    );
    assert_eq!(interpret_hook_result(&Data::List(Vec::new())), Ok(true));
    let mut without_handled = std::collections::BTreeMap::new();
    without_handled.insert("other".to_owned(), Data::Bool(false));
    assert_eq!(interpret_hook_result(&Data::Map(without_handled)), Ok(true));
    let mut handled_true = std::collections::BTreeMap::new();
    handled_true.insert("handled".to_owned(), Data::Bool(true));
    assert_eq!(interpret_hook_result(&Data::Map(handled_true)), Ok(true));
    let mut handled_false = std::collections::BTreeMap::new();
    handled_false.insert("handled".to_owned(), Data::Bool(false));
    assert_eq!(interpret_hook_result(&Data::Map(handled_false)), Ok(false));
    let mut handled_bad = std::collections::BTreeMap::new();
    handled_bad.insert("handled".to_owned(), Data::String("yes".to_owned()));
    assert!(interpret_hook_result(&Data::Map(handled_bad)).is_err());
    assert!(interpret_hook_result(&Data::Bytes(vec![1, 2])).is_err());
}

#[test]
fn no_hooks_root_creates_no_hook_vm_scans_nothing_and_keeps_native_default() {
    let temp = TempDir::new("no-hooks");
    let paths = temp.paths();
    assert_eq!(paths.hooks, None);
    write_config(&paths.config, "{}\n");
    let mut state = State::with_paths(paths.clone());
    assert!(state.input.hooks_root().is_none());
    assert_eq!(state.input.hook_count(), 0);
    assert!(state.input.hook_ids().is_empty());
    assert!(
        state.logs().is_empty(),
        "no hook VM logs: {:?}",
        state.logs()
    );

    let mut tx = rune::Tx::default();
    assert!(
        !state.input.poll_sources(),
        "None hooks root is a no-op false"
    );
    assert!(!state.input.poll(0.0, &mut tx));
    assert!(!state.poll(0.0, &mut tx));
    assert!(
        state.logs().is_empty(),
        "no hook scanning or VM creation: {:?}",
        state.logs()
    );

    let mut rt = runtime(state, 960.0, 640.0);
    rt.frame(0.0);
    assert_native_layers(&rt, "no hooks root");
    let cursor = [640.0, 220.0];
    let before = rt.state.camera.view_transform();
    rt.wheel_event(
        WheelEvent::new(0.0, 40.0)
            .at(cursor[0], cursor[1])
            .time(Some(1.0)),
    );
    rt.frame(1.0 / 60.0);
    assert_zoom_anchor(
        &rt,
        before,
        cursor,
        before.zoom() * wheel_factor(40.0),
        "native default wheel with no hooks root",
    );
    assert_eq!(rt.state.input.hook_count(), 0);
    assert!(
        rt.state.logs().is_empty(),
        "native wheel never logs: {:?}",
        rt.state.logs()
    );
    assert_native_layers(&rt, "after native wheel with no hooks");
}

#[test]
fn pass_through_hooks_receive_envelope_and_native_default_runs_once() {
    let temp = TempDir::new("pass-envelope");
    let root = temp.path().join("hooks");
    write_hook_unit(
        &root,
        "pass",
        &manifest_json("pass", 10, &["wheel"]),
        r#"
module.exports = {
  handleInput(event) {
    console.log("hook:env:" + JSON.stringify(event));
    if (event.sequence === 1) return false;
  },
};
"#,
    );
    let paths = hooks_paths(&temp, root);
    write_config(&paths.config, "{}\n");
    let state = State::with_paths(paths);
    assert_eq!(state.input.hook_count(), 1);
    assert!(
        state.logs().is_empty(),
        "initial pass hook has no logs: {:?}",
        state.logs()
    );
    let hook = state.input.hook("pass").expect("hook mounted");
    assert!(hook.is_live() && hook.is_dispatchable());
    assert_eq!(hook.reload_count(), 0);

    let mut rt = runtime(state, 960.0, 640.0);
    rt.frame(0.0);
    let cursor = [640.0, 220.0];
    let before = rt.state.camera.view_transform();
    let expected_visible = before.visible_world_rect(0.0);
    let mods = Mods {
        ctrl: true,
        cmd: true,
        logo: true,
        ..Mods::NONE
    };
    rt.wheel_event(
        WheelEvent::new(0.0, 40.0)
            .at(cursor[0], cursor[1])
            .mods(mods)
            .ticks(Some(3.0))
            .ticks_x(Some(-2.0))
            .unrouted_dy(Some(40.0))
            .page(true)
            .time(Some(2.5)),
    );
    rt.frame(1.0 / 60.0);
    assert_zoom_anchor(
        &rt,
        before,
        cursor,
        before.zoom() * wheel_factor(40.0),
        "pass hook lets native default run once",
    );
    let envelopes = json_logs(&rt.state, "hook:env:");
    assert_eq!(envelopes.len(), 1, "one envelope per raw event");
    let envelope = &envelopes[0];
    assert_eq!(envelope["schema"], INPUT_ENVELOPE_SCHEMA);
    assert_eq!(envelope["point"], "wheel");
    assert_eq!(envelope["sequence"], 1);
    assert_json_close(
        &envelope["time_ms"],
        2500.0,
        1e-3,
        "time_ms from event.time",
    );
    let event = &envelope["event"];
    assert_eq!(event["kind"], "wheel");
    assert_json_close(&event["x"], cursor[0], 1e-4, "event.x");
    assert_json_close(&event["y"], cursor[1], 1e-4, "event.y");
    assert_json_close(&event["dx"], 0.0, 1e-4, "event.dx");
    assert_json_close(&event["dy"], 40.0, 1e-4, "event.dy");
    assert_eq!(event["mods"]["shift"], false);
    assert_eq!(event["mods"]["alt"], false);
    assert_eq!(event["mods"]["ctrl"], true);
    assert_eq!(event["mods"]["cmd"], true);
    assert_eq!(event["mods"]["logo"], true);
    assert_eq!(event["touch"], false);
    assert_eq!(event["precise"], false);
    assert_eq!(event["notch"], false);
    assert_json_close(&event["ticks"], 3.0, 1e-5, "event.ticks");
    assert_json_close(&event["ticks_x"], -2.0, 1e-5, "event.ticks_x");
    assert_json_close(&event["unrouted_dy"], 40.0, 1e-5, "event.unrouted_dy");
    assert_eq!(event["page"], true);
    assert_eq!(event["phase"], "moved");
    assert_eq!(event["cancelled"], false);
    assert_eq!(event["momentum"], false);
    let context = &envelope["context"];
    assert_json_close(&context["viewport"]["width"], 960.0, 1e-3, "viewport width");
    assert_json_close(
        &context["viewport"]["height"],
        640.0,
        1e-3,
        "viewport height",
    );
    assert_json_close(&context["camera"]["centerX"], 0.0, 1e-4, "camera centerX");
    assert_json_close(&context["camera"]["centerY"], 0.0, 1e-4, "camera centerY");
    assert_json_close(&context["camera"]["zoom"], 1.0, 1e-4, "camera zoom");
    assert_json_close(
        &context["visibleWorld"]["x"],
        expected_visible.x,
        1e-3,
        "visible x",
    );
    assert_json_close(
        &context["visibleWorld"]["y"],
        expected_visible.y,
        1e-3,
        "visible y",
    );
    assert_json_close(
        &context["visibleWorld"]["w"],
        expected_visible.width,
        1e-3,
        "visible w",
    );
    assert_json_close(
        &context["visibleWorld"]["h"],
        expected_visible.height,
        1e-3,
        "visible h",
    );

    // Native default persisted the handled zoom and the view stays three native layers.
    let store = ViewStore::new(temp.path().join("state/workspace-view.json"));
    assert_close(
        store.load().zoom,
        rt.state.camera.zoom(),
        1e-4,
        "native zoom persisted",
    );
    assert!(!rt.state.camera.has_pending_persist());
    assert_native_layers(&rt, "pass hook mounted");

    // A second event returning undefined still passes through; an earlier explicit time is
    // clamped to the last emitted time so time_ms stays non-decreasing.
    let zoom_before_second = rt.state.camera.zoom();
    rt.wheel_event(
        WheelEvent::new(0.0, 40.0)
            .at(cursor[0], cursor[1])
            .time(Some(1.0)),
    );
    rt.frame(1.0 / 60.0);
    assert_close(
        rt.state.camera.zoom(),
        zoom_before_second * wheel_factor(40.0),
        1e-4,
        "undefined pass hook lets native default run",
    );
    let envelopes = json_logs(&rt.state, "hook:env:");
    assert_eq!(envelopes.len(), 2);
    assert_eq!(envelopes[1]["sequence"], 2);
    assert_eq!(
        envelopes[1]["time_ms"].as_f64().unwrap(),
        2500.0,
        "time_ms clamps to last emitted instead of moving backwards"
    );
    // Optional raw wheel fields serialize as null when absent; page defaults false.
    let second_event = &envelopes[1]["event"];
    for key in ["ticks", "ticks_x", "unrouted_dy"] {
        assert!(
            second_event
                .get(key)
                .is_some_and(serde_json::Value::is_null),
            "absent optional raw field {key} must be present as null: {second_event:?}"
        );
    }
    assert_eq!(second_event["page"], false);

    // Config change into a hook with no config.changed listener does not enter its VM.
    let hook = rt.state.input.hook("pass").expect("hook still mounted");
    let calls_before = hook.vm_calls();
    write_config(&rt.state.paths.config, "{\"probe\":1}\n");
    rt.frame(0.25);
    assert_eq!(
        rt.state.config()["probe"],
        json!(1),
        "watch-cadence config scan must apply the new snapshot"
    );
    assert_eq!(
        rt.state.input.hook("pass").unwrap().vm_calls(),
        calls_before,
        "config change with no listener must not enter the hook VM"
    );
    assert_eq!(json_logs(&rt.state, "hook:env:").len(), 2);

    // A phased ended event flushes and keeps the native layers.
    let zoom_before_end = rt.state.camera.zoom();
    rt.wheel_event(
        WheelEvent::new(0.0, 10.0)
            .at(cursor[0], cursor[1])
            .phase(GesturePhase::Began)
            .time(Some(2.6)),
    );
    rt.wheel_event(
        WheelEvent::new(0.0, 10.0)
            .at(cursor[0], cursor[1])
            .phase(GesturePhase::Moved)
            .time(Some(2.7)),
    );
    rt.wheel_event(
        WheelEvent::new(0.0, 0.0)
            .at(cursor[0], cursor[1])
            .phase(GesturePhase::Ended)
            .time(Some(2.8)),
    );
    rt.frame(1.0 / 60.0);
    assert_close(
        rt.state.camera.zoom(),
        zoom_before_end * wheel_factor(10.0).powi(2),
        1e-4,
        "phased wheel events still hit native default",
    );
    assert!(!rt.state.camera.has_pending_persist());
    let envelopes = json_logs(&rt.state, "hook:env:");
    assert_eq!(envelopes.len(), 5, "every raw wheel event gets an envelope");
    let phases: Vec<&str> = envelopes[2..]
        .iter()
        .map(|value| value["event"]["phase"].as_str().unwrap())
        .collect();
    assert_eq!(phases, vec!["began", "moved", "ended"]);
}

#[test]
fn envelope_context_is_immutable_snapshot_across_hooks() {
    let temp = TempDir::new("immutable-context");
    let root = temp.path().join("hooks");
    write_hook_unit(
        &root,
        "first",
        &manifest_json("first", 1, &["wheel"]),
        r#"
const camera = require("@app/camera");
module.exports = {
  handleInput(event) {
    camera.zoomAt(event.event.x, event.event.y, 2.0);
    return false;
  },
};
"#,
    );
    write_hook_unit(
        &root,
        "second",
        &manifest_json("second", 2, &["wheel"]),
        r#"
module.exports = {
  handleInput(event) {
    console.log("hook:second:" + JSON.stringify(event.context));
    return false;
  },
};
"#,
    );
    let paths = hooks_paths(&temp, root);
    write_config(&paths.config, "{}\n");
    let state = State::with_paths(paths);
    let mut rt = runtime(state, 960.0, 640.0);
    rt.frame(0.0);
    let cursor = [480.0, 320.0];
    rt.wheel_event(
        WheelEvent::new(0.0, 40.0)
            .at(cursor[0], cursor[1])
            .time(Some(1.0)),
    );
    rt.frame(1.0 / 60.0);

    // First hook passes (but mutates zoom), second sees the pre-event immutable snapshot, and
    // the native default still runs once after both pass hooks.
    let contexts = json_logs(&rt.state, "hook:second:");
    assert_eq!(contexts.len(), 1);
    assert_json_close(&contexts[0]["camera"]["zoom"], 1.0, 1e-4, "snapshot zoom");
    assert_json_close(
        &contexts[0]["camera"]["centerX"],
        0.0,
        1e-4,
        "snapshot centerX",
    );
    assert_close(
        rt.state.camera.zoom(),
        2.0 * wheel_factor(40.0),
        1e-4,
        "first pass mutation plus native default",
    );
}

#[test]
fn handled_hook_mutates_camera_directly_skips_native_default_and_coalesces_persistence() {
    let temp = TempDir::new("handled-hook");
    let root = temp.path().join("hooks");
    write_hook_unit(
        &root,
        "handler",
        &manifest_json("handler", 1, &["wheel"]),
        r#"
const camera = require("@app/camera");
module.exports = {
  handleInput(event) {
    camera.zoomAt(event.event.x, event.event.y, 2.0);
    if (event.sequence === 1) return true;
    return { handled: true };
  },
};
"#,
    );
    let paths = hooks_paths(&temp, root.clone());
    write_config(&paths.config, "{}\n");
    let store = ViewStore::new(paths.state.clone());
    let state = State::with_paths(paths.clone());
    let mut rt = runtime(state, 960.0, 640.0);
    rt.frame(0.0);
    assert_native_layers(&rt, "handled hook mounted");

    let cursor = [640.0, 220.0];
    let before = rt.state.camera.view_transform();
    rt.wheel_event(
        WheelEvent::new(0.0, 40.0)
            .at(cursor[0], cursor[1])
            .time(Some(1.0)),
    );
    rt.frame(1.0 / 60.0);
    assert_zoom_anchor(
        &rt,
        before,
        cursor,
        2.0,
        "handled hook zoomAt(2) is applied instead of the native default factor",
    );
    assert_ne!(
        rt.state.camera.zoom(),
        wheel_factor(40.0),
        "native default must be skipped when a hook handles"
    );
    assert_close(
        store.load().zoom,
        2.0,
        1e-4,
        "handled camera change persisted",
    );
    assert!(!rt.state.camera.has_pending_persist());

    // Returning { handled: true } also handles and skips the default.
    assert!(rt.state.camera.focus_point([0.0, 0.0], Some(1.0)));
    rt.frame(1.0 / 60.0);
    let before = rt.state.camera.view_transform();
    rt.wheel_event(
        WheelEvent::new(0.0, 40.0)
            .at(cursor[0], cursor[1])
            .time(Some(1.2)),
    );
    rt.frame(1.0 / 60.0);
    assert_zoom_anchor(
        &rt,
        before,
        cursor,
        2.0,
        "handled object result skips default",
    );

    // Direct dispatch runs inside a continuous-input scope: memory changes immediately while
    // persistence stays coalesced/pending until flush.
    let baseline = fs::read_to_string(&paths.state).expect("view state file");
    let zoom_before = rt.state.camera.zoom();
    let mut event = WheelEvent::new(0.0, 40.0).at(cursor[0], cursor[1]);
    event.time = Some(2.0);
    assert!(rt.state.input.dispatch_wheel(&rt.state.camera, &event));
    assert_close(
        rt.state.camera.zoom(),
        zoom_before * 2.0,
        1e-4,
        "direct handled zoom",
    );
    assert!(rt.state.camera.has_pending_persist());
    assert_eq!(
        fs::read_to_string(&paths.state).expect("view state file"),
        baseline,
        "continuous-input scope defers persistence until flush"
    );
    assert!(rt.state.camera.flush());
    assert!(!rt.state.camera.has_pending_persist());
    assert_close(
        store.load().zoom,
        zoom_before * 2.0,
        1e-4,
        "flush persisted zoom",
    );

    // Several queued handled wheel events in one frame coalesce into one final persisted state.
    assert!(rt.state.camera.focus_point([0.0, 0.0], Some(1.0)));
    rt.frame(1.0 / 60.0);
    let before_frame_file = fs::read_to_string(&paths.state).expect("view state file");
    rt.wheel_event(
        WheelEvent::new(0.0, 10.0)
            .at(cursor[0], cursor[1])
            .time(Some(3.0)),
    );
    rt.wheel_event(
        WheelEvent::new(0.0, 10.0)
            .at(cursor[0], cursor[1])
            .time(Some(3.1)),
    );
    assert_eq!(
        fs::read_to_string(&paths.state).expect("view state file"),
        before_frame_file,
        "queued wheel events must not write before the frame flush"
    );
    rt.frame(1.0 / 60.0);
    assert_close(
        rt.state.camera.zoom(),
        4.0,
        1e-4,
        "two handled zooms in one frame",
    );
    assert!(!rt.state.camera.has_pending_persist());
    assert_close(
        store.load().zoom,
        4.0,
        1e-4,
        "frame flush persisted final zoom",
    );
    assert_native_layers(&rt, "after handled input");

    // Ensure root path variable used for reload-free typo avoidance.
    assert_eq!(rt.state.paths.hooks.as_deref(), Some(root.as_path()));
}

#[test]
fn hooks_run_in_priority_then_id_order_first_handled_wins_and_pass_hooks_all_run() {
    let temp = TempDir::new("hook-order");
    let root = temp.path().join("hooks");
    write_hook_unit(
        &root,
        "dir-z-zeta",
        &manifest_json("zeta", 5, &["wheel"]),
        r#"
module.exports = {
  handleInput() {
    console.log("order:zeta");
    return false;
  },
};
"#,
    );
    write_hook_unit(
        &root,
        "dir-b",
        &manifest_json("beta", 10, &["wheel"]),
        r#"
module.exports = {
  handleInput(event) {
    console.log("order:beta");
    if (event.sequence === 1) return { handled: true };
    return false;
  },
};
"#,
    );
    write_hook_unit(
        &root,
        "dir-a",
        &manifest_json("alpha", 10, &["wheel"]),
        r#"
module.exports = {
  handleInput() {
    console.log("order:alpha");
    return false;
  },
};
"#,
    );
    write_hook_unit(
        &root,
        "dir-after",
        &manifest_json("after", 20, &["wheel"]),
        r#"
module.exports = {
  handleInput() {
    console.log("order:after");
    return false;
  },
};
"#,
    );
    let paths = hooks_paths(&temp, root);
    write_config(&paths.config, "{}\n");
    let state = State::with_paths(paths);
    assert_eq!(
        state.input.hook_ids(),
        vec!["zeta", "alpha", "beta", "after"],
        "hook ids are ordered by ascending priority then id"
    );
    let mut rt = runtime(state, 960.0, 640.0);
    rt.frame(0.0);
    assert_native_layers(&rt, "ordered hooks mounted");

    // Event 1: zeta passes, alpha (id tie-break before beta) passes, beta handles and stops
    // the chain; after is never called and the native default is skipped.
    rt.wheel_event(WheelEvent::new(0.0, 20.0).at(480.0, 320.0).time(Some(1.0)));
    rt.frame(1.0 / 60.0);
    assert_eq!(
        order_logs(&rt.state),
        vec!["order:zeta", "order:alpha", "order:beta"],
        "priority then id order; first handled short-circuits later hooks"
    );
    assert_eq!(
        rt.state.camera.zoom(),
        1.0,
        "handled event skipped native default"
    );

    // Event 2: every pass hook runs in order and the native default runs exactly once.
    rt.wheel_event(WheelEvent::new(0.0, 20.0).at(480.0, 320.0).time(Some(1.1)));
    rt.frame(1.0 / 60.0);
    assert_eq!(
        order_logs(&rt.state),
        vec![
            "order:zeta",
            "order:alpha",
            "order:beta",
            "order:zeta",
            "order:alpha",
            "order:beta",
            "order:after",
        ],
        "all pass hooks run in order; after runs only when beta passes"
    );
    assert_close(
        rt.state.camera.zoom(),
        wheel_factor(20.0),
        1e-4,
        "native default runs once after all pass hooks",
    );
}

#[test]
fn hook_error_after_mutation_consumes_event_skips_default_and_later_hooks() {
    let temp = TempDir::new("hook-error-mutation");
    let root = temp.path().join("hooks");
    write_hook_unit(
        &root,
        "boom",
        &manifest_json("boom", 1, &["wheel"]),
        r#"
const camera = require("@app/camera");
module.exports = {
  handleInput(event) {
    if (event.sequence === 1) {
      camera.zoomAt(event.event.x, event.event.y, 2.0);
      throw new Error("boom");
    }
    camera.panBy(50.0, 0.0);
    return { handled: true };
  },
};
"#,
    );
    write_hook_unit(
        &root,
        "later",
        &manifest_json("later", 2, &["wheel"]),
        r#"
module.exports = {
  handleInput() {
    console.log("later:ran");
    return true;
  },
};
"#,
    );
    let paths = hooks_paths(&temp, root);
    write_config(&paths.config, "{}\n");
    let store = ViewStore::new(paths.state.clone());
    let state = State::with_paths(paths);
    let mut rt = runtime(state, 960.0, 640.0);
    rt.frame(0.0);

    let cursor = [600.0, 240.0];
    let before = rt.state.camera.view_transform();
    rt.wheel_event(
        WheelEvent::new(0.0, 40.0)
            .at(cursor[0], cursor[1])
            .time(Some(1.0)),
    );
    rt.frame(1.0 / 60.0);

    // Camera mutation made before throwing remains (direct model, no rollback), the native
    // default does not run, later hooks are not invoked, and the event is consumed.
    assert_zoom_anchor(
        &rt,
        before,
        cursor,
        2.0,
        "mutation before throw remains without native default double-application",
    );
    assert_ne!(rt.state.camera.zoom(), wheel_factor(40.0));
    assert_eq!(
        log_count(&rt.state, "later:ran"),
        0,
        "later hook must not run"
    );
    let logs = rt.state.logs();
    let diagnostic = logs
        .iter()
        .find(|line| line.contains("input hook boom") && line.contains("handleInput error"))
        .unwrap_or_else(|| panic!("missing hook error diagnostic: {logs:?}"));
    assert!(
        diagnostic.contains("event 1:"),
        "diagnostic has sequence once: {diagnostic}"
    );
    assert!(
        !diagnostic.contains("(sequence"),
        "diagnostic does not duplicate the sequence: {diagnostic}"
    );
    assert!(
        diagnostic.contains("boom"),
        "diagnostic has reason: {diagnostic}"
    );
    assert!(
        diagnostic.contains("event consumed"),
        "diagnostic marks event consumed: {diagnostic}"
    );
    assert_eq!(
        log_count(&rt.state, "boom"),
        1,
        "duplicate Rune per-query error line is suppressed: {logs:?}"
    );
    assert_close(
        store.load().zoom,
        2.0,
        1e-4,
        "mutation before throw persisted after frame flush",
    );

    // The hook remains usable on later events: it now handles with a pan and still stops later.
    let center_before_second = rt.state.camera.center();
    rt.wheel_event(
        WheelEvent::new(0.0, 40.0)
            .at(cursor[0], cursor[1])
            .time(Some(2.0)),
    );
    rt.frame(1.0 / 60.0);
    assert_eq!(log_count(&rt.state, "later:ran"), 0);
    assert_close(
        rt.state.camera.center()[0],
        center_before_second[0] - 50.0 / 2.0,
        1e-3,
        "recovered hook pans from current zoom 2 center",
    );
    assert_close(
        rt.state.camera.center()[1],
        center_before_second[1],
        1e-3,
        "recovered hook pan leaves y unchanged",
    );
    assert_eq!(rt.state.camera.zoom(), 2.0);
    assert_native_layers(&rt, "after error-consuming hook");
}

#[test]
fn invalid_hook_results_consume_event_without_default_and_rate_limit_diagnostics() {
    let temp = TempDir::new("hook-invalid-result");
    let root = temp.path().join("hooks");
    write_hook_unit(
        &root,
        "invalid",
        &manifest_json("invalid", 1, &["wheel"]),
        r#"
module.exports = {
  handleInput(event) {
    if (event.sequence === 1) throw new Error("bad-one");
    if (event.sequence === 2) return { handled: "yes" };
    if (event.sequence === 3) return NaN;
    if (event.sequence === 4) return { handled: 1 };
    return false;
  },
};
"#,
    );
    let paths = hooks_paths(&temp, root);
    write_config(&paths.config, "{}\n");
    let state = State::with_paths(paths);
    let mut rt = runtime(state, 960.0, 640.0);
    rt.frame(0.0);
    let cursor = [500.0, 260.0];

    // Event 1 at t=0: throw, no camera mutation, no native default; one clear diagnostic.
    rt.wheel_event(
        WheelEvent::new(0.0, 40.0)
            .at(cursor[0], cursor[1])
            .time(Some(0.0)),
    );
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.state.camera.zoom(),
        1.0,
        "throwing hook consumed event without default"
    );
    assert_eq!(rt.state.camera.center(), [0.0, 0.0]);
    assert_eq!(
        log_count(&rt.state, "input hook invalid handleInput error"),
        1,
        "first error logs one diagnostic"
    );
    let logs = rt.state.logs();
    let first = logs
        .iter()
        .find(|line| line.contains("input hook invalid handleInput error"))
        .unwrap();
    assert!(first.contains("event 1"));
    assert!(first.contains("bad-one"));
    assert!(first.contains("event consumed"));
    assert_eq!(
        log_count(&rt.state, "bad-one"),
        1,
        "Rune duplicate query error line suppressed: {logs:?}"
    );

    // Events 2 and 3 within 1000ms: invalid handled type and non-finite number both consume the
    // event without default, and their diagnostics are suppressed/rate-limited.
    for time in [0.2, 0.5] {
        rt.wheel_event(
            WheelEvent::new(0.0, 40.0)
                .at(cursor[0], cursor[1])
                .time(Some(time)),
        );
        rt.frame(1.0 / 60.0);
        assert_eq!(
            rt.state.camera.zoom(),
            1.0,
            "invalid result consumed without default"
        );
        assert_eq!(rt.state.camera.center(), [0.0, 0.0]);
    }
    assert_eq!(
        log_count(&rt.state, "input hook invalid handleInput error"),
        1,
        "diagnostics are rate-limited within 1000ms of event time"
    );

    // Event 4 at t=1.6 logs again and includes the suppressed count (2 earlier errors).
    rt.wheel_event(
        WheelEvent::new(0.0, 40.0)
            .at(cursor[0], cursor[1])
            .time(Some(1.6)),
    );
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.camera.zoom(), 1.0);
    assert_eq!(
        log_count(&rt.state, "input hook invalid handleInput error"),
        2,
        "rate-limited diagnostic logs again after the interval"
    );
    let logs = rt.state.logs();
    let last = logs
        .iter()
        .rev()
        .find(|line| line.contains("input hook invalid handleInput error"))
        .unwrap();
    assert!(last.contains("event 4"));
    assert!(
        last.contains("object handled field must be a boolean"),
        "invalid reason included: {last}"
    );
    assert!(
        last.contains("suppressed 2"),
        "suppressed count included: {last}"
    );
    assert!(last.contains("event consumed"));

    // Event 5 at t=1.7 returns false: the hook is still usable and the native default runs.
    rt.wheel_event(
        WheelEvent::new(0.0, 40.0)
            .at(cursor[0], cursor[1])
            .time(Some(1.7)),
    );
    rt.frame(1.0 / 60.0);
    assert_close(
        rt.state.camera.zoom(),
        wheel_factor(40.0),
        1e-4,
        "pass-through after invalid errors reaches native default",
    );
    assert_native_layers(&rt, "after invalid results");
}

#[test]
fn stateful_hook_config_reload_last_good_and_removal_flow() {
    let temp = TempDir::new("stateful-hook");
    let root = temp.path().join("hooks");
    let hook_dir = write_hook_unit(
        &root,
        "sample",
        &manifest_json("sample", 1, &["wheel"]),
        r#"
const camera = require("@app/camera");
const config = require("@app/config");
let count = 0;
let fires = 0;
config.changed.Connect(() => { fires += 1; });
module.exports = {
  handleInput(event) {
    count += 1;
    const factor = (config.get() && typeof config.get().factor === "number") ? config.get().factor : 2;
    console.log("stateful:count=" + count + ":fires=" + fires + ":factor=" + factor + ":seq=" + event.sequence + ":time=" + event.time_ms);
    if (count === 1) return false;
    camera.zoomAt(event.event.x, event.event.y, factor);
    return { handled: true };
  },
};
"#,
    );
    let paths = hooks_paths(&temp, root.clone());
    write_config(&paths.config, "{\"factor\":1.25}\n");
    let store = ViewStore::new(paths.state.clone());
    let state = State::with_paths(paths.clone());
    let mut rt = runtime(state, 960.0, 640.0);
    rt.frame(0.0);
    let cursor = [520.0, 280.0];

    // Event 1: first event passes and the native default applies once; hook state starts at 1.
    rt.wheel_event(
        WheelEvent::new(0.0, 20.0)
            .at(cursor[0], cursor[1])
            .time(Some(0.5)),
    );
    rt.frame(1.0 / 60.0);
    let zoom_after_first = wheel_factor(20.0);
    assert_close(
        rt.state.camera.zoom(),
        zoom_after_first,
        1e-4,
        "first pass default",
    );
    assert!(
        rt.state
            .logs()
            .iter()
            .any(|line| line.starts_with("stateful:count=1:fires=0:factor=1.25:seq=1:time="))
    );
    assert_close(
        store.load().zoom,
        rt.state.camera.zoom(),
        1e-4,
        "first zoom persisted",
    );

    // Live config change fires config.changed into the listener (VM entry) and affects behavior.
    let calls_before_config = rt.state.input.hook("sample").unwrap().vm_calls();
    write_config(&paths.config, "{\"factor\":1.4}\n");
    rt.frame(0.25);
    assert!(
        rt.state.input.hook("sample").unwrap().vm_calls() > calls_before_config,
        "config.changed listener enters the hook VM"
    );

    // Event 2: state persists across events (count=2), live config factor 1.4 is used, and the
    // handled action bypasses the native default.
    let before_second = rt.state.camera.view_transform();
    rt.wheel_event(
        WheelEvent::new(0.0, 20.0)
            .at(cursor[0], cursor[1])
            .time(Some(1.0)),
    );
    rt.frame(1.0 / 60.0);
    assert_zoom_anchor(
        &rt,
        before_second,
        cursor,
        zoom_after_first * 1.4,
        "second event uses config factor and hook state",
    );
    assert!(
        rt.state
            .logs()
            .iter()
            .any(|line| line.starts_with("stateful:count=2:fires=1:factor=1.4:seq=2:time="))
    );

    // Valid source edit reloads live, resets module state (count restarts at 1), and keeps
    // sequence/time monotonic across the reload.
    let reloaded_source = r#"
const camera = require("@app/camera");
const config = require("@app/config");
let count = 0;
module.exports = {
  handleInput(event) {
    count += 1;
    const factor = (config.get() && typeof config.get().factor === "number") ? config.get().factor : 4;
    console.log("reloaded:count=" + count + ":factor=" + factor + ":seq=" + event.sequence + ":time=" + event.time_ms);
    camera.zoomAt(event.event.x, event.event.y, factor);
    return { handled: true };
  },
};
"#;
    fs::write(hook_dir.join("init.js"), reloaded_source).unwrap();
    rt.frame(0.25);
    {
        let hook = rt.state.input.hook("sample").unwrap();
        assert_eq!(hook.reload_count(), 1);
        assert_eq!(hook.metrics().reloads, 1);
        assert!(hook.is_live() && hook.is_dispatchable());
    }
    let before_third = rt.state.camera.view_transform();
    rt.wheel_event(
        WheelEvent::new(0.0, 20.0)
            .at(cursor[0], cursor[1])
            .time(Some(1.5)),
    );
    rt.frame(1.0 / 60.0);
    assert_zoom_anchor(
        &rt,
        before_third,
        cursor,
        before_third.zoom() * 1.4,
        "reloaded hook uses live behavior",
    );
    assert!(
        rt.state
            .logs()
            .iter()
            .any(|line| line.starts_with("reloaded:count=1:factor=1.4:seq=3:time="))
    );

    // Invalid compile edit logs the reload failure, keeps the old VM/state/policy live, and is
    // not retried or logged repeatedly on idle frames.
    fs::write(
        hook_dir.join("init.js"),
        "module.exports = { handleInput(event) { const = ; } };",
    )
    .unwrap();
    rt.frame(0.25);
    {
        let hook = rt.state.input.hook("sample").unwrap();
        assert_eq!(hook.reload_count(), 1, "failed reload is not counted");
        assert!(hook.error().is_none(), "old VM stays healthy");
        assert!(hook.is_live() && hook.is_dispatchable());
    }
    assert!(
        rt.state
            .logs()
            .iter()
            .any(|line| line.contains("input hook sample reload failed for"))
    );
    let log_len_after_bad_reload = rt.state.logs().len();
    for _ in 0..4 {
        rt.frame(0.25);
    }
    assert_eq!(
        rt.state.logs().len(),
        log_len_after_bad_reload,
        "unchanged bad snapshot must not retry or log repeatedly across watch scans"
    );
    // Old VM still has its module state (count was 1 after reloaded event -> next is 2) and works.
    let before_fourth = rt.state.camera.view_transform();
    rt.wheel_event(
        WheelEvent::new(0.0, 20.0)
            .at(cursor[0], cursor[1])
            .time(Some(2.0)),
    );
    rt.frame(1.0 / 60.0);
    assert_zoom_anchor(
        &rt,
        before_fourth,
        cursor,
        before_fourth.zoom() * 1.4,
        "old VM/state/policy stay live after failed reload",
    );
    assert!(
        rt.state
            .logs()
            .iter()
            .any(|line| line.starts_with("reloaded:count=2:factor=1.4:seq=4:time="))
    );

    // Fixed source recovers live, updates sequence/time continuity, and new behavior applies.
    let fixed_source = r#"
const camera = require("@app/camera");
let count = 0;
module.exports = {
  handleInput(event) {
    count += 1;
    console.log("fixed:count=" + count + ":seq=" + event.sequence + ":time=" + event.time_ms);
    if (event.event.dy > 0) {
      camera.zoomAt(event.event.x, event.event.y, 1.25);
      return true;
    }
    return false;
  },
};
"#;
    fs::write(hook_dir.join("init.js"), fixed_source).unwrap();
    rt.frame(0.25);
    {
        let hook = rt.state.input.hook("sample").unwrap();
        assert_eq!(hook.reload_count(), 2);
        assert!(hook.is_live() && hook.is_dispatchable());
    }
    let before_fifth = rt.state.camera.view_transform();
    rt.wheel_event(
        WheelEvent::new(0.0, 20.0)
            .at(cursor[0], cursor[1])
            .time(Some(2.5)),
    );
    rt.frame(1.0 / 60.0);
    assert_zoom_anchor(
        &rt,
        before_fifth,
        cursor,
        before_fifth.zoom() * 1.25,
        "fixed source behavior applies",
    );
    assert!(
        rt.state
            .logs()
            .iter()
            .any(|line| line.starts_with("fixed:count=1:seq=5:time="))
    );
    assert_close(
        store.load().zoom,
        rt.state.camera.zoom(),
        1e-4,
        "fixed zoom persisted",
    );

    // Removing the hook directory drops the unit and wheel input falls back to native default.
    assert_eq!(rt.state.input.hook_count(), 1);
    fs::remove_dir_all(&hook_dir).unwrap();
    rt.frame(0.25);
    assert_eq!(rt.state.input.hook_count(), 0);
    assert!(rt.state.input.hook("sample").is_none());
    let zoom_before_removed = rt.state.camera.zoom();
    rt.wheel_event(
        WheelEvent::new(0.0, 20.0)
            .at(cursor[0], cursor[1])
            .time(Some(3.0)),
    );
    rt.frame(1.0 / 60.0);
    assert_close(
        rt.state.camera.zoom(),
        zoom_before_removed * wheel_factor(20.0),
        1e-4,
        "after removing hook dir native default runs",
    );
    assert_native_layers(&rt, "after stateful hook flow");
}

#[test]
fn existing_unit_keeps_last_good_manifest_and_state_when_manifest_becomes_invalid() {
    let temp = TempDir::new("manifest-last-good");
    let root = temp.path().join("hooks");
    let hook_dir = write_hook_unit(
        &root,
        "keeper",
        &manifest_json("keeper", 1, &["wheel"]),
        r#"
const camera = require("@app/camera");
let count = 0;
module.exports = {
  handleInput(event) {
    count += 1;
    console.log("keeper:count=" + count);
    if (count === 1) return false;
    camera.zoomAt(event.event.x, event.event.y, 2.0);
    return true;
  },
};
"#,
    );
    let paths = hooks_paths(&temp, root);
    write_config(&paths.config, "{}\n");
    let state = State::with_paths(paths);
    let mut rt = runtime(state, 960.0, 640.0);
    rt.frame(0.0);
    let cursor = [480.0, 320.0];

    rt.wheel_event(
        WheelEvent::new(0.0, 20.0)
            .at(cursor[0], cursor[1])
            .time(Some(1.0)),
    );
    rt.frame(1.0 / 60.0);
    let zoom_after_pass = wheel_factor(20.0);
    assert_close(
        rt.state.camera.zoom(),
        zoom_after_pass,
        1e-4,
        "first pass default",
    );
    rt.wheel_event(
        WheelEvent::new(0.0, 20.0)
            .at(cursor[0], cursor[1])
            .time(Some(1.1)),
    );
    rt.frame(1.0 / 60.0);
    assert_close(
        rt.state.camera.zoom(),
        zoom_after_pass * 2.0,
        1e-4,
        "second event handled",
    );

    // Invalid manifest edit: log once, keep the mounted unit's last-good manifest and VM/state.
    fs::write(
        hook_dir.join(HOOK_MANIFEST_FILE),
        r#"{"schema_version":1,"id":"keeper","priority":"high","points":["wheel"]}"#,
    )
    .unwrap();
    rt.frame(0.25);
    assert_eq!(log_count(&rt.state, "input hook manifest error"), 1);
    assert_eq!(rt.state.input.hook_count(), 1);
    {
        let hook = rt.state.input.hook("keeper").unwrap();
        assert_eq!(hook.manifest().priority, 1, "last-good manifest kept");
        assert!(hook.is_live() && hook.is_dispatchable());
    }
    let log_len = rt.state.logs().len();
    for _ in 0..3 {
        rt.frame(0.25);
    }
    assert_eq!(
        rt.state.logs().len(),
        log_len,
        "invalid manifest logs once across watch scans"
    );
    assert_eq!(log_count(&rt.state, "input hook manifest error"), 1);
    let before_third = rt.state.camera.view_transform();
    rt.wheel_event(
        WheelEvent::new(0.0, 20.0)
            .at(cursor[0], cursor[1])
            .time(Some(1.2)),
    );
    rt.frame(1.0 / 60.0);
    assert_zoom_anchor(
        &rt,
        before_third,
        cursor,
        before_third.zoom() * 2.0,
        "old VM/state/policy stay live while manifest invalid",
    );
    assert!(rt.state.logs().iter().any(|line| line == "keeper:count=3"));

    // Valid manifest edit updates the manifest and reloads (hook.json is part of Sources);
    // module state resets and the new manifest is applied.
    fs::write(
        hook_dir.join(HOOK_MANIFEST_FILE),
        manifest_json("keeper", 7, &["wheel"]),
    )
    .unwrap();
    rt.frame(0.25);
    {
        let hook = rt.state.input.hook("keeper").unwrap();
        assert_eq!(hook.manifest().priority, 7);
        assert_eq!(hook.reload_count(), 1);
        assert!(hook.is_live() && hook.is_dispatchable());
    }
    let zoom_before_reset_event = rt.state.camera.zoom();
    rt.wheel_event(
        WheelEvent::new(0.0, 20.0)
            .at(cursor[0], cursor[1])
            .time(Some(1.3)),
    );
    rt.frame(1.0 / 60.0);
    assert!(
        rt.state.logs().iter().any(|line| line == "keeper:count=1"),
        "state reset after manifest-triggered reload: {:?}",
        rt.state.logs()
    );
    assert_close(
        rt.state.camera.zoom(),
        zoom_before_reset_event * wheel_factor(20.0),
        1e-4,
        "state reset after manifest-triggered reload passes again",
    );
}

#[test]
fn invalid_and_missing_manifests_are_logged_once_skipped_and_can_recover() {
    let temp = TempDir::new("invalid-manifests");
    let root = temp.path().join("hooks");
    // Missing hook.json.
    let missing_dir = root.join("missing");
    fs::create_dir_all(&missing_dir).unwrap();
    fs::write(missing_dir.join("init.js"), "module.exports = {};").unwrap();
    // Invalid JSON.
    write_hook_unit(&root, "badjson", "{ not json", "module.exports = {};");
    // Invalid schema/id/priority/points (points ["other"] includes no wheel point).
    write_hook_unit(
        &root,
        "badschema",
        r#"{"schema_version":2,"id":"badschema","priority":1,"points":["wheel"]}"#,
        "module.exports = { handleInput() { return true; } };",
    );
    write_hook_unit(
        &root,
        "emptyid",
        r#"{"schema_version":1,"id":"","priority":1,"points":["wheel"]}"#,
        "module.exports = { handleInput() { return true; } };",
    );
    write_hook_unit(
        &root,
        "badpriority",
        r#"{"schema_version":1,"id":"badpriority","priority":1.5,"points":["wheel"]}"#,
        "module.exports = { handleInput() { return true; } };",
    );
    write_hook_unit(
        &root,
        "badpoints",
        r#"{"schema_version":1,"id":"badpoints","priority":1,"points":["other"]}"#,
        "module.exports = { handleInput() { return true; } };",
    );
    write_hook_unit(
        &root,
        "good",
        &manifest_json("good", 10, &["wheel"]),
        "module.exports = { handleInput() { return false; } };",
    );
    let paths = hooks_paths(&temp, root.clone());
    write_config(&paths.config, "{}\n");
    let state = State::with_paths(paths);
    assert_eq!(
        state.input.hook_count(),
        1,
        "only valid good manifest mounts a unit"
    );
    assert_eq!(state.input.hook_ids(), vec!["good"]);
    assert_eq!(
        log_count(&state, "input hook manifest error"),
        6,
        "each invalid/missing manifest logs once: {:?}",
        state.logs()
    );
    for dir_name in [
        "missing",
        "badjson",
        "badschema",
        "emptyid",
        "badpriority",
        "badpoints",
    ] {
        assert!(
            state.logs().iter().any(|line| line.contains(dir_name)),
            "manifest error for {dir_name} logged: {:?}",
            state.logs()
        );
    }
    let mut rt = runtime(state, 960.0, 640.0);
    rt.frame(0.0);
    let log_len = rt.state.logs().len();
    for _ in 0..3 {
        rt.frame(0.25);
    }
    assert_eq!(
        rt.state.logs().len(),
        log_len,
        "invalid manifests log once across watch scans"
    );
    assert_eq!(rt.state.input.hook_count(), 1);
    assert_native_layers(&rt, "invalid manifests skipped");
    rt.wheel_event(WheelEvent::new(0.0, 20.0).at(480.0, 320.0).time(Some(1.0)));
    rt.frame(1.0 / 60.0);
    assert_close(
        rt.state.camera.zoom(),
        wheel_factor(20.0),
        1e-4,
        "non-wheel/invalid units are not invoked; native default runs",
    );

    // Fixing the previously invalid badpoints manifest mounts it and it takes effect; no new
    // manifest-error log is emitted for the fixed directory.
    write_hook_unit(
        &root,
        "badpoints",
        &manifest_json("fixed", 0, &["wheel"]),
        r#"
const camera = require("@app/camera");
module.exports = {
  handleInput(event) {
    camera.zoomAt(event.event.x, event.event.y, 2.0);
    return true;
  },
};
"#,
    );
    rt.frame(0.25);
    assert_eq!(rt.state.input.hook_count(), 2);
    assert_eq!(rt.state.input.hook_ids(), vec!["fixed", "good"]);
    assert_eq!(
        log_count(&rt.state, "input hook manifest error"),
        6,
        "fixed manifest does not log a new error"
    );
    assert!(rt.state.camera.focus_point([0.0, 0.0], Some(1.0)));
    rt.frame(1.0 / 60.0);
    rt.wheel_event(WheelEvent::new(0.0, 20.0).at(480.0, 320.0).time(Some(1.1)));
    rt.frame(1.0 / 60.0);
    assert_close(
        rt.state.camera.zoom(),
        2.0,
        1e-4,
        "recovered manifest unit handles",
    );
}

#[test]
fn missing_handler_and_initial_compile_failure_disable_dispatch_until_fixed() {
    let temp = TempDir::new("disabled-hooks");
    let root = temp.path().join("hooks");
    write_hook_unit(
        &root,
        "good",
        &manifest_json("good", 100, &["wheel"]),
        "module.exports = { handleInput() { return false; } };",
    );
    let nohandler_dir = write_hook_unit(
        &root,
        "nohandler",
        &manifest_json("nohandler", 1, &["wheel"]),
        "module.exports = { somethingElse() { return true; } };",
    );
    let compile_dir = write_hook_unit(
        &root,
        "compile",
        &manifest_json("compile", 2, &["wheel"]),
        "module.exports = { handleInput(event) { const = ; } };",
    );
    let paths = hooks_paths(&temp, root);
    write_config(&paths.config, "{}\n");
    let state = State::with_paths(paths);
    assert_eq!(state.input.hook_count(), 3);
    assert_eq!(
        log_count(&state, "input hook nohandler is missing handleInput export"),
        1
    );
    assert_eq!(
        log_count(&state, "input hook compile failed to start from"),
        1
    );
    {
        let nohandler = state.input.hook("nohandler").unwrap();
        assert!(nohandler.is_live());
        assert!(
            !nohandler.is_dispatchable(),
            "missing handler not dispatchable"
        );
        let compile = state.input.hook("compile").unwrap();
        assert!(!compile.is_live());
        assert!(!compile.is_dispatchable());
        assert!(compile.error().is_some());
    }
    let nohandler_calls_before = state.input.hook("nohandler").unwrap().vm_calls();
    let compile_calls_before = state.input.hook("compile").unwrap().vm_calls();
    let mut rt = runtime(state, 960.0, 640.0);
    rt.frame(0.0);
    assert_native_layers(&rt, "disabled hooks mounted");
    let log_len = rt.state.logs().len();
    for _ in 0..4 {
        rt.frame(0.25);
    }
    assert_eq!(
        rt.state.logs().len(),
        log_len,
        "disabled hooks log once across watch scans"
    );
    assert_eq!(
        rt.state.input.hook("nohandler").unwrap().vm_calls(),
        nohandler_calls_before,
        "idle unchanged polls do not enter a hook VM"
    );

    // Events skip both disabled units (no per-event VM query) and reach the native default.
    rt.wheel_event(WheelEvent::new(0.0, 20.0).at(480.0, 320.0).time(Some(1.0)));
    rt.frame(1.0 / 60.0);
    assert_close(
        rt.state.camera.zoom(),
        wheel_factor(20.0),
        1e-4,
        "disabled non-dispatchable units fall through to native default",
    );
    assert_eq!(
        rt.state.input.hook("nohandler").unwrap().vm_calls(),
        nohandler_calls_before,
        "missing-handler unit makes no per-event VM entry"
    );
    assert_eq!(
        rt.state.input.hook("compile").unwrap().vm_calls(),
        compile_calls_before,
        "compile-failed unit makes no per-event VM entry"
    );

    // Distinct source edit adds handleInput; reload recovers and the hook becomes dispatchable.
    fs::write(
        nohandler_dir.join("init.js"),
        r#"
const camera = require("@app/camera");
module.exports = {
  handleInput(event) {
    camera.zoomAt(event.event.x, event.event.y, 2.0);
    return true;
  },
};
"#,
    )
    .unwrap();
    rt.frame(0.25);
    {
        let nohandler = rt.state.input.hook("nohandler").unwrap();
        assert_eq!(nohandler.reload_count(), 1);
        assert!(nohandler.is_live() && nohandler.is_dispatchable());
    }
    let before = rt.state.camera.view_transform();
    rt.wheel_event(WheelEvent::new(0.0, 20.0).at(480.0, 320.0).time(Some(1.1)));
    rt.frame(1.0 / 60.0);
    assert_zoom_anchor(
        &rt,
        before,
        [480.0, 320.0],
        before.zoom() * 2.0,
        "fixed missing handler unit is dispatchable",
    );

    // Distinct source edit fixes compile failure; reload recovers live.
    fs::write(
        compile_dir.join("init.js"),
        r#"
module.exports = {
  handleInput(event) {
    console.log("compile:recovered:" + event.sequence);
    return false;
  },
};
"#,
    )
    .unwrap();
    rt.frame(0.25);
    {
        let compile = rt.state.input.hook("compile").unwrap();
        assert_eq!(compile.reload_count(), 1);
        assert!(compile.is_live() && compile.is_dispatchable());
        assert!(compile.error().is_none());
    }
    // Remove the nohandler unit so the recovered compile hook gets the event and passes to the
    // native default.
    fs::remove_dir_all(&nohandler_dir).unwrap();
    rt.frame(0.25);
    assert_eq!(rt.state.input.hook_count(), 2);
    assert!(rt.state.camera.focus_point([0.0, 0.0], Some(1.0)));
    rt.frame(1.0 / 60.0);
    rt.wheel_event(WheelEvent::new(0.0, 20.0).at(480.0, 320.0).time(Some(1.2)));
    rt.frame(1.0 / 60.0);
    assert_eq!(log_count(&rt.state, "compile:recovered:3"), 1);
    assert_close(
        rt.state.camera.zoom(),
        wheel_factor(20.0),
        1e-4,
        "compile-recovered hook passes to native default",
    );
}

#[test]
fn missing_or_unreadable_hooks_root_logs_once_keeps_old_units_live_and_rescans() {
    let temp = TempDir::new("hooks-root-errors");
    let root = temp.path().join("hooks");
    let paths = hooks_paths(&temp, root.clone());
    write_config(&paths.config, "{}\n");
    let state = State::with_paths(paths.clone());
    assert_eq!(state.input.hook_count(), 0);
    assert_eq!(
        log_count(&state, "could not read input hooks directory"),
        1,
        "missing hooks root logs once at startup: {:?}",
        state.logs()
    );
    assert!(!state.input.poll_sources());
    assert_eq!(log_count(&state, "could not read input hooks directory"), 1);

    let mut rt = runtime(state, 960.0, 640.0);
    rt.frame(0.0);
    assert_native_layers(&rt, "missing hooks root");
    rt.wheel_event(WheelEvent::new(0.0, 20.0).at(480.0, 320.0).time(Some(1.0)));
    rt.frame(1.0 / 60.0);
    assert_close(
        rt.state.camera.zoom(),
        wheel_factor(20.0),
        1e-4,
        "native default works with missing hooks root",
    );
    assert_eq!(
        log_count(&rt.state, "could not read input hooks directory"),
        1
    );

    // Readable again: clear the error and re-scan to mount a newly created unit.
    let hook_dir = write_hook_unit(
        &root,
        "late",
        &manifest_json("late", 1, &["wheel"]),
        r#"
const camera = require("@app/camera");
module.exports = {
  handleInput(event) {
    camera.zoomAt(event.event.x, event.event.y, 2.0);
    return true;
  },
};
"#,
    );
    rt.frame(0.25);
    assert_eq!(rt.state.input.hook_count(), 1);
    assert!(rt.state.input.hook("late").is_some());
    assert_eq!(
        log_count(&rt.state, "could not read input hooks directory"),
        1,
        "readable root clears the previous error without logging"
    );
    assert!(rt.state.camera.focus_point([0.0, 0.0], Some(1.0)));
    rt.frame(1.0 / 60.0);
    rt.wheel_event(WheelEvent::new(0.0, 20.0).at(480.0, 320.0).time(Some(1.1)));
    rt.frame(1.0 / 60.0);
    assert_close(
        rt.state.camera.zoom(),
        2.0,
        1e-4,
        "rescanned unit handles input",
    );

    // Make the root unreadable (missing) again: log once, keep old units live, and later
    // scanning returns without dropping the old unit.
    let backup = temp.path().join("hooks-backup");
    fs::rename(&root, &backup).unwrap();
    rt.frame(0.25);
    assert_eq!(
        log_count(&rt.state, "could not read input hooks directory"),
        2,
        "missing root after readability logs once again"
    );
    assert_eq!(rt.state.input.hook_count(), 1, "old units stay live");
    let log_len = rt.state.logs().len();
    rt.frame(0.25);
    rt.frame(0.25);
    assert_eq!(
        rt.state.logs().len(),
        log_len,
        "unreadable root logs once per error across watch scans"
    );
    assert!(rt.state.camera.focus_point([0.0, 0.0], Some(1.0)));
    rt.frame(1.0 / 60.0);
    rt.wheel_event(WheelEvent::new(0.0, 20.0).at(480.0, 320.0).time(Some(1.2)));
    rt.frame(1.0 / 60.0);
    assert_close(
        rt.state.camera.zoom(),
        2.0,
        1e-4,
        "old hook unit stays live when root is unreadable",
    );

    // Restore the root; error clears and the same unit remains mounted.
    fs::rename(&backup, &root).unwrap();
    rt.frame(0.25);
    assert_eq!(rt.state.input.hook_count(), 1);
    assert_eq!(
        log_count(&rt.state, "could not read input hooks directory"),
        2
    );
    assert!(
        rt.state.input.hook("late").is_some(),
        "late hook remains mounted"
    );
    let _ = hook_dir;
}

#[test]
fn duplicate_hook_ids_are_skipped_deterministically_and_recover_when_first_disappears() {
    let temp = TempDir::new("duplicate-hook-ids");
    let root = temp.path().join("hooks");
    write_hook_unit(
        &root,
        "a-dir",
        &manifest_json("same", 1, &["wheel"]),
        r#"
module.exports = {
  handleInput() {
    console.log("dup:a");
    return false;
  },
};
"#,
    );
    write_hook_unit(
        &root,
        "b-dir",
        &manifest_json("same", 1, &["wheel"]),
        r#"
const camera = require("@app/camera");
module.exports = {
  handleInput(event) {
    console.log("dup:b");
    camera.zoomAt(event.event.x, event.event.y, 2.0);
    return true;
  },
};
"#,
    );
    let paths = hooks_paths(&temp, root.clone());
    write_config(&paths.config, "{}\n");
    let state = State::with_paths(paths);
    assert_eq!(
        state.input.hook_count(),
        1,
        "only the first sorted dir mounts"
    );
    assert_eq!(state.input.hook_ids(), vec!["same"]);
    assert_eq!(log_count(&state, "duplicate input hook id"), 1);
    let logs = state.logs();
    let duplicate = logs
        .iter()
        .find(|line| line.contains("duplicate input hook id"))
        .unwrap();
    assert!(duplicate.contains("b-dir"));
    assert!(duplicate.contains("a-dir"));

    let mut rt = runtime(state, 960.0, 640.0);
    rt.frame(0.0);
    let log_len = rt.state.logs().len();
    for _ in 0..3 {
        rt.frame(0.25);
    }
    assert_eq!(
        rt.state.logs().len(),
        log_len,
        "duplicate id logs once across watch scans"
    );
    rt.wheel_event(WheelEvent::new(0.0, 20.0).at(480.0, 320.0).time(Some(1.0)));
    rt.frame(1.0 / 60.0);
    assert_eq!(log_count(&rt.state, "dup:a"), 1);
    assert_eq!(log_count(&rt.state, "dup:b"), 0);
    assert_close(
        rt.state.camera.zoom(),
        wheel_factor(20.0),
        1e-4,
        "winning first duplicate unit runs and passes",
    );

    // Remove the winner: the skipped directory recovers deterministically and mounts.
    fs::remove_dir_all(root.join("a-dir")).unwrap();
    rt.frame(0.25);
    assert_eq!(rt.state.input.hook_count(), 1);
    assert_eq!(log_count(&rt.state, "duplicate input hook id"), 1);
    assert!(rt.state.camera.focus_point([0.0, 0.0], Some(1.0)));
    rt.frame(1.0 / 60.0);
    rt.wheel_event(WheelEvent::new(0.0, 20.0).at(480.0, 320.0).time(Some(1.1)));
    rt.frame(1.0 / 60.0);
    assert_eq!(log_count(&rt.state, "dup:b"), 1);
    assert_close(
        rt.state.camera.zoom(),
        2.0,
        1e-4,
        "recovered duplicate unit handles",
    );

    // A newly appearing directory that sorts before the existing unit (same duplicate id) must
    // not displace the already-mounted unit; the new directory is skipped deterministically.
    write_hook_unit(
        &root,
        "0-new",
        &manifest_json("same", 1, &["wheel"]),
        r#"
module.exports = {
  handleInput() {
    console.log("dup:new");
    return true;
  },
};
"#,
    );
    rt.frame(0.25);
    assert_eq!(rt.state.input.hook_count(), 1, "existing unit keeps its id");
    assert_eq!(log_count(&rt.state, "duplicate input hook id"), 2);
    assert!(
        rt.state
            .logs()
            .iter()
            .any(|line| line.contains("duplicate input hook id") && line.contains("0-new"))
    );
    assert!(rt.state.camera.focus_point([0.0, 0.0], Some(1.0)));
    rt.frame(1.0 / 60.0);
    rt.wheel_event(WheelEvent::new(0.0, 20.0).at(480.0, 320.0).time(Some(1.2)));
    rt.frame(1.0 / 60.0);
    assert_eq!(log_count(&rt.state, "dup:new"), 0);
    assert_close(
        rt.state.camera.zoom(),
        2.0,
        1e-4,
        "existing unit still handles; new duplicate skipped",
    );
}

#[test]
fn hook_timers_are_polled_and_idle_polls_do_not_enter_vm() {
    let temp = TempDir::new("hook-timer");
    let root = temp.path().join("hooks");
    write_hook_unit(
        &root,
        "timer",
        &manifest_json("timer", 1, &["wheel"]),
        r#"
setTimeout(() => { console.log("hook:timer-fired"); }, 50);
module.exports = {
  handleInput() {
    return false;
  },
};
"#,
    );
    let paths = hooks_paths(&temp, root);
    write_config(&paths.config, "{}\n");
    let state = State::with_paths(paths);
    let calls_initial = state.input.hook("timer").unwrap().vm_calls();
    let mut tx = rune::Tx::default();
    assert!(!state.input.poll(0.0, &mut tx), "idle poll is unchanged");
    assert!(
        !state.input.poll_sources(),
        "unchanged sources poll is false"
    );
    assert_eq!(
        state.input.hook("timer").unwrap().vm_calls(),
        calls_initial,
        "idle poll and source scan do not enter the hook VM"
    );
    let mut rt = runtime(state, 960.0, 640.0);
    rt.frame(0.0);
    assert_eq!(log_count(&rt.state, "hook:timer-fired"), 0);
    let calls_before_due = rt.state.input.hook("timer").unwrap().vm_calls();
    rt.frame(0.02);
    assert_eq!(log_count(&rt.state, "hook:timer-fired"), 0);
    assert_eq!(
        rt.state.input.hook("timer").unwrap().vm_calls(),
        calls_before_due,
        "frame before timer due does not enter hook VM"
    );
    rt.frame(0.05);
    assert_eq!(
        log_count(&rt.state, "hook:timer-fired"),
        1,
        "due hook timer fires through InputPipeline::poll"
    );
    assert!(rt.state.input.hook("timer").unwrap().vm_calls() > calls_before_due);
}

#[test]
fn event_time_falls_back_to_frame_clock_is_non_decreasing_and_sanitizes_raw_fields() {
    let temp = TempDir::new("event-stamp");
    let root = temp.path().join("hooks");
    write_hook_unit(
        &root,
        "log",
        &manifest_json("log", 1, &["wheel"]),
        r#"
module.exports = {
  handleInput(event) {
    console.log("stamp:" + JSON.stringify(event));
    return false;
  },
};
"#,
    );
    let paths = hooks_paths(&temp, root);
    write_config(&paths.config, "{}\n");
    let state = State::with_paths(paths);
    let camera = std::rc::Rc::clone(&state.camera);
    let mut tx = rune::Tx::default();

    // No event.time: use the host frame clock updated by InputPipeline::poll(now, tx).
    assert!(!state.input.poll(2.5, &mut tx));
    assert!(
        state
            .input
            .dispatch_wheel(&camera, &WheelEvent::new(0.0, 20.0).at(480.0, 320.0))
    );
    let envelopes = json_logs(&state, "stamp:");
    assert_eq!(envelopes.len(), 1);
    assert_eq!(envelopes[0]["sequence"], 1);
    assert_json_close(
        &envelopes[0]["time_ms"],
        2500.0,
        1e-3,
        "frame clock fallback",
    );

    // Earlier explicit event.time is clamped to the last emitted time_ms.
    assert!(state.input.dispatch_wheel(
        &camera,
        &WheelEvent::new(0.0, 20.0).at(480.0, 320.0).time(Some(1.0))
    ));
    // Negative/non-finite event.time falls back to the frame clock and then clamps.
    assert!(state.input.dispatch_wheel(
        &camera,
        &WheelEvent::new(0.0, 20.0).at(480.0, 320.0).time(Some(-3.0))
    ));
    assert!(!state.input.poll(1.0, &mut tx));
    assert!(
        state.input.dispatch_wheel(
            &camera,
            &WheelEvent::new(0.0, 20.0)
                .at(480.0, 320.0)
                .time(Some(f64::NAN))
        )
    );
    let envelopes = json_logs(&state, "stamp:");
    assert_eq!(
        envelopes
            .iter()
            .map(|value| value["sequence"].as_u64().unwrap())
            .collect::<Vec<_>>(),
        vec![1, 2, 3, 4]
    );
    for envelope in &envelopes {
        assert_eq!(envelope["time_ms"].as_f64().unwrap(), 2500.0);
    }

    // Frame clock advancing past the last emitted time updates time_ms; non-finite raw event
    // numerics are sanitized to finite zeros in the envelope.
    assert!(!state.input.poll(4.0, &mut tx));
    state.input.dispatch_wheel(
        &camera,
        &WheelEvent::new(f32::NAN, f32::INFINITY)
            .at(f32::NAN, f32::NEG_INFINITY)
            .ticks(Some(f32::NAN))
            .ticks_x(Some(f32::INFINITY))
            .unrouted_dy(Some(f32::NEG_INFINITY))
            .page(false),
    );
    let envelopes = json_logs(&state, "stamp:");
    assert_eq!(envelopes.len(), 5);
    let last = &envelopes[4];
    assert_eq!(last["sequence"], 5);
    assert_eq!(last["time_ms"].as_f64().unwrap(), 4000.0);
    for key in ["x", "y", "dx", "dy"] {
        assert_eq!(
            last["event"][key].as_f64().unwrap(),
            0.0,
            "non-finite raw field {key} sanitized to finite 0"
        );
    }
    for key in ["ticks", "ticks_x", "unrouted_dy"] {
        assert!(
            last["event"][key].is_null(),
            "non-finite optional raw field {key} sanitized to null: {:?}",
            last["event"]
        );
    }
    assert_eq!(last["event"]["page"], false);
    for path in [
        &last["context"]["viewport"]["width"],
        &last["context"]["viewport"]["height"],
        &last["context"]["camera"]["zoom"],
        &last["context"]["visibleWorld"]["w"],
    ] {
        assert!(path.as_f64().is_some_and(f64::is_finite));
    }
}

#[test]
fn sequence_and_time_are_monotonic_across_no_hook_events_new_units_and_reloads() {
    let temp = TempDir::new("sequence-continuity");
    let root = temp.path().join("hooks");
    fs::create_dir_all(&root).unwrap();
    let paths = hooks_paths(&temp, root.clone());
    write_config(&paths.config, "{}\n");
    let state = State::with_paths(paths);
    assert_eq!(state.input.hook_count(), 0);
    let camera = std::rc::Rc::clone(&state.camera);
    let mut tx = rune::Tx::default();

    // Two raw wheel events with no active hooks still consume sequence numbers 1 and 2 (and
    // run native default with zero hook work).
    assert!(
        !state
            .input
            .dispatch_wheel(&camera, &WheelEvent::new(0.0, 0.0).time(Some(1.5)))
    );
    assert!(
        !state
            .input
            .dispatch_wheel(&camera, &WheelEvent::new(0.0, 0.0).time(Some(1.0)))
    );
    assert!(!state.input.poll(2.0, &mut tx));
    assert_eq!(state.input.hook_count(), 0);

    // A hook added later sees the shared pipeline sequence continue at 3.
    let dir = write_hook_unit(
        &root,
        "late",
        &manifest_json("late", 1, &["wheel"]),
        r#"
module.exports = {
  handleInput(event) {
    console.log("late:" + JSON.stringify({ sequence: event.sequence, time_ms: event.time_ms }));
    return false;
  },
};
"#,
    );
    assert!(state.input.poll_sources());
    assert_eq!(state.input.hook_count(), 1);
    state
        .input
        .dispatch_wheel(&camera, &WheelEvent::new(0.0, 0.0).time(Some(2.0)));
    let logs = json_logs(&state, "late:");
    assert_eq!(logs.len(), 1);
    assert_eq!(logs[0]["sequence"], 3);
    assert_eq!(logs[0]["time_ms"].as_f64().unwrap(), 2000.0);

    // Reloading the hook source does not reset sequence/time; an earlier explicit time still
    // clamps to the last emitted value.
    fs::write(
        dir.join("init.js"),
        r#"
module.exports = {
  handleInput(event) {
    console.log("late:" + JSON.stringify({ sequence: event.sequence, time_ms: event.time_ms }));
    return false;
  },
};
// distinct reload edit
"#,
    )
    .unwrap();
    assert!(state.input.poll_sources());
    assert_eq!(state.input.hook("late").unwrap().reload_count(), 1);
    state
        .input
        .dispatch_wheel(&camera, &WheelEvent::new(0.0, 0.0).time(Some(1.5)));
    let logs = json_logs(&state, "late:");
    assert_eq!(logs.len(), 2);
    assert_eq!(logs[1]["sequence"], 4);
    assert_eq!(logs[1]["time_ms"].as_f64().unwrap(), 2000.0);
}

#[test]
fn hook_vms_get_camera_and_config_but_not_retired_input_or_ui() {
    let temp = TempDir::new("hook-capabilities");
    let root = temp.path().join("hooks");
    write_hook_unit(
        &root,
        "caps",
        &manifest_json("caps", 1, &["wheel"]),
        r#"
let inputMissing = false;
try { require("@app/input"); } catch (e) { inputMissing = true; }
let uiMissing = false;
try { require("@rune/ui"); } catch (e) { uiMissing = true; }
const camera = require("@app/camera");
const config = require("@app/config");
module.exports = {
  handleInput() {
    console.log("caps:inputMissing=" + inputMissing + ":uiMissing=" + uiMissing + ":camera=" + (typeof camera.get) + ":config=" + (typeof config.get));
    return false;
  },
};
"#,
    );
    let paths = hooks_paths(&temp, root);
    write_config(&paths.config, "{}\n");
    let state = State::with_paths(paths);
    assert_eq!(state.input.hook_count(), 1);
    assert!(state.input.hook("caps").unwrap().is_live());
    assert!(
        state.logs().is_empty(),
        "capability hook boots cleanly: {:?}",
        state.logs()
    );
    let mut rt = runtime(state, 960.0, 640.0);
    rt.frame(0.0);
    rt.wheel_event(WheelEvent::new(0.0, 20.0).at(480.0, 320.0).time(Some(1.0)));
    rt.frame(1.0 / 60.0);
    assert_eq!(
        log_count(
            &rt.state,
            "caps:inputMissing=true:uiMissing=true:camera=function:config=function"
        ),
        1,
        "hook VM has @app/camera and @app/config, no @app/input, and UI disabled: {:?}",
        rt.state.logs()
    );
    assert_native_layers(&rt, "capability hook mounted");
}

#[test]
fn hook_result_truthiness_matches_spec_for_js_values() {
    let temp = TempDir::new("hook-result-values");
    let root = temp.path().join("hooks");
    write_hook_unit(
        &root,
        "values",
        &manifest_json("values", 1, &["wheel"]),
        r#"
let n = 0;
module.exports = {
  handleInput() {
    n += 1;
    if (n === 1) return {};
    if (n === 2) return { handled: false };
    if (n === 3) return "yes";
    if (n === 4) return [];
    if (n === 5) return 0;
    return false;
  },
};
"#,
    );
    let paths = hooks_paths(&temp, root);
    write_config(&paths.config, "{}\n");
    let state = State::with_paths(paths);
    let mut rt = runtime(state, 960.0, 640.0);
    rt.frame(0.0);
    let cursor = [480.0, 320.0];
    let factor = wheel_factor(20.0);

    // n=1: {} is a plain object without handled -> truthy handled, default skipped.
    rt.wheel_event(
        WheelEvent::new(0.0, 20.0)
            .at(cursor[0], cursor[1])
            .time(Some(1.0)),
    );
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.camera.zoom(), 1.0, "empty object handles");

    // n=2: { handled: false } -> pass, native default runs once.
    rt.wheel_event(
        WheelEvent::new(0.0, 20.0)
            .at(cursor[0], cursor[1])
            .time(Some(1.1)),
    );
    rt.frame(1.0 / 60.0);
    assert_close(rt.state.camera.zoom(), factor, 1e-4, "handled false passes");

    // n=3: non-empty string truthy handles; n=4: [] truthy handles.
    for time in [1.2, 1.3] {
        rt.wheel_event(
            WheelEvent::new(0.0, 20.0)
                .at(cursor[0], cursor[1])
                .time(Some(time)),
        );
        rt.frame(1.0 / 60.0);
        assert_close(
            rt.state.camera.zoom(),
            factor,
            1e-4,
            "truthy string/list handles and skips default",
        );
    }

    // n=5: numeric 0 falsy passes; n=6: false passes. Native default runs once for each.
    rt.wheel_event(
        WheelEvent::new(0.0, 20.0)
            .at(cursor[0], cursor[1])
            .time(Some(1.4)),
    );
    rt.frame(1.0 / 60.0);
    assert_close(rt.state.camera.zoom(), factor * factor, 1e-4, "0 passes");
    rt.wheel_event(
        WheelEvent::new(0.0, 20.0)
            .at(cursor[0], cursor[1])
            .time(Some(1.5)),
    );
    rt.frame(1.0 / 60.0);
    assert_close(
        rt.state.camera.zoom(),
        factor * factor * factor,
        1e-4,
        "false passes",
    );
}

#[test]
fn failed_existing_id_change_keeps_old_id_claimed_against_new_dir_until_fixed() {
    let temp = TempDir::new("id-change-failure-duplicate");
    let root = temp.path().join("hooks");
    let a_dir = write_hook_unit(
        &root,
        "a-dir",
        &manifest_json("a", 10, &["wheel"]),
        r#"
const camera = require("@app/camera");
module.exports = {
  handleInput(event) {
    console.log("a-old:ran:" + event.sequence);
    camera.zoomAt(event.event.x, event.event.y, 2.0);
    return true;
  },
};
"#,
    );
    let paths = hooks_paths(&temp, root.clone());
    write_config(&paths.config, "{}\n");
    let state = State::with_paths(paths);
    assert_eq!(state.input.hook_count(), 1);
    assert_eq!(state.input.hook_ids(), vec!["a"]);
    let mut rt = runtime(state, 960.0, 640.0);
    rt.frame(0.0);
    let cursor = [480.0, 320.0];

    // Edit existing a-dir to id "b" while breaking its JS (reload fails) and add a new c-dir
    // claiming the old id "a" in the same scan. The failed reload must keep id "a" claimed and
    // the old VM/manifest/state live, so c-dir is rejected as a duplicate instead of mounting
    // a second live unit with id "a".
    fs::write(
        a_dir.join(HOOK_MANIFEST_FILE),
        manifest_json("b", 10, &["wheel"]),
    )
    .unwrap();
    fs::write(
        a_dir.join("init.js"),
        "module.exports = { handleInput(event) { const = ; } };",
    )
    .unwrap();
    let c_dir = write_hook_unit(
        &root,
        "c-dir",
        &manifest_json("a", 20, &["wheel"]),
        r#"
const camera = require("@app/camera");
module.exports = {
  handleInput(event) {
    console.log("c-dir:ran:" + event.sequence);
    camera.zoomAt(event.event.x, event.event.y, 5.0);
    return true;
  },
};
"#,
    );
    rt.frame(0.25);
    assert_eq!(
        rt.state.input.hook_count(),
        1,
        "no duplicate live unit mounts"
    );
    assert_eq!(rt.state.input.hook_ids(), vec!["a"], "old id stays mounted");
    assert!(rt.state.input.hook("a").is_some());
    assert!(rt.state.input.hook("b").is_none());
    {
        let hook = rt.state.input.hook("a").unwrap();
        assert_eq!(hook.source_dir(), a_dir.as_path());
        assert_eq!(hook.manifest().id, "a", "old manifest retained");
        assert!(hook.is_live() && hook.is_dispatchable());
    }
    assert!(
        rt.state
            .logs()
            .iter()
            .any(|line| line.contains("input hook b reload failed for"))
    );
    assert_eq!(log_count(&rt.state, "duplicate input hook id"), 1);
    assert!(
        rt.state
            .logs()
            .iter()
            .any(|line| line.contains("duplicate input hook id")
                && line.contains("c-dir")
                && line.contains("a-dir"))
    );

    // Idle polls do not retry or duplicate the diagnostic; the old VM handles dispatch.
    let log_len = rt.state.logs().len();
    for _ in 0..3 {
        rt.frame(0.25);
    }
    assert_eq!(
        rt.state.logs().len(),
        log_len,
        "failure diagnostics log once across watch scans"
    );
    rt.wheel_event(
        WheelEvent::new(0.0, 20.0)
            .at(cursor[0], cursor[1])
            .time(Some(1.0)),
    );
    rt.frame(1.0 / 60.0);
    assert_eq!(log_count(&rt.state, "a-old:ran:1"), 1);
    assert_eq!(log_count(&rt.state, "c-dir:ran"), 0);
    assert_close(rt.state.camera.zoom(), 2.0, 1e-4, "old VM handles input");

    // Fixing a-dir's source lets its id change to "b" commit (releasing "a"), after which the
    // formerly colliding c-dir mounts cleanly as id "a" with no duplicate ids.
    fs::write(
        a_dir.join("init.js"),
        r#"
const camera = require("@app/camera");
module.exports = {
  handleInput(event) {
    console.log("a-fixed:ran:" + event.sequence);
    camera.zoomAt(event.event.x, event.event.y, 3.0);
    return true;
  },
};
"#,
    )
    .unwrap();
    rt.frame(0.25);
    assert_eq!(
        rt.state.input.hook_count(),
        2,
        "old id becomes free and c-dir mounts"
    );
    assert_eq!(
        rt.state.input.hook_ids(),
        vec!["b", "a"],
        "dispatch order is priority then id with unique ids"
    );
    let ids: std::collections::HashSet<String> = rt
        .state
        .input
        .hooks()
        .iter()
        .map(|hook| hook.id())
        .collect();
    assert_eq!(ids.len(), 2, "no duplicate mounted hook ids");
    {
        let hook = rt.state.input.hook("b").unwrap();
        assert_eq!(hook.source_dir(), a_dir.as_path());
        assert_eq!(hook.manifest().id, "b");
        assert!(hook.is_live() && hook.is_dispatchable());
    }
    {
        let hook = rt.state.input.hook("a").unwrap();
        assert_eq!(hook.source_dir(), c_dir.as_path());
        assert_eq!(hook.manifest().id, "a");
        assert!(hook.is_live() && hook.is_dispatchable());
    }
    assert_eq!(
        log_count(&rt.state, "duplicate input hook id"),
        1,
        "no new duplicate diagnostic after the id frees up"
    );
    assert!(rt.state.camera.focus_point([0.0, 0.0], Some(1.0)));
    rt.frame(1.0 / 60.0);
    rt.wheel_event(
        WheelEvent::new(0.0, 20.0)
            .at(cursor[0], cursor[1])
            .time(Some(1.1)),
    );
    rt.frame(1.0 / 60.0);
    assert_eq!(
        log_count(&rt.state, "a-fixed:ran:2"),
        1,
        "rekeyed existing unit has dispatch priority 10"
    );
    assert_eq!(
        log_count(&rt.state, "c-dir:ran"),
        0,
        "new c-dir (priority 20) is mounted but short-circuited by b"
    );
    assert_close(
        rt.state.camera.zoom(),
        3.0,
        1e-4,
        "rekeyed existing unit handles with new behavior",
    );
}

#[test]
fn existing_id_rotation_collision_keeps_last_good_ids_and_recovers_when_free() {
    let temp = TempDir::new("id-rotation-collision");
    let root = temp.path().join("hooks");
    let a_dir = write_hook_unit(
        &root,
        "a-dir",
        &manifest_json("a", 10, &["wheel"]),
        r#"
const camera = require("@app/camera");
module.exports = {
  handleInput(event) {
    console.log("rot:a:" + event.sequence);
    camera.zoomAt(event.event.x, event.event.y, 2.0);
    return true;
  },
};
"#,
    );
    let b_dir = write_hook_unit(
        &root,
        "b-dir",
        &manifest_json("b", 20, &["wheel"]),
        r#"
module.exports = {
  handleInput() {
    console.log("rot:b");
    return false;
  },
};
"#,
    );
    let paths = hooks_paths(&temp, root);
    write_config(&paths.config, "{}\n");
    let state = State::with_paths(paths);
    assert_eq!(state.input.hook_ids(), vec!["a", "b"]);
    let mut rt = runtime(state, 960.0, 640.0);
    rt.frame(0.0);
    let cursor = [480.0, 320.0];

    // Existing a-dir rotates its manifest id to "b" while existing b-dir still owns "b": the
    // collision is rejected, a-dir keeps last-good id "a", and both units stay unique/live.
    fs::write(
        a_dir.join(HOOK_MANIFEST_FILE),
        manifest_json("b", 10, &["wheel"]),
    )
    .unwrap();
    rt.frame(0.25);
    assert_eq!(rt.state.input.hook_count(), 2);
    assert_eq!(rt.state.input.hook_ids(), vec!["a", "b"]);
    assert_eq!(
        rt.state.input.hook("a").unwrap().source_dir(),
        a_dir.as_path()
    );
    assert_eq!(
        rt.state.input.hook("b").unwrap().source_dir(),
        b_dir.as_path()
    );
    assert_eq!(log_count(&rt.state, "duplicate input hook id"), 1);
    let log_len = rt.state.logs().len();
    for _ in 0..2 {
        rt.frame(0.25);
    }
    assert_eq!(
        rt.state.logs().len(),
        log_len,
        "collision logs once across watch scans"
    );
    rt.wheel_event(
        WheelEvent::new(0.0, 20.0)
            .at(cursor[0], cursor[1])
            .time(Some(1.0)),
    );
    rt.frame(1.0 / 60.0);
    assert_eq!(log_count(&rt.state, "rot:a:1"), 1);
    assert_close(
        rt.state.camera.zoom(),
        2.0,
        1e-4,
        "a-dir keeps old policy live",
    );

    // Removing b-dir frees id "b"; the next scan commits a-dir's pending id rotation to "b".
    fs::remove_dir_all(&b_dir).unwrap();
    rt.frame(0.25);
    assert_eq!(rt.state.input.hook_count(), 1);
    assert_eq!(rt.state.input.hook_ids(), vec!["b"]);
    assert!(rt.state.input.hook("a").is_none());
    assert_eq!(
        rt.state.input.hook("b").unwrap().source_dir(),
        a_dir.as_path()
    );
    assert_eq!(
        log_count(&rt.state, "duplicate input hook id"),
        1,
        "previous duplicate line remains only once"
    );
    assert!(rt.state.camera.focus_point([0.0, 0.0], Some(1.0)));
    rt.frame(1.0 / 60.0);
    rt.wheel_event(
        WheelEvent::new(0.0, 20.0)
            .at(cursor[0], cursor[1])
            .time(Some(1.1)),
    );
    rt.frame(1.0 / 60.0);
    assert_eq!(log_count(&rt.state, "rot:a:2"), 1);
    assert_close(
        rt.state.camera.zoom(),
        2.0,
        1e-4,
        "rotated unit keeps VM state",
    );
}
