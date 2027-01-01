//! Real windows on a desktop of their own, which nobody sees and which takes no focus away.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Once;
use std::sync::atomic::{AtomicU32, Ordering};

use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, w};

use super::frame::{Frame, Standing};
use super::saved_frame::SavedFrame;

#[link(name = "user32")]
unsafe extern "system" {
    fn CreateDesktopW(
        name: PCWSTR,
        device: PCWSTR,
        mode: *const core::ffi::c_void,
        flags: u32,
        access: u32,
        security: *const core::ffi::c_void,
    ) -> HANDLE;
    fn SetThreadDesktop(desktop: HANDLE) -> i32;
}
#[link(name = "imm32")]
unsafe extern "system" {
    fn ImmDisableIME(thread: u32) -> i32;
}
const GENERIC_ALL: u32 = 0x1000_0000;

const LEAST: (f64, f64) = (480.0, 320.0);
const BUTTON: RECT = RECT {
    left: 900,
    top: 12,
    right: 936,
    bottom: 48,
};

thread_local! {
    static FRAME: RefCell<Option<Rc<Frame>>> = const { RefCell::new(None) };
    static TOLD: RefCell<Vec<Standing>> = const { RefCell::new(Vec::new()) };
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let frame = FRAME.with_borrow(Clone::clone);
    frame
        .and_then(|frame| frame.handle(msg, wparam, lparam))
        .unwrap_or_else(|| unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) })
}

fn with_window(check: impl FnOnce(HWND, Rc<Frame>) + Send + 'static) {
    with_window_as(None, check);
}

fn with_window_as(saved: Option<SavedFrame>, check: impl FnOnce(HWND, Rc<Frame>) + Send + 'static) {
    static REGISTER: Once = Once::new();
    std::thread::spawn(move || unsafe {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let number = COUNT.fetch_add(1, Ordering::Relaxed);
        let name = HSTRING::from(format!("sgt-frame-test-{}-{number}", std::process::id()));
        let none = std::ptr::null();
        let desktop = CreateDesktopW(
            PCWSTR(name.as_ptr()),
            PCWSTR::null(),
            none,
            0,
            GENERIC_ALL,
            none,
        );
        assert!(!desktop.is_invalid() && SetThreadDesktop(desktop) != 0);
        // A thread with text input never ends on a desktop that nobody looks at.
        assert!(ImmDisableIME(0) != 0);
        let hwnd = super::create_borderless_window(
            &REGISTER,
            w!("SGT_FrameTest"),
            "test",
            RECT {
                left: 60,
                top: 40,
                right: 1060,
                bottom: 740,
            },
            Some(window_proc),
        )
        .unwrap();
        let frame = Frame::attach(hwnd, "no-such-frame.json", LEAST, |standing| {
            TOLD.with_borrow_mut(|told| told.push(standing))
        });
        let frame = Rc::new(frame.unwrap());
        FRAME.set(Some(frame.clone()));
        frame.open_as(saved);
        let _ = ShowWindow(hwnd, SW_SHOW);
        frame.place_button(BUTTON);
        check(hwnd, frame);
        FRAME.take();
        DestroyWindow(hwnd).unwrap();
    })
    .join()
    .unwrap();
}

fn pump() {
    let mut msg = MSG::default();
    while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
        unsafe { DispatchMessageW(&msg) };
    }
}

/// The window and its page, both as places on the screen.
fn rects(hwnd: HWND) -> (RECT, RECT) {
    let (mut window, mut page, mut origin) = (RECT::default(), RECT::default(), POINT::default());
    unsafe {
        GetWindowRect(hwnd, &mut window).unwrap();
        GetClientRect(hwnd, &mut page).unwrap();
        let _ = windows::Win32::Graphics::Gdi::ClientToScreen(hwnd, &mut origin);
    }
    page.left += origin.x;
    page.right += origin.x;
    page.top += origin.y;
    page.bottom += origin.y;
    (window, page)
}

/// What Windows is told when the mouse is at this place of the page.
fn under_mouse(hwnd: HWND, x: i32, y: i32) -> u32 {
    let (_, page) = rects(hwnd);
    let at = POINT {
        x: page.left + x,
        y: page.top + y,
    };
    unsafe {
        let window = WindowFromPoint(at);
        let place = LPARAM(((at.y as u16 as u32) << 16 | at.x as u16 as u32) as isize);
        SendMessageW(window, WM_NCHITTEST, None, Some(place)).0 as u32
    }
}

#[test]
fn every_edge_resizes_and_the_maximize_button_is_known_to_windows() {
    for saved in [None, Some(SavedFrame::new(1000, 700, 1.0, false))] {
        with_window_as(saved, check_edges);
    }
}

