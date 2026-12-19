//! Shared domain types and API DTOs for Hippocompass.
//!
//! Hippocompass is a personal "capture, connect, remember" app: a TheBrain-style
//! associative knowledge graph (thoughts + links) with Anki-style spaced
//! repetition (cards + FSRS + saved-filter decks) layered on top.
//!
//! This crate stays dependency-light so both the Rune client and the local
//! server can share the same model types.

use serde::{Deserialize, Serialize};

pub mod graph;
pub mod thoughts;
pub mod voice;

pub use graph::{Neighbor, Relation, choose_initial_focus, degree, neighbors};
pub use thoughts::{ThoughtInputError, apply_update, new_thought, normalize_tags};
pub use voice::{DEFAULT_SPEECH_VOICE, preview_version};
pub use voice::{
    MAX_VOICE_ID_CHARS, PREVIEW_TEXT, VoiceCatalog, VoiceIdError, VoiceOption, build_voice_catalog,
    normalize_voice_id, voice_option,
};

pub const APP_NAME: &str = "Hippocompass";
pub const APP_SLUG: &str = "hippocompass";

/// EmbeddingGemma's native output dimension (MRL truncation to other sizes is
/// possible; v1 stores full 768-dimensional vectors).
pub const EMBEDDING_DIM: usize = 768;

/// Row identifier used by the local SQLite store.
pub type Id = i64;

macro_rules! id_newtype {
    ($name:ident) => {
        #[derive(
            Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
        )]
        #[serde(transparent)]
        pub struct $name(pub Id);

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                self.0.fmt(f)
            }
        }
    };
}

id_newtype!(ThoughtId);
id_newtype!(LinkId);
id_newtype!(TemplateId);
id_newtype!(CardId);
id_newtype!(FilterId);

/// A single idea/node in the knowledge graph.
///
/// Thoughts are primary: notes, attachments, links, and cards all hang off a
/// thought. `note_markdown` holds the thought's Markdown note.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Thought {
    pub id: ThoughtId,
    pub title: String,
    #[serde(default)]
    pub note_markdown: String,
    #[serde(default)]
    pub thought_type: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    /// Unix timestamp (seconds).
    pub created_at: i64,
    /// Unix timestamp (seconds).
    pub updated_at: i64,
}

/// Request body for creating a thought.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewThought {
    pub title: String,
    #[serde(default)]
    pub note_markdown: String,
    #[serde(default)]
    pub thought_type: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
}

/// How two thoughts are connected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkKind {
    /// `source` is a parent of `target` (TheBrain-style child link).
    /// Parents of a thought are derived from incoming `Child` links.
    Child,
    /// Associative jump between thoughts, with no hierarchy implied.
    Jump,
}

/// A directed, optionally labeled connection between two thoughts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Link {
    pub id: LinkId,
    pub source: ThoughtId,
    pub target: ThoughtId,
    pub kind: LinkKind,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub color: Option<String>,
    pub created_at: i64,
}

/// Request body for creating a link between two thoughts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewLink {
    pub source_id: ThoughtId,
    pub target_id: ThoughtId,
    pub kind: LinkKind,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub color: Option<String>,
}

/// Partial update for a thought. Omitted fields stay unchanged.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateThought {
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub note_markdown: Option<String>,
    #[serde(default)]
    pub thought_type: Option<String>,
    #[serde(default)]
    pub tags: Option<Vec<String>>,
}

/// Full graph snapshot used by the Plex and brain tools.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GraphResponse {
    pub thoughts: Vec<Thought>,
    pub links: Vec<Link>,
}

/// A file attached to a thought (media lives in the data directory).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attachment {
    pub id: Id,
    pub thought_id: ThoughtId,
    pub file_name: String,
    #[serde(default)]
    pub mime_type: Option<String>,
    pub byte_size: i64,
    pub created_at: i64,
}

/// Card types planned for v1. Image occlusion is intentionally later.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CardKind {
    Basic,
    Reversed,
    Cloze,
    TypeIn,
    Audio,
}

/// A reusable card template. `script_source` is a confined Psychoscript program.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CardTemplate {
    pub id: TemplateId,
    pub name: String,
    pub kind: CardKind,
    pub script_source: String,
    pub created_at: i64,
    pub updated_at: i64,
}

/// A promoted thought/span ready for spaced-repetition review.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Card {
    pub id: CardId,
    pub thought_id: ThoughtId,
    pub template_id: TemplateId,
    pub kind: CardKind,
    pub front: String,
    pub back: String,
    pub created_at: i64,
    pub updated_at: i64,
}

/// Four-button FSRS grade.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rating {
    Again,
    Hard,
    Good,
    Easy,
}

/// Learning phase of a card's memory state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemoryState {
    New,
    Learning,
    Review,
    Relearning,
}

