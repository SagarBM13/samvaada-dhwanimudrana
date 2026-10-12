/// Windows system audio capture via WASAPI loopback.
///
/// WASAPI loopback re-routes the default speaker output into a capture stream,
/// capturing all application audio. No special permissions required on Windows 10+.
use std::sync::mpsc;
use std::thread;

use super::{AudioAdapter, AudioCallback, AudioDevice, AudioSource, CaptureStatus};

pub struct WindowsSystemAudioAdapter {
    status: CaptureStatus,
    stop_tx: Option<mpsc::SyncSender<()>>,
    handle: Option<thread::JoinHandle<()>>,
}

impl WindowsSystemAudioAdapter {
    pub fn new() -> Self {
        WindowsSystemAudioAdapter {
            status: CaptureStatus::Idle,
            stop_tx: None,
            handle: None,
        }
    }
}

impl AudioAdapter for WindowsSystemAudioAdapter {
    fn list_devices(&self) -> Vec<AudioDevice> {
        vec![AudioDevice {
            id: "wasapi-loopback".to_string(),
            name: "System Audio (WASAPI)".to_string(),
            source: AudioSource::SystemAudio,
            is_default: true,
        }]
    }

    fn start(&mut self, _device_id: Option<&str>, callback: AudioCallback) -> Result<(), String> {
        if matches!(self.status, CaptureStatus::Active) {
            return Ok(());
        }

        let (stop_tx, stop_rx) = mpsc::sync_channel::<()>(1);

        let handle = thread::spawn(move || {
            if let Err(e) = wasapi_capture_loop(callback, stop_rx) {
                eprintln!("[wasapi] capture loop error: {e}");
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

// ── WASAPI loopback implementation ────────────────────────────────────────────

#[cfg(target_os = "windows")]
fn wasapi_capture_loop(
    callback: AudioCallback,
    stop_rx: mpsc::Receiver<()>,
) -> Result<(), String> {
    use windows::Win32::Media::Audio::{
        IAudioCaptureClient, IAudioClient, IMMDeviceEnumerator, MMDeviceEnumerator,
        AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK, eConsole, eRender,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize,
        CLSCTX_ALL, COINIT_MULTITHREADED,
    };

    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).map_err(|e| e.to_string())?;

        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
                .map_err(|e| e.to_string())?;

        let device = enumerator
            .GetDefaultAudioEndpoint(eRender, eConsole)
            .map_err(|e| e.to_string())?;

        let audio_client: IAudioClient = device
            .Activate(CLSCTX_ALL, None)
            .map_err(|e| e.to_string())?;

        let mix_format = audio_client.GetMixFormat().map_err(|e| e.to_string())?;

        audio_client
            .Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_LOOPBACK,
                10_000_000i64, // 1-second buffer in 100ns units
                0i64,
                mix_format,
                None,
            )
            .map_err(|e| e.to_string())?;

        let capture_client: IAudioCaptureClient =
            audio_client.GetService().map_err(|e| e.to_string())?;

        audio_client.Start().map_err(|e| e.to_string())?;

        let fmt = &*mix_format;
        let channels = fmt.nChannels as usize;
        let sample_rate = fmt.nSamplesPerSec as f64;
        let is_float = is_ieee_float(mix_format);
        let step = sample_rate / 16_000.0_f64;

        loop {
            if stop_rx.try_recv().is_ok() {
                break;
            }

            std::thread::sleep(std::time::Duration::from_millis(10));

            loop {
                let mut packet_size = 0u32;
                if capture_client.GetNextPacketSize(&mut packet_size).is_err() {
                    break;
                }
                if packet_size == 0 {
                    break;
                }

                let mut data_ptr: *mut u8 = std::ptr::null_mut();
                let mut num_frames = 0u32;
                let mut flags = 0u32;

                if capture_client
                    .GetBuffer(&mut data_ptr, &mut num_frames, &mut flags, None, None)
                    .is_err()
                {
                    break;
                }

                // AUDCLNT_BUFFERFLAGS_SILENT = 2
                if flags & 2 == 0 && num_frames > 0 {
                    let bytes_per_sample = fmt.wBitsPerSample as usize / 8;
                    let total_bytes = num_frames as usize * channels * bytes_per_sample;
                    let raw =
                        std::slice::from_raw_parts(data_ptr, total_bytes);

                    let samples = decode_audio(raw, channels, bytes_per_sample, is_float, step);
                    if !samples.is_empty() {
                        callback(AudioSource::SystemAudio, samples);
                    }
                }

                let _ = capture_client.ReleaseBuffer(num_frames);
            }
        }

        audio_client.Stop().map_err(|e| e.to_string())?;
        CoTaskMemFree(Some(mix_format as *mut _));
        CoUninitialize();
    }

    Ok(())
}

#[cfg(target_os = "windows")]
unsafe fn is_ieee_float(fmt: *const windows::Win32::Media::Audio::WAVEFORMATEX) -> bool {
    use windows::Win32::Media::Audio::WAVEFORMATEXTENSIBLE;
    let f = &*fmt;
    if f.wFormatTag == 3 {
        // WAVE_FORMAT_IEEE_FLOAT
        return true;
    }
    if f.wFormatTag == 0xFFFE {
        // WAVE_FORMAT_EXTENSIBLE
        let ext = &*(fmt as *const WAVEFORMATEXTENSIBLE);
        // IEEE_FLOAT sub-format GUID: {00000003-0000-0010-8000-00AA00389B71}
        let g = &ext.SubFormat;
        return g.data1 == 3
            && g.data2 == 0
            && g.data3 == 0x0010
            && g.data4 == [0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71];
    }
    false
}

fn decode_audio(
    raw: &[u8],
    channels: usize,
    bytes_per_sample: usize,
    is_float: bool,
    step: f64,
) -> Vec<f32> {
    let frame_bytes = channels * bytes_per_sample;
    if frame_bytes == 0 || raw.len() < frame_bytes {
        return vec![];
    }
    let frame_count = raw.len() / frame_bytes;
    let mut mono_frames: Vec<f32> = Vec::with_capacity(frame_count);

    for f in 0..frame_count {
        let mut sum = 0.0f32;
        for c in 0..channels {
            let off = f * frame_bytes + c * bytes_per_sample;
            let sample = if is_float && bytes_per_sample == 4 {
                let b: [u8; 4] = raw[off..off + 4].try_into().unwrap_or([0; 4]);
                f32::from_le_bytes(b)
            } else if bytes_per_sample == 2 {
                let b: [u8; 2] = raw[off..off + 2].try_into().unwrap_or([0; 2]);
                i16::from_le_bytes(b) as f32 / 32768.0
            } else {
                0.0
            };
            sum += sample;
        }
        mono_frames.push(sum / channels as f32);
    }

    // Decimate to 16 kHz
    let out_len = (mono_frames.len() as f64 / step).ceil() as usize;
    let mut out = Vec::with_capacity(out_len);
    let mut pos = 0.0f64;
    while pos < mono_frames.len() as f64 {
        out.push(mono_frames[pos as usize]);
        pos += step;
    }
    out
}
