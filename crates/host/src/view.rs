//! Native Rune view for the Hippocompass workspace.
//!
//! Viewport children are built by traversing the always-present `RootScene` node tree in tree
//! order (pre-order flatten: parents before children, siblings in order). There is no fixed
//! background/grid/content layer order in view code:
//!
//! - `editor.viewport`: clipped full-window viewport and native input target (tool-layer input
//!   handlers plus the host menu when open)
//! - `RootScene`, `Camera`, and `Controller` nodes produce no rendered element
//! - `Background` renders a screen-space, camera-independent full-viewport fill using the
//!   node's optional color override (theme background otherwise)
//! - `Grid` renders the host-native adaptive world-space grid in screen-space primitives using
//!   the node's optional color overrides (theme separator/control_off otherwise); a hidden grid
//!   node (`visible == false`) is omitted from the view while remaining in the tree
//! - `Content` renders the mounted script surface under a host-owned wrapper carrying the
//!   canonical layer transform from `ViewTransform::layer_transform()`: origin `(0, 0)`,
//!   scale `zoom`, offset from the view transform (never recomputed here). Camera-only changes
//!   update this wrapper immediately; the script surface memo hits so no script VM is entered.
//!   Framework error surfaces (the built-in error card after a compile/start failure or a
//!   render-time throw) stay in screen space instead of receiving the world camera transform,
//!   so they remain fully visible at any camera center/zoom.
//! - `Element` renders a host-owned world-space wrapper keyed by the node's stable key (carrying
//!   the same canonical layer transform as healthy content) containing the owning content's
//!   memoized export surface or an empty element when the export is unavailable/failing.
//!
//! Above all scene-node children, the host-drawn ink overlay container `editor.ink` (role
//! `none`, non-interactive, non-focusable, no handlers) renders up to two non-interactive
//! canvas layer children in visual order — `editor.ink.completed` then `editor.ink.active` —
//! as constant-width smoothed curves derived from the stored raw world samples via the
//! canonical `ViewTransform`: a world-space Hex-style exponential streamline filter anchors
//! the exact endpoints, drops width-relative micro-moves, and midpoint quadratic Bézier
//! smoothing removes polygonal facets, then viewport-space adaptive quadratic flattening
//! produces the stroked viewport polyline (width scales with zoom; stored color/opacity applied;
//! round caps/joins). The host `InkRenderCache` keeps per-completed-stroke world centerlines
//! and rendered completed/active `El` layers keyed by `completed_revision`/drawing revision and
//! a bit-exact transform key so active moves reuse the completed layer and unchanged builds
//! clone shared `Rc<Shape>` canvases; completed-layer rebuilds cull strokes whose padded world
//! bounds do not intersect the visible world rect and only flatten visible strokes. The
//! container is omitted when there are no completed or active strokes; children are emitted
//! only when their shape has geometry.
//! Above the ink overlay, the host-drawn selection outline `editor.selection` (role `none`,
//! non-interactive, non-focusable, no handlers) surrounds the selected Element's current world
//! `bounds` transformed through the canonical `ViewTransform` when the selected target is a
//! currently selectable Element (exists, Element, visible, non-render-culled, positive-area
//! finite bounds with width and height > 0). It is omitted when nothing qualifies, so the
//! untouched empty workspace stays exactly viewport/background/grid. Above it, the host editor
//! menu is rendered topmost when open (UI/menus first precedence): `editor.menu` (role `menu`)
//! with `editor.menu.item1`/`editor.menu.item2` (role `menuitem`), laid out in screen space
//! from the tool layer's world-space menu rect and the current camera so it stays world-anchored
//! across pan/zoom. The menu is host editor UI, not a scene node. With no strokes, no menu open,
//! and no content node mounted, the view emits only the viewport plus the default background and
//! grid elements (no content VM, placeholder, text, panels, toolbars, HUD, overlays, menus, or
//! controls).
//!
//! The viewport surface geometry (`Rc<Viewport>`) is set from the window size on every view
//! build; the camera service supplies a canonical `ViewTransform` over that viewport, which
//! grid generation, visible bounds, ink, input, menu placement, and content placement all share.
//! The view also caches `cx.env().system_dark` in host state so `State::draw_begin` can capture
//! the concrete theme-derived default stroke color at stroke start without recomputing it later.
//!
//! Input precedence: UI/menus first (Rune hit testing puts the host menu above the scene), then
//! the host tool layer, then content/local node handlers if the event passes through. The
//! viewport registers click handlers for currently bound mouse clicks (`on_background_press` for
//! primary/middle clicks and `on_secondary_press_local` for secondary clicks when
//! `input.bindings` binds them to `select`); Rune resolves clickable content controls first, so
//! only unclaimed viewport clicks reach `State::handle_click` and run click selection. The
//! secondary click handler requires a real pointer press (`press_clicks > 0`) so keyboard/a11y
//! context-menu activation never selects, and the host menu claims secondary presses so menu UI
//! blocks selection beneath it. The viewport always opts into middle drag and opts into
//! secondary drag when secondary drag is bound to `draw` or while an active secondary drawing
//! gesture is held (so a live binding change cannot cancel it); `on_drag` routes through
//! `State::handle_drag_event`, where an active drawing gesture owns Move/Up/cancel, otherwise
//! scripted tools and bound mouse drag drawing run before the native middle-pan fallback (so
//! `middle.drag = draw` preempts pan and default `none` keeps pan). The viewport also routes
//! wheel/magnify through the active navigation tool (optional direct input hook units first,
//! native default only when no hook consumes), long mouse hold through the hold-menu tool, and
//! a passive `on_any_press` observer closes the open menu on a primary mouse press outside it
//! without consuming the press. A bound middle click selects only when Rune resolves a click
//! without drag; native middle drag keeps panning unless bound to draw. A stationary primary
//! mouse hold (350 ms, 6 pt click slop) is captured by the viewport and drops the held press.
//! Handlers invalidate the render with `tx.instant()` when camera/menu/selection/drawing state
//! changes and flush coalesced view state on gesture end or drag Up.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use rune::tok;
use rune::{
    Anim, Color, Cx, Drag, El, LineCap, MagnifyEvent, Path, PointerButton, PointerEvent,
    PointerKind, Shape, Spring, TextStyle, Transition, Tx, WheelEvent, canvas, col, el, text,
};

use crate::State;
use crate::bindings::{BindingButton, ClickAction, DragAction};
use crate::content::bounded_element_diagnostic;
use crate::draw_diag::{DrawDiag, InkBuildSample, StrokeGeometry};
use crate::drawing::{
    CenterlineSegment, DrawingDocument, SmoothedCenterline, Stroke, smoothed_centerline,
};
use crate::scene::{GridState, NodeId, RenderNode, SceneHandle};
use crate::selection;
use crate::tools::{MENU_CONTAINER_LABEL, MENU_ITEM_LABELS, MenuScreenLayout, NativeTool};
pub use crate::tools::{MENU_ITEM1_KEY, MENU_ITEM2_KEY, MENU_KEY};
use crate::viewport::{Rect, ViewTransform};

/// Stable key of the clipped full-window viewport.
pub const VIEWPORT_KEY: &str = "editor.viewport";
/// Stable key of the default screen-space background fill element.
pub const BACKGROUND_KEY: &str = crate::scene::BACKGROUND_NODE_KEY;
/// Stable key of the default adaptive world-space grid element.
pub const GRID_KEY: &str = crate::scene::GRID_NODE_KEY;
/// Stable key of the mounted camera-transformed content wrapper.
pub const CONTENT_KEY: &str = crate::scene::CONTENT_NODE_KEY;
/// Stable key of the host-drawn ink overlay container (present only while completed or
/// in-progress strokes have points).
pub const INK_KEY: &str = "editor.ink";
/// Stable key of the cached completed-stroke ink layer canvas child of `editor.ink`.
pub const INK_COMPLETED_KEY: &str = "editor.ink.completed";
/// Stable key of the active-stroke ink layer canvas child of `editor.ink`.
pub const INK_ACTIVE_KEY: &str = "editor.ink.active";
/// Stable key of the host-drawn selection highlight outline (present only while the selected
/// target is a currently selectable Element).
pub const SELECTION_KEY: &str = "editor.selection";
/// Outline border width in screen points.
pub const SELECTION_OUTLINE_WIDTH: f32 = 2.0;

/// Long-press hold delay for the viewport's hold-menu trigger.
pub const LONG_PRESS_DELAY_MS: u64 = 350;
/// Movement slop (points) before a stationary hold cancels and becomes an ordinary drag.
pub const LONG_PRESS_CLICK_SLOP: f32 = 6.0;

/// Scene-revision-keyed cache of the render-node plan (tree order, keys, payloads, content
/// units). Repeated view builds for the same scene revision avoid re-traversing the tree and
/// re-cloning node payloads; any scene mutation bumps the revision and rebuilds the plan.
#[derive(Default)]
pub(crate) struct RenderPlanCache {
    revision: Option<u64>,
    nodes: Option<Rc<Vec<RenderNode>>>,
}

impl RenderPlanCache {
    pub(crate) fn nodes_for(&mut self, scene: &SceneHandle) -> Rc<Vec<RenderNode>> {
        let revision = scene.revision();
        if self.revision != Some(revision) || self.nodes.is_none() {
            self.nodes = Some(Rc::new(scene.render_nodes()));
            self.revision = Some(revision);
        }
        Rc::clone(self.nodes.as_ref().expect("render plan built above"))
    }
}

/// Conservative world-space padding added to a stroke's raw sample bounds for culling:
/// Rune flattens quadratic segments within 0.1 viewport point; at the minimum camera zoom
/// (0.1) that is 1.0 world unit, plus headroom for midpoint/lerp/f32 transform rounding.
const INK_CULL_WORLD_MARGIN: f32 = 1.25;

