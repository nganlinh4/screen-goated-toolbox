//! Coordinate replacement startup with the exact process that requested it.

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context, Result, bail};
use windows::Win32::Foundation::{FILETIME, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetProcessTimes, OpenProcess, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, QueryFullProcessImageNameW,
    WaitForSingleObject,
};
use windows::core::PWSTR;

pub(super) const PARENT_MARKER: &str = "SGT_WEBVIEW2_RESTART_PARENT";
// Keep the existing environment key as the replacement startup contract.
const WAIT_TIMEOUT_MS: u32 = 30_000;
const MAX_IMAGE_PATH_UNITS: usize = 32_768;

static REPLACED_EXECUTABLE: OnceLock<PathBuf> = OnceLock::new();
static IS_RESTART_HANDOFF: AtomicBool = AtomicBool::new(false);

pub(crate) fn has_restart_parent_marker() -> bool {
    std::env::var_os(PARENT_MARKER).is_some()
}

pub(crate) fn is_restart_handoff() -> bool {
    IS_RESTART_HANDOFF.load(Ordering::Acquire)
}

/// The executable image of the exact process this one replaced, read from
/// that live process before waiting for it to exit. `None` when this launch
/// was no handoff or the predecessor exited before it could be identified.
pub(crate) fn replaced_executable() -> Option<&'static Path> {
    REPLACED_EXECUTABLE.get().map(PathBuf::as_path)
}

fn image_path(process: HANDLE) -> Option<PathBuf> {
    let mut buffer = vec![0_u16; MAX_IMAGE_PATH_UNITS];
    let mut length = buffer.len() as u32;
    unsafe {
        QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(buffer.as_mut_ptr()),
            &mut length,
        )
    }
    .ok()?;
    buffer.truncate(length as usize);
    Some(PathBuf::from(OsString::from_wide(&buffer)))
}

fn creation_time(process: HANDLE) -> Result<u64> {
    let mut created = FILETIME::default();
    let mut exited = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    unsafe { GetProcessTimes(process, &mut created, &mut exited, &mut kernel, &mut user) }?;
    Ok((u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime))
}

pub(super) fn current_process_marker() -> std::io::Result<String> {
    let created = creation_time(unsafe { GetCurrentProcess() }).map_err(std::io::Error::other)?;
    Ok(format!("{}:{created}", std::process::id()))
}

fn parse_marker(marker: &str) -> Result<(u32, u64)> {
    let (pid, created) = marker
        .split_once(':')
        .context("invalid restart parent marker")?;
    let pid: u32 = pid.parse().context("invalid restart parent process ID")?;
    let created: u64 = created
        .parse()
        .context("invalid restart parent creation time")?;
    if pid == 0 || created == 0 {
        bail!("invalid restart parent identity");
    }
    Ok((pid, created))
}

/// The exact process that asked for this restart, held open so that Windows
/// cannot give its PID to another process.
struct ParentProcess {
    handle: OwnedHandle,
    image: Option<PathBuf>,
}

impl ParentProcess {
    /// `None` when that process has already exited.
    fn open(pid: u32, expected_creation: u64) -> Result<Option<Self>> {
        let raw = match unsafe {
            OpenProcess(
                PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION,
                false,
                pid,
            )
        } {
            Ok(handle) => handle,
            // Windows reports ERROR_INVALID_PARAMETER for a PID that no longer
            // exists. Access denial or any other uncertainty must fail closed.
            Err(error) if error.code().0 as u32 == 0x80070057 => return Ok(None),
            Err(error) => return Err(error).context("open restart parent"),
        };
        let handle = unsafe { OwnedHandle::from_raw_handle(raw.0) };
        let process = HANDLE(handle.as_raw_handle());
        if creation_time(process)? != expected_creation {
            // The original process has exited and Windows has reused its PID.
            return Ok(None);
        }
        // Read before waiting: the image is attributed to the verified process.
        let image = image_path(process);
        Ok(Some(Self { handle, image }))
    }

    fn wait_for_exit(&self, timeout_ms: u32) -> Result<()> {
        match unsafe { WaitForSingleObject(HANDLE(self.handle.as_raw_handle()), timeout_ms) } {
            WAIT_OBJECT_0 => Ok(()),
            WAIT_TIMEOUT => bail!("previous application instance did not exit"),
            _ => bail!("could not wait for previous application instance"),
        }
    }
}

