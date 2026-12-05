use crate::process_job::{HelperCommand, OwnedProcess};
use anyhow::{Context, Result};
use std::os::windows::io::AsRawHandle;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::HANDLE;

const GRACEFUL_EXIT_TIMEOUT: Duration = Duration::from_millis(750);
const EXIT_POLL_INTERVAL: Duration = Duration::from_millis(10);

/// Launch a renderer in its own kill-on-close job. Its crash observer asks to
/// break away, so it survives the job teardown that retires the renderer and
/// still records that renderer's exit; the WebView tree never asks and stays
/// contained.
pub(crate) fn spawn_renderer(
    command: &mut HelperCommand,
    resources: impl Send + 'static,
) -> Result<OwnedProcess> {
    OwnedProcess::spawn_helper(command.permit_explicit_breakaway(), resources)
}

/// Keep an independent handle so exit status survives generation replacement
/// and termination of the renderer's entire browser job.
pub(crate) fn observe_exit(
    child: &OwnedProcess,
    role: &'static str,
    generation: u64,
) -> Result<()> {
    use windows::Win32::Foundation::WAIT_OBJECT_0;
    use windows::Win32::System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject};
    let borrowed =
        unsafe { std::os::windows::io::BorrowedHandle::borrow_raw(child.as_raw_handle()) };
    let process = borrowed
        .try_clone_to_owned()
        .context("duplicate renderer diagnostic handle")?;
    let pid = child.id();
    std::thread::Builder::new().name(format!("{role}-exit")).spawn(move || {
        let handle = HANDLE(process.as_raw_handle());
        let mut code = 0;
        if unsafe { WaitForSingleObject(handle, INFINITE) } == WAIT_OBJECT_0
            && unsafe { GetExitCodeProcess(handle, &mut code) }.is_ok()
        {
            crate::crash_report::record_event(&format!("[RendererExit] role={role} generation={generation} pid={pid} exit_code=0x{code:08X}"));
        }
        drop(process);
    }).context("start renderer exit observer")?;
    Ok(())
}

/// Retire a replaced renderer without holding up its successor. The renderer
/// gets the usual grace period to exit after its shutdown command; dropping
/// the owner then terminates the job and leaves the rest of the tree to the
/// process reaper, which also releases the renderer's profile-slot permit.
pub(crate) fn retire_renderer_in_background(mut child: OwnedProcess) {
    let spawned = std::thread::Builder::new()
        .name("sgt-renderer-retire".into())
        .spawn(move || {
            wait_for_parent_exit(&mut child);
            drop(child);
        });
    if let Err(error) = spawned {
        crate::log_info!("[Compositor] background retirement unavailable: {error}");
    }
}

/// Wait briefly after a compositor has received its shutdown command, then
/// terminate its whole browser tree within a bounded time, for app exit.
pub(crate) fn wait_for_exit_or_kill(child: &mut OwnedProcess) {
    wait_for_parent_exit(child);
    let _ = child.stop_within(Duration::from_secs(3));
}

fn wait_for_parent_exit(child: &mut OwnedProcess) {
    let deadline = Instant::now() + GRACEFUL_EXIT_TIMEOUT;
    while Instant::now() < deadline {
        match child.try_wait() {
            Ok(Some(_)) => return,
            Ok(None) => std::thread::sleep(EXIT_POLL_INTERVAL),
            Err(_) => return,
        }
    }
}
