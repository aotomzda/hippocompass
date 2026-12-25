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
//! A drag begins one in-progress stroke (`begin`), moves append raw samples (`extend`, ignoring
//! an identical last sample and non-finite points), `finish` commits the stroke atomically, and
//! `cancel` discards the in-progress stroke without adding it.

use serde_json::{Value, json};

/// Default stroke width in world units.
pub const DEFAULT_STROKE_WIDTH: f32 = 2.0;
/// Default stroke opacity.
pub const DEFAULT_STROKE_OPACITY: f32 = 1.0;
/// Default streamline value retained on stroke records for later smoothing/variable-width
/// rendering.
pub const DEFAULT_STREAMLINE: f32 = 0.5;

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

/// Session-only world-space drawing document held in host `State`.
#[derive(Clone, Debug, PartialEq)]
pub struct DrawingDocument {
    next_id: u64,
    revision: u64,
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
