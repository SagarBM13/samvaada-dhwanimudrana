use std::path::Path;
use std::sync::{Arc, Mutex, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use serde::Serialize;
use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters, WhisperState};
use crate::stt::bleed::{Heard, SystemTrack};
use crate::stt::text;
use crate::stt::vad::{self, StreamVad, Utterance};
use crate::storage::{Database, TranscriptSegmentRow, get_setting, save_transcript_segment};
use crate::speakers;

const SAMPLE_RATE: usize = 16_000;
/// Queue capacity per inference thread. Large enough to absorb bursts; the
/// audio callback blocks (send, not try_send) once the queue is full so no
/// utterances are ever silently dropped.
const QUEUE_CAPACITY: usize = 64;
/// How often a microphone thread holding lines rechecks system-audio progress.
const HOLD_POLL: Duration = Duration::from_millis(250);
/// Longest a microphone line waits for system audio before it is published anyway.
const MAX_HOLD: Duration = Duration::from_secs(30);

#[derive(Debug, Serialize, Clone)]
pub struct TranscriptSegmentEvent {
    pub session_id: String,
    pub source: String,
    pub text: String,
    pub language: String,
    pub start_sec: f64,
    pub end_sec: f64,
    /// Meeting participant shown as speaking; `None` for mic lines or unknown.
    pub speaker_name: Option<String>,
}

#[derive(Debug, Serialize, Clone)]
pub struct SttModelProgressEvent {
    pub percent: u8,
}

struct InferenceRequest {
    samples: Vec<f32>,
    start_sec: f64,
    session_id: String,
}

/// One dedicated inference thread for a single audio source.
struct InferenceThread {
    #[allow(dead_code)]
    source: &'static str,
    tx: mpsc::SyncSender<InferenceRequest>,
    /// Segments produced by this thread and not yet drained by the frontend poll.
    segments_out: Arc<Mutex<Vec<TranscriptSegmentEvent>>>,
    #[allow(dead_code)]
    handle: JoinHandle<()>,
}

impl InferenceThread {
    fn spawn(
        source: &'static str,
        ctx: Arc<WhisperContext>,
        db: Database,
        track: Arc<Mutex<SystemTrack>>,
    ) -> Result<Self, String> {
        let (tx, rx) = mpsc::sync_channel::<InferenceRequest>(QUEUE_CAPACITY);
        let segments_out: Arc<Mutex<Vec<TranscriptSegmentEvent>>> =
            Arc::new(Mutex::new(Vec::new()));
        let segments_out_clone = Arc::clone(&segments_out);

        let handle = thread::Builder::new()
            .name(format!("whisper-{source}"))
            .spawn(move || inference_loop(source, ctx, rx, segments_out_clone, db, track))
            .map_err(|e| e.to_string())?;

        Ok(InferenceThread { source, tx, segments_out, handle })
    }

    fn drain(&self) -> Vec<TranscriptSegmentEvent> {
        std::mem::take(&mut self.segments_out.lock().unwrap())
    }

    fn drop_session(&self, session_id: &str) {
        self.segments_out
            .lock()
            .unwrap()
            .retain(|s| s.session_id != session_id);
    }
}

/// One captured audio stream within the active session.
struct StreamState {
    vad: StreamVad,
    /// Session time at which this stretch of capture began (non-zero after a resume).
    base_sec: f64,
    elapsed_sec: f64,
}

impl StreamState {
    fn new(offset_sec: f64) -> Self {
        Self { vad: StreamVad::new(), base_sec: offset_sec, elapsed_sec: offset_sec }
    }

    fn request(&self, session_id: &str, utterance: Utterance) -> InferenceRequest {
        let start_sec = self.base_sec + utterance.start_sample as f64 / SAMPLE_RATE as f64;
        InferenceRequest {
            samples: utterance.samples,
            start_sec,
            session_id: session_id.to_string(),
        }
    }
}

#[derive(Clone, Copy)]
enum Stream {
    Mic,
    Sys,
}

impl Stream {
    fn tag(self) -> &'static str {
        match self {
            Stream::Mic => "mic",
            Stream::Sys => "sys",
        }
    }
}

