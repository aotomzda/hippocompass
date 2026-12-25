mod common;

use std::fs;

use common::TempDir;
use hippocompass_host::draw_diag::{
    DrawDiag, DrawLogSpec, DrawMemorySink, ManualDrawClock, memory_monitor, parse_draw_log,
};
use hippocompass_host::drawing::{
    CenterlineSegment, DrawingDocument, StrokeStyle, smoothed_centerline,
};
use hippocompass_host::view::{
    BACKGROUND_KEY, GRID_KEY, INK_COMPLETED_KEY, INK_KEY, VIEWPORT_KEY, ink_shape,
};
use hippocompass_host::viewport::ViewTransform;
use hippocompass_host::{State, poll, view};
use rune::shape::Op;
use rune::{Env, PointerButton, PointerKind, Runtime};

fn write_config(path: &std::path::Path, text: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("create config dir");
    }
    fs::write(path, text).expect("write config");
}

fn runtime(state: State) -> Runtime<State> {
    let mut rt = Runtime::new(state, view, (960.0, 640.0), Env::new(true, 1.0));
    rt.poll = Some(poll);
    rt
}

fn memory_rt(tag: &str) -> (TempDir, Runtime<State>, DrawMemorySink, ManualDrawClock) {
    let temp = TempDir::new(tag);
    let paths = temp.paths();
    write_config(&paths.config, "{}\n");
    let clock = ManualDrawClock::new();
    let (diag, sink) = memory_monitor(&clock);
    let state = State::with_paths_and_viewport_and_draw_diag(paths, 960.0, 640.0, diag);
    let mut rt = runtime(state);
    rt.frame(0.0);
    (temp, rt, sink, clock)
}

fn disabled_rt(tag: &str) -> (TempDir, Runtime<State>) {
    let temp = TempDir::new(tag);
    let paths = temp.paths();
    write_config(&paths.config, "{}\n");
    let state =
        State::with_paths_and_viewport_and_draw_diag(paths, 960.0, 640.0, DrawDiag::disabled());
    let mut rt = runtime(state);
    rt.frame(0.0);
    (temp, rt)
}

fn keys(rt: &Runtime<State>) -> Vec<String> {
    rt.elements()
        .into_iter()
        .filter_map(|element| element.key)
        .collect()
}

fn field<'a>(line: &'a str, name: &str) -> &'a str {
    line.split_whitespace()
        .find_map(|part| part.strip_prefix(&format!("{name}=")))
        .unwrap_or_else(|| panic!("missing field {name} in {line}"))
}

fn drag(
    state: &mut State,
    button: PointerButton,
    phase: rune::Phase,
    x: f32,
    y: f32,
    dx: f32,
    dy: f32,
    cancelled: bool,
) -> bool {
    state.handle_drag_event(
        button,
        false,
        PointerKind::Mouse,
        phase,
        x,
        y,
        dx,
        dy,
        cancelled,
    )
}

fn stroke_shape_points(state: &State) -> Vec<[f32; 2]> {
    let shape = ink_shape(&state.drawing, &state.camera.view_transform()).expect("ink shape");
    let Op::Stroke { points, .. } = &shape.ops[0] else {
        panic!("expected stroke op");
    };
    points.clone()
}

fn expected_geometry(
    points: &[[f32; 2]],
    style: StrokeStyle,
    transform: &ViewTransform,
) -> (u64, u64, u64) {
    let mut doc = DrawingDocument::new();
    assert!(doc.begin(points[0], style));
    for &point in &points[1..] {
        assert!(doc.extend(point));
    }
    doc.finish().expect("finished stroke");
    let curve = smoothed_centerline(&doc.strokes()[0].points, style.width).expect("centerline");
    let quads = curve
        .segments
        .iter()
        .filter(|segment| matches!(segment, CenterlineSegment::Quad { .. }))
        .count() as u64;
    let filtered = quads + 2;
    let segments = curve.segments.len() as u64;
    let shape = ink_shape(&doc, transform).expect("ink shape");
    let Op::Stroke { points, .. } = &shape.ops[0] else {
        panic!("expected stroke op");
    };
    (filtered, segments, points.len() as u64)
}

