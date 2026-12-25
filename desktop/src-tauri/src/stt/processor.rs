use std::path::Path;
use std::sync::{Arc, Mutex, mpsc};
use std::thread::{self, JoinHandle};
use serde::Serialize;
use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters, WhisperState};
use crate::stt::buffer::VadBuffer;
use crate::storage::{Database, TranscriptSegmentRow, get_setting, save_transcript_segment};
use crate::speakers;

const SAMPLE_RATE: usize = 16_000;
/// Queue capacity per inference thread. Large enough to absorb bursts; the
/// audio callback blocks (send, not try_send) once the queue is full so no
/// utterances are ever silently dropped.
const QUEUE_CAPACITY: usize = 64;

#[derive(Debug, Serialize, Clone)]
pub struct TranscriptSegmentEvent {
    pub session_id: String,
    pub source: String,
    pub text: String,
    pub language: String,
    pub start_sec: f64,
    pub end_sec: f64,
    /// 16-bucket normalised energy fingerprint for bleed-echo deduplication.
    pub audio_fp: Vec<u8>,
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
    audio_fp: Vec<u8>,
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
    ) -> Result<Self, String> {
        let (tx, rx) = mpsc::sync_channel::<InferenceRequest>(QUEUE_CAPACITY);
        let segments_out: Arc<Mutex<Vec<TranscriptSegmentEvent>>> =
            Arc::new(Mutex::new(Vec::new()));
        let segments_out_clone = Arc::clone(&segments_out);

        let handle = thread::Builder::new()
            .name(format!("whisper-{source}"))
            .spawn(move || inference_loop(source, ctx, rx, segments_out_clone, db))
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

struct ActiveSession {
    session_id: String,
    mic_buffer: VadBuffer,
    sys_buffer: VadBuffer,
    mic_elapsed_sec: f64,
    sys_elapsed_sec: f64,
}

struct Inner {
    ctx: Option<Arc<WhisperContext>>,
    db: Option<Database>,
    mic_thread: Option<InferenceThread>,
    sys_thread: Option<InferenceThread>,
    session: Option<ActiveSession>,
    paused_session_id: Option<String>,
    paused_elapsed_sec: f64,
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

        let mic_thread = InferenceThread::spawn("microphone", Arc::clone(&ctx_arc), db.clone())?;
        let sys_thread = InferenceThread::spawn("system_audio", Arc::clone(&ctx_arc), db.clone())?;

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
            .map(|s| s.sys_elapsed_sec)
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

        inner.session = Some(ActiveSession {
            session_id,
            mic_buffer: VadBuffer::new(),
            sys_buffer: VadBuffer::new(),
            mic_elapsed_sec: offset,
            sys_elapsed_sec: offset,
        });
        log::info!("[stt] session started, offset={offset:.1}s");
    }

    pub fn stop_session(&self) {
        // --- Phase 1: collect everything we need while holding the lock --------
        let (flush_mic, flush_sys, mic_tx, sys_tx) = {
            let mut inner = self.0.lock().unwrap();

            let saved = inner.session.as_ref()
                .map(|s| (s.session_id.clone(), s.mic_elapsed_sec));

            let mic_tx = inner.mic_thread.as_ref().map(|t| t.tx.clone());
            let sys_tx = inner.sys_thread.as_ref().map(|t| t.tx.clone());

            let mut flush_mic: Option<InferenceRequest> = None;
            let mut flush_sys: Option<InferenceRequest> = None;

            if let Some(sess) = inner.session.as_mut() {
                if let Some(utterance) = sess.mic_buffer.flush() {
                    let dur = utterance.len() as f64 / SAMPLE_RATE as f64;
                    let start = (sess.mic_elapsed_sec - dur).max(0.0);
                    flush_mic = Some(InferenceRequest {
                        samples: utterance,
                        start_sec: start,
                        session_id: sess.session_id.clone(),
                        audio_fp: audio_fingerprint(&[]), // placeholder
                    });
                }
                if let Some(utterance) = sess.sys_buffer.flush() {
                    let dur = utterance.len() as f64 / SAMPLE_RATE as f64;
                    let start = (sess.sys_elapsed_sec - dur).max(0.0);
                    flush_sys = Some(InferenceRequest {
                        samples: utterance,
                        start_sec: start,
                        session_id: sess.session_id.clone(),
                        audio_fp: audio_fingerprint(&[]),
                    });
                }
            }

            inner.session = None;

            if let Some((sid, elapsed)) = saved {
                inner.paused_session_id = Some(sid);
                inner.paused_elapsed_sec = elapsed;
            }

            (flush_mic, flush_sys, mic_tx, sys_tx)
        }; // mutex released here

        // --- Phase 2: send outside the lock — no deadlock risk -----------------
        if let (Some(tx), Some(req)) = (mic_tx, flush_mic) {
            if let Err(e) = tx.send(req) {
                log::warn!("[stt] mic flush send error: {e}");
            }
        }
        if let (Some(tx), Some(req)) = (sys_tx, flush_sys) {
            if let Err(e) = tx.send(req) {
                log::warn!("[stt] sys flush send error: {e}");
            }
        }
    }

    pub fn add_mic_audio(&self, samples: &[f32]) {
        // Phase 1: build request inside lock
        let (tx, request) = {
            let mut inner = self.0.lock().unwrap();
            let tx = match inner.mic_thread.as_ref() {
                Some(t) => t.tx.clone(),
                None => return,
            };
            let sess = match inner.session.as_mut() {
                Some(s) => s,
                None => return,
            };
            sess.mic_elapsed_sec += samples.len() as f64 / SAMPLE_RATE as f64;
            match sess.mic_buffer.push(samples) {
                Some(utterance) => {
                    let dur = utterance.len() as f64 / SAMPLE_RATE as f64;
                    let start = (sess.mic_elapsed_sec - dur).max(0.0);
                    let fp = audio_fingerprint(&utterance);
                    (tx, Some(InferenceRequest {
                        samples: utterance,
                        start_sec: start,
                        session_id: sess.session_id.clone(),
                        audio_fp: fp,
                    }))
                }
                None => return,
            }
        }; // mutex released

        // Phase 2: blocking send outside lock — backpressure, no drops
        if let Some(req) = request {
            if let Err(e) = tx.send(req) {
                log::warn!("[stt:mic] inference channel closed: {e}");
            }
        }
    }

    /// Run a final-pass transcription over a complete audio buffer (from stored WAV).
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

        // Chunk into 30-second windows with 5-second stride to avoid seam artefacts.
        const CHUNK: usize = 16_000 * 30;
        const STRIDE: usize = 16_000 * 5;

        let mut results: Vec<(String, f64, f64)> = Vec::new();
        let mut offset = 0;

        while offset < samples.len() {
            let end = (offset + CHUNK).min(samples.len());
            let chunk = &samples[offset..end];
            let chunk_start_sec = offset as f64 / 16_000.0;

            if rms(chunk) < 0.004 {
                offset += CHUNK - STRIDE;
                continue;
            }

            let language = choose_language(&mut state, chunk, languages);
            let mut params = params.clone();
            params.set_language(Some(language));
            if let Err(e) = state.full(params, chunk) {
                log::warn!("[stt:final] inference error: {e:?}");
                offset += CHUNK - STRIDE;
                continue;
            }

            let n = state.full_n_segments().unwrap_or(0);
            for i in 0..n {
                let text = state.full_get_segment_text(i).unwrap_or_default();
                let text = text.trim().to_string();
                if text.is_empty() || is_noise(&text) { continue; }

                let t0 = state.full_get_segment_t0(i).unwrap_or(0) as f64 / 100.0;
                let t1 = state.full_get_segment_t1(i).unwrap_or(0) as f64 / 100.0;

                results.push((
                    text,
                    time_offset_sec + chunk_start_sec + t0,
                    time_offset_sec + chunk_start_sec + t1,
                ));
            }

            if end == samples.len() { break; }
            offset += CHUNK - STRIDE;
        }

        Ok(results)
    }

    pub fn add_sys_audio(&self, samples: &[f32]) {
        let (tx, request) = {
            let mut inner = self.0.lock().unwrap();
            let tx = match inner.sys_thread.as_ref() {
                Some(t) => t.tx.clone(),
                None => return,
            };
            let sess = match inner.session.as_mut() {
                Some(s) => s,
                None => return,
            };
            sess.sys_elapsed_sec += samples.len() as f64 / SAMPLE_RATE as f64;
            match sess.sys_buffer.push(samples) {
                Some(utterance) => {
                    let dur = utterance.len() as f64 / SAMPLE_RATE as f64;
                    let start = (sess.sys_elapsed_sec - dur).max(0.0);
                    let fp = audio_fingerprint(&utterance);
                    (tx, Some(InferenceRequest {
                        samples: utterance,
                        start_sec: start,
                        session_id: sess.session_id.clone(),
                        audio_fp: fp,
                    }))
                }
                None => return,
            }
        }; // mutex released

        if let Some(req) = request {
            if let Err(e) = tx.send(req) {
                log::warn!("[stt:sys] inference channel closed: {e}");
            }
        }
    }
}

