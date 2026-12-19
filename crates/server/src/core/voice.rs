//! Pure parsing of Voxtype CLI output and speech synthesis request rules.

use hippocompass_core::voice::{
    DEFAULT_SPEECH_VOICE, PREVIEW_TEXT, VoiceIdError, normalize_voice_id,
};
use thiserror::Error;

/// Maximum number of Unicode characters accepted for a read-aloud request.
pub const SPEECH_MAX_CHARS: usize = 4000;

/// Default Kokoro voice for read-aloud: British female `bf_emma` (`en-gb`).
pub const SPEECH_VOICE: &str = DEFAULT_SPEECH_VOICE;

/// Why a read-aloud text input was rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum SpeechInputError {
    #[error("speech text is empty")]
    Empty,
    #[error("speech text is too long (max 4000 characters)")]
    TooLong,
}

/// Validate and normalize read-aloud text: trim surrounding whitespace, reject
/// empty input, and cap the length at [`SPEECH_MAX_CHARS`] Unicode characters.
pub fn speech_input(text: &str) -> Result<&str, SpeechInputError> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err(SpeechInputError::Empty);
    }
    if trimmed.chars().count() > SPEECH_MAX_CHARS {
        return Err(SpeechInputError::TooLong);
    }
    Ok(trimmed)
}

/// Validate a requested Kokoro voice id and map syntax errors to the
/// client-facing `400 Bad Request` message.
pub fn validate_voice_id(raw: &str) -> Result<&str, String> {
    normalize_voice_id(raw).map_err(|error: VoiceIdError| format!("invalid voice id: {error}"))
}

/// Client-facing `400 Bad Request` message for a syntactically valid voice id
/// that Kokoro does not have loaded.
pub fn unknown_voice_message(voice: &str) -> String {
    format!("unknown voice: \"{voice}\"")
}

/// Build the OpenAI-compatible Kokoro speech request body for validated input
/// and a chosen voice id.
pub fn speech_request_body(input: &str, voice: &str) -> serde_json::Value {
    serde_json::json!({
        "model": "kokoro",
        "input": input,
        "voice": voice,
        "response_format": "wav",
    })
}

/// Build the Kokoro speech request body for a voice preview: the same shape as
/// [`speech_request_body`] with the fixed [`PREVIEW_TEXT`] phrase.
pub fn preview_request(voice: &str) -> serde_json::Value {
    speech_request_body(PREVIEW_TEXT, voice)
}

