//! Shared native Win32 shell-classification and non-activating overlay helpers.
//!
//! Overlay surfaces must never be classified by the Windows Shell as fullscreen
//! ("rude") applications, regardless of their native virtual-screen bounds.

use std::marker::PhantomData;

use windows::Win32::Foundation::{ERROR_INVALID_STATE, HANDLE, HINSTANCE, HWND};
#[cfg(not(feature = "recorder-worker"))]
use windows::Win32::Graphics::Gdi::{CreateRectRgn, DeleteObject, HRGN, SetWindowRgn};
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
#[cfg(not(feature = "recorder-worker"))]
use windows::Win32::UI::Accessibility::{
    HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent, WINEVENTPROC,
};
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, CreateWindowExW, DestroyWindow, GetForegroundWindow,
    GetWindowThreadProcessId, HHOOK, HMENU, HOOKPROC, HWND_TOPMOST, IsWindowVisible, SWP_NOMOVE,
    SWP_NOSIZE, SWP_SHOWWINDOW, SetForegroundWindow, SetPropW, SetWindowPos, SetWindowsHookExW,
    UnhookWindowsHookEx, WINDOW_EX_STYLE, WINDOW_STYLE, WINDOWS_HOOK_ID, WS_VISIBLE,
};
#[cfg(not(feature = "recorder-worker"))]
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, GW_HWNDPREV, GWL_EXSTYLE, GetSystemMetrics, GetWindow, GetWindowLongPtrW,
    HWND_TOP, SET_WINDOW_POS_FLAGS, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
    SM_YVIRTUALSCREEN, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOZORDER, SetWindowLongPtrW,
    WINDOWPOS, WS_EX_NOACTIVATE, WS_EX_TOPMOST,
};
use windows::core::{PCWSTR, w};

/// Class name shared by the modal fullscreen window and audio-app chooser.
pub(crate) const WINDOW_SELECTOR_CLASS: PCWSTR = w!("SharedWindowSelectorClass");

/// Off-screen origin far outside normal multi-monitor desktop layouts for warm
/// retained overlay windows that must stay alive while hidden.
pub(crate) const OFFSCREEN_PARK_COORD: i32 = -32_000;

/// Bounding box of the virtual desktop `(x, y, width, height)` in physical px,
/// with dimensions clamped to at least `1`.
#[cfg(not(feature = "recorder-worker"))]
pub(crate) fn virtual_screen_rect() -> (i32, i32, i32, i32) {
    unsafe {
        (
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
            GetSystemMetrics(SM_CXVIRTUALSCREEN).max(1),
            GetSystemMetrics(SM_CYVIRTUALSCREEN).max(1),
        )
    }
}

/// Create a top-level overlay window guaranteed to start hidden (without
/// `WS_VISIBLE`) and stamped with `NonRudeHWND` before its first show.
#[allow(clippy::too_many_arguments)]
pub(crate) unsafe fn create_window(
    ex_style: WINDOW_EX_STYLE,
    class_name: PCWSTR,
    window_name: PCWSTR,
    style: WINDOW_STYLE,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    parent: Option<HWND>,
    menu: Option<HMENU>,
    instance: Option<HINSTANCE>,
    param: Option<*const std::ffi::c_void>,
) -> windows::core::Result<HWND> {
    if style.0 & WS_VISIBLE.0 != 0 {
        return Err(windows::core::Error::from(ERROR_INVALID_STATE));
    }
    unsafe {
        CreateWindowExW(
            ex_style,
            class_name,
            window_name,
            style,
            x,
            y,
            width,
            height,
            parent,
            menu,
            instance,
            param,
        )
    }
    .and_then(prepare)
}

/// Apply before first show (including creation-time `WS_VISIBLE`). Fails closed
/// by destroying `hwnd` if it is already visible or if the property write fails.
/// The Shell retains `NonRudeHWND` across hide/show, resize and Explorer
/// restarts; `WS_EX_NOACTIVATE` and clipped regions alone do not opt out.
/// https://learn.microsoft.com/windows/win32/api/shobjidl_core/nf-shobjidl_core-itaskbarlist2-markfullscreenwindow
pub(crate) fn prepare(hwnd: HWND) -> windows::core::Result<HWND> {
    unsafe {
        if IsWindowVisible(hwnd).as_bool() {
            let _ = DestroyWindow(hwnd);
            return Err(windows::core::Error::from(ERROR_INVALID_STATE));
        }
        // A documented BOOL-valued property, not an owned kernel handle.
        if let Err(error) = SetPropW(
            hwnd,
            w!("NonRudeHWND"),
            Some(HANDLE(std::ptr::without_provenance_mut(1))),
        ) {
            let _ = DestroyWindow(hwnd);
            return Err(error);
        }
    }
    Ok(hwnd)
}

