use std::path::Path;
use std::sync::{Arc, Mutex, mpsc};
use std::thread::{self, JoinHandle};
use serde::Serialize;
use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};
use crate::stt::buffer::RollingBuffer;

const SAMPLE_RATE: usize = 16_000;
const WINDOW_SAMPLES: usize = 8 * SAMPLE_RATE;  // 8 seconds
const STRIDE_SAMPLES: usize = 6 * SAMPLE_RATE;  // 6 seconds (2s overlap)

#[derive(Debug, Serialize, Clone)]
pub struct TranscriptSegmentEvent {
    pub session_id: String,
    pub source: String,
    pub text: String,
    pub language: String,
    pub start_sec: f64,
    pub end_sec: f64,
}

#[derive(Debug, Serialize, Clone)]
pub struct SttModelProgressEvent {
    pub percent: u8,
}

struct InferenceRequest {
    samples: Vec<f32>,
    source: String,
    start_sec: f64,
    session_id: String,
}

struct InferenceThread {
    tx: mpsc::SyncSender<InferenceRequest>,
    segments_out: Arc<Mutex<Vec<TranscriptSegmentEvent>>>,
    #[allow(dead_code)]
    handle: JoinHandle<()>,
}

struct ActiveSession {
    session_id: String,
    mic_buffer: RollingBuffer,
    sys_buffer: RollingBuffer,
    /// Seconds of mic audio consumed — used to timestamp windows.
    mic_elapsed_sec: f64,
}

struct Inner {
    ctx: Option<Arc<WhisperContext>>,
    inference: Option<InferenceThread>,
    session: Option<ActiveSession>,
    // Preserved across pause/stop so resume continues at the right timestamp.
    paused_session_id: Option<String>,
    paused_elapsed_sec: f64,
}

pub struct SttProcessor(Mutex<Inner>);

// WhisperContext is internally thread-safe (read-only after load, mutable state per-thread).
unsafe impl Send for SttProcessor {}
unsafe impl Sync for SttProcessor {}

impl SttProcessor {
    pub fn new() -> Self {
        SttProcessor(Mutex::new(Inner {
            ctx: None,
            inference: None,
            session: None,
            paused_session_id: None,
            paused_elapsed_sec: 0.0,
        }))
    }

    pub fn is_model_loaded(&self) -> bool {
        self.0.lock().unwrap().ctx.is_some()
    }

    /// Load (or reload) the Whisper model and start the inference thread.
    /// Must be called from a blocking context (e.g. tokio::task::spawn_blocking).
    pub fn load_model(&self, model_path: &Path) -> Result<(), String> {
        let path_str = model_path
            .to_str()
            .ok_or_else(|| "Model path contains invalid UTF-8".to_string())?;

        log::info!("[stt] loading model from {path_str}");

        let ctx = WhisperContext::new_with_params(path_str, WhisperContextParameters::default())
            .map_err(|e| format!("Failed to load Whisper model: {e:?}"))?;

        let ctx_arc = Arc::new(ctx);
        let ctx_for_thread = Arc::clone(&ctx_arc);
        let (tx, rx) = mpsc::sync_channel::<InferenceRequest>(4);
        let segments_out: Arc<Mutex<Vec<TranscriptSegmentEvent>>> =
            Arc::new(Mutex::new(Vec::new()));
        let segments_out_clone = Arc::clone(&segments_out);

        let handle = thread::Builder::new()
            .name("whisper-inference".to_string())
            .spawn(move || inference_loop(ctx_for_thread, rx, segments_out_clone))
            .map_err(|e| e.to_string())?;

        let mut inner = self.0.lock().unwrap();
        inner.inference = None;
        inner.ctx = Some(ctx_arc);
        inner.inference = Some(InferenceThread { tx, segments_out, handle });

        log::info!("[stt] model loaded, inference thread started");
        Ok(())
    }

    /// Drain and return all pending transcript segments (called by the poll command).
    pub fn drain_segments(&self) -> Vec<TranscriptSegmentEvent> {
        let inner = self.0.lock().unwrap();
        match inner.inference.as_ref() {
            Some(inf) => std::mem::take(&mut inf.segments_out.lock().unwrap()),
            None => vec![],
        }
    }

