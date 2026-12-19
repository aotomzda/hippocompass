//! Pure read-aloud helpers: Markdown → speakable plain text, latest assistant
//! reply selection, truncation, and top-bar pill labels. No I/O or Rune types
//! live here.

use hippocompass_core::voice::{
    DEFAULT_SPEECH_VOICE, VoiceCatalog, VoiceOption, normalize_voice_id,
};

use crate::core::state::{Item, Role, SpeechState};

/// Maximum number of characters sent to the speech endpoint (matches the
/// server-side limit).
pub const SPEECH_MAX_CHARS: usize = 4000;

/// Notice shown when there is no assistant reply to read aloud.
pub const NOTHING_TO_READ: &str = "Nothing to read aloud yet.";

/// Top-bar pill label for an active speech state; `None` when idle.
pub fn pill_label(state: SpeechState) -> Option<&'static str> {
    match state {
        SpeechState::Idle => None,
        SpeechState::Preparing => Some("READING…"),
        SpeechState::Speaking => Some("SPEAKING"),
    }
}

/// Convert Markdown into speakable plain text.
///
/// Deterministic transformations:
/// - fenced code blocks (` ``` ` / `~~~`), horizontal rules, setext underlines,
///   and reference-link definition lines are removed;
/// - blockquote prefixes, heading markers, and unordered/ordered/task list
///   markers are stripped to their content;
/// - inline code spans are protected from the other inline passes and keep
///   their literal text (including `<`, `*`, `[`, `\`, etc.) without
///   backticks; unmatched backtick runs are dropped while keeping the text.
///   Links and images keep their label/alt text, and HTML tags are removed;
/// - emphasis/strikethrough delimiters (`*`, `_`, `~~`) are removed when
///   paired (intraword underscores in identifiers are preserved);
/// - all whitespace collapses to single spaces and the result is trimmed.
pub fn plain_text(markdown: &str) -> String {
    let blocks = strip_blocks(markdown);
    let (protected, spans, sentinel) = protect_code_spans(&blocks);
    let inline = strip_links(&protected, 0);
    let inline = strip_html_tags(&inline);
    let inline = strip_delimiter(&inline, '*', 1, true);
    let inline = strip_delimiter(&inline, '_', 1, false);
    let inline = strip_delimiter(&inline, '~', 2, true);
    let inline = strip_escapes(&inline);
    let inline = restore_code_spans(&inline, &spans, sentinel);
    inline.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Latest assistant message text prepared for speech, or `None` when the
/// latest assistant message with non-whitespace text has no speakable text
/// (or no assistant message has text).
pub fn latest_assistant_speech(items: &[Item]) -> Option<String> {
    for item in items.iter().rev() {
        if let Item::Message(message) = item
            && message.role == Role::Assistant
            && !message.text.trim().is_empty()
        {
            let text = plain_text(&message.text);
            if text.is_empty() {
                return None;
            }
            return Some(truncate_for_speech(&text, SPEECH_MAX_CHARS));
        }
    }
    None
}

/// fzf-style subsequence match of a lowercased token against one lowercased
/// field, with bonuses for exact/prefix/start/word-boundary/contiguous matches
/// and penalties for gaps, later starts, and longer fields.
fn score_token_in_field(token: &[char], field: &[char], field_bonus: i64) -> Option<i64> {
    const CHAR_SCORE: i64 = 10;
    const START_BONUS: i64 = 14;
    const BOUNDARY_BONUS: i64 = 9;
    const CONTIGUOUS_BONUS: i64 = 9;
    const GAP_PENALTY: i64 = 2;
    const EXACT_BONUS: i64 = 60;
    const PREFIX_BONUS: i64 = 24;

    if token.is_empty() {
        return Some(0);
    }
    if field.is_empty() {
        return None;
    }
    let position_bonus = |index: usize| -> i64 {
        if index == 0 {
            START_BONUS
        } else if !field[index - 1].is_alphanumeric() && field[index].is_alphanumeric() {
            BOUNDARY_BONUS
        } else {
            0
        }
    };
    let width = field.len();
    let mut prev: Vec<Option<i64>> = vec![None; width];
    for (index, ch) in field.iter().enumerate() {
        if *ch == token[0] {
            prev[index] = Some(CHAR_SCORE + position_bonus(index) - index as i64);
        }
    }
    for &token_char in &token[1..] {
        let mut current: Vec<Option<i64>> = vec![None; width];
        for index in 0..width {
            if field[index] != token_char {
                continue;
            }
            let mut best: Option<i64> = None;
            for (previous_index, previous_score) in prev.iter().enumerate() {
                if previous_index >= index {
                    break;
                }
                let Some(previous_score) = previous_score else {
                    continue;
                };
                let gap = index - previous_index - 1;
                let link = if gap == 0 {
                    CONTIGUOUS_BONUS
                } else {
                    -(gap as i64 * GAP_PENALTY + 1)
                };
                let candidate = previous_score + CHAR_SCORE + position_bonus(index) + link;
                best = Some(best.map_or(candidate, |score: i64| score.max(candidate)));
            }
            current[index] = best;
        }
        prev = current;
    }
    let best = prev.into_iter().flatten().max()?;
    let token_text: String = token.iter().collect();
    let field_text: String = field.iter().collect();
    let shape_bonus = if field_text == token_text {
        EXACT_BONUS
    } else if field_text.starts_with(&token_text) {
        PREFIX_BONUS
    } else {
        0
    };
    let length_penalty = (width as i64) / 4;
    Some(best + shape_bonus - length_penalty + field_bonus)
}

/// fzf-style fuzzy voice finder.
///
/// Case-insensitive subsequence matching over the fields `id`, `name`,
/// `language_label`, `gender`, and `label`. Whitespace-separated query tokens
/// must each match at least one field (they may match different fields, e.g.
/// `british female`). Scoring rewards exact/prefix/start-of-field/
/// word-boundary/contiguous matches and prefers shorter, earlier matches;
/// equal scores keep catalog order. An empty/whitespace query returns every
/// voice in catalog order; no match returns an empty vector.
pub fn filtered_voices<'a>(voices: &'a [VoiceOption], query: &str) -> Vec<&'a VoiceOption> {
    let tokens: Vec<Vec<char>> = query
        .split_whitespace()
        .map(|token| token.to_lowercase().chars().collect())
        .filter(|token: &Vec<char>| !token.is_empty())
        .collect();
    if tokens.is_empty() {
        return voices.iter().collect();
    }
    let mut scored: Vec<(i64, usize, &'a VoiceOption)> = Vec::new();
    for (index, voice) in voices.iter().enumerate() {
        let fields: [(&str, i64); 5] = [
            (voice.id.as_str(), 2),
            (voice.name.as_str(), 3),
            (voice.language_label.as_str(), 1),
            (voice.gender.as_str(), 1),
            (voice.label.as_str(), 2),
        ];
        let lowered: Vec<(Vec<char>, i64)> = fields
            .iter()
            .map(|(text, bonus)| (text.to_lowercase().chars().collect(), *bonus))
            .collect();
        let mut total = 0i64;
        let mut matched_all = true;
        for token in &tokens {
            let mut best: Option<i64> = None;
            for (field, bonus) in &lowered {
                if let Some(score) = score_token_in_field(token, field, *bonus) {
                    best = Some(best.map_or(score, |current: i64| current.max(score)));
                }
            }
            match best {
                Some(score) => total += score,
                None => {
                    matched_all = false;
                    break;
                }
            }
        }
        if matched_all {
            scored.push((total, index, voice));
        }
    }
    // Higher score first; ties preserve catalog order.
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    scored.into_iter().map(|(_, _, voice)| voice).collect()
}