/// Extract the transcript from `voxtype transcribe` stdout, dropping status
/// lines. Silence / no speech returns an empty transcript.
pub fn parse_voxtype_output(stdout: &str) -> String {
    let mut text_lines = Vec::new();
    for line in stdout.lines() {
        let line = line.trim_end();
        if line.trim().is_empty() {
            continue;
        }
        let trimmed = line.trim_start();
        if trimmed.starts_with("Loading audio file:")
            || trimmed.starts_with("Audio format:")
            || trimmed.starts_with("Resampling from")
            || trimmed.starts_with("Processing ")
            || trimmed.starts_with("VAD backend:")
            || trimmed.starts_with("VAD:")
            || trimmed.starts_with("VAD warning:")
        {
            continue;
        }
        if trimmed == "No speech detected, skipping transcription." {
            return String::new();
        }
        text_lines.push(line.to_owned());
    }
    text_lines.join("\n").trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_voxtype_status_and_transcript() {
        let out = "Loading audio file: \"/tmp/a.wav\"\nAudio format: 16000 Hz, 1 channel(s), Int\nProcessing 16000 samples (1.00s)...\nVAD backend: Whisper\nVAD: 0.80s speech (80.0% of audio)\n\nHello from Hippocompass.\n";
        assert_eq!(parse_voxtype_output(out), "Hello from Hippocompass.");
        assert_eq!(
            parse_voxtype_output(
                "Loading audio file: \"x\"\nNo speech detected, skipping transcription.\n"
            ),
            ""
        );
    }

    #[test]
    fn speech_input_rejects_empty_and_whitespace() {
        assert_eq!(speech_input(""), Err(SpeechInputError::Empty));
        assert_eq!(speech_input("   \n\t "), Err(SpeechInputError::Empty));
        assert_eq!(SpeechInputError::Empty.to_string(), "speech text is empty");
    }

    #[test]
    fn speech_input_trims_surrounding_whitespace() {
        assert_eq!(
            speech_input("  \n Hippocompass ready.\t "),
            Ok("Hippocompass ready.")
        );
    }

    #[test]
    fn speech_input_enforces_character_limit_at_boundary() {
        let at_limit = "a".repeat(SPEECH_MAX_CHARS);
        assert_eq!(speech_input(&at_limit), Ok(at_limit.as_str()));

        let over_limit = "a".repeat(SPEECH_MAX_CHARS + 1);
        assert_eq!(speech_input(&over_limit), Err(SpeechInputError::TooLong));
        assert_eq!(
            SpeechInputError::TooLong.to_string(),
            "speech text is too long (max 4000 characters)"
        );

        // Trimmed whitespace does not count toward the limit.
        let padded = format!("  {at_limit}  ");
        assert_eq!(speech_input(&padded), Ok(at_limit.as_str()));
    }

    #[test]
    fn speech_input_counts_multibyte_characters_not_bytes() {
        let multibyte = "é".repeat(SPEECH_MAX_CHARS);
        assert!(multibyte.len() > SPEECH_MAX_CHARS);
        assert_eq!(speech_input(&multibyte), Ok(multibyte.as_str()));

        let emoji = "🎉".repeat(SPEECH_MAX_CHARS);
        assert_eq!(speech_input(&emoji), Ok(emoji.as_str()));

        let too_many = "🎉".repeat(SPEECH_MAX_CHARS + 1);
        assert_eq!(speech_input(&too_many), Err(SpeechInputError::TooLong));
    }

    #[test]
    fn speech_request_body_has_exact_openai_kokoro_fields() {
        assert_eq!(SPEECH_VOICE, "bf_emma");
        assert_eq!(SPEECH_VOICE, DEFAULT_SPEECH_VOICE);
        assert_eq!(
            speech_request_body("Hippocompass ready.", SPEECH_VOICE),
            serde_json::json!({
                "model": "kokoro",
                "input": "Hippocompass ready.",
                "voice": "bf_emma",
                "response_format": "wav",
            })
        );
    }

    #[test]
    fn speech_request_body_uses_custom_voice_and_exact_four_fields() {
        let body = speech_request_body("Hello", "am_michael");
        assert_eq!(
            body,
            serde_json::json!({
                "model": "kokoro",
                "input": "Hello",
                "voice": "am_michael",
                "response_format": "wav",
            })
        );
        assert_eq!(body.as_object().unwrap().len(), 4);
    }

    #[test]
    fn preview_request_uses_fixed_phrase_and_voice() {
        assert_eq!(
            preview_request("am_michael"),
            serde_json::json!({
                "model": "kokoro",
                "input": "Hi! This is how I sound when reading your replies aloud.",
                "voice": "am_michael",
                "response_format": "wav",
            })
        );
        assert_eq!(preview_request("bf_emma")["input"], PREVIEW_TEXT);
        assert_eq!(preview_request("bf_emma").as_object().unwrap().len(), 4);
    }

    #[test]
    fn validate_voice_id_maps_errors_to_client_messages() {
        assert_eq!(validate_voice_id("  bf_emma  "), Ok("bf_emma"));
        assert_eq!(
            validate_voice_id(""),
            Err("invalid voice id: voice id is empty".to_owned())
        );
        assert_eq!(
            validate_voice_id("BF_emma"),
            Err("invalid voice id: voice id contains invalid characters".to_owned())
        );
        assert_eq!(
            validate_voice_id(&"a".repeat(65)),
            Err("invalid voice id: voice id is too long (max 64 characters)".to_owned())
        );
        assert_eq!(
            unknown_voice_message("af_nobody"),
            "unknown voice: \"af_nobody\""
        );
    }
}
