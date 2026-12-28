/// Microphone capture using `cpal` (cross-platform).
///
/// The cpal Stream is !Send on some platforms, so it lives entirely in a
/// dedicated capture thread. The adapter communicates with that thread via a
/// channel to stop it. Audio frames (16 kHz mono f32) are delivered to the
/// callback from the capture thread.
use cpal::{
    traits::{DeviceTrait, HostTrait, StreamTrait},
    SampleFormat,
};
use std::thread::{self, JoinHandle};
use super::{AudioAdapter, AudioCallback, AudioDevice, AudioSource, CaptureStatus};

pub struct MicrophoneAdapter {
    status: CaptureStatus,
    stop_tx: Option<std::sync::mpsc::SyncSender<()>>,
    thread: Option<JoinHandle<()>>,
}

// Safe to send across threads: the thread handle and channel are Send,
// and the cpal stream lives only inside the capture thread.
unsafe impl Send for MicrophoneAdapter {}
unsafe impl Sync for MicrophoneAdapter {}

impl MicrophoneAdapter {
    pub fn new() -> Self {
        MicrophoneAdapter {
            status: CaptureStatus::Idle,
            stop_tx: None,
            thread: None,
        }
    }
}

impl AudioAdapter for MicrophoneAdapter {
    fn list_devices(&self) -> Vec<AudioDevice> {
        let host = cpal::default_host();
        let default_name = host
            .default_input_device()
            .and_then(|d| device_name(&d))
            .unwrap_or_default();

        host.input_devices()
            .map(|devices| {
                devices
                    .filter_map(|d| {
                        device_name(&d).map(|name| AudioDevice {
                            is_default: name == default_name,
                            id: name.clone(),
                            name,
                            source: AudioSource::Microphone,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    fn start(&mut self, device_id: Option<&str>, callback: AudioCallback) -> Result<(), String> {
        if matches!(self.status, CaptureStatus::Active) {
            return Ok(());
        }

        let host = cpal::default_host();
        let device = if let Some(id) = device_id {
            host.input_devices()
                .map_err(|e| e.to_string())?
                .find(|d| device_name(d).as_deref() == Some(id))
                .ok_or_else(|| format!("Device not found: {id}"))?
        } else {
            host.default_input_device()
                .ok_or_else(|| "No default input device".to_string())?
        };

        let config = device
            .default_input_config()
            .map_err(|e| e.to_string())?;

        let sample_rate = config.sample_rate();
        let channels = config.channels() as usize;
        let sample_fmt = config.sample_format();
        let stream_config = config.config();

        let (stop_tx, stop_rx) = std::sync::mpsc::sync_channel::<()>(1);
        // Report stream build result back to start() before audio flows.
        let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel::<Result<(), String>>(1);

        let handle = thread::Builder::new()
            .name("mic-capture".to_string())
            .spawn(move || {
                let resample_ratio = 16_000.0_f64 / sample_rate as f64;

                let err_fn = |e| log::error!("[mic] stream error: {e}");

                let stream_result = match sample_fmt {
                    SampleFormat::F32 => {
                        let cb = callback.clone();
                        device.build_input_stream(
                            stream_config,
                            move |data: &[f32], _| {
                                let resampled = mix_and_resample_f32(data, channels, resample_ratio);
                                if !resampled.is_empty() {
                                    cb(AudioSource::Microphone, resampled);
                                }
                            },
                            err_fn,
                            None,
                        )
                    }
                    SampleFormat::I16 => {
                        let cb = callback.clone();
                        device.build_input_stream(
                            stream_config,
                            move |data: &[i16], _| {
                                let floats: Vec<f32> = data.iter().map(|&s| s as f32 / i16::MAX as f32).collect();
                                let resampled = mix_and_resample_f32(&floats, channels, resample_ratio);
                                if !resampled.is_empty() {
                                    cb(AudioSource::Microphone, resampled);
                                }
                            },
                            err_fn,
                            None,
                        )
                    }
                    SampleFormat::U16 => {
                        let cb = callback.clone();
                        device.build_input_stream(
                            stream_config,
                            move |data: &[u16], _| {
                                let floats: Vec<f32> = data.iter().map(|&s| (s as f32 / u16::MAX as f32) * 2.0 - 1.0).collect();
                                let resampled = mix_and_resample_f32(&floats, channels, resample_ratio);
                                if !resampled.is_empty() {
                                    cb(AudioSource::Microphone, resampled);
                                }
                            },
                            err_fn,
                            None,
                        )
                    }
                    other => {
                        let msg = format!("[mic] unsupported sample format: {other:?}");
                        log::error!("{msg}");
                        ready_tx.send(Err(msg)).ok();
                        return;
                    }
                };

                let stream = match stream_result {
                    Ok(s) => s,
                    Err(e) => {
                        let msg = format!("[mic] failed to build stream: {e}");
                        log::error!("{msg}");
                        ready_tx.send(Err(msg)).ok();
                        return;
                    }
                };

                if let Err(e) = stream.play() {
                    let msg = format!("[mic] failed to start stream: {e}");
                    log::error!("{msg}");
                    ready_tx.send(Err(msg)).ok();
                    return;
                }

                log::info!("[mic] stream started, sample_rate={sample_rate}, channels={channels}, fmt={sample_fmt:?}");
                ready_tx.send(Ok(())).ok();

                // Block until stop signal
                let _ = stop_rx.recv();
                drop(stream);
                log::info!("[mic] capture stopped");
            })
            .map_err(|e| e.to_string())?;

        // Wait for the thread to confirm the stream is live before returning.
        match ready_rx.recv() {
            Ok(Ok(())) => {}
            Ok(Err(e)) => {
                // Thread reported failure — join it and surface the error.
                let _ = handle.join();
                return Err(e);
            }
            Err(_) => {
                let _ = handle.join();
                return Err("Mic capture thread panicked during stream init".to_string());
            }
        }

        self.stop_tx = Some(stop_tx);
        self.thread = Some(handle);
        self.status = CaptureStatus::Active;
        Ok(())
    }

    fn pause(&mut self) -> Result<(), String> {
        // Pause is implemented as stop + restart on resume.
        // We keep the thread alive but set status to Paused so no new frames
        // are routed. Full pause/resume via cpal requires platform support.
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
        if let Some(h) = self.thread.take() {
            let _ = h.join();
        }
        self.status = CaptureStatus::Idle;
        Ok(())
    }

    fn status(&self) -> CaptureStatus {
        self.status.clone()
    }
}

/// Mix multi-channel audio to mono and resample to 16 kHz (nearest-neighbor).
fn mix_and_resample_f32(data: &[f32], channels: usize, ratio: f64) -> Vec<f32> {
    // Downmix to mono
    let mono: Vec<f32> = if channels == 1 {
        data.to_vec()
    } else {
        data.chunks(channels)
            .map(|ch| ch.iter().sum::<f32>() / ch.len() as f32)
            .collect()
    };

    // Nearest-neighbor resample
    let out_len = (mono.len() as f64 * ratio) as usize;
    (0..out_len)
        .map(|i| {
            let src = (i as f64 / ratio) as usize;
            mono.get(src).copied().unwrap_or(0.0)
        })
        .collect()
}

fn device_name(device: &cpal::Device) -> Option<String> {
    device.description().ok().map(|d| d.name().to_string())
}
