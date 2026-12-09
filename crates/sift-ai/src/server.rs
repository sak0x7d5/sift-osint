//! Make a `llama-server` exist without the user having to think about one
//! (port of `llama_server.py`).
//!
//! The rule it keeps everywhere: **never touch a server it did not start.**
//! A server already listening is adopted untouched; [`ManagedLlamaServer::stop`]
//! is a no-op unless this process spawned one, and then it stops the whole
//! tree (in router mode each loaded model is its own child process).
//!
//! Like the Python, it launches from a generated `--models-preset` rather
//! than `--models-dir`: the preset takes absolute paths, so any folder layout
//! works and llama.cpp's `<dir>/<repo>/*.gguf` rule never reaches the user.
//!
//! Two additions the Python does not have, both for the desktop app: the
//! child's stdout/stderr are kept (the last [`OUTPUT_LINES`] lines), for the
//! Details box when start-up fails, instead of being sent to DEVNULL; and on
//! Windows the child gets `CREATE_NO_WINDOW` so a GUI does not flash a
//! console. Dropping a running [`ManagedLlamaServer`] also stops its tree, so
//! an aborted pipeline task cannot leak a model in memory.

use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use sift_store::config::AiSettings;
use tokio::io::{AsyncBufReadExt, AsyncRead, BufReader};
use tokio::process::{Child, Command};

/// `SERVER_EXECUTABLE`.
pub const SERVER_EXECUTABLE: &str = "llama-server";
/// `MAX_SCAN_DEPTH`.
pub const MAX_SCAN_DEPTH: usize = 6;
/// `STARTUP_TIMEOUT_SECONDS`.
pub const STARTUP_TIMEOUT: Duration = Duration::from_secs(90);
/// `HEALTH_POLL_SECONDS`.
pub const HEALTH_POLL: Duration = Duration::from_millis(500);
/// `REASONING_FORMAT`: routes native thinking into `reasoning_content`.
pub const REASONING_FORMAT: &str = "deepseek";
/// `GPU_LAYERS`.
pub const GPU_LAYERS: u32 = 99;
/// How many lines of the child's output are kept.
pub const OUTPUT_LINES: usize = 50;

const NON_CHAT_MARKERS: [&str; 4] = ["mmproj", "vocoder", "-embed", "embedding"];

/// `LlamaServerError`: could not start llama-server, with a printable reason.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LlamaServerError {
    /// No binary configured or on `PATH`.
    #[error(
        "Could not find {SERVER_EXECUTABLE}. Install llama.cpp and make sure it is on your \
         PATH, or point Sift at it with `sift-osint setup ai --server-binary <path>`."
    )]
    BinaryNotFound,
    /// No usable models folder, or no models in it.
    #[error("{0}")]
    NoModels(String),
    /// It would not start, or did not answer in time.
    #[error("{0}")]
    Start(String),
}

/// `ServerStatus`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerStatus {
    pub running: bool,
    pub started_by_us: bool,
    pub detail: String,
}

fn is_chat_model(path: &Path) -> bool {
    let name = path
        .file_name()
        .map(|n| sift_core::pyunicode::casefold(&n.to_string_lossy()))
        .unwrap_or_default();
    !NON_CHAT_MARKERS.iter().any(|marker| name.contains(marker))
}

/// `discover_models`: every usable GGUF under these roots, keyed by filename
/// stem; first root wins. Walks with pruning, at most [`MAX_SCAN_DEPTH`]
/// levels, skipping `.`/`$` directories.
pub fn discover_models(roots: &[PathBuf]) -> BTreeMap<String, PathBuf> {
    let mut found = BTreeMap::new();
    for root in roots {
        if root.is_dir() {
            walk(root, 0, &mut found);
        }
    }
    found
}

