//! Speaker names for meeting (system-audio) transcript lines.
//!
//! Microphone lines are always the local user. For system-audio lines we read
//! who the meeting app (Zoom, Teams, Meet) shows as speaking, record each
//! change on the session timeline, and give each line the name that overlaps
//! it most. Nothing is recognised from voices.
//!
//! Ownership:
//! - `SpeakerTracker` owns the polling thread for one capture session and is
//!   the only writer of `speaker_events`.
//! - `resolve_speaker_name` is the only place that turns events into a line's
//!   `speaker_name`; live and final-pass transcription both call it.
//! - `display_label` is the only place that turns a line into "You" / a name /
//!   "Meeting" for exports and AI notes.

pub mod parse;

#[cfg(target_os = "macos")]
pub mod macos;
#[cfg(target_os = "macos")]
pub use macos as platform;

#[cfg(not(target_os = "macos"))]
pub mod unsupported;
#[cfg(not(target_os = "macos"))]
pub use unsupported as platform;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use serde::Serialize;

use crate::storage::{self, Database, SpeakerEventRow};

/// `app_settings` key for the user's own display name in meetings.
pub const SELF_NAME_KEY: &str = "speaker.self_name";

const POLL_INTERVAL: Duration = Duration::from_millis(500);
const UNTRUSTED_RETRY: Duration = Duration::from_secs(2);

/// Text labels read from one meeting app's windows.
#[derive(Debug, Clone, Serialize)]
pub struct AppLabels {
    pub app: &'static str,
    pub labels: Vec<String>,
}

/// Returns the session-timeline position (seconds of system audio captured so
/// far), or `None` when the session is not capturing.
pub type SessionClock = Arc<dyn Fn() -> Option<f64> + Send + Sync + 'static>;

struct Running {
    stop: Arc<AtomicBool>,
    handle: JoinHandle<()>,
}

/// Polls meeting apps for the active speaker while a session is capturing.
pub struct SpeakerTracker {
    running: Mutex<Option<Running>>,
}

impl SpeakerTracker {
    pub fn new() -> Self {
        SpeakerTracker { running: Mutex::new(None) }
    }

    /// Starts polling for `session_id`, replacing any previous poller.
    pub fn start(&self, session_id: String, db: Database, clock: SessionClock) {
        self.stop();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_thread = Arc::clone(&stop);
        let spawned = thread::Builder::new()
            .name("speaker-tracker".to_string())
            .spawn(move || poll_loop(&session_id, &db, &clock, &stop_thread));
        match spawned {
            Ok(handle) => *self.running.lock().unwrap() = Some(Running { stop, handle }),
            Err(e) => log::error!("[speakers] failed to start tracker thread: {e}"),
        }
    }

    /// Stops polling and waits for the poller to finish its current read.
    pub fn stop(&self) {
        let running = self.running.lock().unwrap().take();
        if let Some(r) = running {
            r.stop.store(true, Ordering::Relaxed);
            if r.handle.join().is_err() {
                log::error!("[speakers] tracker thread panicked");
            }
        }
    }
}

