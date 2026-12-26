//! Durable audio recording — tees live audio to rolling WAV segment files.
//!
//! Each `SegmentWriter` owns one open WAV file. When `SEGMENT_SAMPLES` samples
//! have been pushed it calls `rotate`: the current file is finished + fsynced,
//! a manifest row is inserted into `audio_segments`, and a new file is opened.
//!
//! The `RecorderManager` holds one `SegmentWriter` per active source and is
//! stored as managed Tauri state. `cmd_start_capture` clones an `Arc` to it and
//! passes it into the audio callback alongside the STT processor, so both receive
//! every frame.

pub mod import;
pub mod playback;
pub mod wav;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use sha2::{Digest, Sha256};

use crate::storage::{Database, AudioSegmentRow, insert_audio_segment, update_audio_segment_complete};

/// 30-second segments at 16 kHz.
pub const SEGMENT_SAMPLES: usize = 16_000 * 30;

// ── SegmentWriter ─────────────────────────────────────────────────────────────

struct OpenSegment {
    writer: wav::WavWriter,
    file_path: PathBuf,
    seq_num: i64,
    db_id: i64,
}

struct SegmentWriterInner {
    session_id: String,
    source: &'static str,
    sessions_dir: PathBuf,
    current: Option<OpenSegment>,
    next_seq: i64,
    /// Accumulated samples waiting to reach SEGMENT_SAMPLES.
    pending: Vec<f32>,
}

pub struct SegmentWriter(Mutex<SegmentWriterInner>);

impl SegmentWriter {
    pub fn new(session_id: &str, source: &'static str, sessions_dir: &Path) -> Self {
        SegmentWriter(Mutex::new(SegmentWriterInner {
            session_id: session_id.to_string(),
            source,
            sessions_dir: sessions_dir.to_path_buf(),
            current: None,
            next_seq: 0,
            pending: Vec::with_capacity(SEGMENT_SAMPLES),
        }))
    }

    /// Append samples. Rotates to a new segment file every SEGMENT_SAMPLES samples.
    pub fn push(&self, samples: &[f32], db: &Database) {
        let mut inner = self.0.lock().unwrap();
        inner.pending.extend_from_slice(samples);

        while inner.pending.len() >= SEGMENT_SAMPLES {
            let chunk: Vec<f32> = inner.pending.drain(..SEGMENT_SAMPLES).collect();
            if let Err(e) = inner.write_chunk(&chunk, db) {
                log::error!("[recorder:{}] write_chunk error: {e}", inner.source);
            }
        }
    }

    /// Flush the remaining pending samples as a final (short) segment.
    pub fn flush(&self, db: &Database) {
        let mut inner = self.0.lock().unwrap();
        if inner.pending.is_empty() {
            // Finish any open segment even with no new data
            if let Err(e) = inner.finish_current(db) {
                log::error!("[recorder:{}] flush finish error: {e}", inner.source);
            }
            return;
        }
        let remaining = std::mem::take(&mut inner.pending);
        if let Err(e) = inner.write_chunk(&remaining, db) {
            log::error!("[recorder:{}] flush write error: {e}", inner.source);
        }
        if let Err(e) = inner.finish_current(db) {
            log::error!("[recorder:{}] flush finish error: {e}", inner.source);
        }
    }
}

/// Finishes segments a previous run left open (it stopped, crashed or was
/// force-quit before closing them): repairs each file's header, records its
/// length and checksum, and marks it complete so transcripts and playback
/// include it. Segments with no audio are marked failed. Call at startup,
/// before anything records. Returns how many segments were finished.
pub fn finish_abandoned_segments(db: &Database) -> usize {
    let open = match crate::storage::list_writing_segments(db) {
        Ok(rows) => rows,
        Err(e) => {
            log::warn!("[recorder] could not list unfinished segments: {e}");
            return 0;
        }
    };
    let mut finished = 0;
    for (id, file_path) in open {
        let path = Path::new(&file_path);
        let result = wav::repair_header(path).and_then(|samples| {
            if samples == 0 {
                return Ok(None);
            }
            Ok(Some((samples, sha256_file(path)?)))
        });
        let outcome = match result {
            Ok(Some((samples, sha))) => {
                finished += 1;
                update_audio_segment_complete(db, id, samples as i64, samples as f64 / 16_000.0, &sha)
            }
            Ok(None) => crate::storage::mark_audio_segment_failed(db, id),
            Err(e) => {
                log::warn!("[recorder] unfinished segment {file_path} is unreadable: {e}");
                crate::storage::mark_audio_segment_failed(db, id)
            }
        };
        if let Err(e) = outcome {
            log::warn!("[recorder] could not update segment {file_path}: {e}");
        }
    }
    finished
}

