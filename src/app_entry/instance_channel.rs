//! Acknowledged activation handoff from a later launch to the running instance.
//!
//! The running instance owns one same-user pipe instance and admits each
//! request into its own activation queue before replying, so a launch at a
//! different integrity level needs no access to that instance's private
//! objects or TEMP directory, and success means the request was accepted.
//! A launch sends nothing to a pipe another account owns.

use std::fs::OpenOptions;
use std::io::{self, Read, Write};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow};
use windows::Win32::Foundation::{ERROR_IO_PENDING, ERROR_PIPE_CONNECTED, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Storage::FileSystem::{
    FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, PIPE_ACCESS_DUPLEX, ReadFile,
    SECURITY_IDENTIFICATION, WriteFile,
};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_MESSAGE,
    PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_MESSAGE, PIPE_WAIT, SetNamedPipeHandleState,
    WaitNamedPipeW,
};
use windows::Win32::System::Threading::{CreateEventW, INFINITE, ResetEvent, WaitForSingleObject};
use windows::core::PCWSTR;

use super::instance_security::{ObjectSecurity, ensure_owned_by};

const MAGIC: &[u8] = b"SGT-ACTIVATION-1";
const RESTORE: u8 = 0;
const OPEN_FILE: u8 = 1;
const MAX_PATH_UNITS: usize = 32_767;
const MAX_REQUEST_BYTES: usize = MAGIC.len() + 1 + MAX_PATH_UNITS * 2;
const ACCEPTED: u8 = 1;
const REJECTED: u8 = 0;
const ERROR_FILE_NOT_FOUND: i32 = 2;
const ERROR_PIPE_BUSY: i32 = 231;
const SERVER_EXCHANGE_TIMEOUT_MS: u32 = 2_000;
const SERVER_DRAIN_TIMEOUT_MS: u32 = 1_000;

pub(super) fn encode_request(file: Option<&Path>) -> io::Result<Vec<u8>> {
    let mut request = MAGIC.to_vec();
    let Some(file) = file else {
        request.push(RESTORE);
        return Ok(request);
    };
    let units = file.as_os_str().encode_wide().collect::<Vec<_>>();
    if units.is_empty() || units.len() > MAX_PATH_UNITS || units.contains(&0) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "file path cannot be handed to the running instance",
        ));
    }
    request.push(OPEN_FILE);
    request.extend(units.iter().flat_map(|unit| unit.to_le_bytes()));
    Ok(request)
}

/// `None` rejects the request; `Some(None)` restores the window.
pub(super) fn decode_request(request: &[u8]) -> Option<Option<PathBuf>> {
    let body = request.strip_prefix(MAGIC)?;
    let (&kind, path) = body.split_first()?;
    match kind {
        RESTORE if path.is_empty() => Some(None),
        OPEN_FILE if !path.is_empty() && path.len() % 2 == 0 => {
            let units = path
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| u16::from_le_bytes(*pair))
                .collect::<Vec<_>>();
            if units.len() > MAX_PATH_UNITS || units.contains(&0) {
                return None;
            }
            let path = PathBuf::from(std::ffi::OsString::from_wide(&units));
            path.is_absolute().then_some(Some(path))
        }
        _ => None,
    }
}

/// Create the only server instance now, so a squatting or second server fails
/// before this process announces itself, then serve requests on one thread.
pub(super) fn start_server(
    name: &str,
    security: &ObjectSecurity,
    accept: impl Fn(Option<PathBuf>) -> bool + Send + 'static,
) -> Result<()> {
    let wide = name.encode_utf16().chain(Some(0)).collect::<Vec<_>>();
    let attributes = security.attributes();
    let raw = unsafe {
        CreateNamedPipeW(
            PCWSTR(wide.as_ptr()),
            PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE | FILE_FLAG_OVERLAPPED,
            PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            1,
            64,
            MAX_REQUEST_BYTES as u32,
            0,
            Some(&attributes),
        )
    };
    if raw.is_invalid() {
        return Err(windows::core::Error::from_thread()).context("Create the activation pipe");
    }
    let pipe = unsafe { OwnedHandle::from_raw_handle(raw.0) };
    let raw_event = unsafe { CreateEventW(None, true, false, PCWSTR::null()) }
        .context("Create activation pipe I/O event")?;
    let io_event = unsafe { OwnedHandle::from_raw_handle(raw_event.0) };
    std::thread::Builder::new()
        .name("sgt-activation-pipe".into())
        .spawn(move || {
            loop {
                if let Err(error) = serve_one(&pipe, &io_event, &accept) {
                    crate::log_info!("[Activation] Handoff request failed: {error:#}");
                    std::thread::sleep(Duration::from_millis(100));
                }
            }
        })
        .context("Start the activation pipe")?;
    Ok(())
}