fn check_edges(hwnd: HWND, _: Rc<Frame>) {
    let (window, page) = rects(hwnd);
    assert_eq!(page.top, window.top, "no title bar is left");
    assert!(page.left > window.left && page.right < window.right && page.bottom < window.bottom);
    let middle = (page.right - page.left) / 2;
    assert_eq!(under_mouse(hwnd, middle, 1), HTTOP);
    assert_eq!(under_mouse(hwnd, 1, 1), HTTOPLEFT);
    assert_eq!(under_mouse(hwnd, page.right - page.left - 2, 1), HTTOPRIGHT);
    assert_eq!(under_mouse(hwnd, -2, 300), HTLEFT);
    assert_eq!(under_mouse(hwnd, page.right - page.left + 1, 300), HTRIGHT);
    assert_eq!(
        under_mouse(hwnd, middle, page.bottom - page.top + 1),
        HTBOTTOM
    );
    assert_eq!(under_mouse(hwnd, middle, 300), HTCLIENT);
    assert_eq!(under_mouse(hwnd, 918, 30), HTMAXBUTTON);
    assert_eq!(under_mouse(hwnd, 890, 30), HTCLIENT);
}

#[test]
fn maximized_and_full_screen_fit_exactly_and_lead_back() {
    with_window(|hwnd, frame| {
        let start = rects(hwnd);
        let area = crate::overlay::display_placement::window_work_area(hwnd);
        frame.toggle_maximized();
        pump();
        let maximized = rects(hwnd);
        let page = maximized.1;
        assert!(frame.standing().maximized);
        assert_eq!((page.left, page.top), (area.x, area.y));
        assert!((area.width - (page.right - page.left)).abs() <= 2);
        assert!((area.height - (page.bottom - page.top)).abs() <= 2);
        assert_eq!(
            under_mouse(hwnd, 300, 1),
            HTCLIENT,
            "nothing to pull up there"
        );

        frame.toggle_full();
        pump();
        let (window, page) = rects(hwnd);
        assert!(frame.standing().full);
        assert_eq!(page, window);
        assert!(page.bottom - page.top >= area.height && page.right - page.left >= area.width);
        assert_eq!(
            under_mouse(hwnd, 918, 30),
            HTCLIENT,
            "the page has its button back"
        );

        frame.toggle_full();
        pump();
        assert!(frame.standing().maximized && !frame.standing().full);
        assert_eq!(rects(hwnd), maximized);
        frame.toggle_maximized();
        pump();
        assert_eq!(rects(hwnd), start);
        let told = TOLD
            .take()
            .iter()
            .map(|now| (now.maximized, now.full))
            .collect::<Vec<_>>();
        assert_eq!(told.first(), Some(&(true, false)));
        assert_eq!(told.last(), Some(&(false, false)));
        assert!(told.iter().any(|now| now.1));
    });
}

#[test]
fn a_window_never_gets_too_small_for_its_page() {
    with_window(|hwnd, _| {
        let flags = SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE;
        unsafe { SetWindowPos(hwnd, None, 0, 0, 50, 50, flags) }.unwrap();
        let (window, _) = rects(hwnd);
        let scale = crate::overlay::display_placement::window_scale(hwnd);
        let least = (LEAST.0 * scale, LEAST.1 * scale);
        assert!(f64::from(window.right - window.left) >= least.0 - 1.0);
        assert!(f64::from(window.bottom - window.top) >= least.1 - 1.0);
    });
}

#[test]
fn the_page_hears_when_the_mouse_is_on_its_maximize_button() {
    with_window(|hwnd, _| {
        let (_, page) = rects(hwnd);
        let at = POINT {
            x: page.left + 918,
            y: page.top + 30,
        };
        let grip = unsafe { WindowFromPoint(at) };
        let button = Some(WPARAM(HTMAXBUTTON as usize));
        unsafe {
            SendMessageW(grip, WM_NCMOUSEMOVE, button, None);
            assert!(TOLD.take().last().is_some_and(|now| now.over));
            SendMessageW(grip, WM_NCMOUSELEAVE, None, None);
            assert!(TOLD.take().last().is_some_and(|now| !now.over));
            SendMessageW(grip, WM_NCLBUTTONDOWN, button, None);
            SendMessageW(grip, WM_NCLBUTTONUP, button, None);
        }
        pump();
        assert!(TOLD.take().last().is_some_and(|now| now.maximized));
    });
}

#[test]
fn a_window_opens_as_it_was_left() {
    let scale = crate::overlay::display_placement::primary_scale();
    with_window_as(
        Some(SavedFrame::new(777, 555, 1.0, true)),
        move |hwnd, frame| {
            assert!(
                frame.standing().maximized,
                "the page knows before it is shown"
            );
            frame.present();
            pump();
            assert!(unsafe { IsZoomed(hwnd) }.as_bool());
            frame.toggle_maximized();
            pump();
            let (window, _) = rects(hwnd);
            let size = (window.right - window.left, window.bottom - window.top);
            let expected = |css: f64| (css * scale).round() as i32;
            assert!((size.0 - expected(777.0)).abs() <= 1 && (size.1 - expected(555.0)).abs() <= 1);
            assert!(!frame.standing().maximized);
        },
    );
}
