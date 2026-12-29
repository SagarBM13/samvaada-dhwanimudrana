use std::time::{Duration, Instant};

/// Seconds around a microphone line in which matching system-audio words count.
const OVERLAP_SEC: f64 = 2.0;
/// Share of a microphone line's words that must also be heard in system audio
/// for the line to be the far side leaking from the speakers into the mic.
const ECHO_SHARE: f64 = 0.6;
/// System audio that has stopped arriving for this long no longer holds back
/// microphone lines.
const SYS_STALE: Duration = Duration::from_secs(2);
/// System-audio lines older than this, relative to the newest, are forgotten.
const KEEP_SEC: f64 = 90.0;

/// One transcribed line and where it sits on the session timeline.
#[derive(Debug, Clone, PartialEq)]
pub struct Heard {
    pub text: String,
    pub start_sec: f64,
    pub end_sec: f64,
}

/// True when `mic` repeats what system audio already carried at the same time:
/// the other side of the call played through the speakers and picked up by the
/// microphone.
pub fn is_echo<'a>(mic: &Heard, system: impl IntoIterator<Item = &'a Heard>) -> bool {
    let mic_words = words(&mic.text);
    if mic_words.is_empty() {
        return false;
    }
    let mut sys_words: Vec<String> = Vec::new();
    for line in system {
        let overlaps = line.start_sec <= mic.end_sec + OVERLAP_SEC
            && line.end_sec >= mic.start_sec - OVERLAP_SEC;
        if overlaps {
            sys_words.extend(words(&line.text));
        }
    }
    if sys_words.is_empty() {
        return false;
    }
    if sys_words.concat().contains(&mic_words.concat()) {
        return true;
    }
    let mut available = sys_words;
    let mut matched = 0usize;
    for word in &mic_words {
        if let Some(i) = available.iter().position(|w| w == word) {
            available.swap_remove(i);
            matched += 1;
        }
    }
    matched as f64 / mic_words.len() as f64 >= ECHO_SHARE
}

fn words(text: &str) -> Vec<String> {
    text.split_whitespace()
        .map(|w| {
            w.chars()
                .filter(|c| !is_punctuation(*c))
                .flat_map(char::to_lowercase)
                .collect::<String>()
        })
        .filter(|w| !w.is_empty())
        .collect()
}

fn is_punctuation(c: char) -> bool {
    c.is_ascii_punctuation()
        || matches!(c, '…' | '“' | '”' | '‘' | '’' | '–' | '—' | '।' | '॥' | '¿' | '¡')
}

/// Live progress of system-audio transcription, shared between the capture
/// path and both inference threads so microphone lines are only published once
/// the matching system audio has been transcribed.
#[derive(Debug, Default)]
pub struct SystemTrack {
    session_id: Option<String>,
    heard: Vec<Heard>,
    queued: usize,
    settled_sec: f64,
    last_fed: Option<Instant>,
}

impl SystemTrack {
    pub fn start(&mut self, session_id: &str, offset_sec: f64) {
        if self.session_id.as_deref() != Some(session_id) {
            self.heard.clear();
        }
        self.session_id = Some(session_id.to_string());
        self.settled_sec = offset_sec;
        self.last_fed = None;
    }

    /// System audio before `settled_sec` can no longer start a new clip.
    pub fn fed(&mut self, settled_sec: f64, now: Instant) {
        self.settled_sec = self.settled_sec.max(settled_sec);
        self.last_fed = Some(now);
    }

    pub fn queued(&mut self) {
        self.queued += 1;
    }

    /// One queued system clip finished, with its line if it produced text.
    pub fn transcribed(&mut self, session_id: &str, line: Option<Heard>) {
        self.queued = self.queued.saturating_sub(1);
        let Some(line) = line else { return };
        if self.session_id.as_deref() != Some(session_id) {
            return;
        }
        let newest = line.end_sec;
        self.heard.push(line);
        self.heard.retain(|h| newest - h.end_sec <= KEEP_SEC);
    }

