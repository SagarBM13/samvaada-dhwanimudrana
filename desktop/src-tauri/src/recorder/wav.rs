use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

const SAMPLE_RATE: u32 = 16_000;
const CHANNELS: u16 = 1;
const BITS_PER_SAMPLE: u16 = 16;

/// Writes 16-bit PCM WAV files incrementally.
///
/// Call `push` to append f32 samples (they are quantised to i16).
/// Call `finish` to write the WAV header with the final sample count and fsync.
pub struct WavWriter {
    writer: BufWriter<File>,
    samples_written: u32,
}

impl WavWriter {
    /// Create a new WAV file at `path`. The 44-byte header is written immediately
    /// with placeholder length fields; `finish` overwrites them with the real values.
    pub fn create(path: &Path) -> std::io::Result<Self> {
        let file = File::create(path)?;
        let mut writer = BufWriter::new(file);
        // Write placeholder header (lengths filled in by finish).
        write_wav_header(&mut writer, 0)?;
        Ok(WavWriter { writer, samples_written: 0 })
    }

    /// Append f32 samples (expected range −1.0 … 1.0) as 16-bit PCM.
    pub fn push(&mut self, samples: &[f32]) -> std::io::Result<()> {
        for &s in samples {
            let clamped = s.clamp(-1.0, 1.0);
            let pcm = (clamped * i16::MAX as f32) as i16;
            self.writer.write_all(&pcm.to_le_bytes())?;
        }
        self.samples_written += samples.len() as u32;
        Ok(())
    }

    /// Flush, seek back to overwrite the header with real lengths, then fsync.
    pub fn finish(mut self) -> std::io::Result<()> {
        self.writer.flush()?;
        let file = self.writer.into_inner()?;
        // Rewrite header in place via a plain File handle.
        let mut file = file;
        use std::io::Seek;
        file.seek(std::io::SeekFrom::Start(0))?;
        let mut bw = BufWriter::new(&mut file);
        write_wav_header(&mut bw, self.samples_written)?;
        bw.flush()?;
        drop(bw);
        file.sync_all()?;
        Ok(())
    }

    pub fn samples_written(&self) -> u32 {
        self.samples_written
    }
}

fn write_wav_header(w: &mut impl Write, num_samples: u32) -> std::io::Result<()> {
    let byte_rate = SAMPLE_RATE * CHANNELS as u32 * BITS_PER_SAMPLE as u32 / 8;
    let block_align = CHANNELS * BITS_PER_SAMPLE / 8;
    let data_bytes = num_samples * BITS_PER_SAMPLE as u32 / 8;
    let file_size = 36 + data_bytes;

    // RIFF chunk
    w.write_all(b"RIFF")?;
    w.write_all(&file_size.to_le_bytes())?;
    w.write_all(b"WAVE")?;
    // fmt sub-chunk
    w.write_all(b"fmt ")?;
    w.write_all(&16u32.to_le_bytes())?;      // sub-chunk size
    w.write_all(&1u16.to_le_bytes())?;       // PCM
    w.write_all(&CHANNELS.to_le_bytes())?;
    w.write_all(&SAMPLE_RATE.to_le_bytes())?;
    w.write_all(&byte_rate.to_le_bytes())?;
    w.write_all(&block_align.to_le_bytes())?;
    w.write_all(&BITS_PER_SAMPLE.to_le_bytes())?;
    // data sub-chunk
    w.write_all(b"data")?;
    w.write_all(&data_bytes.to_le_bytes())?;
    Ok(())
}