fn inference_loop(
    source: &'static str,
    ctx: Arc<WhisperContext>,
    rx: mpsc::Receiver<InferenceRequest>,
    segments_out: Arc<Mutex<Vec<TranscriptSegmentEvent>>>,
    db: Database,
) {
    let mut state = match ctx.create_state() {
        Ok(s) => s,
        Err(e) => {
            log::error!("[stt:{source}] failed to create whisper state: {e:?}");
            return;
        }
    };

    log::info!("[stt:{source}] inference loop ready");
    let mut sticky = StickyLanguage::default();

    while let Ok(req) = rx.recv() {
        if rms(&req.samples) < 0.008 {
            continue;
        }

        let languages = transcription_languages(&db);
        let language = match sticky.reuse(&req.session_id, req.start_sec, &languages) {
            Some(code) => code,
            None => {
                let code = choose_language(&mut state, &req.samples, &languages).to_string();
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
            continue;
        }

        let n = match state.full_n_segments() {
            Ok(n) => n,
            Err(e) => { log::error!("[stt:{source}] {e:?}"); continue; }
        };

        let mut text = String::new();
        for i in 0..n {
            if let Ok(seg) = state.full_get_segment_text(i) {
                text.push_str(&seg);
            }
        }

        let text = text.trim().to_string();
        if text.is_empty() || is_noise(&text) {
            continue;
        }

        let language = detect_language(&text).to_string();
        let duration_sec = req.samples.len() as f64 / SAMPLE_RATE as f64;
        let end_sec = req.start_sec + duration_sec;

        log::info!(
            "[stt:{source}] start={:.1}s \"{}\"",
            req.start_sec,
            text.chars().take(60).collect::<String>()
        );

        let speaker_name =
            speakers::resolve_speaker_name(&db, &req.session_id, source, req.start_sec, end_sec);

        let event = TranscriptSegmentEvent {
            speaker_name: speaker_name.clone(),
            session_id: req.session_id.clone(),
            source: source.to_string(),
            text: text.clone(),
            language: language.clone(),
            start_sec: req.start_sec,
            end_sec,
            audio_fp: req.audio_fp.clone(),
        };

        // Persist immediately — no waiting for the frontend poll.
        let segment_id = uuid_v4();
        let row = TranscriptSegmentRow {
            segment_id,
            session_id: req.session_id,
            source: source.to_string(),
            start_time_sec: req.start_sec,
            end_time_sec: Some(end_sec),
            text,
            is_final: false, // upgraded to true after the final pass (M3 job)
            model_id: Some(crate::stt::MODEL_ID.to_string()),
            speaker_name,
        };
        if let Err(e) = save_transcript_segment(&db, &row) {
            log::error!("[stt:{source}] save_transcript_segment failed: {e}");
        }

        // Also put in segments_out for the live display poll.
        segments_out.lock().unwrap().push(event);
    }

    log::info!("[stt:{source}] inference loop exited");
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

fn audio_fingerprint(samples: &[f32]) -> Vec<u8> {
    const BUCKETS: usize = 16;
    if samples.is_empty() {
        return vec![0u8; BUCKETS];
    }
    let block = (samples.len() / BUCKETS).max(1);
    let mut rms_vals = [0f32; BUCKETS];
    for (i, chunk) in samples.chunks(block).take(BUCKETS).enumerate() {
        let sum_sq: f32 = chunk.iter().map(|&s| s * s).sum();
        rms_vals[i] = (sum_sq / chunk.len() as f32).sqrt();
    }
    let peak = rms_vals.iter().cloned().fold(0f32, f32::max).max(1e-6);
    rms_vals.iter().map(|&v| ((v / peak) * 15.0).round() as u8).collect()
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

/// Encoder context for a live clip: sized to the clip instead of the full
/// 30 s window, which makes short clips several times faster to encode.
fn live_audio_ctx(sample_count: usize) -> i32 {
    let secs = sample_count as f64 / SAMPLE_RATE as f64;
    let frames = (secs * AUDIO_CTX_PER_SEC).ceil() as i32 + AUDIO_CTX_PAD;
    frames.clamp(MIN_AUDIO_CTX, MAX_AUDIO_CTX)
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

fn is_noise(text: &str) -> bool {
    let t = text.trim();
    if t.starts_with('[') || t.starts_with('(') { return true; }
    t.chars().filter(|c| c.is_alphabetic()).count() < 3
}

fn available_threads() -> i32 {
    std::thread::available_parallelism()
        .map(|n| (n.get() as i32).min(4))
        .unwrap_or(2)
}

#[cfg(test)]
mod model_check {
    use super::*;

    /// Transcribes a real WAV with the installed Whisper model. Run with:
    /// `WHISPER_MODEL=<model.bin> WHISPER_WAV=<16 kHz mono 16-bit wav>
    ///  cargo test --lib -- --ignored installed_model_transcribes -- --nocapture`
    #[test]
    #[ignore = "needs the downloaded Whisper model and a WAV file"]
    fn installed_model_transcribes() {
        let model = std::env::var("WHISPER_MODEL").expect("WHISPER_MODEL");
        let wav = std::fs::read(std::env::var("WHISPER_WAV").expect("WHISPER_WAV")).unwrap();
        // Find the "data" chunk; tools may add other chunks before it.
        let pos = wav.windows(4).position(|w| w == b"data").expect("data chunk") + 8;
        let samples: Vec<f32> = wav[pos..]
            .chunks_exact(2)
            .map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / i16::MAX as f32)
            .collect();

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
mod language_tests {
    use super::{live_audio_ctx, parse_languages, StickyLanguage, SAMPLE_RATE};

    fn langs(codes: &[&str]) -> Vec<String> {
        codes.iter().map(|c| c.to_string()).collect()
    }

    #[test]
    fn sizes_encoder_context_to_the_clip() {
        let rate = SAMPLE_RATE as usize;
        assert_eq!(live_audio_ctx(rate), 256);
        assert_eq!(live_audio_ctx(rate * 8), 464);
        assert_eq!(live_audio_ctx(rate * 40), 1500);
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
