use super::*;
#[cfg(not(feature = "recorder-worker"))]
use windows::Win32::Foundation::RECT;
#[cfg(not(feature = "recorder-worker"))]
use windows::Win32::Graphics::Gdi::{GetWindowRgnBox, NULLREGION};
use windows::Win32::UI::WindowsAndMessaging::*;

#[test]
#[cfg(not(feature = "recorder-worker"))]
fn overlay_classification_survives_visibility_and_size_changes_without_activation() {
    unsafe {
        let hwnd = create_window(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            w!("Static"),
            w!(""),
            WS_POPUP,
            OFFSCREEN_PARK_COORD,
            OFFSCREEN_PARK_COORD,
            1,
            1,
            None,
            None,
            None,
            None,
        )
        .unwrap();
        assert!(!IsWindowVisible(hwnd).as_bool());
        let foreground = GetForegroundWindow();
        for (width, height) in [(1920, 1080), (3840, 2160), (1, 1)] {
            show_topmost_noactivate(
                hwnd,
                OFFSCREEN_PARK_COORD,
                OFFSCREEN_PARK_COORD,
                width,
                height,
            )
            .unwrap();
            assert!(IsWindowVisible(hwnd).as_bool());
            assert_eq!(GetPropW(hwnd, w!("NonRudeHWND")).0 as usize, 1);
            let _ = ShowWindow(hwnd, SW_HIDE);
            assert_eq!(GetPropW(hwnd, w!("NonRudeHWND")).0 as usize, 1);
        }
        assert_eq!(GetForegroundWindow(), foreground);
        DestroyWindow(hwnd).unwrap();
    }
}

#[test]
fn visible_window_cannot_enter_shell_policy() {
    unsafe {
        let rejected = create_window(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            w!("Static"),
            w!(""),
            WS_POPUP | WS_VISIBLE,
            OFFSCREEN_PARK_COORD,
            OFFSCREEN_PARK_COORD,
            1,
            1,
            None,
            None,
            None,
            None,
        );
        assert!(rejected.is_err());

        let raw = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            w!("Static"),
            w!(""),
            WS_POPUP | WS_VISIBLE,
            OFFSCREEN_PARK_COORD,
            OFFSCREEN_PARK_COORD,
            1,
            1,
            None,
            None,
            None,
            None,
        )
        .unwrap();
        assert!(prepare(raw).is_err());
        assert!(!IsWindow(Some(raw)).as_bool());
    }
}

#[test]
#[cfg(not(feature = "recorder-worker"))]
fn set_noactivate_toggles_extended_style_bit() {
    unsafe {
        let hwnd = create_window(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            w!("Static"),
            w!(""),
            WS_POPUP,
            OFFSCREEN_PARK_COORD,
            OFFSCREEN_PARK_COORD,
            1,
            1,
            None,
            None,
            None,
            None,
        )
        .unwrap();
        set_noactivate(hwnd, false);
        assert_eq!(
            GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_NOACTIVATE.0,
            0
        );
        set_noactivate(hwnd, true);
        assert_ne!(
            GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_NOACTIVATE.0,
            0
        );
        assert!(clear_visible_region(hwnd, false));
        let mut box_rect = RECT::default();
        assert_eq!(GetWindowRgnBox(hwnd, &mut box_rect), NULLREGION);
        assert!(!replace_window_rgn(hwnd, Some(HRGN::default()), false));
        DestroyWindow(hwnd).unwrap();
    }
}

#[test]
fn invalid_window_cannot_silently_skip_shell_policy() {
    assert!(prepare(HWND::default()).is_err());
}

#[test]
#[cfg(not(feature = "recorder-worker"))]
fn thread_input_attachment_ignores_zero_and_self_threads() {
    unsafe {
        let zero = ThreadInputAttachment::attach(0);
        assert!(!zero.is_attached());
        assert!(!zero.detach());

        let current = ThreadInputAttachment::attach(GetCurrentThreadId());
        assert!(!current.is_attached());
        assert!(!current.detach());
    }
}

#[test]
#[cfg(not(feature = "recorder-worker"))]
fn insert_after_clamps_only_promotions_at_or_above_anchor() {
    let anchor = HWND(std::ptr::without_provenance_mut(0x10));
    let other = HWND(std::ptr::without_provenance_mut(0x20));
    assert_eq!(
        resolve_insert_after_below(HWND_TOPMOST, None, |_| true),
        None
    );
    assert_eq!(
        resolve_insert_after_below(HWND_TOPMOST, Some(anchor), |_| false),
        Some(anchor)
    );
    assert_eq!(
        resolve_insert_after_below(HWND_TOP, Some(anchor), |_| false),
        Some(anchor)
    );
    assert_eq!(
        resolve_insert_after_below(other, Some(anchor), |_| true),
        Some(anchor)
    );
    assert_eq!(
        resolve_insert_after_below(other, Some(anchor), |_| false),
        None
    );
}

#[test]
#[cfg(not(feature = "recorder-worker"))]
fn topmost_overlay_stays_below_topmost_anchor_window() {
    use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;

    unsafe extern "system" fn test_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }

    let class_name = w!("SgtShellPolicyZOrderTestAnchor");
    unsafe {
        let instance = GetModuleHandleW(None).unwrap();
        let _ = RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(test_wnd_proc),
            hInstance: instance.into(),
            lpszClassName: class_name,
            ..Default::default()
        });
        let selector = create_window(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class_name,
            w!(""),
            WS_POPUP,
            OFFSCREEN_PARK_COORD,
            OFFSCREEN_PARK_COORD,
            1,
            1,
            None,
            None,
            Some(instance.into()),
            None,
        )
        .unwrap();
        let overlay = create_window(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            w!("Static"),
            w!(""),
            WS_POPUP,
            OFFSCREEN_PARK_COORD,
            OFFSCREEN_PARK_COORD,
            1,
            1,
            None,
            None,
            None,
            None,
        )
        .unwrap();
        SetWindowPos(
            selector,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        )
        .unwrap();
        let mut pos = WINDOWPOS {
            hwnd: overlay,
            hwndInsertAfter: HWND_TOPMOST,
            flags: SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            ..Default::default()
        };
        clamp_window_pos_below_class(overlay, &mut pos, class_name);
        assert_eq!(pos.hwndInsertAfter, selector);
        SetWindowPos(
            overlay,
            Some(pos.hwndInsertAfter),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        )
        .unwrap();
        assert!(is_above_in_z_order(selector, overlay));
        let ex_style = GetWindowLongPtrW(overlay, GWL_EXSTYLE) as u32;
        assert_ne!(ex_style & WS_EX_TOPMOST.0, 0);
        let _ = DestroyWindow(overlay);
        let _ = DestroyWindow(selector);
        let _ = UnregisterClassW(class_name, Some(instance.into()));
    }
}
