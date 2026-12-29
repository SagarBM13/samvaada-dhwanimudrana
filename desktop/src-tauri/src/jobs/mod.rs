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
    list_audio_segments, replace_final_segments,
    get_meeting_transcript, get_pending_note, update_note_status,
    get_session, get_user_notes, get_setting,
    TranscriptSegmentRow,
};
use crate::stt::SttProcessor;
use crate::speakers;
use crate::llm::{LlmClient, LlmProvider, NotesInput, local::LocalAi, transcript};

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
        let path = db.app_data_dir().join("models").join(crate::stt::MODEL_FILE_NAME);
        if !crate::stt::MODEL.is_installed(&path) {
            return Err("The speech model isn't downloaded yet. Start a recording once to download it, then redo the transcript.".into());
        }
        stt.load_model(&path, db.clone())?;
    }

    let languages = crate::stt::processor::transcription_languages(db);
    let mut rows = Vec::new();
    for source in &["microphone", "system_audio"] {
        let segments = list_audio_segments(db, session_id, source)
            .map_err(|e| e.to_string())?;

        let complete: Vec<_> = segments.iter().filter(|s| s.status == "complete").collect();
        if complete.is_empty() { continue; }

        log::info!("[jobs:final_transcribe] session={session_id} source={source} segments={}", complete.len());

        for seg in &complete {
            let samples = crate::recorder::wav::read_samples(std::path::Path::new(&seg.file_path))
                .map_err(|e| format!("read {}: {e}", seg.file_path))?;
            if samples.is_empty() { continue; }

            let results = stt.transcribe_final(&samples, seg.seq_num as f64 * 30.0, &languages)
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
                rows.push(row);
            }
        }
    }

    let rows = without_speaker_echoes(rows);
    replace_final_segments(db, session_id, &rows).map_err(|e| e.to_string())
}

/// Drops microphone lines that only repeat the far side heard through the speakers.
fn without_speaker_echoes(rows: Vec<TranscriptSegmentRow>) -> Vec<TranscriptSegmentRow> {
    let heard = |r: &TranscriptSegmentRow| crate::stt::bleed::Heard {
        text: r.text.clone(),
        start_sec: r.start_time_sec,
        end_sec: r.end_time_sec.unwrap_or(r.start_time_sec),
    };
    let system: Vec<_> = rows.iter().filter(|r| r.source == "system_audio").map(heard).collect();
    rows.into_iter()
        .filter(|r| r.source != "microphone" || !crate::stt::bleed::is_echo(&heard(r), &system))
        .collect()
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

    let segments = get_meeting_transcript(db, session_id)
        .map_err(|e| e.to_string())?;

    if segments.is_empty() {
        update_note_status(db, note.id, "failed", None, None, Some("no transcript segments found"))
            .map_err(|e| e.to_string())?;
        return Err("no transcript segments found".to_string());
    }

    let lines: Vec<transcript::Line> = segments
        .iter()
        .map(|s| transcript::Line {
            source: &s.source,
            speaker_name: s.speaker_name.as_deref(),
            text: &s.text,
        })
        .collect();
    let session = get_session(db, session_id).map_err(|e| e.to_string())?;
    let input = NotesInput {
        title: session
            .as_ref()
            .and_then(|s| s.title.clone())
            .filter(|t| !t.trim().is_empty())
            .unwrap_or_else(|| "Untitled meeting".into()),
        date: session
            .as_ref()
            .map(|s| crate::commands::export::chrono_format(s.started_at / 1000))
            .unwrap_or_default(),
        my_name: get_setting(db, speakers::SELF_NAME_KEY)
            .ok()
            .flatten()
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| "the note-taker".into()),
        participants: transcript::participants(&lines),
        user_notes: get_user_notes(db, session_id).map_err(|e| e.to_string())?,
        turns: transcript::speaker_turns(&lines),
        template: note.template.as_deref().and_then(crate::llm::prompts::template),
    };

    log::info!("[jobs:summarize] session={session_id} provider={} turns={}",
        note.provider, input.turns.len());

    // The local server lives only for this job; it stops when `_server` drops.
    let generated = LlmProvider::from_str(&note.provider).and_then(|provider| {
        let (client, _server) = match provider {
            LlmProvider::Local => {
                let server = local_ai.start_server()?;
                (LlmClient::local(server.base_url(), server.model_id()), Some(server))
            }
            other => (LlmClient::configured(db, other)?, None),
        };
        let notes = client.generate_notes(&input)?;
        Ok((notes, client.model_id()))
    });

    match generated {
        Ok((notes, model_id)) => {
            update_note_status(db, note.id, "complete", Some(&notes), Some(&model_id), None)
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



#[cfg(test)]
mod speaker_echo_tests {
    use super::without_speaker_echoes;
    use crate::storage::TranscriptSegmentRow;

    fn row(source: &str, text: &str, start: f64, end: f64) -> TranscriptSegmentRow {
        TranscriptSegmentRow {
            segment_id: format!("{source}{start}"),
            session_id: "m1".into(),
            source: source.into(),
            start_time_sec: start,
            end_time_sec: Some(end),
            text: text.into(),
            is_final: true,
            model_id: None,
            speaker_name: None,
        }
    }

    #[test]
    fn final_transcript_keeps_one_copy_of_the_far_side() {
        let rows = vec![
            row("system_audio", "And how is little Lily doing?", 80.8, 84.0),
            row("microphone", "And how is little Lily doing?", 80.8, 84.1),
            row("microphone", "She is doing good.", 94.8, 96.5),
        ];
        let kept: Vec<_> = without_speaker_echoes(rows).into_iter().map(|r| (r.source, r.text)).collect();
        assert_eq!(kept, vec![
            ("system_audio".to_string(), "And how is little Lily doing?".to_string()),
            ("microphone".to_string(), "She is doing good.".to_string()),
        ]);
    }
}