    /// Activate a session so audio callbacks route to the inference thread.
    /// If resuming the same session that was just paused/stopped, timestamps continue from where they left off.
    pub fn start_session(&self, session_id: String) {
        let mut inner = self.0.lock().unwrap();
        let offset = if inner.paused_session_id.as_deref() == Some(&session_id) {
            inner.paused_elapsed_sec
        } else {
            0.0
        };
        // Consumed — clear so the next start_session for a different ID starts fresh.
        inner.paused_session_id = None;
        inner.paused_elapsed_sec = 0.0;

        // Drop any pending segments for this session so the frontend's DB-loaded
        // history is not duplicated by stale in-queue results from the previous run.
        if let Some(inf) = inner.inference.as_ref() {
            inf.segments_out
                .lock()
                .unwrap()
                .retain(|s| s.session_id != session_id);
        }

        inner.session = Some(ActiveSession {
            session_id,
            mic_buffer: RollingBuffer::new(WINDOW_SAMPLES, STRIDE_SAMPLES),
            sys_buffer: RollingBuffer::new(WINDOW_SAMPLES, STRIDE_SAMPLES),
            mic_elapsed_sec: offset,
        });
        log::info!("[stt] session started, offset={offset:.1}s");
    }

    /// Flush remaining audio as a final window, then deactivate the session.
    /// Elapsed time is preserved so a subsequent start_session for the same ID resumes at the right timestamp.
    pub fn stop_session(&self) {
        let mut inner = self.0.lock().unwrap();

        // Extract session info before any mutable borrows to satisfy the borrow checker.
        let saved = inner.session.as_ref().map(|s| (s.session_id.clone(), s.mic_elapsed_sec));

        let maybe_tx = inner.inference.as_ref().map(|i| i.tx.clone());

        if let (Some(tx), Some(sess)) = (maybe_tx, inner.session.as_mut()) {
            if let Some(window) = sess.mic_buffer.flush() {
                let start = (sess.mic_elapsed_sec
                    - window.len() as f64 / SAMPLE_RATE as f64)
                    .max(0.0);
                let _ = tx.try_send(InferenceRequest {
                    samples: window,
                    source: "microphone".to_string(),
                    start_sec: start,
                    session_id: sess.session_id.clone(),
                });
            }
        }

        inner.session = None;

        // Save elapsed time so the next start_session for the same ID continues at the right timestamp.
        if let Some((sid, elapsed)) = saved {
            inner.paused_session_id = Some(sid);
            inner.paused_elapsed_sec = elapsed;
        }
    }

    pub fn add_mic_audio(&self, samples: &[f32]) {
        let mut inner = self.0.lock().unwrap();

        // Clone sender first to release the immutable borrow before taking a mutable one.
        let tx = match inner.inference.as_ref() {
            Some(inf) => inf.tx.clone(),
            None => return,
        };
        let sess = match inner.session.as_mut() {
            Some(s) => s,
            None => return,
        };

        sess.mic_elapsed_sec += samples.len() as f64 / SAMPLE_RATE as f64;

        if let Some(window) = sess.mic_buffer.push(samples) {
            let start = (sess.mic_elapsed_sec
                - WINDOW_SAMPLES as f64 / SAMPLE_RATE as f64)
                .max(0.0);
            // try_send drops windows when inference lags — never blocks the audio thread.
            let _ = tx.try_send(InferenceRequest {
                samples: window,
                source: "microphone".to_string(),
                start_sec: start,
                session_id: sess.session_id.clone(),
            });
        }
    }

    pub fn add_sys_audio(&self, samples: &[f32]) {
        let mut inner = self.0.lock().unwrap();

        let tx = match inner.inference.as_ref() {
            Some(inf) => inf.tx.clone(),
            None => return,
        };
        let sess = match inner.session.as_mut() {
            Some(s) => s,
            None => return,
        };

        let elapsed = sess.mic_elapsed_sec;

        if let Some(window) = sess.sys_buffer.push(samples) {
            let start = (elapsed - WINDOW_SAMPLES as f64 / SAMPLE_RATE as f64).max(0.0);
            let _ = tx.try_send(InferenceRequest {
                samples: window,
                source: "system_audio".to_string(),
                start_sec: start,
                session_id: sess.session_id.clone(),
            });
        }
    }
}