#[test]
fn draw_log_spec_parser_is_exposed_without_env_mutation() {
    assert_eq!(parse_draw_log(None), DrawLogSpec::Disabled);
    assert_eq!(parse_draw_log(Some("0")), DrawLogSpec::Disabled);
    assert_eq!(parse_draw_log(Some("")), DrawLogSpec::Disabled);
    assert_eq!(parse_draw_log(Some("1")), DrawLogSpec::Stderr);
    assert_eq!(parse_draw_log(Some("stderr")), DrawLogSpec::Stderr);
    assert!(matches!(
        parse_draw_log(Some("/tmp/hippocompass-draw.log")),
        DrawLogSpec::File(_)
    ));
    let (diag, warning) = DrawDiag::from_spec(DrawLogSpec::Disabled);
    assert!(!diag.is_enabled());
    assert!(warning.is_none());
}

#[test]
fn actual_draw_stroke_emits_commit_summary_and_preserves_document_view_and_geometry() {
    let (_temp, mut rt, sink, _clock) = memory_rt("draw-monitor-commit");
    let (_temp_disabled, mut disabled_rt) = disabled_rt("draw-monitor-commit-disabled");
    assert_eq!(
        keys(&rt),
        keys(&disabled_rt),
        "initial view unchanged by monitoring"
    );
    let logs_before = rt.state.logs();

    for runtime in [&mut rt, &mut disabled_rt] {
        runtime.pointer_move(480.0, 320.0);
        runtime.pointer_down(480.0, 320.0);
        runtime.pointer_move(520.0, 360.0);
        runtime.frame(1.0 / 60.0);
        runtime.pointer_up(520.0, 360.0);
        runtime.frame(1.0 / 60.0);
    }

    assert_eq!(rt.state.drawing.strokes().len(), 1);
    assert_eq!(
        rt.state.drawing.strokes(),
        disabled_rt.state.drawing.strokes(),
        "raw drawing document unchanged by monitoring"
    );
    assert_eq!(
        rt.state.camera.view_transform(),
        disabled_rt.state.camera.view_transform()
    );
    assert_eq!(keys(&rt), keys(&disabled_rt));
    assert!(keys(&rt).contains(&INK_KEY.to_string()));
    assert_eq!(
        ink_shape(&rt.state.drawing, &rt.state.camera.view_transform()),
        ink_shape(
            &disabled_rt.state.drawing,
            &disabled_rt.state.camera.view_transform()
        ),
        "ink geometry unchanged by monitoring"
    );
    assert_eq!(rt.state.logs(), logs_before);
    assert!(
        !rt.state
            .logs()
            .iter()
            .any(|log| log.contains("draw-monitor"))
    );
    assert!(
        !disabled_rt
            .state
            .logs()
            .iter()
            .any(|log| log.contains("draw-monitor"))
    );

    let lines = sink.lines();
    assert_eq!(lines.len(), 1, "lines: {lines:?}");
    let line = &lines[0];
    assert!(line.starts_with("hippocompass-host: draw-monitor: stroke "));
    assert_eq!(field(line, "id"), "1");
    assert_eq!(field(line, "outcome"), "commit");
    assert_eq!(field(line, "events"), "3");
    assert_eq!(field(line, "accepted"), "2");
    assert_eq!(field(line, "ignored"), "1");
    assert_eq!(field(line, "raw"), "2");
    assert_eq!(field(line, "filtered"), "2");
    assert_eq!(field(line, "segments"), "1");
    assert_eq!(field(line, "flat"), "2");
    // Active build before Up plus the resolving commit build.
    assert_eq!(field(line, "builds"), "2");
    assert!(line.len() <= 1536);
    assert!(!line.contains('['));
    assert!(!line.contains('{'));
}