struct ActiveSession {
    session_id: String,
    mic: StreamState,
    sys: StreamState,
}

impl ActiveSession {
    fn stream(&mut self, stream: Stream) -> &mut StreamState {
        match stream {
            Stream::Mic => &mut self.mic,
            Stream::Sys => &mut self.sys,
        }
    }
}

struct Inner {
    ctx: Option<Arc<WhisperContext>>,
    db: Option<Database>,
    mic_thread: Option<InferenceThread>,
    sys_thread: Option<InferenceThread>,
    session: Option<ActiveSession>,
    paused_session_id: Option<String>,
    paused_elapsed_sec: f64,
    track: Arc<Mutex<SystemTrack>>,
}

pub struct SttProcessor(Mutex<Inner>);

unsafe impl Send for SttProcessor {}
unsafe impl Sync for SttProcessor {}

impl SttProcessor {
    pub fn new() -> Self {
        SttProcessor(Mutex::new(Inner {
            ctx: None,
            db: None,
            mic_thread: None,
            sys_thread: None,
            session: None,
            paused_session_id: None,
            paused_elapsed_sec: 0.0,
            track: Arc::new(Mutex::new(SystemTrack::default())),
        }))
    }

    pub fn is_model_loaded(&self) -> bool {
        self.0.lock().unwrap().ctx.is_some()
    }

    /// Load (or reload) the Whisper model and start two inference threads.
    /// `db` is cloned into each thread so segments are persisted immediately
    /// without waiting for the frontend poll.
    pub fn load_model(&self, model_path: &Path, db: Database) -> Result<(), String> {
        let path_str = model_path
            .to_str()
            .ok_or_else(|| "Model path contains invalid UTF-8".to_string())?;

        log::info!("[stt] loading model from {path_str}");

        let ctx = WhisperContext::new_with_params(path_str, WhisperContextParameters::default())
            .map_err(|e| format!("Failed to load Whisper model: {e:?}"))?;

        let ctx_arc = Arc::new(ctx);
        let track = Arc::clone(&self.0.lock().unwrap().track);

        let mic_thread = InferenceThread::spawn("microphone", Arc::clone(&ctx_arc), db.clone(), Arc::clone(&track))?;
        let sys_thread = InferenceThread::spawn("system_audio", Arc::clone(&ctx_arc), db.clone(), track)?;

        let mut inner = self.0.lock().unwrap();
        inner.mic_thread = None;
        inner.sys_thread = None;
        inner.ctx = Some(ctx_arc);
        inner.db = Some(db);
        inner.mic_thread = Some(mic_thread);
        inner.sys_thread = Some(sys_thread);

        log::info!("[stt] model loaded — mic and system_audio inference threads started");
        Ok(())
    }

    /// Drain segments for the live display poll. Segments are already persisted
    /// to DB by the inference thread, so this is display-only.
    pub fn drain_segments(&self) -> Vec<TranscriptSegmentEvent> {
        let inner = self.0.lock().unwrap();
        let mut out = Vec::new();
        if let Some(t) = &inner.mic_thread { out.extend(t.drain()); }
        if let Some(t) = &inner.sys_thread { out.extend(t.drain()); }
        out
    }

    /// Seconds of system audio captured so far in `session_id` — the timeline
    /// that system-audio segment times and speaker events share. `None` when
    /// that session is not capturing.
    pub fn system_elapsed_sec(&self, session_id: &str) -> Option<f64> {
        let inner = self.0.lock().unwrap();
        inner
            .session
            .as_ref()
            .filter(|s| s.session_id == session_id)
            .map(|s| s.sys.elapsed_sec)
    }

    /// True while `session_id` is recording or paused in this run of the app.
    pub fn holds_session(&self, session_id: &str) -> bool {
        let inner = self.0.lock().unwrap();
        inner.session.as_ref().is_some_and(|s| s.session_id == session_id)
            || inner.paused_session_id.as_deref() == Some(session_id)
    }