fn poll_loop(session_id: &str, db: &Database, clock: &SessionClock, stop: &AtomicBool) {
    let self_name = storage::get_setting(db, SELF_NAME_KEY).ok().flatten();
    // `None` until the first state is known; then the last recorded name.
    let mut last: Option<Option<String>> = None;
    let mut warned_untrusted = false;
    log::info!("[speakers] tracker started for session {session_id}");

    while !stop.load(Ordering::Relaxed) {
        if !platform::is_trusted() {
            if !warned_untrusted {
                log::info!("[speakers] Accessibility not granted; speaker names unavailable");
                warned_untrusted = true;
            }
            sleep_unless_stopped(UNTRUSTED_RETRY, stop);
            continue;
        }

        let mut current: Option<(String, &'static str)> = None;
        for app in platform::read_meeting_labels() {
            let names = parse::active_speakers(
                app.labels.iter().map(String::as_str),
                self_name.as_deref(),
            );
            if let Some(name) = names.into_iter().next() {
                current = Some((name, app.app));
                break;
            }
        }
        let name = current.as_ref().map(|(n, _)| n.clone());

        if last.as_ref() != Some(&name) {
            if last.is_none() && name.is_none() {
                last = Some(None);
            } else if let Some(t_sec) = clock() {
                let app = current.as_ref().map(|(_, a)| *a);
                match storage::insert_speaker_event(db, session_id, t_sec, name.as_deref(), app) {
                    Ok(()) => {
                        log::info!("[speakers] t={t_sec:.1}s speaker={name:?} app={app:?}");
                        last = Some(name);
                    }
                    Err(e) => log::error!("[speakers] insert_speaker_event failed: {e}"),
                }
            }
        }

        sleep_unless_stopped(POLL_INTERVAL, stop);
    }
    log::info!("[speakers] tracker stopped for session {session_id}");
}

fn sleep_unless_stopped(total: Duration, stop: &AtomicBool) {
    let step = Duration::from_millis(100);
    let mut slept = Duration::ZERO;
    while slept < total && !stop.load(Ordering::Relaxed) {
        thread::sleep(step);
        slept += step;
    }
}

/// The name shown as speaking for the largest part of `[start_sec, end_sec]`.
/// `events` must be in time order and start with the state in force at
/// `start_sec` (see `storage::speaker_events_for_range`).
pub fn speaker_for_range(events: &[SpeakerEventRow], start_sec: f64, end_sec: f64) -> Option<String> {
    if end_sec <= start_sec {
        return events
            .iter()
            .rev()
            .find(|e| e.t_sec <= start_sec)
            .and_then(|e| e.name.clone());
    }
    let mut totals: Vec<(&str, f64)> = Vec::new();
    for (i, ev) in events.iter().enumerate() {
        let Some(name) = ev.name.as_deref() else { continue };
        let until = events.get(i + 1).map_or(f64::INFINITY, |n| n.t_sec);
        let overlap = until.min(end_sec) - ev.t_sec.max(start_sec);
        if overlap <= 0.0 {
            continue;
        }
        match totals.iter_mut().find(|(n, _)| *n == name) {
            Some((_, t)) => *t += overlap,
            None => totals.push((name, overlap)),
        }
    }
    totals
        .into_iter()
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(n, _)| n.to_string())
}

/// Speaker name for a transcript line, or `None` for microphone lines and for
/// meeting lines with no observed speaker.
pub fn resolve_speaker_name(
    db: &Database,
    session_id: &str,
    source: &str,
    start_sec: f64,
    end_sec: f64,
) -> Option<String> {
    if source != "system_audio" {
        return None;
    }
    match storage::speaker_events_for_range(db, session_id, start_sec, end_sec) {
        Ok(events) => speaker_for_range(&events, start_sec, end_sec),
        Err(e) => {
            log::error!("[speakers] speaker_events_for_range failed: {e}");
            None
        }
    }
}

/// Who said a line, for exports and AI notes: "You", the participant's name,
/// or "Meeting" when the meeting speaker is unknown.
pub fn display_label<'a>(source: &str, speaker_name: Option<&'a str>) -> &'a str {
    if source == "microphone" {
        "You"
    } else {
        speaker_name.unwrap_or("Meeting")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(t_sec: f64, name: Option<&str>) -> SpeakerEventRow {
        SpeakerEventRow { t_sec, name: name.map(str::to_string) }
    }

    #[test]
    fn picks_the_speaker_with_most_overlap() {
        let events = [ev(0.0, Some("Ana")), ev(10.0, Some("Raj")), ev(13.0, Some("Ana"))];
        // 9–14: Ana 1s + 1s, Raj 3s.
        assert_eq!(speaker_for_range(&events, 9.0, 14.0).as_deref(), Some("Raj"));
        // 8–16: Ana 2s + 3s, Raj 3s.
        assert_eq!(speaker_for_range(&events, 8.0, 16.0).as_deref(), Some("Ana"));
    }

    #[test]
    fn silence_gaps_do_not_count_for_anyone() {
        let events = [ev(0.0, Some("Ana")), ev(2.0, None), ev(9.0, Some("Raj"))];
        assert_eq!(speaker_for_range(&events, 1.0, 10.5).as_deref(), Some("Raj"));
        assert_eq!(speaker_for_range(&events, 3.0, 8.0), None);
    }

    #[test]
    fn last_event_stays_in_force() {
        let events = [ev(4.0, Some("Ana"))];
        assert_eq!(speaker_for_range(&events, 100.0, 104.0).as_deref(), Some("Ana"));
        assert_eq!(speaker_for_range(&[], 0.0, 5.0), None);
    }

    #[test]
    fn zero_length_line_uses_state_at_start() {
        let events = [ev(0.0, Some("Ana")), ev(5.0, Some("Raj"))];
        assert_eq!(speaker_for_range(&events, 6.0, 6.0).as_deref(), Some("Raj"));
    }

    #[test]
    fn display_label_names_each_side() {
        assert_eq!(display_label("microphone", Some("ignored")), "You");
        assert_eq!(display_label("system_audio", Some("Ana")), "Ana");
        assert_eq!(display_label("system_audio", None), "Meeting");
    }
}