fn serve_one(
    pipe: &OwnedHandle,
    io_event: &OwnedHandle,
    accept: &impl Fn(Option<PathBuf>) -> bool,
) -> Result<()> {
    let handle = HANDLE(pipe.as_raw_handle());
    let event = HANDLE(io_event.as_raw_handle());
    if let Err(error) = connect_overlapped(handle, event) {
        unsafe {
            let _ = DisconnectNamedPipe(handle);
        }
        return Err(error);
    }
    let result = answer(handle, event, accept);
    if result.is_ok() {
        // Wait briefly for the client to read the reply and close its handle
        // before disconnecting, without blocking indefinitely on a stalled peer.
        let mut drain = [0_u8; 1];
        let _ = read_overlapped(handle, event, &mut drain, SERVER_DRAIN_TIMEOUT_MS);
    }
    unsafe {
        let _ = DisconnectNamedPipe(handle);
    }
    result
}

fn connect_overlapped(handle: HANDLE, event: HANDLE) -> Result<()> {
    unsafe { ResetEvent(event) }.context("Reset activation connect event")?;
    let mut overlapped = OVERLAPPED {
        hEvent: event,
        ..Default::default()
    };
    match unsafe { ConnectNamedPipe(handle, Some(&mut overlapped)) } {
        Ok(()) => Ok(()),
        Err(error) if error.code() == ERROR_PIPE_CONNECTED.to_hresult() => Ok(()),
        Err(error) if error.code() == ERROR_IO_PENDING.to_hresult() => {
            let wait = unsafe { WaitForSingleObject(event, INFINITE) };
            if wait != WAIT_OBJECT_0 {
                let _ = unsafe { CancelIoEx(handle, Some(&overlapped)) };
                let mut ignored = 0;
                let _ = unsafe { GetOverlappedResult(handle, &overlapped, &mut ignored, true) };
                return Err(anyhow!("Wait for activation client failed: {wait:?}"));
            }
            let mut transferred = 0;
            unsafe { GetOverlappedResult(handle, &overlapped, &mut transferred, false) }
                .context("Complete activation pipe connect")
        }
        Err(error) => Err(error).context("Wait for an activation request"),
    }
}

fn finish_overlapped(
    handle: HANDLE,
    event: HANDLE,
    overlapped: &OVERLAPPED,
    timeout_ms: u32,
    action: &str,
) -> Result<u32> {
    let wait = unsafe { WaitForSingleObject(event, timeout_ms) };
    if wait != WAIT_OBJECT_0 {
        let _ = unsafe { CancelIoEx(handle, Some(overlapped)) };
        let mut ignored = 0;
        let _ = unsafe { GetOverlappedResult(handle, overlapped, &mut ignored, true) };
        return Err(anyhow!("{action} timed out"));
    }
    let mut transferred = 0;
    unsafe { GetOverlappedResult(handle, overlapped, &mut transferred, false) }
        .with_context(|| format!("Complete {action}"))?;
    Ok(transferred)
}

fn read_overlapped(
    handle: HANDLE,
    event: HANDLE,
    buffer: &mut [u8],
    timeout_ms: u32,
) -> Result<usize> {
    unsafe { ResetEvent(event) }.context("Reset activation read event")?;
    let mut overlapped = OVERLAPPED {
        hEvent: event,
        ..Default::default()
    };
    let transferred = match unsafe { ReadFile(handle, Some(buffer), None, Some(&mut overlapped)) } {
        Ok(()) => {
            let mut read = 0;
            unsafe { GetOverlappedResult(handle, &overlapped, &mut read, false) }
                .context("Complete activation read")?;
            read
        }
        Err(error) if error.code() == ERROR_IO_PENDING.to_hresult() => {
            finish_overlapped(handle, event, &overlapped, timeout_ms, "activation read")?
        }
        Err(error) => return Err(error).context("Read activation request"),
    };
    Ok(transferred as usize)
}

