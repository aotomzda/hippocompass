//! Pure graph traversal and classification rules shared by server and client.

use crate::{Link, LinkKind, Thought, ThoughtId};

/// How a direct neighbor is related to the focused thought.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Relation {
    Parent,
    Child,
    Jump,
}

/// A direct neighbor of a focused thought.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Neighbor {
    pub thought_id: ThoughtId,
    pub relation: Relation,
}

/// Classify the direct neighbors of `focus`.
///
/// - incoming `child` links (another thought is the source) are **parents**
/// - outgoing `child` links (another thought is the target) are **children**
/// - `jump` links are **parallel/associative**
///
/// A neighbor reachable by both hierarchy and jump collapses to hierarchy
/// (hierarchy wins). Results are deduplicated and sorted by thought id.
pub fn neighbors(links: &[Link], focus: ThoughtId) -> Vec<Neighbor> {
    let mut neighbors: Vec<Neighbor> = Vec::new();
    for link in links {
        let (other_id, relation) = if link.source == focus {
            let relation = match link.kind {
                LinkKind::Child => Relation::Child,
                LinkKind::Jump => Relation::Jump,
            };
            (link.target, relation)
        } else if link.target == focus {
            let relation = match link.kind {
                LinkKind::Child => Relation::Parent,
                LinkKind::Jump => Relation::Jump,
            };
            (link.source, relation)
        } else {
            continue;
        };
        if other_id == focus {
            continue;
        }
        if let Some(existing) = neighbors
            .iter_mut()
            .find(|neighbor| neighbor.thought_id == other_id)
        {
            if existing.relation == Relation::Jump && relation != Relation::Jump {
                existing.relation = relation;
            }
        } else {
            neighbors.push(Neighbor {
                thought_id: other_id,
                relation,
            });
        }
    }
    neighbors.sort_by_key(|neighbor| neighbor.thought_id.0);
    neighbors
}

/// Number of links touching a thought.
pub fn degree(links: &[Link], id: ThoughtId) -> usize {
    links
        .iter()
        .filter(|link| link.source == id || link.target == id)
        .count()
}

/// Pick the default focused thought: highest degree, then highest id
/// (newest inserted) as a deterministic tie-breaker.
pub fn choose_initial_focus(thoughts: &[Thought], links: &[Link]) -> Option<ThoughtId> {
    thoughts
        .iter()
        .max_by_key(|thought| (degree(links, thought.id), thought.id.0))
        .map(|thought| thought.id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(id: i64, source: i64, target: i64, kind: LinkKind) -> Link {
        Link {
            id: crate::LinkId(id),
            source: ThoughtId(source),
            target: ThoughtId(target),
            kind,
            label: None,
            color: None,
            created_at: 0,
        }
    }

    #[test]
    fn classifies_parents_children_and_parallel_jumps() {
        // Language(1) -> English(2) -> Vocabulary(4) -> apple(6);
        // Vocabulary(4) —jump— 語彙(5).
        let links = vec![
            link(1, 1, 2, LinkKind::Child),
            link(2, 2, 4, LinkKind::Child),
            link(3, 4, 6, LinkKind::Child),
            link(4, 4, 5, LinkKind::Jump),
        ];
        let neighbors = neighbors(&links, ThoughtId(4));
        assert_eq!(
            neighbors,
            vec![
                Neighbor {
                    thought_id: ThoughtId(2),
                    relation: Relation::Parent
                },
                Neighbor {
                    thought_id: ThoughtId(5),
                    relation: Relation::Jump
                },
                Neighbor {
                    thought_id: ThoughtId(6),
                    relation: Relation::Child
                },
            ]
        );
    }

    #[test]
    fn hierarchy_wins_over_jump_for_same_neighbor() {
        let links = vec![
            link(1, 1, 2, LinkKind::Jump),
            link(2, 1, 2, LinkKind::Child),
        ];
        assert_eq!(
            neighbors(&links, ThoughtId(1)),
            vec![Neighbor {
                thought_id: ThoughtId(2),
                relation: Relation::Child
            }]
        );
    }

    #[test]
    fn initial_focus_is_highest_degree_then_newest() {
        let thoughts = vec![
            Thought {
                id: ThoughtId(1),
                title: "A".into(),
                note_markdown: String::new(),
                thought_type: None,
                tags: vec![],
                created_at: 0,
                updated_at: 0,
            },
            Thought {
                id: ThoughtId(2),
                title: "B".into(),
                note_markdown: String::new(),
                thought_type: None,
                tags: vec![],
                created_at: 0,
                updated_at: 0,
            },
            Thought {
                id: ThoughtId(3),
                title: "C".into(),
                note_markdown: String::new(),
                thought_type: None,
                tags: vec![],
                created_at: 0,
                updated_at: 0,
            },
        ];
        let links = vec![
            link(1, 1, 2, LinkKind::Jump),
            link(2, 2, 3, LinkKind::Child),
        ];
        assert_eq!(choose_initial_focus(&thoughts, &links), Some(ThoughtId(2)));
        assert_eq!(degree(&links, ThoughtId(1)), 1);
        assert_eq!(degree(&links, ThoughtId(2)), 2);
    }
}