/// Bit-exact transform key for cached ink layers: camera center, zoom, and viewport size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct InkTransformKey {
    center_x: u32,
    center_y: u32,
    zoom: u32,
    viewport_width: u32,
    viewport_height: u32,
}

impl InkTransformKey {
    fn new(transform: &ViewTransform) -> Self {
        let center = transform.center();
        let viewport = transform.viewport_size();
        Self {
            center_x: center[0].to_bits(),
            center_y: center[1].to_bits(),
            zoom: transform.zoom().to_bits(),
            viewport_width: viewport[0].to_bits(),
            viewport_height: viewport[1].to_bits(),
        }
    }
}

/// Conservative world-space bounds (f64 to avoid f32 overflow for extreme finite inputs).
#[derive(Clone, Copy, Debug, PartialEq)]
struct InkBounds {
    min_x: f64,
    min_y: f64,
    max_x: f64,
    max_y: f64,
}

impl InkBounds {
    /// Inclusive rectangle intersection against the visible world rectangle.
    fn intersects(&self, rect: Rect) -> bool {
        let min_x = f64::from(rect.x);
        let min_y = f64::from(rect.y);
        let max_x = min_x + f64::from(rect.width);
        let max_y = min_y + f64::from(rect.height);
        self.min_x <= max_x && self.max_x >= min_x && self.min_y <= max_y && self.max_y >= min_y
    }
}

fn stroke_world_bounds(stroke: &Stroke) -> Option<InkBounds> {
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    let mut found = false;
    for point in &stroke.points {
        if point[0].is_finite() && point[1].is_finite() {
            found = true;
            let x = f64::from(point[0]);
            let y = f64::from(point[1]);
            min_x = min_x.min(x);
            min_y = min_y.min(y);
            max_x = max_x.max(x);
            max_y = max_y.max(y);
        }
    }
    if !found {
        return None;
    }
    let half_width = if stroke.style.width.is_finite() && stroke.style.width > 0.0 {
        f64::from(stroke.style.width) * 0.5
    } else {
        0.0
    };
    let pad = half_width + f64::from(INK_CULL_WORLD_MARGIN);
    Some(InkBounds {
        min_x: min_x - pad,
        min_y: min_y - pad,
        max_x: max_x + pad,
        max_y: max_y + pad,
    })
}

#[derive(Clone)]
struct CachedCenterline {
    curve: SmoothedCenterline,
}

enum CenterlineState {
    Pending,
    Computed(Option<CachedCenterline>),
}

/// Per-completed-stroke world cache: cheap raw counts/bounds at commit time; smoothed
/// world centerline computed lazily the first time the stroke is visible (or measured).
struct CachedStroke {
    id: u64,
    raw_points: u64,
    renderable: bool,
    bounds: Option<InkBounds>,
    centerline: CenterlineState,
}

impl CachedStroke {
    fn new(stroke: &Stroke) -> Self {
        let width_valid = stroke.style.width.is_finite() && stroke.style.width > 0.0;
        Self {
            id: stroke.id,
            raw_points: stroke.points.len() as u64,
            renderable: stroke.points.len() >= 2 && width_valid,
            bounds: stroke_world_bounds(stroke),
            centerline: CenterlineState::Pending,
        }
    }
}

/// Counts and pending commit geometry captured for one rendered ink layer.
#[derive(Clone, Default)]
struct LayerMeta {
    raw_points: u64,
    filtered_points: u64,
    flattened_points: u64,
    geometry: Vec<StrokeGeometry>,
}

#[derive(Default)]
struct LayerTiming {
    smoothing_ns: u64,
    flatten_ns: u64,
}

struct CompletedLayerCache {
    completed_revision: u64,
    transform_key: InkTransformKey,
    layer: Option<El>,
    meta: LayerMeta,
}

struct ActiveLayerCache {
    revision: u64,
    transform_key: InkTransformKey,
    layer: Option<El>,
    meta: LayerMeta,
}

#[derive(Default)]
struct InkCacheState {
    strokes: Vec<CachedStroke>,
    completed: Option<CompletedLayerCache>,
    active: Option<ActiveLayerCache>,
}

impl InkCacheState {
    fn clear(&mut self) {
        if self.strokes.is_empty() && self.completed.is_none() && self.active.is_none() {
            return;
        }
        self.strokes.clear();
        self.completed = None;
        self.active = None;
    }
}

/// Output of one cached ink-layer render (completed + active layers).
struct InkLayerResult {
    completed: Option<El>,
    active: Option<El>,
    completed_hit: bool,
    active_hit: bool,
    completed_meta: LayerMeta,
    active_meta: LayerMeta,
    smoothing_ns: u64,
    flatten_ns: u64,
}

/// Host-owned UI-thread ink render cache (in `State`; session memory only, never persisted).
///
/// Keeps per-completed-stroke world centerlines/bounds by stroke id/order plus one rendered
/// completed layer and one rendered active layer for the current transform key. Completed
/// strokes are append-only and immutable after commit, so existing centerlines are never
/// re-smoothed while the completed revision is unchanged; only new strokes are appended and
/// culled strokes keep pending centerlines until visible. Cache entries clear when the
/// drawing has no ink and cleanly rebuild on id/order or revision rollback mismatch.
#[derive(Default)]
pub struct InkRenderCache {
    inner: RefCell<InkCacheState>,
}

fn sync_stroke_cache(cache: &mut Vec<CachedStroke>, strokes: &[Stroke]) {
    let matches = cache.len() <= strokes.len()
        && cache
            .iter()
            .zip(strokes.iter())
            .all(|(cached, stroke)| cached.id == stroke.id);
    if !matches {
        cache.clear();
    }
    for stroke in &strokes[cache.len()..] {
        cache.push(CachedStroke::new(stroke));
    }
}

fn centerline_counts(segments: &[CenterlineSegment]) -> (u64, u64) {
    let quad_count = segments
        .iter()
        .filter(|segment| matches!(segment, CenterlineSegment::Quad { .. }))
        .count() as u64;
    (quad_count.saturating_add(2), segments.len() as u64)
}

fn cached_centerline_counts(segments: &[CenterlineSegment]) -> (u64, u64) {
    #[cfg(test)]
    tests::record_stats_pass();
    centerline_counts(segments)
}

fn cached_flattened_point_count(path: &Path) -> u64 {
    #[cfg(test)]
    tests::record_stats_pass();
    flattened_point_count(path)
}

fn centerline_path(curve: &SmoothedCenterline, transform: &ViewTransform) -> Path {
    let mut path = Path::new().move_to(transform.world_to_viewport(curve.start));
    for segment in &curve.segments {
        path = match *segment {
            CenterlineSegment::Line { to } => path.line_to(transform.world_to_viewport(to)),
            CenterlineSegment::Quad { control, to } => path.quad_to(
                transform.world_to_viewport(control),
                transform.world_to_viewport(to),
            ),
        };
    }
    path
}

fn flattened_point_count(path: &Path) -> u64 {
    path.subpaths.iter().fold(0u64, |acc, subpath| {
        acc.saturating_add(subpath.points.len() as u64)
    })
}

fn stroke_render_color(stroke: &Stroke) -> Color {
    Color {
        r: stroke.style.color.r,
        g: stroke.style.color.g,
        b: stroke.style.color.b,
        a: stroke.style.color.a * stroke.style.opacity,
    }
}

fn ink_layer_el(key: &'static str, shape: Shape, viewport_size: [f32; 2]) -> El {
    canvas(shape)
        .key(key)
        .role("none")
        .absolute(0.0, 0.0)
        .size(viewport_size[0], viewport_size[1])
        .transition(Transition::none())
        .motion(Spring::NONE)
        .focusable(false)
}

fn build_completed_layer(
    strokes: &[Stroke],
    cache: &mut [CachedStroke],
    transform: &ViewTransform,
    pending_ids: &[u64],
    diag: Option<&DrawDiag>,
    timing: &mut LayerTiming,
) -> (Option<El>, LayerMeta) {
    let visible = transform.visible_world_rect(0.0);
    let zoom = transform.zoom();
    let viewport = transform.viewport_size();
    let mut shape = Shape::new();
    let mut meta = LayerMeta::default();
    for (stroke, cached) in strokes.iter().zip(cache.iter_mut()) {
        debug_assert_eq!(stroke.id, cached.id);
        let Some(bounds) = cached.bounds else {
            continue;
        };
        if !bounds.intersects(visible) {
            continue;
        }
        if diag.is_some() {
            meta.raw_points = meta.raw_points.saturating_add(cached.raw_points);
        }
        if !cached.renderable {
            continue;
        }
        let width = stroke.style.width * zoom;
        if !(width.is_finite() && width > 0.0) {
            continue;
        }
        if matches!(cached.centerline, CenterlineState::Pending) {
            let curve = if let Some(diag) = diag {
                let start_ns = diag.now_ns();
                let curve = smoothed_centerline(&stroke.points, stroke.style.width);
                timing.smoothing_ns = timing
                    .smoothing_ns
                    .saturating_add(diag.now_ns().saturating_sub(start_ns));
                curve
            } else {
                smoothed_centerline(&stroke.points, stroke.style.width)
            };
            cached.centerline =
                CenterlineState::Computed(curve.map(|curve| CachedCenterline { curve }));
        }
        let CenterlineState::Computed(computed) = &cached.centerline else {
            unreachable!("centerline initialized above");
        };
        let Some(centerline) = computed else {
            continue;
        };
        let flatten_start_ns = diag.map(|diag| diag.now_ns());
        let path = centerline_path(&centerline.curve, transform);
        shape = shape.stroke_path(&path, width, LineCap::Round, stroke_render_color(stroke));
        if let Some(diag) = diag {
            if let Some(start_ns) = flatten_start_ns {
                timing.flatten_ns = timing
                    .flatten_ns
                    .saturating_add(diag.now_ns().saturating_sub(start_ns));
            }
            // Monitor counts/stats run only on the enabled path; disabled rendering performs
            // no count passes or geometry metadata collection.
            let flattened = cached_flattened_point_count(&path);
            meta.flattened_points = meta.flattened_points.saturating_add(flattened);
            let (filtered, segments) = cached_centerline_counts(&centerline.curve.segments);
            meta.filtered_points = meta.filtered_points.saturating_add(filtered);
            if pending_ids.contains(&stroke.id) {
                meta.geometry.push(StrokeGeometry {
                    id: stroke.id,
                    filtered,
                    segments,
                    flattened,
                });
            }
        }
    }
    let layer = if shape.ops.is_empty() {
        None
    } else {
        Some(ink_layer_el(INK_COMPLETED_KEY, shape, viewport))
    };
    (layer, meta)
}