#[test]
fn direct_drag_counts_pointer_events_accepted_ignored_and_accurate_geometry_counts() {
    let (_temp, mut rt, sink, _clock) = memory_rt("draw-monitor-counts");
    sink.clear();

    // Default camera: viewport (480,320) is world (0,0), (520,360) is (40,40), (560,400) is
    // (80,80). The duplicate Move and duplicate Up are ignored samples.
    assert!(drag(
        &mut rt.state,
        PointerButton::Primary,
        rune::Phase::Down,
        480.0,
        320.0,
        0.0,
        0.0,
        false
    ));
    assert!(drag(
        &mut rt.state,
        PointerButton::Primary,
        rune::Phase::Move,
        480.0,
        320.0,
        0.0,
        0.0,
        false
    ));
    assert!(drag(
        &mut rt.state,
        PointerButton::Primary,
        rune::Phase::Move,
        520.0,
        360.0,
        40.0,
        40.0,
        false
    ));
    assert!(drag(
        &mut rt.state,
        PointerButton::Primary,
        rune::Phase::Move,
        560.0,
        400.0,
        80.0,
        80.0,
        false
    ));
    assert!(drag(
        &mut rt.state,
        PointerButton::Primary,
        rune::Phase::Up,
        560.0,
        400.0,
        80.0,
        80.0,
        false
    ));
    assert_eq!(rt.state.drawing.strokes().len(), 1);
    assert!(
        sink.lines().is_empty(),
        "commit summary waits for the ink build"
    );
    rt.frame(0.0);
    let lines = sink.lines();
    assert_eq!(lines.len(), 1, "lines: {lines:?}");
    let line = &lines[0];
    assert_eq!(field(line, "id"), "1");
    assert_eq!(field(line, "outcome"), "commit");
    assert_eq!(field(line, "events"), "5");
    assert_eq!(field(line, "accepted"), "3");
    assert_eq!(field(line, "ignored"), "2");
    assert_eq!(field(line, "raw"), "3");
    assert_eq!(field(line, "builds"), "1");

    let stroke = &rt.state.drawing.strokes()[0];
    let curve = smoothed_centerline(&stroke.points, stroke.style.width).expect("centerline");
    let quads = curve
        .segments
        .iter()
        .filter(|segment| {
            matches!(
                segment,
                hippocompass_host::drawing::CenterlineSegment::Quad { .. }
            )
        })
        .count() as u64;
    let expected_filtered = quads + 2;
    let expected_segments = curve.segments.len() as u64;
    let expected_flat = stroke_shape_points(&rt.state).len() as u64;
    assert_eq!(field(line, "filtered"), expected_filtered.to_string());
    assert_eq!(field(line, "segments"), expected_segments.to_string());
    assert_eq!(field(line, "flat"), expected_flat.to_string());
}

#[test]
fn cancel_summary_emits_immediately_without_a_following_ink_build() {
    let (_temp, mut rt, sink, _clock) = memory_rt("draw-monitor-cancel");
    sink.clear();

    assert!(drag(
        &mut rt.state,
        PointerButton::Primary,
        rune::Phase::Down,
        480.0,
        320.0,
        0.0,
        0.0,
        false
    ));
    assert!(drag(
        &mut rt.state,
        PointerButton::Primary,
        rune::Phase::Up,
        480.0,
        320.0,
        0.0,
        0.0,
        true
    ));
    assert!(rt.state.drawing.active_stroke().is_none());
    // No frame/view build after cancel: the cancel summary is already emitted.
    let lines = sink.lines();
    assert_eq!(lines.len(), 1, "lines: {lines:?}");
    let line = &lines[0];
    assert_eq!(field(line, "id"), "1");
    assert_eq!(field(line, "outcome"), "cancel");
    assert_eq!(field(line, "events"), "2");
    assert_eq!(field(line, "accepted"), "1");
    assert_eq!(field(line, "ignored"), "0");
    assert_eq!(field(line, "raw"), "1");
    assert_eq!(field(line, "builds"), "0");
    assert_eq!(field(line, "flat"), "0");

    // A stationary normal Up also cancels (duplicate final sample ignored) and still emits.
    assert!(drag(
        &mut rt.state,
        PointerButton::Primary,
        rune::Phase::Down,
        500.0,
        320.0,
        0.0,
        0.0,
        false
    ));
    assert!(drag(
        &mut rt.state,
        PointerButton::Primary,
        rune::Phase::Up,
        500.0,
        320.0,
        0.0,
        0.0,
        false
    ));
    let lines = sink.lines();
    assert_eq!(lines.len(), 2);
    let second = &lines[1];
    assert_eq!(field(second, "id"), "2");
    assert_eq!(field(second, "outcome"), "cancel");
    assert_eq!(field(second, "events"), "2");
    assert_eq!(field(second, "accepted"), "1");
    assert_eq!(field(second, "ignored"), "1");
    assert_eq!(field(second, "raw"), "1");
}