/// The highlighted voice at a clamped index into the filtered list.
pub fn selected_voice<'a>(
    voices: &'a [VoiceOption],
    query: &str,
    selected: usize,
) -> Option<&'a VoiceOption> {
    let matches = filtered_voices(voices, query);
    if matches.is_empty() {
        return None;
    }
    Some(matches[selected.min(matches.len() - 1)])
}

/// User-facing label for a voice: its `label`, falling back to its raw id.
pub fn voice_label(voice: &VoiceOption) -> &str {
    let label = voice.label.trim();
    if label.is_empty() {
        voice.id.trim()
    } else {
        label
    }
}

/// Effective speech voice: the configured voice when syntactically valid (and,
/// once the catalog is loaded, present in it), otherwise the catalog default,
/// otherwise the built-in default.
pub fn effective_voice_id(configured: Option<&str>, catalog: Option<&VoiceCatalog>) -> String {
    let configured = configured.and_then(|voice| normalize_voice_id(voice).ok().map(str::to_owned));
    if let Some(catalog) = catalog {
        if let Some(voice) = &configured
            && catalog.voices.iter().any(|option| option.id == *voice)
        {
            return voice.clone();
        }
        let default = catalog.default_voice.trim();
        if !default.is_empty() {
            return default.to_owned();
        }
        return DEFAULT_SPEECH_VOICE.to_owned();
    }
    configured.unwrap_or_else(|| DEFAULT_SPEECH_VOICE.to_owned())
}

/// Label of the current/effective voice for the picker header ("Current · …").
pub fn current_voice_label(configured: Option<&str>, catalog: Option<&VoiceCatalog>) -> String {
    let effective = effective_voice_id(configured, catalog);
    if let Some(catalog) = catalog
        && let Some(option) = catalog.voices.iter().find(|option| option.id == effective)
    {
        return voice_label(option).to_owned();
    }
    effective
}

fn truncate_for_speech(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.trim().to_owned();
    }
    let mut end = 0;
    let mut count = 0;
    for (index, ch) in text.char_indices() {
        if count == max_chars {
            break;
        }
        count += 1;
        end = index + ch.len_utf8();
    }
    let slice = &text[..end];
    if let Some(ws) = slice.rfind(|c: char| c.is_whitespace()) {
        let head = slice[..ws].trim_end();
        if !head.is_empty() {
            return head.to_owned();
        }
    }
    slice.trim_end().to_owned()
}

fn strip_blocks(markdown: &str) -> String {
    let normalized = markdown.replace("\r\n", "\n").replace('\r', "\n");
    let mut out: Vec<String> = Vec::new();
    let mut fence: Option<(char, usize)> = None;
    for raw in normalized.split('\n') {
        if let Some((ch, len)) = fence {
            let trimmed = raw.trim_start();
            let run = trimmed.chars().take_while(|&c| c == ch).count();
            let rest: String = trimmed.chars().skip(run).collect();
            if run >= len && rest.trim().is_empty() {
                fence = None;
            }
            continue;
        }
        if let Some(open) = fence_opener(raw) {
            fence = Some(open);
            continue;
        }
        let mut line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if is_reference_definition(line) || is_rule_or_underline(line) {
            continue;
        }
        // Blockquotes can nest: strip any leading `>` markers and their
        // optional following space.
        while let Some(rest) = line.strip_prefix('>') {
            line = rest.strip_prefix(' ').unwrap_or(rest).trim_start();
        }
        if line.is_empty() || is_rule_or_underline(line) {
            continue;
        }
        line = strip_heading_marker(line);
        line = strip_list_marker(line);
        let line = line.trim();
        if !line.is_empty() {
            out.push(line.to_owned());
        }
    }
    out.join("\n")
}

fn fence_opener(line: &str) -> Option<(char, usize)> {
    let trimmed = line.trim_start();
    let ch = trimmed.chars().next()?;
    if ch != '`' && ch != '~' {
        return None;
    }
    let count = trimmed.chars().take_while(|&c| c == ch).count();
    (count >= 3).then_some((ch, count))
}

