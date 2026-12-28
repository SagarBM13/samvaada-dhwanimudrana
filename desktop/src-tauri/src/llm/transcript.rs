//! Formats stored transcript segments into the speaker-turn text the notes
//! model reads: a label only when the speaker changes, one turn per line.

/// One final transcript line as stored.
pub struct Line<'a> {
    pub source: &'a str,
    pub speaker_name: Option<&'a str>,
    pub text: &'a str,
}

fn label<'a>(line: &Line<'a>) -> &'a str {
    if line.source == "microphone" {
        "Me"
    } else {
        line.speaker_name.filter(|n| !n.trim().is_empty()).unwrap_or("Them")
    }
}

/// Speaker turns, e.g. `Me: so the plan is …` / `Ana: right, and …`.
pub fn speaker_turns(lines: &[Line]) -> Vec<String> {
    let mut turns: Vec<(String, String)> = Vec::new();
    for line in lines {
        let text = line.text.trim();
        if text.is_empty() {
            continue;
        }
        let who = label(line);
        match turns.last_mut() {
            Some((last, body)) if last == who => {
                body.push(' ');
                body.push_str(text);
            }
            _ => turns.push((who.to_string(), text.to_string())),
        }
    }
    turns.into_iter().map(|(who, body)| format!("{who}: {body}")).collect()
}

/// Distinct participant names heard on system audio, in first-heard order.
pub fn participants(lines: &[Line]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for line in lines {
        if line.source == "microphone" {
            continue;
        }
        if let Some(name) = line.speaker_name.map(str::trim).filter(|n| !n.is_empty()) {
            if !out.iter().any(|n| n == name) {
                out.push(name.to_string());
            }
        }
    }
    out
}

/// Splits turns into chunks of at most `max_words` words, never breaking a turn
/// unless a single turn is longer than the budget.
pub fn chunk_turns(turns: &[String], max_words: usize) -> Vec<String> {
    let mut chunks = Vec::new();
    let mut current: Vec<&str> = Vec::new();
    let mut words = 0;
    for turn in turns {
        let n = turn.split_whitespace().count();
        if words + n > max_words && !current.is_empty() {
            chunks.push(current.join("\n"));
            current.clear();
            words = 0;
        }
        current.push(turn);
        words += n;
    }
    if !current.is_empty() {
        chunks.push(current.join("\n"));
    }
    chunks
}

#[cfg(test)]
mod tests {
    use super::*;

    fn l<'a>(source: &'a str, name: Option<&'a str>, text: &'a str) -> Line<'a> {
        Line { source, speaker_name: name, text }
    }

    #[test]
    fn labels_only_on_speaker_change() {
        let lines = [
            l("microphone", None, "so the plan"),
            l("microphone", None, "is Friday"),
            l("system_audio", Some("Ana"), "works for me"),
            l("system_audio", None, "and pricing?"),
            l("system_audio", None, " "),
            l("microphone", None, "next week"),
        ];
        assert_eq!(
            speaker_turns(&lines),
            vec!["Me: so the plan is Friday", "Ana: works for me", "Them: and pricing?", "Me: next week"]
        );
    }

    #[test]
    fn lists_each_named_participant_once() {
        let lines = [
            l("system_audio", Some("Ana"), "a"),
            l("microphone", Some("Me"), "b"),
            l("system_audio", Some("Raj"), "c"),
            l("system_audio", Some("Ana"), "d"),
        ];
        assert_eq!(participants(&lines), vec!["Ana", "Raj"]);
    }

    #[test]
    fn chunks_respect_word_budget_at_turn_boundaries() {
        let turns: Vec<String> = ["Me: a b c", "Them: d e", "Me: f g h i"].map(String::from).to_vec();
        assert_eq!(chunk_turns(&turns, 7), vec!["Me: a b c\nThem: d e", "Me: f g h i"]);
        assert_eq!(chunk_turns(&turns, 100).len(), 1);
    }
}