#[test]
fn cancel_before_build_reports_final_geometry_counts() {
    let (_temp, mut rt, sink, _clock) = memory_rt("draw-monitor-cancel-geometry");
    sink.clear();

    assert!(drag(
        &mut rt.state,
        PointerButton::Primary,
        rune::Phase::Down,
        480.0,
        320.0,
        0.0,
        0.0,
        false
    ));
    assert!(drag(
        &mut rt.state,
        PointerButton::Primary,
        rune::Phase::Move,
        520.0,
        360.0,
        40.0,
        40.0,
        false
    ));
    assert!(drag(
        &mut rt.state,
        PointerButton::Primary,
        rune::Phase::Move,
        560.0,
        440.0,
        80.0,
        120.0,
        false
    ));
    let active = rt.state.drawing.active_stroke().expect("active stroke");
    let points = active.points.clone();
    let style = active.style;
    let transform = rt.state.camera.view_transform();

    assert!(drag(
        &mut rt.state,
        PointerButton::Primary,
        rune::Phase::Up,
        560.0,
        440.0,
        80.0,
        120.0,
        true
    ));
    let lines = sink.lines();
    assert_eq!(lines.len(), 1, "lines: {lines:?}");
    let line = &lines[0];
    assert_eq!(field(line, "id"), "1");
    assert_eq!(field(line, "outcome"), "cancel");
    assert_eq!(field(line, "raw"), "3");
    assert_eq!(field(line, "builds"), "0");
    let (filtered, segments, flat) = expected_geometry(&points, style, &transform);
    assert!(filtered > 0 && segments > 0 && flat > 0);
    assert_eq!(field(line, "filtered"), filtered.to_string());
    assert_eq!(field(line, "segments"), segments.to_string());
    assert_eq!(field(line, "flat"), flat.to_string());
}

#[test]
fn cancel_after_build_with_appended_samples_reports_final_not_stale_geometry() {
    let (_temp, mut rt, sink, _clock) = memory_rt("draw-monitor-cancel-final");
    sink.clear();

    assert!(drag(
        &mut rt.state,
        PointerButton::Primary,
        rune::Phase::Down,
        480.0,
        320.0,
        0.0,
        0.0,
        false
    ));
    assert!(drag(
        &mut rt.state,
        PointerButton::Primary,
        rune::Phase::Move,
        520.0,
        360.0,
        40.0,
        40.0,
        false
    ));
    rt.frame(0.0);
    let active = rt.state.drawing.active_stroke().expect("active stroke");
    let old_points = active.points.clone();
    let style = active.style;
    let transform = rt.state.camera.view_transform();
    let old_geometry = expected_geometry(&old_points, style, &transform);

    // Append a curved final sample after the last ink build; cancel before another build.
    assert!(drag(
        &mut rt.state,
        PointerButton::Primary,
        rune::Phase::Move,
        560.0,
        440.0,
        80.0,
        120.0,
        false
    ));
    let points = rt
        .state
        .drawing
        .active_stroke()
        .expect("active stroke")
        .points
        .clone();
    assert_eq!(points.len(), 3);
    assert!(drag(
        &mut rt.state,
        PointerButton::Primary,
        rune::Phase::Up,
        560.0,
        440.0,
        80.0,
        120.0,
        true
    ));

    let lines = sink.lines();
    assert_eq!(lines.len(), 1, "lines: {lines:?}");
    let line = &lines[0];
    assert_eq!(field(line, "outcome"), "cancel");
    assert_eq!(field(line, "raw"), "3");
    assert_eq!(field(line, "builds"), "1");
    let final_geometry = expected_geometry(&points, style, &transform);
    assert_eq!(field(line, "filtered"), final_geometry.0.to_string());
    assert_eq!(field(line, "segments"), final_geometry.1.to_string());
    assert_eq!(field(line, "flat"), final_geometry.2.to_string());
    assert_ne!(
        final_geometry, old_geometry,
        "test geometry must differ from the stale 2-point build geometry"
    );
}