fn is_reference_definition(line: &str) -> bool {
    if !line.starts_with('[') {
        return false;
    }
    let Some(pos) = line[1..].find("]:") else {
        return false;
    };
    let label = &line[1..1 + pos];
    !label.is_empty() && !label.contains('[')
}

fn is_rule_or_underline(line: &str) -> bool {
    let compact: String = line.chars().filter(|c| !c.is_whitespace()).collect();
    let Some(first) = compact.chars().next() else {
        return false;
    };
    if !compact.chars().all(|c| c == first) {
        return false;
    }
    if first == '=' {
        return true;
    }
    matches!(first, '*' | '-' | '_') && compact.chars().count() >= 3
}

fn strip_heading_marker(line: &str) -> &str {
    let hashes = line.chars().take_while(|&c| c == '#').count();
    if !(1..=6).contains(&hashes) {
        return line;
    }
    let rest = &line[hashes..];
    match rest.chars().next() {
        None => "",
        Some(c) if c.is_whitespace() => {
            let mut content = rest.trim();
            // Remove an optional closing hash sequence (`## Title ##`).
            let trailing = content.chars().rev().take_while(|&c| c == '#').count();
            if trailing > 0 {
                let before = &content[..content.len() - trailing];
                let before_boundary = before.chars().last().is_none_or(|c| c.is_whitespace());
                if before_boundary {
                    content = before.trim_end();
                }
            }
            content
        }
        _ => line,
    }
}

fn strip_list_marker(line: &str) -> &str {
    let rest = match line.chars().next() {
        Some(marker @ ('-' | '*' | '+')) => {
            let after = &line[marker.len_utf8()..];
            match after.chars().next() {
                None => return "",
                Some(c) if c.is_whitespace() => after.trim_start(),
                _ => return line,
            }
        }
        Some(c) if c.is_ascii_digit() => {
            let digits = line.chars().take_while(|c| c.is_ascii_digit()).count();
            if digits > 9 {
                return line;
            }
            let after_digits = &line[digits..];
            match after_digits.chars().next() {
                Some('.' | ')') => {
                    let after = &after_digits[1..];
                    match after.chars().next() {
                        None => return "",
                        Some(c) if c.is_whitespace() => after.trim_start(),
                        _ => return line,
                    }
                }
                _ => return line,
            }
        }
        _ => return line,
    };
    // Task-list checkbox: `- [ ] item` / `- [x] item`.
    let bytes = rest.as_bytes();
    if bytes.len() >= 3 && bytes[0] == b'[' && bytes[2] == b']' {
        let checked = matches!(bytes[1], b' ' | b'x' | b'X');
        let tail = &rest[3..];
        if checked && (tail.is_empty() || tail.chars().next().is_some_and(|c| c.is_whitespace())) {
            return tail.trim_start();
        }
    }
    rest
}

/// Replace each matched inline code span with a sentinel placeholder whose
/// character does not occur anywhere in `input`, returning the protected text,
/// the literal code contents, and the sentinel char. Later Markdown passes
/// cannot see or alter code content; [`restore_code_spans`] puts it back.
fn protect_code_spans(input: &str) -> (String, Vec<String>, char) {
    let chars: Vec<char> = input.chars().collect();
    let sentinel = unused_sentinel(input);
    let mut out = String::with_capacity(input.len());
    let mut spans: Vec<String> = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '\\' && i + 1 < chars.len() {
            out.push(chars[i]);
            out.push(chars[i + 1]);
            i += 2;
            continue;
        }
        if chars[i] != '`' {
            out.push(chars[i]);
            i += 1;
            continue;
        }
        let mut run = 0;
        while i + run < chars.len() && chars[i + run] == '`' {
            run += 1;
        }
        let content_start = i + run;
        let mut j = content_start;
        let mut close: Option<(usize, usize)> = None;
        while j < chars.len() {
            if chars[j] == '`' {
                let mut k = j;
                while k < chars.len() && chars[k] == '`' {
                    k += 1;
                }
                if k - j == run {
                    close = Some((j, k));
                    break;
                }
                j = k;
            } else {
                j += 1;
            }
        }
        match close {
            Some((close_start, close_end)) => {
                let code: String = chars[content_start..close_start]
                    .iter()
                    .map(|&c| if c == '\n' { ' ' } else { c })
                    .collect();
                out.push(sentinel);
                out.push_str(&spans.len().to_string());
                out.push(sentinel);
                spans.push(code);
                i = close_end;
            }
            None => {
                // Unmatched backtick run: drop the backticks, keep the text.
                i = content_start;
            }
        }
    }
    (out, spans, sentinel)
}

/// First Unicode scalar not present in `input`, preferring the Private Use
/// Area so placeholders cannot collide with, or be interpreted as, real text.
fn unused_sentinel(input: &str) -> char {
    const FIRST: char = '\u{E000}';
    if !input.contains(FIRST) {
        return FIRST;
    }
    let used: std::collections::HashSet<char> = input.chars().collect();
    for cp in (0xE000u32..=0x10FFFF).chain(0..0xE000) {
        if let Some(ch) = char::from_u32(cp)
            && !used.contains(&ch)
        {
            return ch;
        }
    }
    FIRST
}

