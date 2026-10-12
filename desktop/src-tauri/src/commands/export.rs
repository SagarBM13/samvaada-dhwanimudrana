use tauri::State;
use crate::storage::{Database, get_transcript_segments, load_audio_chunks};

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
                    format!("[{mins:02}:{secs:02}] {}", s.text)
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
