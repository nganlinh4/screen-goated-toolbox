//! One direction of the talk with the shell. Its own standard streams stay free,
//! because every program that it starts gets those too.

use std::fs::File;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use windows::Win32::Foundation::{ERROR_PIPE_CONNECTED, HANDLE};
use windows::Win32::Storage::FileSystem::{
    FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAGS_AND_ATTRIBUTES, PIPE_ACCESS_DUPLEX,
    PIPE_ACCESS_OUTBOUND,
};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, GetNamedPipeClientProcessId, PIPE_NOWAIT,
    PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
    SetNamedPipeHandleState,
};
use windows::core::{HRESULT, PCWSTR};

const BUFFER_BYTES: u32 = 64 * 1024;
const LOOK_AGAIN: Duration = Duration::from_millis(5);

#[derive(Clone, Copy)]
pub(super) enum Direction {
    ToShell,
    FromShell,
}

/// A pipe that nobody is connected to yet.
pub(super) struct Pipe {
    /// What the other side has to open.
    pub(super) name: String,
    handle: OwnedHandle,
}

impl Pipe {
    pub(super) fn create(direction: Direction) -> Result<Self> {
        let mut random = [0_u8; 16];
        getrandom::fill(&mut random).map_err(|error| anyhow::anyhow!("no random name: {error}"))?;
        let name = format!("sgt-control-{:032x}", u128::from_le_bytes(random));
        let path: Vec<u16> = format!(r"\\.\pipe\{name}")
            .encode_utf16()
            .chain([0])
            .collect();
        let access: FILE_FLAGS_AND_ATTRIBUTES = match direction {
            Direction::ToShell => PIPE_ACCESS_OUTBOUND,
            // A handle that can only read must not be set up either.
            Direction::FromShell => PIPE_ACCESS_DUPLEX,
        };
        let handle = unsafe {
            CreateNamedPipeW(
                PCWSTR(path.as_ptr()),
                access | FILE_FLAG_FIRST_PIPE_INSTANCE,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_NOWAIT | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                BUFFER_BYTES,
                BUFFER_BYTES,
                0,
                None,
            )
        };
        if handle.is_invalid() {
            return Err(windows::core::Error::from_thread()).context("create a pipe");
        }
        Ok(Self {
            name,
            handle: unsafe { OwnedHandle::from_raw_handle(handle.0) },
        })
    }

    /// Wait for the process `wanted`, and accept nobody else.
    pub(super) fn connected_to(
        self,
        wanted: u32,
        until: Instant,
        mut is_alive: impl FnMut() -> bool,
    ) -> Result<File> {
        let handle = HANDLE(self.handle.as_raw_handle());
        let is_connected = || match unsafe { ConnectNamedPipe(handle, None) } {
            Err(error) => error.code() == HRESULT::from_win32(ERROR_PIPE_CONNECTED.0),
            Ok(()) => false,
        };
        while !is_connected() {
            ensure!(is_alive(), "the shell ended while it was starting");
            ensure!(Instant::now() < until, "the shell did not start in time");
            std::thread::sleep(LOOK_AGAIN);
        }
        let mut client = 0;
        unsafe {
            GetNamedPipeClientProcessId(handle, &mut client).context("ask who connected")?;
            if client != wanted {
                bail!("another program took the pipe");
            }
            let mode = PIPE_READMODE_BYTE | PIPE_WAIT;
            SetNamedPipeHandleState(handle, Some(&mode), None, None).context("set up the pipe")?;
        }
        Ok(File::from(self.handle))
    }
}
