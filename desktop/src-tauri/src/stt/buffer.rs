/// Voice-activity-detection buffer.
///
/// Accumulates 16 kHz mono f32 samples and yields a complete utterance when
/// the speaker stops talking.  Each yielded Vec is one natural speech segment
/// — no fixed windows, no overlapping strides.
///
/// State machine (per 10 ms frame):
///   SILENCE → speech onset (RMS > SPEECH_THRESHOLD) → SPEECH
///   SPEECH  → silence (RMS < SPEECH_THRESHOLD for SILENCE_TIMEOUT_MS) → yield utterance → SILENCE
pub struct VadBuffer {
    /// Samples accumulated during the current utterance.
    speech: Vec<f32>,
    /// Short ring of samples kept before speech onset so the first syllable isn't clipped.
    pre_roll: Vec<f32>,
    pre_roll_capacity: usize,
    /// Consecutive silent samples seen while in_speech = true.
    silence_samples: usize,
    in_speech: bool,
}

const SAMPLE_RATE: usize = 16_000;
const FRAME_SAMPLES: usize = SAMPLE_RATE / 100;   // 10 ms frame
const SPEECH_THRESHOLD: f32 = 0.012;              // RMS above this → speech
const SILENCE_TIMEOUT_MS: usize = 600;            // ms of silence to end utterance
const SILENCE_TIMEOUT_SAMPLES: usize = SAMPLE_RATE * SILENCE_TIMEOUT_MS / 1000;
const PRE_ROLL_MS: usize = 150;                   // ms to keep before speech onset
const PRE_ROLL_SAMPLES: usize = SAMPLE_RATE * PRE_ROLL_MS / 1000;
const MAX_UTTERANCE_SAMPLES: usize = SAMPLE_RATE * 30; // hard cap at 30 s

impl VadBuffer {
    pub fn new() -> Self {
        VadBuffer {
            speech: Vec::new(),
            pre_roll: Vec::with_capacity(PRE_ROLL_SAMPLES * 2),
            pre_roll_capacity: PRE_ROLL_SAMPLES,
            silence_samples: 0,
            in_speech: false,
        }
    }

    /// Push samples. Returns a complete utterance when the speaker finishes talking.
    pub fn push(&mut self, samples: &[f32]) -> Option<Vec<f32>> {
        let mut result = None;

        for frame in samples.chunks(FRAME_SAMPLES) {
            let energy = rms(frame);

            if !self.in_speech {
                // Keep a rolling pre-roll window.
                self.pre_roll.extend_from_slice(frame);
                if self.pre_roll.len() > self.pre_roll_capacity {
                    let excess = self.pre_roll.len() - self.pre_roll_capacity;
                    self.pre_roll.drain(..excess);
                }

                if energy > SPEECH_THRESHOLD {
                    // Speech onset — prepend pre-roll so the first syllable is captured.
                    self.speech.extend_from_slice(&self.pre_roll);
                    self.pre_roll.clear();
                    self.speech.extend_from_slice(frame);
                    self.in_speech = true;
                    self.silence_samples = 0;
                }
            } else {
                self.speech.extend_from_slice(frame);

                if energy < SPEECH_THRESHOLD {
                    self.silence_samples += frame.len();
                    if self.silence_samples >= SILENCE_TIMEOUT_SAMPLES {
                        // Silence timeout — yield the utterance.
                        result = self.yield_utterance();
                    }
                } else {
                    self.silence_samples = 0;
                }

                // Hard cap — prevents unbounded accumulation on continuous noise.
                if self.speech.len() >= MAX_UTTERANCE_SAMPLES {
                    result = self.yield_utterance();
                }
            }
        }

        result
    }

    /// Flush whatever is buffered (called on session stop).
    pub fn flush(&mut self) -> Option<Vec<f32>> {
        if self.speech.len() > FRAME_SAMPLES {
            self.yield_utterance()
        } else {
            self.speech.clear();
            self.in_speech = false;
            None
        }
    }

    fn yield_utterance(&mut self) -> Option<Vec<f32>> {
        let utterance = std::mem::take(&mut self.speech);
        self.in_speech = false;
        self.silence_samples = 0;
        Some(utterance)
    }
}

fn rms(samples: &[f32]) -> f32 {
    if samples.is_empty() { return 0.0; }
    let sum_sq: f32 = samples.iter().map(|&s| s * s).sum();
    (sum_sq / samples.len() as f32).sqrt()
}
