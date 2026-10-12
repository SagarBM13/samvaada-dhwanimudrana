/// Rolling audio buffer that yields overlapping windows for Whisper inference.
///
/// Accumulates 16 kHz mono f32 samples and yields a window of `window_samples`
/// every `stride_samples`, keeping `window - stride` samples as overlap.
pub struct RollingBuffer {
    data: Vec<f32>,
    window_samples: usize,
    stride_samples: usize,
}

impl RollingBuffer {
    pub fn new(window_samples: usize, stride_samples: usize) -> Self {
        assert!(stride_samples < window_samples, "stride must be less than window");
        RollingBuffer {
            data: Vec::with_capacity(window_samples * 2),
            window_samples,
            stride_samples,
        }
    }

    /// Push samples. Returns a window when enough audio has accumulated.
    pub fn push(&mut self, samples: &[f32]) -> Option<Vec<f32>> {
        self.data.extend_from_slice(samples);
        if self.data.len() >= self.window_samples {
            let window = self.data[..self.window_samples].to_vec();
            self.data.drain(..self.stride_samples);
            Some(window)
        } else {
            None
        }
    }

    /// Flush remaining samples (called on stop). Returns None if buffer is empty.
    pub fn flush(&mut self) -> Option<Vec<f32>> {
        if self.data.is_empty() {
            return None;
        }
        let out = std::mem::take(&mut self.data);
        Some(out)
    }

    #[allow(dead_code)]
    pub fn reset(&mut self) {
        self.data.clear();
    }
}
