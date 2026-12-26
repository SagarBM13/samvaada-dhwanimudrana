//! Built-in local AI for meeting notes.
//!
//! The installer ships llama.cpp's `llama-server` as a Tauri sidecar
//! (`externalBin`, built by `scripts/build-llama-server.*`). The model is not
//! bundled: the user chooses to download it once into the app's models
//! folder. Two models are offered: a standard one (~2.5 GB) and a light one
//! (~1.3 GB) for computers with less memory. For each notes job the server is started on a free loopback
//! port, used through its OpenAI-compatible API, and stopped when the job ends,
//! so the model only occupies memory while notes are being generated.
//!
//! Ownership: `LocalAi` owns the model file and download state; a
//! `LocalServer` owns one running server process and stops it on drop.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::{AppHandle, Emitter};

use crate::download::ModelFile;

/// A local notes model: the file to download and how to run it.
pub struct LocalModel {
    /// Stable name stored in settings: "standard" or "light".
    pub variant: &'static str,
    pub id: &'static str,
    pub file: &'static str,
    download: ModelFile,
    server_args: &'static [&'static str],
}

/// Gemma 3 4B Instruct, 4-bit (Q4_K_M).
pub const STANDARD: LocalModel = LocalModel {
    variant: "standard",
    id: "gemma-3-4b-it-q4_k_m",
    file: "google_gemma-3-4b-it-Q4_K_M.gguf",
    download: ModelFile {
        url: "https://huggingface.co/bartowski/google_gemma-3-4b-it-GGUF/resolve/main/google_gemma-3-4b-it-Q4_K_M.gguf",
        sha256: "4996030242583a40aa151ff93f49ed787ac8c25e4120c3ae4588b2e2a7d1ae94",
        size_bytes: 2_489_758_112,
    },
    server_args: &[],
};

/// Qwen 3.5 2B, 4-bit (Q4_K_M). Thinking is turned off: with it on, the
/// reasoning uses up the reply budget and the notes come back empty.
pub const LIGHT: LocalModel = LocalModel {
    variant: "light",
    id: "qwen3.5-2b-q4_k_m",
    file: "Qwen3.5-2B-Q4_K_M.gguf",
    download: ModelFile {
        url: "https://huggingface.co/unsloth/Qwen3.5-2B-GGUF/resolve/main/Qwen3.5-2B-Q4_K_M.gguf",
        sha256: "aaf42c8b7c3cab2bf3d69c355048d4a0ee9973d48f16c731c0520ee914699223",
        size_bytes: 1_280_835_840,
    },
    server_args: &["--reasoning-budget", "0"],
};

pub const MODELS: [&LocalModel; 2] = [&STANDARD, &LIGHT];

/// Computers with less memory than this get the light model by default.
const LIGHT_BELOW_MEMORY_BYTES: u64 = 12 * 1024 * 1024 * 1024;

pub fn model_for_variant(variant: &str) -> Option<&'static LocalModel> {
    MODELS.into_iter().find(|m| m.variant == variant)
}

/// The light model when the computer has less than 12 GB of memory;
/// otherwise, or when memory is unknown, the standard model.
pub fn recommended_model(memory_bytes: Option<u64>) -> &'static LocalModel {
    match memory_bytes {
        Some(bytes) if bytes < LIGHT_BELOW_MEMORY_BYTES => &LIGHT,
        _ => &STANDARD,
    }
}

/// The model to use: the user's choice, else a model already downloaded
/// (standard first), else the recommendation for this computer's memory.
fn initial_model(models_dir: &Path, chosen: Option<&str>, memory_bytes: Option<u64>) -> &'static LocalModel {
    chosen
        .and_then(model_for_variant)
        .or_else(|| MODELS.into_iter().find(|m| m.download.is_installed(&models_dir.join(m.file))))
        .unwrap_or_else(|| recommended_model(memory_bytes))
}

/// Context window for the server; the notes prompts chunk transcripts to
/// ~1,500 words, well inside this.
const CONTEXT_TOKENS: &str = "8192";
/// Loading a 2.5 GB model from a cold disk can take a while on older machines.
const STARTUP_TIMEOUT: Duration = Duration::from_secs(120);

pub const EVENT_PROGRESS: &str = "local-ai-progress";
pub const EVENT_READY: &str = "local-ai-ready";
pub const EVENT_ERROR: &str = "local-ai-error";

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ModelState {
    NotDownloaded,
    Downloading { percent: u8 },
    Ready,
    Failed { message: String },
}

#[derive(Debug, Clone, Serialize)]
pub struct LocalAiStatus {
    /// The local AI server is included in this build.
    pub server_bundled: bool,
    pub model: ModelState,
    pub model_size_bytes: u64,
    /// "standard" or "light": the model local notes use.
    pub variant: &'static str,
    /// The variant suggested for this computer's memory.
    pub recommended: &'static str,
    pub memory_bytes: Option<u64>,
    pub options: Vec<LocalModelOption>,
}

