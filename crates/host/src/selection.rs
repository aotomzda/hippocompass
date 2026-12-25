//! Host click hit-testing and selection highlight bounds for `RootScene` Elements.
//!
//! Selection is generic and bounds-based: the host never inspects a Rune `El`. A world point
//! hit-tests `RootScene` in paint/pre-order (the same order the view renders) and picks the
//! last (topmost; a nested child wins over its ancestor) `Element` that is visible, not
//! render-culled, and has positive-area finite world-space `bounds` (width and height > 0)
//! containing the point. Missing, zero-width/zero-height, or non-finite bounds, non-`Element`
//! nodes, and misses are never targets. The highlight outline
//! uses the same eligibility predicate, so hidden/culled/absent selections have no outline
//! while their selected node id is left untouched.

use crate::scene::{NodeId, SceneHandle};
use crate::viewport::Rect;

fn has_selectable_area(bounds: Rect) -> bool {
    bounds.is_valid() && bounds.width > 0.0 && bounds.height > 0.0
}

/// Whether `point` lies within `bounds` (closed positive-area rectangle; both coordinates
/// finite). Zero-width or zero-height bounds never contain a point.
pub fn bounds_contain_point(bounds: Rect, point: [f32; 2]) -> bool {
    has_selectable_area(bounds)
        && point[0].is_finite()
        && point[1].is_finite()
        && point[0] >= bounds.x
        && point[0] <= bounds.x + bounds.width
        && point[1] >= bounds.y
        && point[1] <= bounds.y + bounds.height
}

/// World-space bounds of `id` when it is a currently selectable `Element`: exists, is an
/// `Element`, is visible, is not render-culled, and has positive-area finite bounds. Reads
/// the scene node directly without cloning a snapshot.
pub fn selectable_element_bounds(scene: &SceneHandle, id: NodeId) -> Option<Rect> {
    let probe = scene.selection_probe(id)?;
    if !probe.visible || probe.render_culled {
        return None;
    }
    let bounds = probe.bounds?;
    has_selectable_area(bounds).then_some(bounds)
}

/// World-space bounds of the currently selected target when it is displayable as a selection
/// outline; `None` when nothing is selected or the target is absent/non-Element/hidden/culled.
pub fn selection_outline_bounds(scene: &SceneHandle, selected: Option<NodeId>) -> Option<Rect> {
    selectable_element_bounds(scene, selected?)
}

/// Hit-test `scene` at `world_point` in paint/pre-order; last matching topmost `Element` wins.
/// Walks nested scene nodes directly with render-culled Element subtrees skipped, matching
/// `render_nodes` order without building render nodes or cloning snapshots.
pub fn hit_test_element(scene: &SceneHandle, world_point: [f32; 2]) -> Option<NodeId> {
    let mut hit = None;
    for probe in scene.selection_probes() {
        if !probe.visible || probe.render_culled {
            continue;
        }
        let Some(bounds) = probe.bounds else {
            continue;
        };
        if bounds_contain_point(bounds, world_point) {
            hit = Some(probe.id);
        }
    }
    hit
}