fn build_active_layer(
    stroke: &Stroke,
    transform: &ViewTransform,
    diag: Option<&DrawDiag>,
    timing: &mut LayerTiming,
) -> (Option<El>, LayerMeta) {
    let mut meta = LayerMeta::default();
    if diag.is_some() {
        meta.raw_points = stroke.points.len() as u64;
    }
    if stroke.points.len() < 2 {
        return (None, meta);
    }
    let zoom = transform.zoom();
    let width = stroke.style.width * zoom;
    if !(width.is_finite() && width > 0.0) {
        return (None, meta);
    }
    let curve = if let Some(diag) = diag {
        let start_ns = diag.now_ns();
        let curve = smoothed_centerline(&stroke.points, stroke.style.width);
        timing.smoothing_ns = timing
            .smoothing_ns
            .saturating_add(diag.now_ns().saturating_sub(start_ns));
        curve
    } else {
        smoothed_centerline(&stroke.points, stroke.style.width)
    };
    let Some(curve) = curve else {
        return (None, meta);
    };
    let flatten_start_ns = diag.map(|diag| diag.now_ns());
    let path = centerline_path(&curve, transform);
    let mut shape = Shape::new();
    shape = shape.stroke_path(&path, width, LineCap::Round, stroke_render_color(stroke));
    if let Some(diag) = diag {
        if let Some(start_ns) = flatten_start_ns {
            timing.flatten_ns = timing
                .flatten_ns
                .saturating_add(diag.now_ns().saturating_sub(start_ns));
        }
        // Monitor count passes run only on the enabled path.
        meta.flattened_points = cached_flattened_point_count(&path);
        meta.filtered_points = cached_centerline_counts(&curve.segments).0;
    }
    let layer = if shape.ops.is_empty() {
        None
    } else {
        Some(ink_layer_el(
            INK_ACTIVE_KEY,
            shape,
            transform.viewport_size(),
        ))
    };
    (layer, meta)
}

impl InkRenderCache {
    /// Drop cached world geometry and rendered layers (empty drawing/rollback reset).
    pub(crate) fn clear(&self) {
        self.inner.borrow_mut().clear();
    }

    fn render_layers(
        &self,
        drawing: &DrawingDocument,
        transform: &ViewTransform,
        diag: Option<&DrawDiag>,
        pending_ids: &[u64],
    ) -> InkLayerResult {
        let transform_key = InkTransformKey::new(transform);
        let mut inner = self.inner.borrow_mut();
        let mut timing = LayerTiming::default();

        let completed_hit = inner.completed.as_ref().is_some_and(|cache| {
            cache.completed_revision == drawing.completed_revision()
                && cache.transform_key == transform_key
        });
        let (completed, completed_meta) = if completed_hit {
            let cache = inner.completed.as_ref().expect("completed cache hit");
            (cache.layer.clone(), cache.meta.clone())
        } else {
            if inner
                .completed
                .as_ref()
                .is_some_and(|cache| cache.completed_revision > drawing.completed_revision())
            {
                inner.completed = None;
                inner.strokes.clear();
            }
            sync_stroke_cache(&mut inner.strokes, drawing.strokes());
            let (layer, meta) = build_completed_layer(
                drawing.strokes(),
                &mut inner.strokes,
                transform,
                pending_ids,
                diag,
                &mut timing,
            );
            inner.completed = Some(CompletedLayerCache {
                completed_revision: drawing.completed_revision(),
                transform_key,
                layer: layer.clone(),
                meta: meta.clone(),
            });
            (layer, meta)
        };

        let (active, active_meta, active_hit) = match drawing.active_stroke() {
            None => {
                inner.active = None;
                (None, LayerMeta::default(), false)
            }
            Some(stroke) => {
                if inner
                    .active
                    .as_ref()
                    .is_some_and(|cache| cache.revision > drawing.revision())
                {
                    inner.active = None;
                }
                let hit = inner.active.as_ref().is_some_and(|cache| {
                    cache.revision == drawing.revision() && cache.transform_key == transform_key
                });
                if hit {
                    let cache = inner.active.as_ref().expect("active cache hit");
                    (cache.layer.clone(), cache.meta.clone(), true)
                } else {
                    let (layer, meta) = build_active_layer(stroke, transform, diag, &mut timing);
                    inner.active = Some(ActiveLayerCache {
                        revision: drawing.revision(),
                        transform_key,
                        layer: layer.clone(),
                        meta: meta.clone(),
                    });
                    (layer, meta, false)
                }
            }
        };

        InkLayerResult {
            completed,
            active,
            completed_hit,
            active_hit,
            completed_meta,
            active_meta,
            smoothing_ns: timing.smoothing_ns,
            flatten_ns: timing.flatten_ns,
        }
    }
}

/// Resolve grid line colors against the current theme (node overrides take precedence).
pub fn grid_colors(state: &GridState, theme: &tok::Theme) -> (Color, Color) {
    (
        state.minor_color.unwrap_or(theme.separator),
        state.major_color.unwrap_or(theme.control_off),
    )
}

/// Build the native view from host state and the current window size.
///
/// The drawing performance monitor is observational: when disabled this is exactly the
/// existing view build with only an inline bool check; when enabled it records total host
/// view-build time around the build and ink-build timings/counts without changing output order,
/// geometry, or behavior.
pub fn view(state: &State, cx: &mut Cx<State>) -> El {
    if !state.draw_diag.is_enabled() {
        return view_build(state, cx, None);
    }
    let view_start_ns = state.draw_diag.now_ns();
    view_build(state, cx, Some(view_start_ns))
}

