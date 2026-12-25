//! Built-in local AI for meeting notes.
//!
//! The installer ships llama.cpp's `llama-server` as a Tauri sidecar
//! (`externalBin`, built by `scripts/build-llama-server.*`). The model is not
//! bundled: the user chooses to download it (once, ~2 GB) into the app's
//! models folder. For each notes job the server is started on a free loopback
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

/// Model used for local notes: Llama 3.2 3B Instruct, 4-bit (Q4_K_M).
pub const MODEL_ID: &str = "llama-3.2-3b-instruct-q4_k_m";
pub const MODEL_FILE: &str = "Llama-3.2-3B-Instruct-Q4_K_M.gguf";
const MODEL: ModelFile = ModelFile {
    url: "https://huggingface.co/bartowski/Llama-3.2-3B-Instruct-GGUF/resolve/main/Llama-3.2-3B-Instruct-Q4_K_M.gguf",
    sha256: "6c1a2b41161032677be168d354123594c0e6e67d2b9227c84f296ad037c728ff",
    size_bytes: 2_019_377_696,
};

/// Context window for the server; the notes prompts chunk transcripts to
/// ~1,500 words, well inside this.
const CONTEXT_TOKENS: &str = "8192";
/// Loading a 2 GB model from a cold disk can take a while on older machines.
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
    download: Mutex<Download>,
}

impl LocalAi {
    pub fn new(models_dir: PathBuf) -> Self {
        let server_bin = locate_server_binary();
        match &server_bin {
            Some(p) => log::info!("[local-ai] server binary: {}", p.display()),
            None => log::warn!("[local-ai] llama-server not found next to the app executable"),
        }
        let local = LocalAi { models_dir, server_bin, download: Mutex::new(Download::Idle) };
        local.stop_leftover_servers();
        local
    }

    /// Stops servers left running by a previous app process that was killed
    /// mid-job (force quit, crash, dev restart), which would otherwise hold
    /// ~3 GB of memory until reboot. Call only at startup, before any job can
    /// start a server. A process counts as ours only when its command line is
    /// exactly this app's server binary followed by this app's model path.
    fn stop_leftover_servers(&self) {
        let Some(bin) = &self.server_bin else { return };
        let ours = format!("{} --model {}", bin.display(), self.model_path().display());
        for pid in leftover_server_pids(&ours) {
            log::warn!("[local-ai] stopping leftover server pid {pid} from a previous run");
            let _ = Command::new("kill").arg(pid.to_string()).status();
        }
    }

    fn model_path(&self) -> PathBuf {
        self.models_dir.join(MODEL_FILE)
    }

    pub fn status(&self) -> LocalAiStatus {
        let model = match &*self.download.lock().unwrap() {
            Download::Running { percent } => ModelState::Downloading { percent: *percent },
            _ if MODEL.is_installed(&self.model_path()) => ModelState::Ready,
            Download::Failed(message) => ModelState::Failed { message: message.clone() },
            Download::Idle => ModelState::NotDownloaded,
        };
        LocalAiStatus {
            server_bundled: self.server_bin.is_some(),
            model,
            model_size_bytes: MODEL.size_bytes,
        }
    }

    /// Why local notes cannot run right now, in words for the person using the
    /// app; `None` when ready.
    pub fn unavailable_reason(&self) -> Option<String> {
        if self.server_bin.is_none() {
            return Some(
                "This copy of the app doesn't include the local AI. Choose Groq or Gemini instead."
                    .to_string(),
            );
        }
        match self.status().model {
            ModelState::Ready => None,
            ModelState::Downloading { percent } => Some(format!(
                "The local AI model is still downloading ({percent}%). Try again when it finishes."
            )),
            _ => Some(
                "The local AI model isn't downloaded yet. Download it in Settings → AI Notes, or choose Groq or Gemini."
                    .to_string(),
            ),
        }
    }

    /// Downloads the model if needed, emitting progress events. Returns
    /// immediately when the model is present or a download is running.
    pub async fn download(&self, app: &AppHandle) -> Result<(), String> {
        {
            let mut state = self.download.lock().unwrap();
            if matches!(*state, Download::Running { .. }) {
                return Ok(());
            }
            MODEL.remove_if_damaged(&self.model_path());
            if MODEL.is_installed(&self.model_path()) {
                app.emit(EVENT_READY, ()).ok();
                return Ok(());
            }
            *state = Download::Running { percent: 0 };
        }
        let result = MODEL
            .download(&self.model_path(), |pct| {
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
        let port = free_loopback_port()?;
        let log_path = self.models_dir.join(crate::models::SERVER_LOG);
        let log = File::create(&log_path).map_err(|e| format!("Couldn't create {}: {e}", log_path.display()))?;
        let log_err = log.try_clone().map_err(|e| e.to_string())?;

        let child = Command::new(bin)
            .arg("--model").arg(self.model_path())
            .args(["--host", "127.0.0.1", "--port", &port.to_string()])
            .args(["--ctx-size", CONTEXT_TOKENS, "--n-gpu-layers", "99"])
            .stdin(Stdio::null())
            .stdout(log)
            .stderr(log_err)
            .spawn()
            .map_err(|e| format!("Couldn't start the local AI: {e}"))?;
        log::info!("[local-ai] server pid {} starting on port {port}", child.id());

        let mut server = LocalServer { child, base_url: format!("http://127.0.0.1:{port}/v1"), log_path };
        server.wait_until_ready(port)?;
        Ok(server)
    }
}

/// One running `llama-server` process. Stopped and reaped on drop.
pub struct LocalServer {
    child: Child,
    base_url: String,
    log_path: PathBuf,
}

impl LocalServer {
    /// OpenAI-compatible base URL, e.g. `http://127.0.0.1:53211/v1`.
    pub fn base_url(&self) -> &str {
        &self.base_url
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
    use super::parse_ps_matches;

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
