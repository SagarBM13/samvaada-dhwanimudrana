use serde::Serialize;

#[derive(Debug, Serialize, Clone, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
#[allow(dead_code)]
pub enum PermissionState {
    Granted,
    Denied,
    Unknown,
    Unsupported,
}

#[derive(Debug, Serialize)]
pub struct SystemAudioPermissionStatus {
    pub state: PermissionState,
    pub message: String,
}

#[derive(Debug, Serialize)]
pub struct MicPermissionStatus {
    pub state: PermissionState,
    pub message: String,
}

/// Returns the current system audio capture permission status.
/// On macOS this checks ScreenCaptureKit / screen recording access.
/// On Windows/Linux, loopback capture doesn't require special permission.
#[tauri::command]
pub fn cmd_check_system_audio_permission() -> SystemAudioPermissionStatus {
    #[cfg(target_os = "macos")]
    {
        check_macos_permission()
    }

    #[cfg(target_os = "linux")]
    {
        check_linux_permission()
    }

    #[cfg(target_os = "windows")]
    {
        SystemAudioPermissionStatus {
            state: PermissionState::Granted,
            message: "System audio capture is available via WASAPI loopback.".to_string(),
        }
    }

    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    {
        SystemAudioPermissionStatus {
            state: PermissionState::Unsupported,
            message: "System audio capture is not supported on this platform.".to_string(),
        }
    }
}

/// Opens the system settings page where the user can grant the required permission.
/// On macOS: opens Screen & System Audio Recording in System Settings.
/// On Linux: opens a terminal hint (no settings UI available).
/// On Windows: no-op (no permission needed).
#[tauri::command]
pub fn cmd_open_permission_settings() {
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open")
            .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture")
            .spawn();
    }

    #[cfg(target_os = "linux")]
    {
        // Best effort: open the software center or a terminal with install hint
        let _ = std::process::Command::new("xdg-open")
            .arg("https://www.freedesktop.org/wiki/Software/PulseAudio/")
            .spawn();
    }
}

/// Triggers the macOS Screen & System Audio Recording permission dialog.
/// Unlike the check command, this actually causes the app to appear in
/// System Settings → Privacy & Security → Screen & System Audio Recording.
/// Returns the permission state after the request.
#[tauri::command]
pub fn cmd_request_system_audio_permission() -> SystemAudioPermissionStatus {
    #[cfg(target_os = "macos")]
    {
        request_macos_screen_capture_permission()
    }

    #[cfg(not(target_os = "macos"))]
    {
        cmd_check_system_audio_permission()
    }
}

// ── macOS permission check ────────────────────────────────────────────────────

#[cfg(target_os = "macos")]
#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGPreflightScreenCaptureAccess() -> bool;
    fn CGRequestScreenCaptureAccess() -> bool;
}

#[cfg(target_os = "macos")]
fn screen_capture_granted() -> bool {
    unsafe { CGPreflightScreenCaptureAccess() }
}

#[cfg(target_os = "macos")]
fn make_screen_capture_status(granted: bool) -> SystemAudioPermissionStatus {
    if granted {
        SystemAudioPermissionStatus {
            state: PermissionState::Granted,
            message: "Screen & System Audio Recording permission is granted.".to_string(),
        }
    } else {
        SystemAudioPermissionStatus {
            state: PermissionState::Denied,
            message: "Permission required to capture system audio. Click \"Grant Access\" to allow.".to_string(),
        }
    }
}

#[cfg(target_os = "macos")]
fn check_macos_permission() -> SystemAudioPermissionStatus {
    make_screen_capture_status(screen_capture_granted())
}

#[cfg(target_os = "macos")]
fn request_macos_screen_capture_permission() -> SystemAudioPermissionStatus {
    // CGRequestScreenCaptureAccess adds the app to the System Settings list
    // and shows the permission dialog if not yet determined.
    // It returns the CURRENT state (not the user's answer), so we re-check
    // after a brief pause to pick up a just-granted permission.
    unsafe { CGRequestScreenCaptureAccess() };
    // Re-check — on macOS 14+ the status updates without restart.
    make_screen_capture_status(screen_capture_granted())
}

// ── Microphone permission ─────────────────────────────────────────────────────

/// Returns the current microphone permission status via native OS APIs.
/// On macOS this uses AVCaptureDevice (CoreAudio TCC), NOT the WebKit permission.
#[tauri::command]
pub fn cmd_check_mic_permission() -> MicPermissionStatus {
    #[cfg(target_os = "macos")]
    return check_macos_mic_status();

    #[cfg(not(target_os = "macos"))]
    MicPermissionStatus {
        state: PermissionState::Granted,
        message: "Microphone access is available.".to_string(),
    }
}

