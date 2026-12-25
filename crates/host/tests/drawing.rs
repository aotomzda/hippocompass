mod common;

use std::fs;

use common::{TempDir, assert_close};
use hippocompass_host::bindings::{
    BindingButton, ClickAction, DragAction, InputBindings, parse_input_bindings,
};
use hippocompass_host::drawing::{
    CenterlineSegment, DEFAULT_STREAMLINE, DEFAULT_STROKE_OPACITY, DEFAULT_STROKE_WIDTH,
    DrawingDocument, STREAMLINE_ALPHA, SmoothedCenterline, Stroke, StrokeColor, StrokeStyle,
    StrokeVariability, filter_centerline, smoothed_centerline,
};
use hippocompass_host::paths::Paths;
use hippocompass_host::scene::NodeId;
use hippocompass_host::view::{
    BACKGROUND_KEY, GRID_KEY, INK_ACTIVE_KEY, INK_COMPLETED_KEY, INK_KEY, MENU_KEY, SELECTION_KEY,
    VIEWPORT_KEY, ink_shape,
};
use hippocompass_host::viewport::{Rect, ViewTransform};
use hippocompass_host::{State, poll, view};
use rune::shape::Op;
use rune::{
    Color, Env, LineCap, PointerButton, PointerKind, PointerMetrics, Runtime, Shape, TouchPhase,
};
use rune_psychoscript::Data;
use serde_json::{Value, json};

const DRAWING_SOURCE: &str = include_str!("fixtures/drawing.js");

fn write_config(path: &std::path::Path, text: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("create config dir");
    }
    fs::write(path, text).expect("write config");
}

fn runtime_with_env(state: State, dark: bool) -> Runtime<State> {
    let mut rt = Runtime::new(state, view, (960.0, 640.0), Env::new(dark, 1.0));
    rt.poll = Some(poll);
    rt
}

fn runtime(state: State) -> Runtime<State> {
    runtime_with_env(state, true)
}

fn empty_rt(tag: &str, config_text: &str) -> (TempDir, Runtime<State>) {
    let temp = TempDir::new(tag);
    let paths = temp.paths();
    write_config(&paths.config, config_text);
    let state = State::with_paths(paths);
    let mut rt = runtime(state);
    rt.frame(0.0);
    (temp, rt)
}

fn paths_with_tool(temp: &TempDir, tool: std::path::PathBuf) -> Paths {
    let mut paths = temp.paths();
    paths.tool = Some(tool);
    paths
}

fn content_rt(tag: &str, config_text: &str) -> (TempDir, Runtime<State>) {
    let temp = TempDir::new(tag);
    let tool = temp.path().join("tool");
    common::write_fixture_tool(&tool, DRAWING_SOURCE);
    let paths = paths_with_tool(&temp, tool);
    write_config(&paths.config, config_text);
    let state = State::with_paths(paths);
    let mut rt = runtime(state);
    rt.frame(0.0);
    (temp, rt)
}

fn query_json(state: &State, export: &str, args: Vec<Data>) -> Value {
    state
        .content()
        .expect("mounted content")
        .query(export, args)
        .unwrap_or_else(|error| panic!("query {export} failed: {error}"))
        .to_json()
}

fn content_id(rt: &Runtime<State>) -> NodeId {
    rt.state.root_scene.content_id().expect("content node")
}

fn rect_json(bounds: Rect) -> Value {
    json!({
        "x": bounds.x,
        "y": bounds.y,
        "width": bounds.width,
        "height": bounds.height,
    })
}

fn attach(
    rt: &Runtime<State>,
    parent: NodeId,
    export: &str,
    props: Value,
    bounds: Option<Rect>,
) -> NodeId {
    let bounds_value = bounds.map(rect_json).unwrap_or(Value::Null);
    let result = query_json(
        &rt.state,
        "attachElement",
        vec![
            Data::Integer(parent.0 as i64),
            Data::from(export),
            Data::from_json(&props),
            Data::from_json(&bounds_value),
        ],
    );
    NodeId(
        result
            .as_u64()
            .unwrap_or_else(|| panic!("attachElement({export}) failed: {result}")),
    )
}

fn keys(rt: &Runtime<State>) -> Vec<String> {
    rt.elements()
        .into_iter()
        .filter_map(|element| element.key)
        .collect()
}

fn has_key(rt: &Runtime<State>, key: &str) -> bool {
    keys(rt).iter().any(|candidate| candidate == key)
}

fn key_index(rt: &Runtime<State>, key: &str) -> usize {
    keys(rt)
        .iter()
        .position(|candidate| candidate == key)
        .unwrap_or_else(|| panic!("missing key {key}; keys: {:?}", keys(rt)))
}

fn advance(rt: &mut Runtime<State>, dt: f64) {
    let mut remaining = dt;
    while remaining > 1e-9 {
        let step = remaining.min(0.05);
        rt.frame(step);
        remaining -= step;
    }
}

fn world_points(stroke: &Stroke) -> Vec<[f32; 2]> {
    stroke.points.clone()
}

fn assert_point_close(actual: [f32; 2], expected: [f32; 2], label: &str) {
    assert_close(actual[0], expected[0], 1e-3, &format!("{label} x"));
    assert_close(actual[1], expected[1], 1e-3, &format!("{label} y"));
}

fn draw_stroke(doc: &mut DrawingDocument, points: &[[f32; 2]], style: StrokeStyle) -> u64 {
    assert!(!points.is_empty());
    assert!(doc.begin(points[0], style));
    for &point in &points[1..] {
        assert!(doc.extend(point));
    }
    doc.finish().expect("finished stroke")
}

fn stroke_points(shape: &Shape, index: usize) -> &[[f32; 2]] {
    let Op::Stroke { points, .. } = &shape.ops[index] else {
        panic!("expected stroke op at index {index}");
    };
    points
}

