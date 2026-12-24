mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::{TempDir, assert_close, assert_rect_close, wheel_factor};
use hippocompass_host::camera::ViewStore;
use hippocompass_host::paths::{Paths, repo_root};
use hippocompass_host::scene::{
    NodeId, NodeKind, NodeSnapshot, NodeStateSnapshot, generated_node_key,
};
use hippocompass_host::view::{BACKGROUND_KEY, CONTENT_KEY, GRID_KEY, VIEWPORT_KEY};
use hippocompass_host::{State, poll, view};
use rune::{Color, Env, Mods, PointerButton, Runtime, WheelEvent};
use rune_psychoscript::{Data, LogLevel};
use serde_json::json;

const PRESS_WORLD: [f32; 4] = [-48.0, 10.0, 140.0, 56.0];
const SPINNER_WORLD: [f32; 4] = [-132.0, 10.0, 56.0, 56.0];
const CARD_WORLD: [f32; 4] = [-170.0, -48.0, 340.0, 132.0];
const LABEL_WORLD: [f32; 4] = [-132.0, -30.0, 280.0, 24.0];
const COPY_CARD_WORLD: [f32; 4] = [-170.0, 104.0, 340.0, 132.0];
const COPY_SPINNER_WORLD: [f32; 4] = [-132.0, 162.0, 56.0, 56.0];
const COPY_PRESS_WORLD: [f32; 4] = [-48.0, 162.0, 140.0, 56.0];
const COPY_LABEL_WORLD: [f32; 4] = [-132.0, 122.0, 280.0, 24.0];

fn copy_dir(src: &Path, dst: &Path) {
    fs::create_dir_all(dst).expect("create copy dir");
    for entry in fs::read_dir(src).expect("read source dir") {
        let entry = entry.expect("dir entry");
        let target = dst.join(entry.file_name());
        if entry.file_type().expect("file type").is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), &target).expect("copy file");
        }
    }
}

fn proof_dir(temp: &TempDir) -> PathBuf {
    let dir = temp.path().join("proof");
    copy_dir(&repo_root().join("scripts/proof"), &dir);
    dir
}

fn config_text(label: &str, accent: &str, spin_seconds: f32) -> String {
    format!(
        "{{\"proof\":{{\"label\":\"{label}\",\"accent\":\"{accent}\",\"spinSeconds\":{spin_seconds}}}}}\n"
    )
}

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

fn runtime(state: State, width: f32, height: f32) -> Runtime<State> {
    let mut rt = Runtime::new(state, view, (width, height), Env::new(true, 1.0));
    rt.poll = Some(poll);
    rt
}

fn presented(rt: &Runtime<State>, key: &str) -> [f32; 4] {
    rt.presented(key)
        .unwrap_or_else(|| panic!("missing presented element {key}"))
        .0
}

fn element(rt: &Runtime<State>, key: &str) -> rune::ElementInfo {
    rt.elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some(key))
        .unwrap_or_else(|| panic!("missing element {key}"))
}

fn element_text(rt: &Runtime<State>, key: &str) -> String {
    rt.elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some(key))
        .unwrap_or_else(|| panic!("missing element {key}; logs: {:?}", rt.state.logs()))
        .text
        .unwrap_or_default()
}

fn keys(rt: &Runtime<State>) -> Vec<String> {
    rt.elements()
        .into_iter()
        .filter_map(|element| element.key)
        .collect()
}

fn key_index(rt: &Runtime<State>, key: &str) -> usize {
    keys(rt)
        .iter()
        .position(|candidate| candidate == key)
        .unwrap_or_else(|| panic!("missing element {key}; keys={:?}", keys(rt)))
}

fn element_nodes(state: &State) -> Vec<NodeSnapshot> {
    state
        .root_scene
        .nodes()
        .into_iter()
        .filter(|node| node.kind == NodeKind::Element)
        .collect()
}

fn assert_single_proof_element(
    state: &State,
    label: &str,
    accent: &str,
    spin_seconds: f32,
    presses: u64,
    copy_presses: u64,
) -> NodeId {
    let content_id = state.root_scene.content_id().expect("content node");
    let elements = element_nodes(state);
    assert_eq!(
        elements.len(),
        1,
        "expected exactly one content-owned Element node: {elements:?}"
    );
    let element = &elements[0];
    assert_eq!(
        state.root_scene.order(),
        vec![
            state.root_scene.root_id(),
            state.root_scene.camera_id(),
            state.root_scene.background_id(),
            state.root_scene.grid_id(),
            content_id,
            element.id,
        ],
        "RootScene pre-order must be root, camera, background, grid, content, element"
    );
    assert_eq!(element.parent, Some(content_id));
    assert_eq!(element.key, generated_node_key(element.id));
    assert!(
        element.lifecycle.entered && element.lifecycle.ready,
        "element lifecycle must be entered/ready: {:?}",
        element.lifecycle
    );
    let NodeStateSnapshot::Element {
        owner_content,
        export,
        props,
    } = &element.state
    else {
        panic!("expected element state, got {:?}", element.state);
    };
    assert_eq!(*owner_content, content_id);
    assert_eq!(export, "renderProof");
    assert_eq!(
        props.as_object().map(|object| object.len()),
        Some(5),
        "element props must be {{label, accent, spinSeconds, presses, copyPresses}}: {props}"
    );
    assert_eq!(
        props.get("label").and_then(|value| value.as_str()),
        Some(label)
    );
    assert_eq!(
        props.get("accent").and_then(|value| value.as_str()),
        Some(accent)
    );
    let spin = props
        .get("spinSeconds")
        .and_then(|value| value.as_f64())
        .unwrap_or(f64::NAN) as f32;
    assert_close(spin, spin_seconds, 1e-4, "element props spinSeconds");
    assert_eq!(
        props.get("presses").and_then(|value| value.as_u64()),
        Some(presses)
    );
    assert_eq!(
        props.get("copyPresses").and_then(|value| value.as_u64()),
        Some(copy_presses)
    );
    let state_json = element.state.to_json();
    assert_eq!(state_json["kind"], "element");
    assert_eq!(state_json["ownerContent"], content_id.0);
    assert_eq!(state_json["export"], "renderProof");
    assert_eq!(&state_json["props"], props);
    element.id
}

fn assert_proof_view_layout(rt: &Runtime<State>, element_id: NodeId) {
    let elements = rt.elements();
    let wrapper_key = generated_node_key(element_id);
    let export_key = format!("js:content:element-{}", element_id.0);
    assert_eq!(
        keys(rt)
            .iter()
            .filter(|key| key.starts_with("editor.node."))
            .count(),
        1,
        "exactly one Element wrapper key"
    );
    assert!(key_index(rt, CONTENT_KEY) < key_index(rt, "js:content:render"));
    assert!(key_index(rt, "js:content:render") < key_index(rt, &wrapper_key));
    assert!(key_index(rt, &wrapper_key) < key_index(rt, &export_key));
    assert!(key_index(rt, &export_key) < key_index(rt, "proof.world"));
    assert!(key_index(rt, "proof.world") < key_index(rt, "proof.card"));
    assert!(key_index(rt, "proof.card") < key_index(rt, "proof.spinner"));
    assert!(key_index(rt, "proof.spinner") < key_index(rt, "proof.press"));
    assert!(key_index(rt, "proof.press") < key_index(rt, "proof.label"));
    assert!(key_index(rt, "proof.label") < key_index(rt, "proof.copy.world"));
    assert!(key_index(rt, "proof.copy.world") < key_index(rt, "proof.copy.card"));
    assert!(key_index(rt, "proof.copy.card") < key_index(rt, "proof.copy.spinner"));
    assert!(key_index(rt, "proof.copy.spinner") < key_index(rt, "proof.copy.press"));
    assert!(key_index(rt, "proof.copy.press") < key_index(rt, "proof.copy.label"));

    let render = elements
        .iter()
        .find(|element| element.key.as_deref() == Some("js:content:render"))
        .expect("content render surface");
    let render_prefix = format!("{}/", render.path);
    assert!(
        elements
            .iter()
            .all(|element| !element.path.starts_with(&render_prefix)),
        "js:content:render inline surface must be empty"
    );
    let wrapper = elements
        .iter()
        .find(|element| element.key.as_deref() == Some(wrapper_key.as_str()))
        .expect("element wrapper");
    let export = elements
        .iter()
        .find(|element| element.key.as_deref() == Some(export_key.as_str()))
        .expect("element export root");
    assert_eq!(export.path, format!("{}/{}", wrapper.path, export_key));
    for key in [
        "proof.world",
        "proof.card",
        "proof.spinner",
        "proof.press",
        "proof.label",
        "proof.copy.world",
        "proof.copy.card",
        "proof.copy.spinner",
        "proof.copy.press",
        "proof.copy.label",
    ] {
        let proof = elements
            .iter()
            .find(|element| element.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("missing {key}"));
        assert!(
            proof.path.starts_with(&format!("{}/", export.path)),
            "{key} must render under the Element export root: {}",
            proof.path
        );
    }
    assert_rect_close(presented(rt, &wrapper_key), presented(rt, CONTENT_KEY), 0.5);
}

fn log_count(rt: &Runtime<State>, needle: &str) -> usize {
    rt.state
        .logs()
        .iter()
        .filter(|line| line.contains(needle))
        .count()
}

fn log_positions(rt: &Runtime<State>, needle: &str) -> Vec<usize> {
    rt.state
        .logs()
        .iter()
        .enumerate()
        .filter_map(|(index, line)| line.contains(needle).then_some(index))
        .collect()
}

fn expected_screen_rect(rt: &Runtime<State>, world: [f32; 4]) -> [f32; 4] {
    let transform = rt.state.camera.view_transform();
    let origin = transform.world_to_viewport([world[0], world[1]]);
    [
        origin[0],
        origin[1],
        world[2] * transform.zoom(),
        world[3] * transform.zoom(),
    ]
}

fn data_f64(data: &Data, key: &str) -> f64 {
    data.get(key)
        .as_f64()
        .unwrap_or_else(|| panic!("missing number {key} in {data:?}"))
}

fn color_hex(hex: &str) -> Color {
    rune::color::hex(hex).unwrap_or_else(|| panic!("invalid test color {hex}"))
}

fn click_press(rt: &mut Runtime<State>) {
    let (x, y) = rt.find("proof.press").expect("find proof.press");
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
}

fn click_key(rt: &mut Runtime<State>, key: &str) {
    let (x, y) = rt.find(key).unwrap_or_else(|| panic!("find {key}"));
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
}

fn assert_error_surface_fits(rt: &Runtime<State>, viewport: [f32; 4], label: &str) {
    assert_rect_close(presented(rt, CONTENT_KEY), viewport, 0.5);
    let card = element(rt, "js-error");
    let rect = card.rect;
    assert!(
        rect[2] > 0.0 && rect[3] > 0.0,
        "{label}: error card has empty rect {rect:?}"
    );
    assert!(
        rect[0] >= -0.5
            && rect[1] >= -0.5
            && rect[0] + rect[2] <= viewport[2] + 0.5
            && rect[1] + rect[3] <= viewport[3] + 0.5,
        "{label}: error card {rect:?} must fit within viewport {viewport:?}"
    );
    let reload = presented(rt, "js-reload");
    assert!(
        reload[0] >= -0.5
            && reload[1] >= -0.5
            && reload[0] + reload[2] <= viewport[2] + 0.5
            && reload[1] + reload[3] <= viewport[3] + 0.5,
        "{label}: Reload button {reload:?} must fit within viewport {viewport:?}"
    );
    assert!(
        rt.elements().iter().any(|element| element
            .text
            .as_deref()
            .is_some_and(|text| text.contains("Stopped drawing"))),
        "{label}: missing error-card message text"
    );
}