    pub fn start_session(&self, session_id: String) {
        let mut inner = self.0.lock().unwrap();
        let offset = if inner.paused_session_id.as_deref() == Some(&session_id) {
            inner.paused_elapsed_sec
        } else {
            0.0
        };
        inner.paused_session_id = None;
        inner.paused_elapsed_sec = 0.0;

        if let Some(t) = &inner.mic_thread { t.drop_session(&session_id); }
        if let Some(t) = &inner.sys_thread { t.drop_session(&session_id); }
        inner.track.lock().unwrap().start(&session_id, offset);

        inner.session = Some(ActiveSession {
            session_id,
            mic: StreamState::new(offset),
            sys: StreamState::new(offset),
        });
        log::info!("[stt] session started, offset={offset:.1}s");
    }

    pub fn stop_session(&self) {
        // --- Phase 1: collect everything we need while holding the lock --------
        let (flush_mic, flush_sys, mic_tx, sys_tx, track) = {
            let mut inner = self.0.lock().unwrap();
            let track = Arc::clone(&inner.track);

            let saved = inner.session.as_ref()
                .map(|s| (s.session_id.clone(), s.mic.elapsed_sec));

            let mic_tx = inner.mic_thread.as_ref().map(|t| t.tx.clone());
            let sys_tx = inner.sys_thread.as_ref().map(|t| t.tx.clone());

            let mut flush_mic: Option<InferenceRequest> = None;
            let mut flush_sys: Option<InferenceRequest> = None;

            if let Some(sess) = inner.session.as_mut() {
                let id = sess.session_id.clone();
                flush_mic = sess.mic.vad.flush().map(|u| sess.mic.request(&id, u));
                flush_sys = sess.sys.vad.flush().map(|u| sess.sys.request(&id, u));
            }

            inner.session = None;

            if let Some((sid, elapsed)) = saved {
                inner.paused_session_id = Some(sid);
                inner.paused_elapsed_sec = elapsed;
            }

            (flush_mic, flush_sys, mic_tx, sys_tx, track)
        }; // mutex released here

        // --- Phase 2: send outside the lock — no deadlock risk -----------------
        if let (Some(tx), Some(req)) = (mic_tx, flush_mic) {
            if let Err(e) = tx.send(req) {
                log::warn!("[stt] mic flush send error: {e}");
            }
        }
        if let (Some(tx), Some(req)) = (sys_tx, flush_sys) {
            track.lock().unwrap().queued();
            if let Err(e) = tx.send(req) {
                track.lock().unwrap().transcribed("", None);
                log::warn!("[stt] sys flush send error: {e}");
            }
        }
        track.lock().unwrap().stopped();
    }

    pub fn add_mic_audio(&self, samples: &[f32]) {
        self.add_audio(Stream::Mic, samples);
    }

    pub fn add_sys_audio(&self, samples: &[f32]) {
        self.add_audio(Stream::Sys, samples);
    }

    /// Feeds captured 16 kHz audio to the stream's speech detector and queues
    /// each finished clip for transcription.
    fn add_audio(&self, stream: Stream, samples: &[f32]) {
        let (tx, requests, track) = {
            let mut inner = self.0.lock().unwrap();
            let track = Arc::clone(&inner.track);
            let thread = match stream {
                Stream::Mic => inner.mic_thread.as_ref(),
                Stream::Sys => inner.sys_thread.as_ref(),
            };
            let Some(tx) = thread.map(|t| t.tx.clone()) else { return };
            let Some(sess) = inner.session.as_mut() else { return };
            let id = sess.session_id.clone();
            let state = sess.stream(stream);
            state.elapsed_sec += samples.len() as f64 / SAMPLE_RATE as f64;
            let utterances = state.vad.push(samples);
            let requests: Vec<InferenceRequest> =
                utterances.into_iter().map(|u| state.request(&id, u)).collect();
            if matches!(stream, Stream::Sys) {
                let settled_sec = state.base_sec + state.vad.settled_sample() as f64 / SAMPLE_RATE as f64;
                let mut track = track.lock().unwrap();
                track.fed(settled_sec, Instant::now());
                requests.iter().for_each(|_| track.queued());
            }
            (tx, requests, track)
        };

        // Blocking send outside the lock: backpressure, never dropped.
        let mut requests = requests.into_iter();
        while let Some(req) = requests.next() {
            if let Err(e) = tx.send(req) {
                log::warn!("[stt:{}] inference channel closed: {e}", stream.tag());
                if matches!(stream, Stream::Sys) {
                    let mut track = track.lock().unwrap();
                    (0..=requests.len()).for_each(|_| track.transcribed("", None));
                }
                return;
            }
        }
    }