/// Toggle `WS_EX_NOACTIVATE` only when needed and flush the cached frame style
/// with `SWP_FRAMECHANGED` without activating, moving, resizing, or reordering.
#[cfg(not(feature = "recorder-worker"))]
pub(crate) unsafe fn set_noactivate(hwnd: HWND, enabled: bool) {
    unsafe {
        let current = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        let target = if enabled {
            current | WS_EX_NOACTIVATE.0
        } else {
            current & !WS_EX_NOACTIVATE.0
        };
        if target != current {
            let _ = SetWindowLongPtrW(hwnd, GWL_EXSTYLE, target as isize);
            let _ = SetWindowPos(
                hwnd,
                None,
                0,
                0,
                0,
                0,
                SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }
}

/// Transfer `region` ownership to `hwnd` via `SetWindowRgn`, releasing the GDI
/// handle when the handle is invalid or `SetWindowRgn` rejects ownership.
#[cfg(not(feature = "recorder-worker"))]
pub(crate) unsafe fn replace_window_rgn(hwnd: HWND, region: Option<HRGN>, redraw: bool) -> bool {
    unsafe {
        if let Some(rgn) = region
            && rgn.is_invalid()
        {
            return false;
        }
        if SetWindowRgn(hwnd, region, redraw) == 0 {
            if let Some(rgn) = region {
                let _ = DeleteObject(rgn.into());
            }
            return false;
        }
        true
    }
}

/// Clip `hwnd` to an empty region without leaking the GDI region on failure.
#[cfg(not(feature = "recorder-worker"))]
pub(crate) unsafe fn clear_visible_region(hwnd: HWND, redraw: bool) -> bool {
    unsafe {
        let empty = CreateRectRgn(0, 0, 0, 0);
        replace_window_rgn(hwnd, Some(empty), redraw)
    }
}

/// Atomically raise a modal overlay window to the top of the topmost band,
/// reveal it, and request foreground activation even when opened from a global
/// hotkey or isolated child overlay process.
pub(crate) unsafe fn reveal_topmost_modal(hwnd: HWND) {
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
        );
        let foreground = GetForegroundWindow();
        let foreground_thread = GetWindowThreadProcessId(foreground, None);
        let _attachment = ThreadInputAttachment::attach(foreground_thread);
        let _ = BringWindowToTop(hwnd);
        let _ = SetForegroundWindow(hwnd);
    }
}

#[cfg(not(feature = "recorder-worker"))]
fn resolve_insert_after_below(
    current: HWND,
    anchor: Option<HWND>,
    current_is_above_anchor: impl FnOnce(HWND) -> bool,
) -> Option<HWND> {
    let anchor = anchor?;
    if current == HWND_TOPMOST || current == HWND_TOP || current_is_above_anchor(anchor) {
        Some(anchor)
    } else {
        None
    }
}

#[cfg(not(feature = "recorder-worker"))]
unsafe fn is_above_in_z_order(candidate: HWND, anchor: HWND) -> bool {
    let mut current = anchor;
    for _ in 0..4096 {
        let Ok(prev) = (unsafe { GetWindow(current, GW_HWNDPREV) }) else {
            return false;
        };
        if prev.is_invalid() || prev == current {
            return false;
        }
        if prev == candidate {
            return true;
        }
        current = prev;
    }
    false
}

/// Find the lowest active topmost window matching `above_class` other than `hwnd`.
#[cfg(not(feature = "recorder-worker"))]
unsafe fn lowest_topmost_of_class(hwnd: HWND, above_class: PCWSTR) -> Option<HWND> {
    let mut lowest = None;
    let mut cursor = HWND::default();
    for _ in 0..256 {
        let Ok(candidate) =
            (unsafe { FindWindowExW(None, Some(cursor), above_class, PCWSTR::null()) })
        else {
            break;
        };
        if candidate.is_invalid() || candidate == cursor {
            break;
        }
        if candidate != hwnd {
            let ex_style = unsafe { GetWindowLongPtrW(candidate, GWL_EXSTYLE) } as u32;
            if ex_style & WS_EX_TOPMOST.0 != 0 {
                lowest = Some(candidate);
            }
        }
        cursor = candidate;
    }
    lowest
}

/// Apply `SetWindowPos` in the topmost band directly below any active modal
/// window chooser, retrying with `HWND_TOPMOST` if the chooser closes mid-call.
#[cfg(not(feature = "recorder-worker"))]
pub(crate) unsafe fn set_window_pos_topmost_below_selector(
    hwnd: HWND,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    flags: SET_WINDOW_POS_FLAGS,
) -> windows::core::Result<()> {
    unsafe {
        let anchor = lowest_topmost_of_class(hwnd, WINDOW_SELECTOR_CLASS).unwrap_or(HWND_TOPMOST);
        match SetWindowPos(hwnd, Some(anchor), x, y, width, height, flags) {
            Ok(()) => Ok(()),
            Err(_) if anchor != HWND_TOPMOST => {
                SetWindowPos(hwnd, Some(HWND_TOPMOST), x, y, width, height, flags)
            }
            Err(error) => Err(error),
        }
    }
}