    pub fn stopped(&mut self) {
        self.settled_sec = f64::INFINITY;
    }

    /// True once every system clip that could overlap a microphone line ending
    /// at `end_sec` has been transcribed.
    pub fn covers(&self, end_sec: f64, now: Instant) -> bool {
        if self.queued > 0 {
            return false;
        }
        let stale = self.last_fed.map_or(true, |t| now.duration_since(t) >= SYS_STALE);
        stale || self.settled_sec >= end_sec + OVERLAP_SEC
    }

    pub fn echoes(&self, session_id: &str, mic: &Heard) -> bool {
        self.session_id.as_deref() == Some(session_id) && is_echo(mic, &self.heard)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn heard(text: &str, start_sec: f64, end_sec: f64) -> Heard {
        Heard { text: text.into(), start_sec, end_sec }
    }

    #[test]
    fn drops_the_far_side_picked_up_by_the_microphone() {
        let sys = [heard("That's good to hear. A peaceful day without hectic work is a blessing.", 6.4, 14.0)];
        assert!(is_echo(&heard("That's good to hear. A peaceful day without hectic work is a blessing.", 6.7, 14.2), &sys));
    }

    #[test]
    fn matches_lines_split_differently_by_each_source() {
        let sys = [heard("That's lovely. Family time is something you can't replace with anything else.", 70.3, 79.0)];
        assert!(is_echo(&heard("That's lovely.", 70.4, 71.5), &sys));
        assert!(is_echo(&heard("Family time is something you can't replace with anything else.", 71.7, 79.1), &sys));
    }

    #[test]
    fn ignores_spelling_of_laughter_and_punctuation() {
        let sys = [heard("Ha ha. Haha.", 5.2, 6.5)];
        assert!(is_echo(&heard("Ha-ha", 5.5, 6.4), &sys));
    }

    #[test]
    fn keeps_the_note_takers_own_reply() {
        let sys = [heard("Tell me something, do you prefer chilling or spending time with family?", 19.9, 30.0)];
        assert!(!is_echo(&heard("I like spending time with family.", 32.6, 35.0), &sys));
        assert!(!is_echo(&heard("C is doing good.", 94.8, 96.5), &sys));
    }

    #[test]
    fn keeps_matching_words_said_at_another_time() {
        let sys = [heard("Hello, hi, how are you?", 1.0, 3.0)];
        assert!(!is_echo(&heard("Hello, hi, how are you?", 13.8, 15.5), &sys));
    }

    #[test]
    fn keeps_speech_over_the_far_side() {
        let sys = [heard("So the deployment is scheduled for Friday", 40.0, 44.0)];
        assert!(!is_echo(&heard("Wait, I think we should move the deployment to Monday instead", 40.5, 45.0), &sys));
    }

    #[test]
    fn holds_microphone_lines_until_system_audio_catches_up() {
        let t0 = Instant::now();
        let mut track = SystemTrack::default();
        track.start("m1", 0.0);
        track.fed(5.0, t0);
        assert!(!track.covers(8.0, t0));
        track.queued();
        track.fed(12.0, t0);
        assert!(!track.covers(8.0, t0));
        track.transcribed("m1", Some(heard("Hello there", 6.0, 8.0)));
        assert!(track.covers(8.0, t0));
        assert!(track.echoes("m1", &heard("hello there", 6.2, 8.1)));
        assert!(!track.echoes("m2", &heard("hello there", 6.2, 8.1)));
    }

    #[test]
    fn missing_or_stopped_system_audio_releases_microphone_lines() {
        let t0 = Instant::now();
        let mut track = SystemTrack::default();
        track.start("m1", 0.0);
        assert!(track.covers(8.0, t0));
        track.fed(1.0, t0);
        assert!(!track.covers(8.0, t0));
        assert!(track.covers(8.0, t0 + SYS_STALE));
        track.stopped();
        assert!(track.covers(8.0, t0));
    }
}
