//! The splash's own window: transparent, borderless, and as large as the monitor, so the
//! scene stands on the desktop itself. It runs on its own thread and hands over to the
//! app window beneath it.

use super::drag::{DragTracker, dragged_window};
use super::link::{Link, Phase};
use super::perf::PerfLog;
use super::placement::{Area, Placement};
use super::presenter::Presenter;
use super::scene::Stage;
use super::show::{Act, Cue, Show};
use crate::win_raii::ffi_guard;
use eframe::egui::Color32;
use std::cell::RefCell;
use std::sync::Once;
use std::time::Instant;
use windows::Win32::Foundation::{
    COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WAIT_OBJECT_0, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplaySettingsW, GetMonitorInfoW,
    MONITOR_DEFAULTTONEAREST, MONITORINFOEXW, MonitorFromWindow,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetLastInputInfo, LASTINPUTINFO, ReleaseCapture, SetCapture, VK_ESCAPE, VK_RETURN, VK_SPACE,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

/// A frame is drawn at least this often even if the compositor stops asking for them.
const FRAME_TIMEOUT_MS: u32 = 100;
/// Target refresh cadence while animating briskly vs. while settled.
const ACTIVE_FPS: u32 = 120;
const IDLE_FPS: u32 = 90;

/// What the window procedure has seen since the last frame.
struct Events {
    clicked_at: Option<(i32, i32)>,
    dismissed: bool,
    display_changed: bool,
    over_chip: bool,
    lbutton_down: bool,
    drag: DragTracker,
    drag_allowed: bool,
}

impl Default for Events {
    fn default() -> Self {
        Self {
            clicked_at: None,
            dismissed: false,
            display_changed: false,
            over_chip: false,
            lbutton_down: false,
            drag: DragTracker::default(),
            drag_allowed: true,
        }
    }
}

thread_local! {
    static EVENTS: RefCell<Events> = RefCell::default();
}

/// Plays the whole splash over the app window, which stays behind its curtain until the
/// scene is about to part.
pub(super) fn play(link: &Link, prompt: &'static str) -> windows::core::Result<()> {
    let started = Instant::now();
    let app = link.curtain.window();
    let (mut placement, refresh_rate) = survey(app)?;
    let overlay = Overlay::new(&placement)?;
    let presenter = Presenter::new(overlay.window, &placement)?;
    let stage = Stage {
        w: placement.canvas_w,
        window_half: placement.window_half,
        prompt,
    };
    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0x9E37_79B9_7F4A_7C15, |d| d.as_nanos() as u64);
    let mut show = Show::new(stage, link.is_dark(), seed).with_sound();
    let mut grid = vec![Color32::TRANSPARENT; placement.grid.0 * placement.grid.1];
    presenter.show(&grid, 1)?;
    let mut place = overlay.appear(app);
    crate::log_info!(
        "[Splash] on stage after {} ms: {placement:?}, {refresh_rate} Hz",
        started.elapsed().as_millis()
    );

    let mut last_input = None;
    let mut handed_over = false;
    let mut closed_frames = 0_u32;
    let mut leaving = false;
    let mut exit_started = false;
    let mut curtain_lifted = false;
    let mut drag_start_window: Option<Area> = None;
    let mut last_app_area: Option<Area> = None;
    let mut perf = PerfLog::new();
    while overlay.wait_for_frame(&presenter) {
        let frame_start = Instant::now();
        link.beat();
        let drag_allowed = !leaving && !unsafe { IsZoomed(app) }.as_bool();
        let (events, drag_anchor) = EVENTS.with_borrow_mut(|seen| {
            seen.drag_allowed = drag_allowed;
            if !drag_allowed && seen.drag.is_pressed() {
                seen.drag.cancel();
                seen.lbutton_down = false;
                unsafe {
                    let _ = ReleaseCapture();
                }
            }
            let over_chip = seen.over_chip;
            let lbutton_down = seen.lbutton_down;
            let drag = seen.drag;
            let drained = std::mem::replace(
                seen,
                Events {
                    over_chip,
                    lbutton_down,
                    drag,
                    drag_allowed,
                    ..Events::default()
                },
            );
            (drained, drag.anchor_and_current())
        });
        if link.is_cancelled() || events.display_changed {
            break;
        }
        let dragging = if let Some((start_pt, cur_pt)) = drag_anchor {
            if drag_start_window.is_none() {
                drag_start_window = app_area(app);
            }
            if let Some(start_win) = drag_start_window {
                let target = dragged_window(start_win, start_pt, cur_pt, &placement);
                if last_app_area != Some(target) {
                    unsafe {
                        let _ = SetWindowPos(
                            app,
                            None,
                            target.x,
                            target.y,
                            0,
                            0,
                            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                        );
                    }
                    placement.recenter_on(target);
                    closed_frames = 0;
                    last_app_area = Some(target);
                }
            }
            true
        } else {
            drag_start_window = None;
            last_app_area = None;
            false
        };
        if exit_started && closed_frames >= 2 && !curtain_lifted {
            link.curtain.lift();
            curtain_lifted = true;
        }
        let input = last_input_tick();
        place.follow_foreground(&overlay, app);
        let focused = place.standing == Standing::InFront;
        let pointer = events.clicked_at.or_else(|| cursor().filter(|_| focused));
        let draw_start = Instant::now();
        let act = show.frame(&Cue {
            now: started.elapsed().as_secs_f64(),
            is_dark: link.is_dark(),
            focused,
            pointer: if dragging {
                None
            } else {
                pointer.map(|(x, y)| placement.canvas_cell(x, y))
            },
            clicked: events.clicked_at.is_some(),
            dismissed: events.dismissed || place.app_was_called,
            active: last_input.replace(input) != Some(input),
            interface_painted: link.interface_painted(),
            window_revealed: curtain_lifted,
        });
        let draw_ms = draw_start.elapsed().as_secs_f32() * 1000.0;
        EVENTS.with_borrow_mut(|seen| seen.over_chip = show.chip_hovered());
        if show.take_mood_request() {
            link.request_mood();
        }
        match act {
            Act::Playing => {}
            Act::AwaitingInterface => {
                leaving = true;
                perf.note_await(frame_start);
                link.enter(Phase::AwaitingInterface);
            }
            Act::Parting {
                window_hidden,
                pointer_released,
            } => {
                leaving = true;
                perf.note_part(frame_start);
                link.enter(Phase::Parting);
                exit_started = true;
                if !std::mem::replace(&mut handed_over, true) {
                    overlay.hand_focus_to(app);
                }
                if closed_frames >= 2 && !curtain_lifted {
                    link.curtain.lift();
                    curtain_lifted = true;
                }
                closed_frames += u32::from(window_hidden);
                if pointer_released {
                    overlay.let_pointer_through();
                }
            }
            Act::Over => break,
        }
        let compose_start = Instant::now();
        placement.compose(show.pixels(), show.dusk(), &mut grid);
        let compose_ms = compose_start.elapsed().as_secs_f32() * 1000.0;
        let target_fps = if show.is_settled() && !dragging {
            IDLE_FPS
        } else {
            ACTIVE_FPS
        };
        let present_start = Instant::now();
        presenter.show(&grid, refreshes(refresh_rate, target_fps))?;
        let present_ms = present_start.elapsed().as_secs_f32() * 1000.0;
        if !exit_started && show.covers_window_while_settled() {
            closed_frames = closed_frames.saturating_add(1);
        }
        perf.record(frame_start, draw_ms, compose_ms, present_ms);
    }
    perf.log();
    Ok(())
}

