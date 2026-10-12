use std::path::Path;
use std::sync::{Arc, Mutex, mpsc};
use std::thread::{self, JoinHandle};
use serde::Serialize;
use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};
use crate::stt::buffer::VadBuffer;

const SAMPLE_RATE: usize = 16_000;

#[derive(Debug, Serialize, Clone)]
pub struct TranscriptSegmentEvent {
    pub session_id: String,
    pub source: String,
    pub text: String,
    pub language: String,
    pub start_sec: f64,
    pub end_sec: f64,
    /// 16-bucket normalized energy fingerprint of the audio window.
    /// Two segments with Hamming distance ≤ 3 over 16 buckets are likely the same speech.
    pub audio_fp: Vec<u8>,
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
    segments_out: Arc<Mutex<Vec<TranscriptSegmentEvent>>>,
    #[allow(dead_code)]
    handle: JoinHandle<()>,
}

impl InferenceThread {
    fn spawn(
        source: &'static str,
        ctx: Arc<WhisperContext>,
    ) -> Result<Self, String> {
        let (tx, rx) = mpsc::sync_channel::<InferenceRequest>(4);
        let segments_out: Arc<Mutex<Vec<TranscriptSegmentEvent>>> =
            Arc::new(Mutex::new(Vec::new()));
        let segments_out_clone = Arc::clone(&segments_out);

        let handle = thread::Builder::new()
            .name(format!("whisper-{source}"))
            .spawn(move || inference_loop(source, ctx, rx, segments_out_clone))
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
    /// Dedicated inference thread for microphone audio.
    mic_thread: Option<InferenceThread>,
    /// Dedicated inference thread for system (meeting) audio.
    sys_thread: Option<InferenceThread>,
    session: Option<ActiveSession>,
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

    /// Load (or reload) the Whisper model and start two independent inference threads.
    /// Must be called from a blocking context (e.g. tokio::task::spawn_blocking).
    pub fn load_model(&self, model_path: &Path) -> Result<(), String> {
        let path_str = model_path
            .to_str()
            .ok_or_else(|| "Model path contains invalid UTF-8".to_string())?;

        log::info!("[stt] loading model from {path_str}");

        let ctx = WhisperContext::new_with_params(path_str, WhisperContextParameters::default())
            .map_err(|e| format!("Failed to load Whisper model: {e:?}"))?;

        let ctx_arc = Arc::new(ctx);

        // Each thread gets its own WhisperState created from the shared (read-only) context.
        let mic_thread = InferenceThread::spawn("microphone", Arc::clone(&ctx_arc))?;
        let sys_thread = InferenceThread::spawn("system_audio", Arc::clone(&ctx_arc))?;

        let mut inner = self.0.lock().unwrap();
        inner.mic_thread = None;
        inner.sys_thread = None;
        inner.ctx = Some(ctx_arc);
        inner.mic_thread = Some(mic_thread);
        inner.sys_thread = Some(sys_thread);

        log::info!("[stt] model loaded — mic and system_audio inference threads started");
        Ok(())
    }

    /// Drain and return all pending transcript segments from both pipelines.
    pub fn drain_segments(&self) -> Vec<TranscriptSegmentEvent> {
        let inner = self.0.lock().unwrap();
        let mut out = Vec::new();
        if let Some(t) = &inner.mic_thread { out.extend(t.drain()); }
        if let Some(t) = &inner.sys_thread { out.extend(t.drain()); }
        out
    }

    /// Activate a session so audio callbacks route to the inference threads.
    pub fn start_session(&self, session_id: String) {
        let mut inner = self.0.lock().unwrap();
        let offset = if inner.paused_session_id.as_deref() == Some(&session_id) {
            inner.paused_elapsed_sec
        } else {
            0.0
        };
        inner.paused_session_id = None;
        inner.paused_elapsed_sec = 0.0;

        // Drop stale in-flight segments for this session so DB-loaded history isn't duplicated.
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

    /// Flush remaining audio and deactivate the session.
    pub fn stop_session(&self) {
        let mut inner = self.0.lock().unwrap();

        let saved = inner.session.as_ref().map(|s| (s.session_id.clone(), s.mic_elapsed_sec));

        let mic_tx = inner.mic_thread.as_ref().map(|t| t.tx.clone());
        let sys_tx = inner.sys_thread.as_ref().map(|t| t.tx.clone());

        if let Some(sess) = inner.session.as_mut() {
            if let (Some(tx), Some(utterance)) = (mic_tx, sess.mic_buffer.flush()) {
                let duration = utterance.len() as f64 / SAMPLE_RATE as f64;
                let start = (sess.mic_elapsed_sec - duration).max(0.0);
                let fp = audio_fingerprint(&utterance);
                let _ = tx.try_send(InferenceRequest {
                    samples: utterance,
                    start_sec: start,
                    session_id: sess.session_id.clone(),
                    audio_fp: fp,
                });
            }
            if let (Some(tx), Some(utterance)) = (sys_tx, sess.sys_buffer.flush()) {
                let duration = utterance.len() as f64 / SAMPLE_RATE as f64;
                let start = (sess.sys_elapsed_sec - duration).max(0.0);
                let fp = audio_fingerprint(&utterance);
                let _ = tx.try_send(InferenceRequest {
                    samples: utterance,
                    start_sec: start,
                    session_id: sess.session_id.clone(),
                    audio_fp: fp,
                });
            }
        }

        inner.session = None;

        if let Some((sid, elapsed)) = saved {
            inner.paused_session_id = Some(sid);
            inner.paused_elapsed_sec = elapsed;
        }
    }

    pub fn add_mic_audio(&self, samples: &[f32]) {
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

        if let Some(utterance) = sess.mic_buffer.push(samples) {
            let duration = utterance.len() as f64 / SAMPLE_RATE as f64;
            let start = (sess.mic_elapsed_sec - duration).max(0.0);
            let fp = audio_fingerprint(&utterance);
            let _ = tx.try_send(InferenceRequest {
                samples: utterance,
                start_sec: start,
                session_id: sess.session_id.clone(),
                audio_fp: fp,
            });
        }
    }

    pub fn add_sys_audio(&self, samples: &[f32]) {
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

        if let Some(utterance) = sess.sys_buffer.push(samples) {
            let duration = utterance.len() as f64 / SAMPLE_RATE as f64;
            let start = (sess.sys_elapsed_sec - duration).max(0.0);
            let fp = audio_fingerprint(&utterance);
            let _ = tx.try_send(InferenceRequest {
                samples: utterance,
                start_sec: start,
                session_id: sess.session_id.clone(),
                audio_fp: fp,
            });
        }
    }
}

fn inference_loop(
    source: &'static str,
    ctx: Arc<WhisperContext>,
    rx: mpsc::Receiver<InferenceRequest>,
    segments_out: Arc<Mutex<Vec<TranscriptSegmentEvent>>>,
) {
    let mut state = match ctx.create_state() {
        Ok(s) => s,
        Err(e) => {
            log::error!("[stt:{source}] failed to create whisper state: {e:?}");
            return;
        }
    };

    log::info!("[stt:{source}] inference loop ready");

    loop {
        let req = match rx.recv() {
            Ok(r) => r,
            Err(_) => break,
        };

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
        params.set_suppress_nst(true);
        params.set_suppress_blank(true);
        params.set_no_speech_thold(0.6);

        if let Err(e) = state.full(params, &req.samples) {
            log::error!("[stt:{source}] inference error: {e:?}");
            continue;
        }

        let n = match state.full_n_segments() {
            Ok(n) => n,
            Err(e) => {
                log::error!("[stt:{source}] {e:?}");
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
            "[stt:{source}] start={:.1}s \"{}\"",
            req.start_sec,
            text.chars().take(60).collect::<String>()
        );

        let language = detect_language(&text).to_string();

        let duration_sec = req.samples.len() as f64 / SAMPLE_RATE as f64;
        segments_out.lock().unwrap().push(TranscriptSegmentEvent {
            session_id: req.session_id,
            source: source.to_string(),
            text,
            language,
            start_sec: req.start_sec,
            end_sec: req.start_sec + duration_sec,
            audio_fp: req.audio_fp,
        });
    }

    log::info!("[stt:{source}] inference loop exited");
}

/// Coarse 16-bucket normalized energy fingerprint of an audio window.
///
/// Splits the window into 16 equal blocks, computes RMS per block, normalises
/// by the peak block (so capture-level differences cancel out), then quantises
/// each bucket to 0-15.  Two fingerprints with Hamming distance ≤ 3 are
/// treated as the same speech by the frontend deduplicator.
fn audio_fingerprint(samples: &[f32]) -> Vec<u8> {
    const BUCKETS: usize = 16;
    let block = (samples.len() / BUCKETS).max(1);
    let mut rms_vals = [0f32; BUCKETS];

    for (i, chunk) in samples.chunks(block).take(BUCKETS).enumerate() {
        let sum_sq: f32 = chunk.iter().map(|&s| s * s).sum();
        rms_vals[i] = (sum_sq / chunk.len() as f32).sqrt();
    }

    let peak = rms_vals.iter().cloned().fold(0f32, f32::max).max(1e-6);
    rms_vals.iter().map(|&v| ((v / peak) * 15.0).round() as u8).collect()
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
    if t.starts_with('[') || t.starts_with('(') {
        return true;
    }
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