fn restore_code_spans(text: &str, spans: &[String], sentinel: char) -> String {
    if spans.is_empty() {
        return text.to_owned();
    }
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < chars.len() {
        if chars[i] != sentinel {
            out.push(chars[i]);
            i += 1;
            continue;
        }
        let mut j = i + 1;
        while j < chars.len() && chars[j].is_ascii_digit() {
            j += 1;
        }
        if j > i + 1
            && j < chars.len()
            && chars[j] == sentinel
            && let Ok(index) = chars[i + 1..j].iter().collect::<String>().parse::<usize>()
            && let Some(code) = spans.get(index)
        {
            out.push_str(code);
            i = j + 1;
            continue;
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

fn strip_links(input: &str, depth: usize) -> String {
    if depth > 8 {
        return input.to_owned();
    }
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '\\' && i + 1 < chars.len() {
            out.push(chars[i]);
            out.push(chars[i + 1]);
            i += 2;
            continue;
        }
        let image = chars[i] == '!' && i + 1 < chars.len() && chars[i + 1] == '[';
        let link = chars[i] == '[';
        if image || link {
            let open = if image { i + 1 } else { i };
            if let Some((label, end)) = parse_link(&chars, open) {
                out.push_str(&strip_links(&label, depth + 1));
                i = end + 1;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

/// Parse `[label](destination)`, `[label][ref]`, or the image form (with the
/// leading `!` already skipped). Returns the label and the index of the
/// closing delimiter.
fn parse_link(chars: &[char], open: usize) -> Option<(String, usize)> {
    let mut depth = 1usize;
    let mut j = open + 1;
    let mut close = None;
    while j < chars.len() {
        match chars[j] {
            '\\' if j + 1 < chars.len() => {
                j += 2;
                continue;
            }
            '[' => depth += 1,
            ']' => {
                depth -= 1;
                if depth == 0 {
                    close = Some(j);
                    break;
                }
            }
            _ => {}
        }
        j += 1;
    }
    let close = close?;
    let after = close + 1;
    if after >= chars.len() {
        return None;
    }
    let end = match chars[after] {
        '(' => {
            let mut parens = 1usize;
            let mut k = after + 1;
            let mut end = None;
            while k < chars.len() {
                match chars[k] {
                    '\\' if k + 1 < chars.len() => {
                        k += 2;
                        continue;
                    }
                    '(' => parens += 1,
                    ')' => {
                        parens -= 1;
                        if parens == 0 {
                            end = Some(k);
                            break;
                        }
                    }
                    _ => {}
                }
                k += 1;
            }
            end?
        }
        '[' => {
            let mut k = after + 1;
            let mut end = None;
            while k < chars.len() {
                match chars[k] {
                    '\\' if k + 1 < chars.len() => {
                        k += 2;
                        continue;
                    }
                    '[' => return None,
                    ']' => {
                        end = Some(k);
                        break;
                    }
                    _ => {}
                }
                k += 1;
            }
            end?
        }
        _ => return None,
    };
    let label: String = chars[open + 1..close].iter().collect();
    Some((label, end))
}

fn strip_html_tags(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '\\' && i + 1 < chars.len() {
            out.push(chars[i]);
            out.push(chars[i + 1]);
            i += 2;
            continue;
        }
        if chars[i] != '<' {
            out.push(chars[i]);
            i += 1;
            continue;
        }
        if let Some((end, block)) = html_tag(&chars, i) {
            if block && !out.is_empty() && !out.chars().last().is_some_and(char::is_whitespace) {
                out.push(' ');
            }
            i = end + 1;
            continue;
        }
        out.push('<');
        i += 1;
    }
    out
}

/// Recognize an HTML tag or comment starting at `start` (which points at `<`).
/// Returns the index of the closing `>` and whether the tag is block-level.
fn html_tag(chars: &[char], start: usize) -> Option<(usize, bool)> {
    if chars.get(start) != Some(&'<') {
        return None;
    }
    if chars.get(start + 1) == Some(&'!')
        && chars.get(start + 2) == Some(&'-')
        && chars.get(start + 3) == Some(&'-')
    {
        let mut k = start + 4;
        while k + 2 < chars.len() {
            if chars[k] == '-' && chars[k + 1] == '-' && chars[k + 2] == '>' {
                return Some((k + 2, false));
            }
            k += 1;
        }
        return None;
    }
    let declaration = matches!(chars.get(start + 1), Some('!') | Some('?'));
    let mut k = start + 1;
    if chars.get(k) == Some(&'/') {
        k += 1;
    }
    let name_start = k;
    while k < chars.len()
        && (chars[k].is_ascii_alphanumeric() || chars[k] == '-' || chars[k] == ':')
    {
        k += 1;
    }
    let name_len = k - name_start;
    if declaration {
        // `<!DOCTYPE html>` / processing instructions; scan to `>`.
    } else {
        if name_len == 0 || !chars[name_start].is_ascii_alphabetic() {
            return None;
        }
    }
    while k < chars.len() {
        match chars[k] {
            '>' => {
                let name: String = chars[name_start..name_start + name_len]
                    .iter()
                    .collect::<String>()
                    .to_ascii_lowercase();
                let block = matches!(
                    name.as_str(),
                    "br" | "hr"
                        | "p"
                        | "div"
                        | "li"
                        | "ul"
                        | "ol"
                        | "tr"
                        | "td"
                        | "th"
                        | "table"
                        | "blockquote"
                        | "pre"
                        | "section"
                        | "article"
                        | "header"
                        | "footer"
                        | "h1"
                        | "h2"
                        | "h3"
                        | "h4"
                        | "h5"
                        | "h6"
                );
                return Some((k, block && !declaration));
            }
            '<' | '\n' => return None,
            _ => k += 1,
        }
    }
    None
}

fn strip_delimiter(input: &str, delim: char, min_run: usize, intraword: bool) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut out: Vec<char> = Vec::with_capacity(chars.len());
    let mut removed: Vec<bool> = Vec::with_capacity(chars.len());
    let mut stack: Vec<(usize, usize)> = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '\\' && i + 1 < chars.len() {
            out.push(chars[i]);
            removed.push(false);
            out.push(chars[i + 1]);
            removed.push(false);
            i += 2;
            continue;
        }
        if chars[i] != delim {
            out.push(chars[i]);
            removed.push(false);
            i += 1;
            continue;
        }
        let start = i;
        while i < chars.len() && chars[i] == delim {
            i += 1;
        }
        let run = i - start;
        if run < min_run {
            for _ in 0..run {
                out.push(delim);
                removed.push(false);
            }
            continue;
        }
        let left = start.checked_sub(1).map(|index| chars[index]);
        let right = chars.get(i).copied();
        let left_ws = left.is_none_or(|c| c.is_whitespace());
        let right_ws = right.is_none_or(|c| c.is_whitespace());
        let mut can_open = !right_ws;
        let mut can_close = !left_ws;
        if !intraword {
            if left.is_some_and(|c| c.is_alphanumeric()) {
                can_open = false;
            }
            if right.is_some_and(|c| c.is_alphanumeric()) {
                can_close = false;
            }
        }
        if can_close && stack.last().is_some_and(|(_, open_run)| *open_run == run) {
            if let Some((pos, _)) = stack.pop() {
                for slot in &mut removed[pos..pos + run] {
                    *slot = true;
                }
            }
            continue;
        }
        if can_open {
            let pos = out.len();
            for _ in 0..run {
                out.push(delim);
                removed.push(false);
            }
            stack.push((pos, run));
        } else {
            for _ in 0..run {
                out.push(delim);
                removed.push(false);
            }
        }
    }
    out.iter()
        .zip(removed)
        .filter_map(|(&c, is_removed)| (!is_removed).then_some(c))
        .collect()
}

fn strip_escapes(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '\\' && i + 1 < chars.len() && chars[i + 1].is_ascii_punctuation() {
            out.push(chars[i + 1]);
            i += 2;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::state::Message;

    fn assistant(text: &str) -> Item {
        Item::Message(Message {
            id: "a".into(),
            role: Role::Assistant,
            text: text.into(),
            streaming: false,
        })
    }

    fn user(text: &str) -> Item {
        Item::Message(Message {
            id: "u".into(),
            role: Role::User,
            text: text.into(),
            streaming: false,
        })
    }

    #[test]
    fn pill_labels_follow_speech_state() {
        assert_eq!(pill_label(SpeechState::Idle), None);
        assert_eq!(pill_label(SpeechState::Preparing), Some("READING…"));
        assert_eq!(pill_label(SpeechState::Speaking), Some("SPEAKING"));
    }

    #[test]
    fn plain_text_strips_headings_emphasis_and_inline_code() {
        assert_eq!(
            plain_text("# Heading\n\nSome **bold**, *italic*, _em_, ~~gone~~ and `code`."),
            "Heading Some bold, italic, em, gone and code."
        );
        assert_eq!(plain_text("## Second ##"), "Second");
        assert_eq!(plain_text("__strong__ and _soft_"), "strong and soft");
    }

    #[test]
    fn inline_code_is_protected_from_later_markdown_passes() {
        assert_eq!(
            plain_text("Use `Option<String>` for the value."),
            "Use Option<String> for the value."
        );
        assert_eq!(plain_text("Call `fn f<T>()` now."), "Call fn f<T>() now.");
        assert_eq!(plain_text("Link `[a](b)` stays."), "Link [a](b) stays.");
        assert_eq!(plain_text("Keep `**x**` literal."), "Keep **x** literal.");
        assert_eq!(plain_text("Keep `a\\*b` escaped."), "Keep a\\*b escaped.");
        assert_eq!(
            plain_text("Path `C:\\temp\\_x_` stays."),
            "Path C:\\temp\\_x_ stays."
        );
        assert_eq!(plain_text("<b>`x<y>`</b>"), "x<y>");
    }

    #[test]
    fn inline_code_handles_multiple_adjacent_and_nested_spans() {
        assert_eq!(
            plain_text("Use `a` and `b` and `c` and `d`."),
            "Use a and b and c and d."
        );
        let many = (0..12)
            .map(|index| format!("`c{index}`"))
            .collect::<Vec<_>>()
            .join(" ");
        let expected = (0..12)
            .map(|index| format!("c{index}"))
            .collect::<Vec<_>>()
            .join(" ");
        assert_eq!(plain_text(&many), expected);

        assert_eq!(
            plain_text("**`bold code`** and [`linked code`](https://x.test) and _`under`_"),
            "bold code and linked code and under"
        );
        assert_eq!(plain_text("Use ``a ` b`` here."), "Use a ` b here.");
    }

    #[test]
    fn unmatched_backticks_are_dropped_without_losing_text() {
        assert_eq!(plain_text("lone ` backtick"), "lone backtick");
        assert_eq!(
            plain_text("start `unclosed <b>tag</b>"),
            "start unclosed tag"
        );
        assert_eq!(plain_text("a `b` and `c"), "a b and c");
        assert_eq!(plain_text("`"), "");
        assert_eq!(plain_text("``"), "");
    }

    #[test]
    fn code_placeholders_do_not_collide_with_private_use_text() {
        let literal = "\u{E000}0\u{E000}";
        let input = format!("Keep {literal} and `code \u{E000} *x*`.");
        assert_eq!(
            plain_text(&input),
            format!("Keep {literal} and code \u{E000} *x*.")
        );
    }

    #[test]
    fn plain_text_strips_links_images_and_html() {
        assert_eq!(
            plain_text("See [docs](https://example.com/a_(b)) and ![diagram](img.png) <b>now</b>."),
            "See docs and diagram now."
        );
        assert_eq!(plain_text("![a **b**](img.png)"), "a b");
        assert_eq!(plain_text("<p>one</p><p>two</p>"), "one two");
        assert_eq!(plain_text("before <!-- hidden --> after"), "before after");
    }

    #[test]
    fn plain_text_strips_blockquotes_lists_and_rules() {
        assert_eq!(
            plain_text(
                "> quote\n\n- one\n* two\n+ three\n1. first\n2) second\n- [x] done\n\n---\n***\n___\nTitle\n====="
            ),
            "quote one two three first second done Title"
        );
        assert_eq!(plain_text("> > nested"), "nested");
    }

    #[test]
    fn plain_text_removes_fenced_code_blocks() {
        assert_eq!(
            plain_text("Before\n```rust\nlet x = 1;\n```\n~~~\nsecret\n~~~\nAfter"),
            "Before After"
        );
        assert_eq!(plain_text("Keep\n```\nnot spoken"), "Keep");
    }

    #[test]
    fn plain_text_preserves_identifiers_and_unpaired_symbols() {
        assert_eq!(
            plain_text("Call snake_case_name with 2 * 3 and ~5 ms."),
            "Call snake_case_name with 2 * 3 and ~5 ms."
        );
    }

    #[test]
    fn plain_text_handles_reference_links_and_escapes() {
        assert_eq!(
            plain_text(
                "[**bold link**][ref] and [second](https://x.test)\n\n[ref]: https://example.com"
            ),
            "bold link and second"
        );
        assert_eq!(plain_text("a \\*literal\\* b"), "a *literal* b");
    }

    #[test]
    fn plain_text_collapses_whitespace_and_trims() {
        assert_eq!(plain_text("  Hello \n\n\t world  \r\n"), "Hello world");
        assert_eq!(plain_text(""), "");
        assert_eq!(plain_text("---\n```\ncode\n```"), "");
    }

    #[test]
    fn latest_assistant_speech_picks_latest_non_empty_assistant_message() {
        let items = vec![
            user("Question one"),
            assistant("First reply"),
            Item::Notice {
                text: "notice".into(),
                error: false,
            },
            user("Question two"),
            assistant("# Second\n**reply**"),
        ];
        assert_eq!(
            latest_assistant_speech(&items),
            Some("Second reply".to_owned())
        );

        // Blank assistant placeholders (e.g. empty streaming messages) are
        // skipped so the latest reply with text still wins.
        let mut items = items;
        items.push(assistant("   \n\t "));
        assert_eq!(
            latest_assistant_speech(&items),
            Some("Second reply".to_owned())
        );
    }

    #[test]
    fn latest_assistant_speech_does_not_fall_back_from_code_only_latest_reply() {
        let items = vec![
            assistant("Older **reply**"),
            assistant("```\nonly code\n```"),
        ];
        assert_eq!(latest_assistant_speech(&items), None);

        // Trailing blank placeholders do not skip past the code-only reply.
        let items = vec![
            assistant("Older reply"),
            assistant("```\nonly code\n```"),
            assistant("  "),
        ];
        assert_eq!(latest_assistant_speech(&items), None);

        // Non-whitespace Markdown that strips to empty also yields None.
        let items = vec![assistant("Older reply"), assistant("---")];
        assert_eq!(latest_assistant_speech(&items), None);
    }

    #[test]
    fn latest_assistant_speech_returns_none_without_assistant_text() {
        assert_eq!(latest_assistant_speech(&[]), None);
        assert_eq!(
            latest_assistant_speech(&[
                user("hello"),
                Item::Notice {
                    text: "note".into(),
                    error: false,
                }
            ]),
            None
        );
        assert_eq!(
            latest_assistant_speech(&[assistant("  \n\t "), assistant("---")]),
            None
        );
    }

    #[test]
    fn truncation_prefers_word_boundary_and_is_multibyte_safe() {
        let text = format!("{} {}", "a".repeat(3999), "b".repeat(500));
        let truncated = truncate_for_speech(&text, SPEECH_MAX_CHARS);
        assert_eq!(truncated, "a".repeat(3999));
        assert!(truncated.chars().count() <= SPEECH_MAX_CHARS);

        let single_word = "x".repeat(5000);
        assert_eq!(
            truncate_for_speech(&single_word, SPEECH_MAX_CHARS),
            "x".repeat(SPEECH_MAX_CHARS)
        );

        let multibyte = format!("{} {}", "語".repeat(3998), "あ".repeat(10));
        let truncated = truncate_for_speech(&multibyte, SPEECH_MAX_CHARS);
        assert_eq!(truncated, "語".repeat(3998));
        assert!(truncated.chars().count() <= SPEECH_MAX_CHARS);

        let long_single = "é".repeat(4500);
        let truncated = truncate_for_speech(&long_single, SPEECH_MAX_CHARS);
        assert_eq!(truncated.chars().count(), SPEECH_MAX_CHARS);
        assert_eq!(truncated, "é".repeat(SPEECH_MAX_CHARS));
    }

    #[test]
    fn latest_assistant_speech_truncates_long_markdown_results() {
        let body = "word ".repeat(1200);
        let items = vec![assistant(&format!("**{}**", body.trim_end()))];
        let speech = latest_assistant_speech(&items).expect("speech text");
        assert!(speech.chars().count() <= SPEECH_MAX_CHARS);
        assert!(!speech.ends_with(' '));
        assert!(!speech.contains('*'));
        assert!(speech.starts_with("word word"));
    }

    fn make_voice(
        id: &str,
        name: &str,
        language: &str,
        language_label: &str,
        gender: &str,
        label: &str,
    ) -> VoiceOption {
        VoiceOption {
            id: id.to_owned(),
            name: name.to_owned(),
            language: language.to_owned(),
            language_label: language_label.to_owned(),
            gender: gender.to_owned(),
            label: label.to_owned(),
        }
    }

    fn catalog() -> VoiceCatalog {
        VoiceCatalog {
            default_voice: "bf_emma".into(),
            preview_version: "pv1".into(),
            voices: vec![
                make_voice(
                    "bf_emma",
                    "Emma",
                    "en-gb",
                    "British English",
                    "Female",
                    "British female · Emma",
                ),
                make_voice(
                    "bf_alice",
                    "Alice",
                    "en-gb",
                    "British English",
                    "Female",
                    "British female · Alice",
                ),
                make_voice(
                    "bf_daniel",
                    "Daniel",
                    "en-gb",
                    "British English",
                    "Male",
                    "British male · Daniel",
                ),
                make_voice(
                    "jf_alpha",
                    "Alpha",
                    "ja",
                    "Japanese",
                    "Female",
                    "Japanese female · Alpha",
                ),
                make_voice(
                    "jf_aya",
                    "Aya",
                    "ja",
                    "Japanese",
                    "Female",
                    "Japanese female · Aya",
                ),
                make_voice(
                    "jm_goro",
                    "Goro",
                    "ja",
                    "Japanese",
                    "Male",
                    "Japanese male · Goro",
                ),
                make_voice(
                    "zm_yunxi",
                    "Yunxi",
                    "zh",
                    "Mandarin Chinese",
                    "Female",
                    "Mandarin female · Yunxi",
                ),
                make_voice(
                    "zm_yunjian",
                    "Yunjian",
                    "zh",
                    "Mandarin Chinese",
                    "Male",
                    "Mandarin male · Yunjian",
                ),
                make_voice(
                    "af_heart",
                    "Heart",
                    "en-us",
                    "American English",
                    "Female",
                    "American female · Heart",
                ),
                make_voice(
                    "am_adam",
                    "Adam",
                    "en-us",
                    "American English",
                    "Male",
                    "American male · Adam",
                ),
            ],
        }
    }

    fn find_ids<'a>(voices: &'a [VoiceOption], query: &str) -> Vec<&'a str> {
        filtered_voices(voices, query)
            .into_iter()
            .map(|voice| voice.id.as_str())
            .collect()
    }

    #[test]
    fn voice_finder_empty_and_whitespace_query_preserves_catalog_order() {
        let catalog = catalog();
        let all: Vec<&str> = catalog.voices.iter().map(|v| v.id.as_str()).collect();
        assert_eq!(find_ids(&catalog.voices, ""), all);
        assert_eq!(find_ids(&catalog.voices, "   \t\n"), all);
        assert_eq!(find_ids(&[], ""), Vec::<&str>::new());
    }

    #[test]
    fn voice_finder_matches_ids_languages_and_subsequences() {
        let catalog = catalog();
        let voices = &catalog.voices;
        // "bfem" is a subsequence of bf_emma's id and ranks it first;
        // bf_alice also matches fuzzily via its "British female" label.
        assert_eq!(find_ids(voices, "bfem"), vec!["bf_emma", "bf_alice"]);
        assert_eq!(find_ids(voices, "BFEM"), vec!["bf_emma", "bf_alice"]);
        assert_eq!(find_ids(voices, "bfem")[0], "bf_emma");
        // "emma" matches id/name/label of bf_emma first.
        assert_eq!(find_ids(voices, "emma")[0], "bf_emma");
        // Language prefixes.
        let jap = find_ids(voices, "jap");
        assert_eq!(jap.len(), 3);
        assert!(
            jap.iter()
                .all(|id| id.starts_with("jf_") || id.starts_with("jm_"))
        );
        assert_eq!(jap[0], "jf_alpha");
        assert_eq!(find_ids(voices, "japanese"), jap);
        assert_eq!(find_ids(voices, "mandarin"), vec!["zm_yunxi", "zm_yunjian"]);
        assert_eq!(find_ids(voices, "MANDARIN"), vec!["zm_yunxi", "zm_yunjian"]);
    }

    #[test]
    fn voice_finder_multi_token_queries_match_across_fields() {
        let catalog = catalog();
        let voices = &catalog.voices;
        // "british" matches language_label, "female" matches gender.
        assert_eq!(
            find_ids(voices, "british female"),
            vec!["bf_emma", "bf_alice"]
        );
        assert_eq!(
            find_ids(voices, "female british"),
            vec!["bf_emma", "bf_alice"]
        );
        // "male" is an exact gender match for bf_daniel and a fuzzy substring
        // match inside "Female" for bf_emma/bf_alice; the exact match ranks
        // first, so only British voices are returned.
        let british_male = find_ids(voices, "british male");
        assert_eq!(british_male[0], "bf_daniel");
        assert_eq!(british_male.len(), 3);
        assert!(british_male.iter().all(|id| id.starts_with("bf_")));
        let japanese_male = find_ids(voices, "japanese male");
        assert_eq!(japanese_male[0], "jm_goro");
        assert_eq!(japanese_male.len(), 3);
        assert!(
            japanese_male
                .iter()
                .all(|id| id.starts_with("jf_") || id.starts_with("jm_"))
        );
        assert_eq!(find_ids(voices, "british female emma"), vec!["bf_emma"]);
        assert_eq!(find_ids(voices, "american female"), vec!["af_heart"]);
        // Tokens must all match somewhere.
        assert!(find_ids(voices, "british japanese").is_empty());
    }

    #[test]
    fn voice_finder_is_case_insensitive() {
        let catalog = catalog();
        let voices = &catalog.voices;
        assert_eq!(
            find_ids(voices, "BRITISH FEMALE"),
            find_ids(voices, "british female")
        );
        assert_eq!(find_ids(voices, "EmMa"), find_ids(voices, "emma"));
        assert_eq!(find_ids(voices, "BF_EMMA"), vec!["bf_emma"]);
        assert_eq!(find_ids(voices, "bF_EmMa"), vec!["bf_emma"]);
        assert_eq!(find_ids(voices, "Japanese"), find_ids(voices, "japanese"));
    }

    #[test]
    fn voice_finder_ranks_exact_over_prefix_over_scattered() {
        let voices = vec![
            make_voice("xeym", "Scattered", "zz", "Zed", "Other", "scatter"),
            make_voice("emilia", "Prefix", "zz", "Zed", "Other", "prefix"),
            make_voice("em", "Exact", "zz", "Zed", "Other", "exact"),
        ];
        assert_eq!(find_ids(&voices, "em"), vec!["em", "emilia", "xeym"]);

        // A prefix/earlier match in a short field beats a later match.
        let voices = vec![
            make_voice("beta_x", "Beta", "zz", "Zed", "Other", "late"),
            make_voice("alpha_x", "Alpha", "zz", "Zed", "Other", "early"),
            make_voice("x_a", "A", "zz", "Zed", "Other", "short exact"),
        ];
        assert_eq!(find_ids(&voices, "a"), vec!["x_a", "alpha_x", "beta_x"]);

        // Exact name rises above scattered matches in longer fields.
        let voices = vec![
            make_voice(
                "awful_long_id_with_emma_inside",
                "Zed",
                "zz",
                "Zed",
                "Other",
                "scatter",
            ),
            make_voice(
                "bf_emma",
                "Emma",
                "en-gb",
                "British English",
                "Female",
                "British female · Emma",
            ),
        ];
        assert_eq!(find_ids(&voices, "emma")[0], "bf_emma");
    }

    #[test]
    fn voice_finder_returns_empty_on_no_match() {
        let catalog = catalog();
        assert!(filtered_voices(&catalog.voices, "zzzz").is_empty());
        assert!(filtered_voices(&catalog.voices, "british zzzz").is_empty());
        assert!(filtered_voices(&catalog.voices, "xyz qqq").is_empty());
    }

    #[test]
    fn voice_finder_ties_preserve_catalog_order_deterministically() {
        let voices = vec![
            make_voice("bf_two", "Same", "zz", "Zed", "Other", "tie"),
            make_voice("bf_one", "Same", "zz", "Zed", "Other", "tie"),
            make_voice("bf_three", "Same", "zz", "Zed", "Other", "tie"),
        ];
        assert_eq!(
            find_ids(&voices, "same"),
            vec!["bf_two", "bf_one", "bf_three"]
        );
        assert_eq!(find_ids(&voices, "same"), find_ids(&voices, "same"));
    }

    #[test]
    fn selected_voice_clamps_and_handles_empty_lists() {
        let catalog = catalog();
        let voices = &catalog.voices;
        assert_eq!(
            selected_voice(voices, "", 0).map(|v| v.id.as_str()),
            Some("bf_emma")
        );
        assert_eq!(
            selected_voice(voices, "", 99).map(|v| v.id.as_str()),
            Some("am_adam")
        );
        assert_eq!(
            selected_voice(voices, "jap", 1).map(|v| v.id.as_str()),
            Some("jf_aya")
        );
        assert_eq!(
            selected_voice(voices, "jap", 99).map(|v| v.id.as_str()),
            Some("jm_goro")
        );
        assert_eq!(selected_voice(voices, "zzzz", 0), None);
        assert_eq!(selected_voice(&[], "", 0), None);
    }

    #[test]
    fn effective_voice_and_current_label_follow_config_then_catalog_default() {
        let catalog = catalog();
        // No config, no catalog -> built-in default.
        assert_eq!(effective_voice_id(None, None), DEFAULT_SPEECH_VOICE);
        // Configured voice without catalog is used when syntactically valid.
        assert_eq!(effective_voice_id(Some("jf_alpha"), None), "jf_alpha");
        assert_eq!(effective_voice_id(Some("  jf_alpha  "), None), "jf_alpha");
        // Invalid syntax falls back to default.
        assert_eq!(
            effective_voice_id(Some("Not A Voice!"), None),
            DEFAULT_SPEECH_VOICE
        );
        // Configured voice present in catalog wins.
        assert_eq!(
            effective_voice_id(Some("jf_alpha"), Some(&catalog)),
            "jf_alpha"
        );
        // Configured voice missing from catalog -> catalog default.
        assert_eq!(
            effective_voice_id(Some("zz_unknown"), Some(&catalog)),
            "bf_emma"
        );
        assert_eq!(effective_voice_id(None, Some(&catalog)), "bf_emma");
        // Catalog with a different default honors it.
        let mut other = catalog.clone();
        other.default_voice = "jf_aya".into();
        assert_eq!(effective_voice_id(None, Some(&other)), "jf_aya");
        assert_eq!(
            effective_voice_id(Some("zz_unknown"), Some(&other)),
            "jf_aya"
        );
        // Blank catalog default falls back to built-in default.
        let mut blank = catalog.clone();
        blank.default_voice = "  ".into();
        assert_eq!(effective_voice_id(None, Some(&blank)), DEFAULT_SPEECH_VOICE);

        // Header label resolves through catalog options, else raw id.
        assert_eq!(
            current_voice_label(Some("bf_emma"), Some(&catalog)),
            "British female · Emma"
        );
        assert_eq!(
            current_voice_label(Some("jf_aya"), Some(&catalog)),
            "Japanese female · Aya"
        );
        assert_eq!(
            current_voice_label(Some("zz_unknown"), Some(&catalog)),
            "British female · Emma"
        );
        assert_eq!(current_voice_label(Some("jf_alpha"), None), "jf_alpha");
        assert_eq!(current_voice_label(None, None), DEFAULT_SPEECH_VOICE);
        // Empty label falls back to the raw id.
        let mut empty_label = catalog.clone();
        empty_label.voices[0].label = "   ".into();
        assert_eq!(voice_label(&empty_label.voices[0]), "bf_emma");
        assert_eq!(
            current_voice_label(Some("bf_emma"), Some(&empty_label)),
            "bf_emma"
        );
    }
}
