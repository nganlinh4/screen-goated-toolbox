//! Two invisible child windows above the page. The page covers the whole window, so Windows would
//! never learn that the mouse is on its upper edge or on the maximize button. These tell it:
//!
//! ```text
//!   ┌──────────── edge: resizes ─────────────┐
//!   │                          [–][□][×]     │   □ maximize: Windows 11 shows its snap layouts
//! ```

use std::sync::Once;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::ValidateRect;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT, TrackMouseEvent,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetDlgCtrlID, GetParent, GetWindowRect, HMENU, HTMAXBUTTON,
    HTTOP, HTTOPLEFT, HTTOPRIGHT, HWND_TOP, RegisterClassW, SW_HIDE, SWP_NOACTIVATE,
    SWP_SHOWWINDOW, SendMessageW, SetWindowPos, ShowWindow, WM_APP, WM_ERASEBKGND, WM_NCHITTEST,
    WM_NCLBUTTONDBLCLK, WM_NCLBUTTONDOWN, WM_NCLBUTTONUP, WM_NCMOUSELEAVE, WM_NCMOUSEMOVE,
    WM_PAINT, WNDCLASSW, WS_CHILD, WS_EX_NOREDIRECTIONBITMAP,
};
use windows::core::w;

/// The mouse came onto the maximize button (`1`) or left it (`0`).
pub(super) const WM_APP_MAXIMIZE_HOVER: u32 = WM_APP + 0x3A1;
/// The maximize button was clicked.
pub(super) const WM_APP_MAXIMIZE_CLICK: u32 = WM_APP + 0x3A2;

/// The window's menu was asked for. Posted, so the page is never kept waiting by an open menu.
pub(super) const WM_APP_MENU: u32 = WM_APP + 0x3A3;

const EDGE: i32 = 1;
const MAXIMIZE: i32 = 2;

pub(super) struct Grips {
    edge: HWND,
    maximize: HWND,
}

impl Grips {
    pub fn new(parent: HWND) -> windows::core::Result<Self> {
        Ok(Self {
            edge: create(parent, EDGE)?,
            maximize: create(parent, MAXIMIZE)?,
        })
    }

    /// Puts both above the page. An empty place hides one.
    pub fn place(&self, edge: RECT, maximize: RECT) {
        for (grip, rect) in [(self.edge, edge), (self.maximize, maximize)] {
            let (width, height) = (rect.right - rect.left, rect.bottom - rect.top);
            unsafe {
                if width <= 0 || height <= 0 {
                    let _ = ShowWindow(grip, SW_HIDE);
                    continue;
                }
                let flags = SWP_NOACTIVATE | SWP_SHOWWINDOW;
                let top = Some(HWND_TOP);
                let _ = SetWindowPos(grip, top, rect.left, rect.top, width, height, flags);
            }
        }
    }
}

fn create(parent: HWND, id: i32) -> windows::core::Result<HWND> {
    static REGISTER: Once = Once::new();
    let class = w!("SGT_AppWindowGrip");
    unsafe {
        let instance = GetModuleHandleW(None)?;
        REGISTER.call_once(|| {
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(grip_proc),
                hInstance: instance.into(),
                lpszClassName: class,
                ..Default::default()
            });
        });
        // It never paints, so the page below stays in sight. The mouse finds it all the same.
        CreateWindowExW(
            WS_EX_NOREDIRECTIONBITMAP,
            class,
            None,
            WS_CHILD,
            0,
            0,
            0,
            0,
            Some(parent),
            Some(HMENU(id as isize as *mut _)),
            Some(instance.into()),
            None,
        )
    }
}

/// Which part of a window's frame the grip stands for at this place on the screen.
fn part(grip: HWND, id: i32, lparam: LPARAM) -> u32 {
    if id == MAXIMIZE {
        return HTMAXBUTTON;
    }
    let mut rect = RECT::default();
    let _ = unsafe { GetWindowRect(grip, &mut rect) };
    let (x, corner) = (i32::from(lparam.0 as i16), 2 * (rect.bottom - rect.top));
    if x < rect.left + corner {
        HTTOPLEFT
    } else if x >= rect.right - corner {
        HTTOPRIGHT
    } else {
        HTTOP
    }
}

unsafe extern "system" fn grip_proc(
    grip: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        let id = GetDlgCtrlID(grip);
        let tell = |msg, wparam, lparam| match GetParent(grip) {
            Ok(window) => SendMessageW(window, msg, Some(wparam), Some(lparam)),
            Err(_) => LRESULT(0),
        };
        match msg {
            WM_NCHITTEST => LRESULT(part(grip, id, lparam) as isize),
            WM_ERASEBKGND => LRESULT(1),
            WM_PAINT => {
                let _ = ValidateRect(Some(grip), None);
                LRESULT(0)
            }
            // The window itself knows how to be pulled by its upper edge.
            WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK if id == EDGE => tell(msg, wparam, lparam),
            WM_NCMOUSEMOVE if id == MAXIMIZE => {
                let mut leave = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE | TME_NONCLIENT,
                    hwndTrack: grip,
                    dwHoverTime: 0,
                };
                let _ = TrackMouseEvent(&mut leave);
                tell(WM_APP_MAXIMIZE_HOVER, WPARAM(1), LPARAM(0));
                // Windows opens the snap layouts from here.
                DefWindowProcW(grip, msg, wparam, lparam)
            }
            WM_NCMOUSELEAVE if id == MAXIMIZE => {
                tell(WM_APP_MAXIMIZE_HOVER, WPARAM(0), LPARAM(0));
                DefWindowProcW(grip, msg, wparam, lparam)
            }
            // Otherwise Windows would draw an old button of its own while it is held.
            WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK if id == MAXIMIZE => LRESULT(0),
            WM_NCLBUTTONUP if id == MAXIMIZE => tell(WM_APP_MAXIMIZE_CLICK, WPARAM(0), LPARAM(0)),
            _ => DefWindowProcW(grip, msg, wparam, lparam),
        }
    }
}