/// Clamp `WM_WINDOWPOSCHANGING` z-order promotion so a topmost overlay stays
/// underneath any active topmost window matching `above_class`.
#[cfg(not(feature = "recorder-worker"))]
pub(crate) unsafe fn clamp_window_pos_below_class(
    hwnd: HWND,
    pos: &mut WINDOWPOS,
    above_class: PCWSTR,
) {
    if pos.flags.0 & SWP_NOZORDER.0 != 0 {
        return;
    }
    let anchor = unsafe { lowest_topmost_of_class(hwnd, above_class) };
    if let Some(target) = resolve_insert_after_below(pos.hwndInsertAfter, anchor, |anchor| unsafe {
        is_above_in_z_order(pos.hwndInsertAfter, anchor)
    }) {
        pos.hwndInsertAfter = target;
    }
}

/// Atomically position, size, raise to the topmost band (beneath any active
/// modal window chooser), and reveal `hwnd` in a single non-activating call.
#[cfg(not(feature = "recorder-worker"))]
pub(crate) unsafe fn show_topmost_noactivate(
    hwnd: HWND,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
) -> windows::core::Result<()> {
    unsafe {
        set_window_pos_topmost_below_selector(
            hwnd,
            x,
            y,
            width,
            height,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        )
    }
}

/// Scoped Win32 `HHOOK` guard that uninstalls the hook on drop.
pub(crate) struct HookGuard {
    hook: HHOOK,
    _thread: PhantomData<*const ()>,
}

impl HookGuard {
    pub(crate) unsafe fn install(
        kind: WINDOWS_HOOK_ID,
        proc: HOOKPROC,
        instance: Option<HINSTANCE>,
    ) -> windows::core::Result<Self> {
        let hook = unsafe { SetWindowsHookExW(kind, proc, instance, 0) }?;
        Ok(Self {
            hook,
            _thread: PhantomData,
        })
    }

    #[cfg(not(feature = "recorder-worker"))]
    pub(crate) fn raw(&self) -> HHOOK {
        self.hook
    }

    #[cfg(not(feature = "recorder-worker"))]
    pub(crate) fn into_raw(mut self) -> HHOOK {
        let hook = self.hook;
        self.hook = HHOOK::default();
        hook
    }
}

impl Drop for HookGuard {
    fn drop(&mut self) {
        if !self.hook.is_invalid() {
            unsafe {
                let _ = UnhookWindowsHookEx(self.hook);
            }
        }
    }
}

/// Scoped Win32 `HWINEVENTHOOK` guard that calls `UnhookWinEvent` on drop.
#[cfg(not(feature = "recorder-worker"))]
pub(crate) struct WinEventHookGuard {
    hook: HWINEVENTHOOK,
    _thread: PhantomData<*const ()>,
}

#[cfg(not(feature = "recorder-worker"))]
impl WinEventHookGuard {
    pub(crate) unsafe fn install(
        event_min: u32,
        event_max: u32,
        callback: WINEVENTPROC,
        flags: u32,
    ) -> Option<Self> {
        let hook = unsafe { SetWinEventHook(event_min, event_max, None, callback, 0, 0, flags) };
        if hook.0.is_null() {
            return None;
        }
        Some(Self {
            hook,
            _thread: PhantomData,
        })
    }

    pub(crate) fn raw(&self) -> HWINEVENTHOOK {
        self.hook
    }
}

#[cfg(not(feature = "recorder-worker"))]
impl Drop for WinEventHookGuard {
    fn drop(&mut self) {
        if !self.hook.0.is_null() {
            let _ = unsafe { UnhookWinEvent(self.hook) };
        }
    }
}

/// Scoped cross-thread Win32 input-queue attachment. Detaches on drop (or
/// explicit `detach`) strictly when `AttachThreadInput(..., true)` succeeded,
/// avoiding spurious detach of an unrelated attachment or leak on unwind.
pub(crate) struct ThreadInputAttachment {
    current: u32,
    target: u32,
    attached: bool,
    _thread: PhantomData<*const ()>,
}

impl ThreadInputAttachment {
    pub(crate) unsafe fn attach(target_thread: u32) -> Self {
        let current = unsafe { GetCurrentThreadId() };
        let attached = target_thread != 0
            && target_thread != current
            && unsafe { AttachThreadInput(current, target_thread, true) }.as_bool();
        Self {
            current,
            target: target_thread,
            attached,
            _thread: PhantomData,
        }
    }

    #[cfg(not(feature = "recorder-worker"))]
    pub(crate) fn is_attached(&self) -> bool {
        self.attached
    }

    #[cfg(not(feature = "recorder-worker"))]
    pub(crate) fn detach(mut self) -> bool {
        if !self.attached {
            return false;
        }
        self.attached = false;
        unsafe { AttachThreadInput(self.current, self.target, false) }.as_bool()
    }
}

impl Drop for ThreadInputAttachment {
    fn drop(&mut self) {
        if self.attached {
            unsafe {
                let _ = AttachThreadInput(self.current, self.target, false);
            }
        }
    }
}

#[cfg(all(test, not(feature = "recorder-worker")))]
#[path = "shell_policy_contract_tests.rs"]
mod contract_tests;

#[cfg(test)]
#[path = "shell_policy_tests.rs"]
mod tests;