fn point_segment_distance(point: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let ab = [b[0] - a[0], b[1] - a[1]];
    let ap = [point[0] - a[0], point[1] - a[1]];
    let len2 = ab[0] * ab[0] + ab[1] * ab[1];
    let t = if len2 > 0.0 {
        ((ap[0] * ab[0] + ap[1] * ab[1]) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let closest = [a[0] + ab[0] * t, a[1] + ab[1] * t];
    (point[0] - closest[0]).hypot(point[1] - closest[1])
}

/// Distance from `point` to a dense world-space polyline approximation of `curve`.
fn distance_to_smoothed_curve(point: [f32; 2], curve: &SmoothedCenterline) -> f32 {
    const SAMPLES: usize = 256;
    let mut min = f32::INFINITY;
    let mut current = curve.start;
    for segment in &curve.segments {
        match *segment {
            CenterlineSegment::Line { to } => {
                min = min.min(point_segment_distance(point, current, to));
                current = to;
            }
            CenterlineSegment::Quad { control, to } => {
                let mut prev = current;
                for step in 1..=SAMPLES {
                    let t = step as f32 / SAMPLES as f32;
                    let u = 1.0 - t;
                    let sample = [
                        u * u * current[0] + 2.0 * u * t * control[0] + t * t * to[0],
                        u * u * current[1] + 2.0 * u * t * control[1] + t * t * to[1],
                    ];
                    min = min.min(point_segment_distance(point, prev, sample));
                    prev = sample;
                }
                current = to;
            }
        }
    }
    min
}

#[test]
fn drawing_document_begin_extend_dedupe_nonfinite_ids_commit_and_cancel() {
    let mut doc = DrawingDocument::new();
    assert_eq!(doc, DrawingDocument::default());
    assert!(doc.is_empty());
    assert!(!doc.has_ink());
    assert_eq!(doc.to_json(), json!({"strokes": []}));

    // Non-finite begin points are ignored without allocating an active stroke or id.
    let style = StrokeStyle::theme_default(false);
    assert!(!doc.begin([f32::NAN, 0.0], style));
    assert!(!doc.begin([0.0, f32::INFINITY], style));
    assert!(doc.active_stroke().is_none());
    assert!(doc.is_empty());
    assert_eq!(doc.revision(), 0);

    // Begin starts an in-progress stroke whose id is reserved; completed list stays empty.
    assert!(doc.begin([0.0, 0.0], style));
    let active = doc.active_stroke().expect("active stroke");
    assert_eq!(active.id, 1);
    assert_eq!(active.points, vec![[0.0, 0.0]]);
    assert!(
        doc.strokes().is_empty(),
        "active stroke is not completed yet"
    );
    assert!(doc.has_ink());
    assert!(!doc.is_empty());

    // A second begin while a stroke is active is ignored (no id consumed).
    assert!(!doc.begin([5.0, 5.0], style));
    assert_eq!(doc.active_stroke().expect("active").id, 1);

    // Extend ignores non-finite points and points identical to the current last sample.
    assert!(!doc.extend([0.0, 0.0]));
    assert!(!doc.extend([f32::NAN, 3.0]));
    assert!(!doc.extend([3.0, f32::NEG_INFINITY]));
    assert!(doc.extend([10.0, 5.0]));
    assert!(!doc.extend([10.0, 5.0]));
    assert!(doc.extend([20.0, 10.0]));
    assert_eq!(
        doc.active_stroke().expect("active").points,
        vec![[0.0, 0.0], [10.0, 5.0], [20.0, 10.0]]
    );

    // Cancel discards the in-progress stroke atomically; its id is never reused.
    let revision_before_cancel = doc.revision();
    assert!(doc.cancel());
    assert!(doc.revision() > revision_before_cancel);
    assert!(doc.active_stroke().is_none());
    assert!(doc.strokes().is_empty());
    assert!(!doc.has_ink());
    assert!(!doc.cancel(), "cancel without active stroke is a no-op");

    // Finish commits one completed stroke atomically with a monotonic unique id.
    assert!(doc.begin([1.0, 1.0], style));
    assert_eq!(doc.active_stroke().expect("active").id, 2);
    assert!(doc.extend([2.0, 2.0]));
    let revision_before_finish = doc.revision();
    assert_eq!(doc.finish(), Some(2));
    assert!(doc.revision() > revision_before_finish);
    assert!(doc.active_stroke().is_none());
    assert_eq!(doc.strokes().len(), 1);
    assert_eq!(doc.strokes()[0].id, 2);
    assert_eq!(
        world_points(&doc.strokes()[0]),
        vec![[1.0, 1.0], [2.0, 2.0]]
    );
    assert_eq!(
        doc.finish(),
        None,
        "finish without active stroke is a no-op"
    );

    // A direct finish commits even a single-point active stroke atomically.
    assert!(doc.begin([3.0, 3.0], style));
    assert_eq!(doc.finish(), Some(3));
    assert_eq!(doc.strokes().len(), 2);
    assert_eq!(doc.strokes()[1].id, 3);
    assert_eq!(world_points(&doc.strokes()[1]), vec![[3.0, 3.0]]);
    assert_eq!(doc.to_json()["strokes"].as_array().unwrap().len(), 2);
}

#[test]
fn completed_revision_bumps_only_when_finish_commits_a_stroke() {
    let style = StrokeStyle::default();
    let mut doc = DrawingDocument::new();
    assert_eq!(doc.completed_revision(), 0);

    // Failed begin, begin, extend, and cancel never bump completed_revision; total revision
    // keeps its existing begin/extend/cancel semantics.
    assert!(!doc.begin([f32::NAN, 0.0], style));
    assert_eq!(doc.completed_revision(), 0);
    assert_eq!(doc.revision(), 0);
    assert!(doc.begin([0.0, 0.0], style));
    assert_eq!(doc.completed_revision(), 0);
    assert_eq!(doc.revision(), 1);
    assert!(doc.extend([10.0, 0.0]));
    assert_eq!(doc.completed_revision(), 0);
    assert_eq!(doc.revision(), 2);
    let revision_before_noop = doc.revision();
    assert!(!doc.extend([10.0, 0.0]));
    assert_eq!(doc.revision(), revision_before_noop);
    assert_eq!(doc.completed_revision(), 0);
    assert!(doc.cancel());
    assert_eq!(doc.completed_revision(), 0);
    assert!(doc.revision() > revision_before_noop);

    // Finish commits atomically and bumps completed_revision (and total revision).
    assert!(doc.begin([1.0, 1.0], style));
    assert!(doc.extend([2.0, 2.0]));
    let revision_before_finish = doc.revision();
    assert_eq!(doc.finish(), Some(2));
    assert_eq!(doc.completed_revision(), 1);
    assert!(doc.revision() > revision_before_finish);
    let revision_after_finish = doc.revision();

    // Finish without an active stroke is a no-op for both revisions.
    assert_eq!(doc.finish(), None);
    assert_eq!(doc.completed_revision(), 1);
    assert_eq!(doc.revision(), revision_after_finish);

    // A single-point finished stroke still commits and bumps completed_revision.
    assert!(doc.begin([3.0, 3.0], style));
    assert_eq!(doc.completed_revision(), 1);
    assert_eq!(doc.finish(), Some(3));
    assert_eq!(doc.completed_revision(), 2);
    assert_eq!(doc.strokes().len(), 2);
    assert_eq!(doc.to_json()["strokes"].as_array().unwrap().len(), 2);

    // A canceled stroke after a commit leaves completed_revision unchanged.
    assert!(doc.begin([4.0, 4.0], style));
    assert!(doc.extend([5.0, 5.0]));
    assert!(doc.cancel());
    assert_eq!(doc.completed_revision(), 2);
}

#[test]
fn stroke_records_store_pressure_simulation_style_and_serializable_json() {
    let style = StrokeStyle {
        color: StrokeColor {
            r: 0.1,
            g: 0.2,
            b: 0.3,
            a: 0.9,
        },
        width: 3.5,
        opacity: 0.75,
        variability: StrokeVariability::Variable,
        streamline: 0.25,
    };
    let mut doc = DrawingDocument::new();
    assert!(doc.begin([0.0, 0.0], style));
    assert!(doc.extend([4.0, 4.0]));
    assert_eq!(doc.finish(), Some(1));
    let stroke = &doc.strokes()[0];
    assert_eq!(stroke.id, 1);
    assert_eq!(stroke.points, vec![[0.0, 0.0], [4.0, 4.0]]);
    assert!(
        stroke.pressures.is_empty(),
        "mouse input has no hardware pressure"
    );
    assert!(
        stroke.simulate_pressure,
        "mouse pressure is simulated/unavailable"
    );
    assert_eq!(stroke.style, style);
    let record = stroke.to_json();
    assert_eq!(record["id"], json!(1));
    assert_eq!(record["points"], json!([[0.0, 0.0], [4.0, 4.0]]));
    assert_eq!(record["pressures"], json!([]));
    assert_eq!(record["simulatePressure"], json!(true));
    assert_eq!(record["style"]["width"], json!(3.5));
    assert_eq!(record["style"]["opacity"], json!(0.75));
    assert_eq!(record["style"]["variability"], json!("variable"));
    assert_eq!(record["style"]["streamline"], json!(0.25));
    assert_eq!(record["style"]["color"], style.color.to_json());
    assert_eq!(doc.to_json()["strokes"][0], record);

    // Pressure samples and the simulated flag are plain retained fields for future pens.
    let pen = Stroke {
        id: 9,
        points: vec![[0.0, 0.0], [1.0, 1.0]],
        pressures: vec![0.25, 0.8],
        simulate_pressure: false,
        style,
    };
    let pen_json = pen.to_json();
    assert_close(
        pen_json["pressures"][0].as_f64().unwrap() as f32,
        0.25,
        1e-6,
        "pressure 0",
    );
    assert_close(
        pen_json["pressures"][1].as_f64().unwrap() as f32,
        0.8,
        1e-6,
        "pressure 1",
    );
    assert_eq!(pen_json["simulatePressure"], json!(false));
}

#[test]
fn default_stroke_style_is_concrete_theme_color_captured_at_stroke_start() {
    for dark in [false, true] {
        let style = StrokeStyle::theme_default(dark);
        assert_eq!(style.width, DEFAULT_STROKE_WIDTH);
        assert_eq!(style.width, 2.0);
        assert_eq!(style.opacity, DEFAULT_STROKE_OPACITY);
        assert_eq!(style.opacity, 1.0);
        assert_eq!(style.variability, StrokeVariability::Constant);
        assert_eq!(style.streamline, DEFAULT_STREAMLINE);
        assert_eq!(style.streamline, 0.5);
        let expected = Color::clone(&rune::tok::theme(dark).text);
        assert_eq!(style.color, StrokeColor::from_rune(expected));
        assert_eq!(style.color.a, 1.0);
    }
    assert_ne!(
        StrokeStyle::theme_default(false).color,
        StrokeStyle::theme_default(true).color,
        "theme-derived colors differ between light and dark"
    );

    // The view caches the environment's system-dark flag; State::draw_begin captures the
    // concrete theme color once into the stroke record and rendering uses the stored color.
    for dark in [false, true] {
        let temp = TempDir::new(if dark {
            "drawing-dark"
        } else {
            "drawing-light"
        });
        let paths = temp.paths();
        write_config(&paths.config, "{}\n");
        let state = State::with_paths(paths);
        let mut rt = runtime_with_env(state, dark);
        rt.frame(0.0);
        assert!(rt.state.draw_begin([0.0, 0.0]));
        let expected = StrokeStyle::theme_default(dark).color;
        let active = rt
            .state
            .drawing
            .active_stroke()
            .expect("active stroke style");
        assert_eq!(active.style.color, expected);
        assert_eq!(active.simulate_pressure, true);
        assert!(active.pressures.is_empty());
        rt.state.draw_finish();
        assert_eq!(rt.state.drawing.strokes()[0].style.color, expected);
    }
}

#[test]
fn ink_overlay_present_only_with_strokes_and_tracks_active_and_completed_strokes() {
    let (_temp, mut rt) = empty_rt("drawing-empty-overlay", "{}\n");
    assert_eq!(keys(&rt), vec![VIEWPORT_KEY, BACKGROUND_KEY, GRID_KEY]);
    assert!(!has_key(&rt, INK_KEY));
    assert!(ink_shape(&rt.state.drawing, &rt.state.camera.view_transform()).is_none());

    // A stationary primary click selects/does nothing and leaves no stroke or ink overlay.
    rt.pointer_move(480.0, 320.0);
    rt.pointer_down(480.0, 320.0);
    rt.pointer_up(480.0, 320.0);
    rt.frame(1.0 / 60.0);
    assert_eq!(keys(&rt), vec![VIEWPORT_KEY, BACKGROUND_KEY, GRID_KEY]);
    assert!(rt.state.drawing.strokes().is_empty());
    assert!(rt.state.drawing.active_stroke().is_none());

    // An active stroke with one point renders the overlay container while it is in progress,
    // with no geometry child canvas.
    assert!(rt.state.draw_begin([0.0, 0.0]));
    rt.frame(1.0 / 60.0);
    assert!(has_key(&rt, INK_KEY));
    assert!(!has_key(&rt, INK_COMPLETED_KEY));
    assert!(!has_key(&rt, INK_ACTIVE_KEY));
    assert!(rt.state.drawing.strokes().is_empty());
    assert!(rt.state.draw_cancel());
    rt.frame(1.0 / 60.0);
    assert!(!has_key(&rt, INK_KEY));
    assert_eq!(keys(&rt), vec![VIEWPORT_KEY, BACKGROUND_KEY, GRID_KEY]);

    // A completed stroke renders the overlay container with a completed child layer; a
    // canceled active stroke keeps it from the earlier completed stroke but an overlay with
    // only a canceled stroke is absent.
    assert!(rt.state.draw_begin([0.0, 0.0]));
    assert!(rt.state.draw_extend([40.0, 20.0]));
    assert_eq!(rt.state.draw_finish(), Some(3));
    rt.frame(1.0 / 60.0);
    assert!(has_key(&rt, INK_KEY));
    assert!(has_key(&rt, INK_COMPLETED_KEY));
    assert!(!has_key(&rt, INK_ACTIVE_KEY));
    assert_eq!(rt.state.drawing.strokes().len(), 1);

    // Canceled active stroke never appears in the view: start fresh empty workspace.
    let (_temp2, mut rt2) = empty_rt("drawing-cancel-overlay", "{}\n");
    assert!(rt2.state.draw_begin([0.0, 0.0]));
    assert!(rt2.state.draw_extend([30.0, 0.0]));
    rt2.frame(1.0 / 60.0);
    assert!(has_key(&rt2, INK_KEY));
    assert!(has_key(&rt2, INK_ACTIVE_KEY));
    assert!(!has_key(&rt2, INK_COMPLETED_KEY));
    assert!(rt2.state.draw_cancel());
    rt2.frame(1.0 / 60.0);
    assert!(!has_key(&rt2, INK_KEY));
    assert_eq!(keys(&rt2), vec![VIEWPORT_KEY, BACKGROUND_KEY, GRID_KEY]);
}

#[test]
fn ink_overlay_order_noninteractive_and_does_not_block_selection_or_controls() {
    let (_temp, mut rt) = content_rt("drawing-overlay-order", "{}\n");
    let content = content_id(&rt);
    let box_id = attach(
        &rt,
        content,
        "renderDraggable",
        json!({"x": -40.0, "y": -20.0, "w": 80.0, "h": 40.0}),
        Some(Rect::new(-50.0, -30.0, 100.0, 60.0)),
    );
    rt.frame(1.0 / 60.0);

    // Draw an ink stroke across the content area and select the Element, then open the menu.
    assert!(rt.state.draw_begin([-100.0, -100.0]));
    assert!(rt.state.draw_extend([100.0, 100.0]));
    assert!(rt.state.draw_finish().is_some());
    rt.state.select_node(Some(box_id)).unwrap();
    rt.frame(1.0 / 60.0);
    assert!(has_key(&rt, INK_KEY));
    assert!(has_key(&rt, SELECTION_KEY));
    let ink = rt
        .elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some(INK_KEY))
        .expect("ink element");
    assert_eq!(ink.role, "none");
    assert!(!ink.focusable, "ink overlay must not be focusable");
    assert_eq!(ink.rect, [0.0, 0.0, 960.0, 640.0]);
    assert_eq!(ink.opacity, 1.0);

    // The completed layer is a non-interactive canvas child of the overlay container.
    let completed = rt
        .elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some(INK_COMPLETED_KEY))
        .expect("completed ink layer");
    assert_eq!(completed.role, "none");
    assert!(
        !completed.focusable,
        "completed layer must not be focusable"
    );
    assert_eq!(completed.rect, [0.0, 0.0, 960.0, 640.0]);
    assert_eq!(completed.opacity, 1.0);
    assert!(
        !has_key(&rt, INK_ACTIVE_KEY),
        "no active child without an active stroke"
    );

    // Ink sits above every scene node, below the selection outline, and below the menu.
    let ink_index = key_index(&rt, INK_KEY);
    let completed_index = key_index(&rt, INK_COMPLETED_KEY);
    let content_index = key_index(&rt, "draw.control");
    let selection_index = key_index(&rt, SELECTION_KEY);
    assert!(content_index < ink_index, "ink above scene content");
    assert!(
        ink_index < completed_index,
        "completed layer child renders inside the ink overlay"
    );
    assert!(
        completed_index < selection_index,
        "ink layers below selection outline"
    );
    let content_node_index = key_index(&rt, "editor.content");
    assert!(
        content_node_index < ink_index,
        "ink above content node surface"
    );

    assert!(
        rt.state
            .handle_long_press([300.0, 200.0], PointerKind::Mouse)
    );
    rt.frame(1.0 / 60.0);
    assert!(has_key(&rt, MENU_KEY));
    let menu_index = key_index(&rt, MENU_KEY);
    assert!(selection_index < menu_index, "selection outline below menu");
    assert!(ink_index < menu_index, "ink below menu");
    assert!(
        completed_index < menu_index,
        "completed ink layer below menu"
    );

    // The ink overlay has no press handlers: a click passes through to the control beneath.
    let before_strokes = rt.state.drawing.strokes().len();
    let (cx, cy) = rt.find("draw.control").expect("draggable control");
    // Close the menu first so its modal UI does not intercept the control press.
    let _ = rt
        .state
        .handle_any_press(PointerButton::Primary, PointerKind::Mouse, [10.0, 10.0]);
    rt.frame(1.0 / 60.0);
    rt.pointer_move(cx, cy);
    rt.pointer_down(cx, cy);
    rt.pointer_up(cx, cy);
    rt.frame(1.0 / 60.0);
    assert_eq!(
        query_json(&rt.state, "pressCount", Vec::new()),
        json!(1),
        "ink overlay must not block the clickable control beneath it"
    );
    assert_eq!(
        rt.state.drawing.strokes().len(),
        before_strokes,
        "a control click never adds a stroke"
    );

    // An unclaimed click selects the Element beneath the ink overlay.
    rt.state.select_node(None).unwrap();
    rt.frame(1.0 / 60.0);
    let [wx, wy] = rt
        .state
        .camera
        .view_transform()
        .world_to_viewport([-45.0, 0.0]);
    rt.pointer_move(wx, wy);
    rt.pointer_down(wx, wy);
    rt.pointer_up(wx, wy);
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.state.session().selected_node,
        Some(box_id),
        "ink overlay must not block Element click selection"
    );
    assert!(has_key(&rt, SELECTION_KEY));

    // A dragged control owns its drag; the viewport ink gesture does not receive it.
    query_json(&rt.state, "clearDrags", Vec::new());
    let strokes = rt.state.drawing.strokes().len();
    let (dx, dy) = rt.find("draw.control").expect("draggable control");
    rt.pointer_move(dx, dy);
    rt.pointer_down(dx, dy);
    rt.pointer_move(dx + 40.0, dy + 20.0);
    rt.frame(1.0 / 60.0);
    rt.pointer_up(dx + 40.0, dy + 20.0);
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.state.drawing.strokes().len(),
        strokes,
        "draggable Rune control keeps its drag and adds no stroke"
    );
    assert!(
        !query_json(&rt.state, "drags", Vec::new())
            .as_array()
            .unwrap()
            .is_empty(),
        "Rune control receives its drag events"
    );
}