fn replace_press_text(tool_dir: &Path, new_text: &str, base_source: &str) {
    // Replace only the original card's press text; the copy keeps "Press".
    let source = base_source.replacen("ui.text(\"Press\",", &format!("ui.text(\"{new_text}\","), 1);
    assert_ne!(source, base_source, "press replacement must change source");
    fs::write(tool_dir.join("init.js"), source).expect("write reload variant");
}

#[test]
fn empty_workspace_without_tool_has_no_content_vm_or_ui() {
    let temp = TempDir::new("empty-no-tool");
    let paths = temp.paths();
    let mut state = State::with_paths(paths.clone());
    // No content VM/scene node and no workspace/hook/other script VM exists without a tool.
    assert!(state.content().is_none());
    assert!(state.root_scene.content_id().is_none());
    assert!(
        state
            .logs()
            .iter()
            .any(|line| line.contains("config missing or unreadable")),
        "missing initial config should log a warning: {:?}",
        state.logs()
    );
    assert_eq!(
        state.logs().len(),
        1,
        "empty host logs only the missing-config warning, with no script VM logs: {:?}",
        state.logs()
    );
    let mut tx = rune::Tx::default();
    assert!(!poll(&mut state, 0.0, &mut tx));
    assert!(
        tx.wakes
            .iter()
            .any(|wake| *wake == hippocompass_host::content::WATCH_INTERVAL),
        "no-content poll must arm the periodic config watcher wake: {:?}",
        tx.wakes
    );

    let mut rt = runtime(state, 960.0, 640.0);
    rt.frame(0.0);
    let keys: Vec<String> = rt
        .elements()
        .into_iter()
        .filter_map(|element| element.key)
        .collect();
    assert_eq!(
        keys.len(),
        3,
        "empty view must have only three layers: {keys:?}"
    );
    for key in [VIEWPORT_KEY, BACKGROUND_KEY, GRID_KEY] {
        assert!(
            keys.iter().any(|candidate| candidate == key),
            "missing {key}"
        );
    }
    assert!(!keys.iter().any(|key| key == CONTENT_KEY));
    assert!(!keys.iter().any(|key| key.contains("proof")));
    assert!(
        rt.elements()
            .iter()
            .all(|element| element.text.is_none() && element.label.is_none() && !element.focusable),
        "empty workspace must not emit text/controls"
    );

    // File changes with no tool mounted never mount content; config snapshot stays live.
    write_config(&paths.config, &config_text("Ignored", "#ffffff", 1.0));
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.elements().len(), 3);
    assert!(rt.state.content().is_none());
    assert_eq!(rt.state.config()["proof"]["label"], "Ignored");
    assert!(
        rt.next_wake().is_some(),
        "no-content runtime should keep the periodic file-watch wake armed"
    );
    write_config(&paths.config, "{bad");
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.elements().len(), 3);
    assert_eq!(log_count(&rt, "invalid config"), 1);
    assert_eq!(
        rt.state
            .logs()
            .iter()
            .filter(|l| l.contains("proof:"))
            .count(),
        0
    );

    // Public mounting helper can mount later without changing the empty invariants before it.
    let tool = proof_dir(&temp);
    assert!(rt.state.mount_content(&tool));
    assert!(rt.state.content().is_some());
    assert_eq!(rt.state.paths.tool.as_deref(), Some(tool.as_path()));
    rt.frame(1.0 / 60.0);
    assert!(rt.presented("proof.spinner").is_some());
    assert!(rt.state.unmount_content());
    assert!(rt.state.content().is_none());
}

#[test]
fn proof_mount_lifecycle_render_click_and_exit() {
    let temp = TempDir::new("proof-mount");
    let tool = proof_dir(&temp);
    let paths = paths_with_tool(&temp, tool);
    write_config(&paths.config, &config_text("Milestone 1", "#4ade80", 4.0));

    let state = State::with_paths(paths);
    assert!(state.content().is_some());
    assert!(state.root_scene.content_id().is_some());
    let content = state.content().expect("mounted content");
    assert_eq!(content.reload_count(), 0);
    assert!(content.error().is_none());
    let logs = state.logs();
    let enter = logs
        .iter()
        .position(|line| line == "proof:enter")
        .expect("enter log");
    let ready = logs
        .iter()
        .position(|line| line == "proof:ready")
        .expect("ready log");
    assert!(enter < ready, "enter must run before ready: {logs:?}");
    assert!(logs.iter().all(|line| line != "proof:exit"));

    let mut rt = runtime(state, 960.0, 640.0);
    rt.frame(0.0);
    for key in [
        "proof.world",
        "proof.spinner",
        "proof.press",
        "proof.label",
        "proof.copy.world",
        "proof.copy.card",
        "proof.copy.spinner",
        "proof.copy.press",
        "proof.copy.label",
    ] {
        assert!(rt.presented(key).is_some(), "missing proof element {key}");
    }
    let element_id = assert_single_proof_element(&rt.state, "Milestone 1", "#4ade80", 4.0, 0, 0);
    assert_proof_view_layout(&rt, element_id);
    assert_eq!(element(&rt, "proof.press").role, "button");
    assert_eq!(
        element(&rt, "proof.press").label.as_deref(),
        Some("Press proof")
    );
    assert_eq!(element(&rt, "proof.copy.press").role, "button");
    assert_eq!(
        element(&rt, "proof.copy.press").label.as_deref(),
        Some("Press proof")
    );
    let label = element_text(&rt, "proof.label");
    assert!(label.contains("Milestone 1"), "label: {label}");
    assert!(label.contains("presses 0"), "label: {label}");
    assert_eq!(
        element_text(&rt, "proof.copy.label"),
        "Milestone 1 \u{00b7} presses 0"
    );

    // Original and copy geometry, sizes, fills, radii, borders, and typography.
    assert_rect_close(
        presented(&rt, "proof.card"),
        expected_screen_rect(&rt, CARD_WORLD),
        0.5,
    );
    assert_rect_close(
        presented(&rt, "proof.spinner"),
        expected_screen_rect(&rt, SPINNER_WORLD),
        0.5,
    );
    assert_rect_close(
        presented(&rt, "proof.press"),
        expected_screen_rect(&rt, PRESS_WORLD),
        0.5,
    );
    assert_rect_close(
        presented(&rt, "proof.label"),
        expected_screen_rect(&rt, LABEL_WORLD),
        0.5,
    );
    assert_rect_close(
        presented(&rt, "proof.copy.card"),
        expected_screen_rect(&rt, COPY_CARD_WORLD),
        0.5,
    );
    assert_rect_close(
        presented(&rt, "proof.copy.spinner"),
        expected_screen_rect(&rt, COPY_SPINNER_WORLD),
        0.5,
    );
    assert_rect_close(
        presented(&rt, "proof.copy.press"),
        expected_screen_rect(&rt, COPY_PRESS_WORLD),
        0.5,
    );
    assert_rect_close(
        presented(&rt, "proof.copy.label"),
        expected_screen_rect(&rt, COPY_LABEL_WORLD),
        0.5,
    );
    for key in ["proof.card", "proof.copy.card"] {
        let card = element(&rt, key);
        assert_eq!(card.fill, color_hex("#0f172a"), "{key} fill");
        assert_eq!(
            card.border_color,
            Some(color_hex("#4ade80")),
            "{key} border"
        );
        assert_eq!(card.radius, 16.0, "{key} radius");
    }
    for key in ["proof.spinner", "proof.copy.spinner"] {
        let spinner = element(&rt, key);
        assert_eq!(spinner.fill, color_hex("#4ade80"), "{key} fill");
        assert_eq!(spinner.radius, 14.0, "{key} radius");
        assert_eq!(spinner.loop_phase.is_some(), true, "{key} spin loop");
    }
    for key in ["proof.press", "proof.copy.press"] {
        let press = element(&rt, key);
        assert_eq!(press.fill, color_hex("#4ade80"), "{key} fill");
        assert_eq!(press.radius, 12.0, "{key} radius");
    }
    let press_path = element(&rt, "proof.press").path;
    let copy_press_path = element(&rt, "proof.copy.press").path;
    let press_texts: Vec<String> = rt
        .elements()
        .into_iter()
        .filter(|element| element.text.as_deref() == Some("Press"))
        .map(|element| element.path)
        .collect();
    assert_eq!(
        press_texts.len(),
        2,
        "both buttons render centered Press text: {press_texts:?}"
    );
    assert!(
        press_texts
            .iter()
            .any(|path| path.starts_with(&format!("{press_path}/"))),
        "original button text under proof.press: {press_texts:?}"
    );
    assert!(
        press_texts
            .iter()
            .any(|path| path.starts_with(&format!("{copy_press_path}/"))),
        "copy button text under proof.copy.press: {press_texts:?}"
    );

    // Layer order: grid below content wrapper, content wrapper inside viewport.
    let elements = rt.elements();
    let grid_index = elements
        .iter()
        .position(|e| e.key.as_deref() == Some(GRID_KEY))
        .expect("grid");
    let content_index = elements
        .iter()
        .position(|e| e.key.as_deref() == Some(CONTENT_KEY))
        .expect("content layer");
    assert!(grid_index < content_index, "content must be above grid");
    let content_el = &elements[content_index];
    assert!(
        content_el.path.starts_with("editor.viewport"),
        "content layer must be inside viewport: {}",
        content_el.path
    );
    assert!(element(&rt, VIEWPORT_KEY).clips);

    // Clicking the transformed world-space control increments the counter.
    click_press(&mut rt);
    let label = element_text(&rt, "proof.label");
    assert!(label.contains("presses 1"), "label after click: {label}");
    assert_eq!(
        label, "Milestone 1 \u{00b7} presses 1",
        "preserved inner proof.label key"
    );
    assert_eq!(
        element_text(&rt, "proof.copy.label"),
        "Milestone 1 \u{00b7} presses 0",
        "original press leaves the copy counter untouched"
    );
    assert_single_proof_element(&rt.state, "Milestone 1", "#4ade80", 4.0, 1, 0);

    // Clicking the copy button increments only the copy counter.
    click_key(&mut rt, "proof.copy.press");
    assert_eq!(
        element_text(&rt, "proof.label"),
        "Milestone 1 \u{00b7} presses 1",
        "copy press leaves the original counter untouched"
    );
    assert_eq!(
        element_text(&rt, "proof.copy.label"),
        "Milestone 1 \u{00b7} presses 1"
    );
    assert_single_proof_element(&rt.state, "Milestone 1", "#4ade80", 4.0, 1, 1);
    assert_eq!(log_count(&rt, "proof:exit"), 0);

    // A middle click on the same control neither presses it nor pans the camera.
    let center_before = rt.state.camera.center();
    let (x, y) = rt.find("proof.press").expect("find proof.press");
    rt.pointer_move(x, y);
    rt.button_down(x, y, PointerButton::Middle);
    rt.button_up(x, y, PointerButton::Middle);
    rt.frame(1.0 / 60.0);
    assert!(
        element_text(&rt, "proof.label").contains("presses 1"),
        "middle click must not trigger onPress"
    );
    assert!(
        element_text(&rt, "proof.copy.label").contains("presses 1"),
        "middle click must not trigger copy onPress"
    );
    assert_eq!(
        rt.state.camera.center(),
        center_before,
        "middle click on content must not pan"
    );

    // Explicit shutdown logs exit once and returns to the native-only tree.
    let log_handle = rt.state.log_buffer();
    rt.state.shutdown();
    assert!(rt.state.content().is_none());
    assert!(!rt.state.unmount_content());
    assert!(
        element_nodes(&rt.state).is_empty(),
        "shutdown must remove the content-owned Element node"
    );
    let logs = rt.state.logs();
    assert_eq!(logs.iter().filter(|l| *l == "proof:exit").count(), 1);
    let exit_index = logs.iter().position(|l| l == "proof:exit").unwrap();
    let ready_index = logs.iter().rposition(|l| l == "proof:ready").unwrap();
    assert!(ready_index < exit_index, "exit after ready: {logs:?}");
    rt.frame(1.0 / 60.0);
    let keys: Vec<String> = rt
        .elements()
        .into_iter()
        .filter_map(|element| element.key)
        .collect();
    assert_eq!(
        keys.len(),
        3,
        "unmounted content must leave only native layers: {keys:?}"
    );
    drop(rt);
    assert_eq!(
        log_handle
            .borrow()
            .iter()
            .filter(|l| *l == "proof:exit")
            .count(),
        1,
        "drop must not double-exit"
    );
}