    /// Run a final-pass transcription over a complete audio buffer (from stored WAV):
    /// speech-only windows cut at pauses, so nothing is transcribed twice.
    /// Returns (text, start_sec, end_sec) tuples with Whisper timestamps.
    /// `time_offset_sec` is added to all timestamps so they're anchored to the session start.
    pub fn transcribe_final(
        &self,
        samples: &[f32],
        time_offset_sec: f64,
        languages: &[String],
    ) -> Result<Vec<(String, f64, f64)>, String> {
        let inner = self.0.lock().unwrap();
        let ctx = inner.ctx.as_ref()
            .ok_or("Model not loaded")?;

        let mut state = ctx.create_state().map_err(|e| format!("{e:?}"))?;

        let mut params = FullParams::new(SamplingStrategy::BeamSearch { beam_size: 5, patience: -1.0 });
        params.set_no_context(true);
        params.set_print_special(false);
        params.set_print_progress(false);
        params.set_print_realtime(false);
        params.set_print_timestamps(true);
        params.set_n_threads(available_threads());
        params.set_suppress_nst(true);
        params.set_suppress_blank(true);
        params.set_no_speech_thold(0.4);

        let windows = vad::speech_windows(samples);
        log::info!("[stt:final] {} speech windows in {:.0}s of audio", windows.len(), samples.len() as f64 / SAMPLE_RATE as f64);

        let mut results: Vec<(String, f64, f64)> = Vec::new();
        for window in windows {
            let chunk = &samples[window.clone()];
            let chunk_start_sec = window.start as f64 / SAMPLE_RATE as f64;

            let language = choose_language(&mut state, chunk, languages);
            let mut params = params.clone();
            params.set_language(Some(language));
            if let Err(e) = state.full(params, chunk) {
                log::warn!("[stt:final] inference error: {e:?}");
                continue;
            }

            let n = state.full_n_segments().unwrap_or(0);
            for i in 0..n {
                let text = state.full_get_segment_text(i).unwrap_or_default();
                let Some(text) = text::clean(&text) else { continue };

                let t0 = state.full_get_segment_t0(i).unwrap_or(0) as f64 / 100.0;
                let t1 = state.full_get_segment_t1(i).unwrap_or(0) as f64 / 100.0;

                results.push((
                    text,
                    time_offset_sec + chunk_start_sec + t0,
                    time_offset_sec + chunk_start_sec + t1,
                ));
            }
        }

        Ok(text::drop_echoes(results))
    }

}

/// A transcribed clip ready to be saved and shown.
struct Transcribed {
    event: TranscriptSegmentEvent,
    row: TranscriptSegmentRow,
}

impl Transcribed {
    fn heard(&self) -> Heard {
        Heard { text: self.event.text.clone(), start_sec: self.event.start_sec, end_sec: self.event.end_sec }
    }
}

