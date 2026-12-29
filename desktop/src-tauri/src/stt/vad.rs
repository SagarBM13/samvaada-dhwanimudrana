//! Speech detection for transcription: decides which stretches of audio hold
//! speech so Whisper only sees speech, cut at natural pauses.
//!
//! A neural detector scores every 32 ms frame; [`Segmenter`] turns those
//! scores into speech ranges with hysteresis, padding and length limits.

use std::ops::Range;

use silero_vad_crs::{SileroVad, DEFAULT_CHUNK_SAMPLES};

pub const SAMPLE_RATE: usize = 16_000;
/// Samples per detector frame (32 ms at 16 kHz).
pub const FRAME: usize = DEFAULT_CHUNK_SAMPLES;
const FRAME_MS: usize = FRAME * 1000 / SAMPLE_RATE;

/// A frame scoring at least this starts (or continues) speech.
const SPEECH_START: f32 = 0.5;
/// A frame scoring below this counts as silence.
const SPEECH_END: f32 = 0.35;
/// Loudness that counts as speech when the neural detector is unavailable.
const FALLBACK_RMS: f32 = 0.012;

const fn frames(ms: usize) -> usize {
    ms.div_ceil(FRAME_MS)
}

/// How speech ranges are cut.
#[derive(Debug, Clone, Copy)]
pub struct SegmenterConfig {
    /// Silence that ends a range.
    pub end_silence: usize,
    /// Once a range is this long, a shorter pause (`split_pause`) also ends it.
    pub split_after: usize,
    pub split_pause: usize,
    /// Hard limit on one range; speech that runs on continues in a new range.
    pub max_len: usize,
    /// Audio kept before speech starts and after it stops.
    pub lead_in: usize,
    pub tail: usize,
    /// Ranges with fewer speech frames than this are dropped (clicks, coughs).
    pub min_voiced: usize,
}

/// Live captions: end clips quickly so text appears soon after speaking.
pub const LIVE: SegmenterConfig = SegmenterConfig {
    end_silence: frames(600),
    split_after: frames(12_000),
    split_pause: frames(250),
    max_len: frames(28_000),
    lead_in: frames(300),
    tail: frames(200),
    min_voiced: frames(250),
};

/// Whole-recording pass: longer ranges give Whisper more context.
pub const FULL: SegmenterConfig = SegmenterConfig {
    end_silence: frames(800),
    split_after: frames(20_000),
    split_pause: frames(300),
    max_len: frames(28_000),
    lead_in: frames(300),
    tail: frames(300),
    min_voiced: frames(250),
};

/// Longest window handed to Whisper in the whole-recording pass (its limit is 30 s).
pub const MAX_WINDOW: usize = frames(28_000);

#[derive(Debug)]
struct Active {
    start: usize,
    voiced: usize,
    silent_run: usize,
    last_voiced: usize,
}

/// Turns per-frame speech scores into frame ranges of speech.
#[derive(Debug)]
pub struct Segmenter {
    config: SegmenterConfig,
    next_frame: usize,
    last_end: usize,
    active: Option<Active>,
}

impl Segmenter {
    pub fn new(config: SegmenterConfig) -> Self {
        Self { config, next_frame: 0, last_end: 0, active: None }
    }

    /// Feeds the next frame's score; returns a finished range of frames, if any.
    pub fn push(&mut self, score: f32) -> Option<Range<usize>> {
        let frame = self.next_frame;
        self.next_frame += 1;
        let cfg = self.config;

        let Some(active) = self.active.as_mut() else {
            if score >= SPEECH_START {
                let start = frame.saturating_sub(cfg.lead_in).max(self.last_end);
                self.active = Some(Active { start, voiced: 1, silent_run: 0, last_voiced: frame });
            }
            return None;
        };

        if score >= SPEECH_START {
            active.voiced += 1;
            active.silent_run = 0;
            active.last_voiced = frame;
        } else if score < SPEECH_END {
            active.silent_run += 1;
        }

        let len = frame + 1 - active.start;
        let paused = active.silent_run >= cfg.end_silence
            || (len >= cfg.split_after && active.silent_run >= cfg.split_pause);
        if paused {
            return self.close();
        }
        if len >= cfg.max_len {
            let start = active.start;
            let voiced = active.voiced;
            self.active = Some(Active { start: frame + 1, voiced: 0, silent_run: 0, last_voiced: frame });
            self.last_end = frame + 1;
            return (voiced >= cfg.min_voiced).then_some(start..frame + 1);
        }
        None
    }

    /// Ends any speech in progress (end of stream).
    pub fn finish(&mut self) -> Option<Range<usize>> {
        self.close()
    }

