use crate::process_job::{HelperCommand, OwnedProcess};
use anyhow::{Context, Result};
use std::os::windows::io::AsRawHandle;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::HANDLE;

const GRACEFUL_EXIT_TIMEOUT: Duration = Duration::from_millis(750);
const EXIT_POLL_INTERVAL: Duration = Duration::from_millis(10);

/// Register a renderer with the host's observer before resuming it. The
/// fallback observer can still run outside the renderer's kill-on-close job.
pub(crate) fn spawn_renderer(
    command: &mut HelperCommand,
    resources: impl Send + 'static,
) -> Result<OwnedProcess> {
    let mut child = OwnedProcess::spawn_helper(command.permit_explicit_breakaway(), resources)?;
    crate::crash_report::register_renderer(&mut child);
    Ok(child)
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
    crate::bg_thread::spawn_named(format!("{role}-exit"), move || {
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
    let spawned = crate::bg_thread::spawn_named("sgt-renderer-retire".into(), move || {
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
    if let Err(error) = child.stop_within(Duration::from_secs(3)) {
        crate::log_info!("[Compositor] exit tree cleanup timed out: {error:#}");
    }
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
