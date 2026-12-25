//! Host-only opt-in drawing performance monitor (observability only).
//!
//! The monitor is owned by host `State` and instrumented from drawing/revision/redraw hooks
//! (`lib.rs`) and view/ink-build hooks (`view.rs`). It is disabled by default and changes no
//! drawing, geometry, smoothing, flattening, redraw, input, config, persistence, or scripting
//! behavior. Enable it with `HIPPOCOMPASS_DRAW_LOG`: unset, empty, or `0` disables; `1` or
//! `stderr` writes to stderr; any other non-empty value is an append/create file path (parent
//! directories are never created and no default path is used). Output never goes through the
//! host `LogBuffer` (`State::logs()`) or durable state.
//!
//! Disabled monitoring is structurally zero-work: `DrawDiag` holds no `Monitor` box, counters,
//! formatter state, or sink, and every hook returns after an inline bool/option check without
//! reading a clock, allocating, formatting, or writing. Enabled monitoring uses `Instant` only
//! for timing, keeps fixed-field bounded lines with saturating counters, and formats diagnostic
//! output that is not a stable public API.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::fs::{File, OpenOptions};
use std::io::{BufWriter, Write};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Instant;

/// Environment variable selecting the drawing monitor output destination at state init.
pub const DRAW_LOG_ENV: &str = "HIPPOCOMPASS_DRAW_LOG";
/// Consistent prefix of every drawing monitor output line.
pub const LOG_PREFIX: &str = "hippocompass-host: draw-monitor:";

/// Maximum diagnostic line length in bytes (bounded writer/format guard).
const MAX_LINE_BYTES: usize = 1536;
/// Maximum warning line length in bytes.
const MAX_WARNING_BYTES: usize = 256;
/// Rolling summary window length in nanoseconds (1 second).
const WINDOW_NS: u64 = 1_000_000_000;
/// Bound on commit summaries waiting for their final ink build.
const MAX_PENDING_COMMITS: usize = 16;

/// Output destination parsed from `HIPPOCOMPASS_DRAW_LOG`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DrawLogSpec {
    /// Off (`None`, empty, or `"0"`).
    Disabled,
    /// Stderr sink (`"1"` or `"stderr"`).
    Stderr,
    /// Append/create file path (any other non-empty value, used verbatim).
    File(PathBuf),
}

/// Pure parser for the `HIPPOCOMPASS_DRAW_LOG` value.
pub fn parse_draw_log(value: Option<&str>) -> DrawLogSpec {
    match value {
        None | Some("") | Some("0") => DrawLogSpec::Disabled,
        Some("1") | Some("stderr") => DrawLogSpec::Stderr,
        Some(path) => DrawLogSpec::File(PathBuf::from(path)),
    }
}

/// Cloneable handle to a bounded in-memory test sink.
#[derive(Clone, Default)]
pub struct DrawMemorySink {
    lines: Rc<RefCell<Vec<String>>>,
}

impl DrawMemorySink {
    /// Create an empty in-memory sink.
    pub fn new() -> Self {
        Self::default()
    }

    /// Lines written so far (oldest first, without trailing newlines).
    pub fn lines(&self) -> Vec<String> {
        self.lines.borrow().clone()
    }

    /// Clear recorded lines.
    pub fn clear(&self) {
        self.lines.borrow_mut().clear();
    }

    fn push(&self, line: &str) {
        self.lines.borrow_mut().push(line.to_string());
    }
}

/// Deterministic manual clock for tests (nanoseconds since an arbitrary origin).
#[derive(Clone)]
pub struct ManualDrawClock {
    now_ns: Rc<Cell<u64>>,
}

impl ManualDrawClock {
    /// Start at zero.
    pub fn new() -> Self {
        Self {
            now_ns: Rc::new(Cell::new(0)),
        }
    }

    /// Advance by `ms` milliseconds (saturating).
    pub fn advance_ms(&self, ms: u64) {
        self.advance_ns(ms.saturating_mul(1_000_000));
    }

    /// Advance by `us` microseconds (saturating).
    pub fn advance_us(&self, us: u64) {
        self.advance_ns(us.saturating_mul(1_000));
    }

    /// Advance by `ns` nanoseconds (saturating).
    pub fn advance_ns(&self, ns: u64) {
        let next = self.now_ns.get().saturating_add(ns);
        self.now_ns.set(next);
    }

    /// Current manual time in whole milliseconds.
    pub fn now_ms(&self) -> u64 {
        self.now_ns.get() / 1_000_000
    }

    #[cfg(test)]
    pub(crate) fn now_ns_current(&self) -> u64 {
        self.now_ns.get()
    }
}

impl Default for ManualDrawClock {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone)]
enum Clock {
    Real { base: Instant },
    Manual(Rc<Cell<u64>>),
}

impl Clock {
    fn real() -> Self {
        Self::Real {
            base: Instant::now(),
        }
    }

    fn now_ns(&self) -> u64 {
        match self {
            Self::Real { base } => {
                let elapsed = base.elapsed().as_nanos();
                elapsed.min(u128::from(u64::MAX)) as u64
            }
            Self::Manual(now) => now.get(),
        }
    }
}

#[derive(Clone)]
enum WarnSink {
    Stderr,
    #[cfg(test)]
    Memory(Rc<RefCell<Vec<String>>>),
}

impl WarnSink {
    fn emit(&self, line: &str) {
        match self {
            Self::Stderr => write_stderr_line(line),
            #[cfg(test)]
            Self::Memory(lines) => lines.borrow_mut().push(line.to_string()),
        }
    }
}

enum Sink {
    Stderr,
    File {
        writer: BufWriter<File>,
    },
    Memory(DrawMemorySink),
    Disabled,
    #[cfg(test)]
    Failing {
        remaining: u32,
    },
}

impl Sink {
    fn write_line(&mut self, line: &str) -> Result<(), Option<String>> {
        match self {
            Self::Stderr => {
                let mut stderr = std::io::stderr().lock();
                stderr
                    .write_all(line.as_bytes())
                    .map_err(|e| Some(format!("stderr write failed: {e}")))?;
                stderr
                    .write_all(b"\n")
                    .map_err(|e| Some(format!("stderr write failed: {e}")))?;
                stderr
                    .flush()
                    .map_err(|e| Some(format!("stderr flush failed: {e}")))?;
                Ok(())
            }
            Self::File { writer } => {
                writer
                    .write_all(line.as_bytes())
                    .map_err(|e| Some(format!("file write failed: {e}")))?;
                writer
                    .write_all(b"\n")
                    .map_err(|e| Some(format!("file write failed: {e}")))?;
                writer
                    .flush()
                    .map_err(|e| Some(format!("file flush failed: {e}")))?;
                Ok(())
            }
            Self::Memory(memory) => {
                memory.push(line);
                Ok(())
            }
            Self::Disabled => Ok(()),
            #[cfg(test)]
            Self::Failing { remaining } => {
                if *remaining == 0 {
                    Err(Some("simulated write failure".to_string()))
                } else {
                    *remaining -= 1;
                    Ok(())
                }
            }
        }
    }
}