#[test]
fn proof_visual_is_single_content_owned_element_node() {
    let temp = TempDir::new("proof-element");
    let tool = proof_dir(&temp);
    let paths = paths_with_tool(&temp, tool);
    write_config(&paths.config, &config_text("Element", "#4ade80", 4.0));
    let state = State::with_paths(paths);
    let content_id = state.root_scene.content_id().expect("content node");
    let mut rt = runtime(state, 960.0, 640.0);
    rt.frame(0.0);

    // One content-owned Element is attached under the Content node with host-generated key,
    // entered/ready lifecycle, and plain-data props snapshot.
    let element_id = assert_single_proof_element(&rt.state, "Element", "#4ade80", 4.0, 0, 0);
    assert_eq!(rt.state.root_scene.parent(element_id), Some(content_id));

    // The content surface stays mounted and empty; the proof visual renders only through the
    // Element wrapper and memoized export root in tree/view order.
    assert_proof_view_layout(&rt, element_id);
    let elements = rt.elements();
    let content_surface = elements
        .iter()
        .find(|element| element.key.as_deref() == Some(CONTENT_KEY))
        .expect("content layer");
    let render = elements
        .iter()
        .find(|element| element.key.as_deref() == Some("js:content:render"))
        .expect("render surface");
    assert_eq!(
        render.path,
        format!("{}/js:content:render", content_surface.path),
        "content render surface stays under editor.content"
    );

    // Proof geometry and hit-testing are unchanged under the world-space Element wrapper.
    assert_rect_close(
        presented(&rt, "proof.press"),
        expected_screen_rect(&rt, PRESS_WORLD),
        0.5,
    );
    click_press(&mut rt);
    assert_eq!(
        element_text(&rt, "proof.label"),
        "Element \u{00b7} presses 1"
    );
    assert_eq!(
        element_text(&rt, "proof.copy.label"),
        "Element \u{00b7} presses 0"
    );
    assert_single_proof_element(&rt.state, "Element", "#4ade80", 4.0, 1, 0);
}

#[test]
fn host_camera_moves_proof_content_without_entering_vm() {
    let temp = TempDir::new("camera-content");
    let tool = proof_dir(&temp);
    let paths = paths_with_tool(&temp, tool);
    write_config(&paths.config, &config_text("Milestone 1", "#4ade80", 4.0));
    let state = State::with_paths(paths.clone());
    let mut rt = runtime(state, 960.0, 640.0);
    rt.frame(0.0);
    let element_id = assert_single_proof_element(&rt.state, "Milestone 1", "#4ade80", 4.0, 0, 0);
    assert_proof_view_layout(&rt, element_id);

    // World -> screen transform matches camera math for world-pinned proof children.
    assert_rect_close(
        presented(&rt, "proof.press"),
        expected_screen_rect(&rt, PRESS_WORLD),
        0.5,
    );
    assert_rect_close(
        presented(&rt, "proof.spinner"),
        expected_screen_rect(&rt, SPINNER_WORLD),
        0.5,
    );
    assert_rect_close(
        presented(&rt, "proof.copy.press"),
        expected_screen_rect(&rt, COPY_PRESS_WORLD),
        0.5,
    );
    assert_rect_close(
        presented(&rt, "proof.copy.spinner"),
        expected_screen_rect(&rt, COPY_SPINNER_WORLD),
        0.5,
    );

    // Host content placement uses the canonical layer transform, not a recomputed offset.
    let transform = rt.state.camera.view_transform();
    let layer = transform.layer_transform();
    let placed_origin = layer.apply([PRESS_WORLD[0], PRESS_WORLD[1]]);
    let press_rect = presented(&rt, "proof.press");
    assert_close(press_rect[0], placed_origin[0], 0.5, "layer offset x");
    assert_close(press_rect[1], placed_origin[1], 0.5, "layer offset y");
    assert_close(
        press_rect[2],
        PRESS_WORLD[2] * layer.scale,
        0.5,
        "layer scale x",
    );
    assert_close(
        press_rect[3],
        PRESS_WORLD[3] * layer.scale,
        0.5,
        "layer scale y",
    );

    // @app/camera get() narrow snapshot shape.
    let info = rt
        .state
        .content()
        .unwrap()
        .query("cameraInfo", [])
        .expect("cameraInfo");
    let transform = rt.state.camera.view_transform();
    let center = transform.center();
    let viewport = transform.viewport_size();
    assert_close(
        data_f64(&info, "centerX") as f32,
        center[0],
        1e-3,
        "centerX",
    );
    assert_close(
        data_f64(&info, "centerY") as f32,
        center[1],
        1e-3,
        "centerY",
    );
    assert_close(
        data_f64(&info, "zoom") as f32,
        transform.zoom(),
        1e-3,
        "zoom",
    );
    assert_close(
        data_f64(&info, "viewportWidth") as f32,
        viewport[0],
        1e-3,
        "viewportWidth",
    );
    assert_close(
        data_f64(&info, "viewportHeight") as f32,
        viewport[1],
        1e-3,
        "viewportHeight",
    );
    let visible = info.get("visibleWorld");
    assert_close(data_f64(visible, "x") as f32, -480.0, 1e-2, "visible x");
    assert_close(data_f64(visible, "y") as f32, -320.0, 1e-2, "visible y");
    assert_close(data_f64(visible, "w") as f32, 960.0, 1e-2, "visible w");
    assert_close(data_f64(visible, "h") as f32, 640.0, 1e-2, "visible h");

    // cameraInfo query bumped the script version; consume that render before measuring.
    rt.invalidate();
    rt.frame(1.0 / 60.0);
    let calls_before = rt.state.content().unwrap().vm_calls();

    // Plain vertical wheel zooms through the native default policy while the content VM stays
    // out of the loop (camera-only changes hit the content script surface memo).
    let cursor = [640.0, 220.0];
    let world_before = rt.state.camera.viewport_to_world(cursor);
    let before_zoom = rt.state.camera.zoom();
    rt.wheel_event(WheelEvent::new(0.0, 40.0).at(cursor[0], cursor[1]));
    rt.frame(1.0 / 60.0);
    let zoomed = rt.state.camera.view_transform();
    assert_close(
        zoomed.zoom(),
        before_zoom * wheel_factor(40.0),
        1e-3,
        "plain-wheel zoom",
    );
    let world_after = zoomed.viewport_to_world(cursor);
    assert_close(world_after[0], world_before[0], 1e-2, "plain zoom anchor x");
    assert_close(world_after[1], world_before[1], 1e-2, "plain zoom anchor y");
    let zoomed_rect = presented(&rt, "proof.press");
    assert_rect_close(zoomed_rect, expected_screen_rect(&rt, PRESS_WORLD), 1.0);
    assert_close(
        zoomed_rect[2],
        PRESS_WORLD[2] * zoomed.zoom(),
        0.5,
        "press width scales with zoom",
    );
    assert_rect_close(
        presented(&rt, &generated_node_key(element_id)),
        presented(&rt, CONTENT_KEY),
        0.5,
    );
    assert_eq!(
        rt.state.content().unwrap().vm_calls(),
        calls_before,
        "wheel zoom must hit content script view memo"
    );

    // Ctrl/Cmd + wheel still zooms around the cursor through the same native policy.
    let world_before = rt.state.camera.viewport_to_world(cursor);
    let before_zoom = rt.state.camera.zoom();
    rt.wheel_event(
        WheelEvent::new(0.0, 40.0)
            .at(cursor[0], cursor[1])
            .mods(Mods::CMD),
    );
    rt.frame(1.0 / 60.0);
    let zoomed = rt.state.camera.view_transform();
    assert_close(
        zoomed.zoom(),
        before_zoom * wheel_factor(40.0),
        1e-3,
        "cmd-wheel zoom",
    );
    let world_after = zoomed.viewport_to_world(cursor);
    assert_close(world_after[0], world_before[0], 1e-2, "zoom anchor x");
    assert_close(world_after[1], world_before[1], 1e-2, "zoom anchor y");
    let zoomed_rect = presented(&rt, "proof.press");
    assert_rect_close(zoomed_rect, expected_screen_rect(&rt, PRESS_WORLD), 1.0);
    assert_eq!(
        rt.state.content().unwrap().vm_calls(),
        calls_before,
        "cmd wheel zoom must hit content script view memo"
    );

    // Shift + wheel pans content without entering the content VM.
    let before_pan = presented(&rt, "proof.press");
    rt.wheel_event(
        WheelEvent::new(20.0, -30.0)
            .at(480.0, 320.0)
            .mods(Mods::SHIFT),
    );
    rt.frame(1.0 / 60.0);
    let after_pan = presented(&rt, "proof.press");
    assert_close(
        after_pan[0] - before_pan[0],
        20.0,
        0.5,
        "pan moves content x",
    );
    assert_close(
        after_pan[1] - before_pan[1],
        -30.0,
        0.5,
        "pan moves content y",
    );
    assert_eq!(
        rt.state.content().unwrap().vm_calls(),
        calls_before,
        "shift-wheel pan must hit content script view memo"
    );

    // Middle-button drag pans as well, still with no content script entry; the state file
    // updates on drag end.
    let store = ViewStore::new(paths.state.clone());
    let before_drag = presented(&rt, "proof.press");
    rt.pointer_move(20.0, 20.0);
    rt.button_down(20.0, 20.0, PointerButton::Middle);
    rt.pointer_move(60.0, 40.0);
    rt.frame(1.0 / 60.0);
    rt.button_up(60.0, 40.0, PointerButton::Middle);
    rt.frame(1.0 / 60.0);
    let after_drag = presented(&rt, "proof.press");
    assert_close(
        after_drag[0] - before_drag[0],
        40.0,
        1.0,
        "drag moves content x",
    );
    assert_close(
        after_drag[1] - before_drag[1],
        20.0,
        1.0,
        "drag moves content y",
    );
    assert_eq!(
        rt.state.content().unwrap().vm_calls(),
        calls_before,
        "host drag pan must hit script view memo"
    );
    let saved = store.load();
    let center = rt.state.camera.center();
    assert_close(saved.center_x, center[0], 1e-3, "persisted center x");
    assert_close(saved.center_y, center[1], 1e-3, "persisted center y");
    assert_close(saved.zoom, rt.state.camera.zoom(), 1e-3, "persisted zoom");

    // A camera-only poll still returns changed so the host view rerenders the wrapper.
    assert!(rt.state.camera.reset());
    let mut tx = rune::Tx::default();
    assert!(poll(&mut rt.state, 2.0, &mut tx));
    rt.invalidate();
    rt.frame(1.0 / 60.0);
    assert_rect_close(
        presented(&rt, "proof.press"),
        expected_screen_rect(&rt, PRESS_WORLD),
        0.5,
    );
    assert_rect_close(
        presented(&rt, &generated_node_key(element_id)),
        presented(&rt, CONTENT_KEY),
        0.5,
    );
    assert_eq!(
        rt.state.content().unwrap().vm_calls(),
        calls_before,
        "camera-only poll must not enter VM"
    );
}

