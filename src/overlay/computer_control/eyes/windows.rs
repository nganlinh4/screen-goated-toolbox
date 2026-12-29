//! The open windows, front to back.

use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{
    DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{INPUT, INPUT_MOUSE, SendInput};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GWL_EXSTYLE, GWL_STYLE, GetForegroundWindow, GetWindowLongPtrW, GetWindowRect,
    GetWindowTextW, GetWindowThreadProcessId, IsHungAppWindow, IsIconic, IsWindowVisible,
    SW_RESTORE, SetForegroundWindow, ShowWindowAsync, SwitchToThisWindow, WS_CAPTION,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_SYSMENU, WS_THICKFRAME,
};
use windows::core::BOOL;

use super::capture::{Area, area_from_rect};
use super::rights;
use crate::overlay::shell_policy::ThreadInputAttachment;
use sgt_control_core::types::WindowSummary;

/// Anything lower is a hint.
const LOWEST_MENU: i32 = 40;
const LOOK_AGAIN: Duration = Duration::from_millis(15);
const IN_FRONT_WITHIN: Duration = Duration::from_millis(300);
/// A minimized window draws itself again first.
const RESTORED_WITHIN: Duration = Duration::from_millis(1000);

#[derive(Clone, Debug)]
pub(in crate::overlay::computer_control) struct Window {
    handle: isize,
    process: u32,
    pub title: String,
    pub area: Area,
    pub minimized: bool,
    /// Small helper windows: menus, tooltips, floating palettes.
    helper: bool,
}

impl Window {
    pub(super) fn handle(&self) -> HWND {
        HWND(self.handle as *mut _)
    }

    pub(in crate::overlay::computer_control) fn handle_raw(&self) -> isize {
        self.handle
    }

    /// The whole of it with its invisible edges, which is more than `area`: this
    /// is what a window draws when it is asked for a picture of itself.
    pub(super) fn drawn_area(&self) -> Area {
        let mut whole = RECT::default();
        match unsafe { GetWindowRect(self.handle(), &mut whole) } {
            Ok(()) => area_from_rect(whole),
            Err(_) => self.area,
        }
    }

    /// Where its edges are now that can be seen.
    pub(in crate::overlay::computer_control) fn area_now(&self) -> Option<Area> {
        seen_edges(self.handle())
    }

    /// A menu or an open list. Floating palettes have a title bar.
    pub(super) fn is_menu(&self) -> bool {
        let style = unsafe { GetWindowLongPtrW(self.handle(), GWL_STYLE) } as u32;
        self.helper && self.area.height >= LOWEST_MENU && style & WS_CAPTION.0 != WS_CAPTION.0
    }

    /// Whether mouse and keyboard input to this window would be lost.
    pub(in crate::overlay::computer_control) fn is_out_of_reach(&self) -> bool {
        rights::out_of_reach(self.handle())
    }

    pub(in crate::overlay::computer_control) fn is_same(&self, other: &Self) -> bool {
        self.handle == other.handle && self.is_of_same_program(other)
    }

    pub(in crate::overlay::computer_control) fn reference(&self) -> String {
        format!("@w{}.{}", self.process, self.handle)
    }

    /// A window and its menus belong to one program.
    pub(in crate::overlay::computer_control) fn is_of_same_program(&self, other: &Self) -> bool {
        self.process == other.process
    }

    /// Closed or hidden.
    pub(in crate::overlay::computer_control) fn is_gone(&self) -> bool {
        let mut process = 0;
        unsafe {
            GetWindowThreadProcessId(self.handle(), Some(&mut process));
            process != self.process || !IsWindowVisible(self.handle()).as_bool()
        }
    }

    pub(in crate::overlay::computer_control) fn has_kept_its_title(&self) -> bool {
        describe(self.handle()).title == self.title
    }

    /// A picture shown while a program starts can neither be moved by a menu nor
    /// resized.
    pub(in crate::overlay::computer_control) fn is_splash(&self) -> bool {
        let style = unsafe { GetWindowLongPtrW(self.handle(), GWL_STYLE) } as u32;
        style & (WS_SYSMENU.0 | WS_THICKFRAME.0) == 0
    }