fn inference_loop(
    ctx: Arc<WhisperContext>,
    rx: mpsc::Receiver<InferenceRequest>,
    segments_out: Arc<Mutex<Vec<TranscriptSegmentEvent>>>,
) {
    let mut state = match ctx.create_state() {
        Ok(s) => s,
        Err(e) => {
            log::error!("[stt] failed to create whisper state: {e:?}");
            return;
        }
    };

    log::info!("[stt] inference loop ready");

    loop {
        let req = match rx.recv() {
            Ok(r) => r,
            Err(_) => break, // channel closed — processor dropped or model reloaded
        };

        // Skip silent/near-silent windows — prevents Whisper hallucinations on background noise.
        if rms(&req.samples) < 0.008 {
            continue;
        }

        let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 0 });
        params.set_language(None);
        params.set_print_special(false);
        params.set_print_progress(false);
        params.set_print_realtime(false);
        params.set_print_timestamps(false);
        params.set_n_threads(available_threads());
        // Suppress non-speech tokens like [MUSIC], (applause), (audience chattering).
        params.set_suppress_nst(true);
        // Suppress blank/silence outputs.
        params.set_suppress_blank(true);
        // Raise no-speech threshold so quiet/empty windows are dropped earlier.
        params.set_no_speech_thold(0.6);

        if let Err(e) = state.full(params, &req.samples) {
            log::error!("[stt] inference error: {e:?}");
            continue;
        }

        let n = match state.full_n_segments() {
            Ok(n) => n,
            Err(e) => {
                log::error!("[stt] {e:?}");
                continue;
            }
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

        log::info!(
            "[stt] {} start={:.1}s \"{}\"",
            req.source,
            req.start_sec,
            text.chars().take(60).collect::<String>()
        );

        let language = detect_language(&text).to_string();

        segments_out.lock().unwrap().push(TranscriptSegmentEvent {
            session_id: req.session_id,
            source: req.source,
            text,
            language,
            start_sec: req.start_sec,
            end_sec: req.start_sec + WINDOW_SAMPLES as f64 / SAMPLE_RATE as f64,
        });
    }

    log::info!("[stt] inference loop exited");
}

/// Detect language from transcript text by checking Unicode script ranges.
fn detect_language(text: &str) -> &'static str {
    let devanagari = text.chars().filter(|c| matches!(c, '\u{0900}'..='\u{097F}')).count();
    let kannada    = text.chars().filter(|c| matches!(c, '\u{0C80}'..='\u{0CFF}')).count();
    let latin      = text.chars().filter(|c| c.is_ascii_alphabetic()).count();

    if kannada > devanagari && kannada > latin { "kn" }
    else if devanagari > latin { "hi" }
    else { "en" }
}

/// Root-mean-square energy of an audio window.
fn rms(samples: &[f32]) -> f32 {
    if samples.is_empty() { return 0.0; }
    let sum_sq: f32 = samples.iter().map(|&s| s * s).sum();
    (sum_sq / samples.len() as f32).sqrt()
}

/// Returns true for Whisper outputs that are noise, not real speech.
fn is_noise(text: &str) -> bool {
    let t = text.trim();

    // Bracket/paren annotations: [BLANK_AUDIO], [MUSIC], (crying), (applause), etc.
    if t.starts_with('[') || t.starts_with('(') {
        return true;
    }

    // Fewer than 3 alphabetic characters — likely punctuation or a single phoneme.
    let alpha_count = t.chars().filter(|c| c.is_alphabetic()).count();
    if alpha_count < 3 {
        return true;
    }

    false
}

fn available_threads() -> i32 {
    std::thread::available_parallelism()
        .map(|n| (n.get() as i32).min(4))
        .unwrap_or(2)
}