fn view_build(state: &State, cx: &mut Cx<State>, draw_view_start_ns: Option<u64>) -> El {
    let (width, height) = cx.window_size();
    state.viewport.set_size(width, height);
    let transform = state.camera.view_transform();
    let viewport_size = transform.viewport_size();
    let layer_transform = transform.layer_transform();
    let render_nodes = { state.render_plan.borrow_mut().nodes_for(&state.root_scene) };
    // Cache the environment's dark-mode flag for theme-derived stroke colors captured at
    // stroke start; the view's own output still depends only on state and this env value.
    let system_dark = cx.env().system_dark;
    state.system_dark.set(system_dark);
    let theme = tok::theme(system_dark);
    let bindings = state.input_bindings();
    let click_bindings = bindings.click();
    let drag_bindings = bindings.drag();
    // The viewport opts into middle drag always (native pan/bound drawing) and secondary drag
    // only when secondary drag is bound to draw or an active secondary drawing gesture must keep
    // receiving Move/Up through release despite live binding changes; unbound secondary drags
    // otherwise keep existing behavior.
    let mut pointer_buttons = vec![PointerButton::Middle];
    if drag_bindings.action(BindingButton::Secondary) == DragAction::Draw
        || state.active_draw_gesture_button() == Some(PointerButton::Secondary)
    {
        pointer_buttons.push(PointerButton::Secondary);
    }
    let mut viewport = col()
        .key(VIEWPORT_KEY)
        .w_full()
        .h_full()
        .clip_rounded(0.0)
        .pointer_buttons(pointer_buttons)
        .on_any_press(on_any_press)
        .on_drag(on_drag)
        .on_wheel(on_wheel)
        .on_magnify(on_magnify);
    // Register click handlers only for the currently bound mouse buttons. Rune resolves
    // clickable content controls first; unclaimed viewport clicks reach the host selection path.
    let press_binds_select = click_bindings.action(BindingButton::Primary) == ClickAction::Select
        || click_bindings.action(BindingButton::Middle) == ClickAction::Select;
    if press_binds_select {
        // A pane-like background press keeps the viewport's non-button role and never takes
        // keyboard focus while still resolving clicks like a primary/middle press handler.
        viewport = viewport.on_background_press(on_click_press);
    }
    if click_bindings.action(BindingButton::Secondary) == ClickAction::Select {
        viewport = viewport.on_secondary_press_local(on_secondary_click);
    }
    // Only arm the viewport hold-menu gesture while the hold-menu tool is active; an inactive
    // tool must not swallow or cancel ordinary content presses/drags.
    if state.tools.native_active(NativeTool::HoldMenu) {
        viewport = viewport
            .on_long_press(on_long_press)
            .long_press_delay(Duration::from_millis(LONG_PRESS_DELAY_MS))
            .long_press_pointer_kinds([PointerKind::Mouse])
            .click_slop(LONG_PRESS_CLICK_SLOP);
    }

    // Tree-order rendering: flatten the scene in pre-order; each renderable node appends its
    // element to the viewport in tree order. No layer ordering is hardcoded here. Content
    // surfaces are evaluated before any Element that precedes them in tree order so the
    // owning content's current error-card/error status is applied to Elements on the same
    // frame; the computed surface is then emitted at the Content node's own tree position.
    let mut content_rendered: Option<NodeId> = None;
    let mut content_preview: Option<(NodeId, El)> = None;
    for node in render_nodes.iter() {
        match node {
            RenderNode::Background { key, color, .. } => {
                let background = el()
                    .key(key.as_str())
                    .role("none")
                    .absolute(0.0, 0.0)
                    .size(viewport_size[0], viewport_size[1])
                    .transition(Transition::none())
                    .motion(Spring::NONE)
                    .fill((*color).unwrap_or(theme.bg));
                viewport = viewport.child(background);
            }
            RenderNode::Grid {
                key,
                visible,
                minor_color,
                major_color,
                ..
            } => {
                if !visible {
                    continue;
                }
                let grid_state = GridState {
                    visible: *visible,
                    minor_color: *minor_color,
                    major_color: *major_color,
                };
                let (minor, major) = grid_colors(&grid_state, &theme);
                let shape = state.grid_cache.shape(&transform, minor, major);
                let grid = canvas(shape)
                    .key(key.as_str())
                    .role("none")
                    .absolute(0.0, 0.0)
                    .size(viewport_size[0], viewport_size[1])
                    .transition(Transition::none())
                    .motion(Spring::NONE);
                viewport = viewport.child(grid);
            }
            RenderNode::Content { id, key, unit } => {
                let surface = match content_preview.take() {
                    Some((owner, preview)) if owner == *id => preview,
                    _ => unit.view(&*cx),
                };
                content_rendered = Some(*id);
                let error_surface = unit.surface_is_error() || unit.error().is_some();
                let mut layer = el()
                    .key(key.as_str())
                    .role("none")
                    .absolute(0.0, 0.0)
                    .size(viewport_size[0], viewport_size[1])
                    .transition(Transition::none());
                if !error_surface {
                    layer = layer
                        .origin(0.0, 0.0)
                        .scale(layer_transform.scale)
                        .offset(layer_transform.offset[0], layer_transform.offset[1])
                        .motion(Spring::NONE)
                        .scale_motion(Anim::INSTANT)
                        .offset_motion(Anim::INSTANT);
                }
                viewport = viewport.child(layer.child(surface));
            }
            RenderNode::Element {
                id,
                key,
                unit,
                export,
                props,
                state_version,
                node_vm,
                own_script,
            } => {
                let surface = match unit {
                    Some(unit) => {
                        let owner = unit.owner_node_id();
                        if content_rendered != Some(owner)
                            && content_preview.as_ref().is_none_or(|(id, _)| *id != owner)
                        {
                            let preview = unit.view(&*cx);
                            content_preview = Some((owner, preview));
                        }
                        match node_vm {
                            Some(vm_node) => unit.node_runtime_ref().render_element(
                                &*cx,
                                *vm_node,
                                *id,
                                &export,
                                &props,
                                *state_version,
                                *own_script,
                            ),
                            None => unit.render_element(&*cx, *id, &export, &props, *state_version),
                        }
                    }
                    None => {
                        let message = bounded_element_diagnostic(&format!(
                            "element node#{} render unavailable: owning content is not mounted",
                            id.0
                        ));
                        if state
                            .root_scene
                            .note_element_diagnostic(*id, *state_version, &message)
                        {
                            state.log_buffer().borrow_mut().push(message);
                        }
                        None
                    }
                };
                let layer = el()
                    .key(key.as_str())
                    .role("none")
                    .absolute(0.0, 0.0)
                    .size(viewport_size[0], viewport_size[1])
                    .transition(Transition::none())
                    .origin(0.0, 0.0)
                    .scale(layer_transform.scale)
                    .offset(layer_transform.offset[0], layer_transform.offset[1])
                    .motion(Spring::NONE)
                    .scale_motion(Anim::INSTANT)
                    .offset_motion(Anim::INSTANT)
                    .child(surface.unwrap_or_else(|| el()));
                viewport = viewport.child(layer);
            }
        }
    }

    // Host-drawn ink overlay sits above every scene-node child and below the selection outline
    // and host menu UI. It has no handlers and is omitted when there are no strokes.
    let mut ink_sample: Option<InkBuildSample> = None;
    if let Some(ink) = ink_overlay(state, &transform, draw_view_start_ns, &mut ink_sample) {
        viewport = viewport.child(ink);
    }

    // Host-drawn selection outline sits above ink and scene-node children and below host menu UI.
    if let Some(outline) = selection_outline(state, &transform, &theme) {
        viewport = viewport.child(outline);
    }

    // Host editor UI is topmost, above every scene-node child (UI/menus first precedence).
    if let Some(menu) = menu_view(state, &transform, &theme) {
        viewport = viewport.child(menu);
    }

    // Continuous camera input marks view state dirty; flush coalesced changes at most once per
    // view build. Active middle-button pan drags are skipped here and flushed on drag Up in
    // the middle-pan tool / `CameraHandle`.
    state.camera.flush_frame();
    if let Some(view_start_ns) = draw_view_start_ns {
        state.draw_diag.finish_view(view_start_ns, ink_sample);
    }
    viewport
}

/// Build the constant-width world-space ink shape for all completed strokes plus the active
/// in-progress stroke. Returns `None` when there is no completed or active stroke; each stroke
/// is one open smoothed curve derived at render time from the raw world samples: the two-stage
/// Hex-style world-space centerline (streamline filter plus midpoint quadratic Béziers) is
/// mapped through the canonical `ViewTransform` and adaptively flattened in viewport space by
/// `rune::Path` (`quad_to` flattening within Rune's point tolerance), then stroked with round
/// caps/joins, stored color/opacity applied, and world-unit width scaled by the current zoom.
pub fn ink_shape(drawing: &DrawingDocument, transform: &ViewTransform) -> Option<Shape> {
    ink_shape_inner(drawing, transform, None)
}

fn measured_centerline_counts(segments: &[CenterlineSegment]) -> (u64, u64) {
    #[cfg(test)]
    tests::record_stats_pass();
    centerline_counts(segments)
}

/// Final geometry counts for one stroke at cancellation time (enabled monitor path only).
///
/// Counts only: uses the same smoothing and viewport-space `Path` flattening as the ink shape
/// without changing drawing/rendering behavior or doing any work when monitoring is disabled.
pub(crate) fn stroke_geometry_counts(stroke: &Stroke, transform: &ViewTransform) -> StrokeGeometry {
    let id = stroke.id;
    if stroke.points.len() < 2 {
        return StrokeGeometry {
            id,
            ..StrokeGeometry::default()
        };
    }
    let zoom = transform.zoom();
    let width = stroke.style.width * zoom;
    if !(width.is_finite() && width > 0.0) {
        return StrokeGeometry {
            id,
            ..StrokeGeometry::default()
        };
    }
    let Some(curve) = smoothed_centerline(&stroke.points, stroke.style.width) else {
        return StrokeGeometry {
            id,
            ..StrokeGeometry::default()
        };
    };
    let (filtered, segments) = measured_centerline_counts(&curve.segments);
    let path = centerline_path(&curve, transform);
    let flattened = flattened_point_count(&path);
    StrokeGeometry {
        id,
        filtered,
        segments,
        flattened,
    }
}

struct InkMeasure<'a> {
    diag: &'a DrawDiag,
    smoothing_ns: u64,
    flatten_ns: u64,
    raw_points: u64,
    filtered_points: u64,
    flattened_points: u64,
    geometry: Vec<StrokeGeometry>,
}

impl<'a> InkMeasure<'a> {
    #[cfg(test)]
    fn new(diag: &'a DrawDiag) -> Self {
        Self {
            diag,
            smoothing_ns: 0,
            flatten_ns: 0,
            raw_points: 0,
            filtered_points: 0,
            flattened_points: 0,
            geometry: Vec::new(),
        }
    }
}

fn ink_shape_inner(
    drawing: &DrawingDocument,
    transform: &ViewTransform,
    mut measure: Option<&mut InkMeasure<'_>>,
) -> Option<Shape> {
    if !drawing.has_ink() {
        return None;
    }
    let zoom = transform.zoom();
    let mut shape = Shape::new();
    for stroke in drawing
        .strokes()
        .iter()
        .chain(drawing.active_stroke().into_iter())
    {
        if let Some(measure) = measure.as_deref_mut() {
            measure.raw_points = measure
                .raw_points
                .saturating_add(stroke.points.len() as u64);
        }
        if stroke.points.len() < 2 {
            continue;
        }
        let width = stroke.style.width * zoom;
        if !(width.is_finite() && width > 0.0) {
            continue;
        }
        let curve = if let Some(measure) = measure.as_deref_mut() {
            let start_ns = measure.diag.now_ns();
            let curve = smoothed_centerline(&stroke.points, stroke.style.width);
            let end_ns = measure.diag.now_ns();
            measure.smoothing_ns = measure
                .smoothing_ns
                .saturating_add(end_ns.saturating_sub(start_ns));
            curve
        } else {
            smoothed_centerline(&stroke.points, stroke.style.width)
        };
        let Some(curve) = curve else {
            continue;
        };
        let build_start_ns = measure.as_deref_mut().map(|measure| measure.diag.now_ns());
        let path = centerline_path(&curve, transform);
        let color = stroke_render_color(stroke);
        shape = shape.stroke_path(&path, width, LineCap::Round, color);
        if let Some(measure) = measure.as_deref_mut() {
            let end_ns = measure.diag.now_ns();
            if let Some(start_ns) = build_start_ns {
                measure.flatten_ns = measure
                    .flatten_ns
                    .saturating_add(end_ns.saturating_sub(start_ns));
            }
            let flattened = flattened_point_count(&path);
            // Stats/count passes are computed only inside the enabled measurement branch so the
            // disabled `ink_shape`/view path adds no extra per-segment work.
            let (filtered_count, segment_count) = measured_centerline_counts(&curve.segments);
            measure.filtered_points = measure.filtered_points.saturating_add(filtered_count);
            measure.flattened_points = measure.flattened_points.saturating_add(flattened);
            if measure.diag.stroke_interesting(stroke.id) {
                measure.geometry.push(StrokeGeometry {
                    id: stroke.id,
                    filtered: filtered_count,
                    segments: segment_count,
                    flattened,
                });
            }
        }
    }
    Some(shape)
}

