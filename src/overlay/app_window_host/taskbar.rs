//! A taskbar that hides itself needs a free line at its edge. A maximized window without a title
//! bar would cover it, and the taskbar would never come out again.

use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
};
use windows::Win32::UI::Shell::{
    ABE_BOTTOM, ABE_LEFT, ABE_RIGHT, ABE_TOP, ABM_GETAUTOHIDEBAREX, ABM_GETSTATE, ABS_AUTOHIDE,
    APPBARDATA, SHAppBarMessage,
};

const LINE: i32 = 2;

pub(super) fn leave_room(window: HWND, page: &mut RECT) {
    let mut ask = APPBARDATA {
        cbSize: std::mem::size_of::<APPBARDATA>() as u32,
        ..Default::default()
    };
    let mut screen = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        if SHAppBarMessage(ABM_GETSTATE, &mut ask) as u32 & ABS_AUTOHIDE == 0
            || !GetMonitorInfoW(
                MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST),
                &mut screen,
            )
            .as_bool()
        {
            return;
        }
    }
    ask.rc = screen.rcMonitor;
    ask.lParam = LPARAM(0);
    for edge in [ABE_LEFT, ABE_TOP, ABE_RIGHT, ABE_BOTTOM] {
        ask.uEdge = edge;
        if unsafe { SHAppBarMessage(ABM_GETAUTOHIDEBAREX, &mut ask) } == 0 {
            continue;
        }
        match edge {
            ABE_LEFT => page.left += LINE,
            ABE_TOP => page.top += LINE,
            ABE_RIGHT => page.right -= LINE,
            _ => page.bottom -= LINE,
        }
    }
}