impl SegmentWriterInner {
    fn segment_dir(&self) -> PathBuf {
        self.sessions_dir.join(&self.session_id)
    }

    fn write_chunk(&mut self, samples: &[f32], db: &Database) -> std::io::Result<()> {
        // Open a new file if needed
        if self.current.is_none() {
            self.open_new_segment(db)?;
        }

        let seg = self.current.as_mut().unwrap();
        seg.writer.push(samples)?;

        // If this chunk filled the segment, rotate
        if seg.writer.samples_written() as usize >= SEGMENT_SAMPLES {
            self.finish_current(db)?;
        }

        Ok(())
    }

    fn open_new_segment(&mut self, db: &Database) -> std::io::Result<()> {
        let dir = self.segment_dir();
        std::fs::create_dir_all(&dir)?;

        let seq = self.next_seq;
        let file_name = format!("{}_{:06}.wav", self.source, seq);
        let file_path = dir.join(&file_name);

        let writer = wav::WavWriter::create(&file_path)?;

        // Insert a 'writing' manifest row
        let row = AudioSegmentRow {
            session_id: self.session_id.clone(),
            source: self.source.to_string(),
            seq_num: seq,
            file_path: file_path.to_string_lossy().to_string(),
            sha256: None,
            samples_count: 0,
            duration_sec: None,
            status: "writing".to_string(),
        };
        let db_id = insert_audio_segment(db, &row).unwrap_or_else(|e| {
            log::error!("[recorder] insert_audio_segment failed: {e}");
            -1
        });

        self.current = Some(OpenSegment { writer, file_path, seq_num: seq, db_id });
        self.next_seq += 1;

        log::debug!("[recorder:{}] opened segment seq={seq} → {file_name}", self.source);
        Ok(())
    }

    fn finish_current(&mut self, db: &Database) -> std::io::Result<()> {
        let seg = match self.current.take() {
            Some(s) => s,
            None => return Ok(()),
        };

        let samples_written = seg.writer.samples_written();
        let duration_sec = samples_written as f64 / 16_000.0;
        let path = seg.file_path.clone();

        seg.writer.finish()?;

        // Compute SHA-256 for integrity verification
        let sha = sha256_file(&path).unwrap_or_default();

        if seg.db_id >= 0 {
            if let Err(e) = update_audio_segment_complete(
                db,
                seg.db_id,
                samples_written as i64,
                duration_sec,
                &sha,
            ) {
                log::error!("[recorder] update_audio_segment_complete failed: {e}");
            }
        }

        log::info!(
            "[recorder:{}] finished segment seq={} samples={} dur={:.1}s",
            self.source, seg.seq_num, samples_written, duration_sec
        );
        Ok(())
    }
}

fn sha256_file(path: &Path) -> std::io::Result<String> {
    let bytes = std::fs::read(path)?;
    let mut hasher = Sha256::new();
    hasher.update(&bytes);
    Ok(format!("{:x}", hasher.finalize()))
}

// ── RecorderManager ───────────────────────────────────────────────────────────

/// Holds active segment writers for a recording session.
/// Stored as managed Tauri state (behind Arc so it can be cloned into callbacks).
pub struct RecorderManager {
    inner: Mutex<Option<ActiveRecorder>>,
}

struct ActiveRecorder {
    mic: Arc<SegmentWriter>,
    system: Arc<SegmentWriter>,
}

impl RecorderManager {
    pub fn new() -> Self {
        RecorderManager { inner: Mutex::new(None) }
    }

    /// Start writers for a new session. `sessions_dir` is the parent directory
    /// for all sessions (e.g. `$APPDATA/meeting-recorder/sessions/`).
    pub fn start_session(&self, session_id: &str, sessions_dir: &Path) {
        let mic = Arc::new(SegmentWriter::new(session_id, "microphone", sessions_dir));
        let system = Arc::new(SegmentWriter::new(session_id, "system_audio", sessions_dir));
        *self.inner.lock().unwrap() = Some(ActiveRecorder { mic, system });
        log::info!("[recorder] started session {session_id}");
    }