#[derive(Debug, Clone, Serialize)]
pub struct LocalModelOption {
    pub variant: &'static str,
    pub size_bytes: u64,
    pub installed: bool,
}

/// Transient download state; `Ready`/`NotDownloaded` come from the file itself.
enum Download {
    Idle,
    Running { percent: u8 },
    Failed(String),
}

pub struct LocalAi {
    models_dir: PathBuf,
    server_bin: Option<PathBuf>,
    memory_bytes: Option<u64>,
    model: Mutex<&'static LocalModel>,
    download: Mutex<Download>,
}

impl LocalAi {
    /// `chosen` is the variant saved in settings, if the user picked one.
    pub fn new(models_dir: PathBuf, chosen: Option<&str>) -> Self {
        let server_bin = locate_server_binary();
        match &server_bin {
            Some(p) => log::info!("[local-ai] server binary: {}", p.display()),
            None => log::warn!("[local-ai] llama-server not found next to the app executable"),
        }
        let memory_bytes = total_memory_bytes();
        let model = initial_model(&models_dir, chosen, memory_bytes);
        log::info!("[local-ai] notes model: {} (memory {:?} bytes)", model.id, memory_bytes);
        let local = LocalAi {
            models_dir,
            server_bin,
            memory_bytes,
            model: Mutex::new(model),
            download: Mutex::new(Download::Idle),
        };
        local.stop_leftover_servers();
        local
    }

    fn model(&self) -> &'static LocalModel {
        *self.model.lock().unwrap()
    }

    /// Switches local notes to `variant`. Refused while a download runs.
    pub fn set_variant(&self, variant: &str) -> Result<(), String> {
        let model = model_for_variant(variant).ok_or_else(|| format!("unknown local model: {variant}"))?;
        let download = self.download.lock().unwrap();
        if matches!(*download, Download::Running { .. }) {
            return Err("Wait for the current download to finish before switching models.".into());
        }
        *self.model.lock().unwrap() = model;
        Ok(())
    }

    /// Stops servers left running by a previous app process that was killed
    /// mid-job (force quit, crash, dev restart), which would otherwise hold
    /// ~3 GB of memory until reboot. Call only at startup, before any job can
    /// start a server. A process counts as ours only when its command line is
    /// exactly this app's server binary followed by this app's model path.
    fn stop_leftover_servers(&self) {
        let Some(bin) = &self.server_bin else { return };
        for model in MODELS {
            let ours = format!("{} --model {}", bin.display(), self.path_of(model).display());
            for pid in leftover_server_pids(&ours) {
                log::warn!("[local-ai] stopping leftover server pid {pid} from a previous run");
                let _ = Command::new("kill").arg(pid.to_string()).status();
            }
        }
    }

    fn path_of(&self, model: &LocalModel) -> PathBuf {
        self.models_dir.join(model.file)
    }

    pub fn status(&self) -> LocalAiStatus {
        let current = self.model();
        let model = match &*self.download.lock().unwrap() {
            Download::Running { percent } => ModelState::Downloading { percent: *percent },
            _ if current.download.is_installed(&self.path_of(current)) => ModelState::Ready,
            Download::Failed(message) => ModelState::Failed { message: message.clone() },
            Download::Idle => ModelState::NotDownloaded,
        };
        LocalAiStatus {
            server_bundled: self.server_bin.is_some(),
            model,
            model_size_bytes: current.download.size_bytes,
            variant: current.variant,
            recommended: recommended_model(self.memory_bytes).variant,
            memory_bytes: self.memory_bytes,
            options: MODELS
                .into_iter()
                .map(|m| LocalModelOption {
                    variant: m.variant,
                    size_bytes: m.download.size_bytes,
                    installed: m.download.is_installed(&self.path_of(m)),
                })
                .collect(),
        }
    }

    /// Why local notes cannot run right now, in words for the person using the
    /// app; `None` when ready.
    pub fn unavailable_reason(&self) -> Option<String> {
        if self.server_bin.is_none() {
            return Some(
                "This copy of the app doesn't include the local AI. Choose another way to make notes in Settings → AI Notes."
                    .to_string(),
            );
        }
        match self.status().model {
            ModelState::Ready => None,
            ModelState::Downloading { percent } => Some(format!(
                "The local AI model is still downloading ({percent}%). Try again when it finishes."
            )),
            _ => Some(
                "The local AI model isn't downloaded yet. Download it in Settings → AI Notes, or choose another way to make notes there."
                    .to_string(),
            ),
        }
    }

    /// Downloads the model if needed, emitting progress events. Returns
    /// immediately when the model is present or a download is running.
    pub async fn download(&self, app: &AppHandle) -> Result<(), String> {
        let model = {
            let mut state = self.download.lock().unwrap();
            if matches!(*state, Download::Running { .. }) {
                return Ok(());
            }
            let model = self.model();
            let path = self.path_of(model);
            if model.download.is_installed(&path) {
                app.emit(EVENT_READY, ()).ok();
                return Ok(());
            }
            *state = Download::Running { percent: 0 };
            model
        };
        let result = model
            .download
            .download(&self.path_of(model), |pct| {
                *self.download.lock().unwrap() = Download::Running { percent: pct };
                app.emit(EVENT_PROGRESS, pct).ok();
            })
            .await;
        let mut state = self.download.lock().unwrap();
        match &result {
            Ok(()) => {
                *state = Download::Idle;
                app.emit(EVENT_READY, ()).ok();
                log::info!("[local-ai] model ready");
            }
            Err(e) => {
                *state = Download::Failed(e.clone());
                app.emit(EVENT_ERROR, e.clone()).ok();
                log::error!("[local-ai] model download failed: {e}");
            }
        }
        result
    }

    /// Starts the bundled server with the downloaded model and waits until it
    /// is ready to answer. The server stops when the returned value is dropped.
    pub fn start_server(&self) -> Result<LocalServer, String> {
        if let Some(reason) = self.unavailable_reason() {
            return Err(reason);
        }
        let bin = self.server_bin.as_ref().ok_or("local AI server missing")?;
        let model = self.model();
        let port = free_loopback_port()?;
        let log_path = self.models_dir.join(crate::models::SERVER_LOG);
        let log = File::create(&log_path).map_err(|e| format!("Couldn't create {}: {e}", log_path.display()))?;
        let log_err = log.try_clone().map_err(|e| e.to_string())?;

        let child = Command::new(bin)
            .arg("--model").arg(self.path_of(model))
            .args(["--host", "127.0.0.1", "--port", &port.to_string()])
            .args(["--ctx-size", CONTEXT_TOKENS, "--n-gpu-layers", "99"])
            .args(model.server_args)
            .stdin(Stdio::null())
            .stdout(log)
            .stderr(log_err)
            .spawn()
            .map_err(|e| format!("Couldn't start the local AI: {e}"))?;
        log::info!("[local-ai] server pid {} starting on port {port}", child.id());

        let mut server = LocalServer {
            child,
            base_url: format!("http://127.0.0.1:{port}/v1"),
            model_id: model.id,
            log_path,
        };
        server.wait_until_ready(port)?;
        Ok(server)
    }
}