fn write_overlapped(handle: HANDLE, event: HANDLE, bytes: &[u8], timeout_ms: u32) -> Result<()> {
    unsafe { ResetEvent(event) }.context("Reset activation write event")?;
    let mut overlapped = OVERLAPPED {
        hEvent: event,
        ..Default::default()
    };
    match unsafe { WriteFile(handle, Some(bytes), None, Some(&mut overlapped)) } {
        Ok(()) => {
            let mut written = 0;
            unsafe { GetOverlappedResult(handle, &overlapped, &mut written, false) }
                .context("Complete activation reply")?;
            Ok(())
        }
        Err(error) if error.code() == ERROR_IO_PENDING.to_hresult() => {
            finish_overlapped(handle, event, &overlapped, timeout_ms, "activation reply")?;
            Ok(())
        }
        Err(error) => Err(error).context("Reply to activation"),
    }
}

fn answer(handle: HANDLE, event: HANDLE, accept: &impl Fn(Option<PathBuf>) -> bool) -> Result<()> {
    let mut buffer = vec![0_u8; MAX_REQUEST_BYTES];
    // Message mode: an oversized request fails here instead of being split.
    let received = read_overlapped(handle, event, &mut buffer, SERVER_EXCHANGE_TIMEOUT_MS);
    let accepted = match &received {
        Ok(read) => decode_request(&buffer[..*read])
            .is_some_and(|request| request.as_deref().is_none_or(Path::is_file) && accept(request)),
        Err(_) => false,
    };
    let reply = [if accepted { ACCEPTED } else { REJECTED }];
    write_overlapped(handle, event, &reply, SERVER_EXCHANGE_TIMEOUT_MS)?;
    received.map(|_| ())
}

/// Hand a request to the running instance. The exchange runs on its own thread
/// so an unresponsive owner cannot hold this launch past `timeout`. Nothing is
/// written unless `owner_sid` owns the pipe, and the server may only identify
/// this client, never impersonate it.
pub(super) fn deliver(
    pipe: &str,
    owner_sid: &str,
    request: Vec<u8>,
    timeout: Duration,
) -> io::Result<()> {
    let pipe = pipe.to_owned();
    let owner_sid = owner_sid.to_owned();
    let deadline = Instant::now() + timeout;
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = sender.send(exchange(&pipe, &owner_sid, &request, deadline));
    });
    receiver.recv_timeout(timeout).unwrap_or_else(|_| {
        Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "no activation reply",
        ))
    })
}

fn exchange(pipe: &str, owner_sid: &str, request: &[u8], deadline: Instant) -> io::Result<()> {
    let mut file = loop {
        match OpenOptions::new()
            .read(true)
            .write(true)
            .security_qos_flags(SECURITY_IDENTIFICATION.0)
            .open(pipe)
        {
            Ok(file) => break file,
            // The owner may still be between taking the mutex and serving.
            Err(error)
                if error.raw_os_error() == Some(ERROR_FILE_NOT_FOUND)
                    && Instant::now() < deadline =>
            {
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(error)
                if error.raw_os_error() == Some(ERROR_PIPE_BUSY) && Instant::now() < deadline =>
            {
                let wide = pipe.encode_utf16().chain(Some(0)).collect::<Vec<_>>();
                let remaining = deadline.saturating_duration_since(Instant::now());
                let wait_ms = remaining.as_millis().clamp(1, 1_000) as u32;
                let _ = unsafe { WaitNamedPipeW(PCWSTR(wide.as_ptr()), wait_ms) };
            }
            Err(error) => return Err(error),
        }
    };
    ensure_owned_by(HANDLE(file.as_raw_handle()), owner_sid).map_err(io::Error::other)?;
    let mode = PIPE_READMODE_MESSAGE;
    unsafe { SetNamedPipeHandleState(HANDLE(file.as_raw_handle()), Some(&mode), None, None) }
        .map_err(io::Error::other)?;
    file.write_all(request)?;
    let mut reply = [REJECTED; 1];
    file.read_exact(&mut reply)?;
    if reply[0] == ACCEPTED {
        Ok(())
    } else {
        Err(io::Error::other(
            "the running instance rejected the request",
        ))
    }
}

#[cfg(test)]
#[path = "instance_channel_tests.rs"]
mod tests;