#[test]
fn empty_workspace_and_explicitly_disabled_state_emit_no_monitor_output() {
    let (_temp, mut rt, sink, _clock) = memory_rt("draw-monitor-empty");
    for _ in 0..4 {
        rt.frame(1.0 / 60.0);
    }
    assert_eq!(keys(&rt), vec![VIEWPORT_KEY, BACKGROUND_KEY, GRID_KEY]);
    assert!(sink.lines().is_empty());
    assert!(
        !rt.state
            .logs()
            .iter()
            .any(|log| log.contains("draw-monitor"))
    );

    let (_temp2, mut disabled) = disabled_rt("draw-monitor-disabled");
    disabled.pointer_move(480.0, 320.0);
    disabled.pointer_down(480.0, 320.0);
    disabled.pointer_move(520.0, 360.0);
    disabled.frame(1.0 / 60.0);
    disabled.pointer_up(520.0, 360.0);
    disabled.frame(1.0 / 60.0);
    assert_eq!(disabled.state.drawing.strokes().len(), 1);
    assert!(keys(&disabled).contains(&INK_KEY.to_string()));
    assert!(
        !disabled
            .state
            .logs()
            .iter()
            .any(|log| log.contains("draw-monitor"))
    );
}

#[test]
fn rolling_summary_cadence_aggregation_and_pan_does_not_mark_drag_input() {
    let (_temp, mut rt, sink, clock) = memory_rt("draw-monitor-rolling");
    sink.clear();

    // Build 1 at t=0: commit stroke via direct drag (marks drag-input); the frame poll sees the
    // drawing revision change (marks poll-drawing-revision), so the build cause is both.
    assert!(drag(
        &mut rt.state,
        PointerButton::Primary,
        rune::Phase::Down,
        480.0,
        320.0,
        0.0,
        0.0,
        false
    ));
    assert!(drag(
        &mut rt.state,
        PointerButton::Primary,
        rune::Phase::Move,
        520.0,
        360.0,
        40.0,
        40.0,
        false
    ));
    assert!(drag(
        &mut rt.state,
        PointerButton::Primary,
        rune::Phase::Up,
        520.0,
        360.0,
        40.0,
        40.0,
        false
    ));
    rt.frame(0.0);
    assert_eq!(rt.state.drawing.strokes().len(), 1);
    assert_eq!(sink.lines().len(), 1, "commit emitted, no rolling yet");
    assert!(sink.lines()[0].contains("outcome=commit"));

    // Build 2 at t=500ms: a native middle pan moves the camera and triggers a view build without
    // changing the drawing or marking drag-input; still below the 1 s window.
    clock.advance_ms(500);
    let camera_before = rt.state.camera.view_transform();
    assert!(!drag(
        &mut rt.state,
        PointerButton::Middle,
        rune::Phase::Down,
        480.0,
        320.0,
        0.0,
        0.0,
        false
    ));
    assert!(drag(
        &mut rt.state,
        PointerButton::Middle,
        rune::Phase::Move,
        510.0,
        350.0,
        30.0,
        30.0,
        false
    ));
    let _ = drag(
        &mut rt.state,
        PointerButton::Middle,
        rune::Phase::Up,
        510.0,
        350.0,
        30.0,
        30.0,
        false,
    );
    rt.frame(0.0);
    assert_ne!(rt.state.camera.view_transform(), camera_before);
    assert_eq!(rt.state.drawing.strokes().len(), 1);
    assert_eq!(
        sink.lines().len(),
        1,
        "below-window build emits no rolling summary"
    );

    // Build 3 at t=1100ms: a camera change triggers the next ink build after the window elapsed,
    // emitting exactly one rolling summary that includes the pan build as cause_other.
    clock.advance_ms(600);
    assert!(rt.state.camera.pan_by_screen_delta(1.0, 0.0));
    rt.frame(0.0);
    let lines = sink.lines();
    assert_eq!(lines.len(), 2, "lines: {lines:?}");
    let rolling = &lines[1];
    assert!(rolling.contains(" rolling "));
    assert_eq!(field(rolling, "window_ms"), "1100.000");
    assert_eq!(field(rolling, "builds"), "3");
    assert_eq!(field(rolling, "active"), "0");
    assert_eq!(field(rolling, "idle"), "3");
    assert_eq!(field(rolling, "interval_avg_ms"), "550.000");
    assert_eq!(field(rolling, "interval_max_ms"), "600.000");
    assert_eq!(field(rolling, "rate_hz"), "2.73");
    assert_eq!(field(rolling, "strokes_peak"), "1");
    assert_eq!(field(rolling, "strokes_total"), "3");
    assert_eq!(field(rolling, "cause_drag"), "0");
    assert_eq!(field(rolling, "cause_poll"), "0");
    assert_eq!(field(rolling, "cause_both"), "1");
    assert_eq!(field(rolling, "cause_other"), "2");
    for name in [
        "smooth_avg_us",
        "smooth_max_us",
        "flatten_avg_us",
        "flatten_max_us",
        "ink_avg_us",
        "ink_max_us",
        "view_avg_us",
        "view_max_us",
    ] {
        let value = field(rolling, name);
        assert!(
            value.parse::<u64>().is_ok(),
            "{name}={value} must be numeric"
        );
    }
    assert!(rolling.len() <= 1536);

    // A same-timestamp build after the reset does not re-emit immediately.
    assert!(rt.state.camera.pan_by_screen_delta(1.0, 0.0));
    rt.frame(0.0);
    assert_eq!(sink.lines().len(), 2);
}