#[test]
fn proof_content_rect_returns_after_equal_opposite_wheel_pairs() {
    let temp = TempDir::new("wheel-cancel-content");
    let tool = proof_dir(&temp);
    let paths = paths_with_tool(&temp, tool);
    write_config(&paths.config, &config_text("Cancel", "#4ade80", 4.0));
    let state = State::with_paths(paths);
    let mut rt = runtime(state, 960.0, 640.0);
    rt.frame(0.0);
    assert!(rt.state.camera.focus_point([75.0, -45.0], Some(1.75)));
    rt.frame(1.0 / 60.0);

    let cursor = [700.0, 180.0];
    let start_transform = rt.state.camera.view_transform();
    let start_zoom = start_transform.zoom();
    let start_center = start_transform.center();
    let start_world_anchor = start_transform.viewport_to_world(cursor);
    let start_rect = presented(&rt, "proof.press");

    // Equal opposite wheel pairs cancel through the native default wheel policy. The old linear
    // factor drifted by (1 + a)(1 - a) = 0.96 per +40/-40 pair, shrinking content cumulatively.
    rt.wheel_event(WheelEvent::new(0.0, 40.0).at(cursor[0], cursor[1]));
    rt.frame(1.0 / 60.0);
    assert_close(
        rt.state.camera.zoom(),
        start_zoom * wheel_factor(40.0),
        1e-4,
        "first wheel up zooms in",
    );
    rt.wheel_event(WheelEvent::new(0.0, -40.0).at(cursor[0], cursor[1]));
    rt.frame(1.0 / 60.0);

    for _ in 1..16 {
        rt.wheel_event(WheelEvent::new(0.0, 40.0).at(cursor[0], cursor[1]));
        rt.frame(1.0 / 60.0);
        rt.wheel_event(WheelEvent::new(0.0, -40.0).at(cursor[0], cursor[1]));
        rt.frame(1.0 / 60.0);
    }

    let end_transform = rt.state.camera.view_transform();
    assert_close(
        end_transform.zoom(),
        start_zoom,
        1e-4,
        "repeated equal opposite pairs return zoom",
    );
    assert_close(
        end_transform.center()[0],
        start_center[0],
        1e-3,
        "repeated equal opposite pairs return center x",
    );
    assert_close(
        end_transform.center()[1],
        start_center[1],
        1e-3,
        "repeated equal opposite pairs return center y",
    );
    let end_world_anchor = end_transform.viewport_to_world(cursor);
    assert_close(
        end_world_anchor[0],
        start_world_anchor[0],
        1e-3,
        "repeated equal opposite pairs return world anchor x",
    );
    assert_close(
        end_world_anchor[1],
        start_world_anchor[1],
        1e-3,
        "repeated equal opposite pairs return world anchor y",
    );
    let end_rect = presented(&rt, "proof.press");
    assert_rect_close(end_rect, start_rect, 0.5);
    assert_close(
        end_rect[2],
        start_rect[2],
        0.5,
        "content width returns without cumulative shrink",
    );
}

#[test]
fn camera_capability_module_commands_and_bad_args() {
    let temp = TempDir::new("camera-cap");
    let tool = temp.path().join("tool");
    fs::create_dir_all(&tool).unwrap();
    fs::write(
        tool.join("init.js"),
        r##"
const ui = require("@rune/ui");
const camera = require("@app/camera");
module.exports = {
  render() {
    return ui.box({ key: "probe.world", w: 1, h: 1 }, [
      ui.box({ key: "probe.box", pin: { left: 0, top: 0 }, w: 40, h: 20, fill: ui.hex("#60a5fa") }),
    ]);
  },
  info() { return camera.get(); },
  pan() { return camera.panBy(30, -10); },
  zoom() { return camera.zoomAt(480, 320, 2); },
  fit() { return camera.focusBounds(-50, -25, 100, 50, 10); },
  focus() { return camera.focusPoint(25, 35, 1.5); },
  reset() { return camera.reset(); },
  panMissing() { return camera.panBy(); },
  zoomBad() { return camera.zoomAt(480, 320, 0); },
  focusBad() { return camera.focusPoint("x", null, "bad"); },
  fitBad() { return camera.focusBounds(); },
};
"##,
    )
    .unwrap();
    let paths = paths_with_tool(&temp, tool);
    write_config(&paths.config, "{\"probe\":true}\n");
    let state = State::with_paths(paths.clone());
    assert!(
        state
            .logs()
            .iter()
            .all(|line| !line.contains("no function")),
        "optional exports must be quiet: {:?}",
        state.logs()
    );
    let mut rt = runtime(state, 960.0, 640.0);
    rt.frame(0.0);

    let query_bool = |rt: &Runtime<State>, export: &str| {
        rt.state
            .content()
            .unwrap()
            .query(export, [])
            .unwrap_or_else(|e| panic!("{export}: {e}"))
            .as_bool()
            .unwrap_or_else(|| panic!("{export} must return a boolean"))
    };
    let query = |rt: &Runtime<State>, export: &str| {
        rt.state
            .content()
            .unwrap()
            .query(export, [])
            .unwrap_or_else(|e| panic!("{export}: {e}"))
    };

    let info = query(&rt, "info");
    assert_close(data_f64(&info, "centerX") as f32, 0.0, 1e-3, "initial x");
    assert_close(data_f64(&info, "zoom") as f32, 1.0, 1e-3, "initial zoom");

    assert!(query_bool(&rt, "pan"));
    assert_eq!(rt.state.camera.center(), [-30.0, 10.0]);
    let saved = ViewStore::new(paths.state.clone()).load();
    assert_close(
        saved.center_x,
        -30.0,
        1e-4,
        "direct pan persisted immediately",
    );
    assert_close(
        saved.center_y,
        10.0,
        1e-4,
        "direct pan persisted immediately",
    );
    rt.frame(1.0 / 60.0);
    let moved = presented(&rt, "probe.box");
    let expected = rt.state.camera.world_to_viewport([0.0, 0.0]);
    assert_close(moved[0], expected[0], 0.5, "capability pan moves content x");
    assert_close(moved[1], expected[1], 0.5, "capability pan moves content y");
    assert_close(moved[2], 40.0, 0.5, "capability pan keeps width");

    assert!(query_bool(&rt, "zoom"));
    assert_close(rt.state.camera.zoom(), 2.0, 1e-4, "zoomAt factor");
    assert_eq!(rt.state.camera.center(), [-30.0, 10.0]);
    let saved = ViewStore::new(paths.state.clone()).load();
    assert_close(saved.zoom, 2.0, 1e-4, "direct zoomAt persisted immediately");
    rt.frame(1.0 / 60.0);
    let zoomed = presented(&rt, "probe.box");
    assert_close(zoomed[2], 80.0, 0.5, "capability zoom scales content width");

    assert!(query_bool(&rt, "fit"));
    assert_close(rt.state.camera.zoom(), 8.0, 1e-4, "fit bounds clamped max");
    assert_eq!(rt.state.camera.center(), [0.0, 0.0]);

    assert!(query_bool(&rt, "focus"));
    assert_eq!(rt.state.camera.center(), [25.0, 35.0]);
    assert_close(rt.state.camera.zoom(), 1.5, 1e-4, "focusPoint zoom");

    // Persistence sees the last camera command.
    let saved = ViewStore::new(paths.state.clone()).load();
    assert_eq!(saved.center_x, 25.0);
    assert_eq!(saved.center_y, 35.0);
    assert_eq!(saved.zoom, 1.5);

    assert!(query_bool(&rt, "reset"));
    assert_eq!(rt.state.camera.center(), [0.0, 0.0]);
    assert_eq!(rt.state.camera.zoom(), 1.0);
    assert!(!query_bool(&rt, "reset"));

    let transform = rt.state.camera.view_transform();
    for bad in ["panMissing", "zoomBad", "focusBad", "fitBad"] {
        assert!(!query_bool(&rt, bad), "{bad} must be a safe no-op");
    }
    assert_eq!(
        rt.state.camera.view_transform(),
        transform,
        "bad args leave camera unchanged"
    );
    rt.state.unmount_content();
    assert!(
        rt.state
            .logs()
            .iter()
            .all(|line| !line.contains("no function")),
        "missing optional lifecycle exports must be no-op: {:?}",
        rt.state.logs()
    );
}