#[test]
fn ink_overlay_layers_children_keys_order_and_offscreen_child_omission() {
    let (_temp, mut rt) = empty_rt("drawing-ink-layers-tree", "{}\n");
    assert_eq!(keys(&rt), vec![VIEWPORT_KEY, BACKGROUND_KEY, GRID_KEY]);

    // Single-point active: container present with no child canvas.
    assert!(rt.state.draw_begin([0.0, 0.0]));
    rt.frame(1.0 / 60.0);
    assert_eq!(
        keys(&rt),
        vec![VIEWPORT_KEY, BACKGROUND_KEY, GRID_KEY, INK_KEY]
    );
    assert!(!has_key(&rt, INK_COMPLETED_KEY));
    assert!(!has_key(&rt, INK_ACTIVE_KEY));

    // Active geometry emits the active child in the documented slot.
    assert!(rt.state.draw_extend([40.0, 20.0]));
    rt.frame(1.0 / 60.0);
    assert_eq!(
        keys(&rt),
        vec![
            VIEWPORT_KEY,
            BACKGROUND_KEY,
            GRID_KEY,
            INK_KEY,
            INK_ACTIVE_KEY
        ]
    );
    let active = rt
        .elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some(INK_ACTIVE_KEY))
        .expect("active canvas child");
    assert_eq!(active.role, "none");
    assert!(!active.focusable);
    assert_eq!(active.rect, [0.0, 0.0, 960.0, 640.0]);
    assert_eq!(active.opacity, 1.0);

    // Finish: active child disappears and the completed child appears once.
    assert_eq!(rt.state.draw_finish(), Some(1));
    let drawing_before = rt.state.drawing.clone();
    rt.frame(1.0 / 60.0);
    assert_eq!(
        keys(&rt),
        vec![
            VIEWPORT_KEY,
            BACKGROUND_KEY,
            GRID_KEY,
            INK_KEY,
            INK_COMPLETED_KEY
        ]
    );
    let completed = rt
        .elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some(INK_COMPLETED_KEY))
        .expect("completed canvas child");
    assert_eq!(completed.role, "none");
    assert!(!completed.focusable);
    assert_eq!(completed.rect, [0.0, 0.0, 960.0, 640.0]);
    assert_eq!(completed.opacity, 1.0);
    assert_eq!(
        rt.state.drawing, drawing_before,
        "cached ink rendering leaves the raw drawing document unchanged"
    );

    // Active stroke over completed geometry: completed then active in visual order.
    assert!(rt.state.draw_begin([-20.0, 10.0]));
    assert!(rt.state.draw_extend([10.0, 30.0]));
    rt.frame(1.0 / 60.0);
    assert_eq!(
        keys(&rt),
        vec![
            VIEWPORT_KEY,
            BACKGROUND_KEY,
            GRID_KEY,
            INK_KEY,
            INK_COMPLETED_KEY,
            INK_ACTIVE_KEY
        ]
    );
    assert!(key_index(&rt, INK_KEY) < key_index(&rt, INK_COMPLETED_KEY));
    assert!(key_index(&rt, INK_COMPLETED_KEY) < key_index(&rt, INK_ACTIVE_KEY));

    // Cancel removes only the active child; completed layer remains.
    assert!(rt.state.draw_cancel());
    rt.frame(1.0 / 60.0);
    assert_eq!(
        keys(&rt),
        vec![
            VIEWPORT_KEY,
            BACKGROUND_KEY,
            GRID_KEY,
            INK_KEY,
            INK_COMPLETED_KEY
        ]
    );

    // An offscreen completed stroke still needs the container for has_ink but has no geometry
    // child; panning it into view emits the completed child.
    let (_temp2, mut offscreen) = empty_rt("drawing-ink-layers-offscreen", "{}\n");
    assert!(offscreen.state.draw_begin([1000.0, 1000.0]));
    assert!(offscreen.state.draw_extend([1100.0, 1000.0]));
    assert_eq!(offscreen.state.draw_finish(), Some(1));
    offscreen.frame(1.0 / 60.0);
    assert_eq!(
        keys(&offscreen),
        vec![VIEWPORT_KEY, BACKGROUND_KEY, GRID_KEY, INK_KEY]
    );
    assert!(
        offscreen
            .state
            .camera
            .focus_point([1050.0, 1000.0], Some(1.0))
    );
    offscreen.frame(1.0 / 60.0);
    assert_eq!(
        keys(&offscreen),
        vec![
            VIEWPORT_KEY,
            BACKGROUND_KEY,
            GRID_KEY,
            INK_KEY,
            INK_COMPLETED_KEY
        ]
    );
}

