//! Lets Windows treat a window whose page draws everything like any other window: every edge
//! resizes, it snaps and shakes, the maximize button offers snap layouts, a double click on the
//! page's title strip maximizes, F11 fills the screen, and it opens again as it was left.

use std::cell::Cell;

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMWA_TRANSITIONS_FORCEDISABLED, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND,
    DWMWCP_ROUND, DWMWINDOWATTRIBUTE, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    CreateSolidBrush, DeleteObject, FillRect, GetMonitorInfoW, HDC, MONITOR_DEFAULTTONEAREST,
    MONITORINFO, MonitorFromWindow,
};
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetDoubleClickTime, ReleaseCapture};
use windows::Win32::UI::WindowsAndMessaging::*;

use super::grips::{Grips, WM_APP_MAXIMIZE_CLICK, WM_APP_MAXIMIZE_HOVER, WM_APP_MENU};
use super::saved_frame::SavedFrame;
use crate::overlay::display_placement::{WorkArea, window_scale, window_work_area};

/// How much of the window's upper edge resizes it, in CSS pixels.
const EDGE: f64 = 6.0;

/// How a window stands. The page draws its buttons from this.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Standing {
    pub maximized: bool,
    pub full: bool,
    /// The mouse is on the maximize button, which the page itself cannot see.
    pub over: bool,
}

pub(crate) struct Frame {
    hwnd: HWND,
    grips: Grips,
    /// The file that remembers how the window was left.
    file: &'static str,
    /// The smallest useful window, in CSS pixels.
    least: (f64, f64),
    tell: fn(Standing),
    told: Cell<Standing>,
    button: Cell<RECT>,
    backdrop: Cell<COLORREF>,
    /// How the window stood before it filled the screen.
    before_full: Cell<Option<WINDOWPLACEMENT>>,
    /// The last press on the title strip, to know a double click.
    pressed: Cell<Option<(u32, POINT)>>,
    open_maximized: Cell<bool>,
}

impl Frame {
    /// Takes over a window that is still hidden; [`Self::open`] comes next. `tell` hears about every other standing.
    pub fn attach(
        hwnd: HWND,
        file: &'static str,
        least: (f64, f64),
        tell: fn(Standing),
    ) -> windows::core::Result<Self> {
        Ok(Self {
            hwnd,
            grips: Grips::new(hwnd)?,
            file,
            least,
            tell,
            told: Cell::default(),
            button: Cell::default(),
            backdrop: Cell::default(),
            before_full: Cell::default(),
            pressed: Cell::default(),
            open_maximized: Cell::default(),
        })
    }

    /// Gives the window its edges and the size it was left with. Call this once the window hands
    /// its messages to [`Self::handle`], because that is where the edges come from.
    pub fn open(&self) {
        self.open_as(SavedFrame::read(self.file));
    }

    pub(super) fn open_as(&self, saved: Option<SavedFrame>) {
        unsafe { SetWindowLongPtrW(self.hwnd, GWL_STYLE, WS_OVERLAPPEDWINDOW.0 as isize) };
        let Some(saved) = saved else {
            return self.place(
                None,
                RECT::default(),
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER,
            );
        };
        let area = window_work_area(self.hwnd);
        let least = self.least_size(area);
        let (width, height) = saved.physical(area, window_scale(self.hwnd));
        let rect = area.centered(width.max(least.0), height.max(least.1));
        self.place(None, rect, SWP_NOZORDER);
        self.open_maximized.set(saved.maximized);
    }

    /// The colour behind the page, seen for a moment while the window grows.
    pub fn set_backdrop(&self, (red, green, blue): (u8, u8, u8)) {
        self.backdrop
            .set(COLORREF(u32::from_le_bytes([red, green, blue, 0])));
    }

    /// Shows the window in front, the first time as it was left.
    pub fn present(&self) {
        if self.open_maximized.replace(false) {
            let _ = unsafe { ShowWindow(self.hwnd, SW_SHOWMAXIMIZED) };
        }
        unsafe { super::present_window(self.hwnd) };
    }

    /// How the window stands, or will stand once it is shown.
    pub fn standing(&self) -> Standing {
        Standing {
            maximized: self.open_maximized.get() || unsafe { IsZoomed(self.hwnd) }.as_bool(),
            full: self.before_full.get().is_some(),
            over: self.told.get().over,
        }
    }

    /// Where the page drew the maximize button, in pixels from the corner of the page.
    pub fn place_button(&self, button: RECT) {
        self.button.set(button);
        self.lay_out();
    }

    /// Puts the grips where they belong, above a page that may have just been created.
    pub fn lay_out(&self) {
        let mut page = RECT::default();
        let _ = unsafe { GetClientRect(self.hwnd, &mut page) };
        let standing = self.standing();
        let high = if standing.maximized || standing.full {
            0
        } else {
            (EDGE * window_scale(self.hwnd)).round() as i32
        };
        let edge = RECT {
            bottom: high,
            ..page
        };
        // In full screen the button belongs to the page alone: there is nothing to snap.
        let button = if standing.full {
            RECT::default()
        } else {
            self.button.get()
        };
        self.grips.place(edge, button);
    }