#[test]
fn poll_drawing_revision_marking_does_not_change_poll_redraw_results() {
    let (_temp, mut rt, sink, _clock) = memory_rt("draw-monitor-poll-enabled");
    let (_temp2, mut disabled) = disabled_rt("draw-monitor-poll-disabled");
    sink.clear();

    assert!(rt.state.draw_begin([0.0, 0.0]));
    assert!(rt.state.draw_extend([10.0, 10.0]));
    assert!(disabled.state.draw_begin([0.0, 0.0]));
    assert!(disabled.state.draw_extend([10.0, 10.0]));

    let mut tx = rune::Tx::default();
    let enabled_changed = rt.state.poll(0.0, &mut tx);
    let disabled_changed = disabled.state.poll(0.0, &mut tx);
    assert_eq!(
        enabled_changed, disabled_changed,
        "drawing revision poll redraw result unchanged by monitoring"
    );
    assert!(enabled_changed);

    let mut tx = rune::Tx::default();
    let enabled_idle = rt.state.poll(0.0, &mut tx);
    let disabled_idle = disabled.state.poll(0.0, &mut tx);
    assert_eq!(
        enabled_idle, disabled_idle,
        "idle poll redraw result unchanged by monitoring"
    );
    assert!(!enabled_idle);
    assert!(sink.lines().is_empty(), "poll alone has no ink build");
}

#[test]
fn active_build_stats_accumulate_while_drawing_then_commit() {
    let (_temp, mut rt, sink, _clock) = memory_rt("draw-monitor-active");
    sink.clear();

    // Draw while a view builds mid-stroke, then finish on the next build.
    assert!(drag(
        &mut rt.state,
        PointerButton::Primary,
        rune::Phase::Down,
        480.0,
        320.0,
        0.0,
        0.0,
        false
    ));
    assert!(drag(
        &mut rt.state,
        PointerButton::Primary,
        rune::Phase::Move,
        520.0,
        360.0,
        40.0,
        40.0,
        false
    ));
    rt.frame(0.0);
    assert!(sink.lines().is_empty(), "no per-stroke line while active");
    assert!(drag(
        &mut rt.state,
        PointerButton::Primary,
        rune::Phase::Up,
        540.0,
        380.0,
        20.0,
        20.0,
        false
    ));
    rt.frame(0.0);
    let lines = sink.lines();
    assert_eq!(lines.len(), 1, "lines: {lines:?}");
    assert_eq!(field(&lines[0], "outcome"), "commit");
    assert_eq!(
        field(&lines[0], "builds"),
        "2",
        "one active build plus the final resolving commit build"
    );
    assert_eq!(field(&lines[0], "raw"), "3");
    assert_eq!(field(&lines[0], "accepted"), "3");
}