/// Runs at process entry, before singleton acquisition or any background work.
pub(crate) fn await_previous_process() -> Result<()> {
    let Some(marker) = std::env::var_os(PARENT_MARKER) else {
        return Ok(());
    };
    IS_RESTART_HANDOFF.store(true, Ordering::Release);
    // Process entry runs before this application starts any threads.
    unsafe { std::env::remove_var(PARENT_MARKER) };
    let marker = marker
        .to_str()
        .context("invalid restart parent marker encoding")?;
    let (pid, created) = parse_marker(marker)?;
    if let Some(parent) = ParentProcess::open(pid, created)? {
        parent.wait_for_exit(WAIT_TIMEOUT_MS)?;
        if let Some(image) = parent.image {
            let _ = REPLACED_EXECUTABLE.set(image);
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "restart_native_tests.rs"]
mod native_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parent_identity_requires_a_real_pid_and_creation_time() {
        assert_eq!(parse_marker("123:456").unwrap(), (123, 456));
        for invalid in ["", "0:1", "1:0", "1", "1:2:3", "abc:1"] {
            assert!(parse_marker(invalid).is_err(), "{invalid:?}");
        }
    }

    #[test]
    fn waiting_is_bound_to_process_creation_not_pid_alone() {
        let pid = std::process::id();
        let created = creation_time(unsafe { GetCurrentProcess() }).unwrap();
        let live = ParentProcess::open(pid, created).unwrap().unwrap();
        assert!(live.wait_for_exit(0).is_err());
        // A reused PID belongs to another process: nothing is attributed to it.
        let reused = ParentProcess::open(pid, created.wrapping_add(1)).unwrap();
        assert!(reused.is_none());
    }

    #[test]
    fn waiting_finishes_only_after_the_owned_process_exits() {
        use std::io::{BufRead, BufReader, Write};
        use std::os::windows::process::CommandExt;
        use std::process::{Command, Stdio};
        use std::sync::mpsc;
        use std::time::Duration;

        const CHILD_MARKER: &str = "SGT_RESTART_WAIT_TEST_CHILD";
        if std::env::var_os(CHILD_MARKER).is_some() {
            println!("sgt-restart-wait-ready");
            std::io::stdout().flush().unwrap();
            let _ = std::io::stdin().read_line(&mut String::new());
            return;
        }

        let mut child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "runtime_support::restart::tests::waiting_finishes_only_after_the_owned_process_exits",
                "--nocapture",
            ])
            .env(CHILD_MARKER, "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .creation_flags(0x08000000)
            .spawn()
            .unwrap();
        let stdout = child.stdout.take().unwrap();
        let (ready_tx, ready_rx) = mpsc::channel();
        let reader = std::thread::spawn(move || {
            let mut notified = false;
            for line in BufReader::new(stdout)
                .lines()
                .map_while(std::result::Result::ok)
            {
                if !notified && line.contains("sgt-restart-wait-ready") {
                    let _ = ready_tx.send(());
                    notified = true;
                }
            }
        });
        if ready_rx.recv_timeout(Duration::from_secs(10)).is_err() {
            let _ = child.kill();
            let _ = child.wait();
            reader.join().unwrap();
            panic!("restart wait test child did not become ready");
        }
        let created = creation_time(HANDLE(child.as_raw_handle())).unwrap();
        // The child lives until its input is written, so nothing here races it.
        let parent = ParentProcess::open(child.id(), created).unwrap().unwrap();
        let while_running = parent.wait_for_exit(0);
        child.stdin.take().unwrap().write_all(b"\n").unwrap();
        let after_release = parent.wait_for_exit(10_000);
        let status = child.wait().unwrap();
        reader.join().unwrap();
        assert!(while_running.is_err());
        after_release.unwrap();
        // The image of the verified process stays known after it has exited.
        let image = parent.image.expect("the live parent image is identified");
        assert_eq!(
            image.canonicalize().unwrap(),
            std::env::current_exe().unwrap().canonicalize().unwrap()
        );
        assert!(status.success());
    }
}
