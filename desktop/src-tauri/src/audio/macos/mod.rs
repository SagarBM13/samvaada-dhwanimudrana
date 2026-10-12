/// macOS system audio capture via ScreenCaptureKit (macOS 12.3+).
///
/// Captures all system audio by attaching an audio-only handler to a
/// full-display SCStream. Audio is delivered at 16 kHz mono f32 — the
/// format Whisper expects — so no resampling is needed downstream.
///
/// PERMISSION: requires `com.apple.security.screen-capture` entitlement
/// and user granting Screen & System Audio Recording in System Settings.
use std::sync::mpsc;
use std::thread;

use screencapturekit::{
    output::CMSampleBuffer,
    shareable_content::SCShareableContent,
    stream::{
        configuration::SCStreamConfiguration,
        content_filter::SCContentFilter,
        output_trait::SCStreamOutputTrait,
        output_type::SCStreamOutputType,
        SCStream,
    },
};

use super::{AudioAdapter, AudioCallback, AudioDevice, AudioSource, CaptureStatus};

// ── Audio sample handler ──────────────────────────────────────────────────────

struct SystemAudioHandler {
    callback: AudioCallback,
}

impl SCStreamOutputTrait for SystemAudioHandler {
    fn did_output_sample_buffer(
        &self,
        sample_buffer: CMSampleBuffer,
        of_type: SCStreamOutputType,
    ) {
        if of_type != SCStreamOutputType::Audio {
            return;
        }
        let Ok(abl) = sample_buffer.get_audio_buffer_list() else { return };
        let mut samples: Vec<f32> = Vec::new();
        for buf in abl.buffers() {
            let bytes = buf.data();
            let n = bytes.len() / 4;
            for i in 0..n {
                // SAFETY: bounds checked — len is a multiple of 4
                let b: [u8; 4] = bytes[i * 4..i * 4 + 4].try_into().unwrap_or([0; 4]);
                samples.push(f32::from_le_bytes(b));
            }
        }
        if !samples.is_empty() {
            (self.callback)(AudioSource::SystemAudio, samples);
        }
    }
}

// ── Adapter ───────────────────────────────────────────────────────────────────

pub struct MacosSystemAudioAdapter {
    status: CaptureStatus,
    stop_tx: Option<mpsc::SyncSender<()>>,
    handle: Option<thread::JoinHandle<()>>,
}

impl MacosSystemAudioAdapter {
    pub fn new() -> Self {
        MacosSystemAudioAdapter {
            status: CaptureStatus::Idle,
            stop_tx: None,
            handle: None,
        }
    }

    fn os_version_ok() -> bool {
        use std::process::Command;
        let Ok(out) = Command::new("sw_vers").arg("-productVersion").output() else {
            return false;
        };
        let v = String::from_utf8_lossy(&out.stdout);
        let parts: Vec<u32> = v
            .trim()
            .split('.')
            .filter_map(|s| s.parse().ok())
            .collect();
        match (parts.first(), parts.get(1)) {
            (Some(&major), Some(&minor)) => major > 12 || (major == 12 && minor >= 3),
            (Some(&major), None) => major > 12,
            _ => false,
        }
    }
}

impl AudioAdapter for MacosSystemAudioAdapter {
    fn list_devices(&self) -> Vec<AudioDevice> {
        if Self::os_version_ok() {
            vec![AudioDevice {
                id: "macos-screencapturekit".to_string(),
                name: "System Audio (ScreenCaptureKit)".to_string(),
                source: AudioSource::SystemAudio,
                is_default: true,
            }]
        } else {
            vec![]
        }
    }

    fn start(&mut self, _device_id: Option<&str>, callback: AudioCallback) -> Result<(), String> {
        if !Self::os_version_ok() {
            return Err(
                "System audio capture requires macOS 12.3 or later (ScreenCaptureKit)".to_string(),
            );
        }
        if matches!(self.status, CaptureStatus::Active) {
            return Ok(());
        }

        let (stop_tx, stop_rx) = mpsc::sync_channel::<()>(1);

        let handle = thread::spawn(move || {
            let content = match SCShareableContent::get() {
                Ok(c) => c,
                Err(e) => {
                    eprintln!("[macos-audio] SCShareableContent::get failed: {e:?}");
                    return;
                }
            };
            let displays = content.displays();
            if displays.is_empty() {
                eprintln!("[macos-audio] No displays available — screen recording permission may be denied");
                return;
            }
            let display = &displays[0];
            let filter =
                SCContentFilter::new().with_display_excluding_windows(display, &[]);

            let config = SCStreamConfiguration::new()
                .set_captures_audio(true)
                .and_then(|c| c.set_width(2))
                .and_then(|c| c.set_height(2))
                .and_then(|c| c.set_sample_rate(16_000))
                .and_then(|c| c.set_channel_count(1_u8));

            let config = match config {
                Ok(c) => c,
                Err(e) => {
                    eprintln!("[macos-audio] SCStreamConfiguration error: {e:?}");
                    return;
                }
            };

            let mut stream = SCStream::new(&filter, &config);
            stream.add_output_handler(
                SystemAudioHandler { callback },
                SCStreamOutputType::Audio,
            );

            if let Err(e) = stream.start_capture() {
                eprintln!("[macos-audio] start_capture failed: {e:?}");
                return;
            }

            // Block this thread until stop() signals us.
            // SCK delivers audio on its own internal dispatch queue — no run loop needed here.
            let _ = stop_rx.recv();

            if let Err(e) = stream.stop_capture() {
                eprintln!("[macos-audio] stop_capture error: {e:?}");
            }
        });

        self.stop_tx = Some(stop_tx);
        self.handle = Some(handle);
        self.status = CaptureStatus::Active;
        Ok(())
    }

    fn pause(&mut self) -> Result<(), String> {
        self.status = CaptureStatus::Paused;
        Ok(())
    }

    fn resume(&mut self) -> Result<(), String> {
        self.status = CaptureStatus::Active;
        Ok(())
    }

    fn stop(&mut self) -> Result<(), String> {
        if let Some(tx) = self.stop_tx.take() {
            let _ = tx.send(());
        }
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
        self.status = CaptureStatus::Idle;
        Ok(())
    }

    fn status(&self) -> CaptureStatus {
        self.status.clone()
    }
}
