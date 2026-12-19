//! Voice ids and catalog DTOs shared by the app server and desktop client.
//!
//! Pure data and formatting only: no I/O, clock, or extra dependencies. Voice
//! labels are derived deterministically from the Kokoro id prefix and suffix.

/// Default Kokoro voice for read-aloud: British female `bf_emma` (`en-gb`).
pub const DEFAULT_SPEECH_VOICE: &str = "bf_emma";

/// Fixed sample phrase synthesized for voice previews.
pub const PREVIEW_TEXT: &str = "Hi! This is how I sound when reading your replies aloud.";

/// Maximum number of characters allowed in a voice id.
pub const MAX_VOICE_ID_CHARS: usize = 64;

/// Why a voice id was rejected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VoiceIdError {
    Empty,
    TooLong,
    InvalidCharacter,
}

impl std::fmt::Display for VoiceIdError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            VoiceIdError::Empty => f.write_str("voice id is empty"),
            VoiceIdError::TooLong => {
                write!(
                    f,
                    "voice id is too long (max {MAX_VOICE_ID_CHARS} characters)"
                )
            }
            VoiceIdError::InvalidCharacter => f.write_str("voice id contains invalid characters"),
        }
    }
}

impl std::error::Error for VoiceIdError {}

/// One selectable voice with its derived presentation labels.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct VoiceOption {
    pub id: String,
    pub name: String,
    pub language: String,
    pub language_label: String,
    pub gender: String,
    pub label: String,
}

/// Live voice catalog returned by `GET /api/voice/voices`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct VoiceCatalog {
    pub default_voice: String,
    pub preview_version: String,
    pub voices: Vec<VoiceOption>,
}

/// Validate and normalize a requested voice id: trim surrounding whitespace,
/// require a non-empty value of at most [`MAX_VOICE_ID_CHARS`] characters, and
/// allow only ASCII lowercase letters, digits, and underscores.
pub fn normalize_voice_id(raw: &str) -> Result<&str, VoiceIdError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(VoiceIdError::Empty);
    }
    if trimmed.chars().count() > MAX_VOICE_ID_CHARS {
        return Err(VoiceIdError::TooLong);
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
    {
        return Err(VoiceIdError::InvalidCharacter);
    }
    Ok(trimmed)
}

const PREFIX_LABELS: [(&str, &str, &str, &str); 18] = [
    ("bf", "en-gb", "British English", "female"),
    ("bm", "en-gb", "British English", "male"),
    ("af", "en-us", "American English", "female"),
    ("am", "en-us", "American English", "male"),
    ("ef", "es", "Spanish", "female"),
    ("em", "es", "Spanish", "male"),
    ("ff", "fr-fr", "French", "female"),
    ("fm", "fr-fr", "French", "male"),
    ("hf", "hi", "Hindi", "female"),
    ("hm", "hi", "Hindi", "male"),
    ("if", "it", "Italian", "female"),
    ("im", "it", "Italian", "male"),
    ("jf", "ja", "Japanese", "female"),
    ("jm", "ja", "Japanese", "male"),
    ("pf", "pt-br", "Brazilian Portuguese", "female"),
    ("pm", "pt-br", "Brazilian Portuguese", "male"),
    ("zf", "cmn", "Mandarin Chinese", "female"),
    ("zm", "cmn", "Mandarin Chinese", "male"),
];

/// Display order for known voice prefixes.
const PREFIX_ORDER: [&str; 18] = [
    "bf", "bm", "af", "am", "ef", "em", "ff", "fm", "hf", "hm", "if", "im", "jf", "jm", "pf", "pm",
    "zf", "zm",
];

fn voice_prefix(id: &str) -> &str {
    id.split('_').next().unwrap_or(id)
}

