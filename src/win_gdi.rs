//! Scoped Win32 GDI RAII wrappers enforcing null/error checks and LIFO teardown.
//!
//! Declare bindings in dependency order (`WindowDc` -> `MemoryDc` ->
//! `OwnedGdiObject` -> `SelectedObject`) so Rust drops the active selection
//! before freeing either the GDI object or its owning device context.

use std::marker::PhantomData;

use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, HDC, HGDIOBJ, ReleaseDC, SelectObject,
};

fn is_gdi_error(handle: HGDIOBJ) -> bool {
    handle.0.is_null() || handle.0 as isize == -1
}

/// Borrowed window or screen `HDC` released via `ReleaseDC` on drop.
pub(crate) struct WindowDc {
    hwnd: Option<HWND>,
    hdc: HDC,
    _thread: PhantomData<*const ()>,
}

impl WindowDc {
    pub(crate) fn get(hwnd: Option<HWND>) -> Option<Self> {
        let hdc = unsafe { GetDC(hwnd) };
        if hdc.is_invalid() {
            return None;
        }
        Some(Self {
            hwnd,
            hdc,
            _thread: PhantomData,
        })
    }

    pub(crate) fn raw(&self) -> HDC {
        self.hdc
    }
}

impl Drop for WindowDc {
    fn drop(&mut self) {
        if !self.hdc.is_invalid() {
            let _ = unsafe { ReleaseDC(self.hwnd, self.hdc) };
        }
    }
}

/// Owned memory `HDC` created via `CreateCompatibleDC` and freed via `DeleteDC`.
pub(crate) struct MemoryDc {
    hdc: HDC,
    _thread: PhantomData<*const ()>,
}

impl MemoryDc {
    pub(crate) fn create_compatible(reference: Option<HDC>) -> Option<Self> {
        let hdc = unsafe { CreateCompatibleDC(reference) };
        if hdc.is_invalid() {
            return None;
        }
        Some(Self {
            hdc,
            _thread: PhantomData,
        })
    }

    pub(crate) fn raw(&self) -> HDC {
        self.hdc
    }

    #[cfg(not(feature = "recorder-worker"))]
    pub(crate) fn into_raw(mut self) -> HDC {
        let hdc = self.hdc;
        self.hdc = HDC::default();
        hdc
    }
}

impl Drop for MemoryDc {
    fn drop(&mut self) {
        if !self.hdc.is_invalid() {
            let _ = unsafe { DeleteDC(self.hdc) };
        }
    }
}

/// Owned GDI object handle (`HBITMAP`, `HBRUSH`, `HPEN`, `HFONT`, `HRGN`)
/// released via `DeleteObject` unless transferred with [`Self::into_raw`].
pub(crate) struct OwnedGdiObject {
    handle: HGDIOBJ,
}

impl OwnedGdiObject {
    /// # Safety
    /// `handle` must be invalid/null or an owned GDI object eligible for `DeleteObject`.
    pub(crate) unsafe fn from_raw(handle: HGDIOBJ) -> Option<Self> {
        if is_gdi_error(handle) {
            return None;
        }
        Some(Self { handle })
    }

    pub(crate) fn raw(&self) -> HGDIOBJ {
        self.handle
    }

    #[cfg(not(feature = "recorder-worker"))]
    pub(crate) fn into_raw(mut self) -> HGDIOBJ {
        let handle = self.handle;
        self.handle = HGDIOBJ::default();
        handle
    }
}

impl Drop for OwnedGdiObject {
    fn drop(&mut self) {
        if !is_gdi_error(self.handle) {
            let _ = unsafe { DeleteObject(self.handle) };
        }
    }
}

/// Keeps `object` selected into `dc` until dropped, then restores the previous object.
pub(crate) struct SelectedObject {
    dc: HDC,
    previous: HGDIOBJ,
    _thread: PhantomData<*const ()>,
}

impl SelectedObject {
    /// # Safety
    /// `dc` and `object` must stay valid until this guard is dropped.
    pub(crate) unsafe fn select(dc: HDC, object: HGDIOBJ) -> Option<Self> {
        if dc.is_invalid() || is_gdi_error(object) {
            return None;
        }
        let previous = unsafe { SelectObject(dc, object) };
        if is_gdi_error(previous) {
            return None;
        }
        Some(Self {
            dc,
            previous,
            _thread: PhantomData,
        })
    }
}

impl Drop for SelectedObject {
    fn drop(&mut self) {
        if !is_gdi_error(self.previous) {
            let _ = unsafe { SelectObject(self.dc, self.previous) };
        }
    }
}
