//! Host-owned session-only freehand drawing document.
//!
//! The document holds world-space freehand strokes in memory, independent of the mounted
//! `Content` node and its reload generations: it works in the empty workspace, survives content
//! reload/unmount in-process, and clears only on process/session exit. No drawing file is
//! written and there is no clear/undo/eraser/selection API.
//!
//! Each completed stroke is one plain, serializable record: a stable monotonic never-reused
//! stroke id, raw world-coordinate samples in draw order, optional aligned pressure samples
//! with a pressure-simulated flag, and the concrete style captured at stroke start (RGBA color,
//! width in world units, opacity, variability, streamline). No derived smoothed points or
//! outline geometry are stored; renderers derive geometry from the raw samples. Mouse input has
//! no hardware pressure, so strokes begin with an empty pressures vector and
//! `simulate_pressure = true`.
//!
//! Constant-width rendering derives smoothed world-space centerline geometry from the raw
//! samples at render time in two stages (Hex/tldraw style): a fixed-alpha exponential streamline
//! low-pass filter with exact endpoint anchors and width-relative micro-move dropping, followed
//! by midpoint quadratic Bézier segments. The stored `style.streamline` field is untouched for
//! future variable-width rendering; constant-width smoothing uses the fixed Hex-equivalent alpha.
//!
//! A drag begins one in-progress stroke (`begin`), moves append raw samples (`extend`, ignoring
//! an identical last sample and non-finite points), `finish` commits the stroke atomically, and
//! `cancel` discards the in-progress stroke without adding it. `revision` tracks every mutation
//! (`begin`/`extend`/`finish`/`cancel`); `completed_revision` bumps only when `finish` commits a
//! stroke, so completed strokes are append-only and immutable after commit for render caches.

use serde_json::{Value, json};

/// Default stroke width in world units.
pub const DEFAULT_STROKE_WIDTH: f32 = 2.0;
/// Default stroke opacity.
pub const DEFAULT_STROKE_OPACITY: f32 = 1.0;
/// Default streamline value retained on stroke records for later smoothing/variable-width
/// rendering.
pub const DEFAULT_STREAMLINE: f32 = 0.5;
/// Fixed streamline exponential low-pass alpha for constant-width ink rendering (Hex/tldraw
/// equivalent; the stored `style.streamline` is retained for future variable-width rendering).
pub const STREAMLINE_ALPHA: f32 = 0.45;
/// Hex's micro-move drop distance (0.5 px) at its base stroke width (4.5 px); the render-time
/// threshold scales proportionally with the stored world-unit stroke width.
const MICRO_MOVE_MIN_PX: f32 = 0.5;
/// Reference stroke width for [`MICRO_MOVE_MIN_PX`].
const MICRO_MOVE_BASE_WIDTH_PX: f32 = 4.5;

/// Concrete RGBA stroke color in linear sRGB (matching Rune's opaque color values).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StrokeColor {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl StrokeColor {
    /// Convert a Rune color into a concrete plain-data stroke color.
    pub fn from_rune(color: rune::Color) -> Self {
        Self {
            r: color.r,
            g: color.g,
            b: color.b,
            a: color.a,
        }
    }

    /// Plain JSON representation of the color.
    pub fn to_json(self) -> Value {
        json!({"r": self.r, "g": self.g, "b": self.b, "a": self.a})
    }
}

/// Stored stroke width variability. First-increment rendering is constant width; the field is
/// retained so later variable-width rendering needs no record rewrite.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StrokeVariability {
    #[default]
    Constant,
    Variable,
}

impl StrokeVariability {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Constant => "constant",
            Self::Variable => "variable",
        }
    }
}

/// Concrete style captured on a stroke record at stroke start.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StrokeStyle {
    /// Concrete theme-derived color captured when the stroke began (never recomputed at render).
    pub color: StrokeColor,
    /// Constant stroke width in world units.
    pub width: f32,
    /// Stroke opacity in `0..=1`.
    pub opacity: f32,
    /// Width variability stored for later rendering upgrades.
    pub variability: StrokeVariability,
    /// Streamline stored for later smoothing upgrades.
    pub streamline: f32,
}

