//! Process I/O, bounded shutdown command delivery, and liveness checks for
//! [`super::RendererSupervisor`].

use super::{BROWSER_ARGUMENTS_ENV, HEARTBEAT_TIMEOUT_MS, PROFILE_SLOT_ENV, STARTUP_TIMEOUT_MS};
use crate::overlay::compositor_process;
use crate::process_job::{HelperCommand, Input, Output, OwnedProcess, Permit};
use anyhow::{Result, anyhow};
use std::ffi::OsStr;
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Phase {
    Starting,
    Ready,
}

impl Phase {
    pub(super) fn as_str(self) -> &'static str {
        match self {
            Self::Starting => "starting",
            Self::Ready => "ready",
        }
    }
}

/// Why a live renderer must be replaced, if it must. Role health applies only
/// to a ready renderer: a starting one has applied nothing yet.
pub(super) fn liveness_failure(
    phase: Phase,
    now: u64,
    last_heartbeat: u64,
    ready_health: impl FnOnce(u64) -> Option<&'static str>,
) -> Option<&'static str> {
    let budget = match phase {
        Phase::Starting => STARTUP_TIMEOUT_MS,
        Phase::Ready => HEARTBEAT_TIMEOUT_MS,
    };
    if now.saturating_sub(last_heartbeat) > budget {
        return Some(match phase {
            Phase::Starting => "startup heartbeat timed out",
            Phase::Ready => "heartbeat timed out",
        });
    }
    match phase {
        Phase::Starting => None,
        Phase::Ready => ready_health(now),
    }
}

pub(super) fn wait_for(timeout: Duration, mut condition: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if condition() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    false
}

pub(super) fn take_pipes(child: &mut OwnedProcess) -> Result<(Input, Output, Output)> {
    let stdin = child
        .take_stdin()
        .ok_or_else(|| anyhow!("renderer stdin was not created"))?;
    let stdout = child
        .take_stdout()
        .ok_or_else(|| anyhow!("renderer stdout was not created"))?;
    let stderr = child
        .take_stderr()
        .ok_or_else(|| anyhow!("renderer stderr was not created"))?;
    Ok((stdin, stdout, stderr))
}

pub(super) fn write_shutdown_bounded<C: serde::Serialize + Send + 'static>(
    mut stdin: BufWriter<Input>,
    command: C,
) {
    let (done_tx, done_rx) = std::sync::mpsc::sync_channel(1);
    if std::thread::Builder::new()
        .name("sgt-renderer-shutdown-write".into())
        .spawn(move || {
            let _ = write_to(&mut stdin, &command);
            let _ = done_tx.send(());
        })
        .is_ok()
    {
        let _ = done_rx.recv_timeout(Duration::from_millis(250));
    }
}

pub(super) fn write_to(writer: &mut impl Write, command: &impl serde::Serialize) -> Result<()> {
    serde_json::to_writer(&mut *writer, command)?;
    writer.write_all(b"\n")?;
    writer.flush()?;
    Ok(())
}

pub(super) fn spawn_renderer_child<C: serde::Serialize>(
    child_flag: &str,
    arguments: &OsStr,
    slot: usize,
    permit: Permit,
    initial_commands: &[C],
) -> Result<(OwnedProcess, BufWriter<Input>, Output, Output)> {
    let mut command = HelperCommand::new(std::env::current_exe()?);
    crate::paths::configure_isolated_child_environment(&mut command)?;
    command
        .arg(child_flag)
        .pipe_stdin()
        .env(BROWSER_ARGUMENTS_ENV, arguments)
        .env(PROFILE_SLOT_ENV, slot.to_string());
    let mut child = compositor_process::spawn_renderer(&mut command, permit)?;
    let (stdin, stdout, stderr) = take_pipes(&mut child)?;
    child.resume()?;
    let mut stdin = BufWriter::new(stdin);
    for initial in initial_commands {
        write_to(&mut stdin, initial)?;
    }
    Ok((child, stdin, stdout, stderr))
}

pub(super) fn forward_stderr(
    desired: &AtomicBool,
    log_prefix: &str,
    stderr: Output,
    generation: u64,
) {
    for line in BufReader::new(stderr).lines().map_while(Result::ok) {
        if desired.load(Ordering::SeqCst) && !crate::initialization::console_exit_started() {
            crate::log_info!("{log_prefix} child generation={generation}: {line}");
        }
    }
}

pub(super) fn terminate_pid(pid: u32, exit_code: u32) {
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_TERMINATE, TerminateProcess};
    if pid == 0 {
        return;
    }
    unsafe {
        let Ok(handle) = OpenProcess(PROCESS_TERMINATE, false, pid) else {
            return;
        };
        let _handle_guard = crate::win_raii::own_handle(handle);
        let _ = TerminateProcess(handle, exit_code);
    }
}
