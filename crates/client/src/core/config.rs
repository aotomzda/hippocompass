//! Pure device-side app config: schema, parsing/validation, and
//! read-modify-write updates that preserve unknown/future keys.
//!
//! The config file lives at `$XDG_CONFIG_HOME/hippocompass/config.json`
//! (default `~/.config/hippocompass/config.json`, env override
//! `HIPPOCOMPASS_CONFIG`). Only the shell touches the filesystem; this module
//! is pure and unit tested.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Pretty-printed default config template (2-space indent, trailing newline).
pub const DEFAULT_CONFIG_JSON: &str = "{\n  \"speech\": {\n    \"voice\": \"bf_emma\"\n  }\n}\n";

/// Errors returned while reading or updating the app config.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigError {
    InvalidJson(String),
    RootNotObject,
    SpeechNotObject,
    VoiceNotString,
    InvalidVoice(String),
    Io(String),
}

impl std::fmt::Display for ConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ConfigError::InvalidJson(message) => write!(f, "invalid JSON: {message}"),
            ConfigError::RootNotObject => write!(f, "config root must be a JSON object"),
            ConfigError::SpeechNotObject => write!(f, "\"speech\" must be a JSON object"),
            ConfigError::VoiceNotString => write!(f, "\"speech.voice\" must be a string or null"),
            ConfigError::InvalidVoice(voice) => write!(f, "invalid voice id: {voice:?}"),
            ConfigError::Io(message) => write!(f, "{message}"),
        }
    }
}

impl std::error::Error for ConfigError {}

/// Device-side app config. Unknown keys are ignored on read and preserved by
/// [`with_speech_voice`].
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AppConfig {
    #[serde(default)]
    pub speech: SpeechConfig,
}

/// Speech preferences.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SpeechConfig {
    #[serde(default)]
    pub voice: Option<String>,
}

/// Parse and validate config JSON.
///
/// - root must be an object;
/// - `speech` may be missing (defaults) but when present must be an object;
/// - `speech.voice` may be missing, `null`, or a string (any other type is an
///   error);
/// - unknown keys are ignored.
pub fn from_json(text: &str) -> Result<AppConfig, ConfigError> {
    let value: Value =
        serde_json::from_str(text).map_err(|error| ConfigError::InvalidJson(error.to_string()))?;
    let root = value.as_object().ok_or(ConfigError::RootNotObject)?;
    let Some(speech_value) = root.get("speech") else {
        return Ok(AppConfig::default());
    };
    let speech = speech_value
        .as_object()
        .ok_or(ConfigError::SpeechNotObject)?;
    let voice = match speech.get("voice") {
        None | Some(Value::Null) => None,
        Some(Value::String(voice)) => Some(voice.clone()),
        Some(_) => return Err(ConfigError::VoiceNotString),
    };
    Ok(AppConfig {
        speech: SpeechConfig { voice },
    })
}

/// Return the configured speech voice when it is a non-empty, trimmed string.
///
/// Syntactic voice-id validation happens in the shell via the shared
/// `normalize_voice_id`; this helper only trims/filters blanks.
pub fn effective_speech_voice(config: &AppConfig) -> Option<&str> {
    config
        .speech
        .voice
        .as_deref()
        .map(str::trim)
        .filter(|voice| !voice.is_empty())
}

