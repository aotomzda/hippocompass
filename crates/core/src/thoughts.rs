//! Pure thought validation and update rules.
//!
//! No I/O, clock, or database access lives here; shell adapters pass in ids and
//! timestamps.

use std::fmt;

use crate::{NewThought, Thought, ThoughtId, UpdateThought};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ThoughtInputError {
    EmptyTitle,
}

impl fmt::Display for ThoughtInputError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ThoughtInputError::EmptyTitle => formatter.write_str("title must not be empty"),
        }
    }
}

impl std::error::Error for ThoughtInputError {}

/// Trim, sort, and deduplicate tags, dropping empty entries.
pub fn normalize_tags(tags: Vec<String>) -> Vec<String> {
    let mut tags: Vec<String> = tags
        .into_iter()
        .map(|tag| tag.trim().to_owned())
        .filter(|tag| !tag.is_empty())
        .collect();
    tags.sort();
    tags.dedup();
    tags
}

/// Validate a new thought and build the domain value. `id` is the row id the
/// shell will assign; pass `ThoughtId(0)` before inserting if needed.
pub fn new_thought(
    id: ThoughtId,
    input: NewThought,
    now: i64,
) -> Result<Thought, ThoughtInputError> {
    let title = input.title.trim();
    if title.is_empty() {
        return Err(ThoughtInputError::EmptyTitle);
    }
    Ok(Thought {
        id,
        title: title.to_owned(),
        note_markdown: input.note_markdown,
        thought_type: input.thought_type,
        tags: normalize_tags(input.tags),
        created_at: now,
        updated_at: now,
    })
}

/// Apply a partial update to an existing thought without side effects.
pub fn apply_update(
    existing: &Thought,
    patch: UpdateThought,
    now: i64,
) -> Result<Thought, ThoughtInputError> {
    let mut next = existing.clone();
    if let Some(title) = patch.title {
        let title = title.trim();
        if title.is_empty() {
            return Err(ThoughtInputError::EmptyTitle);
        }
        next.title = title.to_owned();
    }
    if let Some(note_markdown) = patch.note_markdown {
        next.note_markdown = note_markdown;
    }
    if let Some(thought_type) = patch.thought_type {
        next.thought_type = Some(thought_type);
    }
    if let Some(tags) = patch.tags {
        next.tags = normalize_tags(tags);
    }
    next.updated_at = now;
    Ok(next)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_are_trimmed_sorted_and_deduplicated() {
        let tags = normalize_tags(vec![
            " memory ".into(),
            "neuroscience".into(),
            "memory".into(),
            "   ".into(),
        ]);
        assert_eq!(tags, vec!["memory".to_owned(), "neuroscience".to_owned()]);
    }

    #[test]
    fn new_thought_trims_title_and_rejects_blank() {
        let input = NewThought {
            title: "  Hippocompass  ".into(),
            note_markdown: "Capture, connect, remember.".into(),
            thought_type: Some("concept".into()),
            tags: vec![" memory ".into(), "memory".into()],
        };
        let thought = new_thought(ThoughtId(4), input.clone(), 100).unwrap();
        assert_eq!(thought.id, ThoughtId(4));
        assert_eq!(thought.title, "Hippocompass");
        assert_eq!(thought.tags, vec!["memory".to_owned()]);
        assert_eq!(thought.created_at, 100);
        assert_eq!(thought.updated_at, 100);

        let blank = NewThought {
            title: "   ".into(),
            ..input
        };
        assert_eq!(
            new_thought(ThoughtId(0), blank, 100),
            Err(ThoughtInputError::EmptyTitle)
        );
    }

    #[test]
    fn update_only_touches_provided_fields() {
        let existing = Thought {
            id: ThoughtId(1),
            title: "Language".into(),
            note_markdown: "old note".into(),
            thought_type: Some("category".into()),
            tags: vec!["language".into()],
            created_at: 10,
            updated_at: 10,
        };
        let updated = apply_update(
            &existing,
            UpdateThought {
                title: Some("  Languages  ".into()),
                tags: Some(vec!["lang".into(), " language ".into()]),
                ..UpdateThought::default()
            },
            42,
        )
        .unwrap();
        assert_eq!(updated.title, "Languages");
        assert_eq!(updated.note_markdown, "old note");
        assert_eq!(updated.thought_type.as_deref(), Some("category"));
        assert_eq!(updated.tags, vec!["lang".to_owned(), "language".to_owned()]);
        assert_eq!(updated.created_at, 10);
        assert_eq!(updated.updated_at, 42);

        let rejected = apply_update(
            &existing,
            UpdateThought {
                title: Some(" ".into()),
                ..UpdateThought::default()
            },
            42,
        );
        assert_eq!(rejected, Err(ThoughtInputError::EmptyTitle));
    }
}