fn write_stderr_line(line: &str) {
    let mut stderr = std::io::stderr().lock();
    let _ = stderr.write_all(line.as_bytes());
    let _ = stderr.write_all(b"\n");
    let _ = stderr.flush();
}

fn bounded_line(line: String, max_bytes: usize) -> String {
    if line.len() <= max_bytes {
        return line;
    }
    let mut end = max_bytes;
    while end > 0 && !line.is_char_boundary(end) {
        end -= 1;
    }
    let mut truncated = line;
    truncated.truncate(end);
    truncated
}

fn bounded_warning(message: &str) -> String {
    let sanitized = message.replace(['\n', '\r'], " ");
    bounded_line(
        format!("{LOG_PREFIX} warning: {sanitized}"),
        MAX_WARNING_BYTES,
    )
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct StrokeGeometry {
    pub id: u64,
    pub filtered: u64,
    pub segments: u64,
    pub flattened: u64,
}

/// One measured ink-build sample handed from the view to the monitor.
#[derive(Clone)]
pub(crate) struct InkBuildSample {
    pub active: bool,
    pub completed_hit: bool,
    pub active_hit: bool,
    pub completed_strokes: u64,
    pub raw_points: u64,
    pub filtered_points: u64,
    pub flattened_points: u64,
    pub smoothing_ns: u64,
    pub flatten_ns: u64,
    pub ink_ns: u64,
    pub geometry: Vec<StrokeGeometry>,
}

#[derive(Clone, Copy, Default)]
struct GeometryCounts {
    filtered: u64,
    segments: u64,
    flattened: u64,
}

impl From<StrokeGeometry> for GeometryCounts {
    fn from(geometry: StrokeGeometry) -> Self {
        Self {
            filtered: geometry.filtered,
            segments: geometry.segments,
            flattened: geometry.flattened,
        }
    }
}

#[derive(Clone, Copy, Default)]
struct TimingAgg {
    count: u64,
    sum_ns: u64,
    max_ns: u64,
}

impl TimingAgg {
    fn add(&mut self, ns: u64) {
        self.count = self.count.saturating_add(1);
        self.sum_ns = self.sum_ns.saturating_add(ns);
        self.max_ns = self.max_ns.max(ns);
    }

    fn avg_ns(&self) -> u64 {
        if self.count == 0 {
            0
        } else {
            self.sum_ns / self.count
        }
    }
}

#[derive(Clone, Copy, Default)]
struct BuildStats {
    smoothing: TimingAgg,
    flatten: TimingAgg,
    ink: TimingAgg,
}

impl BuildStats {
    fn add_build(&mut self, smoothing_ns: u64, flatten_ns: u64, ink_ns: u64) {
        self.smoothing.add(smoothing_ns);
        self.flatten.add(flatten_ns);
        self.ink.add(ink_ns);
    }

    fn builds(&self) -> u64 {
        self.smoothing.count
    }
}

struct ActiveStroke {
    id: u64,
    started_ns: u64,
    events: u64,
    accepted: u64,
    ignored: u64,
    stats: BuildStats,
}

struct PendingCommit {
    id: u64,
    duration_ns: u64,
    events: u64,
    accepted: u64,
    ignored: u64,
    raw: u64,
    stats: BuildStats,
}

#[derive(Clone, Copy)]
enum Cause {
    Drag,
    Poll,
    Both,
    Other,
}

struct RollingWindow {
    start_ns: u64,
    last_build_ns: Option<u64>,
    builds: u64,
    active_builds: u64,
    idle_builds: u64,
    intervals: TimingAgg,
    smoothing: TimingAgg,
    flatten: TimingAgg,
    ink: TimingAgg,
    view: TimingAgg,
    strokes_peak: u64,
    strokes_total: u64,
    raw_peak: u64,
    raw_total: u64,
    filtered_peak: u64,
    filtered_total: u64,
    flat_peak: u64,
    flat_total: u64,
    cause_drag: u64,
    cause_poll: u64,
    cause_both: u64,
    cause_other: u64,
    completed_hits: u64,
    completed_misses: u64,
    active_hits: u64,
    active_misses: u64,
}

impl RollingWindow {
    fn new(start_ns: u64, last_build_ns: Option<u64>) -> Self {
        Self {
            start_ns,
            last_build_ns,
            builds: 0,
            active_builds: 0,
            idle_builds: 0,
            intervals: TimingAgg::default(),
            smoothing: TimingAgg::default(),
            flatten: TimingAgg::default(),
            ink: TimingAgg::default(),
            view: TimingAgg::default(),
            strokes_peak: 0,
            strokes_total: 0,
            raw_peak: 0,
            raw_total: 0,
            filtered_peak: 0,
            filtered_total: 0,
            flat_peak: 0,
            flat_total: 0,
            cause_drag: 0,
            cause_poll: 0,
            cause_both: 0,
            cause_other: 0,
            completed_hits: 0,
            completed_misses: 0,
            active_hits: 0,
            active_misses: 0,
        }
    }

    fn add(&mut self, now_ns: u64, sample: &InkBuildSample, total_view_ns: u64, cause: Cause) {
        if let Some(last) = self.last_build_ns {
            self.intervals.add(now_ns.saturating_sub(last));
        }
        self.last_build_ns = Some(now_ns);
        self.builds = self.builds.saturating_add(1);
        if sample.active {
            self.active_builds = self.active_builds.saturating_add(1);
        } else {
            self.idle_builds = self.idle_builds.saturating_add(1);
        }
        self.smoothing.add(sample.smoothing_ns);
        self.flatten.add(sample.flatten_ns);
        self.ink.add(sample.ink_ns);
        self.view.add(total_view_ns);
        let strokes = sample
            .completed_strokes
            .saturating_add(u64::from(sample.active));
        self.strokes_peak = self.strokes_peak.max(strokes);
        self.strokes_total = self.strokes_total.saturating_add(strokes);
        self.raw_peak = self.raw_peak.max(sample.raw_points);
        self.raw_total = self.raw_total.saturating_add(sample.raw_points);
        self.filtered_peak = self.filtered_peak.max(sample.filtered_points);
        self.filtered_total = self.filtered_total.saturating_add(sample.filtered_points);
        self.flat_peak = self.flat_peak.max(sample.flattened_points);
        self.flat_total = self.flat_total.saturating_add(sample.flattened_points);
        match cause {
            Cause::Drag => self.cause_drag = self.cause_drag.saturating_add(1),
            Cause::Poll => self.cause_poll = self.cause_poll.saturating_add(1),
            Cause::Both => self.cause_both = self.cause_both.saturating_add(1),
            Cause::Other => self.cause_other = self.cause_other.saturating_add(1),
        }
        if sample.completed_hit {
            self.completed_hits = self.completed_hits.saturating_add(1);
        } else {
            self.completed_misses = self.completed_misses.saturating_add(1);
        }
        if sample.active {
            if sample.active_hit {
                self.active_hits = self.active_hits.saturating_add(1);
            } else {
                self.active_misses = self.active_misses.saturating_add(1);
            }
        }
    }

    fn format_line(&self, now_ns: u64) -> String {
        let elapsed_ns = now_ns.saturating_sub(self.start_ns);
        let line = format!(
            "{LOG_PREFIX} rolling window_ms={} builds={} active={} idle={} interval_avg_ms={} interval_max_ms={} rate_hz={} smooth_avg_us={} smooth_max_us={} flatten_avg_us={} flatten_max_us={} ink_avg_us={} ink_max_us={} view_avg_us={} view_max_us={} strokes_peak={} strokes_total={} raw_peak={} raw_total={} filtered_peak={} filtered_total={} flat_peak={} flat_total={} cause_drag={} cause_poll={} cause_both={} cause_other={} completed_hits={} completed_misses={} active_hits={} active_misses={}",
            fmt_ms3(elapsed_ns),
            self.builds,
            self.active_builds,
            self.idle_builds,
            fmt_ms3(self.intervals.avg_ns()),
            fmt_ms3(self.intervals.max_ns),
            fmt_rate(self.builds, elapsed_ns),
            fmt_us(self.smoothing.avg_ns()),
            fmt_us(self.smoothing.max_ns),
            fmt_us(self.flatten.avg_ns()),
            fmt_us(self.flatten.max_ns),
            fmt_us(self.ink.avg_ns()),
            fmt_us(self.ink.max_ns),
            fmt_us(self.view.avg_ns()),
            fmt_us(self.view.max_ns),
            self.strokes_peak,
            self.strokes_total,
            self.raw_peak,
            self.raw_total,
            self.filtered_peak,
            self.filtered_total,
            self.flat_peak,
            self.flat_total,
            self.cause_drag,
            self.cause_poll,
            self.cause_both,
            self.cause_other,
            self.completed_hits,
            self.completed_misses,
            self.active_hits,
            self.active_misses,
        );
        bounded_line(line, MAX_LINE_BYTES)
    }
}

fn fmt_ms3(ns: u64) -> String {
    let us = ns / 1_000;
    format!("{}.{:03}", us / 1_000, us % 1_000)
}

fn fmt_us(ns: u64) -> u64 {
    ns / 1_000
}

fn fmt_rate(count: u64, duration_ns: u64) -> String {
    if duration_ns == 0 {
        return "0.00".to_string();
    }
    let rate = count as f64 * 1_000_000_000.0 / duration_ns as f64;
    if rate.is_finite() {
        format!("{rate:.2}")
    } else {
        "0.00".to_string()
    }
}

fn format_stroke_line(commit: &PendingCommit, geometry: GeometryCounts, outcome: &str) -> String {
    let line = format!(
        "{LOG_PREFIX} stroke id={} outcome={} dur_ms={} events={} accepted={} ignored={} raw={} filtered={} segments={} flat={} rate_hz={} builds={} smooth_avg_us={} smooth_max_us={} flatten_avg_us={} flatten_max_us={} ink_avg_us={} ink_max_us={}",
        commit.id,
        outcome,
        fmt_ms3(commit.duration_ns),
        commit.events,
        commit.accepted,
        commit.ignored,
        commit.raw,
        geometry.filtered,
        geometry.segments,
        geometry.flattened,
        fmt_rate(commit.events, commit.duration_ns),
        commit.stats.builds(),
        fmt_us(commit.stats.smoothing.avg_ns()),
        fmt_us(commit.stats.smoothing.max_ns),
        fmt_us(commit.stats.flatten.avg_ns()),
        fmt_us(commit.stats.flatten.max_ns),
        fmt_us(commit.stats.ink.avg_ns()),
        fmt_us(commit.stats.ink.max_ns),
    );
    bounded_line(line, MAX_LINE_BYTES)
}

struct Monitor {
    clock: Clock,
    sink: Sink,
    warn: WarnSink,
    warned_write: bool,
    sink_failed: bool,
    cause_drag: bool,
    cause_poll: bool,
    active: Option<ActiveStroke>,
    pending: VecDeque<PendingCommit>,
    window: Option<RollingWindow>,
}

impl Monitor {
    fn new(clock: Clock, sink: Sink, warn: WarnSink) -> Self {
        Self {
            clock,
            sink,
            warn,
            warned_write: false,
            sink_failed: false,
            cause_drag: false,
            cause_poll: false,
            active: None,
            pending: VecDeque::new(),
            window: None,
        }
    }

    fn emit_line(&mut self, line: &str) {
        if self.sink_failed || matches!(self.sink, Sink::Disabled) {
            return;
        }
        if let Err(reason) = self.sink.write_line(line) {
            self.sink_failed = true;
            self.sink = Sink::Disabled;
            if let Some(reason) = reason
                && !self.warned_write
            {
                self.warned_write = true;
                self.warn
                    .emit(&bounded_warning(&format!("{reason}; monitoring disabled")));
            }
        }
    }

    fn note_drag_input(&mut self) {
        self.cause_drag = true;
    }

    fn note_poll_drawing_revision(&mut self) {
        self.cause_poll = true;
    }

    fn stroke_begin(&mut self, id: u64) {
        self.active = Some(ActiveStroke {
            id,
            started_ns: self.clock.now_ns(),
            events: 0,
            accepted: 1,
            ignored: 0,
            stats: BuildStats::default(),
        });
    }

    fn stroke_finish(&mut self, id: u64, raw_points: u64) {
        let Some(active) = self.active.take() else {
            return;
        };
        if active.id != id {
            self.active = Some(active);
            return;
        }
        let duration_ns = self.clock.now_ns().saturating_sub(active.started_ns);
        if self.pending.len() >= MAX_PENDING_COMMITS
            && let Some(oldest) = self.pending.pop_front()
        {
            let line = format_stroke_line(&oldest, GeometryCounts::default(), "commit");
            self.emit_line(&line);
        }
        self.pending.push_back(PendingCommit {
            id,
            duration_ns,
            events: active.events,
            accepted: active.accepted,
            ignored: active.ignored,
            raw: raw_points,
            stats: active.stats,
        });
    }

    fn stroke_cancel(&mut self, id: u64, raw_points: u64, geometry: GeometryCounts) {
        let Some(active) = self.active.take() else {
            return;
        };
        if active.id != id {
            self.active = Some(active);
            return;
        }
        let duration_ns = self.clock.now_ns().saturating_sub(active.started_ns);
        let cancelled = PendingCommit {
            id,
            duration_ns,
            events: active.events,
            accepted: active.accepted,
            ignored: active.ignored,
            raw: raw_points,
            stats: active.stats,
        };
        let line = format_stroke_line(&cancelled, geometry, "cancel");
        self.emit_line(&line);
    }

    fn note_pointer_event(&mut self) {
        if let Some(active) = &mut self.active {
            active.events = active.events.saturating_add(1);
        }
    }

    fn note_accepted(&mut self) {
        if let Some(active) = &mut self.active {
            active.accepted = active.accepted.saturating_add(1);
        }
    }

    fn note_ignored(&mut self) {
        if let Some(active) = &mut self.active {
            active.ignored = active.ignored.saturating_add(1);
        }
    }

    fn finish_view(&mut self, view_start_ns: u64, ink: Option<InkBuildSample>) {
        let drag = std::mem::take(&mut self.cause_drag);
        let poll = std::mem::take(&mut self.cause_poll);
        let Some(sample) = ink else {
            return;
        };
        let now_ns = self.clock.now_ns();
        let total_view_ns = now_ns.saturating_sub(view_start_ns);
        let cause = match (drag, poll) {
            (true, true) => Cause::Both,
            (true, false) => Cause::Drag,
            (false, true) => Cause::Poll,
            (false, false) => Cause::Other,
        };
        if let Some(active) = &mut self.active {
            active
                .stats
                .add_build(sample.smoothing_ns, sample.flatten_ns, sample.ink_ns);
        }
        while let Some(mut pending) = self.pending.pop_front() {
            pending
                .stats
                .add_build(sample.smoothing_ns, sample.flatten_ns, sample.ink_ns);
            let geometry = sample
                .geometry
                .iter()
                .find(|g| g.id == pending.id)
                .map(|g| GeometryCounts {
                    filtered: g.filtered,
                    segments: g.segments,
                    flattened: g.flattened,
                })
                .unwrap_or_default();
            let line = format_stroke_line(&pending, geometry, "commit");
            self.emit_line(&line);
        }
        let emit_rolling = {
            if self.window.is_none() {
                self.window = Some(RollingWindow::new(now_ns, None));
            }
            let window = self.window.as_mut().expect("window initialized");
            window.add(now_ns, &sample, total_view_ns, cause);
            now_ns.saturating_sub(window.start_ns) >= WINDOW_NS
        };
        if emit_rolling && let Some(window) = self.window.take() {
            let line = window.format_line(now_ns);
            self.emit_line(&line);
            self.window = Some(RollingWindow::new(now_ns, Some(now_ns)));
        }
    }
}

/// Host-owned drawing performance monitor handle held by `State`.
///
/// Disabled holds no monitor allocation; enabled owns the clock, sink, counters, active/pending
/// stroke tracking, and rolling window behind UI-thread interior mutability so `view(&State)`
/// can record timings.
pub struct DrawDiag {
    active: Cell<bool>,
    monitor: Option<RefCell<Box<Monitor>>>,
}

impl DrawDiag {
    /// A permanently disabled monitor (no allocation, no work).
    pub fn disabled() -> Self {
        Self {
            active: Cell::new(false),
            monitor: None,
        }
    }

    /// Whether monitoring is currently enabled.
    pub fn is_enabled(&self) -> bool {
        self.active.get()
    }

    /// Production constructor reading `HIPPOCOMPASS_DRAW_LOG`; an open failure writes one
    /// bounded warning to stderr and disables monitoring.
    pub fn from_env() -> Self {
        let raw = std::env::var(DRAW_LOG_ENV).ok();
        let spec = parse_draw_log(raw.as_deref());
        let (diag, warning) = Self::from_spec(spec);
        if let Some(warning) = warning {
            write_stderr_line(&warning);
        }
        diag
    }

    /// Build a monitor from a parsed spec without touching stderr. File open failure returns the
    /// disabled monitor plus one bounded warning line.
    pub fn from_spec(spec: DrawLogSpec) -> (Self, Option<String>) {
        match spec {
            DrawLogSpec::Disabled => (Self::disabled(), None),
            DrawLogSpec::Stderr => (
                Self::enabled(Monitor::new(Clock::real(), Sink::Stderr, WarnSink::Stderr)),
                None,
            ),
            DrawLogSpec::File(path) => {
                match OpenOptions::new().create(true).append(true).open(&path) {
                    Ok(file) => (
                        Self::enabled(Monitor::new(
                            Clock::real(),
                            Sink::File {
                                writer: BufWriter::new(file),
                            },
                            WarnSink::Stderr,
                        )),
                        None,
                    ),
                    Err(error) => (
                        Self::disabled(),
                        Some(bounded_warning(&format!(
                            "could not open draw log {}: {error}",
                            path.display()
                        ))),
                    ),
                }
            }
        }
    }

    fn enabled(monitor: Monitor) -> Self {
        Self {
            active: Cell::new(true),
            monitor: Some(RefCell::new(Box::new(monitor))),
        }
    }

    fn update(&self, update: impl FnOnce(&mut Monitor)) {
        if !self.active.get() {
            return;
        }
        let Some(monitor) = &self.monitor else {
            return;
        };
        let mut monitor = monitor.borrow_mut();
        update(&mut monitor);
        if monitor.sink_failed {
            self.active.set(false);
        }
    }

    /// Current monitor clock in nanoseconds (enabled paths only; disabled returns 0 without
    /// touching a clock).
    pub(crate) fn now_ns(&self) -> u64 {
        if !self.active.get() {
            return 0;
        }
        match &self.monitor {
            Some(monitor) => monitor.borrow().clock.now_ns(),
            None => 0,
        }
    }

    /// Whether the monitor needs per-stroke geometry for this stroke id (uncached
    /// `ink_shape` measurement path; enabled path only).
    pub(crate) fn stroke_interesting(&self, stroke_id: u64) -> bool {
        if !self.active.get() {
            return false;
        }
        let Some(monitor) = &self.monitor else {
            return false;
        };
        let monitor = monitor.borrow();
        monitor
            .pending
            .iter()
            .any(|pending| pending.id == stroke_id)
    }

    /// Pending committed stroke ids whose commit summary will consume per-stroke geometry on
    /// the next ink build (enabled path only; empty without allocation/clock when disabled).
    pub(crate) fn pending_commit_ids(&self) -> Vec<u64> {
        if !self.active.get() {
            return Vec::new();
        }
        let Some(monitor) = &self.monitor else {
            return Vec::new();
        };
        let monitor = monitor.borrow();
        if monitor.pending.is_empty() {
            return Vec::new();
        }
        monitor.pending.iter().map(|pending| pending.id).collect()
    }

    pub(crate) fn note_drag_input(&self) {
        self.update(|monitor| monitor.note_drag_input());
    }

    pub(crate) fn note_poll_drawing_revision(&self) {
        self.update(|monitor| monitor.note_poll_drawing_revision());
    }

    pub(crate) fn stroke_begin(&self, id: u64) {
        self.update(|monitor| monitor.stroke_begin(id));
    }

    pub(crate) fn stroke_finish(&self, id: u64, raw_points: u64) {
        self.update(|monitor| monitor.stroke_finish(id, raw_points));
    }

    pub(crate) fn stroke_cancel(&self, id: u64, raw_points: u64, geometry: StrokeGeometry) {
        self.update(|monitor| {
            monitor.stroke_cancel(id, raw_points, GeometryCounts::from(geometry))
        });
    }

    pub(crate) fn pointer_event(&self) {
        self.update(|monitor| monitor.note_pointer_event());
    }

    pub(crate) fn sample_accepted(&self) {
        self.update(|monitor| monitor.note_accepted());
    }

    pub(crate) fn sample_ignored(&self) {
        self.update(|monitor| monitor.note_ignored());
    }

    pub(crate) fn finish_view(&self, view_start_ns: u64, ink: Option<InkBuildSample>) {
        self.update(|monitor| monitor.finish_view(view_start_ns, ink));
    }
}

/// Create an enabled monitor writing to an in-memory sink with a manual test clock.
pub fn memory_monitor(clock: &ManualDrawClock) -> (DrawDiag, DrawMemorySink) {
    let sink = DrawMemorySink::new();
    let monitor = Monitor::new(
        Clock::Manual(Rc::clone(&clock.now_ns)),
        Sink::Memory(sink.clone()),
        WarnSink::Stderr,
    );
    (DrawDiag::enabled(monitor), sink)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(
        active: bool,
        completed: u64,
        raw: u64,
        filtered: u64,
        flat: u64,
        smoothing_ns: u64,
        flatten_ns: u64,
        ink_ns: u64,
        geometry: Vec<StrokeGeometry>,
    ) -> InkBuildSample {
        InkBuildSample {
            active,
            completed_hit: false,
            active_hit: false,
            completed_strokes: completed,
            raw_points: raw,
            filtered_points: filtered,
            flattened_points: flat,
            smoothing_ns,
            flatten_ns,
            ink_ns,
            geometry,
        }
    }

    fn geometry(id: u64, filtered: u64, segments: u64, flattened: u64) -> StrokeGeometry {
        StrokeGeometry {
            id,
            filtered,
            segments,
            flattened,
        }
    }

    fn field<'a>(line: &'a str, name: &str) -> &'a str {
        line.split_whitespace()
            .find_map(|part| part.strip_prefix(&format!("{name}=")))
            .unwrap_or_else(|| panic!("missing field {name} in {line}"))
    }

    #[test]
    fn parse_draw_log_cases() {
        assert_eq!(parse_draw_log(None), DrawLogSpec::Disabled);
        assert_eq!(parse_draw_log(Some("")), DrawLogSpec::Disabled);
        assert_eq!(parse_draw_log(Some("0")), DrawLogSpec::Disabled);
        assert_eq!(parse_draw_log(Some("1")), DrawLogSpec::Stderr);
        assert_eq!(parse_draw_log(Some("stderr")), DrawLogSpec::Stderr);
        assert_eq!(
            parse_draw_log(Some("/tmp/draw.log")),
            DrawLogSpec::File(PathBuf::from("/tmp/draw.log"))
        );
        assert_eq!(
            parse_draw_log(Some("draw-monitor.log")),
            DrawLogSpec::File(PathBuf::from("draw-monitor.log"))
        );
        assert_eq!(
            parse_draw_log(Some(" 0 ")),
            DrawLogSpec::File(PathBuf::from(" 0 "))
        );
    }

    #[test]
    fn disabled_spec_has_no_warning_or_enabled_state() {
        let (diag, warning) = DrawDiag::from_spec(DrawLogSpec::Disabled);
        assert!(warning.is_none());
        assert!(!diag.is_enabled());
        assert_eq!(diag.now_ns(), 0);
        diag.stroke_begin(1);
        diag.pointer_event();
        diag.sample_accepted();
        diag.sample_ignored();
        diag.note_drag_input();
        diag.note_poll_drawing_revision();
        diag.stroke_cancel(1, 1, StrokeGeometry::default());
        diag.stroke_finish(1, 1);
        diag.finish_view(0, None);
        assert!(!diag.is_enabled());
    }

    #[test]
    fn open_failure_returns_bounded_warning_and_disabled_without_creating_parents() {
        let base = std::env::temp_dir().join(format!(
            "hippocompass-draw-monitor-open-fail-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        let missing_parent = base.join("missing").join("draw.log");
        let (diag, warning) = DrawDiag::from_spec(DrawLogSpec::File(missing_parent.clone()));
        assert!(!diag.is_enabled());
        let warning = warning.expect("open failure warning");
        assert!(warning.starts_with(LOG_PREFIX));
        assert!(warning.len() <= MAX_WARNING_BYTES);
        assert!(!warning.contains('\n'));
        assert!(!missing_parent.parent().expect("parent").exists());

        // A directory cannot be opened as an append file either.
        let _ = std::fs::create_dir_all(&base);
        let (diag_dir, warning_dir) = DrawDiag::from_spec(DrawLogSpec::File(base.clone()));
        assert!(!diag_dir.is_enabled());
        assert!(warning_dir.is_some_and(|line| line.len() <= MAX_WARNING_BYTES));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn file_sink_appends_and_flushes_lines() {
        let dir = std::env::temp_dir().join(format!(
            "hippocompass-draw-monitor-file-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join("draw.log");
        let (diag, warning) = DrawDiag::from_spec(DrawLogSpec::File(path.clone()));
        assert!(warning.is_none());
        assert!(diag.is_enabled());
        diag.stroke_begin(1);
        diag.stroke_cancel(1, 1, StrokeGeometry::default());
        let first = std::fs::read_to_string(&path).expect("log exists and flushed");
        assert!(first.contains("stroke id=1 outcome=cancel"));

        let (diag_second, warning_second) = DrawDiag::from_spec(DrawLogSpec::File(path.clone()));
        assert!(warning_second.is_none());
        diag_second.stroke_begin(2);
        diag_second.stroke_cancel(2, 1, StrokeGeometry::default());
        let appended = std::fs::read_to_string(&path).expect("log appended");
        assert_eq!(appended.matches("outcome=cancel").count(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn write_failure_disables_after_one_bounded_warning() {
        let warnings = Rc::new(RefCell::new(Vec::new()));
        let clock = ManualDrawClock::new();
        let monitor = Monitor::new(
            Clock::Manual(Rc::clone(&clock.now_ns)),
            Sink::Failing { remaining: 0 },
            WarnSink::Memory(Rc::clone(&warnings)),
        );
        let diag = DrawDiag::enabled(monitor);
        diag.stroke_begin(1);
        diag.stroke_cancel(1, 1, StrokeGeometry::default());
        assert!(!diag.is_enabled(), "write failure disables monitoring");
        assert_eq!(warnings.borrow().len(), 1);
        assert!(warnings.borrow()[0].starts_with(LOG_PREFIX));
        assert!(warnings.borrow()[0].len() <= MAX_WARNING_BYTES);
        diag.stroke_begin(2);
        diag.stroke_cancel(2, 1, StrokeGeometry::default());
        assert_eq!(warnings.borrow().len(), 1);
    }

    #[test]
    fn default_disabled_path_has_no_sink_clock_or_lines() {
        let clock = ManualDrawClock::new();
        let (diag, sink) = memory_monitor(&clock);
        assert!(diag.is_enabled());
        // A disabled diag never touches an injected clock or sink.
        let disabled = DrawDiag::disabled();
        disabled.stroke_begin(1);
        disabled.finish_view(
            clock.now_ns_current(),
            Some(sample(true, 0, 1, 0, 0, 5, 5, 5, vec![])),
        );
        disabled.stroke_cancel(1, 1, StrokeGeometry::default());
        assert!(!disabled.is_enabled());
        assert!(sink.lines().is_empty());
        assert_eq!(clock.now_ms(), 0);

        // Restart cleanly and verify an enabled monitor with no calls writes nothing either.
        let clock2 = ManualDrawClock::new();
        let (diag2, sink2) = memory_monitor(&clock2);
        diag2.finish_view(0, None);
        assert!(sink2.lines().is_empty());
    }

    #[test]
    fn commit_and_cancel_summary_fields_and_no_sensitive_payload() {
        let clock = ManualDrawClock::new();
        let (diag, sink) = memory_monitor(&clock);
        diag.stroke_begin(7);
        diag.pointer_event();
        diag.sample_accepted();
        diag.pointer_event();
        diag.sample_ignored();
        clock.advance_ms(20);
        diag.stroke_finish(7, 2);
        assert!(sink.lines().is_empty(), "commit defers to ink build");
        clock.advance_us(100);
        let view_start = clock.now_ns_current();
        clock.advance_us(50);
        diag.finish_view(
            view_start,
            Some(sample(
                false,
                1,
                2,
                3,
                4,
                700,
                900,
                2_000,
                vec![geometry(7, 3, 2, 4)],
            )),
        );
        let lines = sink.lines();
        assert_eq!(lines.len(), 1);
        let line = &lines[0];
        assert!(line.starts_with(LOG_PREFIX));
        assert!(line.len() <= MAX_LINE_BYTES);
        assert!(!line.contains('\n'));
        assert_eq!(field(line, "id"), "7");
        assert_eq!(field(line, "outcome"), "commit");
        assert_eq!(field(line, "events"), "2");
        assert_eq!(field(line, "accepted"), "2");
        assert_eq!(field(line, "ignored"), "1");
        assert_eq!(field(line, "raw"), "2");
        assert_eq!(field(line, "filtered"), "3");
        assert_eq!(field(line, "segments"), "2");
        assert_eq!(field(line, "flat"), "4");
        assert_eq!(field(line, "builds"), "1");
        assert_eq!(field(line, "smooth_max_us"), "0");
        assert_eq!(field(line, "flatten_max_us"), "0");
        // Coordinates/colors/raw samples never appear.
        assert!(!line.contains('['));
        assert!(!line.contains('{'));
        assert!(!line.contains("color"));

        let cancel_id = 8;
        diag.stroke_begin(cancel_id);
        diag.pointer_event();
        diag.sample_accepted();
        clock.advance_ms(15);
        let view_start_cancel = clock.now_ns_current();
        clock.advance_us(25);
        diag.finish_view(
            view_start_cancel,
            Some(sample(
                true,
                1,
                2,
                2,
                3,
                1_200,
                2_300,
                4_000,
                vec![geometry(cancel_id, 99, 99, 99)],
            )),
        );
        diag.stroke_cancel(cancel_id, 2, geometry(cancel_id, 2, 1, 3));
        let lines = sink.lines();
        assert_eq!(lines.len(), 2);
        let cancel = &lines[1];
        assert!(cancel.starts_with(LOG_PREFIX));
        assert_eq!(field(cancel, "id"), "8");
        assert_eq!(field(cancel, "outcome"), "cancel");
        assert_eq!(field(cancel, "raw"), "2");
        assert_eq!(field(cancel, "filtered"), "2");
        assert_eq!(field(cancel, "segments"), "1");
        assert_eq!(field(cancel, "flat"), "3");
        assert_eq!(field(cancel, "builds"), "1");
        assert_eq!(field(cancel, "smooth_max_us"), "1");
        assert_eq!(field(cancel, "flatten_max_us"), "2");
        assert_eq!(field(cancel, "ink_max_us"), "4");
    }

    #[test]
    fn cancel_emits_immediately_even_without_a_following_build_and_commit_order_is_ids() {
        let clock = ManualDrawClock::new();
        let (diag, sink) = memory_monitor(&clock);
        diag.stroke_begin(1);
        diag.stroke_cancel(1, 1, StrokeGeometry::default());
        assert_eq!(sink.lines().len(), 1);
        assert!(sink.lines()[0].contains("outcome=cancel"));

        clock.advance_ms(1);
        diag.stroke_begin(2);
        diag.stroke_finish(2, 2);
        diag.stroke_begin(3);
        diag.stroke_finish(3, 2);
        assert_eq!(sink.lines().len(), 1);
        diag.finish_view(
            clock.now_ns_current(),
            Some(sample(
                false,
                2,
                4,
                4,
                6,
                100,
                100,
                300,
                vec![geometry(2, 2, 1, 3), geometry(3, 2, 1, 3)],
            )),
        );
        let lines = sink.lines();
        assert_eq!(lines.len(), 3);
        assert_eq!(field(&lines[1], "id"), "2");
        assert_eq!(field(&lines[1], "outcome"), "commit");
        assert_eq!(field(&lines[1], "flat"), "3");
        assert_eq!(field(&lines[2], "id"), "3");
        assert_eq!(field(&lines[2], "outcome"), "commit");
    }

    #[test]
    fn pending_commit_cap_emits_oldest_with_zero_geometry_and_bounds_queue() {
        let clock = ManualDrawClock::new();
        let (diag, sink) = memory_monitor(&clock);
        for id in 1..=MAX_PENDING_COMMITS as u64 {
            diag.stroke_begin(id);
            diag.stroke_finish(id, 2);
        }
        assert!(sink.lines().is_empty(), "queue not full yet");
        {
            let monitor = diag.monitor.as_ref().expect("monitor").borrow();
            assert_eq!(monitor.pending.len(), MAX_PENDING_COMMITS);
        }

        // 17th commit overflows the bounded queue: oldest (id=1) is emitted immediately with
        // zero geometry, and the queue still holds MAX_PENDING_COMMITS entries (ids 2..=17).
        diag.stroke_begin(17);
        diag.stroke_finish(17, 2);
        {
            let monitor = diag.monitor.as_ref().expect("monitor").borrow();
            assert_eq!(monitor.pending.len(), MAX_PENDING_COMMITS);
        }
        {
            let lines = sink.lines();
            assert_eq!(lines.len(), 1);
            assert_eq!(field(&lines[0], "id"), "1");
            assert_eq!(field(&lines[0], "outcome"), "commit");
            assert_eq!(field(&lines[0], "raw"), "2");
            assert_eq!(field(&lines[0], "filtered"), "0");
            assert_eq!(field(&lines[0], "segments"), "0");
            assert_eq!(field(&lines[0], "flat"), "0");
            assert_eq!(field(&lines[0], "builds"), "0");
        }

        // The next ink build drains the remaining 16 in deterministic id order with provided
        // geometry and one observed build each.
        let geometry: Vec<StrokeGeometry> = (2..=17)
            .map(|id| geometry(id, 10 + id, 1, 20 + id))
            .collect();
        diag.finish_view(
            clock.now_ns_current(),
            Some(sample(
                false,
                2,
                4,
                geometry.iter().map(|g| g.filtered).sum(),
                geometry.iter().map(|g| g.flattened).sum(),
                100,
                100,
                300,
                geometry,
            )),
        );
        let lines = sink.lines();
        assert_eq!(lines.len(), 17);
        for (index, line) in lines.iter().enumerate().skip(1) {
            let expected_id = index as u64 + 1;
            assert_eq!(field(line, "id"), expected_id.to_string());
            assert_eq!(field(line, "outcome"), "commit");
            assert_eq!(field(line, "filtered"), (10 + expected_id).to_string());
            assert_eq!(field(line, "flat"), (20 + expected_id).to_string());
            assert_eq!(field(line, "builds"), "1");
        }
        {
            let monitor = diag.monitor.as_ref().expect("monitor").borrow();
            assert!(monitor.pending.is_empty());
        }
        // No extra stroke lines on a later build with no pending commits.
        diag.finish_view(
            clock.now_ns_current(),
            Some(sample(false, 0, 0, 0, 0, 0, 0, 0, vec![])),
        );
        assert_eq!(
            sink.lines()
                .iter()
                .filter(|line| line.contains(" stroke "))
                .count(),
            17
        );
    }

    #[test]
    fn rolling_window_suppression_cadence_and_aggregation() {
        let clock = ManualDrawClock::new();
        let (diag, sink) = memory_monitor(&clock);
        // Build at t=0: opens window, no rolling summary.
        diag.finish_view(
            0,
            Some(sample(true, 0, 10, 8, 12, 1_000, 2_000, 4_000, vec![])),
        );
        assert!(sink.lines().is_empty());
        // Build at t=500ms: still below window.
        clock.advance_ms(500);
        diag.finish_view(
            clock.now_ns_current(),
            Some(sample(false, 3, 20, 18, 26, 3_000, 5_000, 10_000, vec![])),
        );
        assert!(sink.lines().is_empty());
        // Build at t=1000ms: window elapsed, emit once including this build.
        clock.advance_ms(500);
        diag.note_drag_input();
        diag.finish_view(
            clock.now_ns_current(),
            Some(sample(false, 5, 30, 28, 40, 5_000, 8_000, 16_000, vec![])),
        );
        let lines = sink.lines();
        assert_eq!(lines.len(), 1);
        let line = &lines[0];
        assert!(line.starts_with(&format!("{LOG_PREFIX} rolling ")));
        assert_eq!(field(line, "window_ms"), "1000.000");
        assert_eq!(field(line, "builds"), "3");
        assert_eq!(field(line, "active"), "1");
        assert_eq!(field(line, "idle"), "2");
        assert_eq!(field(line, "interval_avg_ms"), "500.000");
        assert_eq!(field(line, "interval_max_ms"), "500.000");
        assert_eq!(field(line, "rate_hz"), "3.00");
        // Stage averages: (1+3+5)/3 = 3us, (2+5+8)/3 = 5us, (4+10+16)/3 = 10us, max at 5/8/16us.
        assert_eq!(field(line, "smooth_avg_us"), "3");
        assert_eq!(field(line, "smooth_max_us"), "5");
        assert_eq!(field(line, "flatten_avg_us"), "5");
        assert_eq!(field(line, "flatten_max_us"), "8");
        assert_eq!(field(line, "ink_avg_us"), "10");
        assert_eq!(field(line, "ink_max_us"), "16");
        assert_eq!(field(line, "strokes_peak"), "5");
        assert_eq!(field(line, "strokes_total"), "9");
        assert_eq!(field(line, "raw_peak"), "30");
        assert_eq!(field(line, "raw_total"), "60");
        assert_eq!(field(line, "filtered_peak"), "28");
        assert_eq!(field(line, "filtered_total"), "54");
        assert_eq!(field(line, "flat_peak"), "40");
        assert_eq!(field(line, "flat_total"), "78");
        assert_eq!(field(line, "cause_drag"), "1");
        assert_eq!(field(line, "cause_poll"), "0");
        assert_eq!(field(line, "cause_both"), "0");
        assert_eq!(field(line, "cause_other"), "2");
        assert_eq!(field(line, "completed_hits"), "0");
        assert_eq!(field(line, "completed_misses"), "3");
        assert_eq!(field(line, "active_hits"), "0");
        assert_eq!(field(line, "active_misses"), "1");
        assert!(line.len() <= MAX_LINE_BYTES);

        // Same timestamp build after reset does not re-emit immediately.
        diag.finish_view(
            clock.now_ns_current(),
            Some(sample(false, 1, 1, 1, 1, 1, 1, 1, vec![])),
        );
        assert_eq!(sink.lines().len(), 1);
        // Only a later ink build after the next full second emits again.
        clock.advance_ms(1_000);
        diag.finish_view(
            clock.now_ns_current(),
            Some(sample(false, 1, 1, 1, 1, 1, 1, 1, vec![])),
        );
        assert_eq!(sink.lines().len(), 2);
        assert_eq!(field(&sink.lines()[1], "builds"), "2");
    }

    #[test]
    fn causes_combine_and_are_consumed_on_every_view_build() {
        let clock = ManualDrawClock::new();
        let (diag, sink) = memory_monitor(&clock);
        let build = |diag: &DrawDiag, active: bool, id: u64| {
            diag.finish_view(
                clock.now_ns_current(),
                Some(sample(
                    active,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    vec![geometry(id, 1, 1, 1)],
                )),
            );
        };
        // drag only
        diag.note_drag_input();
        build(&diag, false, 1);
        // poll only
        diag.note_poll_drawing_revision();
        build(&diag, false, 2);
        // both
        diag.note_drag_input();
        diag.note_poll_drawing_revision();
        build(&diag, false, 3);
        // other
        build(&diag, false, 4);
        // causes must be consumed by a view build without ink too.
        diag.note_drag_input();
        diag.finish_view(clock.now_ns_current(), None);
        build(&diag, false, 5); // other, stale drag must not leak
        clock.advance_ms(1_000);
        build(&diag, false, 6);
        let rolling: Vec<String> = sink
            .lines()
            .into_iter()
            .filter(|line| line.contains(" rolling "))
            .collect();
        assert_eq!(rolling.len(), 1);
        let line = &rolling[0];
        assert_eq!(field(line, "builds"), "6");
        assert_eq!(field(line, "cause_drag"), "1");
        assert_eq!(field(line, "cause_poll"), "1");
        assert_eq!(field(line, "cause_both"), "1");
        assert_eq!(field(line, "cause_other"), "3");
    }

    #[test]
    fn saturated_counters_format_finite_bounded_lines() {
        let clock = ManualDrawClock::new();
        let (diag, sink) = memory_monitor(&clock);
        let saturated = InkBuildSample {
            active: true,
            completed_hit: true,
            active_hit: true,
            completed_strokes: u64::MAX,
            raw_points: u64::MAX,
            filtered_points: u64::MAX,
            flattened_points: u64::MAX,
            smoothing_ns: u64::MAX,
            flatten_ns: u64::MAX,
            ink_ns: u64::MAX,
            geometry: vec![geometry(1, u64::MAX, u64::MAX, u64::MAX)],
        };
        diag.stroke_begin(1);
        diag.pointer_event();
        diag.stroke_finish(1, u64::MAX);
        diag.finish_view(0, Some(saturated.clone()));
        diag.finish_view(0, Some(saturated));
        clock.advance_ms(1_000);
        diag.finish_view(
            0,
            Some(InkBuildSample {
                active: true,
                completed_hit: false,
                active_hit: false,
                completed_strokes: u64::MAX,
                raw_points: u64::MAX,
                filtered_points: u64::MAX,
                flattened_points: u64::MAX,
                smoothing_ns: u64::MAX,
                flatten_ns: u64::MAX,
                ink_ns: u64::MAX,
                geometry: vec![geometry(1, u64::MAX, u64::MAX, u64::MAX)],
            }),
        );
        for line in sink.lines() {
            assert!(line.len() <= MAX_LINE_BYTES, "line too long: {line}");
            assert!(!line.contains("NaN"));
            assert!(!line.contains("inf"));
            assert!(!line.contains('\n'));
        }
        assert!(sink.lines().iter().any(|line| line.contains(" rolling ")));
    }

    #[test]
    fn rolling_summary_counts_completed_and_active_cache_hits_and_misses() {
        let clock = ManualDrawClock::new();
        let (diag, sink) = memory_monitor(&clock);
        let hit_sample = |active: bool, completed_hit: bool, active_hit: bool| {
            let mut value = sample(active, 1, 2, 2, 2, 10, 10, 20, vec![]);
            value.completed_hit = completed_hit;
            value.active_hit = active_hit;
            value
        };
        // completed miss + active miss, then completed hit + active hit, then completed hit
        // with no active stroke (does not count active hit/miss).
        diag.finish_view(0, Some(hit_sample(true, false, false)));
        diag.finish_view(0, Some(hit_sample(true, true, true)));
        diag.finish_view(0, Some(hit_sample(false, true, false)));
        clock.advance_ms(1_000);
        diag.finish_view(clock.now_ns_current(), Some(hit_sample(false, false, true)));
        let lines = sink.lines();
        assert_eq!(lines.len(), 1);
        let line = &lines[0];
        assert!(line.contains(" rolling "));
        assert_eq!(field(line, "completed_hits"), "2");
        assert_eq!(field(line, "completed_misses"), "2");
        assert_eq!(field(line, "active_hits"), "1");
        assert_eq!(field(line, "active_misses"), "1");
        assert!(line.len() <= MAX_LINE_BYTES);
    }
    #[test]
    fn window_without_ink_builds_emits_nothing() {
        let clock = ManualDrawClock::new();
        let (diag, sink) = memory_monitor(&clock);
        for _ in 0..5 {
            clock.advance_ms(1_000);
            diag.finish_view(clock.now_ns_current(), None);
        }
        assert!(sink.lines().is_empty());
    }
}