    /// The path of the program that owns the window.
    pub(in crate::overlay::computer_control) fn program(&self) -> Option<String> {
        crate::win_raii::process_exe_path(self.process)
    }

    pub(in crate::overlay::computer_control) fn is_in_front(&self) -> bool {
        unsafe { GetForegroundWindow() == self.handle() && !self.is_gone() }
    }

    /// Bring the window to the front, and say whether it is there then. Windows
    /// may refuse a plain request from a background app, so the Alt+Tab route is
    /// the second attempt. Nothing here waits for a window that hangs.
    pub(in crate::overlay::computer_control) fn bring_to_front(&self) -> bool {
        let window = self.handle();
        let was_minimized = self.is_minimized_now();
        unsafe {
            if was_minimized {
                let _ = ShowWindowAsync(window, SW_RESTORE);
            }
            // Only a program that took part in the latest input may take the front.
            let nothing = INPUT {
                r#type: INPUT_MOUSE,
                ..Default::default()
            };
            SendInput(&[nothing], size_of::<INPUT>() as i32);
            if !SetForegroundWindow(window).as_bool() || !self.is_in_front() {
                SwitchToThisWindow(window, true);
            }
            if !self.is_in_front() {
                self.take_front_with_shared_input();
            }
        }
        let until = Instant::now()
            + match was_minimized {
                true => RESTORED_WITHIN,
                false => IN_FRONT_WITHIN,
            };
        loop {
            // One that hangs can be in front and still be minimized.
            if self.is_in_front() && !self.is_minimized_now() {
                return true;
            }
            if Instant::now() >= until {
                return false;
            }
            std::thread::sleep(LOOK_AGAIN);
        }
    }

    /// Windows lets only those take the front who share the input with the
    /// window that has it. Whoever shares it with one that hangs hangs too.
    fn take_front_with_shared_input(&self) {
        unsafe {
            let front = GetForegroundWindow();
            if [front, self.handle()]
                .into_iter()
                .any(|window| IsHungAppWindow(window).as_bool())
            {
                sgt_control_core::trace_event!("event=front_not_taken reason=hung");
                return;
            }
            let _shared = ThreadInputAttachment::attach(GetWindowThreadProcessId(front, None));
            let _ = SetForegroundWindow(self.handle());
        }
    }

    pub(in crate::overlay::computer_control) fn to_summary(&self) -> WindowSummary {
        WindowSummary {
            handle: self.handle as u64,
            reference: Some(self.reference()),
            title: self.title.clone(),
            program: self.program().unwrap_or_default(),
            area: (!self.area.is_empty()).then_some(self.area),
            in_front: self.is_in_front(),
            minimized: self.minimized,
            maximized: unsafe { windows::Win32::UI::WindowsAndMessaging::IsZoomed(self.handle()) }
                .as_bool(),
        }
    }

    fn is_minimized_now(&self) -> bool {
        unsafe { IsIconic(self.handle()) }.as_bool()
    }
}

/// Identity of the window in front, to notice that another one came up.
pub(in crate::overlay::computer_control) fn front() -> Option<Window> {
    let front = unsafe { GetForegroundWindow() };
    (!front.is_invalid()).then(|| describe(front))
}

/// Visible windows, front to back, without this app's own overlays or
/// non-minimized windows parked entirely off-screen.
pub(in crate::overlay::computer_control) fn open() -> Vec<Window> {
    let mut handles: Vec<HWND> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(collect), LPARAM(&raw mut handles as isize));
    }
    let monitors = super::capture::all();
    handles
        .into_iter()
        .filter(|handle| is_shown(*handle))
        .map(describe)
        .filter(|window| {
            window.minimized
                || (!window.area.is_empty()
                    && (monitors.is_empty()
                        || monitors
                            .iter()
                            .any(|m| !window.area.clipped_to(m.area).is_empty())))
        })
        .filter(|window| !(window.helper && window.process == std::process::id()))
        .collect()
}