#[test]
fn streamline_filter_anchors_endpoints_damps_jitter_and_drops_micro_moves() {
    // Empty, single-point, two-point, and duplicate-only behavior.
    assert_eq!(filter_centerline(&[], 2.0), Vec::<[f32; 2]>::new());
    assert_eq!(filter_centerline(&[[5.0, 6.0]], 2.0), vec![[5.0, 6.0]]);
    assert_eq!(
        filter_centerline(&[[0.0, 0.0], [10.0, 0.0]], 2.0),
        vec![[0.0, 0.0], [10.0, 0.0]],
        "two-sample strokes keep their exact endpoints as a straight segment"
    );
    assert_eq!(
        filter_centerline(&[[7.0, 7.0], [7.0, 7.0], [7.0, 7.0]], 2.0),
        vec![[7.0, 7.0]]
    );
    assert_eq!(
        filter_centerline(&[[f32::NAN, 0.0], [0.0, f32::INFINITY]], 2.0),
        Vec::<[f32; 2]>::new()
    );
    assert!(smoothed_centerline(&[], 2.0).is_none());
    assert!(smoothed_centerline(&[[5.0, 6.0]], 2.0).is_none());
    assert!(smoothed_centerline(&[[7.0, 7.0], [7.0, 7.0]], 2.0).is_none());
    assert_eq!(
        smoothed_centerline(&[[0.0, 0.0], [10.0, 0.0]], 2.0).expect("two-point straight"),
        SmoothedCenterline {
            start: [0.0, 0.0],
            segments: vec![CenterlineSegment::Line { to: [10.0, 0.0] }],
        }
    );

    // Fixed alpha 0.45 moves the first interior filtered point 45% toward the raw sample
    // from the anchored first point; the exact last raw sample remains the final anchor.
    let raw = [[0.0, 0.0], [10.0, 0.0], [20.0, 0.0]];
    let filtered = filter_centerline(&raw, 2.0);
    assert_eq!(filtered.len(), 3);
    assert_eq!(filtered[0], [0.0, 0.0]);
    assert_point_close(
        filtered[1],
        [10.0 * STREAMLINE_ALPHA, 0.0],
        "filtered alpha point",
    );
    assert_eq!(filtered[2], [20.0, 0.0], "exact last raw anchor");

    // Micro-moves below width * 0.5 / 4.5 are dropped without advancing the filter point.
    // At width 2.0 the threshold is ~0.222: the 0.4 step filters to 0.18 (dropped), so the
    // next 1.0 sample filters from the anchored origin to 0.45 rather than from 0.18.
    let micro = [[0.0, 0.0], [0.4, 0.0], [1.0, 0.0], [10.0, 0.0]];
    let narrow = filter_centerline(&micro, 2.0);
    assert_eq!(narrow.len(), 3);
    assert_point_close(narrow[0], [0.0, 0.0], "micro origin");
    assert_point_close(
        narrow[1],
        [0.45, 0.0],
        "skipped micro-move does not advance filter",
    );
    assert_eq!(narrow[2], [10.0, 0.0], "micro endpoint anchor");
    // At width 9.0 the threshold is 1.0, so both short interior steps drop and the stroke
    // collapses to its exact endpoint straight segment.
    assert_eq!(
        filter_centerline(&micro, 9.0),
        vec![[0.0, 0.0], [10.0, 0.0]]
    );

    // Exponential damping reduces transverse jitter relative to the raw samples while
    // leaving the raw document points untouched and anchoring both endpoints.
    let raw_jitter = (0..=20)
        .map(|i| [i as f32 * 8.0, if i % 2 == 0 { -8.0 } else { 8.0 }])
        .collect::<Vec<_>>();
    let raw_before = raw_jitter.clone();
    let damped = filter_centerline(&raw_jitter, 2.0);
    assert_eq!(
        raw_jitter, raw_before,
        "filter leaves raw samples unchanged"
    );
    assert_eq!(damped[0], raw_jitter[0]);
    assert_eq!(
        *damped.last().expect("damped last"),
        *raw_jitter.last().expect("raw last")
    );
    let raw_amp = raw_jitter
        .iter()
        .map(|p| p[1].abs())
        .fold(0.0_f32, f32::max);
    let interior_amp = damped[1..damped.len() - 1]
        .iter()
        .map(|p| p[1].abs())
        .fold(0.0_f32, f32::max);
    assert_eq!(raw_amp, 8.0);
    assert!(
        interior_amp < raw_amp * 0.75,
        "streamline filter damps transverse jitter: raw {raw_amp}, filtered {interior_amp}"
    );
    assert!(damped.iter().all(|p| p[0].is_finite() && p[1].is_finite()));

    // Non-finite and duplicate samples are ignored safely and results stay finite.
    let mixed = [
        [0.0, 0.0],
        [f32::NAN, 5.0],
        [10.0, 0.0],
        [10.0, 0.0],
        [f32::INFINITY, 3.0],
        [20.0, 0.0],
    ];
    let mixed_filtered = filter_centerline(&mixed, 2.0);
    assert!(mixed_filtered.len() >= 2);
    assert_eq!(mixed_filtered[0], [0.0, 0.0]);
    assert_eq!(*mixed_filtered.last().expect("mixed last"), [20.0, 0.0]);
    assert!(
        mixed_filtered
            .iter()
            .all(|p| p[0].is_finite() && p[1].is_finite())
    );
    let mixed_curve = smoothed_centerline(&mixed, 2.0).expect("finite mixed curve");
    assert!(mixed_curve.start.iter().all(|v| v.is_finite()));
    for segment in &mixed_curve.segments {
        match *segment {
            CenterlineSegment::Line { to } => assert!(to.iter().all(|v| v.is_finite())),
            CenterlineSegment::Quad { control, to } => {
                assert!(control.iter().all(|v| v.is_finite()));
                assert!(to.iter().all(|v| v.is_finite()));
            }
        }
    }

    // Width <= 0, NaN, and infinity stay finite and still anchor both endpoints.
    for width in [
        0.0_f32,
        -2.0,
        -0.0,
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
    ] {
        let filtered = filter_centerline(&[[0.0, 0.0], [10.0, 0.0], [20.0, 0.0]], width);
        assert!(
            filtered
                .iter()
                .all(|p| p[0].is_finite() && p[1].is_finite())
        );
        assert_eq!(filtered[0], [0.0, 0.0]);
        assert_eq!(*filtered.last().expect("width safety last"), [20.0, 0.0]);
        let curve = smoothed_centerline(&[[0.0, 0.0], [10.0, 0.0], [20.0, 0.0]], width)
            .expect("width safety curve");
        assert!(curve.start.iter().all(|v| v.is_finite()));
        assert!(curve.segments.iter().all(|segment| match segment {
            CenterlineSegment::Line { to } => to.iter().all(|v| v.is_finite()),
            CenterlineSegment::Quad { control, to } => {
                control.iter().all(|v| v.is_finite()) && to.iter().all(|v| v.is_finite())
            }
        }));
    }
}

#[test]
fn smoothed_centerline_uses_midpoint_quadratic_segments_with_exact_endpoints() {
    let raw = [[0.0, 0.0], [10.0, 10.0], [20.0, 0.0], [30.0, 10.0]];
    let raw_before = raw;
    let filtered = filter_centerline(&raw, 2.0);
    assert_eq!(raw, raw_before, "smoothing leaves raw samples unchanged");
    assert_eq!(filtered.len(), 4);
    assert_eq!(filtered[0], [0.0, 0.0]);
    assert_point_close(filtered[1], [4.5, 4.5], "second filtered point");
    assert_point_close(filtered[2], [11.475, 2.475], "third filtered point");
    assert_eq!(filtered[3], [30.0, 10.0], "exact last anchor");

    let curve = smoothed_centerline(&raw, 2.0).expect("smoothed curve");
    assert_eq!(curve.start, [0.0, 0.0]);
    assert_eq!(curve.segments.len(), 4);
    match curve.segments[0] {
        CenterlineSegment::Line { to } => {
            assert_point_close(to, [2.25, 2.25], "first midpoint line")
        }
        other => panic!("expected first midpoint line, got {other:?}"),
    }
    match curve.segments[1] {
        CenterlineSegment::Quad { control, to } => {
            assert_point_close(control, [4.5, 4.5], "first quadratic control");
            assert_point_close(to, [7.9875, 3.4875], "first midpoint end");
        }
        other => panic!("expected first quadratic, got {other:?}"),
    }
    match curve.segments[2] {
        CenterlineSegment::Quad { control, to } => {
            assert_point_close(control, [11.475, 2.475], "second quadratic control");
            assert_point_close(to, [20.7375, 6.2375], "second midpoint end");
        }
        other => panic!("expected second quadratic, got {other:?}"),
    }
    match curve.segments[3] {
        CenterlineSegment::Line { to } => {
            assert_point_close(to, [30.0, 10.0], "exact last endpoint")
        }
        other => panic!("expected final line to exact last endpoint, got {other:?}"),
    }
}

#[test]
fn ink_shape_transforms_world_to_viewport_scales_width_and_applies_opacity() {
    let style = StrokeStyle {
        color: StrokeColor {
            r: 0.2,
            g: 0.4,
            b: 0.6,
            a: 0.5,
        },
        width: 2.0,
        opacity: 0.5,
        variability: StrokeVariability::Constant,
        streamline: 0.5,
    };
    let mut doc = DrawingDocument::new();
    draw_stroke(&mut doc, &[[0.0, 0.0], [10.0, 0.0], [10.0, 5.0]], style);
    // Active stroke is rendered alongside completed strokes.
    let active_style = StrokeStyle {
        width: 4.0,
        opacity: 1.0,
        ..style
    };
    assert!(doc.begin([20.0, 20.0], active_style));
    assert!(doc.extend([30.0, 30.0]));

    let transform = ViewTransform::new([960.0, 640.0], [10.0, 20.0], 2.0);
    let doc_before = doc.clone();
    let shape = ink_shape(&doc, &transform).expect("ink shape");
    assert_eq!(
        doc, doc_before,
        "rendering leaves stored raw stroke records unchanged"
    );
    assert_eq!(shape.ops.len(), 2);
    let expected_completed_start = transform.world_to_viewport([0.0, 0.0]);
    let expected_completed_end = transform.world_to_viewport([10.0, 5.0]);
    let expected_active = vec![
        transform.world_to_viewport([20.0, 20.0]),
        transform.world_to_viewport([30.0, 30.0]),
    ];
    let Op::Stroke {
        points,
        closed,
        width,
        cap,
        color,
    } = &shape.ops[0]
    else {
        panic!("expected stroke op");
    };
    assert_eq!(*closed, false);
    assert_eq!(*cap, LineCap::Round);
    assert_eq!(*width, 4.0, "stroke width scales with zoom (world units)");
    assert!(
        points.len() > 3,
        "smoothed 3+ point stroke flattens beyond the raw 3-point polyline"
    );
    assert_point_close(points[0], expected_completed_start, "smoothed curve start");
    assert_point_close(
        *points.last().expect("smoothed points"),
        expected_completed_end,
        "smoothed curve end",
    );
    assert_eq!(
        *color,
        Color {
            r: 0.2,
            g: 0.4,
            b: 0.6,
            a: 0.25,
        },
        "stroke color/opacity applied concretely"
    );

    let Op::Stroke {
        points: active_points,
        width: active_width,
        color: active_color,
        ..
    } = &shape.ops[1]
    else {
        panic!("expected active stroke op");
    };
    assert_eq!(*active_width, 8.0);
    assert_eq!(
        active_points.len(),
        2,
        "two-sample active stroke stays a straight endpoint segment"
    );
    for (actual, expected) in active_points.iter().zip(expected_active.iter()) {
        assert_point_close(*actual, *expected, "transformed active point");
    }
    assert_eq!(
        *active_color,
        Color {
            r: 0.2,
            g: 0.4,
            b: 0.6,
            a: 0.5,
        }
    );

    // Pan shifts transformed points and zoom changes width; stored style is not mutated.
    let panned = ViewTransform::new([960.0, 640.0], [30.0, 20.0], 1.0);
    let panned_shape = ink_shape(&doc, &panned).expect("panned shape");
    let Op::Stroke { points, width, .. } = &panned_shape.ops[0] else {
        panic!("expected stroke op");
    };
    assert_eq!(*width, 2.0);
    assert_point_close(
        points[0],
        panned.world_to_viewport([0.0, 0.0]),
        "panned point",
    );
    assert_eq!(
        doc.strokes()[0].style.color,
        style.color,
        "stored stroke record keeps its concrete start color"
    );
    assert_eq!(
        doc, doc_before,
        "stored raw stroke records survive repeated renders unchanged"
    );

    // A single-point active stroke still yields an overlay shape (empty op list); an empty
    // document has no overlay shape.
    let mut single = DrawingDocument::new();
    assert!(single.begin([5.0, 5.0], style));
    let shape = ink_shape(&single, &transform).expect("single point ink shape");
    assert!(shape.ops.is_empty());
    assert!(ink_shape(&DrawingDocument::new(), &transform).is_none());
}