    /// The page's title strip was pressed: moves the window, or maximizes it at the second press.
    pub fn press_title(&self) {
        let now = unsafe { GetTickCount() };
        let mut at = POINT::default();
        let _ = unsafe { GetCursorPos(&mut at) };
        let twice = self.pressed.get().is_some_and(|(before, place)| {
            let near =
                |a: i32, b: i32, metric| (a - b).abs() <= unsafe { GetSystemMetrics(metric) };
            now.wrapping_sub(before) <= unsafe { GetDoubleClickTime() }
                && near(at.x, place.x, SM_CXDOUBLECLK)
                && near(at.y, place.y, SM_CYDOUBLECLK)
        });
        self.pressed.set((!twice).then_some((now, at)));
        if twice {
            self.toggle_maximized();
        } else if !self.standing().full {
            // Posted, not sent: the page may keep talking to the app while the window moves.
            let _ = unsafe { ReleaseCapture() };
            self.post(WM_NCLBUTTONDOWN, HTCAPTION as usize, point_param(at));
        }
    }

    pub fn toggle_maximized(&self) {
        let standing = self.standing();
        if standing.full {
            return self.toggle_full();
        }
        let command = if standing.maximized {
            SC_RESTORE
        } else {
            SC_MAXIMIZE
        };
        self.post(WM_SYSCOMMAND, command as usize, LPARAM(0));
    }

    pub fn toggle_full(&self) {
        match self.before_full.take() {
            Some(before) => self.leave_full(before),
            None => self.fill_screen(),
        }
        self.lay_out();
        self.report();
    }