impl Default for StrokeStyle {
    fn default() -> Self {
        Self::theme_default(false)
    }
}

impl StrokeStyle {
    /// First-increment default style for the given system-dark state: the current theme's text
    /// color captured concretely, width `2.0` world units, full opacity, constant variability,
    /// streamline `0.5`.
    pub fn theme_default(system_dark: bool) -> Self {
        let color = rune::tok::theme(system_dark).text;
        Self {
            color: StrokeColor::from_rune(color),
            width: DEFAULT_STROKE_WIDTH,
            opacity: DEFAULT_STROKE_OPACITY,
            variability: StrokeVariability::Constant,
            streamline: DEFAULT_STREAMLINE,
        }
    }

    /// Plain JSON representation of the style.
    pub fn to_json(self) -> Value {
        json!({
            "color": self.color.to_json(),
            "width": self.width,
            "opacity": self.opacity,
            "variability": self.variability.as_str(),
            "streamline": self.streamline,
        })
    }
}

/// One plain serializable freehand stroke record (completed or in progress).
#[derive(Clone, Debug, PartialEq)]
pub struct Stroke {
    /// Stable monotonic never-reused stroke id.
    pub id: u64,
    /// Raw world-coordinate samples in draw order.
    pub points: Vec<[f32; 2]>,
    /// Optional aligned pressure samples (empty for mouse input, which has no hardware pressure).
    pub pressures: Vec<f32>,
    /// Whether pressure is simulated/unavailable (`true` for mouse input with no hardware
    /// pressure).
    pub simulate_pressure: bool,
    /// Concrete style captured at stroke start.
    pub style: StrokeStyle,
}

impl Stroke {
    /// Plain JSON record for later persistence/transfer (no derived geometry is stored).
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "points": self.points.iter().map(|p| json!([p[0], p[1]])).collect::<Vec<_>>(),
            "pressures": self.pressures,
            "simulatePressure": self.simulate_pressure,
            "style": self.style.to_json(),
        })
    }
}

fn finite_point(point: [f32; 2]) -> bool {
    point[0].is_finite() && point[1].is_finite()
}

fn distance(a: [f32; 2], b: [f32; 2]) -> f64 {
    (f64::from(a[0]) - f64::from(b[0])).hypot(f64::from(a[1]) - f64::from(b[1]))
}

fn lerp(a: [f32; 2], b: [f32; 2], t: f32) -> [f32; 2] {
    let t = f64::from(t);
    [
        (f64::from(a[0]) + (f64::from(b[0]) - f64::from(a[0])) * t) as f32,
        (f64::from(a[1]) + (f64::from(b[1]) - f64::from(a[1])) * t) as f32,
    ]
}

fn midpoint(a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    [
        ((f64::from(a[0]) + f64::from(b[0])) * 0.5) as f32,
        ((f64::from(a[1]) + f64::from(b[1])) * 0.5) as f32,
    ]
}

fn micro_move_threshold(width: f32) -> f64 {
    if width.is_finite() && width > 0.0 {
        f64::from(width) * (f64::from(MICRO_MOVE_MIN_PX) / f64::from(MICRO_MOVE_BASE_WIDTH_PX))
    } else {
        0.0
    }
}