#[test]
fn ink_shape_two_point_stroke_stays_straight_and_invalid_widths_are_skipped() {
    let style = StrokeStyle {
        color: StrokeColor {
            r: 0.9,
            g: 0.1,
            b: 0.3,
            a: 1.0,
        },
        width: 2.0,
        opacity: 0.8,
        variability: StrokeVariability::Constant,
        streamline: 0.5,
    };
    let mut doc = DrawingDocument::new();
    draw_stroke(&mut doc, &[[-30.0, -10.0], [50.0, 20.0]], style);
    let transform = ViewTransform::new([960.0, 640.0], [0.0, 0.0], 1.5);
    let doc_before = doc.clone();
    let shape = ink_shape(&doc, &transform).expect("two-point ink shape");
    assert_eq!(doc, doc_before);
    let Op::Stroke {
        points,
        closed,
        width,
        cap,
        color,
    } = &shape.ops[0]
    else {
        panic!("expected stroke op");
    };
    assert_eq!(*closed, false);
    assert_eq!(*cap, LineCap::Round);
    assert_eq!(*width, 3.0);
    assert_eq!(points.len(), 2, "two raw samples stay one straight segment");
    assert_point_close(
        points[0],
        transform.world_to_viewport([-30.0, -10.0]),
        "two-point start",
    );
    assert_point_close(
        points[1],
        transform.world_to_viewport([50.0, 20.0]),
        "two-point end",
    );
    assert_eq!(
        *color,
        Color {
            r: 0.9,
            g: 0.1,
            b: 0.3,
            a: 0.8,
        }
    );

    for bad_width in [0.0_f32, -1.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let mut invalid = DrawingDocument::new();
        draw_stroke(
            &mut invalid,
            &[[0.0, 0.0], [20.0, 10.0]],
            StrokeStyle {
                width: bad_width,
                ..style
            },
        );
        let shape = ink_shape(&invalid, &transform).expect("ink shape for stroke record");
        assert!(
            shape.ops.is_empty(),
            "width {bad_width} renders no stroke operation"
        );
    }
}

#[test]
fn ink_shape_flattens_corner_adaptively_with_round_style_and_zoom_growth() {
    let style = StrokeStyle {
        color: StrokeColor {
            r: 0.15,
            g: 0.25,
            b: 0.35,
            a: 0.5,
        },
        width: 2.0,
        opacity: 0.8,
        variability: StrokeVariability::Constant,
        streamline: 0.5,
    };
    let raw = [
        [0.0, 0.0],
        [40.0, 0.0],
        [40.0, 40.0],
        [0.0, 40.0],
        [-20.0, 20.0],
    ];
    let mut doc = DrawingDocument::new();
    draw_stroke(&mut doc, &raw, style);
    let doc_before = doc.clone();

    let zoom_one = ViewTransform::new([960.0, 640.0], [20.0, 20.0], 1.0);
    let shape_one = ink_shape(&doc, &zoom_one).expect("zoom 1 shape");
    assert_eq!(doc, doc_before, "render does not mutate raw records");
    assert_eq!(shape_one.ops.len(), 1);
    let Op::Stroke {
        points: points_one,
        closed,
        width,
        cap,
        color,
    } = &shape_one.ops[0]
    else {
        panic!("expected stroke op");
    };
    assert_eq!(*closed, false);
    assert_eq!(*cap, LineCap::Round);
    assert_eq!(*width, 2.0);
    assert_eq!(
        *color,
        Color {
            r: 0.15,
            g: 0.25,
            b: 0.35,
            a: 0.4,
        }
    );
    assert!(
        points_one.len() > 12,
        "smoothed corner expands adaptively to many flattened points, got {}",
        points_one.len()
    );
    assert_point_close(
        points_one[0],
        zoom_one.world_to_viewport(raw[0]),
        "flattened exact first anchor",
    );
    assert_point_close(
        *points_one.last().expect("flattened end"),
        zoom_one.world_to_viewport(*raw.last().expect("raw last")),
        "flattened exact last anchor",
    );
    // The smoothed curve rounds the raw corner instead of tying raw corner points with a
    // straight polygon segment: the raw [40, 0] corner is well off the curve and the curve
    // stays inside it.
    let corner = zoom_one.world_to_viewport([40.0, 0.0]);
    let min_corner_distance = points_one
        .windows(2)
        .map(|pair| point_segment_distance(corner, pair[0], pair[1]))
        .fold(f32::INFINITY, f32::min);
    assert!(
        min_corner_distance > 1.0,
        "smoothed curve stays away from raw corner (distance {min_corner_distance})"
    );
    let max_x = points_one
        .iter()
        .map(|p| p[0])
        .fold(f32::NEG_INFINITY, f32::max);
    assert!(
        max_x < corner[0] - 1.0,
        "smoothed curve rounds inside the raw corner x={}, max x={max_x}",
        corner[0]
    );
    assert!(
        !points_one.iter().any(|p| *p == corner),
        "no flattened vertex sits on the raw corner"
    );

    // Zooming in lengthens viewport quads and Rune's adaptive flattening adds samples;
    // world-unit width scales with zoom and anchors stay exact.
    let zoom_four = ViewTransform::new([960.0, 640.0], [20.0, 20.0], 4.0);
    let shape_four = ink_shape(&doc, &zoom_four).expect("zoom 4 shape");
    let Op::Stroke {
        points: points_four,
        width: width_four,
        ..
    } = &shape_four.ops[0]
    else {
        panic!("expected stroke op at zoom 4");
    };
    assert_eq!(*width_four, 8.0);
    assert!(
        points_four.len() > points_one.len(),
        "viewport-space flattening sample count grows with zoom: zoom1={}, zoom4={}",
        points_one.len(),
        points_four.len()
    );
    assert_point_close(
        points_four[0],
        zoom_four.world_to_viewport(raw[0]),
        "zoom 4 first anchor",
    );
    assert_point_close(
        *points_four.last().expect("zoom 4 end"),
        zoom_four.world_to_viewport(*raw.last().expect("raw last")),
        "zoom 4 last anchor",
    );

    // A longer world-space stroke produces more adaptive flattening samples at the same zoom.
    let scaled_raw = raw.map(|point| [point[0] * 2.0, point[1] * 2.0]);
    let mut longer = DrawingDocument::new();
    draw_stroke(&mut longer, &scaled_raw, style);
    let longer_shape = ink_shape(&longer, &zoom_one).expect("longer shape");
    let longer_points = stroke_points(&longer_shape, 0);
    assert!(
        longer_points.len() > points_one.len(),
        "flattening sample count grows with stroke length: short={}, long={}",
        points_one.len(),
        longer_points.len()
    );
    assert_eq!(
        doc, doc_before,
        "multiple renders leave raw records unchanged"
    );
}

#[test]
fn ink_shape_flattened_curve_stays_within_rune_tolerance_of_world_curve_across_zoom() {
    let style = StrokeStyle {
        color: StrokeColor {
            r: 0.5,
            g: 0.5,
            b: 0.5,
            a: 1.0,
        },
        width: 2.0,
        opacity: 1.0,
        variability: StrokeVariability::Constant,
        streamline: 0.5,
    };
    let raw = [
        [0.0, 0.0],
        [40.0, 0.0],
        [40.0, 40.0],
        [0.0, 40.0],
        [-20.0, 20.0],
    ];
    let mut doc = DrawingDocument::new();
    draw_stroke(&mut doc, &raw, style);
    let curve = smoothed_centerline(&raw, style.width).expect("world smoothed curve");
    assert_eq!(curve.start, raw[0]);
    assert_eq!(
        curve.segments.last().copied(),
        Some(CenterlineSegment::Line {
            to: *raw.last().expect("raw last")
        })
    );

    let mut counts = Vec::new();
    for zoom in [1.0_f32, 4.0] {
        let transform = ViewTransform::new([960.0, 640.0], [20.0, 20.0], zoom);
        let shape = ink_shape(&doc, &transform).expect("zoomed shape");
        let points = stroke_points(&shape, 0);
        counts.push(points.len());
        assert_point_close(
            points[0],
            transform.world_to_viewport(raw[0]),
            "zoomed start anchor",
        );
        assert_point_close(
            *points.last().expect("zoomed last"),
            transform.world_to_viewport(*raw.last().expect("raw last")),
            "zoomed end anchor",
        );
        let world_points = points
            .iter()
            .map(|point| transform.viewport_to_world(*point))
            .collect::<Vec<_>>();
        // Flattened vertices lie on the world smoothed curve.
        for point in &world_points {
            let distance = distance_to_smoothed_curve(*point, &curve);
            assert!(
                distance <= 0.05 / zoom + 0.01,
                "zoom {zoom}: flattened vertex off world curve by {distance}"
            );
        }
        // Chord midpoints stay within Rune's 0.1-point flattening tolerance of the world
        // quadratic/line curve when measured in viewport points, so the inverse-transformed
        // curve is zoom-invariant up to that tolerance.
        let max_deviation_viewport = world_points
            .windows(2)
            .map(|pair| {
                let mid = [
                    (pair[0][0] + pair[1][0]) * 0.5,
                    (pair[0][1] + pair[1][1]) * 0.5,
                ];
                distance_to_smoothed_curve(mid, &curve) * zoom
            })
            .fold(0.0_f32, f32::max);
        assert!(
            max_deviation_viewport <= 0.12,
            "zoom {zoom}: flattened chord deviation {max_deviation_viewport} exceeds Rune tolerance"
        );
    }
    assert!(
        counts[1] > counts[0],
        "adaptive flattening samples grow with zoom: {counts:?}"
    );
    assert_eq!(doc.strokes()[0].points, raw);
}

#[test]
fn drawing_survives_content_mount_reload_and_unmount_and_writes_no_persistence() {
    let temp = TempDir::new("drawing-reload");
    let tool = temp.path().join("tool");
    common::write_fixture_tool(&tool, DRAWING_SOURCE);
    let mut paths = temp.paths();
    write_config(&paths.config, "{}\n");
    let mut state = State::with_paths(paths.clone());

    // Works in the empty workspace before any content is mounted.
    assert!(state.draw_begin([0.0, 0.0]));
    assert!(state.draw_extend([10.0, 0.0]));
    assert_eq!(state.draw_finish(), Some(1));
    assert_eq!(state.drawing.strokes().len(), 1);

    // Mount content: existing strokes remain; new strokes persist across reload/unmount.
    assert!(state.mount_content(&tool));
    paths.tool = Some(tool.clone());
    assert_eq!(state.drawing.strokes().len(), 1);
    assert!(state.draw_begin([20.0, 20.0]));
    assert!(state.draw_extend([30.0, 30.0]));
    assert_eq!(state.draw_finish(), Some(2));
    let strokes_before_reload = state.drawing.strokes().to_vec();

    // Change fixture source to trigger a content reload, then poll frames.
    let changed = DRAWING_SOURCE.replace(
        r#"let mode = "pass";"#,
        r#"let mode = "pass"; // reloaded drawing fixture"#,
    );
    fs::write(tool.join("init.js"), changed).unwrap();
    let mut rt = runtime(state);
    rt.frame(0.25);
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.state.drawing.strokes(),
        strokes_before_reload.as_slice(),
        "strokes survive content reload"
    );
    let content_after = rt.state.content().expect("content still mounted");
    assert!(
        content_after.error().is_none(),
        "content stays healthy after reload"
    );
    assert!(
        content_after.reload_count() > 0,
        "content source edit triggered a reload"
    );

    // Unmount and remount in-process: strokes remain and no drawing file is written.
    assert!(rt.state.unmount_content());
    assert_eq!(rt.state.drawing.strokes(), strokes_before_reload.as_slice());
    assert!(rt.state.mount_content(&tool));
    assert_eq!(rt.state.drawing.strokes(), strokes_before_reload.as_slice());
    assert!(rt.state.draw_begin([40.0, 40.0]));
    assert!(rt.state.draw_extend([50.0, 50.0]));
    assert_eq!(rt.state.draw_finish(), Some(3));

    // Session capture is not used for drawing, and no scene nodes are added for strokes.
    rt.frame(1.0 / 60.0);
    let nodes_before = rt.state.root_scene.snapshot().nodes.len();
    assert!(rt.state.handle_drag_event(
        PointerButton::Primary,
        false,
        PointerKind::Mouse,
        rune::Phase::Down,
        480.0,
        320.0,
        0.0,
        0.0,
        false,
    ));
    assert_eq!(
        rt.state.session().capture,
        None,
        "drawing never sets EditorSession.capture"
    );
    assert_eq!(rt.state.root_scene.snapshot().nodes.len(), nodes_before);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.handle_drag_event(
        PointerButton::Primary,
        false,
        PointerKind::Mouse,
        rune::Phase::Up,
        480.0,
        320.0,
        0.0,
        0.0,
        false,
    ));
    assert!(rt.state.drawing.active_stroke().is_none());
    assert_eq!(
        rt.state.drawing.strokes().len(),
        3,
        "stationary press canceled"
    );

    // No drawing persistence files exist: only config/state/tool remain, and state JSON has
    // no stroke data.
    let mut entries: Vec<String> = fs::read_dir(temp.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().to_string())
        .collect();
    entries.sort();
    assert_eq!(
        entries,
        vec!["config.json", "tool"],
        "drawing writes no persistence file or state directory"
    );
    assert!(!rt.state.paths.state.exists());
    let state_text = fs::read_to_string(&rt.state.paths.state).unwrap_or_default();
    assert!(!state_text.contains("strokes"));
    assert!(!state_text.contains("editor.ink"));
    let _ = temp;
}

