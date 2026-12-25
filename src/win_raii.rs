//! Shared Win32 RAII guards for task/local/global allocator buffers, clipboard
//! sessions, cross-thread boxed `PostMessageW` handoffs, and panic-safe FFI
//! callback boundaries.

use std::collections::HashMap;
use std::ffi::c_void;
use std::marker::PhantomData;
use std::os::windows::io::{FromRawHandle, OwnedHandle};
use std::time::Duration;

use windows::Win32::Foundation::{
    HANDLE, HGLOBAL, HLOCAL, HWND, INVALID_HANDLE_VALUE, LPARAM, LocalFree, WPARAM,
};
use windows::Win32::System::Com::CoTaskMemFree;
#[cfg(not(feature = "recorder-worker"))]
use windows::Win32::System::DataExchange::GetClipboardData;
use windows::Win32::System::DataExchange::{CloseClipboard, OpenClipboard};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
#[cfg(not(feature = "recorder-worker"))]
use windows::Win32::System::Memory::GlobalSize;
use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};
#[cfg(not(feature = "recorder-worker"))]
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows::core::PWSTR;

/// Wrap an owned Win32 kernel `HANDLE` in [`OwnedHandle`], rejecting null and
/// `INVALID_HANDLE_VALUE`.
///
/// # Safety
/// `handle` must be invalid or uniquely owned by the caller and safe to release
/// with `CloseHandle`.
pub(crate) unsafe fn own_handle(handle: HANDLE) -> Option<OwnedHandle> {
    if handle.0.is_null() || handle == INVALID_HANDLE_VALUE {
        return None;
    }
    Some(unsafe { OwnedHandle::from_raw_handle(handle.0) })
}

/// Every running process with the one that started it, which may have ended.
pub(crate) fn process_parents() -> HashMap<u32, u32> {
    let mut parents = HashMap::new();
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return parents;
        };
        let _snapshot_guard = own_handle(snapshot);
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut found = Process32FirstW(snapshot, &mut entry);
        while found.is_ok() {
            parents.insert(entry.th32ProcessID, entry.th32ParentProcessID);
            found = Process32NextW(snapshot, &mut entry);
        }
    }
    parents
}

/// The program file of a running process, unless its rights keep it hidden.
pub(crate) fn process_exe_path(pid: u32) -> Option<String> {
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let _handle_guard = own_handle(handle)?;
        let mut buffer = [0u16; 1024];
        let mut size = buffer.len() as u32;
        QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(buffer.as_mut_ptr()),
            &mut size,
        )
        .ok()?;
        (size > 0).then(|| String::from_utf16_lossy(&buffer[..size as usize]))
    }
}

/// Releases a COM task allocator buffer via `CoTaskMemFree` when dropped.
pub(crate) struct CoTaskMemGuard {
    ptr: *mut c_void,
}

impl CoTaskMemGuard {
    /// # Safety
    /// `ptr` must be null or a live allocation owned by the caller that must be
    /// freed with `CoTaskMemFree`.
    pub(crate) unsafe fn new(ptr: *mut c_void) -> Self {
        Self { ptr }
    }
}

impl Drop for CoTaskMemGuard {
    fn drop(&mut self) {
        if !self.ptr.is_null() {
            unsafe { CoTaskMemFree(Some(self.ptr)) };
        }
    }
}

/// Releases a Win32 local-heap allocation via `LocalFree` when dropped.
pub(crate) struct LocalMemGuard {
    ptr: *mut c_void,
}

impl LocalMemGuard {
    /// # Safety
    /// `ptr` must be null or a live allocation owned by the caller that must be
    /// freed with `LocalFree`.
    pub(crate) unsafe fn new(ptr: *mut c_void) -> Self {
        Self { ptr }
    }

    #[cfg(not(feature = "recorder-worker"))]
    pub(crate) fn as_mut_ptr(&self) -> *mut c_void {
        self.ptr
    }
}

impl Drop for LocalMemGuard {
    fn drop(&mut self) {
        if !self.ptr.is_null() {
            let _ = unsafe { LocalFree(Some(HLOCAL(self.ptr))) };
        }
    }
}

/// Holds an active `GlobalLock` pin on an `HGLOBAL` and calls `GlobalUnlock` on drop.
pub(crate) struct GlobalLockGuard {
    handle: HGLOBAL,
    ptr: *mut c_void,
    _thread: PhantomData<*const ()>,
}

impl GlobalLockGuard {
    /// # Safety
    /// `handle` must remain a valid global memory object for the guard's lifetime.
    pub(crate) unsafe fn lock(handle: HGLOBAL) -> Option<Self> {
        let ptr = unsafe { GlobalLock(handle) };
        if ptr.is_null() {
            return None;
        }
        Some(Self {
            handle,
            ptr,
            _thread: PhantomData,
        })
    }

    #[cfg(not(feature = "recorder-worker"))]
    pub(crate) fn as_ptr(&self) -> *const c_void {
        self.ptr
    }

    pub(crate) fn as_mut_ptr(&self) -> *mut c_void {
        self.ptr
    }

    #[cfg(not(feature = "recorder-worker"))]
    pub(crate) fn len(&self) -> usize {
        unsafe { GlobalSize(self.handle) }
    }
}