/// Stage 1 of constant-width ink smoothing: an exponential streamline low-pass filter in world
/// coordinates using the fixed [`STREAMLINE_ALPHA`]. Non-finite samples are ignored, the exact
/// first and last finite raw samples are anchored as endpoints, and intermediate steps shorter
/// than the width-relative micro-move threshold (`width * 0.5 / 4.5`, Hex's 0.5 px at a 4.5 px
/// base width) are skipped without advancing the filter point. A stroke with fewer than two
/// distinct resulting points returns its single anchored point; a two-sample or very short stroke
/// returns its two endpoints for a straight segment.
pub fn filter_centerline(points: &[[f32; 2]], width: f32) -> Vec<[f32; 2]> {
    let finite = points
        .iter()
        .copied()
        .filter(|point| finite_point(*point))
        .collect::<Vec<_>>();
    let Some(&first) = finite.first() else {
        return Vec::new();
    };
    if finite.len() == 1 {
        return vec![first];
    }
    let last = *finite.last().expect("at least two finite points");
    let threshold = micro_move_threshold(width);
    let mut filtered = Vec::with_capacity(finite.len());
    filtered.push(first);
    for &point in &finite[1..finite.len() - 1] {
        let prev = *filtered.last().expect("first point is always present");
        let next = lerp(prev, point, STREAMLINE_ALPHA);
        if next == prev || !finite_point(next) {
            continue;
        }
        if distance(prev, next) >= threshold {
            filtered.push(next);
        }
    }
    let prev = *filtered.last().expect("first point is always present");
    if filtered.len() == 1 {
        if last != prev {
            filtered.push(last);
        }
    } else if last == prev {
        // The exact last raw sample already coincides with the last filtered point.
    } else if distance(prev, last) >= threshold {
        filtered.push(last);
    } else {
        // The last raw sample is a micro-move from the previous filtered point: replace that
        // interior point so the exact last raw sample stays anchored without a near-duplicate.
        *filtered.last_mut().expect("at least two filtered points") = last;
        if filtered.len() >= 2 && filtered[filtered.len() - 2] == last {
            filtered.pop();
        }
    }
    filtered
}

/// One segment of a smoothed world-space centerline after [`smoothed_centerline`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CenterlineSegment {
    /// Straight line from the current point to `to`.
    Line { to: [f32; 2] },
    /// Quadratic Bézier from the current point with `control` to `to`.
    Quad { control: [f32; 2], to: [f32; 2] },
}

/// Two-stage smoothed world-space centerline derived at render time from raw stroke samples.
#[derive(Clone, Debug, PartialEq)]
pub struct SmoothedCenterline {
    /// Exact anchored start point (the first finite raw sample).
    pub start: [f32; 2],
    /// Ordered line/quadratic segments ending at the exact last raw sample.
    pub segments: Vec<CenterlineSegment>,
}

/// Stages 1 and 2 of constant-width ink smoothing in world coordinates: [`filter_centerline`]
/// followed by midpoint quadratic Bézier smoothing through the filtered points. For three or
/// more filtered points, the path starts at the first point, lines to the midpoint of the first
/// two, uses each interior filtered point as the quadratic control from the current midpoint to
/// the next midpoint, then lines to the exact last endpoint; the result is C1 and never
/// overshoots. Two filtered points produce one straight line segment. Returns `None` when fewer
/// than two distinct points remain (single-point strokes render nothing).
pub fn smoothed_centerline(points: &[[f32; 2]], width: f32) -> Option<SmoothedCenterline> {
    let filtered = filter_centerline(points, width);
    let last = filtered.len().checked_sub(1)?;
    if last == 0 {
        return None;
    }
    let start = filtered[0];
    if last == 1 {
        return Some(SmoothedCenterline {
            start,
            segments: vec![CenterlineSegment::Line { to: filtered[1] }],
        });
    }
    let mut segments = Vec::with_capacity((last - 1) * 2 + 2);
    let first_mid = midpoint(filtered[0], filtered[1]);
    segments.push(CenterlineSegment::Line { to: first_mid });
    for i in 1..last {
        let control = filtered[i];
        let next_mid = midpoint(filtered[i], filtered[i + 1]);
        segments.push(CenterlineSegment::Quad {
            control,
            to: next_mid,
        });
    }
    segments.push(CenterlineSegment::Line { to: filtered[last] });
    Some(SmoothedCenterline { start, segments })
}