/// Monitor refreshes per presented frame, keeping at least `target_fps` on displays
/// that can reach it while locking to exact integer vsync divisors (1..=4).
fn refreshes(refresh_rate: u32, target_fps: u32) -> u32 {
    (refresh_rate / target_fps.max(1)).clamp(1, 4)
}

fn rect_area(r: RECT) -> Area {
    Area {
        x: r.left,
        y: r.top,
        w: r.right - r.left,
        h: r.bottom - r.top,
    }
}

fn app_area(app: HWND) -> Option<Area> {
    let mut window = RECT::default();
    unsafe { GetWindowRect(app, &mut window) }.ok()?;
    Some(rect_area(window))
}

/// Finds the monitor that shows most of the app window, and how the scene fits there.
fn survey(app: HWND) -> windows::core::Result<(Placement, u32)> {
    unsafe {
        let mut window = RECT::default();
        GetWindowRect(app, &mut window)?;
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        let monitor = MonitorFromWindow(app, MONITOR_DEFAULTTONEAREST);
        GetMonitorInfoW(monitor, &mut info.monitorInfo).ok()?;
        let mut mode = DEVMODEW {
            dmSize: size_of::<DEVMODEW>() as u16,
            ..Default::default()
        };
        let name = PCWSTR(info.szDevice.as_ptr());
        let known = EnumDisplaySettingsW(name, ENUM_CURRENT_SETTINGS, &mut mode).as_bool();
        // 0 and 1 stand for the hardware's default rate.
        let refresh_rate = if known && mode.dmDisplayFrequency > 1 {
            mode.dmDisplayFrequency
        } else {
            60
        };
        let placement = Placement::new(rect_area(info.monitorInfo.rcMonitor), rect_area(window));
        Ok((placement, refresh_rate))
    }
}