fn voice_descriptor(prefix: &str) -> (String, String, String) {
    let key = prefix.to_ascii_lowercase();
    match PREFIX_LABELS.iter().find(|(known, ..)| *known == key) {
        Some((_, language, language_label, gender)) => (
            (*language).to_owned(),
            (*language_label).to_owned(),
            (*gender).to_owned(),
        ),
        None => (
            prefix.to_owned(),
            prefix.to_ascii_uppercase(),
            "unknown".to_owned(),
        ),
    }
}

fn voice_name(id: &str) -> String {
    let source = match id.split_once('_') {
        Some((_, suffix)) if !suffix.is_empty() => suffix,
        _ => id,
    };
    let mut chars = source.chars();
    match chars.next() {
        Some(first) => {
            let mut name: String = first.to_uppercase().collect();
            name.push_str(chars.as_str());
            name
        }
        None => String::new(),
    }
}

/// Build the labeled option for one voice id. Known Kokoro prefixes yield
/// language/gender labels; unknown or future prefixes fall back to the prefix
/// itself (uppercased for the label, gender `"unknown"`).
pub fn voice_option(id: &str) -> VoiceOption {
    let (language, language_label, gender) = voice_descriptor(voice_prefix(id));
    let name = voice_name(id);
    let gender_label = match gender.as_str() {
        "female" => "Female",
        "male" => "Male",
        _ => "Unknown",
    };
    let label = format!("{language_label} · {gender_label} · {name}");
    VoiceOption {
        id: id.to_owned(),
        name,
        language,
        language_label,
        gender,
        label,
    }
}

fn prefix_sort_key(id: &str) -> (u8, usize, String) {
    let prefix = voice_prefix(id);
    let key = prefix.to_ascii_lowercase();
    match PREFIX_ORDER.iter().position(|known| *known == key) {
        Some(rank) => (0, rank, String::new()),
        None => (1, 0, key),
    }
}

/// Build the sorted, deduplicated catalog from the ids Kokoro currently has
/// loaded. Known prefixes follow [`PREFIX_ORDER`]; unknown prefixes sort last
/// alphabetically; ties break by id ascending.
pub fn build_voice_catalog(
    default_voice: &str,
    preview_version: &str,
    available: &[String],
) -> VoiceCatalog {
    let mut ids: Vec<String> = available
        .iter()
        .map(|id| id.trim())
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
        .collect();
    ids.sort();
    ids.dedup();
    ids.sort_by(|a, b| {
        prefix_sort_key(a)
            .cmp(&prefix_sort_key(b))
            .then_with(|| a.cmp(b))
    });
    let voices = ids.iter().map(|id| voice_option(id)).collect();
    VoiceCatalog {
        default_voice: default_voice.to_owned(),
        preview_version: preview_version.to_owned(),
        voices,
    }
}

