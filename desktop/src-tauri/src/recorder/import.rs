//! Turning an audio file into a meeting: the file is decoded, mixed to mono,
//! resampled to 16 kHz and written as the meeting's 30-second segments, the
//! same files a recording makes. Transcription and notes then work exactly as
//! for a recording.
//!
//! Imported audio is stored as meeting audio (`system_audio`): the app cannot
//! tell which voice was the user's, so no line is labelled "Me".

use std::fs::File;
use std::path::Path;

use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{DecoderOptions, CODEC_TYPE_NULL};
use symphonia::core::errors::Error as DecodeError;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

use super::SegmentWriter;
use crate::storage::Database;

pub const TARGET_RATE: u32 = 16_000;

/// File types offered in the import dialog.
pub const EXTENSIONS: [&str; 9] = ["mp3", "m4a", "mp4", "aac", "wav", "flac", "ogg", "oga", "caf"];

/// Decodes `path` into `session_id`'s audio segments. Returns the duration
/// in seconds. Error messages are written for the person using the app.
pub fn import_file(db: &Database, sessions_dir: &Path, session_id: &str, path: &Path) -> Result<f64, String> {
    let unreadable = |e: DecodeError| format!("This file can't be read as audio ({e}). Try an MP3, M4A, WAV or FLAC file.");

    let file = File::open(path).map_err(|e| format!("Couldn't open the file: {e}"))?;
    let stream = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    let probed = symphonia::default::get_probe()
        .format(&hint, stream, &FormatOptions::default(), &MetadataOptions::default())
        .map_err(unreadable)?;
    let mut format = probed.format;
    let track = format
        .tracks()
        .iter()
        .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
        .ok_or("This file has no audio in it.")?;
    let track_id = track.id;
    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(unreadable)?;

    let writer = SegmentWriter::new(session_id, "system_audio", sessions_dir);
    let mut resampler: Option<Resampler> = None;
    let mut written: u64 = 0;
    loop {
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(DecodeError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(DecodeError::ResetRequired) => break,
            Err(e) => return Err(unreadable(e)),
        };
        if packet.track_id() != track_id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(d) => d,
            Err(DecodeError::DecodeError(e)) => {
                log::warn!("[import] skipped a damaged packet: {e}");
                continue;
            }
            Err(e) => return Err(unreadable(e)),
        };
        let spec = *decoded.spec();
        let channels = spec.channels.count().max(1);
        let mut interleaved = SampleBuffer::<f32>::new(decoded.capacity() as u64, spec);
        interleaved.copy_interleaved_ref(decoded);
        let mono: Vec<f32> = interleaved
            .samples()
            .chunks(channels)
            .map(|frame| frame.iter().sum::<f32>() / frame.len() as f32)
            .collect();
        let out = resampler.get_or_insert_with(|| Resampler::new(spec.rate)).push(&mono);
        written += out.len() as u64;
        writer.push(&out, db);
    }
    writer.flush(db);

    if written == 0 {
        return Err("This file has no audio in it.".into());
    }
    Ok(written as f64 / TARGET_RATE as f64)
}

/// Streaming resampler to 16 kHz. Each output sample is the average of the
/// input samples it covers, which keeps speech clear and avoids the harsh
/// aliasing of picking single samples.
struct Resampler {
    /// Input samples per output sample.
    step: f64,
    /// Position of the next output window in `pending`.
    pos: f64,
    pending: Vec<f32>,
}

impl Resampler {
    fn new(input_rate: u32) -> Self {
        Resampler { step: input_rate.max(1) as f64 / TARGET_RATE as f64, pos: 0.0, pending: Vec::new() }
    }

