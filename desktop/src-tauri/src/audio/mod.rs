use std::sync::{Arc, Mutex};
use serde::{Deserialize, Serialize};

pub mod level;
pub mod microphone;

#[cfg(target_os = "macos")]
pub mod macos;

#[cfg(target_os = "linux")]
pub mod linux;

#[cfg(target_os = "windows")]
pub mod windows;

/// Unified audio source identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AudioSource {
    Microphone,
    SystemAudio,
}

/// Status of an audio capture stream.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptureStatus {
    Idle,
    Active,
    Paused,
    Failed { reason: String },
}

/// Information about an audio device.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioDevice {
    pub id: String,
    pub name: String,
    pub source: AudioSource,
    pub is_default: bool,
}

/// Callback type for audio frames (16 kHz mono f32 samples).
pub type AudioCallback = Arc<dyn Fn(AudioSource, Vec<f32>) + Send + Sync + 'static>;

/// Platform-agnostic interface for audio capture adapters.
#[allow(dead_code)]
pub trait AudioAdapter: Send + Sync {
    /// List available audio devices for this adapter.
    fn list_devices(&self) -> Vec<AudioDevice>;

    /// Start capture. `callback` receives raw 16 kHz mono f32 frames.
    fn start(&mut self, device_id: Option<&str>, callback: AudioCallback)
        -> Result<(), String>;

    /// Pause capture (keep device open, stop delivering frames).
    fn pause(&mut self) -> Result<(), String>;

    /// Resume a paused capture.
    fn resume(&mut self) -> Result<(), String>;

    /// Stop capture and release native resources.
    fn stop(&mut self) -> Result<(), String>;

    /// Current capture status.
    fn status(&self) -> CaptureStatus;
}

/// Manages microphone and system audio capture adapters.
pub struct AudioCaptureManager {
    pub mic: Mutex<Box<dyn AudioAdapter>>,
    pub system: Mutex<Option<Box<dyn AudioAdapter>>>,
}

impl AudioCaptureManager {
    pub fn new() -> Self {
        AudioCaptureManager {
            mic: Mutex::new(Box::new(microphone::MicrophoneAdapter::new())),
            system: Mutex::new(platform_system_audio_adapter()),
        }
    }
}

/// Returns the platform-specific system audio adapter, if available.
fn platform_system_audio_adapter() -> Option<Box<dyn AudioAdapter>> {
    #[cfg(target_os = "macos")]
    {
        Some(Box::new(macos::MacosSystemAudioAdapter::new()))
    }
    #[cfg(target_os = "linux")]
    {
        Some(Box::new(linux::LinuxSystemAudioAdapter::new()))
    }
    #[cfg(target_os = "windows")]
    {
        Some(Box::new(windows::WindowsSystemAudioAdapter::new()))
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    {
        None
    }
}