    fn fill_screen(&self) {
        let mut screen = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        unsafe {
            let monitor = MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST);
            let Some(before) = self.placement() else {
                return;
            };
            if !GetMonitorInfoW(monitor, &mut screen).as_bool() {
                return;
            }
            self.before_full.set(Some(before));
            // Windows keeps the place of a maximized window to itself, so it is an ordinary one
            // first. Nobody sees that step.
            self.animate(false);
            if IsZoomed(self.hwnd).as_bool() {
                let _ = ShowWindow(self.hwnd, SW_SHOWNORMAL);
            }
            self.restyle(WS_POPUP, DWMWCP_DONOTROUND.0);
            self.place(Some(HWND_TOP), screen.rcMonitor, SET_WINDOW_POS_FLAGS(0));
            self.animate(true);
        }
    }

    fn leave_full(&self, before: WINDOWPLACEMENT) {
        unsafe {
            self.animate(false);
            self.restyle(WS_OVERLAPPEDWINDOW, DWMWCP_ROUND.0);
            let ordinary = WINDOWPLACEMENT {
                showCmd: SW_SHOWNORMAL.0 as u32,
                ..before
            };
            let _ = SetWindowPlacement(self.hwnd, &ordinary);
            self.place(
                None,
                RECT::default(),
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER,
            );
            if before.showCmd == SW_SHOWMAXIMIZED.0 as u32 {
                let _ = ShowWindow(self.hwnd, SW_SHOWMAXIMIZED);
            }
            self.animate(true);
        }
    }

    fn placement(&self) -> Option<WINDOWPLACEMENT> {
        let mut placement = WINDOWPLACEMENT {
            length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
            ..Default::default()
        };
        unsafe { GetWindowPlacement(self.hwnd, &mut placement) }.ok()?;
        Some(placement)
    }

    /// Opens the menu that every window has, at the mouse.
    pub fn ask_menu(&self) {
        self.post(WM_APP_MENU, 0, LPARAM(0));
    }

    fn show_menu(&self) {
        let standing = self.standing();
        if standing.full {
            return;
        }
        unsafe {
            let menu = GetSystemMenu(self.hwnd, false);
            let allow = |command: u32, yes: bool| {
                let state = if yes { MF_ENABLED } else { MF_GRAYED };
                let _ = EnableMenuItem(menu, command, MF_BYCOMMAND | state);
            };
            allow(SC_RESTORE, standing.maximized);
            for command in [SC_MOVE, SC_SIZE, SC_MAXIMIZE] {
                allow(command, !standing.maximized);
            }
            let mut at = POINT::default();
            let _ = GetCursorPos(&mut at);
            let flags = TPM_RETURNCMD | TPM_RIGHTBUTTON;
            let chosen = TrackPopupMenu(menu, flags, at.x, at.y, None, self.hwnd, None).0;
            if chosen != 0 {
                self.post(WM_SYSCOMMAND, chosen as usize, LPARAM(0));
            }
        }
    }

    /// Remembers how the window stands, for the next time it opens.
    pub fn remember(&self) {
        let Some(placement) = self.before_full.get().or_else(|| self.placement()) else {
            return;
        };
        let minimized = placement.showCmd == SW_SHOWMINIMIZED.0 as u32;
        let maximized = placement.showCmd == SW_SHOWMAXIMIZED.0 as u32
            || minimized && placement.flags.contains(WPF_RESTORETOMAXIMIZED);
        let size = placement.rcNormalPosition;
        let scale = window_scale(self.hwnd);
        SavedFrame::new(
            size.right - size.left,
            size.bottom - size.top,
            scale,
            maximized,
        )
        .write(self.file);
    }

    /// The window's own messages. What is not answered here belongs to the window.
    pub fn handle(&self, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
        match msg {
            WM_NCCALCSIZE if wparam.0 != 0 => {
                unsafe { self.leave_edges(wparam, lparam) };
                Some(LRESULT(0))
            }
            WM_GETMINMAXINFO => {
                let info = unsafe { &mut *(lparam.0 as *mut MINMAXINFO) };
                let (width, height) = self.least_size(window_work_area(self.hwnd));
                info.ptMinTrackSize = POINT {
                    x: width,
                    y: height,
                };
                Some(LRESULT(0))
            }
            WM_ERASEBKGND => {
                unsafe { self.paint_backdrop(HDC(wparam.0 as *mut _)) };
                Some(LRESULT(1))
            }
            WM_SIZE => {
                self.lay_out();
                self.report();
                None
            }
            WM_EXITSIZEMOVE => {
                self.remember();
                None
            }
            WM_APP_MAXIMIZE_HOVER => {
                self.say(Standing {
                    over: wparam.0 != 0,
                    ..self.standing()
                });
                Some(LRESULT(0))
            }
            WM_APP_MENU => {
                self.show_menu();
                Some(LRESULT(0))
            }
            WM_APP_MAXIMIZE_CLICK => {
                self.toggle_maximized();
                Some(LRESULT(0))
            }
            _ => None,
        }
    }

    /// Gives the page everything but the thin invisible edges at the left, right and bottom that
    /// Windows resizes the window with. The title bar goes, too: the page draws its own.
    unsafe fn leave_edges(&self, wparam: WPARAM, lparam: LPARAM) {
        if self.before_full.get().is_some() {
            return;
        }
        unsafe {
            let params = lparam.0 as *mut NCCALCSIZE_PARAMS;
            let top = (*params).rgrc[0].top;
            let _ = DefWindowProcW(self.hwnd, WM_NCCALCSIZE, wparam, lparam);
            (*params).rgrc[0].top = top;
            if IsZoomed(self.hwnd).as_bool() {
                // A maximized window hangs over the screen by its edges.
                let dpi = GetDpiForWindow(self.hwnd);
                let metric = |index| GetSystemMetricsForDpi(index, dpi);
                (*params).rgrc[0].top += metric(SM_CYFRAME) + metric(SM_CXPADDEDBORDER);
                super::taskbar::leave_room(self.hwnd, &mut (*params).rgrc[0]);
            }
        }
    }

    fn least_size(&self, area: WorkArea) -> (i32, i32) {
        area.physical_size(self.least.0, self.least.1, window_scale(self.hwnd))
    }

    unsafe fn paint_backdrop(&self, dc: HDC) {
        unsafe {
            let mut page = RECT::default();
            let _ = GetClientRect(self.hwnd, &mut page);
            let brush = CreateSolidBrush(self.backdrop.get());
            FillRect(dc, &page, brush);
            let _ = DeleteObject(brush.into());
        }
    }

    /// Whether Windows lets the window fly to its next place.
    fn animate(&self, yes: bool) {
        set_look(self.hwnd, DWMWA_TRANSITIONS_FORCEDISABLED, i32::from(!yes));
    }

    unsafe fn restyle(&self, style: WINDOW_STYLE, corners: i32) {
        unsafe {
            let visible = GetWindowLongPtrW(self.hwnd, GWL_STYLE) as u32 & WS_VISIBLE.0;
            SetWindowLongPtrW(self.hwnd, GWL_STYLE, (style.0 | visible) as isize);
            set_look(self.hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, corners);
        }
    }

    fn place(&self, above: Option<HWND>, to: RECT, flags: SET_WINDOW_POS_FLAGS) {
        let (width, height) = (to.right - to.left, to.bottom - to.top);
        let flags = flags | SWP_FRAMECHANGED | SWP_NOACTIVATE;
        let _ = unsafe { SetWindowPos(self.hwnd, above, to.left, to.top, width, height, flags) };
    }

    fn post(&self, msg: u32, wparam: usize, lparam: LPARAM) {
        let _ = unsafe { PostMessageW(Some(self.hwnd), msg, WPARAM(wparam), lparam) };
    }

    fn report(&self) {
        self.say(self.standing());
    }

    fn say(&self, standing: Standing) {
        if self.told.replace(standing) != standing {
            (self.tell)(standing);
        }
    }
}

fn set_look(hwnd: HWND, what: DWMWINDOWATTRIBUTE, value: i32) {
    let size = std::mem::size_of::<i32>() as u32;
    let _ = unsafe { DwmSetWindowAttribute(hwnd, what, (&raw const value).cast(), size) };
}

fn point_param(at: POINT) -> LPARAM {
    LPARAM(((at.y as u16 as u32) << 16 | at.x as u16 as u32) as i32 as isize)
}