    /// All speech ranges in a complete list of frame scores.
    pub fn ranges(config: SegmenterConfig, scores: &[f32]) -> Vec<Range<usize>> {
        let mut segmenter = Self::new(config);
        let mut ranges: Vec<Range<usize>> = scores.iter().filter_map(|&s| segmenter.push(s)).collect();
        ranges.extend(segmenter.finish());
        ranges
    }

    /// First frame that a future range can still include.
    pub fn earliest_needed(&self) -> usize {
        match &self.active {
            Some(active) => active.start,
            None => self.next_frame.saturating_sub(self.config.lead_in).max(self.last_end),
        }
    }

    fn close(&mut self) -> Option<Range<usize>> {
        let active = self.active.take()?;
        let end = (active.last_voiced + 1 + self.config.tail).min(self.next_frame);
        self.last_end = end;
        (active.voiced >= self.config.min_voiced).then_some(active.start..end)
    }
}

/// Neural speech detector, falling back to loudness if it cannot start.
struct Detector(Option<SileroVad>);

// SAFETY: the native model is plain heap memory with no thread affinity; the
// detector is owned by one value and only used through `&mut self`.
unsafe impl Send for Detector {}

impl Detector {
    fn new() -> Self {
        match SileroVad::new() {
            Ok(model) => Self(Some(model)),
            Err(e) => {
                log::warn!("[vad] speech detector unavailable, using loudness instead: {e}");
                Self(None)
            }
        }
    }

    fn score(&mut self, frame: &[f32]) -> f32 {
        if let Some(model) = self.0.as_mut() {
            match model.forward_chunk(frame) {
                Ok(p) => return p,
                Err(e) => log::warn!("[vad] frame scoring failed: {e}"),
            }
        }
        if rms(frame) > FALLBACK_RMS { 1.0 } else { 0.0 }
    }
}

/// A clip of speech and where it starts in the stream, in samples.
pub struct Utterance {
    pub samples: Vec<f32>,
    pub start_sample: usize,
}

/// Live speech detection over a stream of 16 kHz mono samples.
pub struct StreamVad {
    detector: Detector,
    segmenter: Segmenter,
    pending: Vec<f32>,
    kept: Vec<f32>,
    kept_from_frame: usize,
}

impl StreamVad {
    pub fn new() -> Self {
        Self {
            detector: Detector::new(),
            segmenter: Segmenter::new(LIVE),
            pending: Vec::with_capacity(FRAME),
            kept: Vec::new(),
            kept_from_frame: 0,
        }
    }

    /// Adds samples; returns any speech clips they complete.
    pub fn push(&mut self, samples: &[f32]) -> Vec<Utterance> {
        let mut done = Vec::new();
        let mut rest = samples;
        while !rest.is_empty() {
            let take = (FRAME - self.pending.len()).min(rest.len());
            self.pending.extend_from_slice(&rest[..take]);
            rest = &rest[take..];
            if self.pending.len() < FRAME {
                break;
            }
            let score = self.detector.score(&self.pending);
            self.kept.extend_from_slice(&self.pending);
            self.pending.clear();
            if let Some(range) = self.segmenter.push(score) {
                done.push(self.cut(range));
            }
            self.forget_unneeded();
        }
        done
    }

    /// Ends the stream, returning speech still in progress.
    pub fn flush(&mut self) -> Option<Utterance> {
        let range = self.segmenter.finish()?;
        let mut utterance = self.cut(range);
        utterance.samples.append(&mut self.pending);
        Some(utterance)
    }

    /// Stream position, in samples, before which no future clip can start.
    pub fn settled_sample(&self) -> usize {
        self.segmenter.earliest_needed() * FRAME
    }

    fn cut(&self, frames: Range<usize>) -> Utterance {
        let from = (frames.start - self.kept_from_frame) * FRAME;
        let to = ((frames.end - self.kept_from_frame) * FRAME).min(self.kept.len());
        Utterance { samples: self.kept[from..to].to_vec(), start_sample: frames.start * FRAME }
    }

    fn forget_unneeded(&mut self) {
        let keep_from = self.segmenter.earliest_needed();
        if keep_from > self.kept_from_frame {
            let drop = ((keep_from - self.kept_from_frame) * FRAME).min(self.kept.len());
            self.kept.drain(..drop);
            self.kept_from_frame = keep_from;
        }
    }
}

/// Sample ranges of a whole recording to transcribe: speech only, cut at
/// pauses into windows Whisper can take in one pass, without overlap.
pub fn speech_windows(samples: &[f32]) -> Vec<Range<usize>> {
    let mut detector = Detector::new();
    let scores: Vec<f32> = samples.chunks(FRAME).map(|frame| {
        if frame.len() == FRAME {
            detector.score(frame)
        } else {
            let mut padded = frame.to_vec();
            padded.resize(FRAME, 0.0);
            detector.score(&padded)
        }
    }).collect();
    windows_from_scores(&scores, FULL, MAX_WINDOW)
        .into_iter()
        .map(|r| r.start * FRAME..(r.end * FRAME).min(samples.len()))
        .collect()
}