#[test]
fn config_capability_get_and_signal_update_synthetic_script() {
    let temp = TempDir::new("config-cap");
    let tool = temp.path().join("tool");
    fs::create_dir_all(&tool).unwrap();
    fs::write(
        tool.join("init.js"),
        r#"
const ui = require("@rune/ui");
const config = require("@app/config");
let seen = null;
let fires = 0;
config.changed.Connect((next) => {
  seen = next;
  fires += 1;
});
module.exports = {
  render() {
    const current = config.get();
    const label = current && current.proof && typeof current.proof.label === "string"
      ? current.proof.label
      : "none";
    return ui.box({ w: 100, h: 40 }, [ui.text(label, { key: "probe.cfg" })]);
  },
  snapshot() { return config.get(); },
  seen() { return { value: seen, current: config.get() }; },
  fires() { return fires; },
  enter() { console.log("cfg:enter"); },
  ready() { console.log("cfg:ready"); },
};
"#,
    )
    .unwrap();
    let paths = paths_with_tool(&temp, tool);
    write_config(&paths.config, "{\"proof\":{\"label\":\"Alpha\"},\"n\":1}\n");
    let state = State::with_paths(paths.clone());
    let mut rt = runtime(state, 400.0, 200.0);
    rt.frame(0.0);
    assert_eq!(element_text(&rt, "probe.cfg"), "Alpha");
    assert_eq!(
        rt.state.logs().iter().filter(|l| *l == "cfg:enter").count(),
        1
    );
    assert_eq!(
        rt.state.logs().iter().filter(|l| *l == "cfg:ready").count(),
        1
    );
    let snap = rt.state.content().unwrap().query("snapshot", []).unwrap();
    assert_eq!(snap.get("proof").get("label").as_str(), Some("Alpha"));
    assert_eq!(snap.get("n").as_i64(), Some(1));
    assert_eq!(rt.state.config(), json!({"proof":{"label":"Alpha"},"n":1}));

    // Valid change: updates snapshot, fires signal with the new config, rerenders, no reload.
    write_config(&paths.config, "{\"proof\":{\"label\":\"Beta\"},\"n\":2}\n");
    rt.frame(1.0 / 60.0);
    assert_eq!(element_text(&rt, "probe.cfg"), "Beta");
    let fires = rt.state.content().unwrap().query("fires", []).unwrap();
    assert_eq!(fires.as_i64(), Some(1));
    let seen = rt.state.content().unwrap().query("seen", []).unwrap();
    assert_eq!(
        seen.get("value").get("proof").get("label").as_str(),
        Some("Beta")
    );
    assert_eq!(seen.get("current").get("n").as_i64(), Some(2));
    assert_eq!(rt.state.config(), json!({"proof":{"label":"Beta"},"n":2}));
    assert_eq!(rt.state.content().unwrap().reload_count(), 0);
    assert_eq!(rt.state.content().unwrap().metrics().reloads, 0);
    assert_eq!(
        rt.state.logs().iter().filter(|l| *l == "cfg:enter").count(),
        1
    );
    assert_eq!(
        rt.state.logs().iter().filter(|l| *l == "cfg:ready").count(),
        1
    );

    // Invalid JSON keeps last-good, logs once per bad text, does not fire or reload.
    write_config(&paths.config, "{ invalid");
    rt.frame(1.0 / 60.0);
    assert_eq!(element_text(&rt, "probe.cfg"), "Beta");
    assert_eq!(rt.state.config(), json!({"proof":{"label":"Beta"},"n":2}));
    assert_eq!(
        rt.state
            .content()
            .unwrap()
            .query("fires", [])
            .unwrap()
            .as_i64(),
        Some(1)
    );
    assert_eq!(log_count(&rt, "invalid config"), 1);
    let calls_before = rt.state.content().unwrap().vm_calls();
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);
    assert_eq!(log_count(&rt, "invalid config"), 1, "bad text logged once");
    assert_eq!(rt.state.content().unwrap().vm_calls(), calls_before);
    assert_eq!(rt.state.content().unwrap().reload_count(), 0);

    // Missing file keeps last-good and logs unreadable once; reappearing valid file recovers.
    fs::remove_file(&paths.config).unwrap();
    rt.frame(1.0 / 60.0);
    assert_eq!(element_text(&rt, "probe.cfg"), "Beta");
    assert_eq!(log_count(&rt, "config unreadable"), 1);
    rt.frame(1.0 / 60.0);
    assert_eq!(log_count(&rt, "config unreadable"), 1);

    write_config(&paths.config, "{\"proof\":{\"label\":\"Gamma\"}}\n");
    rt.frame(1.0 / 60.0);
    assert_eq!(element_text(&rt, "probe.cfg"), "Gamma");
    assert_eq!(
        rt.state
            .content()
            .unwrap()
            .query("fires", [])
            .unwrap()
            .as_i64(),
        Some(2)
    );
    assert_eq!(rt.state.config(), json!({"proof":{"label":"Gamma"}}));
    assert_eq!(rt.state.content().unwrap().reload_count(), 0);
    assert_eq!(rt.state.content().unwrap().metrics().reloads, 0);
}

#[test]
fn proof_config_changes_label_accent_loop_without_reload() {
    let temp = TempDir::new("proof-config");
    let tool = proof_dir(&temp);
    let paths = paths_with_tool(&temp, tool);
    write_config(&paths.config, &config_text("Milestone 1", "#4ade80", 4.0));
    let state = State::with_paths(paths.clone());
    let mut rt = runtime(state, 960.0, 640.0);
    rt.frame(0.0);
    click_press(&mut rt);
    click_key(&mut rt, "proof.copy.press");
    click_key(&mut rt, "proof.copy.press");
    assert!(element_text(&rt, "proof.label").contains("presses 1"));
    assert_eq!(
        element_text(&rt, "proof.copy.label"),
        "Milestone 1 \u{00b7} presses 2"
    );
    assert_single_proof_element(&rt.state, "Milestone 1", "#4ade80", 4.0, 1, 2);
    assert_eq!(element(&rt, "proof.spinner").fill, color_hex("#4ade80"));
    assert_eq!(
        element(&rt, "proof.copy.spinner").fill,
        color_hex("#4ade80")
    );

    // Spin period 4s: phase advances 1/4 cycle per second on both spinners.
    let phase0 = element(&rt, "proof.spinner")
        .loop_phase
        .expect("loop phase");
    let copy_phase0 = element(&rt, "proof.copy.spinner")
        .loop_phase
        .expect("copy loop phase");
    rt.frame(0.05);
    let phase1 = element(&rt, "proof.spinner")
        .loop_phase
        .expect("loop phase");
    let copy_phase1 = element(&rt, "proof.copy.spinner")
        .loop_phase
        .expect("copy loop phase");
    assert_close(
        (phase1 - phase0) as f32,
        0.05 / 4.0,
        0.01,
        "spin phase for 4s period",
    );
    assert_close(
        (copy_phase1 - copy_phase0) as f32,
        0.05 / 4.0,
        0.01,
        "copy spin phase for 4s period",
    );

    // Valid config change updates label, accent, and loop period with no script reload.
    write_config(&paths.config, &config_text("Second", "#f472b6", 2.0));
    rt.frame(0.0);
    let label = element_text(&rt, "proof.label");
    assert!(label.contains("Second"), "label after config: {label}");
    assert!(
        label.contains("presses 1"),
        "press count preserved: {label}"
    );
    assert_eq!(label, "Second \u{00b7} presses 1");
    let copy_label = element_text(&rt, "proof.copy.label");
    assert_eq!(copy_label, "Second \u{00b7} presses 2");
    for key in ["proof.spinner", "proof.copy.spinner"] {
        assert_eq!(element(&rt, key).fill, color_hex("#f472b6"), "{key} fill");
    }
    for key in ["proof.card", "proof.copy.card"] {
        assert_eq!(
            element(&rt, key).border_color,
            Some(color_hex("#f472b6")),
            "{key} border"
        );
    }
    for key in ["proof.press", "proof.copy.press"] {
        assert_eq!(element(&rt, key).fill, color_hex("#f472b6"), "{key} fill");
    }
    assert_single_proof_element(&rt.state, "Second", "#f472b6", 2.0, 1, 2);
    assert_eq!(rt.state.content().unwrap().reload_count(), 0);
    assert_eq!(rt.state.content().unwrap().metrics().reloads, 0);
    assert_eq!(log_count(&rt, "proof:enter"), 1);
    assert_eq!(log_count(&rt, "proof:ready"), 1);
    let phase_a = element(&rt, "proof.spinner")
        .loop_phase
        .expect("loop phase");
    let copy_phase_a = element(&rt, "proof.copy.spinner")
        .loop_phase
        .expect("copy loop phase");
    rt.frame(0.05);
    let phase_b = element(&rt, "proof.spinner")
        .loop_phase
        .expect("loop phase");
    let copy_phase_b = element(&rt, "proof.copy.spinner")
        .loop_phase
        .expect("copy loop phase");
    assert_close(
        (phase_b - phase_a) as f32,
        0.05 / 2.0,
        0.01,
        "spin phase for 2s period",
    );
    assert_close(
        (copy_phase_b - copy_phase_a) as f32,
        0.05 / 2.0,
        0.01,
        "copy spin phase for 2s period",
    );
    let config_info = rt
        .state
        .content()
        .unwrap()
        .query("configInfo", [])
        .expect("configInfo");
    assert_eq!(
        config_info.get("proof").get("label").as_str(),
        Some("Second")
    );
    assert_eq!(
        config_info.get("proof").get("accent").as_str(),
        Some("#f472b6")
    );
    assert_eq!(
        config_info.get("proof").get("spinSeconds").as_f64(),
        Some(2.0)
    );

    // Invalid JSON keeps last-good rendered output and does not enter the VM or reload.
    write_config(&paths.config, "{ definitely not json");
    let calls_before = rt.state.content().unwrap().vm_calls();
    rt.frame(1.0 / 60.0);
    assert_eq!(element_text(&rt, "proof.label"), label);
    assert_eq!(element(&rt, "proof.spinner").fill, color_hex("#f472b6"));
    assert_eq!(log_count(&rt, "invalid config"), 1);
    assert_eq!(rt.state.content().unwrap().vm_calls(), calls_before);
    rt.frame(1.0 / 60.0);
    assert_eq!(log_count(&rt, "invalid config"), 1);
    assert_eq!(rt.state.content().unwrap().reload_count(), 0);

    // Recovery after a valid fix.
    write_config(&paths.config, &config_text("Recovered", "#a78bfa", 1.0));
    rt.frame(0.0);
    let label = element_text(&rt, "proof.label");
    assert!(label.contains("Recovered"), "recovered label: {label}");
    assert!(label.contains("presses 1"));
    assert_eq!(
        element_text(&rt, "proof.copy.label"),
        "Recovered \u{00b7} presses 2"
    );
    assert_eq!(element(&rt, "proof.spinner").fill, color_hex("#a78bfa"));
    assert_eq!(
        element(&rt, "proof.copy.spinner").fill,
        color_hex("#a78bfa")
    );
    assert_single_proof_element(&rt.state, "Recovered", "#a78bfa", 1.0, 1, 2);
    assert_eq!(rt.state.content().unwrap().reload_count(), 0);
    assert_eq!(log_count(&rt, "proof:enter"), 1);
    assert_eq!(log_count(&rt, "proof:ready"), 1);
    click_press(&mut rt);
    assert!(element_text(&rt, "proof.label").contains("presses 2"));
    assert_eq!(
        element_text(&rt, "proof.copy.label"),
        "Recovered \u{00b7} presses 2"
    );
    assert_single_proof_element(&rt.state, "Recovered", "#a78bfa", 1.0, 2, 2);
    click_key(&mut rt, "proof.copy.press");
    assert_eq!(
        element_text(&rt, "proof.label"),
        "Recovered \u{00b7} presses 2"
    );
    assert_eq!(
        element_text(&rt, "proof.copy.label"),
        "Recovered \u{00b7} presses 3"
    );
    assert_single_proof_element(&rt.state, "Recovered", "#a78bfa", 1.0, 2, 3);
}

