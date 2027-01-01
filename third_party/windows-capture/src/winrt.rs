use std::sync::OnceLock;

use windows::Win32::Foundation::S_FALSE;
use windows::Win32::System::Com::CoIncrementMTAUsage;
use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize};

/// Keeps the process's multithreaded apartment alive for good.
///
/// The encoder finishes its file on threads that never initialize COM themselves, after the
/// capture thread has ended, so the apartment cannot go away with that thread.
fn keep_process_mta() -> windows::core::Result<()> {
    static KEPT: OnceLock<windows::core::Result<()>> = OnceLock::new();
    KEPT.get_or_init(|| unsafe { CoIncrementMTAUsage() }.map(|_cookie| ()))
        .clone()
}

/// Panic safe wrapper for WinRT api initialization.
pub struct WinRT;

impl WinRT {
    /// Initializes WinRT apis on the current thread.
    pub fn new() -> windows::core::Result<Self> {
        keep_process_mta()?;

        if let Err(e) = unsafe { RoInitialize(RO_INIT_MULTITHREADED) }
            && e.code() != S_FALSE
        {
            return Err(e);
        }

        Ok(Self)
    }
}

impl Drop for WinRT {
    fn drop(&mut self) {
        unsafe { RoUninitialize() };
    }
}