impl Drop for GlobalLockGuard {
    fn drop(&mut self) {
        let _ = unsafe { GlobalUnlock(self.handle) };
    }
}

/// Owns the calling thread's open Win32 clipboard session and closes it on drop.
pub(crate) struct ClipboardGuard {
    _thread: PhantomData<*const ()>,
}

impl ClipboardGuard {
    #[cfg(not(feature = "recorder-worker"))]
    pub(crate) fn open(owner: Option<HWND>) -> Option<Self> {
        unsafe { OpenClipboard(owner) }.ok().map(|()| Self {
            _thread: PhantomData,
        })
    }

    pub(crate) fn open_with_retry(
        owner: Option<HWND>,
        attempts: usize,
        delay: Duration,
    ) -> Option<Self> {
        for attempt in 0..attempts {
            if unsafe { OpenClipboard(owner) }.is_ok() {
                return Some(Self {
                    _thread: PhantomData,
                });
            }
            if attempt + 1 < attempts {
                std::thread::sleep(delay);
            }
        }
        None
    }

    #[cfg(not(feature = "recorder-worker"))]
    pub(crate) fn close(self) -> bool {
        std::mem::forget(self);
        unsafe { CloseClipboard() }.is_ok()
    }

    #[cfg(not(feature = "recorder-worker"))]
    pub(crate) fn read_unicode_text(&self) -> Option<String> {
        let handle = unsafe { GetClipboardData(CF_UNICODETEXT.0 as u32) }.ok()?;
        let lock = unsafe { GlobalLockGuard::lock(HGLOBAL(handle.0)) }?;
        let unit_count = lock.len() / std::mem::size_of::<u16>();
        if unit_count == 0 {
            return Some(String::new());
        }
        let units = unsafe { std::slice::from_raw_parts(lock.as_ptr().cast::<u16>(), unit_count) };
        let end = units
            .iter()
            .position(|&unit| unit == 0)
            .unwrap_or(units.len());
        Some(String::from_utf16_lossy(&units[..end]))
    }
}

impl Drop for ClipboardGuard {
    fn drop(&mut self) {
        let _ = unsafe { CloseClipboard() };
    }
}

/// Transfer heap-allocated `payload` to `hwnd` inside `lparam`, reclaiming it
/// immediately if `PostMessageW` rejects delivery.
pub(crate) unsafe fn post_boxed<T: Send + 'static>(
    hwnd: HWND,
    msg: u32,
    payload: T,
) -> windows::core::Result<()> {
    let raw = Box::into_raw(Box::new(payload));
    if let Err(error) = unsafe { PostMessageW(Some(hwnd), msg, WPARAM(0), LPARAM(raw as isize)) } {
        unsafe {
            drop(Box::from_raw(raw));
        }
        return Err(error);
    }
    Ok(())
}

/// Reclaim a payload previously posted via [`post_boxed`], returning `None` for
/// a null `lparam`.
pub(crate) unsafe fn take_boxed<T: Send + 'static>(lparam: LPARAM) -> Option<Box<T>> {
    let raw = lparam.0 as *mut T;
    if raw.is_null() {
        return None;
    }
    Some(unsafe { Box::from_raw(raw) })
}

/// Contain Rust panics inside `extern "system"` Win32 callbacks (returning
/// `fallback` when unwinding is enabled; in `panic = "abort"` profiles this
/// compiles down to a direct call).
#[inline]
pub(crate) fn ffi_guard<R>(fallback: impl FnOnce() -> R, body: impl FnOnce() -> R) -> R {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(body)).unwrap_or_else(|_| fallback())
}

/// Lock a mutex without cascading a panic across an unrelated thread or Win32
/// callback if a prior holder poisoned it.
#[inline]
pub(crate) fn lock_unpoisoned<T>(mutex: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|error| error.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    };

    #[test]
    fn post_boxed_reclaims_payload_when_target_hwnd_is_invalid() {
        struct DropFlag(Arc<AtomicBool>);
        impl Drop for DropFlag {
            fn drop(&mut self) {
                self.0.store(true, Ordering::SeqCst);
            }
        }
        let dropped = Arc::new(AtomicBool::new(false));
        let posted = unsafe {
            post_boxed(
                HWND(0xDEAD as *mut c_void),
                0x8001,
                DropFlag(dropped.clone()),
            )
        };
        assert!(posted.is_err());
        assert!(dropped.load(Ordering::SeqCst));
        assert!(unsafe { take_boxed::<u32>(LPARAM(0)) }.is_none());
    }

    #[test]
    fn lock_unpoisoned_recovers_after_holder_panic() {
        let mutex = Arc::new(Mutex::new(41usize));
        let clone = mutex.clone();
        let _ = std::thread::spawn(move || {
            let mut guard = clone.lock().unwrap();
            *guard = 42;
            panic!("poison");
        })
        .join();
        assert_eq!(*lock_unpoisoned(&mutex), 42);
    }

    #[test]
    fn ffi_guard_returns_fallback_on_unwind() {
        let value = ffi_guard(|| -1i32, || panic!("boom"));
        assert_eq!(value, -1);
    }
}