/// One running `llama-server` process. Stopped and reaped on drop.
pub struct LocalServer {
    child: Child,
    base_url: String,
    model_id: &'static str,
    log_path: PathBuf,
}

impl LocalServer {
    /// OpenAI-compatible base URL, e.g. `http://127.0.0.1:53211/v1`.
    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    pub fn model_id(&self) -> &'static str {
        self.model_id
    }

    fn wait_until_ready(&mut self, port: u16) -> Result<(), String> {
        let health = format!("http://127.0.0.1:{port}/health");
        let http = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(2))
            .build()
            .map_err(|e| e.to_string())?;
        let started = Instant::now();
        while started.elapsed() < STARTUP_TIMEOUT {
            if let Ok(Some(status)) = self.child.try_wait() {
                return Err(format!(
                    "The local AI stopped while starting ({status}). Details: {}",
                    log_tail(&self.log_path)
                ));
            }
            // 503 while the model loads, 200 once it can serve requests.
            if http.get(&health).send().is_ok_and(|r| r.status().is_success()) {
                log::info!("[local-ai] server ready in {:.1}s", started.elapsed().as_secs_f32());
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        Err(format!(
            "The local AI took too long to start. Details: {}",
            log_tail(&self.log_path)
        ))
    }
}

impl Drop for LocalServer {
    fn drop(&mut self) {
        if let Err(e) = self.child.kill() {
            log::warn!("[local-ai] kill failed: {e}");
        }
        match self.child.wait() {
            Ok(status) => log::info!("[local-ai] server stopped ({status})"),
            Err(e) => log::warn!("[local-ai] wait failed: {e}"),
        }
    }
}

/// Tauri copies `externalBin` sidecars next to the main executable, without
/// the target-triple suffix (in dev under `target/<profile>/`, in the bundle
/// under `Contents/MacOS/`).
fn locate_server_binary() -> Option<PathBuf> {
    let name = if cfg!(windows) { "llama-server.exe" } else { "llama-server" };
    let dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
    let path = dir.join(name);
    path.is_file().then_some(path)
}