fn commit_geometry_for_pending(
    drawing: &DrawingDocument,
    transform: &ViewTransform,
    completed_geometry: &[StrokeGeometry],
    active_geometry: &[StrokeGeometry],
    pending_ids: &[u64],
) -> Vec<StrokeGeometry> {
    let mut geometry = Vec::new();
    for stroke in drawing
        .strokes()
        .iter()
        .chain(drawing.active_stroke().into_iter())
    {
        if !pending_ids.contains(&stroke.id) {
            continue;
        }
        let rendered = completed_geometry
            .iter()
            .chain(active_geometry.iter())
            .find(|geometry| geometry.id == stroke.id)
            .cloned();
        geometry.push(rendered.unwrap_or_else(|| stroke_geometry_counts(stroke, transform)));
    }
    geometry
}

fn ink_overlay(
    state: &State,
    transform: &ViewTransform,
    draw_view_start_ns: Option<u64>,
    ink_sample: &mut Option<InkBuildSample>,
) -> Option<El> {
    let enabled = draw_view_start_ns.is_some();
    if !state.drawing.has_ink() {
        state.ink_cache.clear();
        return None;
    }
    let ink_start_ns = enabled.then(|| state.draw_diag.now_ns());
    let pending_ids = if enabled {
        state.draw_diag.pending_commit_ids()
    } else {
        Vec::new()
    };
    let InkLayerResult {
        completed,
        active,
        completed_hit,
        active_hit,
        completed_meta,
        active_meta,
        smoothing_ns,
        flatten_ns,
    } = state.ink_cache.render_layers(
        &state.drawing,
        transform,
        enabled.then_some(&state.draw_diag),
        &pending_ids,
    );
    let viewport_size = transform.viewport_size();
    let mut ink = el()
        .key(INK_KEY)
        .role("none")
        .absolute(0.0, 0.0)
        .size(viewport_size[0], viewport_size[1])
        .transition(Transition::none())
        .motion(Spring::NONE)
        .focusable(false);
    if let Some(completed) = completed {
        ink = ink.child(completed);
    }
    if let Some(active) = active {
        ink = ink.child(active);
    }
    if let Some(start_ns) = ink_start_ns {
        let ink_ns = state.draw_diag.now_ns().saturating_sub(start_ns);
        let geometry = if pending_ids.is_empty() {
            Vec::new()
        } else {
            commit_geometry_for_pending(
                &state.drawing,
                transform,
                &completed_meta.geometry,
                &active_meta.geometry,
                &pending_ids,
            )
        };
        *ink_sample = Some(InkBuildSample {
            active: state.drawing.active_stroke().is_some(),
            completed_hit,
            active_hit,
            completed_strokes: state.drawing.strokes().len() as u64,
            raw_points: completed_meta
                .raw_points
                .saturating_add(active_meta.raw_points),
            filtered_points: completed_meta
                .filtered_points
                .saturating_add(active_meta.filtered_points),
            flattened_points: completed_meta
                .flattened_points
                .saturating_add(active_meta.flattened_points),
            smoothing_ns,
            flatten_ns,
            ink_ns,
            geometry,
        });
    }
    Some(ink)
}

fn selection_outline(state: &State, transform: &ViewTransform, theme: &tok::Theme) -> Option<El> {
    let bounds = selection::selection_outline_bounds(
        &state.root_scene,
        state.tools.session().selected_node,
    )?;
    let origin = transform.world_to_viewport([bounds.x, bounds.y]);
    let zoom = transform.zoom();
    Some(
        el().key(SELECTION_KEY)
            .role("none")
            .absolute(origin[0], origin[1])
            .size(bounds.width * zoom, bounds.height * zoom)
            .border(SELECTION_OUTLINE_WIDTH, theme.knob)
            .transition(Transition::none())
            .motion(Spring::NONE)
            .focusable(false),
    )
}

fn menu_view(state: &State, transform: &ViewTransform, theme: &tok::Theme) -> Option<El> {
    let menu = state.tools.menu()?;
    let layout = menu.screen_layout(transform);
    let rect = layout.rect;
    let item_rect = |index: usize| {
        let item = layout.items[index];
        (
            [item.x - rect.x, item.y - rect.y],
            [item.width, item.height],
        )
    };
    let (offset1, size1) = item_rect(0);
    let (offset2, size2) = item_rect(1);
    let item1 = menu_item(
        0,
        MENU_ITEM1_KEY,
        MENU_ITEM_LABELS[0],
        offset1,
        size1,
        &layout,
        theme,
    );
    let item2 = menu_item(
        1,
        MENU_ITEM2_KEY,
        MENU_ITEM_LABELS[1],
        offset2,
        size2,
        &layout,
        theme,
    );
    Some(
        el().key(MENU_KEY)
            .role("menu")
            .label(MENU_CONTAINER_LABEL)
            .absolute(rect.x, rect.y)
            .size(rect.width, rect.height)
            .fill(theme.card)
            .radius(layout.radius)
            .border(layout.border_width, theme.control_off)
            .transition(Transition::none())
            .motion(Spring::NONE)
            // Stop Rune long-press resolution at the menu: a slow click/hold on menu padding or an
            // item must stay an ordinary menu press (never climb to the viewport hold-menu
            // trigger, reposition the menu, or drop the item's on_press).
            .on_long_press(menu_long_press)
            .long_press_pointer_kinds(std::iter::empty::<PointerKind>())
            .on_press(menu_padding_press)
            // Host menu UI claims secondary presses so they never bubble to the viewport's
            // bound click selection (UI/menus-first precedence).
            .on_secondary_press_local(menu_secondary_press)
            .child(item1)
            .child(item2),
    )
}

#[allow(clippy::too_many_arguments)]
fn menu_item(
    index: usize,
    key: &'static str,
    label: &'static str,
    offset: [f32; 2],
    size: [f32; 2],
    layout: &MenuScreenLayout,
    theme: &tok::Theme,
) -> El {
    let font = TextStyle::new(layout.text_size, 600.0);
    el().key(key)
        .role("menuitem")
        .label(label)
        .absolute(offset[0], offset[1])
        .size(size[0], size[1])
        .fill(theme.control_track)
        .radius(layout.item_radius)
        .border(layout.border_width, theme.control_off)
        .items_center()
        .justify_center()
        .transition(Transition::none())
        .motion(Spring::NONE)
        .on_press(move |state: &mut State, tx: &mut Tx| {
            if state.handle_menu_item(index) {
                tx.instant();
            }
        })
        .child(
            text(label)
                .font(font)
                .color(theme.text)
                .transition(Transition::none()),
        )
}

fn menu_padding_press(_state: &mut State, _tx: &mut Tx) {}

fn menu_secondary_press(_state: &mut State, _event: PointerEvent, _tx: &mut Tx) {}

fn menu_long_press(_state: &mut State, _event: PointerEvent, _tx: &mut Tx) {}

fn on_drag(state: &mut State, drag: &mut Drag, tx: &mut Tx) {
    if state.handle_drag_event(
        tx.button(),
        drag.touch(),
        drag.pointer_kind(),
        drag.phase,
        drag.x,
        drag.y,
        drag.dx,
        drag.dy,
        drag.cancelled(),
    ) {
        tx.instant();
    }
}

fn on_wheel(state: &mut State, event: WheelEvent, tx: &mut Tx) -> bool {
    if state.handle_wheel(&event) {
        tx.instant();
    }
    true
}

fn on_magnify(state: &mut State, event: MagnifyEvent, tx: &mut Tx) -> bool {
    if state.handle_magnify(&event) {
        tx.instant();
    }
    true
}

fn on_long_press(state: &mut State, event: PointerEvent, tx: &mut Tx) {
    if state.handle_long_press([event.x, event.y], event.pointer_kind()) {
        tx.instant();
    }
}

fn on_click_press(state: &mut State, tx: &mut Tx) {
    let Some(point) = tx.press_point() else {
        return;
    };
    if state.handle_click(
        tx.button(),
        point.pointer_kind(),
        [point.window_x, point.window_y],
    ) {
        tx.instant();
    }
}

fn on_secondary_click(state: &mut State, event: PointerEvent, tx: &mut Tx) {
    // Rune resolves keyboard Menu/Shift+F10 context-menu activation and accessibility secondary
    // actions to `on_secondary_press` with a synthetic mouse PointerEvent; `press_clicks` is 0
    // outside real pointer presses, so only an actual mouse click reaches selection.
    if tx.press_clicks() == 0 || event.pointer_kind() != PointerKind::Mouse {
        return;
    }
    if state.handle_click(
        PointerButton::Secondary,
        event.pointer_kind(),
        [event.window_x, event.window_y],
    ) {
        tx.instant();
    }
}