#[test]
fn hot_reload_preserves_state_and_camera_and_recovers_from_syntax_error() {
    let temp = TempDir::new("hot-reload");
    let tool = proof_dir(&temp);
    let paths = paths_with_tool(&temp, tool.clone());
    write_config(&paths.config, &config_text("Hot", "#4ade80", 4.0));
    let base_source = fs::read_to_string(tool.join("init.js")).expect("read proof source");
    let state = State::with_paths(paths.clone());
    let mut rt = runtime(state, 960.0, 640.0);
    rt.frame(0.0);
    click_press(&mut rt);
    click_press(&mut rt);
    click_key(&mut rt, "proof.copy.press");
    assert_eq!(element_text(&rt, "proof.label"), "Hot \u{00b7} presses 2");
    assert_eq!(
        element_text(&rt, "proof.copy.label"),
        "Hot \u{00b7} presses 1"
    );
    let old_element_id = assert_single_proof_element(&rt.state, "Hot", "#4ade80", 4.0, 2, 1);
    let content_id = rt.state.root_scene.content_id().expect("content node");

    // Change camera, then reload; camera and persisted view stay put.
    rt.wheel_event(WheelEvent::new(0.0, -40.0).at(480.0, 320.0));
    rt.frame(1.0 / 60.0);
    let camera_before = rt.state.camera.view_transform();
    let view_file_before = fs::read_to_string(&paths.state).expect("persisted camera state");
    let rect_before = presented(&rt, "proof.press");
    assert_eq!(log_count(&rt, "proof:exit"), 0);

    replace_press_text(&tool, "Reloaded", &base_source);
    rt.frame(1.0 / 60.0);
    let content = rt.state.content().unwrap();
    assert_eq!(content.reload_count(), 1);
    assert_eq!(content.metrics().reloads, 1);
    assert!(content.error().is_none());
    let logs = rt.state.logs();
    let enters: Vec<usize> = log_positions(&rt, "proof:enter");
    let readies: Vec<usize> = log_positions(&rt, "proof:ready");
    assert_eq!(enters.len(), 2, "reload must rerun enter: {logs:?}");
    assert_eq!(readies.len(), 2, "reload must rerun ready: {logs:?}");
    assert!(enters[0] < readies[0] && readies[0] < enters[1] && enters[1] < readies[1]);
    assert_eq!(log_count(&rt, "proof:exit"), 0, "reload must not exit");
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("Reloaded")),
        "reloaded source content should render"
    );
    assert_eq!(
        element_text(&rt, "proof.label"),
        "Hot \u{00b7} presses 2",
        "hot state must carry the original press count"
    );
    assert_eq!(
        element_text(&rt, "proof.copy.label"),
        "Hot \u{00b7} presses 1",
        "hot state must carry the copy press count"
    );
    let new_element_id = assert_single_proof_element(&rt.state, "Hot", "#4ade80", 4.0, 2, 1);
    assert_ne!(new_element_id, old_element_id);
    assert!(
        rt.state.root_scene.node(old_element_id).is_none(),
        "successful reload removes the old-generation Element"
    );
    assert_eq!(
        rt.state.root_scene.parent(new_element_id),
        Some(content_id),
        "new-generation Element reattaches under the same Content node"
    );
    assert_eq!(
        rt.state.camera.view_transform(),
        camera_before,
        "reload keeps camera"
    );
    assert_eq!(
        fs::read_to_string(&paths.state).expect("view state still exists"),
        view_file_before,
        "reload does not rewrite camera state"
    );
    assert_rect_close(presented(&rt, "proof.press"), rect_before, 0.5);

    // Broken source keeps the old VM/content/state, logs error, and does not retry on idle frames.
    fs::write(
        tool.join("init.js"),
        "module.exports = { render() { const = ; } };",
    )
    .unwrap();
    rt.frame(1.0 / 60.0);
    let content = rt.state.content().unwrap();
    assert_eq!(content.reload_count(), 1, "failed reload is not counted");
    assert_eq!(content.metrics().reloads, 1);
    assert!(content.error().is_none(), "old VM stays healthy");
    assert!(
        rt.state
            .logs()
            .iter()
            .any(|line| line.contains("content reload failed"))
    );
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("Reloaded")),
        "old rendered content kept after syntax error"
    );
    let log_len = rt.state.logs().len();
    for _ in 0..4 {
        rt.frame(1.0 / 60.0);
    }
    assert_eq!(
        rt.state.logs().len(),
        log_len,
        "bad snapshot must not retry/log repeatedly"
    );
    assert_eq!(rt.state.content().unwrap().reload_count(), 1);
    // The old VM and its Element stay live and clickable during the failed state.
    let live_after_failure = assert_single_proof_element(&rt.state, "Hot", "#4ade80", 4.0, 2, 1);
    assert_eq!(live_after_failure, new_element_id);
    click_press(&mut rt);
    assert_eq!(element_text(&rt, "proof.label"), "Hot \u{00b7} presses 3");
    assert_eq!(
        element_text(&rt, "proof.copy.label"),
        "Hot \u{00b7} presses 1"
    );
    assert_eq!(
        assert_single_proof_element(&rt.state, "Hot", "#4ade80", 4.0, 3, 1),
        new_element_id
    );

    // Fixing the file reloads and carries the latest hot state (3 presses).
    replace_press_text(&tool, "Fixed", &base_source);
    rt.frame(1.0 / 60.0);
    let content = rt.state.content().unwrap();
    assert_eq!(content.reload_count(), 2);
    assert_eq!(content.metrics().reloads, 2);
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("Fixed")),
        "fixed source renders"
    );
    assert_eq!(
        element_text(&rt, "proof.label"),
        "Hot \u{00b7} presses 3",
        "hot state carried from old VM for the original card"
    );
    assert_eq!(
        element_text(&rt, "proof.copy.label"),
        "Hot \u{00b7} presses 1",
        "hot state carried from old VM for the copy card"
    );
    let fixed_element_id = assert_single_proof_element(&rt.state, "Hot", "#4ade80", 4.0, 3, 1);
    assert_ne!(fixed_element_id, new_element_id);
    assert!(
        rt.state.root_scene.node(new_element_id).is_none(),
        "failed-generation Element removed after recovery reload"
    );
    assert_eq!(log_count(&rt, "proof:enter"), 3);
    assert_eq!(log_count(&rt, "proof:ready"), 3);
    assert_eq!(log_count(&rt, "proof:exit"), 0);
    assert_eq!(rt.state.camera.view_transform(), camera_before);

    rt.state.unmount_content();
    assert_eq!(log_count(&rt, "proof:exit"), 1);
    assert!(
        element_nodes(&rt.state).is_empty(),
        "unmount must remove the content-owned Element"
    );
}

#[test]
fn single_counter_hot_state_preserves_original_and_starts_copy_at_zero() {
    let temp = TempDir::new("legacy-hot-state");
    let tool = proof_dir(&temp);
    let paths = paths_with_tool(&temp, tool.clone());
    write_config(&paths.config, &config_text("Legacy", "#4ade80", 4.0));
    let base_source = fs::read_to_string(tool.join("init.js")).expect("read proof source");
    let legacy_source =
        base_source.replacen("return { presses, copyPresses };", "return { presses };", 1);
    assert_ne!(legacy_source, base_source, "legacy source must differ");
    fs::write(tool.join("init.js"), legacy_source).unwrap();
    let state = State::with_paths(paths);
    let mut rt = runtime(state, 960.0, 640.0);
    rt.frame(0.0);
    click_press(&mut rt);
    click_press(&mut rt);
    assert_eq!(
        element_text(&rt, "proof.label"),
        "Legacy \u{00b7} presses 2"
    );
    assert_eq!(
        element_text(&rt, "proof.copy.label"),
        "Legacy \u{00b7} presses 0"
    );
    assert_single_proof_element(&rt.state, "Legacy", "#4ade80", 4.0, 2, 0);

    // Reload from the single-counter VM into the current script: the original count is carried
    // and the new copy starts at 0.
    fs::write(tool.join("init.js"), &base_source).unwrap();
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.content().unwrap().reload_count(), 1);
    assert_eq!(
        element_text(&rt, "proof.label"),
        "Legacy \u{00b7} presses 2"
    );
    assert_eq!(
        element_text(&rt, "proof.copy.label"),
        "Legacy \u{00b7} presses 0"
    );
    assert_single_proof_element(&rt.state, "Legacy", "#4ade80", 4.0, 2, 0);

    // Later reloads carry both counters.
    click_key(&mut rt, "proof.copy.press");
    assert_eq!(
        element_text(&rt, "proof.copy.label"),
        "Legacy \u{00b7} presses 1"
    );
    replace_press_text(&tool, "Reloaded", &base_source);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.content().unwrap().reload_count(), 2);
    assert_eq!(
        element_text(&rt, "proof.label"),
        "Legacy \u{00b7} presses 2"
    );
    assert_eq!(
        element_text(&rt, "proof.copy.label"),
        "Legacy \u{00b7} presses 1"
    );
    assert_single_proof_element(&rt.state, "Legacy", "#4ade80", 4.0, 2, 1);

    // A saved invalid copyPresses is ignored (copy resets to 0) while presses is preserved.
    let invalid_copy_source = base_source.replacen(
        "return { presses, copyPresses };",
        "return { presses, copyPresses: -4 };",
        1,
    );
    assert_ne!(invalid_copy_source, base_source);
    fs::write(tool.join("init.js"), &invalid_copy_source).unwrap();
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.content().unwrap().reload_count(), 3);
    assert_eq!(
        element_text(&rt, "proof.label"),
        "Legacy \u{00b7} presses 2"
    );
    assert_eq!(
        element_text(&rt, "proof.copy.label"),
        "Legacy \u{00b7} presses 1"
    );
    fs::write(tool.join("init.js"), &base_source).unwrap();
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.content().unwrap().reload_count(), 4);
    assert_eq!(
        element_text(&rt, "proof.label"),
        "Legacy \u{00b7} presses 2"
    );
    assert_eq!(
        element_text(&rt, "proof.copy.label"),
        "Legacy \u{00b7} presses 0"
    );
    assert_single_proof_element(&rt.state, "Legacy", "#4ade80", 4.0, 2, 0);
}

#[test]
fn initial_compile_failure_shows_error_card_and_recovers() {
    let temp = TempDir::new("initial-fail");
    let tool = temp.path().join("tool");
    fs::create_dir_all(&tool).unwrap();
    fs::write(
        tool.join("init.js"),
        "module.exports = { render() { const = ; } };",
    )
    .unwrap();
    let paths = paths_with_tool(&temp, tool.clone());
    write_config(&paths.config, &config_text("Recovery", "#4ade80", 4.0));
    let state = State::with_paths(paths);
    assert!(state.content().is_some());
    {
        let content = state.content().unwrap();
        assert!(content.error().is_some(), "initial compile error recorded");
        assert_eq!(content.reload_count(), 0);
    }
    assert_eq!(
        state
            .logs()
            .iter()
            .filter(|line| line.contains("content failed to start"))
            .count(),
        1
    );
    let mut rt = runtime(state, 960.0, 640.0);
    rt.frame(0.0);
    assert!(
        rt.presented("proof.press").is_none(),
        "error card replaces proof content"
    );
    assert!(
        rt.presented("proof.copy.press").is_none(),
        "error card replaces the copy card too"
    );
    assert!(
        rt.elements().iter().any(|e| e.text.is_some()),
        "error card should render text"
    );
    assert!(
        element_nodes(&rt.state).is_empty(),
        "failed initial start runs no enter() and attaches no Element"
    );
    assert_eq!(log_count(&rt, "proof:enter"), 0);
    assert_eq!(log_count(&rt, "proof:ready"), 0);

    // Fixing init.js recovers on the next poll and then runs enter/ready.
    let proof_source = fs::read_to_string(repo_root().join("scripts/proof/init.js")).unwrap();
    fs::write(tool.join("init.js"), proof_source).unwrap();
    rt.frame(1.0 / 60.0);
    let content = rt.state.content().unwrap();
    assert_eq!(content.reload_count(), 1);
    assert!(content.error().is_none());
    assert!(rt.presented("proof.press").is_some());
    assert!(rt.presented("proof.copy.press").is_some());
    assert_eq!(log_count(&rt, "proof:enter"), 1);
    assert_eq!(log_count(&rt, "proof:ready"), 1);
    assert_eq!(log_count(&rt, "proof:exit"), 0);
    assert_eq!(
        element_text(&rt, "proof.label"),
        "Recovery \u{00b7} presses 0"
    );
    assert_eq!(
        element_text(&rt, "proof.copy.label"),
        "Recovery \u{00b7} presses 0"
    );
    assert_single_proof_element(&rt.state, "Recovery", "#4ade80", 4.0, 0, 0);
}