/// Triggers the macOS microphone permission dialog (if not yet determined)
/// and waits for the user's response before returning.
#[tauri::command]
pub async fn cmd_request_mic_permission() -> MicPermissionStatus {
    #[cfg(target_os = "macos")]
    return request_macos_mic_permission().await;

    #[cfg(not(target_os = "macos"))]
    MicPermissionStatus {
        state: PermissionState::Granted,
        message: "Microphone access is available.".to_string(),
    }
}

/// Opens System Settings → Privacy & Security → Microphone.
#[tauri::command]
pub fn cmd_open_mic_settings() {
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open")
            .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone")
            .spawn();
    }
}

#[cfg(target_os = "macos")]
#[link(name = "AVFoundation", kind = "framework")]
extern "C" {}

#[cfg(target_os = "macos")]
fn check_macos_mic_status() -> MicPermissionStatus {
    use objc2::runtime::AnyClass;
    use objc2::msg_send;
    use objc2_foundation::NSString;

    // AVAuthorizationStatus: 0=notDetermined, 1=restricted, 2=denied, 3=authorized
    let status: i64 = unsafe {
        let cls = match AnyClass::get(c"AVCaptureDevice") {
            Some(c) => c,
            None => {
                return MicPermissionStatus {
                    state: PermissionState::Unknown,
                    message: "AVFoundation unavailable.".to_string(),
                }
            }
        };
        let media_type = NSString::from_str("soun"); // AVMediaTypeAudio
        msg_send![cls, authorizationStatusForMediaType: &*media_type]
    };

    match status {
        3 => MicPermissionStatus {
            state: PermissionState::Granted,
            message: "Microphone access granted.".to_string(),
        },
        2 => MicPermissionStatus {
            state: PermissionState::Denied,
            message: "Microphone access denied. Open System Settings → Privacy & Security → Microphone.".to_string(),
        },
        1 => MicPermissionStatus {
            state: PermissionState::Denied,
            message: "Microphone access is restricted by device policy.".to_string(),
        },
        _ => MicPermissionStatus {
            state: PermissionState::Unknown,
            message: "Microphone permission has not been requested yet.".to_string(),
        },
    }
}

#[cfg(target_os = "macos")]
async fn request_macos_mic_permission() -> MicPermissionStatus {
    // If already determined, skip the dialog.
    let current = check_macos_mic_status();
    if current.state == PermissionState::Granted || current.state == PermissionState::Denied {
        return current;
    }

    // Open a brief cpal input stream to trigger the macOS TCC privacy dialog.
    // On macOS, AudioQueueNewInput (used by cpal) blocks the calling thread until
    // the user grants or denies permission. After the call we check the actual
    // AVCaptureDevice authorization status which will now be determined.
    tokio::task::spawn_blocking(|| {
        use cpal::traits::{DeviceTrait, HostTrait};
        use cpal::SampleFormat;

        let host = cpal::default_host();
        if let Some(device) = host.default_input_device() {
            if let Ok(config) = device.default_input_config() {
                // The stream open triggers the TCC dialog synchronously.
                // We don't care about the result — just that the attempt was made.
                let _stream = match config.sample_format() {
                    SampleFormat::F32 => device.build_input_stream(
                        &config.into(),
                        |_: &[f32], _: &cpal::InputCallbackInfo| {},
                        |_: cpal::StreamError| {},
                        None,
                    ),
                    SampleFormat::I16 => device.build_input_stream(
                        &config.into(),
                        |_: &[i16], _: &cpal::InputCallbackInfo| {},
                        |_: cpal::StreamError| {},
                        None,
                    ),
                    _ => device.build_input_stream(
                        &config.into(),
                        |_: &[f32], _: &cpal::InputCallbackInfo| {},
                        |_: cpal::StreamError| {},
                        None,
                    ),
                };
            }
        }
        // Return the now-determined AVCaptureDevice status.
        check_macos_mic_status()
    })
    .await
    .unwrap_or(MicPermissionStatus {
        state: PermissionState::Unknown,
        message: "Permission check failed.".to_string(),
    })
}

// ── Linux permission check ────────────────────────────────────────────────────

#[cfg(target_os = "linux")]
fn check_linux_permission() -> SystemAudioPermissionStatus {
    let has_pacat = std::process::Command::new("which")
        .arg("pacat")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);

    let has_pwcat = std::process::Command::new("which")
        .arg("pw-cat")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);

    if has_pacat || has_pwcat {
        SystemAudioPermissionStatus {
            state: PermissionState::Granted,
            message: "Audio capture tools found. System audio capture is available.".to_string(),
        }
    } else {
        SystemAudioPermissionStatus {
            state: PermissionState::Denied,
            message: "PulseAudio utilities not found. Install with: sudo apt install pulseaudio-utils (Debian/Ubuntu) or sudo dnf install pulseaudio-utils (Fedora).".to_string(),
        }
    }
}
