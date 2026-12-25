use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Duration;

use serde::Serialize;
use tauri::{AppHandle, Emitter};

use super::AudioSource;

/// Event the UI listens to for the live audio meter.
pub const AUDIO_LEVEL_EVENT: &str = "audio-level";
const EMIT_INTERVAL: Duration = Duration::from_millis(50);

/// Peak level (0.0–1.0) of each source since the last emit.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct AudioLevel {
    pub microphone: f32,
    pub system: f32,
}

/// Tracks the peak sample of each capture source between UI ticks.
///
/// Peaks are stored as `f32` bits: for non-negative floats the bit pattern
/// orders the same way as the value, so `fetch_max` keeps the loudest sample.
#[derive(Default)]
pub struct LevelMeter {
    mic: AtomicU32,
    system: AtomicU32,
    active: AtomicBool,
}

impl LevelMeter {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn record(&self, source: AudioSource, samples: &[f32]) {
        let peak = samples
            .iter()
            .fold(0.0_f32, |acc, s| if s.is_finite() { acc.max(s.abs()) } else { acc })
            .min(1.0);
        let slot = match source {
            AudioSource::Microphone => &self.mic,
            AudioSource::SystemAudio => &self.system,
        };
        slot.fetch_max(peak.to_bits(), Ordering::Relaxed);
    }

    pub fn set_active(&self, active: bool) {
        self.active.store(active, Ordering::Relaxed);
        if !active {
            self.take();
        }
    }

    pub fn is_active(&self) -> bool {
        self.active.load(Ordering::Relaxed)
    }

    /// Returns the peaks since the previous call and resets them.
    pub fn take(&self) -> AudioLevel {
        AudioLevel {
            microphone: f32::from_bits(self.mic.swap(0, Ordering::Relaxed)),
            system: f32::from_bits(self.system.swap(0, Ordering::Relaxed)),
        }
    }

    /// Emits `audio-level` to every window every 50 ms while capture is active,
    /// and one final all-zero level when it stops so meters settle.
    pub fn spawn_emitter(self: &Arc<Self>, app: AppHandle) {
        let meter = Arc::clone(self);
        std::thread::Builder::new()
            .name("audio-level".into())
            .spawn(move || {
                let mut was_active = false;
                loop {
                    std::thread::sleep(EMIT_INTERVAL);
                    let active = meter.is_active();
                    if active || was_active {
                        let level = if active {
                            meter.take()
                        } else {
                            AudioLevel { microphone: 0.0, system: 0.0 }
                        };
                        let _ = app.emit(AUDIO_LEVEL_EVENT, level);
                    }
                    was_active = active;
                }
            })
            .expect("failed to spawn audio-level thread");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_loudest_peak_per_source_until_taken() {
        let meter = LevelMeter::new();
        meter.record(AudioSource::Microphone, &[0.1, -0.6, 0.3]);
        meter.record(AudioSource::Microphone, &[0.2]);
        meter.record(AudioSource::SystemAudio, &[0.05]);

        assert_eq!(meter.take(), AudioLevel { microphone: 0.6, system: 0.05 });
        assert_eq!(meter.take(), AudioLevel { microphone: 0.0, system: 0.0 });
    }

    #[test]
    fn clamps_and_ignores_non_finite_samples() {
        let meter = LevelMeter::new();
        meter.record(AudioSource::SystemAudio, &[f32::NAN, 1.7, f32::INFINITY]);
        assert_eq!(meter.take().system, 1.0);
    }

    #[test]
    fn deactivating_clears_pending_peaks() {
        let meter = LevelMeter::new();
        meter.set_active(true);
        meter.record(AudioSource::Microphone, &[0.9]);
        meter.set_active(false);
        assert_eq!(meter.take().microphone, 0.0);
    }
}