fn inference_loop(
    source: &'static str,
    ctx: Arc<WhisperContext>,
    rx: mpsc::Receiver<InferenceRequest>,
    segments_out: Arc<Mutex<Vec<TranscriptSegmentEvent>>>,
    db: Database,
    track: Arc<Mutex<SystemTrack>>,
) {
    let is_system = source == "system_audio";
    let mut state = match ctx.create_state() {
        Ok(s) => s,
        Err(e) => {
            log::error!("[stt:{source}] failed to create whisper state: {e:?}");
            if is_system {
                while rx.recv().is_ok() {
                    track.lock().unwrap().transcribed("", None);
                }
            }
            return;
        }
    };

    log::info!("[stt:{source}] inference loop ready");
    let mut sticky = StickyLanguage::default();
    let publish = |t: Transcribed| {
        if let Err(e) = save_transcript_segment(&db, &t.row) {
            log::error!("[stt:{source}] save_transcript_segment failed: {e}");
        }
        segments_out.lock().unwrap().push(t.event);
    };
    let mut held: std::collections::VecDeque<(Instant, Transcribed)> = std::collections::VecDeque::new();

    loop {
        let next = if held.is_empty() {
            rx.recv().map_err(|_| mpsc::RecvTimeoutError::Disconnected)
        } else {
            rx.recv_timeout(HOLD_POLL)
        };
        let closed = matches!(next, Err(mpsc::RecvTimeoutError::Disconnected));

        if let Ok(req) = next {
            let session_id = req.session_id.clone();
            let out = transcribe(source, &mut state, &mut sticky, &db, req);
            if is_system {
                track.lock().unwrap().transcribed(&session_id, out.as_ref().map(Transcribed::heard));
                out.map(publish);
            } else if let Some(t) = out {
                held.push_back((Instant::now(), t));
            }
        }

        let now = Instant::now();
        while let Some((since, t)) = held.front() {
            let track = track.lock().unwrap();
            let ready = closed || now.duration_since(*since) >= MAX_HOLD || track.covers(t.event.end_sec, now);
            if !ready {
                break;
            }
            let echo = track.echoes(&t.event.session_id, &t.heard());
            drop(track);
            let (_, t) = held.pop_front().expect("front exists");
            if echo {
                log::info!("[stt:{source}] dropped speaker echo at {:.1}s", t.event.start_sec);
            } else {
                publish(t);
            }
        }

        if closed {
            break;
        }
    }

    log::info!("[stt:{source}] inference loop exited");
}

fn transcribe(
    source: &'static str,
    state: &mut WhisperState,
    sticky: &mut StickyLanguage,
    db: &Database,
    req: InferenceRequest,
) -> Option<Transcribed> {
    if rms(&req.samples) < 0.008 {
        return None;
    }

    let languages = transcription_languages(db);
    let language = match sticky.reuse(&req.session_id, req.start_sec, &languages) {
        Some(code) => code,
        None => {
            let code = choose_language(state, &req.samples, &languages).to_string();
            sticky.remember(&req.session_id, req.start_sec, &code);
            code
        }
    };
    let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 0 });
    params.set_language(Some(&language));
    params.set_audio_ctx(live_audio_ctx(req.samples.len()));
    params.set_no_context(true);
    params.set_print_special(false);
    params.set_print_progress(false);
    params.set_print_realtime(false);
    params.set_print_timestamps(false);
    params.set_n_threads(available_threads());
    params.set_suppress_nst(true);
    params.set_suppress_blank(true);
    params.set_no_speech_thold(0.6);

    if let Err(e) = state.full(params, &req.samples) {
        log::error!("[stt:{source}] inference error: {e:?}");
        return None;
    }

    let n = match state.full_n_segments() {
        Ok(n) => n,
        Err(e) => { log::error!("[stt:{source}] {e:?}"); return None; }
    };

    let mut text = String::new();
    for i in 0..n {
        if let Ok(seg) = state.full_get_segment_text(i) {
            text.push_str(&seg);
        }
    }

    let text = text::clean(&text)?;

    let language = detect_language(&text).to_string();
    let duration_sec = req.samples.len() as f64 / SAMPLE_RATE as f64;
    let end_sec = req.start_sec + duration_sec;

    log::info!(
        "[stt:{source}] start={:.1}s \"{}\"",
        req.start_sec,
        text.chars().take(60).collect::<String>()
    );

    let speaker_name =
        speakers::resolve_speaker_name(db, &req.session_id, source, req.start_sec, end_sec);

    let event = TranscriptSegmentEvent {
        speaker_name: speaker_name.clone(),
        session_id: req.session_id.clone(),
        source: source.to_string(),
        text: text.clone(),
        language,
        start_sec: req.start_sec,
        end_sec,
    };
    let row = TranscriptSegmentRow {
        segment_id: uuid_v4(),
        session_id: req.session_id,
        source: source.to_string(),
        start_time_sec: req.start_sec,
        end_time_sec: Some(end_sec),
        text,
        is_final: false, // upgraded to true after the final pass (M3 job)
        model_id: Some(crate::stt::MODEL_ID.to_string()),
        speaker_name,
    };
    Some(Transcribed { event, row })
}

