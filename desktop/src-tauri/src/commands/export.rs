use tauri::State;
use crate::speakers::display_label;
use crate::storage::{
    Database, get_transcript_segments, load_audio_chunks,
    get_meeting, list_notes, get_session,
};

#[tauri::command]
pub async fn cmd_export_transcript(
    db: State<'_, Database>,
    session_id: String,
    format: String,
) -> Result<String, String> {
    let segments = get_transcript_segments(&db, &session_id).map_err(|e| e.to_string())?;

    match format.as_str() {
        "txt" => {
            let text = segments
                .iter()
                .filter(|s| s.is_final)
                .map(|s| {
                    let mins = (s.start_time_sec / 60.0) as u32;
                    let secs = (s.start_time_sec % 60.0) as u32;
                    let who = display_label(&s.source, s.speaker_name.as_deref());
                    format!("[{mins:02}:{secs:02}] {who}: {}", s.text)
                })
                .collect::<Vec<_>>()
                .join("\n");
            Ok(text)
        }
        "json" => {
            serde_json::to_string_pretty(&segments).map_err(|e| e.to_string())
        }
        _ => Err(format!("Unsupported format: {format}")),
    }
}

#[tauri::command]
pub async fn cmd_export_audio(
    db: State<'_, Database>,
    session_id: String,
    source: String,
) -> Result<Vec<u8>, String> {
    // Load all audio chunks for the given session+source
    let chunks = load_audio_chunks(&db, &session_id, &source, -1, usize::MAX)
        .map_err(|e| e.to_string())?;

    let samples: Vec<f32> = chunks.into_iter().flat_map(|(_, s)| s).collect();

    // Encode as WAV (PCM 16-bit, 16 kHz, mono)
    let wav_bytes = encode_wav_pcm16(&samples, 16_000);
    Ok(wav_bytes)
}

/// Export a session as a full Markdown document: title + transcript + AI notes.
#[tauri::command]
pub async fn cmd_export_markdown(
    db: State<'_, Database>,
    session_id: String,
) -> Result<String, String> {
    let session = get_session(&db, &session_id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("session not found: {session_id}"))?;

    let meeting = get_meeting(&db, &session_id).map_err(|e| e.to_string())?;
    let title   = meeting.and_then(|m| m.title).unwrap_or_else(|| "Meeting".to_string());

    let started = chrono_format(session.started_at / 1000);
    let duration = session.duration_sec.map(|d| {
        let m = (d / 60.0) as u32;
        let s = (d % 60.0) as u32;
        format!("{m}m {s}s")
    }).unwrap_or_else(|| "unknown".to_string());

    let segments = get_transcript_segments(&db, &session_id)
        .map_err(|e| e.to_string())?;

    let mut md = String::new();
    md.push_str(&format!("# {title}\n\n"));
    md.push_str(&format!("**Date**: {started}  \n**Duration**: {duration}\n\n---\n\n"));
    md.push_str("## Transcript\n\n");

    for seg in segments.iter().filter(|s| s.is_final) {
        let mins = (seg.start_time_sec / 60.0) as u32;
        let secs = (seg.start_time_sec % 60.0) as u32;
        let src  = if seg.source == "microphone" { "🎤" } else { "🔊" };
        let who  = display_label(&seg.source, seg.speaker_name.as_deref());
        md.push_str(&format!("[{mins:02}:{secs:02}] {src} **{who}:** {}\n\n", seg.text));
    }

    // Append the latest complete notes if present.
    let notes = list_notes(&db, &session_id).map_err(|e| e.to_string())?;
    if let Some(note) = notes.into_iter().find(|n| n.status == "complete") {
        if let Some(json_str) = &note.summary_json {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(json_str) {
                md.push_str("\n---\n\n## AI Notes\n\n");

                if let Some(summary) = v["summary"].as_str() {
                    md.push_str(&format!("### Summary\n\n{summary}\n\n"));
                }
                if let Some(arr) = v["decisions"].as_array() {
                    if !arr.is_empty() {
                        md.push_str("### Decisions\n\n");
                        for d in arr {
                            if let Some(s) = d.as_str() {
                                md.push_str(&format!("- {s}\n"));
                            }
                        }
                        md.push('\n');
                    }
                }
                if let Some(arr) = v["action_items"].as_array() {
                    if !arr.is_empty() {
                        md.push_str("### Action Items\n\n");
                        for item in arr {
                            let task  = item["task"].as_str().unwrap_or("");
                            let owner = item["owner"].as_str().unwrap_or("unassigned");
                            md.push_str(&format!("- [ ] {task} *(Owner: {owner})*\n"));
                        }
                        md.push('\n');
                    }
                }
                if let Some(arr) = v["open_questions"].as_array() {
                    if !arr.is_empty() {
                        md.push_str("### Open Questions\n\n");
                        for q in arr {
                            if let Some(s) = q.as_str() {
                                md.push_str(&format!("- {s}\n"));
                            }
                        }
                        md.push('\n');
                    }
                }

                md.push_str(&format!(
                    "*Generated by {} · {}*\n",
                    note.model_id.as_deref().unwrap_or("unknown model"),
                    note.provider
                ));
            }
        }
    }

    Ok(md)
}

fn chrono_format(unix_secs: i64) -> String {
    // Simple formatting — avoids pulling in chrono just for this.
    use std::time::{Duration, UNIX_EPOCH};
    let dt = UNIX_EPOCH + Duration::from_secs(unix_secs as u64);
    let secs = dt.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    // Days since epoch → human date (good enough for file metadata display).
    let days = secs / 86400;
    let year = 1970 + days / 365;
    let doy  = days % 365;
    let month_days = [31u64, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    let mut rem = doy;
    let mut month = 1u64;
    for &md in &month_days {
        if rem < md { break; }
        rem -= md;
        month += 1;
    }
    let day = rem + 1;
    let time_of_day = secs % 86400;
    let hour = time_of_day / 3600;
    let min  = (time_of_day % 3600) / 60;
    format!("{year}-{month:02}-{day:02} {hour:02}:{min:02}")
}

/// Encode Float32 samples as a 16-bit PCM WAV file.
fn encode_wav_pcm16(samples: &[f32], sample_rate: u32) -> Vec<u8> {
    let num_samples = samples.len() as u32;
    let data_len = num_samples * 2;
    let mut out = Vec::with_capacity(44 + data_len as usize);

    // RIFF header
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVE");

    // fmt chunk
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());    // chunk size
    out.extend_from_slice(&1u16.to_le_bytes());     // PCM
    out.extend_from_slice(&1u16.to_le_bytes());     // mono
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&(sample_rate * 2).to_le_bytes()); // byte rate
    out.extend_from_slice(&2u16.to_le_bytes());     // block align
    out.extend_from_slice(&16u16.to_le_bytes());    // bits per sample

    // data chunk
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for &s in samples {
        let clamped = (s * i16::MAX as f32).clamp(i16::MIN as f32, i16::MAX as f32) as i16;
        out.extend_from_slice(&clamped.to_le_bytes());
    }

    out
}