    /// Flush and close all open segment files.
    pub fn stop_session(&self, db: &Database) {
        let active = self.inner.lock().unwrap().take();
        if let Some(a) = active {
            a.mic.flush(db);
            a.system.flush(db);
            log::info!("[recorder] session stopped — all segments flushed");
        }
    }

    /// Clone the mic writer Arc (for use inside an AudioCallback closure).
    pub fn mic_writer(&self) -> Option<Arc<SegmentWriter>> {
        self.inner.lock().unwrap().as_ref().map(|a| Arc::clone(&a.mic))
    }

    /// Clone the system writer Arc (for use inside an AudioCallback closure).
    pub fn system_writer(&self) -> Option<Arc<SegmentWriter>> {
        self.inner.lock().unwrap().as_ref().map(|a| Arc::clone(&a.system))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::{insert_session, list_audio_segments, SessionRow};

    fn db_with_session(dir: &Path, id: &str) -> Database {
        let db = Database::open(&dir.join("t.db")).unwrap();
        insert_session(&db, &SessionRow {
            session_id: id.into(),
            status: "completed".into(),
            started_at: 0,
            ended_at: None,
            has_meeting_audio: false,
            duration_sec: None,
            chunk_count: None,
            live_segment_count: None,
            title: None,
            participants: vec![],
        })
        .unwrap();
        db
    }

    #[test]
    fn stopping_finishes_the_last_short_segment() {
        let dir = tempfile::tempdir().unwrap();
        let id = "33333333-3333-4333-8333-333333333333";
        let db = db_with_session(dir.path(), id);
        let writer = SegmentWriter::new(id, "microphone", &crate::storage::sessions_dir(&db));
        writer.push(&vec![0.1; SEGMENT_SAMPLES + 8_000], &db);
        writer.flush(&db);

        let segments = list_audio_segments(&db, id, "microphone").unwrap();
        let summary: Vec<_> = segments.iter().map(|s| (s.status.as_str(), s.samples_count)).collect();
        assert_eq!(summary, vec![("complete", SEGMENT_SAMPLES as i64), ("complete", 8_000)]);
    }

    #[test]
    fn segments_left_open_by_an_earlier_run_are_finished_at_startup() {
        let dir = tempfile::tempdir().unwrap();
        let id = "44444444-4444-4444-8444-444444444444";
        let db = db_with_session(dir.path(), id);
        let writer = SegmentWriter::new(id, "system_audio", &crate::storage::sessions_dir(&db));
        writer.push(&vec![0.1; SEGMENT_SAMPLES + 4_000], &db);
        {
            let mut inner = writer.0.lock().unwrap();
            let pending = std::mem::take(&mut inner.pending);
            inner.write_chunk(&pending, &db).unwrap();
            drop(inner.current.take());
        }
        let empty = crate::storage::session_audio_dir(&db, id).join("system_audio_000009.wav");
        drop(wav::WavWriter::create(&empty).unwrap());
        crate::storage::insert_audio_segment(&db, &AudioSegmentRow {
            session_id: id.into(),
            source: "system_audio".into(),
            seq_num: 9,
            file_path: empty.to_string_lossy().into(),
            sha256: None,
            samples_count: 0,
            duration_sec: None,
            status: "writing".into(),
        })
        .unwrap();

        assert_eq!(finish_abandoned_segments(&db), 1);
        let segments = list_audio_segments(&db, id, "system_audio").unwrap();
        let summary: Vec<_> = segments.iter().map(|s| (s.seq_num, s.status.as_str(), s.samples_count)).collect();
        assert_eq!(summary, vec![(0, "complete", SEGMENT_SAMPLES as i64), (1, "complete", 4_000), (9, "failed", 0)]);
        let repaired = std::fs::read(&segments[1].file_path).unwrap();
        assert_eq!(u32::from_le_bytes(repaired[40..44].try_into().unwrap()), 8_000, "header now gives the data length");
        assert_eq!(finish_abandoned_segments(&db), 0, "nothing left to finish");
    }
}