#[test]
fn rolling_summary_reports_ink_cache_hits_misses_and_cached_counts() {
    let (_temp, mut rt, sink, clock) = memory_rt("draw-monitor-cache-counters");
    sink.clear();

    // Build 1: active 2-point stroke; completed empty layer misses, active layer misses.
    assert!(rt.state.draw_begin([0.0, 0.0]));
    assert!(rt.state.draw_extend([40.0, 20.0]));
    rt.frame(0.0);
    let two_points = rt
        .state
        .drawing
        .active_stroke()
        .expect("active stroke")
        .points
        .clone();

    // Build 2: unrelated view rebuild with unchanged active stroke/transform hits both.
    rt.invalidate();
    rt.frame(0.0);

    // Build 3: active extend rebuilds only the active layer; completed stays hit.
    assert!(rt.state.draw_extend([80.0, 40.0]));
    rt.frame(0.0);
    let three_points = rt
        .state
        .drawing
        .active_stroke()
        .expect("active stroke")
        .points
        .clone();
    let style = rt
        .state
        .drawing
        .active_stroke()
        .expect("active style")
        .style;
    let transform = rt.state.camera.view_transform();

    // Build 4: finish bumps completed revision -> completed miss, no active layer; commit
    // summary drains with final geometry counts.
    assert_eq!(rt.state.draw_finish(), Some(1));
    rt.frame(0.0);

    // Build 5: static unrelated rebuild at +500 ms hits completed; no rolling yet.
    clock.advance_ms(500);
    rt.invalidate();
    rt.frame(0.0);

    // Build 6: at +1100 ms emits one rolling summary including all six builds.
    clock.advance_ms(600);
    rt.invalidate();
    rt.frame(0.0);

    let lines = sink.lines();
    assert_eq!(lines.len(), 2, "lines: {lines:?}");
    let commit = &lines[0];
    let rolling = &lines[1];

    let (g2_filtered, g2_segments, g2_flat) = expected_geometry(&two_points, style, &transform);
    let (g3_filtered, g3_segments, g3_flat) = expected_geometry(&three_points, style, &transform);
    assert_eq!(g2_segments, 1);
    assert!(g3_filtered > 0 && g3_segments > 0 && g3_flat > 0);

    assert_eq!(field(commit, "id"), "1");
    assert_eq!(field(commit, "outcome"), "commit");
    assert_eq!(field(commit, "raw"), "3");
    assert_eq!(field(commit, "filtered"), g3_filtered.to_string());
    assert_eq!(field(commit, "segments"), g3_segments.to_string());
    assert_eq!(field(commit, "flat"), g3_flat.to_string());

    assert!(rolling.contains(" rolling "));
    assert!(rolling.len() <= 1536);
    assert_eq!(field(rolling, "builds"), "6");
    assert_eq!(field(rolling, "active"), "3");
    assert_eq!(field(rolling, "idle"), "3");
    // Builds 2,3,5,6 hit completed; builds 1 (empty) and 4 (new stroke) missed.
    assert_eq!(field(rolling, "completed_hits"), "4");
    assert_eq!(field(rolling, "completed_misses"), "2");
    // Build 2 hit unchanged active; builds 1 and 3 missed; idle builds do not count active.
    assert_eq!(field(rolling, "active_hits"), "1");
    assert_eq!(field(rolling, "active_misses"), "2");
    assert_eq!(field(rolling, "strokes_peak"), "1");
    assert_eq!(field(rolling, "strokes_total"), "6");
    assert_eq!(field(rolling, "raw_peak"), "3");
    assert_eq!(field(rolling, "raw_total"), "16");
    assert_eq!(
        field(rolling, "filtered_total"),
        (2 * g2_filtered + 4 * g3_filtered).to_string(),
        "cache hits report stored filtered counts rather than zero"
    );
    assert_eq!(
        field(rolling, "flat_total"),
        (2 * g2_flat + 4 * g3_flat).to_string(),
        "cache hits report stored flattened counts rather than zero"
    );
    assert_eq!(
        field(rolling, "filtered_peak"),
        g2_filtered.max(g3_filtered).to_string()
    );
    assert_eq!(
        field(rolling, "flat_peak"),
        g2_flat.max(g3_flat).to_string()
    );
    for name in [
        "smooth_avg_us",
        "smooth_max_us",
        "flatten_avg_us",
        "flatten_max_us",
        "ink_avg_us",
        "ink_max_us",
        "view_avg_us",
        "view_max_us",
    ] {
        let value = field(rolling, name);
        assert!(
            value.parse::<u64>().is_ok(),
            "{name}={value} must be numeric"
        );
    }
}