/// The window that shows at `point`, without this app's own overlays.
pub(in crate::overlay::computer_control) fn at(point: (i32, i32)) -> Option<Window> {
    open()
        .into_iter()
        .find(|window| !window.minimized && window.area.contains(point))
}

/// Windows a person would call open: titled, and not a menu or a tooltip.
pub(in crate::overlay::computer_control) fn titled() -> Vec<Window> {
    let mut found = open();
    found.retain(|window| !window.title.is_empty() && !window.helper);
    #[cfg(test)]
    crate::overlay::computer_control::hands::fence::keep_known(&mut found);
    found
}

/// The window in front, any menus/popups its app shows above it, and—when the
/// foreground window itself is a small popup or untitled helper belonging to
/// a larger visible app window behind it—that owning main window so popups
/// (such as sign-in prompts) never hide the page or controls underneath.
pub(super) fn front_group() -> Vec<Window> {
    let Some(front) = front() else {
        return Vec::new();
    };
    let all = open();
    let mut group: Vec<Window> = all
        .iter()
        .take_while(|window| window.handle != front.handle)
        .filter(|window| window.process == front.process && !window.minimized)
        .cloned()
        .collect();
    let front_area = i64::from(front.area.width.max(0)) * i64::from(front.area.height.max(0));
    let screen_area = super::capture::in_use()
        .map(|s| i64::from(s.area.width.max(1)) * i64::from(s.area.height.max(1)))
        .unwrap_or(0);
    let is_small_popup =
        front.helper || front.title.is_empty() || (screen_area > 0 && front_area * 3 < screen_area);
    let front_handle = front.handle;
    let front_process = front.process;
    group.push(front);
    if is_small_popup
        && let Some(owner) = all
            .into_iter()
            .skip_while(|window| window.handle != front_handle)
            .skip(1)
            .filter(|window| {
                window.process == front_process
                    && !window.minimized
                    && !window.helper
                    && !window.title.is_empty()
            })
            .max_by_key(|window| i64::from(window.area.width) * i64::from(window.area.height))
    {
        group.push(owner);
    }
    group
}

unsafe extern "system" fn collect(window: HWND, data: LPARAM) -> BOOL {
    let handles = unsafe { &mut *(data.0 as *mut Vec<HWND>) };
    handles.push(window);
    true.into()
}

fn is_shown(window: HWND) -> bool {
    unsafe {
        if !IsWindowVisible(window).as_bool() {
            return false;
        }
        // Windows keeps suspended apps and other desktops "visible" but cloaked.
        let mut cloaked = 0_u32;
        let _ = DwmGetWindowAttribute(
            window,
            DWMWA_CLOAKED,
            (&raw mut cloaked).cast(),
            size_of::<u32>() as u32,
        );
        cloaked == 0
    }
}

fn seen_edges(window: HWND) -> Option<Area> {
    let mut frame = RECT::default();
    unsafe {
        DwmGetWindowAttribute(
            window,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&raw mut frame).cast(),
            size_of::<RECT>() as u32,
        )
    }
    .ok()?;
    Some(area_from_rect(frame))
}

pub(super) fn describe(window: HWND) -> Window {
    unsafe {
        let mut title = [0_u16; 256];
        let length = GetWindowTextW(window, &mut title).max(0) as usize;
        let mut process = 0;
        GetWindowThreadProcessId(window, Some(&mut process));
        let style = GetWindowLongPtrW(window, GWL_EXSTYLE) as u32;
        Window {
            handle: window.0 as isize,
            process,
            title: String::from_utf16_lossy(&title[..length])
                .chars()
                .filter(|character| !matches!(character, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}'))
                .collect::<String>()
                .trim()
                .to_string(),
            area: seen_edges(window).unwrap_or_default(),
            minimized: IsIconic(window).as_bool(),
            helper: style & (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0) != 0,
        }
    }
}