fn walk(dir: &Path, depth: usize, found: &mut BTreeMap<String, PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut files = Vec::new();
    let mut dirs = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        match entry.file_type() {
            Ok(kind) if kind.is_dir() => {
                if !name.starts_with('.') && !name.starts_with('$') {
                    dirs.push(entry.path());
                }
            }
            Ok(_) => files.push((name, entry.path())),
            Err(_) => {}
        }
    }
    files.sort();
    for (name, path) in files {
        if !name.ends_with(".gguf") || !is_chat_model(&path) {
            continue;
        }
        let stem = name.strip_suffix(".gguf").unwrap_or(&name).to_owned();
        found.entry(stem).or_insert(path);
    }
    if depth >= MAX_SCAN_DEPTH {
        return;
    }
    dirs.sort();
    for sub in dirs {
        walk(&sub, depth + 1, found);
    }
}

/// `write_preset`: the INI `--models-preset` reads. `jinja` (what makes
/// `chat_template_kwargs` work) and `reasoning-format = deepseek` are set per
/// model, because router instances do not inherit parent flags.
pub fn write_preset(models: &BTreeMap<String, PathBuf>, destination: &Path) -> std::io::Result<()> {
    if let Some(parent) = destination.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let sections: Vec<String> = models
        .iter()
        .map(|(name, path)| {
            format!(
                "[{name}]\njinja = 1\nreasoning-format = {REASONING_FORMAT}\n\
                 n-gpu-layers = {GPU_LAYERS}\nmodel = {}\n",
                path.to_string_lossy().replace('\\', "/")
            )
        })
        .collect();
    std::fs::write(destination, sections.join("\n"))
}

/// `resolve_binary`: the configured executable (only if it exists), else
/// `llama-server` on `PATH`.
pub fn resolve_binary(settings: &AiSettings) -> Option<PathBuf> {
    if let Some(configured) = settings.server_binary.as_deref().filter(|s| !s.is_empty()) {
        let path = expand_user(configured);
        return path.is_file().then_some(path);
    }
    which(SERVER_EXECUTABLE)
}

fn expand_user(path: &str) -> PathBuf {
    if let Some(rest) = path.strip_prefix('~')
        && (rest.is_empty() || rest.starts_with('/') || rest.starts_with('\\'))
        && let Some(home) = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
    {
        return PathBuf::from(home).join(rest.trim_start_matches(['/', '\\']));
    }
    PathBuf::from(path)
}