/// Return a new config JSON document with `speech.voice` set to `voice`.
///
/// Unknown top-level and nested keys are preserved. A missing `speech` object
/// is created; a non-object root or non-object `speech` is an error. Output is
/// pretty-printed with 2-space indentation and a trailing newline. Object key
/// order follows `serde_json`'s map: input order is preserved when its
/// `preserve_order` feature is enabled, otherwise keys are sorted.
pub fn with_speech_voice(existing_json: &str, voice: &str) -> Result<String, ConfigError> {
    let mut value: Value = serde_json::from_str(existing_json)
        .map_err(|error| ConfigError::InvalidJson(error.to_string()))?;
    let root = value.as_object_mut().ok_or(ConfigError::RootNotObject)?;
    let speech_value = root
        .entry("speech".to_owned())
        .or_insert_with(|| Value::Object(serde_json::Map::new()));
    let speech = speech_value
        .as_object_mut()
        .ok_or(ConfigError::SpeechNotObject)?;
    // Refuse to repair a wrong-typed voice value: only absent, null, or string
    // values may be replaced (a non-string voice means the file is invalid).
    match speech.get("voice") {
        None | Some(Value::Null) | Some(Value::String(_)) => {}
        Some(_) => return Err(ConfigError::VoiceNotString),
    }
    speech.insert("voice".to_owned(), Value::String(voice.to_owned()));
    let mut out = serde_json::to_string_pretty(&value)
        .map_err(|error| ConfigError::InvalidJson(error.to_string()))?;
    out.push('\n');
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_template_is_pretty_two_space_with_newline() {
        assert_eq!(
            DEFAULT_CONFIG_JSON,
            "{\n  \"speech\": {\n    \"voice\": \"bf_emma\"\n  }\n}\n"
        );
        let built = with_speech_voice("{}", "bf_emma").unwrap();
        assert_eq!(built, DEFAULT_CONFIG_JSON);
        assert!(built.ends_with('\n'));
        assert!(!built.ends_with("\n\n"));
    }

    #[test]
    fn from_json_parses_template_and_defaults() {
        let config = from_json(DEFAULT_CONFIG_JSON).unwrap();
        assert_eq!(
            config,
            AppConfig {
                speech: SpeechConfig {
                    voice: Some("bf_emma".into())
                }
            }
        );
        assert_eq!(effective_speech_voice(&config), Some("bf_emma"));
    }

    #[test]
    fn from_json_accepts_empty_and_missing_sections() {
        assert_eq!(
            from_json("{}").unwrap(),
            AppConfig {
                speech: SpeechConfig { voice: None }
            }
        );
        assert_eq!(
            from_json("{\"speech\":{}}").unwrap(),
            AppConfig {
                speech: SpeechConfig { voice: None }
            }
        );
        assert_eq!(
            from_json("{\"speech\":{\"voice\":null}}").unwrap(),
            AppConfig {
                speech: SpeechConfig { voice: None }
            }
        );
        // Unknown keys are tolerated.
        let config = from_json(
            "{\"future\": {\"x\": 1}, \"speech\": {\"voice\": \"jf_alpha\", \"rate\": 2}}",
        )
        .unwrap();
        assert_eq!(config.speech.voice.as_deref(), Some("jf_alpha"));
    }

    #[test]
    fn from_json_rejects_invalid_json_and_wrong_shapes() {
        assert!(matches!(
            from_json("not json"),
            Err(ConfigError::InvalidJson(_))
        ));
        assert!(matches!(
            from_json("{\"speech\":"),
            Err(ConfigError::InvalidJson(_))
        ));
        for bad in ["[]", "\"x\"", "1", "null", "true"] {
            assert_eq!(from_json(bad), Err(ConfigError::RootNotObject), "{bad}");
        }
        for bad in [
            "{\"speech\": null}",
            "{\"speech\": []}",
            "{\"speech\": \"bf_emma\"}",
            "{\"speech\": 1}",
        ] {
            assert_eq!(from_json(bad), Err(ConfigError::SpeechNotObject), "{bad}");
        }
        for bad in [
            "{\"speech\": {\"voice\": 1}}",
            "{\"speech\": {\"voice\": true}}",
            "{\"speech\": {\"voice\": []}}",
            "{\"speech\": {\"voice\": {}}}",
        ] {
            assert_eq!(from_json(bad), Err(ConfigError::VoiceNotString), "{bad}");
        }
    }

    #[test]
    fn effective_speech_voice_trims_and_filters_blanks() {
        let voice = |value: Option<&str>| AppConfig {
            speech: SpeechConfig {
                voice: value.map(str::to_owned),
            },
        };
        assert_eq!(effective_speech_voice(&voice(None)), None);
        assert_eq!(effective_speech_voice(&voice(Some(""))), None);
        assert_eq!(effective_speech_voice(&voice(Some("   \t"))), None);
        assert_eq!(
            effective_speech_voice(&voice(Some("  bf_emma  "))),
            Some("bf_emma")
        );
    }

    #[test]
    fn with_speech_voice_preserves_unknown_top_level_and_nested_keys() {
        let existing = r#"{
  "theme": "dark",
  "speech": {
    "voice": "bf_emma",
    "speed": 1.25,
    "future": {"nested": [1, 2, 3]}
  },
  "other": {"keep": true}
}"#;
        let updated = with_speech_voice(existing, "jf_alpha").unwrap();
        let value: Value = serde_json::from_str(&updated).unwrap();
        assert_eq!(value["theme"], "dark");
        assert_eq!(value["other"]["keep"], true);
        assert_eq!(value["speech"]["voice"], "jf_alpha");
        assert_eq!(value["speech"]["speed"], 1.25);
        assert_eq!(value["speech"]["future"]["nested"][2], 3);
        assert!(updated.ends_with('\n'));
        // Re-parses as a valid AppConfig with the new voice.
        assert_eq!(
            from_json(&updated).unwrap().speech.voice.as_deref(),
            Some("jf_alpha")
        );
        // Pretty 2-space indentation. Object key order is not guaranteed:
        // `cargo test --workspace` can unify serde_json's `preserve_order`
        // feature (via other workspace packages), keeping input insertion order
        // instead of sorting keys, so `voice` may or may not have a trailing
        // comma depending on its position. Assert indentation without relying
        // on key order.
        assert!(updated.contains("\n  \"speech\": {"));
        assert!(
            updated
                .lines()
                .any(|line| line == "    \"voice\": \"jf_alpha\""
                    || line == "    \"voice\": \"jf_alpha\",")
        );
    }

    #[test]
    fn with_speech_voice_creates_missing_speech_and_is_idempotent() {
        let created = with_speech_voice("{\"theme\": \"dark\"}", "bf_emma").unwrap();
        let value: Value = serde_json::from_str(&created).unwrap();
        assert_eq!(value["theme"], "dark");
        assert_eq!(value["speech"]["voice"], "bf_emma");
        let again = with_speech_voice(&created, "bf_emma").unwrap();
        assert_eq!(created, again);
        let third = with_speech_voice(&again, "bf_emma").unwrap();
        assert_eq!(again, third);

        // Empty speech object gets the voice key.
        let empty = with_speech_voice("{\"speech\": {}}", "bf_emma").unwrap();
        assert_eq!(
            from_json(&empty).unwrap().speech.voice.as_deref(),
            Some("bf_emma")
        );
    }

    #[test]
    fn with_speech_voice_refuses_invalid_or_non_object_shapes() {
        assert!(matches!(
            with_speech_voice("nope", "bf_emma"),
            Err(ConfigError::InvalidJson(_))
        ));
        for bad in ["[]", "null", "1", "\"x\""] {
            assert_eq!(
                with_speech_voice(bad, "bf_emma"),
                Err(ConfigError::RootNotObject),
                "{bad}"
            );
        }
        for bad in [
            "{\"speech\": null}",
            "{\"speech\": []}",
            "{\"speech\": \"bf_emma\"}",
            "{\"speech\": 3}",
        ] {
            assert_eq!(
                with_speech_voice(bad, "bf_emma"),
                Err(ConfigError::SpeechNotObject),
                "{bad}"
            );
        }
        // A wrong-typed speech.voice is invalid shape too: refuse to repair it
        // (absent and null voices are okay to set).
        for bad in [
            "{\"speech\": {\"voice\": 1}}",
            "{\"speech\": {\"voice\": true}}",
            "{\"speech\": {\"voice\": []}}",
            "{\"speech\": {\"voice\": {\"id\": \"bf_emma\"}}}",
        ] {
            assert_eq!(
                with_speech_voice(bad, "jf_alpha"),
                Err(ConfigError::VoiceNotString),
                "{bad}"
            );
        }
        // Null voice is valid to replace; unknown sibling keys survive.
        let repaired =
            with_speech_voice("{\"speech\": {\"voice\": null, \"speed\": 2}}", "jf_alpha").unwrap();
        let value: Value = serde_json::from_str(&repaired).unwrap();
        assert_eq!(value["speech"]["voice"], "jf_alpha");
        assert_eq!(value["speech"]["speed"], 2);
    }

    #[test]
    fn serde_round_trip_uses_defaults_for_missing_fields() {
        let parsed: AppConfig = serde_json::from_str("{}").unwrap();
        assert_eq!(parsed, AppConfig::default());
        let parsed: AppConfig = serde_json::from_str(DEFAULT_CONFIG_JSON).unwrap();
        assert_eq!(parsed.speech.voice.as_deref(), Some("bf_emma"));
        let encoded = serde_json::to_value(&parsed).unwrap();
        assert_eq!(encoded["speech"]["voice"], "bf_emma");
    }

    #[test]
    fn config_error_display_is_readable() {
        assert!(ConfigError::RootNotObject.to_string().contains("root"));
        assert!(ConfigError::SpeechNotObject.to_string().contains("speech"));
        assert!(ConfigError::VoiceNotString.to_string().contains("voice"));
        assert!(
            ConfigError::InvalidJson("boom".into())
                .to_string()
                .contains("boom")
        );
        assert!(
            ConfigError::InvalidVoice("Bad!".into())
                .to_string()
                .contains("Bad!")
        );
        assert_eq!(ConfigError::Io("disk full".into()).to_string(), "disk full");
    }
}
