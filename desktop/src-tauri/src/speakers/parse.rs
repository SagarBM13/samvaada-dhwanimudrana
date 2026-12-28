//! Turns text read from a meeting app's accessibility tree into the names of
//! the people currently shown as speaking.
//!
//! Zoom, Teams and Meet label participant tiles with strings such as
//! "Sophia Lee, speaking", "Raj is talking" or "Active speaker: Ana". The
//! parser accepts only short, label-shaped strings so ordinary page text
//! (captions, chat) is not mistaken for a speaker.

/// Words that mean "this participant is talking right now".
const SPEAKING_WORDS: [&str; 2] = ["speaking", "talking"];

/// Label prefixes followed by a separator and then the name.
const NAME_PREFIXES: [&str; 5] = [
    "active speaker",
    "now speaking",
    "currently speaking",
    "speaking",
    "talking",
];

/// Strings that mean the local user is the one speaking.
const SELF_LABELS: [&str; 3] = ["you are speaking", "you're speaking", "you are talking"];

/// Whole words that never appear in a participant's display name but do
/// appear in sentences ("I am speaking", "he was talking").
const SENTENCE_WORDS: [&str; 14] = [
    "i", "am", "is", "are", "was", "were", "he", "she", "they", "we", "it", "who", "not", "be",
];

/// Strings that look like names but are UI text.
const NON_NAMES: [&str; 9] = [
    "you", "me", "no one", "nobody", "someone", "participant", "speaker", "active speaker",
    "unknown",
];

const MAX_LABEL_CHARS: usize = 120;
const MAX_NAME_CHARS: usize = 60;
const MAX_NAME_WORDS: usize = 5;

/// A speaker found in one accessibility label.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub name: String,
    /// The meeting app marked this participant as the local user.
    pub is_self: bool,
}

/// Parses one accessibility label. Returns `None` when the label does not say
/// that someone is speaking.
pub fn parse_label(label: &str) -> Option<Candidate> {
    let text = collapse_whitespace(label);
    if text.is_empty() || text.chars().count() > MAX_LABEL_CHARS {
        return None;
    }
    // ASCII lowering keeps byte offsets identical to `text`, so indices found
    // in `lower` are valid in `text`. All keywords are ASCII.
    let lower = text.to_ascii_lowercase();

    if SELF_LABELS.iter().any(|s| lower.starts_with(s)) {
        return Some(Candidate { name: String::new(), is_self: true });
    }

    if let Some(rest) = strip_name_prefix(&text, &lower) {
        return clean_name(rest);
    }

    let head = name_before_speaking_word(&text, &lower)?;
    clean_name(head)
}

/// Names of the people currently speaking in `labels`, in first-seen order,
/// without the local user. `self_name` is the user's own display name, if the
/// user has set one, for apps that do not mark the local tile.
pub fn active_speakers<'a>(
    labels: impl IntoIterator<Item = &'a str>,
    self_name: Option<&str>,
) -> Vec<String> {
    let self_name = self_name
        .map(collapse_whitespace)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_lowercase());
    let mut out: Vec<String> = Vec::new();
    for label in labels {
        let Some(c) = parse_label(label) else { continue };
        if c.is_self {
            continue;
        }
        if self_name.as_deref() == Some(c.name.to_lowercase().as_str()) {
            continue;
        }
        if !out.iter().any(|n| n.eq_ignore_ascii_case(&c.name)) {
            out.push(c.name);
        }
    }
    out
}

/// "Active speaker: Ana" → "Ana".
fn strip_name_prefix<'t>(text: &'t str, lower: &str) -> Option<&'t str> {
    for prefix in NAME_PREFIXES {
        let Some(rest_lower) = lower.strip_prefix(prefix) else { continue };
        let trimmed = rest_lower.trim_start();
        let Some(sep) = trimmed.chars().next() else { continue };
        if matches!(sep, ':' | '-' | '\u{2013}' | '\u{2014}') {
            let start = text.len() - trimmed.len() + sep.len_utf8();
            return Some(&text[start..]);
        }
    }
    None
}

/// "Sophia Lee, speaking" / "Raj is talking" / "Ana (speaking)" → the part
/// before the speaking word. Rejects sentences such as "talking about X".
fn name_before_speaking_word<'t>(text: &'t str, lower: &str) -> Option<&'t str> {
    for word in SPEAKING_WORDS {
        let Some(idx) = lower.find(word) else { continue };
        let before = lower[..idx].chars().next_back();
        if !matches!(before, Some(' ' | ',' | '(' | '-')) {
            continue;
        }
        // After the word: end of label, or punctuation starting a tail such
        // as ", video on". A letter or a space means it is part of a sentence.
        let after = lower[idx + word.len()..].chars().next();
        if !matches!(after, None | Some(',' | ')' | ';' | '.' | '|')) {
            continue;
        }
        let mut head = text[..idx].trim_end_matches([' ', ',', '(', '-', ':']);
        for filler in [" is now", " is", " now"] {
            // `get` returns None when the cut would split a multi-byte character.
            let cut = head.len().checked_sub(filler.len());
            if let Some(cut) = cut.filter(|&c| head.get(c..).is_some_and(|t| t.eq_ignore_ascii_case(filler))) {
                head = head[..cut].trim_end();
                break;
            }
        }
        if !head.is_empty() {
            return Some(head);
        }
    }
    None
}