fn uuid_v4() -> String {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};
    use std::time::{SystemTime, UNIX_EPOCH};
    // Simple unique ID without an extra crate dependency — not RFC-4122 compliant
    // but collision-free enough for segment IDs within a session.
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .subsec_nanos();
    let thread_id = thread::current().id();
    let mut h = DefaultHasher::new();
    nanos.hash(&mut h);
    thread_id.hash(&mut h);
    format!("{:016x}{:016x}", h.finish(), nanos as u64)
}

/// Setting key for the languages meetings are spoken in (comma-separated codes).
pub const LANGUAGES_KEY: &str = "transcription_languages";
pub const DEFAULT_LANGUAGE: &str = "en";
/// Languages the user can choose from, as Whisper codes.
pub const SUPPORTED_LANGUAGES: [&str; 3] = ["en", "hi", "kn"];

/// Parses a stored language list, keeping supported codes in order; an unset
/// or unusable value means every supported language.
pub fn parse_languages(value: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for code in value.split(',').map(str::trim) {
        if SUPPORTED_LANGUAGES.contains(&code) && !out.iter().any(|c| c == code) {
            out.push(code.to_string());
        }
    }
    if out.is_empty() {
        out = SUPPORTED_LANGUAGES.iter().map(|c| c.to_string()).collect();
    }
    out
}

/// The languages meetings are spoken in, from settings.
pub fn transcription_languages(db: &Database) -> Vec<String> {
    parse_languages(&get_setting(db, LANGUAGES_KEY).ok().flatten().unwrap_or_default())
}

/// Encoder frames per second of audio (1500 frames cover Whisper's 30 s window).
const AUDIO_CTX_PER_SEC: f64 = 50.0;
const MAX_AUDIO_CTX: i32 = 1500;
/// Headroom and floor that keep short clips from being cut off or garbled.
const AUDIO_CTX_PAD: i32 = 64;
const MIN_AUDIO_CTX: i32 = 256;
/// The Metal backend aborts the process (`GGML_ASSERT(nb01 % 8 == 0)`) when an
/// f16 row of the encoder context is not 8-byte aligned, so the frame count
/// must be a multiple of 4; rounding to 8 keeps a margin.
const AUDIO_CTX_ALIGN: i32 = 8;

/// Encoder context for a live clip: sized to the clip instead of the full
/// 30 s window, which makes short clips several times faster to encode.
fn live_audio_ctx(sample_count: usize) -> i32 {
    let secs = sample_count as f64 / SAMPLE_RATE as f64;
    let frames = (secs * AUDIO_CTX_PER_SEC).ceil() as i32 + AUDIO_CTX_PAD;
    let aligned = (frames + AUDIO_CTX_ALIGN - 1) / AUDIO_CTX_ALIGN * AUDIO_CTX_ALIGN;
    aligned.clamp(MIN_AUDIO_CTX, MAX_AUDIO_CTX)
}

/// Seconds of a meeting after which a stream's language is detected again.
const LANGUAGE_REFRESH_SEC: f64 = 20.0;

/// The language last detected on one audio stream. Detection costs a full
/// encoder pass, so it is reused for a while within the same meeting.
#[derive(Default)]
struct StickyLanguage {
    session_id: String,
    code: String,
    detected_at_sec: f64,
}

impl StickyLanguage {
    fn reuse(&self, session_id: &str, at_sec: f64, allowed: &[String]) -> Option<String> {
        if allowed.len() == 1 {
            return allowed.first().cloned();
        }
        let fresh = self.session_id == session_id
            && (at_sec - self.detected_at_sec).abs() < LANGUAGE_REFRESH_SEC
            && allowed.contains(&self.code);
        fresh.then(|| self.code.clone())
    }

    fn remember(&mut self, session_id: &str, at_sec: f64, code: &str) {
        self.session_id = session_id.to_string();
        self.code = code.to_string();
        self.detected_at_sec = at_sec;
    }
}