/// Frame ranges of speech, grouped into windows of at most `max_window` frames.
pub fn windows_from_scores(scores: &[f32], config: SegmenterConfig, max_window: usize) -> Vec<Range<usize>> {
    let mut windows: Vec<Range<usize>> = Vec::new();
    for range in Segmenter::ranges(config, scores) {
        match windows.last_mut() {
            Some(window) if range.end - window.start <= max_window => window.end = range.end,
            _ => windows.push(range),
        }
    }
    windows
}

fn rms(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scores(pattern: &[(f32, usize)]) -> Vec<f32> {
        pattern.iter().flat_map(|&(s, n)| std::iter::repeat_n(s, n)).collect()
    }

    fn ranges(config: SegmenterConfig, scores: &[f32]) -> Vec<Range<usize>> {
        Segmenter::ranges(config, scores)
    }

    #[test]
    fn pads_speech_and_ends_it_after_a_pause() {
        let s = scores(&[(0.0, 50), (0.9, 40), (0.0, 60)]);
        let got = ranges(LIVE, &s);
        assert_eq!(got, vec![50 - LIVE.lead_in..90 + LIVE.tail]);
    }

    #[test]
    fn drops_blips_shorter_than_real_speech() {
        let s = scores(&[(0.0, 20), (0.9, LIVE.min_voiced - 1), (0.0, 60)]);
        assert!(ranges(LIVE, &s).is_empty());
    }

    #[test]
    fn hesitant_scores_between_thresholds_keep_speech_going() {
        let s = scores(&[(0.9, 20), (0.4, LIVE.end_silence * 2), (0.9, 20), (0.0, 60)]);
        assert_eq!(ranges(LIVE, &s).len(), 1);
    }

    #[test]
    fn long_speech_splits_at_a_short_pause() {
        let s = scores(&[(0.9, LIVE.split_after + 5), (0.0, LIVE.split_pause), (0.9, 30), (0.0, 60)]);
        assert_eq!(ranges(LIVE, &s).len(), 2);
    }

    #[test]
    fn non_stop_speech_is_cut_at_the_limit_without_losing_audio() {
        let s = scores(&[(0.9, LIVE.max_len * 2 + 10), (0.0, 60)]);
        let got = ranges(LIVE, &s);
        assert_eq!(got.len(), 3);
        assert_eq!(got[0].end, got[1].start);
        assert_eq!(got[1].end, got[2].start);
        assert!(got.iter().all(|r| r.len() <= LIVE.max_len + LIVE.tail));
    }

    #[test]
    fn lead_in_never_reaches_back_into_the_previous_clip() {
        let s = scores(&[(0.9, 20), (0.0, LIVE.end_silence), (0.9, 20), (0.0, 60)]);
        let got = ranges(LIVE, &s);
        assert_eq!(got.len(), 2);
        assert!(got[1].start >= got[0].end);
    }

    #[test]
    fn whole_recording_windows_skip_silence_and_never_overlap() {
        let s = scores(&[(0.0, 2000), (0.9, 100), (0.0, 100), (0.9, 100), (0.0, 3000), (0.9, 100), (0.0, 50)]);
        let got = windows_from_scores(&s, FULL, MAX_WINDOW);
        assert_eq!(got.len(), 2, "{got:?}");
        assert!(got[0].start > 1900 && got[1].start > 5000);
        assert!(got[0].end <= got[1].start);
        assert!(got.iter().all(|w| w.len() <= MAX_WINDOW));
    }

    #[test]
    fn stream_clips_line_up_with_their_audio() {
        let mut vad = StreamVad { detector: Detector(None), ..StreamVad::new() };
        let mut audio = vec![0.0f32; FRAME * 40];
        audio.extend(std::iter::repeat_n(0.3f32, FRAME * 30));
        audio.extend(std::iter::repeat_n(0.0f32, FRAME * 60));
        let clips: Vec<Utterance> = audio.chunks(1000).flat_map(|c| vad.push(c)).collect();
        assert_eq!(clips.len(), 1);
        let clip = &clips[0];
        assert_eq!(clip.start_sample, (40 - LIVE.lead_in) * FRAME);
        assert_eq!(clip.samples.len(), (LIVE.lead_in + 30 + LIVE.tail) * FRAME);
        let loud = &clip.samples[LIVE.lead_in * FRAME..(LIVE.lead_in + 30) * FRAME];
        assert!(loud.iter().all(|&s| s == 0.3));
        assert!(vad.flush().is_none());
    }

    #[test]
    fn neural_detector_ignores_silence() {
        let silence = vec![0.0f32; SAMPLE_RATE * 3];
        assert!(speech_windows(&silence).is_empty());
    }
}