#[test]
fn drag_binding_defaults_replacement_multiple_triggers_and_invalid_rejections() {
    let defaults = InputBindings::defaults();
    assert_eq!(
        defaults.drag_action(BindingButton::Primary),
        DragAction::Draw
    );
    assert_eq!(
        defaults.drag_action(BindingButton::Secondary),
        DragAction::None
    );
    assert_eq!(
        defaults.drag_action(BindingButton::Middle),
        DragAction::None
    );
    assert_eq!(
        defaults.click_action(BindingButton::Primary),
        ClickAction::Select
    );
    assert_eq!(
        defaults.click_action(BindingButton::Secondary),
        ClickAction::None
    );
    assert_eq!(
        defaults.click_action(BindingButton::Middle),
        ClickAction::None
    );

    // Absent/opaque input.bindings keeps defaults.
    for config in [
        json!({}),
        json!({"input": {}}),
        json!({"input": {"other": 1}}),
    ] {
        assert_eq!(parse_input_bindings(&config).unwrap(), defaults);
    }

    // Full replacement: omitted gestures and buttons become none, including default draw.
    let click_only = parse_input_bindings(&json!({"input": {"bindings": {
        "primary": {"click": "select"},
    }}}))
    .unwrap();
    assert!(click_only.selects_on_click(PointerButton::Primary));
    assert!(!click_only.draws_on_drag(PointerButton::Primary));
    for button in [PointerButton::Secondary, PointerButton::Middle] {
        assert!(!click_only.draws_on_drag(button));
        assert!(!click_only.selects_on_click(button));
    }
    let drag_only = parse_input_bindings(&json!({"input": {"bindings": {
        "primary": {"drag": "draw"},
    }}}))
    .unwrap();
    assert!(drag_only.draws_on_drag(PointerButton::Primary));
    assert!(!drag_only.selects_on_click(PointerButton::Primary));

    // Empty map and empty button object unbind every gesture.
    for config in [
        json!({"input": {"bindings": {}}}),
        json!({"input": {"bindings": {"primary": {}}}}),
    ] {
        let parsed = parse_input_bindings(&config).unwrap();
        assert_eq!(parsed, InputBindings::all_none());
        for button in [
            PointerButton::Primary,
            PointerButton::Secondary,
            PointerButton::Middle,
        ] {
            assert!(!parsed.draws_on_drag(button));
            assert!(!parsed.selects_on_click(button));
        }
    }

    // Multiple triggers may bind draw; each trigger maps to one operation.
    let multi = parse_input_bindings(&json!({"input": {"bindings": {
        "primary": {"click": "select", "drag": "draw"},
        "secondary": {"click": "select", "drag": "draw"},
        "middle": {"click": "select", "drag": "draw"},
    }}}))
    .unwrap();
    for button in [
        PointerButton::Primary,
        PointerButton::Secondary,
        PointerButton::Middle,
    ] {
        assert!(multi.draws_on_drag(button));
        assert!(multi.selects_on_click(button));
    }
    let none_draw = parse_input_bindings(&json!({"input": {"bindings": {
        "primary": {"drag": "none"},
        "middle": {"drag": "draw"},
    }}}))
    .unwrap();
    assert!(!none_draw.draws_on_drag(PointerButton::Primary));
    assert!(none_draw.draws_on_drag(PointerButton::Middle));
    assert!(!none_draw.draws_on_drag(PointerButton::Secondary));
    for button in [PointerButton::Back, PointerButton::Forward] {
        assert!(!multi.draws_on_drag(button));
        assert!(!multi.selects_on_click(button));
    }

    let invalid = [
        json!({"input": 5}),
        json!({"input": {"bindings": []}}),
        json!({"input": {"bindings": null}}),
        json!({"input": {"bindings": {"back": {"drag": "draw"}}}}),
        json!({"input": {"bindings": {"primary": "draw"}}}),
        json!({"input": {"bindings": {"primary": {"click": true}}}}),
        json!({"input": {"bindings": {"primary": {"drag": true}}}}),
        json!({"input": {"bindings": {"primary": {"click": "draw"}}}}),
        json!({"input": {"bindings": {"primary": {"drag": "select"}}}}),
        json!({"input": {"bindings": {"primary": {"click": "select", "extra": 1}}}}),
        json!({"input": {"bindings": {"primary": {"click": "select", "drag": "draw", "wheel": "draw"}}}}),
    ];
    for config in invalid {
        assert!(
            parse_input_bindings(&config).is_err(),
            "invalid section must be rejected: {config}"
        );
    }
}

#[test]
fn live_drag_binding_changes_apply_to_next_gesture_not_active_stroke() {
    let (_temp, mut rt) = empty_rt("drawing-live-bindings", "{}\n");
    let config_path = rt.state.paths.config.clone();
    assert_eq!(
        rt.state.drag_bindings().action(BindingButton::Primary),
        DragAction::Draw
    );

    // Default primary drag starts a stroke.
    rt.pointer_move(480.0, 320.0);
    rt.pointer_down(480.0, 320.0);
    rt.pointer_move(500.0, 340.0);
    rt.frame(1.0 / 60.0);
    let active = rt.state.drawing.active_stroke().expect("active stroke");
    assert_eq!(active.points.len(), 2);
    assert_eq!(rt.state.session().capture, None);

    // Live valid config change removes drag draw while the stroke is active.
    let none = json!({"input": {"bindings": {
        "primary": {"click": "select", "drag": "none"},
    }}});
    write_config(&config_path, &none.to_string());
    rt.frame(0.25);
    assert_eq!(
        rt.state.drag_bindings().action(BindingButton::Primary),
        DragAction::None
    );
    // Active gesture still owns Move/Up regardless of the new binding and commits its stroke.
    rt.pointer_move(530.0, 370.0);
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.state
            .drawing
            .active_stroke()
            .expect("active stroke")
            .points
            .len(),
        3
    );
    rt.pointer_up(530.0, 370.0);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.drawing.strokes().len(), 1);
    assert!(rt.state.drawing.active_stroke().is_none());

    // Next primary drag under drag=none does not draw.
    rt.pointer_move(480.0, 320.0);
    rt.pointer_down(480.0, 320.0);
    rt.pointer_move(520.0, 360.0);
    rt.frame(1.0 / 60.0);
    rt.pointer_up(520.0, 370.0);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.drawing.strokes().len(), 1);
    assert!(rt.state.drawing.active_stroke().is_none());

    // Removing input.bindings restores defaults: primary drag draws again.
    write_config(&config_path, "{}\n");
    rt.frame(0.25);
    assert_eq!(
        rt.state.drag_bindings().action(BindingButton::Primary),
        DragAction::Draw
    );
    rt.pointer_move(480.0, 320.0);
    rt.pointer_down(480.0, 320.0);
    rt.pointer_move(520.0, 360.0);
    rt.frame(1.0 / 60.0);
    rt.pointer_up(520.0, 360.0);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.drawing.strokes().len(), 2);

    // A valid click-only replacement restores primary click selection and drops primary draw.
    let click_only = json!({"input": {"bindings": {"primary": {"click": "select"}}}});
    write_config(&config_path, &click_only.to_string());
    rt.frame(0.25);
    assert_eq!(
        rt.state.drag_bindings().action(BindingButton::Primary),
        DragAction::None
    );
    rt.pointer_move(480.0, 320.0);
    rt.pointer_down(480.0, 320.0);
    rt.pointer_move(520.0, 360.0);
    rt.frame(1.0 / 60.0);
    rt.pointer_up(520.0, 360.0);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.drawing.strokes().len(), 2);

    // An invalid section (drag=select) is rejected wholesale: last accepted click+drag bindings
    // stay in force, one bounded diagnostic is logged, and the raw config still reaches scripts.
    let invalid = json!({"input": {"bindings": {
        "primary": {"click": "select", "drag": "select"},
    }}});
    write_config(&config_path, &invalid.to_string());
    rt.frame(0.25);
    assert_eq!(
        rt.state.drag_bindings().action(BindingButton::Primary),
        DragAction::None,
        "invalid section keeps last accepted drag binding"
    );
    assert_eq!(
        rt.state.click_bindings().action(BindingButton::Primary),
        ClickAction::Select,
        "invalid section keeps last accepted click binding"
    );
    assert_eq!(
        rt.state.config(),
        invalid,
        "raw invalid-binding config kept"
    );
    assert!(
        rt.state
            .logs()
            .iter()
            .any(|line| line.contains("invalid input.bindings")),
        "invalid section logs a bounded diagnostic"
    );
}

