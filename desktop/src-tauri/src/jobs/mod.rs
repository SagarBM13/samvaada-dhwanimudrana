//! Background job runner — processes final_transcribe and (future) summarize jobs.
//!
//! The runner owns a single tokio task that polls the `jobs` table every 2 seconds.
//! When it claims a job it dispatches to the appropriate handler synchronously on a
//! blocking thread so Whisper inference doesn't block the async runtime.

use std::sync::Arc;
use tokio::time::{Duration, sleep};
use crate::storage::{
    Database, JobRow,
    claim_next_job, complete_job, fail_job,
    list_audio_segments, save_transcript_segment,
    get_transcript_segments, get_pending_note, update_note_status,
    TranscriptSegmentRow,
};
use crate::stt::SttProcessor;
use crate::speakers;
use crate::llm::{LlmClient, LlmProvider, local::LocalAi};

const POLL_INTERVAL: Duration = Duration::from_secs(2);
const MAX_ATTEMPTS: i64 = 3;

pub struct JobRunner;

impl JobRunner {
    /// Spawn the background poll task. Call once from `lib.rs` setup.
    /// Uses `tauri::async_runtime::spawn` so it works inside Tauri's `.setup()`
    /// closure, before the raw Tokio reactor is running.
    pub fn start(db: Database, stt: Arc<SttProcessor>, local_ai: Arc<LocalAi>) {
        tauri::async_runtime::spawn(async move {
            log::info!("[jobs] runner started");
            loop {
                sleep(POLL_INTERVAL).await;

                let claimed = match claim_next_job(&db) {
                    Ok(j) => j,
                    Err(e) => {
                        log::error!("[jobs] claim_next_job error: {e}");
                        continue;
                    }
                };

                let Some(job) = claimed else { continue };

                if job.attempts > MAX_ATTEMPTS {
                    let _ = fail_job(&db, job.id, "max attempts exceeded");
                    continue;
                }

                log::info!("[jobs] running job id={} type={} session={}", job.id, job.job_type, job.session_id);

                let job_id = job.id;
                let db2 = db.clone();
                let stt2 = Arc::clone(&stt);
                let local2 = Arc::clone(&local_ai);
                let result = tokio::task::spawn_blocking(move || {
                    dispatch(&job, &db2, &stt2, &local2)
                }).await;

                match result {
                    Ok(Ok(())) => {
                        log::info!("[jobs] job {job_id} complete");
                        let _ = complete_job(&db, job_id);
                    }
                    Ok(Err(e)) => {
                        log::error!("[jobs] job {job_id} failed: {e}");
                        let _ = fail_job(&db, job_id, &e);
                    }
                    Err(e) => {
                        log::error!("[jobs] job {job_id} panicked: {e}");
                        let _ = fail_job(&db, job_id, &e.to_string());
                    }
                }
            }
        });
    }
}

fn dispatch(job: &JobRow, db: &Database, stt: &SttProcessor, local_ai: &LocalAi) -> Result<(), String> {
    match job.job_type.as_str() {
        "final_transcribe" => run_final_transcribe(&job.session_id, db, stt),
        "summarize"        => run_summarize(&job.session_id, db, local_ai),
        other              => Err(format!("unknown job type: {other}")),
    }
}

/// Re-transcribe all stored WAV segments for a session using Whisper with
/// timestamps enabled. Saves results as `is_final = true` segments, which
/// the frontend can use to replace the live (is_final = false) segments.
fn run_final_transcribe(
    session_id: &str,
    db: &Database,
    stt: &SttProcessor,
) -> Result<(), String> {
    if !stt.is_model_loaded() {
        return Err("STT model not loaded".to_string());
    }

    for source in &["microphone", "system_audio"] {
        let segments = list_audio_segments(db, session_id, source)
            .map_err(|e| e.to_string())?;

        let complete: Vec<_> = segments.iter().filter(|s| s.status == "complete").collect();
        if complete.is_empty() { continue; }

        log::info!("[jobs:final_transcribe] session={session_id} source={source} segments={}", complete.len());

        for seg in &complete {
            let samples = read_wav_samples(&seg.file_path)?;
            if samples.is_empty() { continue; }

            let results = stt.transcribe_final(&samples, seg.seq_num as f64 * 30.0)
                .map_err(|e| e.to_string())?;

            for (text, start_sec, end_sec) in results {
                let speaker_name =
                    speakers::resolve_speaker_name(db, session_id, source, start_sec, end_sec);
                let row = TranscriptSegmentRow {
                    segment_id: format!("final_{session_id}_{source}_{:.3}", start_sec),
                    session_id: session_id.to_string(),
                    source: source.to_string(),
                    start_time_sec: start_sec,
                    end_time_sec: Some(end_sec),
                    text,
                    is_final: true,
                    model_id: Some(crate::stt::MODEL_ID.to_string()),
                    speaker_name,
                };
                save_transcript_segment(db, &row).map_err(|e| e.to_string())?;
            }
        }
    }

    Ok(())
}

/// Generate AI meeting notes for a session.
/// Finds the pending notes row, calls the LLM provider, and stores the result.
fn run_summarize(session_id: &str, db: &Database, local_ai: &LocalAi) -> Result<(), String> {
    let note = get_pending_note(db, session_id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("no pending notes row for session {session_id}"))?;

    // Mark as generating so the UI can show progress.
    update_note_status(db, note.id, "generating", None, None, None)
        .map_err(|e| e.to_string())?;

    let segments = get_transcript_segments(db, session_id)
        .map_err(|e| e.to_string())?;

    if segments.is_empty() {
        update_note_status(db, note.id, "failed", None, None, Some("no transcript segments found"))
            .map_err(|e| e.to_string())?;
        return Err("no transcript segments found".to_string());
    }

    // Prefix each line with who said it so the model can attribute decisions
    // and action-item owners.
    let transcript: String = segments.iter()
        .filter(|s| s.is_final)
        .map(|s| format!("{}: {}", speakers::display_label(&s.source, s.speaker_name.as_deref()), s.text))
        .collect::<Vec<_>>()
        .join("\n");

    log::info!("[jobs:summarize] session={session_id} provider={} words={}",
        note.provider, transcript.split_whitespace().count());

    // The local server lives only for this job; it stops when `_server` drops.
    let generated = LlmProvider::from_str(&note.provider).and_then(|provider| {
        let (client, _server) = match provider {
            LlmProvider::Local => {
                let server = local_ai.start_server()?;
                (LlmClient::local(server.base_url()), Some(server))
            }
            hosted => (LlmClient::hosted(hosted)?, None),
        };
        let json = client.generate_notes(&transcript)?;
        Ok((json, client.model_id()))
    });

    match generated {
        Ok((json, model_id)) => {
            update_note_status(db, note.id, "complete", Some(&json), Some(&model_id), None)
                .map_err(|e| e.to_string())?;
            Ok(())
        }
        Err(e) => {
            update_note_status(db, note.id, "failed", None, None, Some(&e))
                .map_err(|e2| e2.to_string())?;
            Err(e)
        }
    }
}

/// Read a 16-bit PCM WAV file and return f32 samples.
fn read_wav_samples(path: &str) -> Result<Vec<f32>, String> {
    let data = std::fs::read(path).map_err(|e| format!("read {path}: {e}"))?;
    if data.len() < 44 {
        return Ok(Vec::new());
    }
    // Skip 44-byte WAV header, decode i16 LE samples → f32
    let samples: Vec<f32> = data[44..]
        .chunks_exact(2)
        .map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / i16::MAX as f32)
        .collect();
    Ok(samples)
}