#[test]
fn native_animation_and_idle_poll_frames_do_not_enter_vm() {
    let temp = TempDir::new("idle-animation");
    let tool = proof_dir(&temp);
    let paths = paths_with_tool(&temp, tool);
    write_config(&paths.config, &config_text("Idle", "#4ade80", 4.0));
    let state = State::with_paths(paths);
    let mut rt = runtime(state, 960.0, 640.0);
    rt.frame(0.0);
    let phase0 = element(&rt, "proof.spinner")
        .loop_phase
        .expect("spinner loop");
    let copy_phase0 = element(&rt, "proof.copy.spinner")
        .loop_phase
        .expect("copy spinner loop");
    assert!(
        rt.presented_pose("proof.spinner")
            .expect("spinner pose")
            .moving()
    );
    assert!(
        rt.presented_pose("proof.copy.spinner")
            .expect("copy spinner pose")
            .moving()
    );
    let calls_before = rt.state.content().unwrap().vm_calls();
    let logs_before = rt.state.logs().len();
    for _ in 0..120 {
        rt.frame(1.0 / 120.0);
    }
    let phase1 = element(&rt, "proof.spinner")
        .loop_phase
        .expect("spinner loop");
    let copy_phase1 = element(&rt, "proof.copy.spinner")
        .loop_phase
        .expect("copy spinner loop");
    assert!(
        (phase1 - phase0).abs() > 0.1,
        "native loop should advance: {phase0} -> {phase1}"
    );
    assert!(
        (copy_phase1 - copy_phase0).abs() > 0.1,
        "copy native loop should advance: {copy_phase0} -> {copy_phase1}"
    );
    assert!(
        rt.presented_pose("proof.spinner")
            .expect("spinner pose")
            .moving()
    );
    assert!(
        rt.presented_pose("proof.copy.spinner")
            .expect("copy spinner pose")
            .moving()
    );
    assert_eq!(
        rt.state.content().unwrap().vm_calls(),
        calls_before,
        "idle animation frames and host file polling must not enter script VM"
    );
    assert_eq!(
        rt.state.logs().len(),
        logs_before,
        "idle frames log nothing"
    );
    assert_eq!(rt.state.content().unwrap().reload_count(), 0);
}

#[test]
fn camera_persists_with_content_and_survives_reload() {
    let temp = TempDir::new("camera-persist-content");
    let tool = proof_dir(&temp);
    let paths = paths_with_tool(&temp, tool.clone());
    write_config(&paths.config, &config_text("Persist", "#4ade80", 4.0));
    let base_source = fs::read_to_string(tool.join("init.js")).unwrap();
    let state = State::with_paths(paths.clone());
    let mut rt = runtime(state, 960.0, 640.0);
    rt.frame(0.0);
    rt.state.camera.focus_point([120.0, -45.0], Some(1.5));
    rt.frame(1.0 / 60.0);
    let transform = rt.state.camera.view_transform();
    assert_eq!(transform.center(), [120.0, -45.0]);
    assert_eq!(transform.zoom(), 1.5);
    assert!(paths.state.exists());
    let saved_text = fs::read_to_string(&paths.state).unwrap();
    assert_rect_close(
        presented(&rt, "proof.press"),
        expected_screen_rect(&rt, PRESS_WORLD),
        0.5,
    );

    // New State restores camera and mounts content with the restored transform.
    let restored = State::with_paths(paths.clone());
    assert_eq!(restored.camera.center(), [120.0, -45.0]);
    assert_eq!(restored.camera.zoom(), 1.5);
    assert!(restored.content().is_some());
    let mut rt2 = runtime(restored, 960.0, 640.0);
    rt2.frame(0.0);
    assert_rect_close(
        presented(&rt2, "proof.press"),
        expected_screen_rect(&rt2, PRESS_WORLD),
        0.5,
    );

    // Content reload leaves camera and persisted view untouched.
    replace_press_text(&tool, "Persisted", &base_source);
    rt2.frame(1.0 / 60.0);
    assert_eq!(rt2.state.content().unwrap().reload_count(), 1);
    assert_eq!(rt2.state.camera.view_transform(), transform);
    assert_eq!(fs::read_to_string(&paths.state).unwrap(), saved_text);
    assert_rect_close(
        presented(&rt2, "proof.press"),
        expected_screen_rect(&rt2, PRESS_WORLD),
        0.5,
    );
    assert!(
        rt2.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("Persisted"))
    );
}

#[test]
fn missing_optional_lifecycle_exports_are_quiet_noops() {
    let temp = TempDir::new("optional-lifecycle");
    let tool = temp.path().join("tool");
    fs::create_dir_all(&tool).unwrap();
    fs::write(
        tool.join("init.js"),
        r#"
const ui = require("@rune/ui");
module.exports = {
  render() {
    return ui.box({ key: "probe.world", w: 1, h: 1 }, [
      ui.text("plain", { key: "probe.plain" }),
    ]);
  },
};
"#,
    )
    .unwrap();
    let paths = paths_with_tool(&temp, tool);
    write_config(&paths.config, "{}\n");
    let state = State::with_paths(paths);
    let mut rt = runtime(state, 400.0, 200.0);
    rt.frame(0.0);
    assert_eq!(element_text(&rt, "probe.plain"), "plain");
    {
        let content = rt.state.content().unwrap();
        assert!(
            rt.state
                .logs()
                .iter()
                .all(|line| !line.contains("no function")),
            "host logs must not record missing optional exports: {:?}",
            rt.state.logs()
        );
        let script_log = content.log();
        assert!(
            script_log.iter().all(|line| line.level != LogLevel::Error),
            "missing optional exports must not remain as script errors: {script_log:?}"
        );
    }
    // Explicit unmount queries optional `exit` (also missing); both log views stay clean.
    let content = rt.state.content().unwrap();
    content.unmount();
    assert!(
        rt.state
            .logs()
            .iter()
            .all(|line| !line.contains("no function")),
        "host logs must stay quiet after missing exit: {:?}",
        rt.state.logs()
    );
    let script_log = content.log();
    assert!(
        script_log.iter().all(|line| line.level != LogLevel::Error),
        "missing optional exit must not remain as a script error: {script_log:?}"
    );
}

#[test]
fn error_card_fits_screen_space_at_default_and_panned_zoomed_camera() {
    let temp = TempDir::new("error-card-geometry");
    let tool = temp.path().join("tool");
    fs::create_dir_all(&tool).unwrap();
    fs::write(
        tool.join("init.js"),
        "module.exports = { render() { const = ; } };",
    )
    .unwrap();
    let paths = paths_with_tool(&temp, tool);
    write_config(&paths.config, "{}\n");
    let state = State::with_paths(paths);
    assert!(state.content().unwrap().error().is_some());
    assert!(state.camera.focus_point([640.0, -420.0], Some(2.5)));
    let mut rt = runtime(state, 960.0, 640.0);
    rt.frame(0.0);
    assert_eq!(rt.state.camera.zoom(), 2.5);
    assert_error_surface_fits(&rt, [0.0, 0.0, 960.0, 640.0], "panned/zoomed");

    assert!(rt.state.camera.reset());
    rt.invalidate();
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.camera.zoom(), 1.0);
    assert_error_surface_fits(&rt, [0.0, 0.0, 960.0, 640.0], "default");
}

#[test]
fn startup_error_card_reload_reconciles_lifecycle_and_reload_count() {
    let temp = TempDir::new("startup-card-reload");
    let tool = temp.path().join("tool");
    fs::create_dir_all(&tool).unwrap();
    fs::write(
        tool.join("init.js"),
        r#"
const config = require("@app/config");
if (!config.get() || config.get().allow !== true) {
  throw new Error("top-level blocked by config");
}
const ui = require("@rune/ui");
module.exports = {
  render() {
    return ui.box({ key: "probe.world", w: 1, h: 1 }, [
      ui.text("Startup recovered", { key: "probe.startup" }),
    ]);
  },
  enter() { console.log("card:enter"); },
  ready() { console.log("card:ready"); },
  exit() { console.log("card:exit"); },
};
"#,
    )
    .unwrap();
    let paths = paths_with_tool(&temp, tool);
    write_config(&paths.config, "{\"allow\":false}\n");
    let state = State::with_paths(paths.clone());
    assert!(state.content().unwrap().error().is_some());
    assert_eq!(state.content().unwrap().reload_count(), 0);
    assert!(state.camera.focus_point([500.0, -300.0], Some(2.0)));
    let mut rt = runtime(state, 960.0, 640.0);
    rt.frame(0.0);
    assert_error_surface_fits(&rt, [0.0, 0.0, 960.0, 640.0], "startup error panned");
    assert_eq!(log_count(&rt, "card:enter"), 0);
    assert_eq!(log_count(&rt, "card:ready"), 0);

    // Reset camera, fix config, then click the built-in error card Reload button.
    assert!(rt.state.camera.reset());
    rt.invalidate();
    rt.frame(1.0 / 60.0);
    assert_error_surface_fits(&rt, [0.0, 0.0, 960.0, 640.0], "startup error default");
    write_config(&paths.config, "{\"allow\":true}\n");
    rt.frame(1.0 / 60.0);
    assert!(rt.presented("js-reload").is_some());
    click_key(&mut rt, "js-reload");
    rt.frame(1.0 / 60.0);

    let content = rt.state.content().unwrap();
    assert!(content.error().is_none());
    assert_eq!(content.metrics().reloads, 1);
    assert_eq!(content.reload_count(), 1);
    assert_eq!(content.vm_calls() > 0, true);
    assert_eq!(log_count(&rt, "card:enter"), 1);
    assert_eq!(log_count(&rt, "card:ready"), 1);
    assert_eq!(log_count(&rt, "card:exit"), 0);
    assert_eq!(element_text(&rt, "probe.startup"), "Startup recovered");
    assert!(
        !rt.elements()
            .iter()
            .any(|element| element.key.as_deref() == Some("js-error") && !element.exiting),
        "error card replaced by content"
    );
    assert!(
        rt.state.logs().iter().position(|l| l == "card:enter")
            < rt.state.logs().iter().position(|l| l == "card:ready")
    );

    // Further idle polls must not rerun lifecycle hooks.
    for _ in 0..3 {
        rt.frame(1.0 / 60.0);
    }
    assert_eq!(log_count(&rt, "card:enter"), 1);
    assert_eq!(log_count(&rt, "card:ready"), 1);
    assert_eq!(rt.state.content().unwrap().reload_count(), 1);

    rt.state.unmount_content();
    assert_eq!(log_count(&rt, "card:exit"), 1);
}