/// Strips role tags and status tails, detects self markers, and rejects
/// strings that cannot be a display name.
fn clean_name(raw: &str) -> Option<Candidate> {
    let mut is_self = false;
    let mut name = String::new();
    let mut depth = 0usize;
    let mut group = String::new();
    for ch in raw.chars() {
        match ch {
            '(' | '[' => {
                depth += 1;
                group.clear();
            }
            ')' | ']' if depth > 0 => {
                depth -= 1;
                if group
                    .split([',', '/'])
                    .any(|p| matches!(p.trim().to_lowercase().as_str(), "me" | "you"))
                {
                    is_self = true;
                }
            }
            _ if depth > 0 => group.push(ch),
            _ => name.push(ch),
        }
    }
    // "Sophia Lee, Video on, Muted" → "Sophia Lee".
    let name = name.split(',').next().unwrap_or("").trim();
    let name = collapse_whitespace(name);
    let lower = name.to_lowercase();

    if matches!(lower.as_str(), "you" | "me") {
        return Some(Candidate { name, is_self: true });
    }
    if name.is_empty()
        || name.chars().count() > MAX_NAME_CHARS
        || name.split_whitespace().count() > MAX_NAME_WORDS
        || !name.chars().any(char::is_alphabetic)
        || name.contains(['.', '?', '!', ':', '"'])
        || NON_NAMES.contains(&lower.as_str())
        || lower.split_whitespace().any(|w| SENTENCE_WORDS.contains(&w))
    {
        return None;
    }
    Some(Candidate { name, is_self })
}

fn collapse_whitespace(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(label: &str) -> Option<String> {
        parse_label(label).filter(|c| !c.is_self).map(|c| c.name)
    }

    #[test]
    fn reads_common_tile_label_shapes() {
        assert_eq!(name("Sophia Lee, speaking").as_deref(), Some("Sophia Lee"));
        assert_eq!(name("Raj is speaking").as_deref(), Some("Raj"));
        assert_eq!(name("Raj is now talking").as_deref(), Some("Raj"));
        assert_eq!(name("Ana Gómez (speaking)").as_deref(), Some("Ana Gómez"));
        assert_eq!(name("Active speaker: Priya Nair").as_deref(), Some("Priya Nair"));
        assert_eq!(name("Speaking - Tom").as_deref(), Some("Tom"));
        assert_eq!(name("  Sophia   Lee ,  Speaking  ").as_deref(), Some("Sophia Lee"));
    }

    #[test]
    fn drops_role_tags_and_status_tails() {
        assert_eq!(
            name("Sophia Lee (Host), Video on, Speaking").as_deref(),
            Some("Sophia Lee")
        );
        assert_eq!(name("Tom [Guest] speaking, muted").as_deref(), Some("Tom"));
    }

    #[test]
    fn detects_the_local_user() {
        assert!(parse_label("You are speaking").unwrap().is_self);
        assert!(parse_label("Alex Kim (Me), speaking").unwrap().is_self);
        assert!(parse_label("Alex Kim (Host, me) speaking").unwrap().is_self);
        assert!(parse_label("Alex (You), talking").unwrap().is_self);
    }

    #[test]
    fn ignores_ui_text_and_sentences() {
        for label in [
            "Show active speaker video",
            "Speaker view",
            "He said he was talking about the budget.",
            "I am speaking",
            "We are talking",
            "Who is speaking?",
            "Speaking",
            "no one is speaking",
            "Mute",
            "",
        ] {
            assert_eq!(parse_label(label), None, "label {label:?}");
        }
    }

    #[test]
    fn rejects_overlong_labels() {
        let long = format!("{} speaking", "word ".repeat(40));
        assert_eq!(parse_label(&long), None);
        assert_eq!(name("One Two Three Four Five Six speaking"), None);
    }

    #[test]
    fn active_speakers_dedupes_and_filters_self() {
        let labels = [
            "Sophia Lee, speaking",
            "sophia lee speaking",
            "Alex Kim (Me), speaking",
            "Raj is talking",
            "Participants",
        ];
        assert_eq!(active_speakers(labels, None), vec!["Sophia Lee", "Raj"]);
        assert_eq!(active_speakers(labels, Some("raj")), vec!["Sophia Lee"]);
    }
}