#[test]
fn primary_drag_on_empty_workspace_draws_not_pans_and_click_selects_not_draws() {
    let (_temp, mut rt) = empty_rt("drawing-primary-drag", "{}\n");
    assert!(rt.state.camera.focus_point([10.0, 20.0], Some(2.0)));
    rt.frame(1.0 / 60.0);
    let before = rt.state.camera.view_transform();
    let baseline = fs::read_to_string(&rt.state.paths.state).unwrap();

    rt.pointer_move(480.0, 320.0);
    rt.pointer_down(480.0, 320.0);
    rt.pointer_move(520.0, 360.0);
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.state.camera.view_transform(),
        before,
        "primary drag must not pan"
    );
    assert!(!rt.state.camera.has_pending_persist());
    assert_eq!(fs::read_to_string(&rt.state.paths.state).unwrap(), baseline);
    assert_eq!(rt.state.session().capture, None);
    assert!(has_key(&rt, INK_KEY));
    let active = rt.state.drawing.active_stroke().expect("active stroke");
    assert_eq!(active.points.len(), 2);
    assert_point_close(active.points[0], [10.0, 20.0], "down world point");
    assert_point_close(active.points[1], [30.0, 40.0], "move world point");

    rt.pointer_up(520.0, 360.0);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.drawing.strokes().len(), 1);
    assert!(rt.state.drawing.active_stroke().is_none());
    let stroke = &rt.state.drawing.strokes()[0];
    assert_point_close(stroke.points[0], [10.0, 20.0], "stroke start");
    assert_point_close(stroke.points[1], [30.0, 40.0], "stroke end");
    assert_eq!(rt.state.camera.view_transform(), before);
    assert_eq!(fs::read_to_string(&rt.state.paths.state).unwrap(), baseline);
    assert!(has_key(&rt, INK_KEY));

    // A primary click does not add a stroke or change the camera.
    rt.pointer_move(480.0, 320.0);
    rt.pointer_down(480.0, 320.0);
    rt.pointer_up(480.0, 320.0);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.drawing.strokes().len(), 1);
    assert!(rt.state.drawing.active_stroke().is_none());
    assert_eq!(rt.state.camera.view_transform(), before);
    assert_eq!(fs::read_to_string(&rt.state.paths.state).unwrap(), baseline);
}

#[test]
fn secondary_drag_unbound_does_not_draw_and_bound_draw_works() {
    let (_temp, mut rt) = empty_rt("drawing-secondary-drag", "{}\n");
    let before = rt.state.camera.view_transform();

    // Default secondary drag is unbound and does nothing (no draw, no pan).
    rt.pointer_move(480.0, 320.0);
    rt.secondary_down(480.0, 320.0);
    rt.pointer_move(520.0, 360.0);
    rt.frame(1.0 / 60.0);
    rt.secondary_up(520.0, 360.0);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.drawing.strokes().is_empty());
    assert!(rt.state.drawing.active_stroke().is_none());
    assert_eq!(rt.state.camera.view_transform(), before);
    assert!(!has_key(&rt, INK_KEY));

    // Bound secondary drag draws and leaves the camera unchanged.
    write_config(
        &rt.state.paths.config.clone(),
        r#"{"input":{"bindings":{"secondary":{"drag":"draw"}}}}"#,
    );
    rt.frame(0.25);
    assert_eq!(
        rt.state.drag_bindings().action(BindingButton::Secondary),
        DragAction::Draw
    );
    rt.pointer_move(480.0, 320.0);
    rt.secondary_down(480.0, 320.0);
    rt.pointer_move(520.0, 360.0);
    rt.frame(1.0 / 60.0);
    assert!(has_key(&rt, INK_KEY));
    assert_eq!(rt.state.session().capture, None);
    rt.secondary_up(520.0, 360.0);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.drawing.strokes().len(), 1);
    assert_eq!(rt.state.camera.view_transform(), before);
    assert!(!rt.state.camera.has_pending_persist());

    // A stationary secondary click under drag=draw adds no stroke.
    rt.pointer_move(480.0, 320.0);
    rt.secondary_down(480.0, 320.0);
    rt.secondary_up(480.0, 320.0);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.drawing.strokes().len(), 1);
    assert!(rt.state.drawing.active_stroke().is_none());
}

#[test]
fn middle_drag_default_pans_without_draw_bound_draw_overrides_pan_and_none_restores_pan() {
    let (_temp, mut rt) = empty_rt("drawing-middle-drag", "{}\n");
    assert!(rt.state.camera.focus_point([10.0, 20.0], Some(2.0)));
    rt.frame(1.0 / 60.0);
    let before = rt.state.camera.view_transform();

    // Default middle drag pans the camera and never draws.
    rt.pointer_move(480.0, 320.0);
    rt.button_down(480.0, 320.0, PointerButton::Middle);
    rt.pointer_move(520.0, 350.0);
    rt.frame(1.0 / 60.0);
    assert!(!has_key(&rt, INK_KEY));
    assert!(rt.state.drawing.active_stroke().is_none());
    rt.button_up(520.0, 350.0, PointerButton::Middle);
    rt.frame(1.0 / 60.0);
    let panned = rt.state.camera.view_transform();
    assert_close(panned.center()[0], -10.0, 1e-3, "default middle pan x");
    assert_close(panned.center()[1], 5.0, 1e-3, "default middle pan y");
    assert_eq!(panned.zoom(), before.zoom());
    assert!(rt.state.drawing.strokes().is_empty());
    assert!(rt.state.session().capture.is_none());

    // Bind middle drag to draw: it preempts pan, does not persist or move the camera.
    write_config(
        &rt.state.paths.config.clone(),
        r#"{"input":{"bindings":{"primary":{"click":"select","drag":"draw"},"middle":{"drag":"draw"}}}}"#,
    );
    rt.frame(0.25);
    let before_middle_draw = rt.state.camera.view_transform();
    let baseline = fs::read_to_string(&rt.state.paths.state).unwrap();
    rt.pointer_move(480.0, 320.0);
    rt.button_down(480.0, 320.0, PointerButton::Middle);
    rt.pointer_move(540.0, 380.0);
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.state.camera.view_transform(),
        before_middle_draw,
        "bound middle drag draw must not pan"
    );
    assert!(!rt.state.camera.has_pending_persist());
    assert_eq!(fs::read_to_string(&rt.state.paths.state).unwrap(), baseline);
    assert_eq!(rt.state.session().capture, None);
    assert!(has_key(&rt, INK_KEY));
    assert_eq!(
        rt.state
            .drawing
            .active_stroke()
            .expect("active")
            .points
            .len(),
        2
    );
    rt.button_up(540.0, 380.0, PointerButton::Middle);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.drawing.strokes().len(), 1);
    assert_eq!(rt.state.camera.view_transform(), before_middle_draw);
    assert_eq!(fs::read_to_string(&rt.state.paths.state).unwrap(), baseline);
    assert!(!rt.state.camera.has_pending_persist());

    // Binding middle drag back to none restores panning.
    write_config(
        &rt.state.paths.config.clone(),
        r#"{"input":{"bindings":{"primary":{"click":"select","drag":"draw"},"middle":{"drag":"none"}}}}"#,
    );
    rt.frame(0.25);
    rt.pointer_move(480.0, 320.0);
    rt.button_down(480.0, 320.0, PointerButton::Middle);
    rt.pointer_move(520.0, 350.0);
    rt.frame(1.0 / 60.0);
    rt.button_up(520.0, 350.0, PointerButton::Middle);
    rt.frame(1.0 / 60.0);
    assert_ne!(
        rt.state.camera.view_transform(),
        before_middle_draw,
        "middle.drag=none restores middle-drag pan"
    );
    assert_eq!(rt.state.drawing.strokes().len(), 1);

    // Removing input.bindings restores defaults (middle drag still pans, primary draws).
    write_config(&rt.state.paths.config.clone(), "{}\n");
    rt.frame(0.25);
    let before_default_restore = rt.state.camera.view_transform();
    rt.pointer_move(480.0, 320.0);
    rt.button_down(480.0, 320.0, PointerButton::Middle);
    rt.pointer_move(520.0, 350.0);
    rt.frame(1.0 / 60.0);
    rt.button_up(520.0, 350.0, PointerButton::Middle);
    rt.frame(1.0 / 60.0);
    assert_ne!(
        rt.state.camera.view_transform(),
        before_default_restore,
        "removing bindings restores default middle view pan"
    );
    assert_eq!(rt.state.drawing.strokes().len(), 1);
    let _ = _temp;
}

#[test]
fn middle_click_select_stays_independent_with_middle_drag_draw_bound() {
    let (_temp, mut rt) = content_rt(
        "drawing-middle-click-select",
        r#"{"input":{"bindings":{"middle":{"click":"select","drag":"draw"}}}}"#,
    );
    let content = content_id(&rt);
    let element = attach(
        &rt,
        content,
        "renderDraggable",
        json!({"x": -40.0, "y": -20.0, "w": 80.0, "h": 40.0}),
        Some(Rect::new(-80.0, -60.0, 160.0, 120.0)),
    );
    rt.frame(1.0 / 60.0);
    let before = rt.state.camera.view_transform();

    // Middle click selects optimistically without drawing or panning.
    rt.pointer_move(480.0, 320.0);
    rt.button_down(480.0, 320.0, PointerButton::Middle);
    rt.button_up(480.0, 320.0, PointerButton::Middle);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.session().selected_node, Some(element));
    assert!(rt.state.drawing.strokes().is_empty());
    assert_eq!(rt.state.camera.view_transform(), before);

    // Middle drag with draw bound draws and does not select (clear selection first).
    rt.state.select_node(None).unwrap();
    rt.frame(1.0 / 60.0);
    rt.pointer_move(420.0, 300.0);
    rt.button_down(420.0, 300.0, PointerButton::Middle);
    rt.pointer_move(500.0, 360.0);
    rt.frame(1.0 / 60.0);
    rt.button_up(500.0, 360.0, PointerButton::Middle);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.drawing.strokes().len(), 1);
    assert_eq!(rt.state.session().selected_node, None);
    assert_eq!(rt.state.camera.view_transform(), before);
}

#[test]
fn secondary_click_select_and_drag_draw_are_independent() {
    let (_temp, mut rt) = content_rt(
        "drawing-secondary-click-select",
        r#"{"input":{"bindings":{"secondary":{"click":"select","drag":"draw"}}}}"#,
    );
    let content = content_id(&rt);
    let element = attach(
        &rt,
        content,
        "renderDraggable",
        json!({"x": -40.0, "y": -20.0, "w": 80.0, "h": 40.0}),
        Some(Rect::new(-80.0, -60.0, 160.0, 120.0)),
    );
    rt.frame(1.0 / 60.0);
    let before = rt.state.camera.view_transform();

    // Secondary click selects without adding a stroke or moving the camera.
    rt.pointer_move(480.0, 320.0);
    rt.secondary_down(480.0, 320.0);
    rt.secondary_up(480.0, 320.0);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.session().selected_node, Some(element));
    assert!(rt.state.drawing.strokes().is_empty());
    assert_eq!(rt.state.camera.view_transform(), before);

    // Secondary drag draws and never selects.
    rt.state.select_node(None).unwrap();
    rt.frame(1.0 / 60.0);
    rt.pointer_move(420.0, 300.0);
    rt.secondary_down(420.0, 300.0);
    rt.pointer_move(500.0, 360.0);
    rt.frame(1.0 / 60.0);
    rt.secondary_up(500.0, 360.0);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.drawing.strokes().len(), 1);
    assert_eq!(rt.state.session().selected_node, None);
    assert_eq!(rt.state.camera.view_transform(), before);
}

