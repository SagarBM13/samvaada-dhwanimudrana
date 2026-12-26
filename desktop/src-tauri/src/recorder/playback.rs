//! One audio file per meeting for listening back: the microphone and meeting
//! audio segments mixed onto a single timeline, the same timeline transcript
//! times use (segment `n` starts at `n * 30` seconds).
//!
//! The file is built on first request and rebuilt only when a segment is
//! newer than it, so it is never stale and costs nothing to ask for again.
//! It lives in the meeting's audio folder and goes with it when the meeting
//! is deleted.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use super::{wav, SEGMENT_SAMPLES};
use crate::storage::{list_audio_segments, session_audio_dir, Database};

pub const PLAYBACK_FILE: &str = "playback.wav";

/// Path of the meeting's listening file, building it if needed. `None` when
/// the meeting has no saved audio.
pub fn playback_file(db: &Database, session_id: &str) -> Result<Option<PathBuf>, String> {
    let mut by_seq: BTreeMap<i64, [Option<PathBuf>; 2]> = BTreeMap::new();
    for (slot, source) in ["microphone", "system_audio"].into_iter().enumerate() {
        for seg in list_audio_segments(db, session_id, source).map_err(|e| e.to_string())? {
            if seg.status == "complete" {
                by_seq.entry(seg.seq_num).or_default()[slot] = Some(PathBuf::from(seg.file_path));
            }
        }
    }
    if by_seq.is_empty() {
        return Ok(None);
    }

    let out = session_audio_dir(db, session_id).join(PLAYBACK_FILE);
    let newest_segment = by_seq.values().flatten().flatten().filter_map(|p| modified(p)).max();
    if let (Some(built), Some(newest)) = (modified(&out), newest_segment) {
        if built >= newest {
            return Ok(Some(out));
        }
    }

    let part = out.with_extension("wav.part");
    mix_into(&part, &by_seq).map_err(|e| format!("Couldn't prepare the recording for playback: {e}"))?;
    std::fs::rename(&part, &out).map_err(|e| format!("Couldn't prepare the recording for playback: {e}"))?;
    log::info!("[playback] built {} from {} segment slots", out.display(), by_seq.len());
    Ok(Some(out))
}

/// Writes every 30-second slot from 0 to the last one: both sources summed,
/// silence where neither has audio, so later audio keeps its timestamps.
fn mix_into(path: &Path, by_seq: &BTreeMap<i64, [Option<PathBuf>; 2]>) -> std::io::Result<()> {
    let last = by_seq.keys().next_back().copied().unwrap_or(0);
    let mut writer = wav::WavWriter::create(path)?;
    for seq in 0..=last {
        let slot = by_seq.get(&seq);
        let read = |i: usize| -> std::io::Result<Vec<f32>> {
            match slot.and_then(|s| s[i].as_deref()) {
                Some(p) => wav::read_samples(p),
                None => Ok(Vec::new()),
            }
        };
        let (mic, meeting) = (read(0)?, read(1)?);
        let len = if seq == last { mic.len().max(meeting.len()) } else { SEGMENT_SAMPLES };
        let mixed: Vec<f32> = (0..len)
            .map(|i| mic.get(i).copied().unwrap_or(0.0) + meeting.get(i).copied().unwrap_or(0.0))
            .collect();
        writer.push(&mixed)?;
    }
    writer.finish()
}

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::{insert_audio_segment, insert_session, update_audio_segment_complete, AudioSegmentRow, SessionRow};

    fn session(db: &Database, id: &str) {
        insert_session(db, &SessionRow {
            session_id: id.into(),
            status: "completed".into(),
            started_at: 0,
            ended_at: None,
            has_meeting_audio: true,
            duration_sec: None,
            chunk_count: None,
            live_segment_count: None,
            title: None,
            participants: vec![],
        })
        .unwrap();
    }

    fn segment(db: &Database, id: &str, source: &str, seq: i64, samples: &[f32]) {
        let dir = session_audio_dir(db, id);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(format!("{source}_{seq:06}.wav"));
        let mut w = wav::WavWriter::create(&path).unwrap();
        w.push(samples).unwrap();
        w.finish().unwrap();
        let row = insert_audio_segment(db, &AudioSegmentRow {
            session_id: id.into(),
            source: source.into(),
            seq_num: seq,
            file_path: path.to_string_lossy().into(),
            sha256: None,
            samples_count: samples.len() as i64,
            duration_sec: None,
            status: "complete".into(),
        })
        .unwrap();
        update_audio_segment_complete(db, row, samples.len() as i64, 0.0, "").unwrap();
    }

    #[test]
    fn mixes_sources_on_one_timeline_and_fills_gaps_with_silence() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("t.db")).unwrap();
        let id = "11111111-1111-4111-8111-111111111111";
        session(&db, id);
        assert_eq!(playback_file(&db, id).unwrap(), None, "no audio, nothing to play");

        segment(&db, id, "microphone", 0, &vec![0.25; SEGMENT_SAMPLES]);
        segment(&db, id, "system_audio", 0, &vec![0.25; SEGMENT_SAMPLES]);
        segment(&db, id, "system_audio", 2, &[0.5; 100]);

        let path = playback_file(&db, id).unwrap().unwrap();
        let out = wav::read_samples(&path).unwrap();
        assert_eq!(out.len(), 2 * SEGMENT_SAMPLES + 100);
        assert!((out[10] - 0.5).abs() < 0.001, "both sources are heard together");
        assert_eq!(out[SEGMENT_SAMPLES + 10], 0.0, "missing slot is silence");
        assert!((out[2 * SEGMENT_SAMPLES] - 0.5).abs() < 0.001, "later audio keeps its time");

        let built = modified(&path).unwrap();
        assert_eq!(playback_file(&db, id).unwrap(), Some(path.clone()));
        assert_eq!(modified(&path).unwrap(), built, "an up-to-date file is reused");
    }
}