    fn push(&mut self, input: &[f32]) -> Vec<f32> {
        self.pending.extend_from_slice(input);
        let mut out = Vec::with_capacity((input.len() as f64 / self.step) as usize + 1);
        while self.pos + self.step <= self.pending.len() as f64 {
            let start = self.pos as usize;
            let end = ((self.pos + self.step) as usize).max(start + 1).min(self.pending.len());
            let window = &self.pending[start..end];
            out.push(window.iter().sum::<f32>() / window.len() as f32);
            self.pos += self.step;
        }
        let consumed = self.pos as usize;
        self.pending.drain(..consumed);
        self.pos -= consumed as f64;
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recorder::{wav, SEGMENT_SAMPLES};
    use crate::storage::list_audio_segments;

    #[test]
    fn resampler_keeps_duration_across_pushes() {
        let mut r = Resampler::new(44_100);
        let total: usize = (0..10).map(|_| r.push(&vec![0.5; 4_410]).len()).sum();
        assert!((15_999..=16_000).contains(&total), "{total}");
        let mut same = Resampler::new(16_000);
        assert_eq!(same.push(&[0.1, 0.2, 0.3]), vec![0.1, 0.2, 0.3]);
    }

    fn write_stereo_wav(path: &Path, rate: u32, seconds: u32) {
        use std::io::Write;
        let frames = rate * seconds;
        let mut f = File::create(path).unwrap();
        let data_len = frames * 4;
        f.write_all(b"RIFF").unwrap();
        f.write_all(&(36 + data_len).to_le_bytes()).unwrap();
        f.write_all(b"WAVEfmt ").unwrap();
        f.write_all(&16u32.to_le_bytes()).unwrap();
        f.write_all(&1u16.to_le_bytes()).unwrap();
        f.write_all(&2u16.to_le_bytes()).unwrap();
        f.write_all(&rate.to_le_bytes()).unwrap();
        f.write_all(&(rate * 4).to_le_bytes()).unwrap();
        f.write_all(&4u16.to_le_bytes()).unwrap();
        f.write_all(&16u16.to_le_bytes()).unwrap();
        f.write_all(b"data").unwrap();
        f.write_all(&data_len.to_le_bytes()).unwrap();
        for _ in 0..frames {
            f.write_all(&8192i16.to_le_bytes()).unwrap();
            f.write_all(&8192i16.to_le_bytes()).unwrap();
        }
    }

    #[test]
    fn imports_a_stereo_file_as_sixteen_khz_meeting_segments() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("t.db")).unwrap();
        let id = "22222222-2222-4222-8222-222222222222";
        crate::storage::insert_session(&db, &crate::storage::SessionRow {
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
        let source = dir.path().join("call.wav");
        write_stereo_wav(&source, 44_100, 35);

        let seconds = import_file(&db, &crate::storage::sessions_dir(&db), id, &source).unwrap();
        assert!((seconds - 35.0).abs() < 0.01, "{seconds}");
        let segments = list_audio_segments(&db, id, "system_audio").unwrap();
        assert_eq!(segments.len(), 2);
        assert!(segments.iter().all(|s| s.status == "complete"));
        let first = wav::read_samples(Path::new(&segments[0].file_path)).unwrap();
        assert_eq!(first.len(), SEGMENT_SAMPLES);
        assert!((first[1000] - 0.25).abs() < 0.01, "level survives mixing and resampling");
    }

    /// Imports a real file and prints its length:
    /// `IMPORT_FILE=<path> cargo test --lib -- --ignored imports_real_file --nocapture`
    #[test]
    #[ignore = "needs an audio file"]
    fn imports_real_file() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("t.db")).unwrap();
        let path = std::path::PathBuf::from(std::env::var("IMPORT_FILE").expect("IMPORT_FILE"));
        let seconds = import_file(&db, dir.path(), "x", &path).unwrap();
        println!("IMPORTED {} {seconds:.2}s", path.display());
    }

    #[test]
    fn a_file_that_is_not_audio_is_refused_in_plain_words() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("t.db")).unwrap();
        let path = dir.path().join("notes.mp3");
        std::fs::write(&path, b"these are not audio bytes at all").unwrap();
        let err = import_file(&db, dir.path(), "x", &path).unwrap_err();
        assert!(err.contains("can't be read as audio"), "{err}");
    }
}