#[test]
fn commit_summary_reports_final_geometry_for_culled_offscreen_stroke_and_pan_reveals_child() {
    let (_temp, mut rt, sink, _clock) = memory_rt("draw-monitor-culled-commit");
    sink.clear();

    assert!(rt.state.draw_begin([1000.0, 1000.0]));
    assert!(rt.state.draw_extend([1100.0, 1000.0]));
    let stroke = rt
        .state
        .drawing
        .active_stroke()
        .expect("active stroke")
        .clone();
    assert_eq!(rt.state.draw_finish(), Some(1));
    let transform = rt.state.camera.view_transform();
    rt.frame(0.0);

    let lines = sink.lines();
    assert_eq!(lines.len(), 1, "lines: {lines:?}");
    let line = &lines[0];
    let (filtered, segments, flat) = expected_geometry(&stroke.points, stroke.style, &transform);
    assert!(filtered > 0 && segments > 0 && flat > 0);
    assert_eq!(field(line, "outcome"), "commit");
    assert_eq!(field(line, "raw"), "2");
    assert_eq!(field(line, "filtered"), filtered.to_string());
    assert_eq!(field(line, "segments"), segments.to_string());
    assert_eq!(field(line, "flat"), flat.to_string());
    assert_eq!(field(line, "builds"), "1");

    // The culled stroke still has ink so the container is present, but no completed shape
    // child is emitted until it is visible.
    assert_eq!(
        keys(&rt),
        vec![VIEWPORT_KEY, BACKGROUND_KEY, GRID_KEY, INK_KEY]
    );
    assert!(rt.state.camera.focus_point([1050.0, 1000.0], Some(1.0)));
    rt.frame(0.0);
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
    assert_eq!(
        sink.lines().len(),
        1,
        "revealing emits no duplicate summary"
    );
}
#[test]
fn memory_sink_does_not_write_state_or_logs_and_ids_are_deterministic() {
    let (temp, mut rt, sink, _clock) = memory_rt("draw-monitor-isolation");
    sink.clear();
    let state_path = rt.state.paths.state.clone();
    let _ = fs::remove_file(&state_path);

    for expected_id in [1u64, 2u64] {
        assert!(drag(
            &mut rt.state,
            PointerButton::Primary,
            rune::Phase::Down,
            480.0,
            320.0 + expected_id as f32 * 10.0,
            0.0,
            0.0,
            false
        ));
        assert!(drag(
            &mut rt.state,
            PointerButton::Primary,
            rune::Phase::Move,
            500.0,
            340.0 + expected_id as f32 * 10.0,
            20.0,
            20.0,
            false
        ));
        assert!(drag(
            &mut rt.state,
            PointerButton::Primary,
            rune::Phase::Up,
            510.0,
            350.0 + expected_id as f32 * 10.0,
            10.0,
            10.0,
            false
        ));
        rt.frame(0.0);
        let lines = sink.lines();
        let stroke_lines: Vec<&String> = lines
            .iter()
            .filter(|line| line.contains(" stroke "))
            .collect();
        assert_eq!(stroke_lines.len(), expected_id as usize);
        assert_eq!(
            field(stroke_lines.last().expect("stroke line"), "id"),
            expected_id.to_string()
        );
        assert_eq!(
            field(stroke_lines.last().expect("stroke line"), "outcome"),
            "commit"
        );
    }
    assert!(
        !sink
            .lines()
            .iter()
            .any(|line| line.contains("outcome=cancel"))
    );

    let mut entries: Vec<String> = fs::read_dir(temp.path())
        .expect("temp dir")
        .map(|entry| {
            entry
                .expect("entry")
                .file_name()
                .to_string_lossy()
                .to_string()
        })
        .collect();
    entries.sort();
    assert_eq!(
        entries
            .iter()
            .filter(|entry| entry.contains("draw"))
            .count(),
        0,
        "no drawing monitor files in temp root: {entries:?}"
    );
    assert!(
        rt.state
            .logs()
            .iter()
            .all(|log| !log.contains("draw-monitor")),
        "monitor output never enters State::logs()"
    );
}