fn which(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    let extensions: Vec<String> = if cfg!(windows) {
        std::env::var("PATHEXT")
            .unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into())
            .split(';')
            .filter(|e| !e.is_empty())
            .map(str::to_owned)
            .collect()
    } else {
        vec![String::new()]
    };
    for dir in std::env::split_paths(&path) {
        for extension in &extensions {
            let candidate = dir.join(format!("{name}{extension}"));
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

fn host_and_port(base_url: &str) -> (String, u16) {
    match sift_core::pyurl::urlsplit(base_url) {
        Ok(parsed) => {
            let host = parsed.hostname().filter(|h| !h.is_empty());
            let port = parsed
                .netloc
                .rsplit_once(':')
                .and_then(|(_, port)| port.parse::<u16>().ok());
            (
                host.unwrap_or_else(|| "127.0.0.1".into()),
                port.unwrap_or(8080),
            )
        }
        Err(_) => ("127.0.0.1".into(), 8080),
    }
}

/// `is_listening`: whether anything answers `/health`. A 503 counts (still
/// loading: the port is taken and a second server would fail to bind).
pub async fn is_listening(base_url: &str, timeout: Duration) -> bool {
    let Ok(client) = reqwest::Client::builder()
        .timeout(timeout)
        .no_proxy()
        .build()
    else {
        return false;
    };
    match client
        .get(format!("{}/health", base_url.trim_end_matches('/')))
        .send()
        .await
    {
        Ok(response) => {
            let status = response.status().as_u16();
            status < 500 || status == 503
        }
        Err(_) => false,
    }
}

/// The kept output lines, shared with the reader tasks.
type OutputBuffer = Arc<Mutex<VecDeque<String>>>;
/// Called with each output line as it arrives (for `server_output`).
pub type OutputCallback = Arc<dyn Fn(&str) + Send + Sync>;

/// Owns a llama-server process, but only one it started itself.
pub struct ManagedLlamaServer {
    settings: AiSettings,
    preset_path: PathBuf,
    child: Option<Child>,
    output: OutputBuffer,
    on_output: Option<OutputCallback>,
}

impl ManagedLlamaServer {
    /// `preset_path` defaults to `llama-models.ini` beside the config file
    /// (Sift's bookkeeping, not the user's data), resolved by the caller with
    /// `sift_store::config::config_path`.
    pub fn new(settings: AiSettings, preset_path: PathBuf) -> Self {
        Self {
            settings,
            preset_path,
            child: None,
            output: Arc::new(Mutex::new(VecDeque::new())),
            on_output: None,
        }
    }

    /// Receive each line the child prints.
    pub fn with_output_callback(mut self, callback: OutputCallback) -> Self {
        self.on_output = Some(callback);
        self
    }

    pub fn started_by_us(&self) -> bool {
        self.child.is_some()
    }

    /// The last lines the child printed (empty for an adopted server).
    pub fn last_output(&self) -> Vec<String> {
        self.output
            .lock()
            .expect("not poisoned")
            .iter()
            .cloned()
            .collect()
    }

    fn command(&self, binary: &Path, preset: &Path) -> Command {
        let (host, port) = host_and_port(&self.settings.base_url);
        let mut command = Command::new(binary);
        command
            .arg("--models-preset")
            .arg(preset)
            .arg("--host")
            .arg(host)
            .arg("--port")
            .arg(port.to_string())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        {
            const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW);
        }
        #[cfg(unix)]
        {
            command.process_group(0);
        }
        command
    }

    /// `ensure_running`: adopt what is listening, else discover models,
    /// write the preset, spawn, and wait up to [`STARTUP_TIMEOUT`].
    pub async fn ensure_running(&mut self) -> Result<ServerStatus, LlamaServerError> {
        if is_listening(&self.settings.base_url, Duration::from_secs(2)).await {
            return Ok(ServerStatus {
                running: true,
                started_by_us: false,
                detail: "Using the llama-server already listening.".into(),
            });
        }
        let binary = resolve_binary(&self.settings).ok_or(LlamaServerError::BinaryNotFound)?;
        let Some(configured) = self.settings.models_dir.clone().filter(|d| !d.is_empty()) else {
            return Err(LlamaServerError::NoModels(
                "No models folder is set. Choose one in the model picker, or pass \
                 --models-dir <folder>."
                    .into(),
            ));
        };
        let root = expand_user(&configured);
        if !root.is_dir() {
            return Err(LlamaServerError::NoModels(format!(
                "Models folder does not exist: {configured}"
            )));
        }
        let roots = vec![root.clone()];
        let models = tokio::task::spawn_blocking(move || discover_models(&roots))
            .await
            .unwrap_or_default();
        if models.is_empty() {
            return Err(LlamaServerError::NoModels(format!(
                "No .gguf models found in {} -- any layout works, it searches inside, so this \
                 folder has none.",
                root.display()
            )));
        }
        write_preset(&models, &self.preset_path).map_err(|error| {
            LlamaServerError::Start(format!(
                "Could not write {}: {error}",
                self.preset_path.display()
            ))
        })?;
        self.spawn(&binary).await?;
        Ok(ServerStatus {
            running: true,
            started_by_us: true,
            detail: format!(
                "Started llama-server with {} model{}.",
                models.len(),
                if models.len() == 1 { "" } else { "s" }
            ),
        })
    }

    fn capture(&self, stream: impl AsyncRead + Unpin + Send + 'static) {
        let output = Arc::clone(&self.output);
        let callback = self.on_output.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(stream).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                if let Some(callback) = &callback {
                    callback(&line);
                }
                let mut buffer = output.lock().expect("not poisoned");
                if buffer.len() == OUTPUT_LINES {
                    buffer.pop_front();
                }
                buffer.push_back(line);
            }
        });
    }

    async fn spawn(&mut self, binary: &Path) -> Result<(), LlamaServerError> {
        let mut child = self
            .command(binary, &self.preset_path)
            .spawn()
            .map_err(|error| {
                LlamaServerError::Start(format!("Could not start {}: {error}", binary.display()))
            })?;
        if let Some(stdout) = child.stdout.take() {
            self.capture(stdout);
        }
        if let Some(stderr) = child.stderr.take() {
            self.capture(stderr);
        }
        self.child = Some(child);

        let deadline = tokio::time::Instant::now() + STARTUP_TIMEOUT;
        while tokio::time::Instant::now() < deadline {
            let exited = match self.child.as_mut() {
                Some(child) => child.try_wait().ok().flatten(),
                None => None,
            };
            if let Some(status) = exited {
                self.child = None;
                return Err(LlamaServerError::Start(format!(
                    "llama-server exited immediately (code {}). Its preset is at {} if you need \
                     to look.",
                    status
                        .code()
                        .map_or_else(|| "unknown".into(), |c| c.to_string()),
                    self.preset_path.display()
                )));
            }
            if is_listening(&self.settings.base_url, Duration::from_secs(2)).await {
                return Ok(());
            }
            tokio::time::sleep(HEALTH_POLL).await;
        }
        self.stop().await;
        Err(LlamaServerError::Start(format!(
            "llama-server did not answer within {}s.",
            STARTUP_TIMEOUT.as_secs()
        )))
    }

    /// `stop`: the server AND its model instances, only if we started them.
    pub async fn stop(&mut self) {
        let Some(mut child) = self.child.take() else {
            return;
        };
        if child.try_wait().ok().flatten().is_some() {
            return;
        }
        kill_tree(child.id());
        if tokio::time::timeout(Duration::from_secs(10), child.wait())
            .await
            .is_err()
        {
            let _ = child.kill().await;
        }
    }
}

