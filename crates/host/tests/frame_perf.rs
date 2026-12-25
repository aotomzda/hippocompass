mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::TempDir;
use hippocompass_host::content::WATCH_INTERVAL;
use hippocompass_host::input_hooks::HOOK_MANIFEST_FILE;
use hippocompass_host::paths::Paths;
use hippocompass_host::{State, poll};
use rune::Tx;
use rune_psychoscript::Data;
use serde_json::{Value, json};

const CONTENT_V1: &str = r#"
const ui = require("@rune/ui");
const config = require("@app/config");
let seen = [];
config.changed.Connect((value) => { seen.push(value.stamp); });
module.exports = {
  render() { return ui.box({ key: "probe.world", w: 1, h: 1 }, []); },
  info() { return { version: "v1", seen }; },
};
"#;

const CONTENT_V2: &str = r#"
const ui = require("@rune/ui");
const config = require("@app/config");
let seen = [];
config.changed.Connect((value) => { seen.push(value.stamp); });
module.exports = {
  render() { return ui.box({ key: "probe.world", w: 1, h: 1 }, []); },
  info() { return { version: "v2", seen }; },
};
"#;

fn write_config(path: &Path, text: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("create config dir");
    }
    fs::write(path, text).expect("write config");
}

fn paths_with_tool(temp: &TempDir, tool: PathBuf) -> Paths {
    let mut paths = temp.paths();
    paths.tool = Some(tool);
    paths
}

fn content_info(state: &State) -> Value {
    state
        .content()
        .expect("mounted content")
        .query("info", [])
        .expect("query info")
        .to_json()
}

fn write_hook_unit(root: &Path, dir_name: &str, id: &str, source: &str) -> PathBuf {
    let dir = root.join(dir_name);
    fs::create_dir_all(&dir).expect("create hook dir");
    fs::write(
        dir.join(HOOK_MANIFEST_FILE),
        json!({
            "schema_version": 1,
            "id": id,
            "priority": 0,
            "points": ["wheel"],
        })
        .to_string(),
    )
    .expect("write hook manifest");
    fs::write(dir.join("init.js"), source).expect("write hook source");
    dir
}

fn hook_source(version: &str) -> String {
    format!(
        r#"
const version = "{version}";
module.exports = {{
  handleInput() {{ return false; }},
  info() {{ return version; }},
}};
"#
    )
}

#[test]
fn config_and_content_source_scans_follow_watch_cadence_without_in_interval_rescans() {
    let temp = TempDir::new("frame-perf-content-cadence");
    let tool = temp.path().join("tool");
    fs::create_dir_all(&tool).unwrap();
    fs::write(tool.join("init.js"), CONTENT_V1).unwrap();
    let paths = paths_with_tool(&temp, tool.clone());
    write_config(&paths.config, "{\"stamp\":1}\n");
    let mut state = State::with_paths(paths);
    let watch = WATCH_INTERVAL.as_secs_f64();

    let info = content_info(&state);
    assert_eq!(info["version"], json!("v1"));
    assert_eq!(info["seen"], json!([]));
    let mut tx = Tx::default();

    // Config edit is not observed on intervening frames inside the watch interval.
    write_config(&state.paths.config, "{\"stamp\":2}\n");
    let vm_calls_before = state.content().unwrap().vm_calls();
    poll(&mut state, watch * 0.25, &mut tx);
    assert!(tx.wakes.contains(&WATCH_INTERVAL), "wake stays armed");
    poll(&mut state, watch * 0.75, &mut tx);
    assert_eq!(state.config()["stamp"], json!(1));
    assert_eq!(
        state.content().unwrap().vm_calls(),
        vm_calls_before,
        "in-interval polls neither rescan config nor enter the VM"
    );

    // Once the watch interval elapses the config scan applies the change and fires config-changed.
    assert!(poll(&mut state, watch * 1.25, &mut tx));
    assert_eq!(state.config()["stamp"], json!(2));
    assert_eq!(content_info(&state)["seen"], json!([2]));

    // Content source edit is likewise invisible until the next watch interval.
    fs::write(tool.join("init.js"), CONTENT_V2).unwrap();
    let content = state.content().unwrap();
    let vm_calls_before = content.vm_calls();
    let reloads_before = content.reload_count();
    assert!(!poll(&mut state, watch * 1.5, &mut tx));
    assert!(!poll(&mut state, watch * 1.75, &mut tx));
    assert_eq!(state.content().unwrap().reload_count(), reloads_before);
    assert_eq!(state.content().unwrap().vm_calls(), vm_calls_before);
    assert_eq!(content_info(&state)["version"], json!("v1"));

    assert!(poll(&mut state, watch * 2.5, &mut tx));
    assert_eq!(state.content().unwrap().reload_count(), reloads_before + 1);
    let info = content_info(&state);
    assert_eq!(info["version"], json!("v2"));
    assert_eq!(info["seen"], json!([]), "reload booted the v2 module");
}

#[test]
fn hook_source_and_root_scans_follow_watch_cadence_without_in_interval_rescans() {
    let temp = TempDir::new("frame-perf-hook-cadence");
    let root = temp.path().join("hooks");
    let first_dir = write_hook_unit(&root, "alpha", "alpha", &hook_source("v1"));
    let mut paths = temp.paths();
    paths.hooks = Some(root.clone());
    write_config(&paths.config, "{}\n");
    let mut state = State::with_paths(paths);
    let watch = WATCH_INTERVAL.as_secs_f64();
    let mut tx = Tx::default();

    assert_eq!(state.input.hook_count(), 1);
    let info = state
        .input
        .hook("alpha")
        .expect("hook unit")
        .query("info", [])
        .expect("query hook info");
    assert_eq!(info, Data::String("v1".to_owned()));

    // Hook source edit is invisible on intervening frames inside the watch interval.
    fs::write(first_dir.join("init.js"), hook_source("v2")).unwrap();
    let calls_before = state.input.hook("alpha").unwrap().vm_calls();
    assert!(!poll(&mut state, watch * 0.25, &mut tx));
    assert!(!poll(&mut state, watch * 0.75, &mut tx));
    assert_eq!(state.input.hook("alpha").unwrap().reload_count(), 0);
    assert_eq!(
        state.input.hook("alpha").unwrap().vm_calls(),
        calls_before,
        "in-interval polls neither rescan hook sources nor enter the hook VM"
    );

    assert!(poll(&mut state, watch * 1.25, &mut tx));
    assert_eq!(state.input.hook("alpha").unwrap().reload_count(), 1);
    let info = state
        .input
        .hook("alpha")
        .unwrap()
        .query("info", [])
        .unwrap();
    assert_eq!(info, Data::String("v2".to_owned()));

    // New hook directory mount also waits for the next watch interval.
    write_hook_unit(&root, "beta", "beta", &hook_source("beta-v1"));
    assert!(!poll(&mut state, watch * 1.5, &mut tx));
    assert!(!poll(&mut state, watch * 1.75, &mut tx));
    assert_eq!(state.input.hook_count(), 1);
    assert!(poll(&mut state, watch * 2.5, &mut tx));
    assert_eq!(state.input.hook_count(), 2);
    assert_eq!(state.input.hook_ids(), vec!["alpha", "beta"]);
}