fn on_any_press(state: &mut State, button: PointerButton, event: PointerEvent, tx: &mut Tx) {
    if state.handle_any_press(button, event.pointer_kind(), [event.x, event.y]) {
        tx.instant();
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;
    use crate::draw_diag::{ManualDrawClock, memory_monitor};
    use crate::drawing::{DrawingDocument, StrokeStyle};

    thread_local! {
        static STATS_PASSES: Cell<u64> = const { Cell::new(0) };
    }

    pub(super) fn record_stats_pass() {
        STATS_PASSES.with(|passes| passes.set(passes.get().saturating_add(1)));
    }

    fn stats_passes() -> u64 {
        STATS_PASSES.with(Cell::get)
    }

    #[test]
    fn unmeasured_ink_shape_skips_monitor_statistics_and_matches_measured_output() {
        let mut doc = DrawingDocument::new();
        let style = StrokeStyle::default();
        assert!(doc.begin([0.0, 0.0], style));
        assert!(doc.extend([30.0, 10.0]));
        assert!(doc.extend([70.0, 50.0]));
        assert_eq!(doc.finish(), Some(1));
        let transform = ViewTransform::new([960.0, 640.0], [0.0, 0.0], 1.0);

        let before = stats_passes();
        let unmeasured = ink_shape(&doc, &transform).expect("ink shape");
        assert_eq!(
            stats_passes(),
            before,
            "disabled/unmeasured ink_shape computes no monitor statistics"
        );

        let clock = ManualDrawClock::new();
        let (diag, _sink) = memory_monitor(&clock);
        let mut measure = InkMeasure::new(&diag);
        let measured = ink_shape_inner(&doc, &transform, Some(&mut measure));
        assert_eq!(Some(unmeasured), measured);
        assert_eq!(stats_passes(), before + 1);
        assert!(measure.filtered_points > 0);
        assert!(measure.flattened_points > 0);

        // Cancel-time geometry counts match the measured ink geometry.
        let geometry = stroke_geometry_counts(&doc.strokes()[0], &transform);
        assert_eq!(geometry.id, 1);
        assert_eq!(geometry.filtered, measure.filtered_points);
        assert_eq!(geometry.segments, 3);
        assert_eq!(geometry.flattened, measure.flattened_points);
    }

    #[test]
    fn render_plan_cache_reuses_unchanged_revision_and_rebuilds_on_scene_change() {
        let scene = SceneHandle::new(crate::world::World::empty().id());
        let mut cache = RenderPlanCache::default();
        let first = cache.nodes_for(&scene);
        let second = cache.nodes_for(&scene);
        assert!(
            Rc::ptr_eq(&first, &second),
            "unchanged revision reuses plan"
        );
        assert_eq!(
            format!("{:?}", *first),
            format!("{:?}", scene.render_nodes()),
            "cached plan matches a fresh render-node traversal"
        );

        assert!(
            scene
                .set_bounds(
                    scene.grid_id(),
                    Some(crate::viewport::Rect::new(1.0, 2.0, 3.0, 4.0))
                )
                .is_ok()
        );
        let third = cache.nodes_for(&scene);
        assert!(
            !Rc::ptr_eq(&first, &third),
            "scene revision change rebuilds the plan"
        );
        assert_eq!(
            format!("{:?}", *third),
            format!("{:?}", scene.render_nodes())
        );
    }

    use rune::shape::Op;

    fn add_stroke(doc: &mut DrawingDocument, points: &[[f32; 2]], style: StrokeStyle) -> u64 {
        assert!(doc.begin(points[0], style));
        for &point in &points[1..] {
            assert!(doc.extend(point));
        }
        doc.finish().expect("finished stroke")
    }

    fn layer_shape(el: &El) -> &Rc<Shape> {
        el.vis
            .cold
            .get()
            .and_then(|cold| cold.shape.as_ref())
            .expect("canvas layer has a cached shape")
    }

    fn cached_ops(result: &InkLayerResult) -> Vec<Op> {
        let mut ops = Vec::new();
        if let Some(el) = &result.completed {
            ops.extend(layer_shape(el).ops.iter().cloned());
        }
        if let Some(el) = &result.active {
            ops.extend(layer_shape(el).ops.iter().cloned());
        }
        ops
    }

    fn dense_stroke_points(count: usize, phase: f32) -> Vec<[f32; 2]> {
        (0..count)
            .map(|index| {
                let t = index as f32;
                [
                    -120.0 + t * 240.0 / (count as f32 - 1.0),
                    (t * 0.35 + phase).sin() * 40.0,
                ]
            })
            .collect()
    }

    fn test_style(r: f32, width: f32, opacity: f32) -> StrokeStyle {
        StrokeStyle {
            color: crate::drawing::StrokeColor {
                r,
                g: 0.35,
                b: 0.65,
                a: 1.0,
            },
            width,
            opacity,
            ..StrokeStyle::default()
        }
    }

    #[test]
    fn cached_ink_path_skips_monitor_count_passes_when_disabled_and_reports_counts_when_enabled() {
        let mut doc = DrawingDocument::new();
        let style = StrokeStyle::default();
        add_stroke(&mut doc, &dense_stroke_points(20, 0.0), style);
        add_stroke(&mut doc, &[[-20.0, -10.0], [0.0, 20.0], [25.0, 5.0]], style);
        let transform = ViewTransform::new([960.0, 640.0], [0.0, 0.0], 1.0);
        let before = stats_passes();

        // Disabled completed cache miss and hit perform no monitor count passes and leave
        // diagnostic metadata empty; output geometry still renders normally.
        let disabled_cache = InkRenderCache::default();
        let disabled_miss = disabled_cache.render_layers(&doc, &transform, None, &[]);
        assert!(!disabled_miss.completed_hit);
        assert_eq!(
            stats_passes(),
            before,
            "disabled completed miss performs no monitor count passes"
        );
        assert_eq!(disabled_miss.completed_meta.raw_points, 0);
        assert_eq!(disabled_miss.completed_meta.filtered_points, 0);
        assert_eq!(disabled_miss.completed_meta.flattened_points, 0);
        assert!(disabled_miss.completed_meta.geometry.is_empty());
        assert!(disabled_miss.completed.is_some());
        let disabled_hit = disabled_cache.render_layers(&doc, &transform, None, &[]);
        assert!(disabled_hit.completed_hit);
        assert_eq!(
            stats_passes(),
            before,
            "disabled completed hit performs no monitor count passes"
        );
        assert_eq!(disabled_hit.completed_meta.raw_points, 0);

        // A disabled completed cache miss that is given pending commit ids still collects no
        // geometry metadata or count passes, and its shape matches the uncached reference.
        let moved = ViewTransform::new([960.0, 640.0], [12.0, 0.0], 1.0);
        let pending_cache = InkRenderCache::default();
        let disabled_pending_miss =
            pending_cache.render_layers(&doc, &moved, None, &[doc.strokes()[0].id]);
        assert!(!disabled_pending_miss.completed_hit);
        assert_eq!(
            stats_passes(),
            before,
            "disabled pending-id miss performs no monitor count passes"
        );
        assert!(disabled_pending_miss.completed_meta.geometry.is_empty());
        assert_eq!(disabled_pending_miss.completed_meta.raw_points, 0);
        assert_eq!(
            cached_ops(&disabled_pending_miss),
            ink_shape(&doc, &moved).unwrap().ops
        );

        // Disabled active miss and hit likewise perform no monitor count passes.
        assert!(doc.begin([10.0, 10.0], style));
        assert!(doc.extend([30.0, 10.0]));
        assert!(doc.extend([40.0, 30.0]));
        let disabled_active_miss = disabled_cache.render_layers(&doc, &transform, None, &[]);
        assert!(disabled_active_miss.completed_hit);
        assert!(!disabled_active_miss.active_hit);
        assert_eq!(
            stats_passes(),
            before,
            "disabled active rebuild performs no monitor count passes"
        );
        assert_eq!(disabled_active_miss.active_meta.raw_points, 0);
        assert_eq!(disabled_active_miss.active_meta.filtered_points, 0);
        assert_eq!(disabled_active_miss.active_meta.flattened_points, 0);
        let disabled_active_hit = disabled_cache.render_layers(&doc, &transform, None, &[]);
        assert!(disabled_active_hit.active_hit);
        assert_eq!(
            stats_passes(),
            before,
            "disabled active hit performs no monitor count passes"
        );
        assert_eq!(
            cached_ops(&disabled_active_hit),
            ink_shape(&doc, &transform).unwrap().ops,
            "disabled cached output still renders active+completed geometry"
        );

        // Fresh enabled cache: enabled misses compute counts and output parity; enabled hits
        // reuse stored metadata with no further count passes.
        let clock = ManualDrawClock::new();
        let (diag, _sink) = memory_monitor(&clock);
        let enabled_cache = InkRenderCache::default();
        let enabled_miss = enabled_cache.render_layers(&doc, &transform, Some(&diag), &[]);
        assert!(!enabled_miss.completed_hit);
        assert!(!enabled_miss.active_hit);
        assert!(
            stats_passes() > before,
            "enabled rebuild performs monitor count passes"
        );
        assert!(enabled_miss.completed_meta.raw_points > 0);
        assert!(enabled_miss.completed_meta.filtered_points > 0);
        assert!(enabled_miss.completed_meta.flattened_points > 0);
        assert_eq!(enabled_miss.active_meta.raw_points, 3);
        assert!(enabled_miss.active_meta.filtered_points > 0);
        assert!(enabled_miss.active_meta.flattened_points > 0);
        assert_eq!(cached_ops(&enabled_miss), cached_ops(&disabled_active_hit));
        let passes_after_enabled_miss = stats_passes();
        let enabled_hit = enabled_cache.render_layers(&doc, &transform, Some(&diag), &[]);
        assert!(enabled_hit.completed_hit);
        assert!(enabled_hit.active_hit);
        assert_eq!(
            stats_passes(),
            passes_after_enabled_miss,
            "enabled cache hits perform no monitor count passes"
        );
        assert_eq!(
            enabled_hit.completed_meta.raw_points,
            enabled_miss.completed_meta.raw_points
        );
        assert_eq!(
            enabled_hit.completed_meta.filtered_points,
            enabled_miss.completed_meta.filtered_points
        );
        assert_eq!(
            enabled_hit.completed_meta.flattened_points,
            enabled_miss.completed_meta.flattened_points
        );
        assert_eq!(
            enabled_hit.active_meta.raw_points,
            enabled_miss.active_meta.raw_points
        );
        assert_eq!(
            enabled_hit.active_meta.filtered_points,
            enabled_miss.active_meta.filtered_points
        );
        assert_eq!(
            enabled_hit.active_meta.flattened_points,
            enabled_miss.active_meta.flattened_points
        );
    }

    #[test]
    fn ink_render_cache_matches_uncached_ink_shape_across_strokes_transforms_and_active_composition()
     {
        let mut doc = DrawingDocument::new();
        add_stroke(
            &mut doc,
            &dense_stroke_points(18, 0.0),
            test_style(0.2, 2.0, 1.0),
        );
        add_stroke(
            &mut doc,
            &[[-30.0, -20.0], [0.0, 25.0], [30.0, -10.0], [45.0, 5.0]],
            test_style(0.8, 3.5, 0.6),
        );
        // A single-point completed stroke renders no op but stays part of the document.
        add_stroke(&mut doc, &[[5.0, 5.0]], test_style(0.4, 2.0, 1.0));
        add_stroke(
            &mut doc,
            &[[-40.0, 10.0], [-25.0, 12.0], [-10.0, -15.0], [20.0, 20.0]],
            test_style(0.5, 1.5, 0.8),
        );
        assert!(doc.begin([10.0, -25.0], test_style(0.9, 2.5, 0.7)));
        assert!(doc.extend([20.0, -5.0]));
        assert!(doc.extend([35.0, -20.0]));
        let doc_before = doc.clone();

        let transforms = [
            ViewTransform::new([960.0, 640.0], [0.0, 0.0], 1.0),
            ViewTransform::new([960.0, 640.0], [20.0, -10.0], 2.5),
            ViewTransform::new([800.0, 500.0], [-10.0, 5.0], 0.75),
            ViewTransform::new([1200.0, 700.0], [37.0, -19.0], 1.8),
        ];
        let cache = InkRenderCache::default();
        for transform in transforms {
            let result = cache.render_layers(&doc, &transform, None, &[]);
            let expected = ink_shape(&doc, &transform).expect("uncached reference shape");
            assert_eq!(
                cached_ops(&result),
                expected.ops,
                "cached completed+active layers match uncached ink_shape at {:?}",
                transform
            );
            assert_eq!(
                doc, doc_before,
                "cached rendering leaves raw strokes and revisions unchanged"
            );
        }
        assert_eq!(doc.strokes().len(), 4);
    }

    #[test]
    fn ink_render_cache_hits_misses_invalidate_and_share_shape_storage() {
        let mut doc = DrawingDocument::new();
        let style = StrokeStyle::default();
        add_stroke(
            &mut doc,
            &[[-40.0, -20.0], [-20.0, -10.0], [0.0, 10.0], [20.0, 0.0]],
            style,
        );
        let base = ViewTransform::new([960.0, 640.0], [0.0, 0.0], 1.0);
        let cache = InkRenderCache::default();
        let clock = ManualDrawClock::new();
        let (diag, _sink) = memory_monitor(&clock);

        let first = cache.render_layers(&doc, &base, Some(&diag), &[]);
        assert!(!first.completed_hit);
        assert!(first.completed.is_some());
        assert!(first.active.is_none());
        assert_eq!(first.smoothing_ns, 0, "manual clock timing only");
        assert_eq!(first.flatten_ns, 0);
        let first_shape_ptr = Rc::as_ptr(layer_shape(first.completed.as_ref().expect("layer")));

        let second = cache.render_layers(&doc, &base, Some(&diag), &[]);
        assert!(second.completed_hit);
        assert_eq!(
            Rc::as_ptr(layer_shape(second.completed.as_ref().expect("layer"))),
            first_shape_ptr,
            "cache hits clone the cached El and share its Rc<Shape>"
        );
        assert_eq!(second.smoothing_ns, 0);
        assert_eq!(second.flatten_ns, 0);
        assert_eq!(cached_ops(&second), ink_shape(&doc, &base).unwrap().ops);

        // Active stroke: completed layer stays cached, active layer rebuilds only on changes.
        assert!(doc.begin([10.0, 10.0], style));
        assert!(doc.extend([30.0, 20.0]));
        let active_first = cache.render_layers(&doc, &base, None, &[]);
        assert!(
            active_first.completed_hit,
            "active change keeps completed hit"
        );
        assert!(!active_first.active_hit);
        assert!(active_first.active.is_some());
        let active_ptr = Rc::as_ptr(layer_shape(
            active_first.active.as_ref().expect("active layer"),
        ));
        assert_eq!(
            cached_ops(&active_first),
            ink_shape(&doc, &base).unwrap().ops
        );

        let active_second = cache.render_layers(&doc, &base, None, &[]);
        assert!(active_second.completed_hit);
        assert!(active_second.active_hit);
        assert_eq!(
            Rc::as_ptr(layer_shape(
                active_second.active.as_ref().expect("active layer")
            )),
            active_ptr,
            "unchanged active layer reuses cached Rc<Shape>"
        );

        assert!(doc.extend([50.0, 40.0]));
        let extended = cache.render_layers(&doc, &base, None, &[]);
        assert!(extended.completed_hit);
        assert!(
            !extended.active_hit,
            "extend rebuilds only the active layer"
        );
        assert_eq!(cached_ops(&extended), ink_shape(&doc, &base).unwrap().ops);

        assert_eq!(doc.finish(), Some(2));
        let finished = cache.render_layers(&doc, &base, None, &[]);
        assert!(
            !finished.completed_hit,
            "finish invalidates completed layer"
        );
        assert!(finished.active.is_none(), "finish clears active layer");
        assert_eq!(cached_ops(&finished), ink_shape(&doc, &base).unwrap().ops);
        let static_finished = cache.render_layers(&doc, &base, None, &[]);
        assert!(static_finished.completed_hit);

        assert!(doc.begin([5.0, 5.0], style));
        assert!(doc.extend([15.0, 15.0]));
        let active_again = cache.render_layers(&doc, &base, None, &[]);
        assert!(active_again.completed_hit);
        assert!(!active_again.active_hit);
        assert!(doc.cancel());
        let after_cancel = cache.render_layers(&doc, &base, None, &[]);
        assert!(
            after_cancel.completed_hit,
            "cancel clears only the active layer cache"
        );
        assert!(after_cancel.active.is_none());
        assert_eq!(
            cached_ops(&after_cancel),
            ink_shape(&doc, &base).unwrap().ops
        );

        // Transform key parts each invalidate the completed layer.
        let changes = [
            (
                "center",
                ViewTransform::new([960.0, 640.0], [24.0, -16.0], 1.0),
            ),
            (
                "zoom",
                ViewTransform::new([960.0, 640.0], [24.0, -16.0], 1.5),
            ),
            (
                "viewport width",
                ViewTransform::new([1000.0, 640.0], [24.0, -16.0], 1.5),
            ),
            (
                "viewport height",
                ViewTransform::new([1000.0, 700.0], [24.0, -16.0], 1.5),
            ),
        ];
        for (label, transform) in changes {
            let result = cache.render_layers(&doc, &transform, None, &[]);
            assert!(!result.completed_hit, "{label} invalidates completed cache");
            assert_eq!(
                cached_ops(&result),
                ink_shape(&doc, &transform).unwrap().ops,
                "{label} rebuild matches uncached reference"
            );
        }
    }

    #[test]
    fn ink_render_cache_culls_offscreen_strokes_and_keeps_near_edge_strokes() {
        let mut doc = DrawingDocument::new();
        let style = StrokeStyle {
            width: 2.0,
            ..StrokeStyle::default()
        };
        let onscreen = add_stroke(&mut doc, &[[-10.0, -10.0], [10.0, 10.0]], style);
        // Viewport 200x200 at center 0 shows world [-100, 100]^2. This centerline sits at
        // x=100.6 just outside the rect, but its 1-unit stroke half-width reaches x=99.6.
        let near_edge = add_stroke(&mut doc, &[[100.6, -20.0], [100.6, 20.0]], style);
        let far_offscreen = add_stroke(&mut doc, &[[200.0, 0.0], [210.0, 0.0]], style);
        let _ = (onscreen, near_edge);
        let transform = ViewTransform::new([200.0, 200.0], [0.0, 0.0], 1.0);
        let cache = InkRenderCache::default();
        let clock = ManualDrawClock::new();
        let (diag, _sink) = memory_monitor(&clock);
        let result = cache.render_layers(&doc, &transform, Some(&diag), &[]);
        assert_eq!(
            result.completed_meta.raw_points, 4,
            "only visible strokes counted"
        );
        let mut expected_doc = DrawingDocument::new();
        add_stroke(&mut expected_doc, &[[-10.0, -10.0], [10.0, 10.0]], style);
        add_stroke(&mut expected_doc, &[[100.6, -20.0], [100.6, 20.0]], style);
        assert_eq!(
            cached_ops(&result),
            ink_shape(&expected_doc, &transform).unwrap().ops,
            "near-edge stroke whose stroke edge enters the viewport is included"
        );
        {
            let state = cache.inner.borrow();
            assert!(matches!(
                state.strokes[0].centerline,
                CenterlineState::Computed(Some(_))
            ));
            assert!(matches!(
                state.strokes[1].centerline,
                CenterlineState::Computed(Some(_))
            ));
            assert!(
                matches!(state.strokes[2].centerline, CenterlineState::Pending),
                "culled stroke avoids centerline smoothing until visible"
            );
        }

        // Pan so only the previously offscreen stroke is visible.
        let panned = ViewTransform::new([200.0, 200.0], [300.0, 0.0], 1.0);
        let panned_result = cache.render_layers(&doc, &panned, Some(&diag), &[]);
        assert!(!panned_result.completed_hit);
        assert_eq!(panned_result.completed_meta.raw_points, 2);
        let mut far_doc = DrawingDocument::new();
        add_stroke(&mut far_doc, &[[200.0, 0.0], [210.0, 0.0]], style);
        assert_eq!(
            cached_ops(&panned_result),
            ink_shape(&far_doc, &panned).unwrap().ops
        );
        {
            let state = cache.inner.borrow();
            assert!(matches!(
                state.strokes[2].centerline,
                CenterlineState::Computed(Some(_))
            ));
        }

        // Pan back: the earlier strokes reappear with parity.
        let back = cache.render_layers(&doc, &transform, Some(&diag), &[]);
        assert_eq!(
            cached_ops(&back),
            ink_shape(&expected_doc, &transform).unwrap().ops
        );
        let _ = far_offscreen;
    }

    #[test]
    fn ink_render_cache_reuses_world_centerlines_across_finish_and_camera_change() {
        let style = StrokeStyle::default();
        let mut doc = DrawingDocument::new();
        add_stroke(
            &mut doc,
            &[
                [-20.0, 0.0],
                [-10.0, 5.0],
                [0.0, 0.0],
                [10.0, 5.0],
                [20.0, 0.0],
            ],
            style,
        );
        let base = ViewTransform::new([960.0, 640.0], [0.0, 0.0], 1.0);
        let cache = InkRenderCache::default();
        let first = cache.render_layers(&doc, &base, None, &[]);
        assert_eq!(cached_ops(&first), ink_shape(&doc, &base).unwrap().ops);

        // Replace the cached world centerline with a distinctive sentinel: a later rebuild
        // must reuse it (not re-smooth) when a new stroke finishes or the camera changes.
        {
            let mut state = cache.inner.borrow_mut();
            state.strokes[0].centerline = CenterlineState::Computed(Some(CachedCenterline {
                curve: SmoothedCenterline {
                    start: [100.0, 100.0],
                    segments: vec![CenterlineSegment::Line { to: [110.0, 110.0] }],
                },
            }));
        }
        let second_points = [[-30.0, -20.0], [0.0, -10.0], [30.0, -20.0]];
        add_stroke(&mut doc, &second_points, style);
        let finished = cache.render_layers(&doc, &base, None, &[]);
        assert!(!finished.completed_hit);
        let ops = cached_ops(&finished);
        assert_eq!(ops.len(), 2);
        let Op::Stroke { points, width, .. } = &ops[0] else {
            panic!("expected sentinel stroke op");
        };
        assert_eq!(*width, style.width);
        assert_eq!(
            points.as_slice(),
            &[
                base.world_to_viewport([100.0, 100.0]),
                base.world_to_viewport([110.0, 110.0])
            ],
            "existing stroke keeps its cached centerline when a new stroke finishes"
        );
        let mut second_doc = DrawingDocument::new();
        add_stroke(&mut second_doc, &second_points, style);
        assert_eq!(ops[1], ink_shape(&second_doc, &base).unwrap().ops[0]);

        // Camera change re-flattens visible cached centerlines without re-smoothing them.
        let panned = ViewTransform::new([960.0, 640.0], [10.0, -5.0], 1.5);
        let panned_result = cache.render_layers(&doc, &panned, None, &[]);
        let panned_ops = cached_ops(&panned_result);
        let Op::Stroke { points, width, .. } = &panned_ops[0] else {
            panic!("expected sentinel stroke op after pan");
        };
        assert_eq!(*width, style.width * 1.5);
        assert_eq!(
            points.as_slice(),
            &[
                panned.world_to_viewport([100.0, 100.0]),
                panned.world_to_viewport([110.0, 110.0])
            ],
            "camera change reuses the cached world centerline"
        );
        assert_eq!(
            panned_ops[1],
            ink_shape(&second_doc, &panned).unwrap().ops[0]
        );
    }

    #[test]
    fn ink_render_cache_clears_on_empty_and_resets_on_rollback_or_id_mismatch() {
        let mut doc = DrawingDocument::new();
        let style = StrokeStyle::default();
        add_stroke(&mut doc, &[[-20.0, 0.0], [0.0, 10.0], [20.0, 0.0]], style);
        add_stroke(&mut doc, &[[0.0, -20.0], [10.0, 0.0], [0.0, 20.0]], style);
        let transform = ViewTransform::new([960.0, 640.0], [0.0, 0.0], 1.0);
        let cache = InkRenderCache::default();
        let first = cache.render_layers(&doc, &transform, None, &[]);
        assert!(!first.completed_hit);
        assert_eq!(cache.inner.borrow().strokes.len(), 2);

        cache.clear();
        {
            let state = cache.inner.borrow();
            assert!(state.strokes.is_empty());
            assert!(state.completed.is_none());
            assert!(state.active.is_none());
        }
        let after_clear = cache.render_layers(&doc, &transform, None, &[]);
        assert!(!after_clear.completed_hit, "cleared cache misses again");
        assert_eq!(
            cached_ops(&after_clear),
            ink_shape(&doc, &transform).unwrap().ops
        );

        // Unexpected completed revision rollback resets the completed cache.
        {
            let mut state = cache.inner.borrow_mut();
            let completed = state.completed.as_mut().expect("completed cache");
            completed.completed_revision = doc.completed_revision().saturating_add(10);
        }
        let after_rollback = cache.render_layers(&doc, &transform, None, &[]);
        assert!(!after_rollback.completed_hit);
        assert_eq!(
            cached_ops(&after_rollback),
            ink_shape(&doc, &transform).unwrap().ops
        );
        assert_eq!(
            cache
                .inner
                .borrow()
                .completed
                .as_ref()
                .unwrap()
                .completed_revision,
            doc.completed_revision()
        );

        // Corrupting a cached stroke id/order makes the next rebuild discard and rebuild all
        // entries from the raw document.
        cache.inner.borrow_mut().strokes[0].id = 999;
        add_stroke(&mut doc, &[[-15.0, 15.0], [15.0, -15.0]], style);
        let after_mismatch = cache.render_layers(&doc, &transform, None, &[]);
        assert!(!after_mismatch.completed_hit);
        assert_eq!(
            cached_ops(&after_mismatch),
            ink_shape(&doc, &transform).unwrap().ops
        );
        let state = cache.inner.borrow();
        let cached_ids: Vec<u64> = state.strokes.iter().map(|stroke| stroke.id).collect();
        let doc_ids: Vec<u64> = doc.strokes().iter().map(|stroke| stroke.id).collect();
        assert_eq!(cached_ids, doc_ids);
        drop(state);

        // Active revision rollback resets only the active layer cache.
        assert!(doc.begin([25.0, 25.0], style));
        assert!(doc.extend([35.0, 35.0]));
        let active = cache.render_layers(&doc, &transform, None, &[]);
        assert!(active.completed_hit);
        assert!(!active.active_hit);
        {
            let mut state = cache.inner.borrow_mut();
            state.active.as_mut().expect("active cache").revision =
                doc.revision().saturating_add(10);
        }
        let after_active_rollback = cache.render_layers(&doc, &transform, None, &[]);
        assert!(after_active_rollback.completed_hit);
        assert!(!after_active_rollback.active_hit);
        assert_eq!(
            cached_ops(&after_active_rollback),
            ink_shape(&doc, &transform).unwrap().ops
        );
    }

    #[test]
    fn ink_render_cache_times_only_miss_work_and_preserves_counts_on_hits() {
        let mut doc = DrawingDocument::new();
        let style = StrokeStyle::default();
        for phase in [0.0_f32, 1.0, 2.0] {
            add_stroke(&mut doc, &dense_stroke_points(96, phase), style);
        }
        let base = ViewTransform::new([960.0, 640.0], [0.0, 0.0], 1.0);
        let cache = InkRenderCache::default();
        let (diag, _warning) = DrawDiag::from_spec(crate::draw_diag::DrawLogSpec::Stderr);

        let first = cache.render_layers(&doc, &base, Some(&diag), &[]);
        assert!(!first.completed_hit);
        assert!(first.smoothing_ns > 0, "miss times smoothing work");
        assert!(first.flatten_ns > 0, "miss times flatten/stroke work");
        assert!(first.completed_meta.raw_points > 0);
        assert!(first.completed_meta.filtered_points > 0);
        assert!(first.completed_meta.flattened_points > 0);

        let hit = cache.render_layers(&doc, &base, Some(&diag), &[]);
        assert!(hit.completed_hit);
        assert_eq!(hit.smoothing_ns, 0, "completed hit does no smoothing work");
        assert_eq!(hit.flatten_ns, 0, "completed hit does no flatten work");
        assert_eq!(
            hit.completed_meta.raw_points,
            first.completed_meta.raw_points
        );
        assert_eq!(
            hit.completed_meta.filtered_points,
            first.completed_meta.filtered_points
        );
        assert_eq!(
            hit.completed_meta.flattened_points,
            first.completed_meta.flattened_points
        );

        // Active misses time only the active stroke; active hits times nothing.
        let active_points = dense_stroke_points(32, 0.5);
        assert!(doc.begin(active_points[0], style));
        for &point in &active_points[1..] {
            assert!(doc.extend(point));
        }
        let active_miss = cache.render_layers(&doc, &base, Some(&diag), &[]);
        assert!(active_miss.completed_hit);
        assert!(!active_miss.active_hit);
        assert!(active_miss.smoothing_ns > 0);
        assert!(active_miss.flatten_ns > 0);
        assert_eq!(
            active_miss.completed_meta.raw_points,
            hit.completed_meta.raw_points
        );
        let active_hit = cache.render_layers(&doc, &base, Some(&diag), &[]);
        assert!(active_hit.completed_hit);
        assert!(active_hit.active_hit);
        assert_eq!(active_hit.smoothing_ns, 0);
        assert_eq!(active_hit.flatten_ns, 0);
        assert_eq!(
            active_hit.active_meta.raw_points,
            active_miss.active_meta.raw_points
        );
        assert_eq!(
            active_hit.active_meta.flattened_points,
            active_miss.active_meta.flattened_points
        );
    }
}