fn cursor() -> Option<(i32, i32)> {
    let mut point = POINT::default();
    unsafe { GetCursorPos(&mut point) }.ok()?;
    Some((point.x, point.y))
}

/// When anything was last typed, clicked, or moved, anywhere in Windows.
fn last_input_tick() -> u32 {
    let mut info = LASTINPUTINFO {
        cbSize: size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    let _ = unsafe { GetLastInputInfo(&mut info) };
    info.dwTime
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Standing {
    /// Above everything, the taskbar included.
    InFront,
    /// Right behind the window that the user turned to.
    Behind(isize),
}

struct Place {
    standing: Standing,
    app_was_away: bool,
    /// The user brought the app window up by other means, such as a second launch.
    app_was_called: bool,
}

impl Place {
    /// Stays in front only while the user is with the splash or the app beneath it.
    fn follow_foreground(&mut self, overlay: &Overlay, app: HWND) {
        let foreground = unsafe { GetForegroundWindow() };
        if foreground.is_invalid() {
            return;
        }
        self.app_was_called |= foreground == app && self.app_was_away;
        self.app_was_away |= foreground != app;
        let standing = if foreground == overlay.window || foreground == app {
            Standing::InFront
        } else {
            Standing::Behind(foreground.0 as isize)
        };
        if standing != self.standing {
            self.standing = standing;
            overlay.stand(standing);
        }
    }
}

struct Overlay {
    window: HWND,
}

impl Overlay {
    fn new(placement: &Placement) -> windows::core::Result<Self> {
        static REGISTER: Once = Once::new();
        let class_name = w!("SGTSplash");
        unsafe {
            let instance = GetModuleHandleW(None)?;
            REGISTER.call_once(|| {
                let class = WNDCLASSW {
                    lpfnWndProc: Some(window_proc),
                    hInstance: instance.into(),
                    lpszClassName: class_name,
                    hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                    ..Default::default()
                };
                let _ = RegisterClassW(&class);
            });
            EVENTS.set(Events::default());
            let area = placement.monitor;
            // `WS_EX_TOOLWINDOW` keeps the overlay out of the taskbar and Alt-Tab
            // while the cloaked app window keeps the single app taskbar button;
            // omitting `WS_EX_NOACTIVATE` lets it take focus for key dismissal.
            let window = CreateWindowExW(
                WS_EX_NOREDIRECTIONBITMAP | WS_EX_LAYERED | WS_EX_TOOLWINDOW,
                class_name,
                w!("Screen Goated Toolbox"),
                WS_POPUP,
                area.x,
                area.y,
                area.w,
                area.h,
                None,
                None,
                Some(instance.into()),
                None,
            )
            .and_then(crate::overlay::shell_policy::prepare)?;
            let overlay = Self { window };
            SetLayeredWindowAttributes(window, COLORREF(0), 255, LWA_ALPHA)?;
            Ok(overlay)
        }
    }

    /// Takes the stage from the app window, or stays behind whatever the user has turned
    /// to since the app was started.
    fn appear(&self, app: HWND) -> Place {
        let foreground = unsafe { GetForegroundWindow() };
        let standing = if foreground == app || foreground.is_invalid() {
            Standing::InFront
        } else {
            Standing::Behind(foreground.0 as isize)
        };
        self.stand(standing);
        unsafe {
            let _ = ShowWindow(self.window, SW_SHOWNA);
            if standing == Standing::InFront {
                let _ = SetForegroundWindow(self.window);
            }
        }
        Place {
            standing,
            app_was_away: false,
            app_was_called: false,
        }
    }

    fn stand(&self, standing: Standing) {
        let place = |after: HWND| unsafe {
            let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
            let _ = SetWindowPos(self.window, Some(after), 0, 0, 0, 0, flags);
        };
        match standing {
            Standing::InFront => place(HWND_TOPMOST),
            Standing::Behind(front) => {
                place(HWND_NOTOPMOST);
                let front = HWND(front as *mut std::ffi::c_void);
                // Behind a topmost window every ordinary one is behind it already.
                let style = unsafe { GetWindowLongPtrW(front, GWL_EXSTYLE) } as u32;
                if style & WS_EX_TOPMOST.0 == 0 {
                    place(front);
                }
            }
        }
    }

    /// The app window takes the keyboard while the scene still covers it, unless the
    /// user is busy elsewhere.
    fn hand_focus_to(&self, app: HWND) {
        unsafe {
            if GetForegroundWindow() == self.window {
                let _ = SetForegroundWindow(app);
            }
        }
    }

    fn let_pointer_through(&self) {
        unsafe {
            let style = GetWindowLongPtrW(self.window, GWL_EXSTYLE);
            let through = style | WS_EX_TRANSPARENT.0 as isize;
            if through != style {
                SetWindowLongPtrW(self.window, GWL_EXSTYLE, through);
            }
        }
    }

    /// Handles messages until the next picture is due; false once the window is gone.
    fn wait_for_frame(&self, presenter: &Presenter) -> bool {
        unsafe {
            loop {
                let mut message = MSG::default();
                while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                    if message.message == WM_QUIT {
                        return false;
                    }
                    let _ = TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
                let woken = MsgWaitForMultipleObjectsEx(
                    Some(&[presenter.ready_handle()]),
                    FRAME_TIMEOUT_MS,
                    QS_ALLINPUT,
                    MWMO_INPUTAVAILABLE,
                );
                if woken.0 != WAIT_OBJECT_0.0 + 1 {
                    return IsWindow(Some(self.window)).as_bool();
                }
            }
        }
    }
}

impl Drop for Overlay {
    fn drop(&mut self) {
        let _ = unsafe { DestroyWindow(self.window) };
    }
}

unsafe extern "system" fn window_proc(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let pass_on = || unsafe { DefWindowProcW(window, message, wparam, lparam) };
    ffi_guard(pass_on, || {
        let note = |write: fn(&mut Events)| EVENTS.with_borrow_mut(write);
        match message {
            WM_LBUTTONDOWN => {
                let start = EVENTS.with_borrow_mut(|seen| {
                    seen.lbutton_down = true;
                    if !seen.drag_allowed || seen.over_chip {
                        return false;
                    }
                    let Some(pt) = cursor() else {
                        return false;
                    };
                    let cx = unsafe { GetSystemMetrics(SM_CXDRAG) }.max(4);
                    let cy = unsafe { GetSystemMetrics(SM_CYDRAG) }.max(4);
                    seen.drag.begin(pt, (cx, cy));
                    true
                });
                if start {
                    unsafe {
                        SetCapture(window);
                    }
                }
                LRESULT(0)
            }
            WM_MOUSEMOVE => {
                if EVENTS.with_borrow(|seen| seen.drag.is_pressed())
                    && let Some(pt) = cursor()
                {
                    EVENTS.with_borrow_mut(|seen| {
                        seen.drag.move_to(pt);
                    });
                }
                LRESULT(0)
            }
            WM_LBUTTONUP => {
                let was_pressed = EVENTS.with_borrow_mut(|seen| {
                    let was_down = std::mem::replace(&mut seen.lbutton_down, false);
                    let was_pressed = seen.drag.is_pressed();
                    let was_dragging = seen.drag.finish();
                    if was_down && !was_dragging {
                        seen.clicked_at = cursor();
                    }
                    was_pressed
                });
                if was_pressed {
                    unsafe {
                        let _ = ReleaseCapture();
                    }
                }
                LRESULT(0)
            }
            WM_RBUTTONUP | WM_MBUTTONUP => {
                EVENTS.with_borrow_mut(|seen| {
                    if !seen.drag.is_active() {
                        seen.clicked_at = cursor();
                    }
                });
                LRESULT(0)
            }
            WM_CAPTURECHANGED | WM_CANCELMODE => {
                EVENTS.with_borrow_mut(|seen| {
                    seen.lbutton_down = false;
                    seen.drag.cancel();
                });
                pass_on()
            }
            WM_KEYDOWN if dismisses(wparam, lparam) => {
                note(|seen| seen.dismissed = true);
                LRESULT(0)
            }
            WM_CLOSE => {
                note(|seen| seen.dismissed = true);
                LRESULT(0)
            }
            WM_DISPLAYCHANGE => {
                note(|seen| seen.display_changed = true);
                pass_on()
            }
            WM_SETCURSOR => {
                let (dragging, over_chip) =
                    EVENTS.with_borrow(|seen| (seen.drag.is_active(), seen.over_chip));
                if dragging {
                    unsafe {
                        SetCursor(LoadCursorW(None, IDC_SIZEALL).ok());
                    }
                    LRESULT(1)
                } else if over_chip {
                    unsafe {
                        SetCursor(LoadCursorW(None, IDC_HAND).ok());
                    }
                    LRESULT(1)
                } else {
                    pass_on()
                }
            }
            WM_ERASEBKGND => LRESULT(1),
            _ => pass_on(),
        }
    })
}

/// A fresh press of a dismissing key; one still held from starting the app is not.
fn dismisses(key: WPARAM, details: LPARAM) -> bool {
    const HELD_BEFORE: isize = 1 << 30;
    let key = key.0 as u16;
    details.0 & HELD_BEFORE == 0 && [VK_SPACE, VK_RETURN, VK_ESCAPE].iter().any(|k| k.0 == key)
}

#[cfg(test)]
#[path = "host_tests.rs"]
mod tests;