/// PIDs whose full command line starts with `ours`. Unix only; on Windows
/// leftover servers are not detected yet.
#[cfg(unix)]
fn leftover_server_pids(ours: &str) -> Vec<u32> {
    let Ok(out) = Command::new("ps").args(["-axo", "pid=,command="]).output() else {
        return Vec::new();
    };
    parse_ps_matches(&String::from_utf8_lossy(&out.stdout), ours)
}

#[cfg(not(unix))]
fn leftover_server_pids(_ours: &str) -> Vec<u32> {
    Vec::new()
}

/// Parses `ps -axo pid=,command=` output, keeping PIDs whose command line is
/// `ours` optionally followed by more arguments.
#[cfg_attr(not(unix), allow(dead_code))]
fn parse_ps_matches(ps_output: &str, ours: &str) -> Vec<u32> {
    ps_output
        .lines()
        .filter_map(|line| {
            let (pid, command) = line.trim_start().split_once(char::is_whitespace)?;
            let rest = command.trim_start().strip_prefix(ours)?;
            (rest.is_empty() || rest.starts_with(' ')).then(|| pid.parse().ok())?
        })
        .collect()
}

/// Physical memory of this computer, when it can be read.
#[cfg(target_os = "macos")]
fn total_memory_bytes() -> Option<u64> {
    let out = Command::new("sysctl").args(["-n", "hw.memsize"]).output().ok()?;
    String::from_utf8_lossy(&out.stdout).trim().parse().ok()
}

#[cfg(target_os = "linux")]
fn total_memory_bytes() -> Option<u64> {
    parse_meminfo_total(&std::fs::read_to_string("/proc/meminfo").ok()?)
}

#[cfg(target_os = "windows")]
fn total_memory_bytes() -> Option<u64> {
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut status = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    unsafe { GlobalMemoryStatusEx(&mut status) }.ok()?;
    Some(status.ullTotalPhys)
}

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
fn total_memory_bytes() -> Option<u64> {
    None
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn parse_meminfo_total(meminfo: &str) -> Option<u64> {
    let line = meminfo.lines().find(|l| l.starts_with("MemTotal:"))?;
    let kib: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
    Some(kib * 1024)
}

fn free_loopback_port() -> Result<u16, String> {
    let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| format!("No free local port: {e}"))?;
    listener.local_addr().map(|a| a.port()).map_err(|e| e.to_string())
}

/// Last ~600 bytes of the server log, for error messages.
fn log_tail(path: &Path) -> String {
    let Ok(mut f) = File::open(path) else { return "no log".to_string() };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    let _ = f.seek(SeekFrom::Start(len.saturating_sub(600)));
    let mut buf = Vec::new();
    let _ = f.read_to_end(&mut buf);
    String::from_utf8_lossy(&buf).trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    const GB: u64 = 1024 * 1024 * 1024;

    #[test]
    fn light_model_only_below_twelve_gigabytes() {
        assert_eq!(recommended_model(Some(8 * GB)).variant, "light");
        assert_eq!(recommended_model(Some(16 * GB)).variant, "standard");
        assert_eq!(recommended_model(None).variant, "standard");
    }

    #[test]
    fn choice_then_downloaded_model_then_memory_decide() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(initial_model(dir.path(), None, Some(8 * GB)).variant, "light");
        assert_eq!(initial_model(dir.path(), Some("standard"), Some(8 * GB)).variant, "standard");

        let standard = dir.path().join(STANDARD.file);
        std::fs::File::create(&standard).unwrap().set_len(STANDARD.download.size_bytes).unwrap();
        assert_eq!(initial_model(dir.path(), None, Some(8 * GB)).variant, "standard", "an existing download keeps being used");
        assert_eq!(initial_model(dir.path(), Some("light"), Some(16 * GB)).variant, "light");
        assert_eq!(initial_model(dir.path(), Some("bogus"), Some(16 * GB)).variant, "standard");
    }

    #[test]
    fn reads_total_memory_from_meminfo() {
        assert_eq!(parse_meminfo_total("MemTotal:       16318428 kB\nMemFree: 1 kB\n"), Some(16318428 * 1024));
        assert_eq!(parse_meminfo_total("MemFree: 1 kB\n"), None);
    }

    #[test]
    fn matches_only_this_apps_server_and_model() {
        let ours = "/App/llama-server --model /Data/models/m.gguf";
        let ps = "  101 /App/llama-server --model /Data/models/m.gguf --host 127.0.0.1 --port 5000\n\
                    102 /Other/llama-server --model /Data/models/m.gguf --port 5001\n\
                    103 /App/llama-server --model /Data/models/m.gguf.part\n\
                    104 /App/llama-server --model /Data/models/m.gguf\n\
                    105 vim /App/llama-server --model /Data/models/m.gguf\n";
        assert_eq!(parse_ps_matches(ps, ours), vec![101, 104]);
    }
}