/// Deterministic 16-character lowercase hex FNV-1a (64-bit) digest of the
/// preview phrase, a NUL separator, and the Kokoro model label. Used to
/// invalidate cached previews whenever the phrase or model changes.
pub fn preview_version(model: &str) -> String {
    const FNV_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
    const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;
    let mut hash = FNV_OFFSET_BASIS;
    let bytes = PREVIEW_TEXT
        .as_bytes()
        .iter()
        .copied()
        .chain(std::iter::once(0u8))
        .chain(model.as_bytes().iter().copied());
    for byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    format!("{hash:016x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_constants_are_stable() {
        assert_eq!(DEFAULT_SPEECH_VOICE, "bf_emma");
        assert_eq!(
            PREVIEW_TEXT,
            "Hi! This is how I sound when reading your replies aloud."
        );
        assert_eq!(MAX_VOICE_ID_CHARS, 64);
    }

    #[test]
    fn normalize_voice_id_trims_and_accepts_known_shapes() {
        assert_eq!(normalize_voice_id("bf_emma"), Ok("bf_emma"));
        assert_eq!(normalize_voice_id("  am_michael \n"), Ok("am_michael"));
        assert_eq!(normalize_voice_id("zf_xiaobei"), Ok("zf_xiaobei"));
        assert_eq!(normalize_voice_id("voice_01"), Ok("voice_01"));
        let max = "a".repeat(MAX_VOICE_ID_CHARS);
        assert_eq!(normalize_voice_id(&max), Ok(max.as_str()));
        let padded = format!("  {max}  ");
        assert_eq!(normalize_voice_id(&padded), Ok(max.as_str()));
    }

    #[test]
    fn normalize_voice_id_rejects_empty_long_and_invalid_characters() {
        assert_eq!(normalize_voice_id(""), Err(VoiceIdError::Empty));
        assert_eq!(normalize_voice_id("  \t\n "), Err(VoiceIdError::Empty));
        assert_eq!(VoiceIdError::Empty.to_string(), "voice id is empty");

        let too_long = "a".repeat(MAX_VOICE_ID_CHARS + 1);
        assert_eq!(normalize_voice_id(&too_long), Err(VoiceIdError::TooLong));
        assert_eq!(
            VoiceIdError::TooLong.to_string(),
            "voice id is too long (max 64 characters)"
        );

        for invalid in [
            "BF_emma", "bf Emma", "bf-emma", "bf.emma", "bf/emma", "bf_émma", "bf_emma!", "🎉",
        ] {
            assert_eq!(
                normalize_voice_id(invalid),
                Err(VoiceIdError::InvalidCharacter),
                "expected invalid characters for {invalid:?}"
            );
        }
        assert_eq!(
            VoiceIdError::InvalidCharacter.to_string(),
            "voice id contains invalid characters"
        );
    }

    #[test]
    fn voice_option_labels_every_known_prefix() {
        let expected = [
            ("bf", "en-gb", "British English", "female"),
            ("bm", "en-gb", "British English", "male"),
            ("af", "en-us", "American English", "female"),
            ("am", "en-us", "American English", "male"),
            ("ef", "es", "Spanish", "female"),
            ("em", "es", "Spanish", "male"),
            ("ff", "fr-fr", "French", "female"),
            ("fm", "fr-fr", "French", "male"),
            ("hf", "hi", "Hindi", "female"),
            ("hm", "hi", "Hindi", "male"),
            ("if", "it", "Italian", "female"),
            ("im", "it", "Italian", "male"),
            ("jf", "ja", "Japanese", "female"),
            ("jm", "ja", "Japanese", "male"),
            ("pf", "pt-br", "Brazilian Portuguese", "female"),
            ("pm", "pt-br", "Brazilian Portuguese", "male"),
            ("zf", "cmn", "Mandarin Chinese", "female"),
            ("zm", "cmn", "Mandarin Chinese", "male"),
        ];
        for (prefix, language, language_label, gender) in expected {
            let id = format!("{prefix}_sample");
            let option = voice_option(&id);
            assert_eq!(option.id, id);
            assert_eq!(option.name, "Sample");
            assert_eq!(option.language, language);
            assert_eq!(option.language_label, language_label);
            assert_eq!(option.gender, gender);
            let gender_label = if gender == "female" { "Female" } else { "Male" };
            assert_eq!(
                option.label,
                format!("{language_label} · {gender_label} · Sample")
            );
        }
    }

    #[test]
    fn voice_option_handles_unknown_prefixes_with_fallbacks() {
        let option = voice_option("xx_future");
        assert_eq!(
            option,
            VoiceOption {
                id: "xx_future".into(),
                name: "Future".into(),
                language: "xx".into(),
                language_label: "XX".into(),
                gender: "unknown".into(),
                label: "XX · Unknown · Future".into(),
            }
        );

        let bare = voice_option("solo");
        assert_eq!(bare.name, "Solo");
        assert_eq!(bare.language, "solo");
        assert_eq!(bare.language_label, "SOLO");
        assert_eq!(bare.gender, "unknown");
        assert_eq!(bare.label, "SOLO · Unknown · Solo");
    }

    #[test]
    fn voice_name_capitalizes_suffix_and_falls_back_to_full_id() {
        assert_eq!(voice_option("bf_emma").name, "Emma");
        assert_eq!(voice_option("am_michael").name, "Michael");
        assert_eq!(voice_option("hf_alpha_beta").name, "Alpha_beta");
        assert_eq!(voice_option("bf_").name, "Bf_");
        assert_eq!(voice_option("bf").name, "Bf");
        assert_eq!(voice_option("").name, "");
    }

    #[test]
    fn catalog_sorts_by_display_prefix_order_then_id() {
        let available: Vec<String> = [
            "zz_thing",
            "zm_yunxi",
            "bf_emma",
            "af_heart",
            "xx_a",
            "bm_george",
            "bf_alice",
            "am_michael",
            "aa_unknown",
        ]
        .iter()
        .map(|id| (*id).to_owned())
        .collect();
        let catalog = build_voice_catalog("bf_emma", "0123456789abcdef", &available);
        let ids: Vec<&str> = catalog.voices.iter().map(|v| v.id.as_str()).collect();
        assert_eq!(
            ids,
            vec![
                "bf_alice",
                "bf_emma",
                "bm_george",
                "af_heart",
                "am_michael",
                "zm_yunxi",
                "aa_unknown",
                "xx_a",
                "zz_thing",
            ]
        );
        assert_eq!(catalog.default_voice, "bf_emma");
        assert_eq!(catalog.preview_version, "0123456789abcdef");
        assert_eq!(catalog.voices[1].label, "British English · Female · Emma");
        assert_eq!(catalog.voices[7].label, "XX · Unknown · A");
    }

    #[test]
    fn catalog_dedupes_and_ignores_blank_ids() {
        let available: Vec<String> = ["bf_emma", "bf_emma", " bf_emma ", "", "  ", "am_michael"]
            .iter()
            .map(|id| (*id).to_owned())
            .collect();
        let catalog = build_voice_catalog("bf_emma", "v1", &available);
        let ids: Vec<&str> = catalog.voices.iter().map(|v| v.id.as_str()).collect();
        assert_eq!(ids, vec!["bf_emma", "am_michael"]);
    }

    #[test]
    fn dto_roundtrips_through_json() {
        let option = VoiceOption {
            id: "bf_emma".into(),
            name: "Emma".into(),
            language: "en-gb".into(),
            language_label: "British English".into(),
            gender: "female".into(),
            label: "British English · Female · Emma".into(),
        };
        let json = serde_json::to_string(&option).unwrap();
        assert_eq!(serde_json::from_str::<VoiceOption>(&json).unwrap(), option);
        assert_eq!(
            serde_json::from_value::<VoiceOption>(serde_json::json!({
                "id": "bf_emma",
                "name": "Emma",
                "language": "en-gb",
                "language_label": "British English",
                "gender": "female",
                "label": "British English · Female · Emma",
            }))
            .unwrap(),
            option
        );

        let catalog = VoiceCatalog {
            default_voice: "bf_emma".into(),
            preview_version: "0123456789abcdef".into(),
            voices: vec![option],
        };
        let json = serde_json::to_string(&catalog).unwrap();
        assert!(json.contains("\"default_voice\":\"bf_emma\""));
        assert!(json.contains("\"preview_version\":\"0123456789abcdef\""));
        assert_eq!(
            serde_json::from_str::<VoiceCatalog>(&json).unwrap(),
            catalog
        );
    }

    #[test]
    fn preview_version_is_deterministic_and_model_sensitive() {
        let version = preview_version("kokoro-v1.0");
        assert_eq!(version.len(), 16);
        assert!(
            version
                .chars()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
        );
        assert_eq!(preview_version("kokoro-v1.0"), version);
        assert_ne!(preview_version("kokoro-v1.1"), version);
        assert_ne!(preview_version(""), version);
        assert_eq!(version, "a1280fe48acbdcae");
    }
}
