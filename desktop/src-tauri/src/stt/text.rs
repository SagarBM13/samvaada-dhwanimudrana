//! Cleans Whisper output before it is stored: removes the loops Whisper falls
//! into on short or unclear audio ("what is, what is, what is…") and drops
//! lines that are only noise markers.

/// A word or phrase repeated this many times in a row is a decoding loop.
const MIN_LOOP_REPEATS: usize = 3;
/// Longest phrase, in words, checked for loops.
const MAX_LOOP_WORDS: usize = 8;
/// A line repeating the previous one within this gap is a loop, not speech.
const ECHO_GAP_SEC: f64 = 5.0;

/// Cleaned transcript text, or `None` when nothing worth keeping is left.
pub fn clean(text: &str) -> Option<String> {
    let text = collapse_loops(text.trim());
    (!is_noise(&text)).then_some(text)
}

/// Drops lines that repeat the line just before them within a few seconds.
/// Lines are `(text, start_sec, end_sec)` in time order.
pub fn drop_echoes(lines: Vec<(String, f64, f64)>) -> Vec<(String, f64, f64)> {
    let mut kept: Vec<(String, f64, f64)> = Vec::with_capacity(lines.len());
    let mut previous: Option<(String, f64)> = None;
    for line in lines {
        let key = normalized(&line.0);
        let echo = previous.as_ref().is_some_and(|(text, end)| *text == key && line.1 - end <= ECHO_GAP_SEC);
        previous = Some((key, line.2));
        if !echo {
            kept.push(line);
        }
    }
    kept
}

fn is_noise(text: &str) -> bool {
    text.starts_with('[') || text.starts_with('(') || text.chars().filter(|c| c.is_alphabetic()).count() < 3
}

fn normalized(text: &str) -> String {
    text.split_whitespace().map(word_key).collect::<Vec<_>>().join(" ")
}

fn word_key(word: &str) -> String {
    word.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase()
}

/// Keeps one copy of any phrase repeated [`MIN_LOOP_REPEATS`] or more times
/// in a row, and drops a cut-off copy that trails the run.
fn collapse_loops(text: &str) -> String {
    let words: Vec<&str> = text.split_whitespace().collect();
    let keys: Vec<String> = words.iter().map(|w| word_key(w)).collect();
    let mut out: Vec<&str> = Vec::with_capacity(words.len());
    let mut i = 0;
    while i < words.len() {
        match longest_loop_at(&keys, i) {
            Some((len, repeats)) => {
                out.extend_from_slice(&words[i..i + len]);
                i += len * repeats;
                let tail = keys[i..].iter().zip(&keys[i - len..i]).take_while(|(a, b)| a == b).count();
                if tail == keys.len() - i {
                    i = keys.len();
                }
            }
            None => {
                out.push(words[i]);
                i += 1;
            }
        }
    }
    out.join(" ")
}

/// The phrase length and repeat count of a loop starting at `start`, if any.
fn longest_loop_at(keys: &[String], start: usize) -> Option<(usize, usize)> {
    (1..=MAX_LOOP_WORDS)
        .filter_map(|len| {
            let phrase = keys.get(start..start + len)?;
            if phrase.iter().all(String::is_empty) {
                return None;
            }
            let repeats = keys[start..].chunks_exact(len).take_while(|chunk| *chunk == phrase).count();
            (repeats >= MIN_LOOP_REPEATS).then_some((len, repeats))
        })
        .max_by_key(|&(len, repeats)| (len * repeats, std::cmp::Reverse(len)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collapses_a_phrase_loop_and_its_cut_off_tail() {
        assert_eq!(
            clean("Hi, how are you? What is... What is... What is... What is... What").as_deref(),
            Some("Hi, how are you? What is...")
        );
        assert_eq!(
            clean("What is, what is, what is, what is, what is, what is,").as_deref(),
            Some("What is,")
        );
    }

    #[test]
    fn keeps_ordinary_repetition_in_speech() {
        for text in ["bye bye", "very very good", "thank you, thank you", "no, no, I said Monday"] {
            assert_eq!(clean(text).as_deref(), Some(text));
        }
    }

    #[test]
    fn works_on_hindi_and_kannada_text() {
        assert_eq!(clean("क्या क्या क्या क्या हुआ").as_deref(), Some("क्या हुआ"));
        assert_eq!(clean("ಏನ್ ಮಾಡ್ತಿದ್ದೀರಾ").as_deref(), Some("ಏನ್ ಮಾಡ್ತಿದ್ದೀರಾ"));
    }

    #[test]
    fn drops_noise_markers() {
        assert_eq!(clean("[BLANK_AUDIO]"), None);
        assert_eq!(clean("(music)"), None);
        assert_eq!(clean(" .. "), None);
    }

    #[test]
    fn drops_lines_echoing_the_previous_one() {
        let line = |t: &str, s: f64| (t.to_string(), s, s + 1.5);
        let got = drop_echoes(vec![
            line("Shraga, where are you?", 15.8),
            line("Shraga, where are you?", 20.5),
            line("shraga where are you", 22.7),
            line("Okay.", 34.9),
            line("Shraga, where are you?", 40.0),
            line("Okay.", 60.0),
        ]);
        let texts: Vec<&str> = got.iter().map(|l| l.0.as_str()).collect();
        assert_eq!(texts, ["Shraga, where are you?", "Okay.", "Shraga, where are you?", "Okay."]);
    }
}