#[test]
fn live_binding_drop_does_not_cancel_active_secondary_drag_stroke() {
    for (tag, replacement) in [
        ("drop", json!({})),
        (
            "none",
            json!({"input": {"bindings": {"secondary": {"drag": "none"}}}}),
        ),
    ] {
        let (_temp, mut rt) = empty_rt(
            &format!("drawing-secondary-live-{tag}"),
            r#"{"input":{"bindings":{"secondary":{"drag":"draw"}}}}"#,
        );
        assert!(rt.state.camera.focus_point([10.0, 20.0], Some(2.0)));
        rt.frame(1.0 / 60.0);
        let before = rt.state.camera.view_transform();
        let config_path = rt.state.paths.config.clone();
        assert_eq!(rt.state.active_draw_gesture_button(), None);

        rt.pointer_move(480.0, 320.0);
        rt.secondary_down(480.0, 320.0);
        rt.pointer_move(510.0, 350.0);
        rt.frame(1.0 / 60.0);
        assert_eq!(
            rt.state.active_draw_gesture_button(),
            Some(PointerButton::Secondary)
        );
        assert_eq!(
            rt.state
                .drawing
                .active_stroke()
                .expect("active")
                .points
                .len(),
            2
        );

        // Live config update drops secondary drag draw while the button is still held. The
        // viewport must keep accepting secondary drag for the active gesture so Rune does not
        // synthesize a cancelled Up that would discard the in-progress stroke.
        write_config(&config_path, &replacement.to_string());
        rt.frame(0.25);
        rt.frame(1.0 / 60.0);
        assert_eq!(
            rt.state.drag_bindings().action(BindingButton::Secondary),
            DragAction::None,
            "{tag}: new binding applied"
        );
        let active = rt
            .state
            .drawing
            .active_stroke()
            .expect("active secondary stroke survives live binding drop");
        assert_eq!(active.points.len(), 2);
        assert_eq!(
            rt.state.active_draw_gesture_button(),
            Some(PointerButton::Secondary)
        );
        assert!(has_key(&rt, INK_KEY));

        // Move and distinct Up still extend and atomically commit one stroke.
        rt.pointer_move(550.0, 390.0);
        rt.frame(1.0 / 60.0);
        assert_eq!(
            rt.state
                .drawing
                .active_stroke()
                .expect("active")
                .points
                .len(),
            3
        );
        rt.secondary_up(560.0, 400.0);
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.drawing.strokes().len(), 1);
        assert_eq!(
            rt.state.drawing.strokes()[0].points.len(),
            4,
            "{tag}: distinct Up point appended and committed"
        );
        assert!(rt.state.drawing.active_stroke().is_none());
        assert_eq!(rt.state.active_draw_gesture_button(), None);
        assert_eq!(rt.state.camera.view_transform(), before);
        assert!(!rt.state.camera.has_pending_persist());

        // The next secondary drag under the new binding does not draw.
        rt.pointer_move(480.0, 320.0);
        rt.secondary_down(480.0, 320.0);
        rt.pointer_move(520.0, 360.0);
        rt.frame(1.0 / 60.0);
        rt.secondary_up(520.0, 360.0);
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.drawing.strokes().len(), 1);
        assert!(rt.state.drawing.active_stroke().is_none());
        assert_eq!(rt.state.camera.view_transform(), before);

        // With defaults restored, middle drag still pans without drawing.
        if tag == "drop" {
            rt.pointer_move(480.0, 320.0);
            rt.button_down(480.0, 320.0, PointerButton::Middle);
            rt.pointer_move(520.0, 350.0);
            rt.frame(1.0 / 60.0);
            rt.button_up(520.0, 350.0, PointerButton::Middle);
            rt.frame(1.0 / 60.0);
            assert_ne!(
                rt.state.camera.view_transform(),
                before,
                "middle drag still pans after default bindings restore"
            );
            assert_eq!(rt.state.drawing.strokes().len(), 1);
        }
    }
}

#[test]
fn live_binding_drop_does_not_cancel_active_middle_draw_stroke_and_restores_pan() {
    let (_temp, mut rt) = empty_rt(
        "drawing-middle-live",
        r#"{"input":{"bindings":{"middle":{"drag":"draw"}}}}"#,
    );
    assert!(rt.state.camera.focus_point([10.0, 20.0], Some(2.0)));
    rt.frame(1.0 / 60.0);
    let before = rt.state.camera.view_transform();
    let config_path = rt.state.paths.config.clone();

    rt.pointer_move(480.0, 320.0);
    rt.button_down(480.0, 320.0, PointerButton::Middle);
    rt.pointer_move(510.0, 350.0);
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.state.active_draw_gesture_button(),
        Some(PointerButton::Middle)
    );
    assert_eq!(
        rt.state
            .drawing
            .active_stroke()
            .expect("active")
            .points
            .len(),
        2
    );

    write_config(&config_path, "{}\n");
    rt.frame(0.25);
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.state.drag_bindings().action(BindingButton::Middle),
        DragAction::None
    );
    let active = rt
        .state
        .drawing
        .active_stroke()
        .expect("active middle stroke survives live binding drop");
    assert_eq!(active.points.len(), 2);

    rt.pointer_move(550.0, 390.0);
    rt.frame(1.0 / 60.0);
    rt.button_up(560.0, 400.0, PointerButton::Middle);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.drawing.strokes().len(), 1);
    assert_eq!(rt.state.drawing.strokes()[0].points.len(), 4);
    assert!(rt.state.drawing.active_stroke().is_none());
    assert_eq!(rt.state.active_draw_gesture_button(), None);
    assert_eq!(rt.state.camera.view_transform(), before);
    assert!(!rt.state.camera.has_pending_persist());

    // Default middle drag pans again and adds no stroke.
    rt.pointer_move(480.0, 320.0);
    rt.button_down(480.0, 320.0, PointerButton::Middle);
    rt.pointer_move(520.0, 350.0);
    rt.frame(1.0 / 60.0);
    rt.button_up(520.0, 350.0, PointerButton::Middle);
    rt.frame(1.0 / 60.0);
    assert_ne!(rt.state.camera.view_transform(), before);
    assert_eq!(rt.state.drawing.strokes().len(), 1);
}

#[test]
fn touch_and_pen_drags_do_not_draw_or_pan() {
    let (_temp, mut rt) = empty_rt("drawing-touch-pen", "{}\n");
    let before = rt.state.camera.view_transform();

    let pen_metrics = Some(PointerMetrics::new().with_pressure(0.4));
    rt.pointer_move_with(480.0, 320.0, PointerKind::Pen, 7, pen_metrics);
    rt.pointer_down_with(480.0, 320.0, PointerKind::Pen, 7, pen_metrics);
    rt.pointer_move_with(540.0, 380.0, PointerKind::Pen, 7, pen_metrics);
    rt.frame(1.0 / 60.0);
    rt.pointer_up_with(540.0, 380.0, PointerKind::Pen, 7, pen_metrics);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.drawing.strokes().is_empty());
    assert!(rt.state.drawing.active_stroke().is_none());
    assert_eq!(rt.state.camera.view_transform(), before);
    assert!(!has_key(&rt, INK_KEY));

    rt.touch(1, TouchPhase::Started, 400.0, 300.0, 0.0);
    rt.touch(1, TouchPhase::Moved, 460.0, 360.0, 0.02);
    rt.frame(1.0 / 60.0);
    rt.touch(1, TouchPhase::Ended, 460.0, 360.0, 0.04);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.drawing.strokes().is_empty());
    assert!(rt.state.drawing.active_stroke().is_none());
    assert_eq!(rt.state.camera.view_transform(), before);
    assert!(!has_key(&rt, INK_KEY));
}

#[test]
fn scripted_tool_consuming_drag_wins_and_no_stroke_is_added() {
    let (_temp, mut rt) = content_rt("drawing-tool-precedence", "{}\n");
    query_json(&rt.state, "setMode", vec![Data::from("consume")]);
    rt.frame(1.0 / 60.0);
    let before = rt.state.camera.view_transform();

    // Active scripted tool consumes drag Down and captures the gesture; no drawing happens.
    rt.pointer_move(480.0, 320.0);
    rt.pointer_down(480.0, 320.0);
    rt.pointer_move(530.0, 370.0);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.drawing.active_stroke().is_none());
    assert!(rt.state.drawing.strokes().is_empty());
    assert!(rt.state.session().capture.is_some());
    assert!(!has_key(&rt, INK_KEY));
    rt.pointer_up(540.0, 380.0);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.drawing.strokes().is_empty());
    assert!(rt.state.session().capture.is_none());
    assert_eq!(rt.state.camera.view_transform(), before);

    // Once the scripted tool passes, the bound primary drag draws again.
    query_json(&rt.state, "setMode", vec![Data::from("pass")]);
    rt.frame(1.0 / 60.0);
    rt.pointer_move(480.0, 320.0);
    rt.pointer_down(480.0, 320.0);
    rt.pointer_move(530.0, 370.0);
    rt.frame(1.0 / 60.0);
    rt.pointer_up(530.0, 370.0);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.drawing.strokes().len(), 1);
    assert_eq!(rt.state.session().capture, None);
}

#[test]
fn hold_menu_stationary_long_press_opens_menu_and_no_stroke() {
    let (_temp, mut rt) = empty_rt("drawing-hold-menu", "{}\n");
    rt.pointer_move(480.0, 320.0);
    rt.pointer_down(480.0, 320.0);
    advance(&mut rt, 0.32);
    assert!(!rt.state.tools.menu_open());
    advance(&mut rt, 0.04);
    assert!(rt.state.tools.menu_open(), "350 ms mouse hold opens menu");
    rt.pointer_up(480.0, 320.0);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.tools.menu_open());
    assert!(has_key(&rt, MENU_KEY));
    assert!(
        rt.state.drawing.active_stroke().is_none(),
        "long-press cancels the in-progress drawing gesture"
    );
    assert!(
        rt.state.drawing.strokes().is_empty(),
        "stationary hold adds no stroke"
    );
    assert!(!has_key(&rt, INK_KEY));
}

#[test]
fn default_primary_click_selects_element_without_draw_and_click_bindings_unchanged() {
    let (_temp, mut rt) = content_rt("drawing-click-selection", "{}\n");
    let content = content_id(&rt);
    let element = attach(
        &rt,
        content,
        "renderDraggable",
        json!({"x": -40.0, "y": -20.0, "w": 80.0, "h": 40.0}),
        Some(Rect::new(-80.0, -60.0, 160.0, 120.0)),
    );
    rt.frame(1.0 / 60.0);

    // Clicking the non-control part of the Element selects it and adds no stroke.
    let [x, y] = rt
        .state
        .camera
        .view_transform()
        .world_to_viewport([-70.0, 0.0]);
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.session().selected_node, Some(element));
    assert!(rt.state.drawing.strokes().is_empty());
    assert!(rt.state.drawing.active_stroke().is_none());
    assert!(!has_key(&rt, INK_KEY));

    // Primary drag draws a stroke and never selects.
    rt.state.select_node(None).unwrap();
    rt.frame(1.0 / 60.0);
    let world_before = rt.state.camera.view_transform();
    rt.pointer_move(200.0, 200.0);
    rt.pointer_down(200.0, 200.0);
    rt.pointer_move(260.0, 260.0);
    rt.frame(1.0 / 60.0);
    rt.pointer_up(260.0, 260.0);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.drawing.strokes().len(), 1);
    assert_eq!(rt.state.session().selected_node, None);
    assert_eq!(rt.state.camera.view_transform(), world_before);
    assert!(has_key(&rt, INK_KEY));
}
