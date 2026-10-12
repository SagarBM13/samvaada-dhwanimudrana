/// Linux system audio capture via pacat (PulseAudio/PipeWire) or pw-cat (PipeWire).
///
/// Uses subprocess capture — spawns pacat or pw-cat and reads raw f32 LE PCM from
/// stdout. pacat works on both classic PulseAudio and PipeWire (via pipewire-pulse
/// compatibility layer). pw-cat is the native PipeWire CLI tool.
///
/// PERMISSION: No special permission needed on most Linux distros; the audio server
/// grants access per-user session.
use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::thread;

use super::{AudioAdapter, AudioCallback, AudioDevice, AudioSource, CaptureStatus};

pub struct LinuxSystemAudioAdapter {
    status: CaptureStatus,
    stop_tx: Option<mpsc::SyncSender<()>>,
    handle: Option<thread::JoinHandle<()>>,
}

impl LinuxSystemAudioAdapter {
    pub fn new() -> Self {
        LinuxSystemAudioAdapter {
            status: CaptureStatus::Idle,
            stop_tx: None,
            handle: None,
        }
    }
}

/// Returns `(command, args)` for the first available capture tool, or None.
fn find_capture_tool() -> Option<(String, Vec<String>)> {
    // pacat ships with PulseAudio and pipewire-pulse; works on both stacks.
    if Command::new("which")
        .arg("pacat")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
    {
        return Some((
            "pacat".to_string(),
            vec![
                "--record".to_string(),
                "--device=@DEFAULT_MONITOR@".to_string(),
                "--format=float32le".to_string(),
                "--channels=1".to_string(),
                "--rate=16000".to_string(),
            ],
        ));
    }
    // pw-cat: native PipeWire CLI
    if Command::new("which")
        .arg("pw-cat")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
    {
        return Some((
            "pw-cat".to_string(),
            vec![
                "--record".to_string(),
                "--target=@DEFAULT_AUDIO_SINK@".to_string(),
                "--format=f32le".to_string(),
                "--channels=1".to_string(),
                "--rate=16000".to_string(),
            ],
        ));
    }
    None
}

impl AudioAdapter for LinuxSystemAudioAdapter {
    fn list_devices(&self) -> Vec<AudioDevice> {
        if find_capture_tool().is_some() {
            vec![AudioDevice {
                id: "linux-monitor".to_string(),
                name: "System Audio Monitor".to_string(),
                source: AudioSource::SystemAudio,
                is_default: true,
            }]
        } else {
            vec![]
        }
    }

    fn start(&mut self, _device_id: Option<&str>, callback: AudioCallback) -> Result<(), String> {
        if matches!(self.status, CaptureStatus::Active) {
            return Ok(());
        }

        let (cmd, args) = find_capture_tool()
            .ok_or_else(|| "No audio capture tool found. Install pacat (pulseaudio-utils) or pw-cat (pipewire).".to_string())?;

        let mut child: Child = Command::new(&cmd)
            .args(&args)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("Failed to spawn {cmd}: {e}"))?;

        let (stop_tx, stop_rx) = mpsc::sync_channel::<()>(1);

        let handle = thread::spawn(move || {
            let mut stdout = match child.stdout.take() {
                Some(s) => s,
                None => {
                    let _ = child.kill();
                    return;
                }
            };
            let mut buf = vec![0u8; 4096];
            loop {
                if stop_rx.try_recv().is_ok() {
                    let _ = child.kill();
                    break;
                }
                match stdout.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        let samples: Vec<f32> = buf[..n]
                            .chunks_exact(4)
                            .map(|b| f32::from_le_bytes(b.try_into().unwrap_or([0; 4])))
                            .collect();
                        if !samples.is_empty() {
                            callback(AudioSource::SystemAudio, samples);
                        }
                    }
                }
            }
            let _ = child.wait();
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