/// The language to decode `samples` as: the only allowed one, or whichever
/// allowed language Whisper rates most likely for this clip.
fn choose_language<'a>(state: &mut WhisperState, samples: &[f32], allowed: &'a [String]) -> &'a str {
    let first = allowed.first().map(String::as_str).unwrap_or(DEFAULT_LANGUAGE);
    if allowed.len() < 2 {
        return first;
    }
    let threads = available_threads().max(1) as usize;
    let probs = match state
        .pcm_to_mel(samples, threads)
        .and_then(|_| state.lang_detect(0, threads))
    {
        Ok((_, probs)) => probs,
        Err(e) => {
            log::warn!("[stt] language detection failed: {e:?}");
            return first;
        }
    };
    allowed
        .iter()
        .filter_map(|code| {
            let id = whisper_rs::get_lang_id(code)? as usize;
            probs.get(id).map(|p| (code.as_str(), *p))
        })
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(code, _)| code)
        .unwrap_or(first)
}

fn detect_language(text: &str) -> &'static str {
    let devanagari = text.chars().filter(|c| matches!(c, '\u{0900}'..='\u{097F}')).count();
    let kannada    = text.chars().filter(|c| matches!(c, '\u{0C80}'..='\u{0CFF}')).count();
    let latin      = text.chars().filter(|c| c.is_ascii_alphabetic()).count();
    if kannada > devanagari && kannada > latin { "kn" }
    else if devanagari > latin { "hi" }
    else { "en" }
}

fn rms(samples: &[f32]) -> f32 {
    if samples.is_empty() { return 0.0; }
    let sum_sq: f32 = samples.iter().map(|&s| s * s).sum();
    (sum_sq / samples.len() as f32).sqrt()
}


fn available_threads() -> i32 {
    std::thread::available_parallelism()
        .map(|n| (n.get() as i32).min(4))
        .unwrap_or(2)
}

#[cfg(test)]
mod model_check {
    use super::*;

    /// Samples of a 16 kHz mono 16-bit WAV file.
    pub(super) fn read_wav(path: &Path) -> Vec<f32> {
        let wav = std::fs::read(path).unwrap();
        let Some(pos) = wav.windows(4).position(|w| w == b"data") else { return Vec::new() };
        wav[pos + 8..]
            .chunks_exact(2)
            .map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / i16::MAX as f32)
            .collect()
    }

    /// Transcribes a real WAV with the installed Whisper model. Run with:
    /// `WHISPER_MODEL=<model.bin> WHISPER_WAV=<16 kHz mono 16-bit wav>
    ///  cargo test --lib -- --ignored installed_model_transcribes -- --nocapture`
    #[test]
    #[ignore = "needs the downloaded Whisper model and a WAV file"]
    fn installed_model_transcribes() {
        let model = std::env::var("WHISPER_MODEL").expect("WHISPER_MODEL");
        let samples = read_wav(Path::new(&std::env::var("WHISPER_WAV").expect("WHISPER_WAV")));

        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("t.db")).unwrap();
        let stt = SttProcessor::new();
        stt.load_model(Path::new(&model), db).unwrap();
        let text: String = stt
            .transcribe_final(&samples, 0.0, &[DEFAULT_LANGUAGE.to_string()])
            .unwrap()
            .into_iter()
            .map(|(t, _, _)| t)
            .collect::<Vec<_>>()
            .join(" ");
        println!("TRANSCRIPT: {text}");
        let lower = text.to_lowercase();
        assert!(lower.contains("launch") && lower.contains("march"), "{text}");
    }
}

#[cfg(test)]
mod model_compare {
    use super::*;
    use super::model_check::read_wav;
    use std::time::Instant;

