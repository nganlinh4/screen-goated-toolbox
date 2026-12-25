//! Crash-isolated, Job-Object-contained `llama-server.exe` worker for local
//! visual grounding (`Deixis-0.8B`).

use std::io::Read as _;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};

use super::hardware::{self, Backend};
use crate::component_registry::visual_grounder::{MODEL_ID, VisualGrounderUse};
use crate::component_registry::{canonical_regular_dir, canonical_regular_file, worker_workspace};
use crate::process_job::{HelperCommand, OwnedProcess};
use crate::win_raii::lock_unpoisoned;

const HEALTH_TIMEOUT: Duration = Duration::from_secs(15);
const HEALTH_POLL: Duration = Duration::from_millis(100);
/// A graphics driver that takes longer than this to say what it has is stuck.
const DEVICES_WITHIN: Duration = Duration::from_secs(5);
const LONGEST_DEVICE_LIST: u64 = 64 * 1024;

/// Checked paths of everything the server needs.
pub(super) struct Files {
    pub(super) server: PathBuf,
    pub(super) model: PathBuf,
    pub(super) projector: PathBuf,
    pub(super) vc_runtime: PathBuf,
}

pub(super) struct Worker {
    process: Mutex<OwnedProcess>,
    port: u16,
    backend: Backend,
    agent: ureq::Agent,
    /// The server answers one question at a time.
    asking: Mutex<()>,
    last_used: Mutex<Instant>,
}

/// Why a question got no answer.
#[derive(Debug)]
pub(super) enum Unanswered {
    /// Its time was over before its turn came.
    TooLate,
    /// The server works, but not on this question.
    Refused(anyhow::Error),
    /// Nothing sensible comes from the server any more.
    Hung(anyhow::Error),
}

impl Worker {
    /// Start `llama-server.exe` bound to a free loopback port, wait for
    /// `/health`, and retain the verified component leases for its lifetime.
    pub(super) fn start(installed: VisualGrounderUse, cancelled: &AtomicBool) -> Result<Self> {
        let files = Files {
            server: canonical_regular_file(installed.executable(), "llama visual grounder")?,
            model: canonical_regular_file(installed.model(), "visual grounder weights")?,
            projector: canonical_regular_file(installed.mmproj(), "visual grounder projector")?,
            vc_runtime: canonical_regular_dir(installed.vc_runtime_dir(), "VC runtime")?,
        };
        Self::launch(&files, &Arc::new(installed), cancelled)
    }

    pub(super) fn launch<L: Send + Sync + 'static>(
        files: &Files,
        lease: &Arc<L>,
        cancelled: &AtomicBool,
    ) -> Result<Self> {
        let devices = list_devices(files, lease).unwrap_or_else(|error| {
            crate::log_info!("[Control] no graphics device for the visual grounder: {error:#}");
            String::new()
        });
        let backend = hardware::select(&devices);
        let port = free_loopback_port()?;
        let command = server_command(files, &backend, port)?;
        if cancelled.load(Ordering::Acquire) {
            bail!("visual grounder startup cancelled");
        }
        let started = Instant::now();
        let process = spawn(&command, lease)?;
        process.resume().context("resume the visual grounder")?;
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(backend.hangs_after()))
            .build()
            .into();
        let worker = Self {
            process: Mutex::new(process),
            port,
            backend,
            agent,
            asking: Mutex::new(()),
            last_used: Mutex::new(Instant::now()),
        };
        worker.wait_healthy(cancelled)?;
        crate::log_info!(
            "[Control] local visual grounder ready backend={} port={} load_ms={}",
            worker.backend.label(),
            worker.port,
            started.elapsed().as_millis()
        );
        Ok(worker)
    }

    pub(super) fn backend(&self) -> &Backend {
        &self.backend
    }

    pub(super) fn idle_for(&self) -> Duration {
        lock_unpoisoned(&self.last_used).elapsed()
    }

    pub(super) fn is_alive(&self) -> bool {
        matches!(lock_unpoisoned(&self.process).try_wait(), Ok(None))
    }

    pub(super) fn shutdown(&self) {
        let _ = lock_unpoisoned(&self.process).stop_within(Duration::from_secs(5));
    }

    /// Run one vision-grounding chat completion over loopback HTTP. Nobody
    /// waits for the answer after `until`, so it is not asked any more then.
    pub(super) fn ask(
        &self,
        jpeg: &[u8],
        prompt: &str,
        until: Instant,
    ) -> Result<String, Unanswered> {
        let _turn = lock_unpoisoned(&self.asking);
        if Instant::now() >= until {
            return Err(Unanswered::TooLate);
        }
        self.is_in_use();
        let answer = self.post(jpeg, prompt);
        self.is_in_use();
        answer
    }

    fn is_in_use(&self) {
        *lock_unpoisoned(&self.last_used) = Instant::now();
    }

    fn post(&self, jpeg: &[u8], prompt: &str) -> Result<String, Unanswered> {
        let b64 = STANDARD.encode(jpeg);
        let body = json!({
            "model": "local",
            "messages": [{
                "role": "user",
                "content": [
                    {
                        "type": "image_url",
                        "image_url": { "url": format!("data:image/jpeg;base64,{b64}") }
                    },
                    { "type": "text", "text": prompt }
                ]
            }],
            "temperature": 0.0,
            "max_tokens": 64,
            "chat_template_kwargs": { "enable_thinking": false }
        });
        let url = format!("http://127.0.0.1:{}/v1/chat/completions", self.port);
        let answer: Value = self
            .agent
            .post(&url)
            .send_json(&body)
            .and_then(|mut response| response.body_mut().read_json())
            .map_err(unanswered)?;
        answer["choices"][0]["message"]["content"]
            .as_str()
            .map(str::to_string)
            .ok_or_else(|| Unanswered::Refused(anyhow!("the answer has no text")))
    }

    fn wait_healthy(&self, cancelled: &AtomicBool) -> Result<()> {
        let health_agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_millis(800)))
            .build()
            .into();
        let url = format!("http://127.0.0.1:{}/health", self.port);
        let deadline = Instant::now() + HEALTH_TIMEOUT;
        while Instant::now() < deadline {
            if cancelled.load(Ordering::Acquire) {
                bail!("visual grounder health check cancelled");
            }
            if let Ok(Some(status)) = lock_unpoisoned(&self.process).try_wait() {
                bail!("local visual grounder exited before becoming healthy ({status})");
            }
            if let Ok(mut resp) = health_agent.get(&url).call()
                && let Ok(val) = resp.body_mut().read_json::<Value>()
                && val.get("status").and_then(Value::as_str) == Some("ok")
            {
                return Ok(());
            }
            std::thread::sleep(HEALTH_POLL);
        }
        bail!("local visual grounder did not become healthy within {HEALTH_TIMEOUT:?}")
    }
}