#[test]
fn runtime_render_error_card_fits_and_card_reload_reruns_lifecycle() {
    let temp = TempDir::new("runtime-card-reload");
    let tool = temp.path().join("tool");
    fs::create_dir_all(&tool).unwrap();
    fs::write(
        tool.join("init.js"),
        r#"
const ui = require("@rune/ui");
module.exports = {
  render() {
    throw new Error("render boom");
  },
  enter() { console.log("rerender:enter"); },
  ready() { console.log("rerender:ready"); },
  exit() { console.log("rerender:exit"); },
};
"#,
    )
    .unwrap();
    let paths = paths_with_tool(&temp, tool);
    write_config(&paths.config, "{}\n");
    let state = State::with_paths(paths.clone());
    assert!(state.content().unwrap().error().is_none());
    assert!(state.camera.focus_point([-400.0, 250.0], Some(1.75)));
    let mut rt = runtime(state, 960.0, 640.0);
    rt.frame(0.0);
    assert_error_surface_fits(&rt, [0.0, 0.0, 960.0, 640.0], "render-error panned");
    assert_eq!(log_count(&rt, "rerender:enter"), 1);
    assert_eq!(log_count(&rt, "rerender:ready"), 1);
    assert_eq!(log_count(&rt, "rerender:exit"), 0);
    assert_eq!(rt.state.content().unwrap().reload_count(), 0);
    assert_eq!(rt.state.content().unwrap().error().is_some(), false);

    assert!(rt.state.camera.reset());
    rt.invalidate();
    rt.frame(1.0 / 60.0);
    assert_error_surface_fits(&rt, [0.0, 0.0, 960.0, 640.0], "render-error default");

    // Reload from the render-error card swaps the VM (render still throws); the host
    // reconciles the external reload on poll and reruns enter/ready with the same count.
    click_key(&mut rt, "js-reload");
    rt.frame(1.0 / 60.0);

    let content = rt.state.content().unwrap();
    assert!(content.error().is_none());
    assert_eq!(content.metrics().reloads, 1);
    assert_eq!(content.reload_count(), 1);
    assert_eq!(log_count(&rt, "rerender:enter"), 2);
    assert_eq!(log_count(&rt, "rerender:ready"), 2);
    assert_eq!(log_count(&rt, "rerender:exit"), 0);
    assert_error_surface_fits(&rt, [0.0, 0.0, 960.0, 640.0], "render-error after reload");

    rt.state.unmount_content();
    assert_eq!(log_count(&rt, "rerender:exit"), 1);
}

#[test]
fn healthy_console_error_render_and_camera_memo_hits_stay_world_transformed() {
    let temp = TempDir::new("console-error-healthy");
    let tool = temp.path().join("tool");
    fs::create_dir_all(&tool).unwrap();
    fs::write(
        tool.join("init.js"),
        r##"
const ui = require("@rune/ui");
module.exports = {
  render() {
    console.error("healthy render noise");
    return ui.box({ w: 1, h: 1 }, [
      ui.box({ key: "probe.console", pin: { left: 10, top: 20 }, w: 40, h: 20, fill: ui.hex("#60a5fa") }),
    ]);
  },
};
"##,
    )
    .unwrap();
    let paths = paths_with_tool(&temp, tool);
    write_config(&paths.config, "{}\n");
    let state = State::with_paths(paths);
    assert!(state.camera.focus_point([120.0, -40.0], Some(2.0)));
    let mut rt = runtime(state, 960.0, 640.0);
    rt.frame(0.0);

    assert!(
        rt.state
            .logs()
            .iter()
            .any(|line| line.contains("healthy render noise"))
    );
    assert!(!rt.state.content().unwrap().surface_is_error());
    assert!(
        !rt.elements()
            .iter()
            .any(|el| el.key.as_deref() == Some("js-error"))
    );
    let expected = expected_screen_rect(&rt, [10.0, 20.0, 40.0, 20.0]);
    assert_rect_close(presented(&rt, "probe.console"), expected, 0.5);
    assert!(
        presented(&rt, CONTENT_KEY) != [0.0, 0.0, 960.0, 640.0],
        "healthy content wrapper must keep camera transform"
    );

    // Camera-only frames hit the script surface memo; error classification must stay false
    // and the content must follow the camera rather than sticking in screen space.
    let calls_before = rt.state.content().unwrap().vm_calls();
    rt.wheel_event(WheelEvent::new(0.0, -30.0).at(480.0, 320.0));
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.content().unwrap().vm_calls(), calls_before);
    assert!(!rt.state.content().unwrap().surface_is_error());
    let expected = expected_screen_rect(&rt, [10.0, 20.0, 40.0, 20.0]);
    assert_rect_close(presented(&rt, "probe.console"), expected, 0.5);
    assert!(
        !rt.elements()
            .iter()
            .any(|el| el.key.as_deref() == Some("js-error"))
    );
}

#[test]
fn virtual_list_row_error_keeps_world_transform() {
    let temp = TempDir::new("row-error-healthy");
    let tool = temp.path().join("tool");
    fs::create_dir_all(&tool).unwrap();
    fs::write(
        tool.join("init.js"),
        r#"
const ui = require("@rune/ui");
module.exports = {
  render() {
    return ui.virtualList({
      key: "probe.list",
      w: 200,
      h: 120,
      count: 3,
      estimatedRowHeight: 40,
      version: 1,
      renderRow(i) {
        if (i === 1) throw new Error("row boom");
        return ui.box({ w: 200, h: 40 }, [ui.text("row " + i)]);
      },
    });
  },
};
"#,
    )
    .unwrap();
    let paths = paths_with_tool(&temp, tool);
    write_config(&paths.config, "{}\n");
    let state = State::with_paths(paths);
    assert!(state.camera.focus_point([60.0, -20.0], Some(1.5)));
    let mut rt = runtime(state, 960.0, 640.0);
    rt.frame(0.0);

    assert!(rt.state.logs().iter().any(|line| line.contains("row boom")));
    assert!(!rt.state.content().unwrap().surface_is_error());
    assert!(
        !rt.elements()
            .iter()
            .any(|el| el.key.as_deref() == Some("js-error"))
    );
    let expected = expected_screen_rect(&rt, [0.0, 0.0, 200.0, 120.0]);
    assert_rect_close(presented(&rt, "js:content:render"), expected, 1.0);
    assert!(
        presented(&rt, CONTENT_KEY) != [0.0, 0.0, 960.0, 640.0],
        "row-error content wrapper must keep camera transform"
    );
}

#[test]
fn repeated_render_errors_stay_screen_space_past_log_ring_capacity() {
    let temp = TempDir::new("repeated-render-error");
    let tool = temp.path().join("tool");
    fs::create_dir_all(&tool).unwrap();
    fs::write(
        tool.join("init.js"),
        r#"
const ui = require("@rune/ui");
module.exports = {
  render() {
    throw new Error("repeat boom");
  },
};
"#,
    )
    .unwrap();
    let paths = paths_with_tool(&temp, tool);
    write_config(&paths.config, "{}\n");
    let state = State::with_paths(paths);
    assert!(state.camera.focus_point([300.0, -200.0], Some(1.5)));
    let mut rt = runtime(state, 960.0, 640.0);
    rt.frame(0.0);
    assert_error_surface_fits(&rt, [0.0, 0.0, 960.0, 640.0], "repeat error initial");
    for _ in 0..270 {
        rt.invalidate();
        rt.frame(0.0);
    }
    let content = rt.state.content().unwrap();
    assert!(
        content.surface_is_error(),
        "repeated errors must remain classified"
    );
    assert!(content.metrics().renders >= 270);
    assert_error_surface_fits(&rt, [0.0, 0.0, 960.0, 640.0], "repeat error saturated log");
}

#[test]
fn framework_reload_reconciles_before_script_poll_timer() {
    let temp = TempDir::new("reload-order");
    let tool = temp.path().join("tool");
    fs::create_dir_all(&tool).unwrap();
    fs::write(
        tool.join("init.js"),
        r#"
const config = require("@app/config");
if (!config.get() || config.get().allow !== true) {
  throw new Error("blocked until config");
}
setTimeout(() => { console.log("order:timer"); }, 0);
const ui = require("@rune/ui");
module.exports = {
  render() {
    return ui.box({ key: "probe.world", w: 1, h: 1 }, [
      ui.text("ordered", { key: "probe.ordered" }),
    ]);
  },
  enter() { console.log("order:enter"); },
  ready() { console.log("order:ready"); },
  exit() { console.log("order:exit"); },
};
"#,
    )
    .unwrap();
    let paths = paths_with_tool(&temp, tool);
    write_config(&paths.config, "{\"allow\":false}\n");
    let state = State::with_paths(paths.clone());
    let mut rt = runtime(state, 960.0, 640.0);
    rt.frame(0.0);
    assert!(rt.presented("js-reload").is_some());
    assert_eq!(log_count(&rt, "order:enter"), 0);
    assert_eq!(log_count(&rt, "order:ready"), 0);

    write_config(&paths.config, "{\"allow\":true}\n");
    rt.frame(1.0 / 60.0);
    click_key(&mut rt, "js-reload");
    for _ in 0..3 {
        rt.frame(1.0 / 60.0);
    }
    let logs = rt.state.logs();
    let enter = logs
        .iter()
        .position(|line| line == "order:enter")
        .unwrap_or_else(|| panic!("missing enter log: {logs:?}"));
    let ready = logs
        .iter()
        .position(|line| line == "order:ready")
        .unwrap_or_else(|| panic!("missing ready log: {logs:?}"));
    let timer = logs
        .iter()
        .position(|line| line == "order:timer")
        .unwrap_or_else(|| panic!("missing timer log: {logs:?}"));
    assert!(enter < ready, "enter before ready: {logs:?}");
    assert!(
        ready < timer,
        "enter/ready must precede reloaded-VM timers: {logs:?}"
    );
    assert_eq!(log_count(&rt, "order:enter"), 1);
    assert_eq!(log_count(&rt, "order:ready"), 1);
    assert_eq!(rt.state.content().unwrap().reload_count(), 1);
    assert_eq!(element_text(&rt, "probe.ordered"), "ordered");
}

#[test]
fn paths_cli_tool_argument_parses_and_takes_precedence() {
    let args = vec!["--tool".to_owned(), "/tmp/tool-a".to_owned()];
    assert_eq!(
        hippocompass_host::paths::parse_tool_arg(&args),
        Some(PathBuf::from("/tmp/tool-a"))
    );
    let args = vec!["--other".to_owned(), "--tool=/tmp/tool-b".to_owned()];
    assert_eq!(
        hippocompass_host::paths::parse_tool_arg(&args),
        Some(PathBuf::from("/tmp/tool-b"))
    );
    assert_eq!(
        hippocompass_host::paths::parse_tool_arg(&["--tool".to_owned()]),
        None
    );
    let root = std::path::Path::new("/tmp/hippocompass-cli-root");
    let paths =
        Paths::from_env_at_and_args(root, &["--tool".to_owned(), "/tmp/cli-tool".to_owned()]);
    assert_eq!(paths.tool, Some(PathBuf::from("/tmp/cli-tool")));
    assert_eq!(paths.config, root.join("config.json"));
}