    /// Runs the whole-recording pass with each model over each recording
    /// folder (its microphone_*.wav files in order) and prints time and text:
    /// `WHISPER_MODELS=<a.bin>,<b.bin> RECORDINGS=<dir>,<dir>
    ///  cargo test --release --lib -- --ignored compare_final_pass_models --nocapture`
    #[test]
    #[ignore = "needs Whisper models and recorded audio"]
    fn compare_final_pass_models() {
        let list = |key: &str| -> Vec<String> {
            std::env::var(key).expect(key).split(',').map(str::to_string).collect()
        };
        let languages: Vec<String> = SUPPORTED_LANGUAGES.iter().map(|c| c.to_string()).collect();
        let recordings: Vec<(String, Vec<f32>)> = list("RECORDINGS")
            .into_iter()
            .map(|dir| {
                let mut files: Vec<_> = std::fs::read_dir(&dir).unwrap()
                    .filter_map(|e| e.ok().map(|e| e.path()))
                    .filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("microphone_")))
                    .collect();
                files.sort();
                (dir, files.iter().flat_map(|f| read_wav(f)).collect())
            })
            .collect();

        for model in list("WHISPER_MODELS") {
            let dir = tempfile::tempdir().unwrap();
            let stt = SttProcessor::new();
            stt.load_model(Path::new(&model), Database::open(&dir.path().join("t.db")).unwrap()).unwrap();
            for (name, samples) in &recordings {
                let started = Instant::now();
                let lines = stt.transcribe_final(samples, 0.0, &languages).unwrap();
                println!(
                    "RESULT\t{}\t{}\t{:.0}s audio\t{:.1}s\n{}\n",
                    Path::new(&model).file_name().unwrap().to_string_lossy(),
                    Path::new(name).file_name().unwrap().to_string_lossy(),
                    samples.len() as f64 / SAMPLE_RATE as f64,
                    started.elapsed().as_secs_f64(),
                    lines.iter().map(|(t, a, _)| format!("  [{a:5.1}] {t}")).collect::<Vec<_>>().join("\n"),
                );
            }
        }
    }
}

#[cfg(test)]
mod language_tests {
    use super::{live_audio_ctx, parse_languages, StickyLanguage, SAMPLE_RATE};

    fn langs(codes: &[&str]) -> Vec<String> {
        codes.iter().map(|c| c.to_string()).collect()
    }

    #[test]
    fn sizes_encoder_context_to_the_clip() {
        let rate = SAMPLE_RATE;
        assert_eq!(live_audio_ctx(rate), 256);
        assert_eq!(live_audio_ctx(rate * 8), 464);
        assert_eq!(live_audio_ctx(rate * 40), 1500);
        assert_eq!(live_audio_ctx(rate * 47 / 10), 304);
    }

    #[test]
    fn encoder_context_is_always_metal_aligned() {
        for sample_count in (0..=SAMPLE_RATE * 40).step_by(SAMPLE_RATE / 100) {
            let ctx = live_audio_ctx(sample_count);
            assert_eq!(ctx % 4, 0, "audio_ctx {ctx} for {sample_count} samples is not a multiple of 4");
            let needed = (sample_count as f64 / SAMPLE_RATE as f64 * 50.0).ceil() as i32 + 64;
            assert!(ctx >= needed.min(1500), "audio_ctx {ctx} cuts off {sample_count} samples");
        }
    }

    #[test]
    fn reuses_a_detected_language_briefly_within_one_meeting() {
        let all = langs(&["en", "hi", "kn"]);
        let mut sticky = StickyLanguage::default();
        assert_eq!(sticky.reuse("m1", 0.0, &all), None);
        sticky.remember("m1", 0.0, "hi");
        assert_eq!(sticky.reuse("m1", 12.0, &all).as_deref(), Some("hi"));
        assert_eq!(sticky.reuse("m1", 25.0, &all), None, "re-detects after the refresh window");
        assert_eq!(sticky.reuse("m2", 5.0, &all), None, "a new meeting detects again");
        assert_eq!(sticky.reuse("m1", 5.0, &langs(&["en", "kn"])), None, "a language no longer chosen");
        assert_eq!(sticky.reuse("m3", 0.0, &langs(&["kn"])).as_deref(), Some("kn"), "one choice needs no detection");
    }

    #[test]
    fn parses_and_defaults_language_lists() {
        assert_eq!(parse_languages("hi, kn,hi"), vec!["hi", "kn"]);
        assert_eq!(parse_languages("en,fr"), vec!["en"]);
        assert_eq!(parse_languages(""), vec!["en", "hi", "kn"]);
        assert_eq!(parse_languages("auto"), vec!["en", "hi", "kn"]);
    }
}
