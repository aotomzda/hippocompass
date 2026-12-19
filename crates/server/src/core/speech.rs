//! Read-aloud text length capping: trim and cap normalized speech at a safe
//! Unicode character boundary. Rewriting text into natural spoken words is
//! performed by the OpenCode `speech-normalizer` agent (see the shell); no
//! rule-based text rewriting lives here.

/// Trim `text` and cap it at `max_chars` Unicode scalar values without
/// splitting a character. When truncation is needed and a whitespace boundary
/// exists inside the budget, cut at the last such boundary to keep words whole.
pub fn truncate_speech(text: &str, max_chars: usize) -> &str {
    let text = text.trim();
    if text.chars().count() <= max_chars {
        return text;
    }
    let mut end = 0;
    for (count, (idx, _)) in text.char_indices().enumerate() {
        if count == max_chars {
            end = idx;
            break;
        }
    }
    let prefix = &text[..end];
    match prefix.rfind(char::is_whitespace) {
        Some(pos) if pos > 0 => prefix[..pos].trim_end(),
        _ => prefix,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncate_speech_trims_and_handles_empty_text() {
        assert_eq!(truncate_speech("  short  ", 10), "short");
        assert_eq!(truncate_speech("   \n\t ", 10), "");
        assert_eq!(truncate_speech("", 10), "");
        assert_eq!(truncate_speech("hello", 0), "");
    }

    #[test]
    fn truncate_speech_respects_char_budget_and_word_boundaries() {
        assert_eq!(truncate_speech("one two three", 11), "one two");
        assert_eq!(truncate_speech("one two three", 12), "one two");
        assert_eq!(truncate_speech("one two three", 13), "one two three");
        assert_eq!(truncate_speech("abcdefghij", 4), "abcd");
        // Multi-byte characters are never split mid-codepoint.
        assert_eq!(truncate_speech("ééééé", 3), "ééé");
        assert_eq!(truncate_speech("日本語テキスト", 3), "日本語");
        assert_eq!(
            truncate_speech(&"word ".repeat(100), 23),
            "word word word word"
        );
    }
}