impl Drop for ManagedLlamaServer {
    /// An aborted task or a forgotten `stop` must not leave a model resident.
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take()
            && child.try_wait().ok().flatten().is_none()
        {
            kill_tree(child.id());
            let _ = child.start_kill();
        }
    }
}

/// Stop a process and everything it started.
fn kill_tree(pid: Option<u32>) {
    let Some(pid) = pid else { return };
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let _ = std::process::Command::new("taskkill")
            .args(["/F", "/T", "/PID", &pid.to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .status();
    }
    #[cfg(unix)]
    {
        use nix::sys::signal::{Signal, killpg};
        use nix::unistd::Pid;
        let _ = i32::try_from(pid).map(|pid| killpg(Pid::from_raw(pid), Signal::SIGTERM));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discovery_is_recursive_skips_projectors_and_hidden_dirs() {
        let dir = tempfile::tempdir().unwrap();
        let deep = dir.path().join("pub").join("Repo-GGUF");
        std::fs::create_dir_all(&deep).unwrap();
        std::fs::create_dir_all(dir.path().join(".cache")).unwrap();
        std::fs::write(deep.join("Model-8B-Q4_K_M.gguf"), b"x").unwrap();
        std::fs::write(deep.join("mmproj-Model.gguf"), b"x").unwrap();
        std::fs::write(dir.path().join(".cache").join("Hidden.gguf"), b"x").unwrap();
        let found = discover_models(&[dir.path().to_path_buf()]);
        assert_eq!(found.keys().collect::<Vec<_>>(), ["Model-8B-Q4_K_M"]);

        let preset = dir.path().join("cfg").join("llama-models.ini");
        write_preset(&found, &preset).unwrap();
        let text = std::fs::read_to_string(preset).unwrap();
        assert!(text.starts_with("[Model-8B-Q4_K_M]\njinja = 1\nreasoning-format = deepseek\n"));
        assert!(!text.contains('\\'));
    }

    #[test]
    fn host_and_port_defaults() {
        assert_eq!(
            host_and_port("http://127.0.0.1:8081"),
            ("127.0.0.1".into(), 8081)
        );
        assert_eq!(
            host_and_port("http://localhost"),
            ("localhost".into(), 8080)
        );
    }
}