fn unanswered(error: ureq::Error) -> Unanswered {
    match error {
        ureq::Error::StatusCode(400..500) => Unanswered::Refused(error.into()),
        _ => Unanswered::Hung(error.into()),
    }
}

/// What the server says about the graphics devices it could run on.
fn list_devices<L: Send + Sync + 'static>(files: &Files, lease: &Arc<L>) -> Result<String> {
    let mut command = base_command(files)?;
    command.arg("--list-devices");
    let mut process = spawn(&command, lease)?;
    let (sender, outputs) = channel();
    for output in [process.take_stdout(), process.take_stderr()]
        .into_iter()
        .flatten()
    {
        let sender = sender.clone();
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            let _ = output.take(LONGEST_DEVICE_LIST).read_to_end(&mut bytes);
            let _ = sender.send(bytes);
        });
    }
    drop(sender);
    process.resume().context("resume the device list")?;
    let until = Instant::now() + DEVICES_WITHIN;
    let mut text = String::new();
    loop {
        match outputs.recv_timeout(until.saturating_duration_since(Instant::now())) {
            Ok(bytes) => {
                text.push_str(&String::from_utf8_lossy(&bytes));
                text.push('\n');
            }
            Err(RecvTimeoutError::Disconnected) => return Ok(text),
            Err(RecvTimeoutError::Timeout) => {
                bail!("the graphics devices were not listed within {DEVICES_WITHIN:?}")
            }
        }
    }
}

fn server_command(files: &Files, backend: &Backend, port: u16) -> Result<HelperCommand> {
    let mut command = base_command(files)?;
    command
        .stdout_null()
        .stderr_null()
        .arg("-m")
        .arg(&files.model)
        .arg("--mmproj")
        .arg(&files.projector)
        .arg("--host")
        .arg("127.0.0.1")
        .arg("--port")
        .arg(port.to_string())
        .arg("-c")
        .arg("4096")
        .arg("-np")
        .arg("1")
        .arg("-fa")
        .arg("on")
        .arg("--no-warmup")
        .arg("--reasoning-budget")
        .arg("0");
    match backend {
        Backend::Vulkan { device, .. } => {
            command.arg("-ngl").arg("99").arg("-dev").arg(device);
        }
        Backend::Cpu { threads } => {
            command
                .arg("-ngl")
                .arg("0")
                .arg("--no-mmproj-offload")
                .arg("-t")
                .arg(threads.to_string());
        }
    }
    Ok(command)
}

/// The server with a clean environment: it finds its own files, the VC runtime
/// and Windows, and nothing else that happens to be installed.
fn base_command(files: &Files) -> Result<HelperCommand> {
    let runtime = files
        .server
        .parent()
        .ok_or_else(|| anyhow!("visual grounder executable has no parent directory"))?;
    let runtime = canonical_regular_dir(runtime, "llama vulkan runtime")?;
    let system_root = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .ok_or_else(|| anyhow!("SystemRoot is unavailable"))?;
    let system32 = canonical_regular_dir(&system_root.join("System32"), "Windows System32")?;
    let search: [&Path; 3] = [&runtime, &files.vc_runtime, &system32];
    let temp = crate::paths::child_process_temp_dir()?;
    let mut command = HelperCommand::new(&files.server);
    command
        .current_dir(worker_workspace(MODEL_ID)?)
        .env_clear()
        .env("SystemRoot", &system_root)
        .env("WINDIR", &system_root)
        .env("PATH", std::env::join_paths(search)?)
        .env("TEMP", &temp)
        .env("TMP", &temp);
    for key in ["LOCALAPPDATA", "APPDATA", "USERPROFILE"] {
        if let Some(val) = std::env::var_os(key) {
            command.env(key, val);
        }
    }
    Ok(command)
}

fn spawn<L: Send + Sync + 'static>(
    command: &HelperCommand,
    lease: &Arc<L>,
) -> Result<OwnedProcess> {
    OwnedProcess::spawn_helper(command, Arc::clone(lease)).context("start the visual grounder")
}

fn free_loopback_port() -> Result<u16> {
    let listener = TcpListener::bind("127.0.0.1:0").context("bind ephemeral loopback port")?;
    Ok(listener.local_addr()?.port())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refused_question_does_not_make_the_server_a_hung_one() {
        let refused = |code| {
            matches!(
                unanswered(ureq::Error::StatusCode(code)),
                Unanswered::Refused(_)
            )
        };
        assert!(refused(400) && refused(413));
        assert!(!refused(500) && !refused(503));
        assert!(matches!(
            unanswered(ureq::Error::ConnectionFailed),
            Unanswered::Hung(_)
        ));
    }
}