/// FSRS state for one card (one global scheduler state per card; saved-filter
/// decks are views/queues over the same cards).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReviewState {
    pub card_id: CardId,
    pub memory_state: MemoryState,
    /// Unix timestamp (seconds) when the card is next due.
    pub due_at: i64,
    pub stability: f32,
    pub difficulty: f32,
    pub reps: u32,
    pub lapses: u32,
    pub last_review_at: Option<i64>,
}

/// Append-only record of a review. Hands-free reviews may also store the
/// transcribed answer and the embedding similarity that suggested a grade.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReviewLog {
    pub id: Id,
    pub card_id: CardId,
    pub rating: Rating,
    pub reviewed_at: i64,
    #[serde(default)]
    pub answer_transcript: Option<String>,
    #[serde(default)]
    pub similarity: Option<f32>,
    pub scheduled_days: f32,
    pub elapsed_days: f32,
}

/// An Anki-style deck expressed as a saved filter over thoughts/cards with
/// per-day new and review limits.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedFilter {
    pub id: FilterId,
    pub name: String,
    /// Filter expression; syntax is defined with the queue builder.
    pub query: String,
    pub daily_new_limit: u32,
    pub daily_review_limit: u32,
    pub created_at: i64,
    pub updated_at: i64,
}

/// Domain events appended to the event journal and streamed to clients.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "payload", rename_all = "snake_case")]
pub enum DomainEvent {
    ThoughtCreated(Thought),
    ThoughtUpdated(Thought),
    ThoughtDeleted { id: ThoughtId },
    LinkCreated(Link),
    LinkDeleted { id: LinkId },
    CardCreated(Card),
    ReviewRecorded(ReviewLog),
}

impl DomainEvent {
    /// Stable event kind stored in the `events.kind` column.
    pub fn kind(&self) -> &'static str {
        match self {
            DomainEvent::ThoughtCreated(_) => "thought_created",
            DomainEvent::ThoughtUpdated(_) => "thought_updated",
            DomainEvent::ThoughtDeleted { .. } => "thought_deleted",
            DomainEvent::LinkCreated(_) => "link_created",
            DomainEvent::LinkDeleted { .. } => "link_deleted",
            DomainEvent::CardCreated(_) => "card_created",
            DomainEvent::ReviewRecorded(_) => "review_recorded",
        }
    }
}

/// Events streamed from the Hippocompass server's chat proxy to clients.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum ChatEvent {
    User {
        text: String,
    },
    TurnStarted {
        message_id: String,
    },
    TextDelta {
        message_id: String,
        delta: String,
    },
    ReasoningDelta {
        message_id: String,
        delta: String,
    },
    ToolStarted {
        call_id: String,
        name: String,
        input: serde_json::Value,
    },
    ToolFinished {
        call_id: String,
        name: Option<String>,
        ok: bool,
        summary: Option<String>,
    },
    /// An inline action card for a mutation performed by the agent.
    ActionCard {
        kind: String,
        id: i64,
        title: String,
        detail: Option<String>,
    },
    TurnFinished {
        outcome: String,
    },
    Error {
        message: String,
    },
}

/// One message in a conversation thread (as returned by history).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatHistoryMessage {
    pub id: String,
    pub role: String,
    pub text: String,
}

/// Request body for `POST /api/chat`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatRequest {
    pub text: String,
}

/// Response body for `POST /api/voice/transcribe`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TranscriptResponse {
    pub text: String,
}

/// Request body for `POST /api/undo`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UndoRequest {
    pub kind: String,
    pub id: i64,
}

/// Response body for `GET /health`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HealthResponse {
    pub status: String,
    pub service: String,
    pub version: String,
    pub sqlite_version: String,
    pub sqlite_vec_version: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thought_roundtrips_through_json() {
        let thought = Thought {
            id: ThoughtId(7),
            title: "Hippocampus".into(),
            note_markdown: "A seahorse-shaped structure in the brain.".into(),
            thought_type: Some("concept".into()),
            tags: vec!["neuroscience".into(), "memory".into()],
            created_at: 1_700_000_000,
            updated_at: 1_700_000_100,
        };
        let json = serde_json::to_string(&thought).unwrap();
        let parsed: Thought = serde_json::from_str(&json).unwrap();
        assert_eq!(thought, parsed);
        // IDs are transparent over i64.
        assert_eq!(serde_json::to_string(&ThoughtId(7)).unwrap(), "7");
    }

    #[test]
    fn link_kind_serializes_to_snake_case() {
        assert_eq!(
            serde_json::to_string(&LinkKind::Child).unwrap(),
            "\"child\""
        );
        assert_eq!(serde_json::to_string(&LinkKind::Jump).unwrap(), "\"jump\"");
    }
}
