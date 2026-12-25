//! Keeps the app window off the screen while it gets ready beneath the scene.
//!
//! The window is cloaked rather than hidden: to the app and to Windows it is an ordinary
//! visible window that renders, takes its size, and can be activated, but the desktop
//! does not draw it.

use std::sync::atomic::{AtomicBool, Ordering};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAK, DwmSetWindowAttribute};
use windows::core::BOOL;

/// Lifts when dropped, so no path through the splash can leave the app invisible.
pub(super) struct Curtain {
    window: isize,
    lifted: AtomicBool,
}

impl Curtain {
    /// Fails when Windows refuses to cloak the window; it then stays as it was.
    pub(super) fn draw(window: HWND) -> windows::core::Result<Self> {
        cloak(window, true)?;
        Ok(Self {
            window: window.0 as isize,
            lifted: AtomicBool::new(false),
        })
    }

    pub(super) fn window(&self) -> HWND {
        HWND(self.window as *mut std::ffi::c_void)
    }

    pub(super) fn lift(&self) {
        if self.lifted.swap(true, Ordering::AcqRel) {
            return;
        }
        if let Err(error) = cloak(self.window(), false) {
            crate::log_info!("[Splash] could not uncloak the app window: {error}");
        }
    }
}

impl Drop for Curtain {
    fn drop(&mut self) {
        self.lift();
    }
}

fn cloak(window: HWND, hidden: bool) -> windows::core::Result<()> {
    let hidden = BOOL::from(hidden);
    unsafe {
        DwmSetWindowAttribute(
            window,
            DWMWA_CLOAK,
            std::ptr::addr_of!(hidden).cast(),
            std::mem::size_of_val(&hidden) as u32,
        )
    }
}
