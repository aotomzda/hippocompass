//! Pure graph mutation rules and action-card construction.

use std::fmt;

use hippocompass_core::{ChatEvent, Link, LinkKind, NewLink, Thought, ThoughtId, UndoRequest};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkInputError {
    SameThought,
    MissingEndpoint,
}

impl fmt::Display for LinkInputError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LinkInputError::SameThought => {
                formatter.write_str("a link must connect two different thoughts")
            }
            LinkInputError::MissingEndpoint => {
                formatter.write_str("source and target thoughts must exist")
            }
        }
    }
}

impl std::error::Error for LinkInputError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedLink {
    pub source_id: ThoughtId,
    pub target_id: ThoughtId,
    pub kind: LinkKind,
    pub label: Option<String>,
    pub color: Option<String>,
}

/// Validate a new link given whether both endpoint thoughts exist.
pub fn validate_new_link(
    input: NewLink,
    source_exists: bool,
    target_exists: bool,
) -> Result<ValidatedLink, LinkInputError> {
    if input.source_id == input.target_id {
        return Err(LinkInputError::SameThought);
    }
    if !source_exists || !target_exists {
        return Err(LinkInputError::MissingEndpoint);
    }
    Ok(ValidatedLink {
        source_id: input.source_id,
        target_id: input.target_id,
        kind: input.kind,
        label: input.label,
        color: input.color,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UndoAction {
    DeleteThought(i64),
    DeleteLink(i64),
}

/// Decode an undo request into the concrete deletion it represents.
pub fn parse_undo(request: UndoRequest) -> Result<UndoAction, String> {
    match request.kind.as_str() {
        "create_thought" => Ok(UndoAction::DeleteThought(request.id)),
        "create_link" => Ok(UndoAction::DeleteLink(request.id)),
        other => Err(format!("cannot undo action kind `{other}`")),
    }
}

/// Inline action card emitted when the agent creates a thought.
pub fn action_card_for_thought(thought: &Thought) -> ChatEvent {
    ChatEvent::ActionCard {
        kind: "create_thought".to_owned(),
        id: thought.id.0,
        title: format!("Created thought “{}”", thought.title),
        detail: thought.thought_type.clone(),
    }
}

/// Inline action card emitted when the agent creates a link.
pub fn action_card_for_link(link: &Link, source_title: &str, target_title: &str) -> ChatEvent {
    let relation = match link.kind {
        LinkKind::Child => "child",
        LinkKind::Jump => "jump",
    };
    ChatEvent::ActionCard {
        kind: "create_link".to_owned(),
        id: link.id.0,
        title: format!("Linked {source_title} → {target_title}"),
        detail: Some(match &link.label {
            Some(label) => format!("{relation} · {label}"),
            None => relation.to_owned(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn new_link(source: i64, target: i64, kind: LinkKind) -> NewLink {
        NewLink {
            source_id: ThoughtId(source),
            target_id: ThoughtId(target),
            kind,
            label: None,
            color: None,
        }
    }

    #[test]
    fn link_validation_rules() {
        assert_eq!(
            validate_new_link(new_link(1, 1, LinkKind::Child), true, true),
            Err(LinkInputError::SameThought)
        );
        assert_eq!(
            validate_new_link(new_link(1, 2, LinkKind::Child), true, false),
            Err(LinkInputError::MissingEndpoint)
        );
        let valid = validate_new_link(
            NewLink {
                label: Some("same meaning".into()),
                ..new_link(1, 2, LinkKind::Jump)
            },
            true,
            true,
        )
        .unwrap();
        assert_eq!(valid.kind, LinkKind::Jump);
        assert_eq!(valid.label.as_deref(), Some("same meaning"));
    }

    #[test]
    fn undo_requests_map_to_deletions() {
        assert_eq!(
            parse_undo(UndoRequest {
                kind: "create_thought".into(),
                id: 7
            }),
            Ok(UndoAction::DeleteThought(7))
        );
        assert_eq!(
            parse_undo(UndoRequest {
                kind: "create_link".into(),
                id: 9
            }),
            Ok(UndoAction::DeleteLink(9))
        );
        assert!(
            parse_undo(UndoRequest {
                kind: "other".into(),
                id: 1
            })
            .is_err()
        );
    }

    #[test]
    fn action_cards_describe_mutations() {
        let thought = Thought {
            id: ThoughtId(8),
            title: "river".into(),
            note_markdown: String::new(),
            thought_type: Some("word".into()),
            tags: vec![],
            created_at: 0,
            updated_at: 0,
        };
        assert_eq!(
            action_card_for_thought(&thought),
            ChatEvent::ActionCard {
                kind: "create_thought".into(),
                id: 8,
                title: "Created thought “river”".into(),
                detail: Some("word".into()),
            }
        );
        let link = Link {
            id: hippocompass_core::LinkId(9),
            source: ThoughtId(1),
            target: ThoughtId(2),
            kind: LinkKind::Jump,
            label: Some("same meaning".into()),
            color: None,
            created_at: 0,
        };
        assert_eq!(
            action_card_for_link(&link, "apple", "りんご"),
            ChatEvent::ActionCard {
                kind: "create_link".into(),
                id: 9,
                title: "Linked apple → りんご".into(),
                detail: Some("jump · same meaning".into()),
            }
        );
    }
}