/// Session-only world-space drawing document held in host `State`.
#[derive(Clone, Debug, PartialEq)]
pub struct DrawingDocument {
    next_id: u64,
    revision: u64,
    completed_revision: u64,
    strokes: Vec<Stroke>,
    active: Option<Stroke>,
}

impl Default for DrawingDocument {
    fn default() -> Self {
        Self::new()
    }
}

impl DrawingDocument {
    /// An empty document whose first stroke id is `1`.
    pub fn new() -> Self {
        Self {
            next_id: 1,
            revision: 0,
            completed_revision: 0,
            strokes: Vec::new(),
            active: None,
        }
    }

    /// Completed strokes in commit order (the in-progress stroke is not included until finish).
    pub fn strokes(&self) -> &[Stroke] {
        &self.strokes
    }

    /// The in-progress stroke, if a drag is currently drawing one.
    pub fn active_stroke(&self) -> Option<&Stroke> {
        self.active.as_ref()
    }

    /// Whether any completed stroke or in-progress stroke with points exists (i.e. the ink
    /// overlay should be rendered).
    pub fn has_ink(&self) -> bool {
        !self.strokes.is_empty()
            || self
                .active
                .as_ref()
                .is_some_and(|stroke| !stroke.points.is_empty())
    }

    /// Whether the document has neither completed nor in-progress strokes.
    pub fn is_empty(&self) -> bool {
        self.strokes.is_empty() && self.active.is_none()
    }

    /// Monotonic mutation revision (bumped on begin/extend/finish/cancel that mutate).
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Monotonic completed-stroke revision bumped only when `finish` commits a stroke (never
    /// on begin/extend/cancel). Existing completed strokes are append-only and immutable after
    /// commit, so render caches keyed by this revision can retain completed-stroke geometry.
    pub fn completed_revision(&self) -> u64 {
        self.completed_revision
    }

    /// Start an in-progress stroke at a finite world point with a concrete style. Returns false
    /// without mutation when the point is non-finite or another stroke is already in progress.
    /// The stroke id is allocated now so ids stay monotonic and are never reused even when the
    /// stroke is canceled.
    pub fn begin(&mut self, world_point: [f32; 2], style: StrokeStyle) -> bool {
        if self.active.is_some() || !finite_point(world_point) {
            return false;
        }
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        self.active = Some(Stroke {
            id,
            points: vec![world_point],
            pressures: Vec::new(),
            simulate_pressure: true,
            style,
        });
        self.revision = self.revision.saturating_add(1);
        true
    }

    /// Append a finite raw world sample to the in-progress stroke. Non-finite points, points
    /// identical to the current last sample, and calls with no active stroke are ignored.
    pub fn extend(&mut self, world_point: [f32; 2]) -> bool {
        if !finite_point(world_point) {
            return false;
        }
        let Some(active) = self.active.as_mut() else {
            return false;
        };
        if active.points.last() == Some(&world_point) {
            return false;
        }
        active.points.push(world_point);
        self.revision = self.revision.saturating_add(1);
        true
    }

    /// Atomically commit the in-progress stroke as one completed record and return its id.
    /// Returns `None` without mutation when no stroke is in progress.
    pub fn finish(&mut self) -> Option<u64> {
        let stroke = self.active.take()?;
        let id = stroke.id;
        self.strokes.push(stroke);
        self.revision = self.revision.saturating_add(1);
        self.completed_revision = self.completed_revision.saturating_add(1);
        Some(id)
    }

    /// Discard the in-progress stroke without adding it. Returns whether a stroke was canceled.
    pub fn cancel(&mut self) -> bool {
        if self.active.take().is_some() {
            self.revision = self.revision.saturating_add(1);
            true
        } else {
            false
        }
    }

    /// Plain JSON representation of the completed strokes (the in-progress gesture is
    /// transient and not serialized).
    pub fn to_json(&self) -> Value {
        json!({
            "strokes": self.strokes.iter().map(Stroke::to_json).collect::<Vec<_>>(),
        })
    }
}
