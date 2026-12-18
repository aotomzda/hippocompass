//! Pure chat presentation rules.
//!
//! Geometry and display decisions for the conversation transcript live here;
//! the imperative view shell renders them, delegating every Markdown string to
//! `rune-kit`'s reusable `Markdown` component (the same renderer OpenCode uses)
//! instead of implementing Markdown in this repo.

use crate::core::state::{Message, MicState, Role};

/// Readable maximum width of the centered transcript/composer column.
pub const TRANSCRIPT_MAX_WIDTH: f32 = 780.0;
/// Horizontal breathing room at the transcript/composer edges.
pub const TRANSCRIPT_PADDING: f32 = 16.0;
/// A user bubble may use at most this fraction of the column width.
pub const BUBBLE_WIDTH_FRACTION: f32 = 0.82;

/// How a message role is presented (OpenCode-style: the user gets a compact
/// right-aligned bubble; assistant replies sit directly on the canvas without
/// a name label).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageFormat {
    UserBubble,
    AssistantPlain,
}

pub fn message_format(role: Role) -> MessageFormat {
    match role {
        Role::User => MessageFormat::UserBubble,
        Role::Assistant => MessageFormat::AssistantPlain,
    }
}

/// Width of the centered transcript/composer column for a chat pane.
pub fn column_width(panel_w: f32) -> f32 {
    if !panel_w.is_finite() {
        return 0.0;
    }
    (panel_w - 2.0 * TRANSCRIPT_PADDING).clamp(0.0, TRANSCRIPT_MAX_WIDTH)
}

/// Maximum width of a user bubble inside the column.
pub fn bubble_max_width(column_w: f32) -> f32 {
    if !column_w.is_finite() {
        return 0.0;
    }
    (column_w * BUBBLE_WIDTH_FRACTION).max(0.0)
}

/// Text the assistant message should render (`None` hides an empty, settled
/// message; a streaming message with no tokens yet shows an ellipsis).
pub fn assistant_text(message: &Message) -> Option<&str> {
    if message.text.is_empty() {
        message.streaming.then_some("…")
    } else {
        Some(&message.text)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HintTone {
    Faint,
    Accent,
    Dim,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ComposerHint {
    pub text: &'static str,
    pub tone: HintTone,
}

/// Voice guidance shown under the composer, keyed by microphone state.
pub fn composer_hint(mic: MicState) -> ComposerHint {
    match mic {
        MicState::Idle => ComposerHint {
            text: "Mic records a voice clip; click again to stop. The transcript lands here — Send stays separate.",
            tone: HintTone::Faint,
        },
        MicState::Recording => ComposerHint {
            text: "Recording… click the mic to stop and transcribe.",
            tone: HintTone::Accent,
        },
        MicState::Transcribing => ComposerHint {
            text: "Transcribing with Voxtype…",
            tone: HintTone::Dim,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_and_assistant_formats_match_opencode_roles() {
        assert_eq!(message_format(Role::User), MessageFormat::UserBubble);
        assert_eq!(
            message_format(Role::Assistant),
            MessageFormat::AssistantPlain
        );
    }

    #[test]
    fn column_is_bounded_and_centered_geometry_is_safe() {
        assert_eq!(column_width(1000.0), TRANSCRIPT_MAX_WIDTH);
        assert_eq!(column_width(500.0), 468.0);
        assert_eq!(column_width(20.0), 0.0);
        assert_eq!(column_width(f32::NAN), 0.0);
        assert_eq!(bubble_max_width(500.0), 410.0);
        assert_eq!(bubble_max_width(f32::INFINITY), 0.0);
    }

    #[test]
    fn empty_assistant_messages_hide_or_show_streaming_placeholder() {
        let base = Message {
            id: "m".into(),
            role: Role::Assistant,
            text: String::new(),
            streaming: false,
        };
        assert_eq!(assistant_text(&base), None);
        let streaming = Message {
            streaming: true,
            ..base.clone()
        };
        assert_eq!(assistant_text(&streaming), Some("…"));
        let filled = Message {
            text: "Hello".into(),
            ..streaming
        };
        assert_eq!(assistant_text(&filled), Some("Hello"));
    }

    #[test]
    fn composer_hint_tracks_mic_state() {
        assert_eq!(composer_hint(MicState::Idle).tone, HintTone::Faint);
        assert_eq!(composer_hint(MicState::Recording).tone, HintTone::Accent);
        assert_eq!(composer_hint(MicState::Transcribing).tone, HintTone::Dim);
        assert!(
            composer_hint(MicState::Recording)
                .text
                .contains("Recording")
        );
    }
}
