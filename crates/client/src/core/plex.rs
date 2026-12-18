//! Pure Plex geometry: parents above, children below, parallel jumps horizontal.
//! No Rune types, colors, or rendering live here.

use hippocompass_core::graph::{Relation, neighbors};
use hippocompass_core::{GraphResponse, Thought, ThoughtId};

#[derive(Debug, Clone, PartialEq)]
pub struct PlexNode {
    pub thought: Thought,
    pub relation: Option<Relation>,
    pub position: [f32; 2],
    pub active: bool,
    pub jump_related: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlexLink {
    /// Focused thought at the center of the Plex.
    pub from_id: ThoughtId,
    /// Neighbor thought the link reaches.
    pub to_id: ThoughtId,
    pub relation: Relation,
    /// Final target center (used for pure geometry tests; rendering follows
    /// the animated plaques via `shape_between`).
    pub target_position: [f32; 2],
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlexLayout {
    pub panel_w: f32,
    pub panel_h: f32,
    pub center: [f32; 2],
    pub halo: f32,
    pub active_id: Option<ThoughtId>,
    pub nodes: Vec<PlexNode>,
    pub links: Vec<PlexLink>,
}

/// Size tuple: `(width, height, font_size, font_weight)`.
pub fn node_size(title: &str, active: bool) -> (f32, f32, f32, f32) {
    let chars = title.chars().count() as f32;
    if active {
        ((chars * 10.0 + 46.0).clamp(104.0, 260.0), 50.0, 15.0, 650.0)
    } else {
        ((chars * 8.0 + 30.0).clamp(68.0, 190.0), 36.0, 12.5, 540.0)
    }
}

/// Compute the full deterministic Plex layout for a panel size.
pub fn layout(
    graph: &GraphResponse,
    active: Option<ThoughtId>,
    panel_w: f32,
    panel_h: f32,
) -> PlexLayout {
    let active = active
        .and_then(|id| graph.thoughts.iter().find(|thought| thought.id == id))
        .or_else(|| graph.thoughts.first());

    let center_x = panel_w / 2.0;
    let usable_h = (panel_h - 96.0).max(150.0);
    let vertical_gap = (usable_h * 0.28).clamp(80.0, 360.0);
    let center_y = panel_h * 0.5;
    let center = [center_x, center_y];

    let Some(active) = active else {
        return PlexLayout {
            panel_w,
            panel_h,
            center,
            halo: 92.0,
            active_id: None,
            nodes: Vec::new(),
            links: Vec::new(),
        };
    };

    let (active_width, _, _, _) = node_size(&active.title, true);
    let halo = (active_width / 2.0 + 42.0).max(92.0);

    let parent_y = (center_y - vertical_gap).max(68.0);
    let child_y = (center_y + vertical_gap).min((panel_h - 58.0).max(parent_y + 40.0));

    let classified = neighbors(&graph.links, active.id);
    let lookup = |id: ThoughtId| graph.thoughts.iter().find(|thought| thought.id == id);

    let parents: Vec<(&Thought, Relation)> = classified
        .iter()
        .filter(|neighbor| neighbor.relation == Relation::Parent)
        .filter_map(|neighbor| {
            lookup(neighbor.thought_id).map(|thought| (thought, neighbor.relation))
        })
        .collect();
    let children: Vec<(&Thought, Relation)> = classified
        .iter()
        .filter(|neighbor| neighbor.relation == Relation::Child)
        .filter_map(|neighbor| {
            lookup(neighbor.thought_id).map(|thought| (thought, neighbor.relation))
        })
        .collect();
    let jumps: Vec<(&Thought, Relation)> = classified
        .iter()
        .filter(|neighbor| neighbor.relation == Relation::Jump)
        .filter_map(|neighbor| {
            lookup(neighbor.thought_id).map(|thought| (thought, neighbor.relation))
        })
        .collect();

    let mut nodes = Vec::new();
    let mut links = Vec::new();

    for ((thought, relation), position) in parents
        .iter()
        .zip(row_positions(&parents, panel_w, parent_y))
    {
        nodes.push(PlexNode {
            thought: (*thought).clone(),
            relation: Some(*relation),
            position,
            active: false,
            jump_related: false,
        });
        links.push(PlexLink {
            from_id: active.id,
            to_id: thought.id,
            relation: *relation,
            target_position: position,
        });
    }

    for ((thought, relation), position) in children
        .iter()
        .zip(row_positions(&children, panel_w, child_y))
    {
        nodes.push(PlexNode {
            thought: (*thought).clone(),
            relation: Some(*relation),
            position,
            active: false,
            jump_related: false,
        });
        links.push(PlexLink {
            from_id: active.id,
            to_id: thought.id,
            relation: *relation,
            target_position: position,
        });
    }

    // Parallel jumps stay at the active thought's y, alternating sides.
    let horizontal_gap = (panel_w * 0.20).clamp(76.0, 240.0);
    let mut right_edge = center_x + horizontal_gap;
    let mut left_edge = center_x - horizontal_gap;
    for (index, (thought, relation)) in jumps.iter().enumerate() {
        let (width, _, _, _) = node_size(&thought.title, false);
        let position = if index % 2 == 0 {
            let left = right_edge;
            right_edge = left + width + 14.0;
            [left + width / 2.0, center_y]
        } else {
            let right = left_edge;
            left_edge = right - width - 14.0;
            [right - width / 2.0, center_y]
        };
        nodes.push(PlexNode {
            thought: (*thought).clone(),
            relation: Some(*relation),
            position,
            active: false,
            jump_related: true,
        });
        links.push(PlexLink {
            from_id: active.id,
            to_id: thought.id,
            relation: Relation::Jump,
            target_position: position,
        });
    }

    nodes.push(PlexNode {
        thought: active.clone(),
        relation: None,
        position: center,
        active: true,
        jump_related: false,
    });

    PlexLayout {
        panel_w,
        panel_h,
        center,
        halo,
        active_id: Some(active.id),
        nodes,
        links,
    }
}

fn row_positions(nodes: &[(&Thought, Relation)], panel_w: f32, y: f32) -> Vec<[f32; 2]> {
    if nodes.is_empty() {
        return Vec::new();
    }
    let widths: Vec<f32> = nodes
        .iter()
        .map(|(thought, _)| node_size(&thought.title, false).0)
        .collect();
    let available = (panel_w - 36.0).max(80.0);
    let gap = if nodes.len() > 1 {
        let sum: f32 = widths.iter().sum();
        ((available - sum) / (nodes.len() - 1) as f32).clamp(6.0, 40.0)
    } else {
        0.0
    };
    let total = widths.iter().sum::<f32>() + gap * (nodes.len() - 1) as f32;
    let mut x = panel_w / 2.0 - total / 2.0;
    let mut positions = Vec::with_capacity(nodes.len());
    for width in widths {
        positions.push([x + width / 2.0, y]);
        x += width + gap;
    }
    positions
}

#[cfg(test)]
mod tests {
    use super::*;
    use hippocompass_core::{Link, LinkId, LinkKind};

    fn thought(id: i64, title: &str) -> Thought {
        Thought {
            id: ThoughtId(id),
            title: title.into(),
            note_markdown: String::new(),
            thought_type: None,
            tags: vec![],
            created_at: 0,
            updated_at: 0,
        }
    }

    fn link(id: i64, source: i64, target: i64, kind: LinkKind) -> Link {
        Link {
            id: LinkId(id),
            source: ThoughtId(source),
            target: ThoughtId(target),
            kind,
            label: None,
            color: None,
            created_at: 0,
        }
    }

    #[test]
    fn places_parent_above_child_below_and_jump_parallel() {
        // English(2) -> Vocabulary(4) -> apple(6); Vocabulary(4) --jump-- 語彙(5)
        let graph = GraphResponse {
            thoughts: vec![
                thought(2, "English"),
                thought(4, "Vocabulary"),
                thought(5, "語彙"),
                thought(6, "apple"),
            ],
            links: vec![
                link(1, 2, 4, LinkKind::Child),
                link(2, 4, 6, LinkKind::Child),
                link(3, 4, 5, LinkKind::Jump),
            ],
        };
        let result = layout(&graph, Some(ThoughtId(4)), 640.0, 770.0);
        assert_eq!(result.active_id, Some(ThoughtId(4)));
        assert_eq!(result.center, [320.0, 385.0]);

        let parent = result
            .nodes
            .iter()
            .find(|node| node.thought.id == ThoughtId(2))
            .unwrap();
        let child = result
            .nodes
            .iter()
            .find(|node| node.thought.id == ThoughtId(6))
            .unwrap();
        let jump = result
            .nodes
            .iter()
            .find(|node| node.thought.id == ThoughtId(5))
            .unwrap();
        let active = result.nodes.iter().find(|node| node.active).unwrap();

        assert!(parent.position[1] < active.position[1], "parent is above");
        assert!(child.position[1] > active.position[1], "child is below");
        assert_eq!(jump.position[1], active.position[1], "jump is parallel");
        assert!(jump.position[0] > active.position[0], "jump sits beside");
        assert!(parent.relation == Some(Relation::Parent));
        assert!(child.relation == Some(Relation::Child));
        assert!(jump.jump_related);
        assert_eq!(result.links.len(), 3);
        let jump_link = result
            .links
            .iter()
            .find(|link| link.relation == Relation::Jump)
            .unwrap();
        assert_eq!(jump_link.from_id, ThoughtId(4));
        assert_eq!(jump_link.to_id, ThoughtId(5));
        assert_eq!(jump_link.target_position, jump.position);
    }

    #[test]
    fn layout_handles_empty_graph_and_adapts_to_panel_size() {
        let empty = layout(
            &GraphResponse {
                thoughts: vec![],
                links: vec![],
            },
            None,
            500.0,
            400.0,
        );
        assert_eq!(empty.active_id, None);
        assert!(empty.nodes.is_empty());

        let graph = GraphResponse {
            thoughts: vec![thought(1, "Language"), thought(2, "English")],
            links: vec![link(1, 1, 2, LinkKind::Child)],
        };
        let wide = layout(&graph, Some(ThoughtId(1)), 1000.0, 500.0);
        let tall = layout(&graph, Some(ThoughtId(1)), 400.0, 1000.0);
        let wide_child = wide
            .nodes
            .iter()
            .find(|n| n.thought.id == ThoughtId(2))
            .unwrap();
        let tall_child = tall
            .nodes
            .iter()
            .find(|n| n.thought.id == ThoughtId(2))
            .unwrap();
        assert!(wide_child.position[1] < tall_child.position[1]);
    }
}
