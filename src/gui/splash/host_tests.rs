use super::*;

#[test]
fn pictures_stay_up_for_whole_refreshes_on_any_monitor() {
    for (rate, active, idle) in [
        (60, 1, 1),
        (75, 1, 1),
        (90, 1, 1),
        (100, 1, 1),
        (120, 1, 1),
        (144, 1, 1),
        (180, 1, 2),
        (240, 2, 2),
        (360, 3, 4),
        (500, 4, 4),
    ] {
        assert_eq!(refreshes(rate, ACTIVE_FPS), active, "{rate} Hz");
        assert_eq!(refreshes(rate, IDLE_FPS), idle, "{rate} Hz");
    }
}

#[test]
fn only_a_fresh_press_of_a_dismissing_key_dismisses() {
    let key = |key: u16| WPARAM(usize::from(key));
    for dismissing in [VK_SPACE, VK_RETURN, VK_ESCAPE] {
        assert!(dismisses(key(dismissing.0), LPARAM(1)));
        // Enter may still be held from starting the app.
        assert!(!dismisses(key(dismissing.0), LPARAM(1 | 1 << 30)));
    }
    assert!(!dismisses(key(u16::from(b'A')), LPARAM(1)));
}

#[test]
fn splash_overlay_window_stays_out_of_the_taskbar() {
    let monitor = Area {
        x: 0,
        y: 0,
        w: 1920,
        h: 1080,
    };
    let window = Area {
        x: 460,
        y: 190,
        w: 1000,
        h: 700,
    };
    let placement = Placement::new(monitor, window);
    let overlay = Overlay::new(&placement).expect("create hidden splash overlay");
    let ex_style = unsafe { GetWindowLongPtrW(overlay.window, GWL_EXSTYLE) } as u32;
    assert_ne!(ex_style & WS_EX_TOOLWINDOW.0, 0);
    assert_eq!(ex_style & WS_EX_APPWINDOW.0, 0);
    assert_eq!(ex_style & WS_EX_NOACTIVATE.0, 0);
    assert_ne!(ex_style & WS_EX_NOREDIRECTIONBITMAP.0, 0);
    assert_ne!(ex_style & WS_EX_LAYERED.0, 0);
    assert!(!unsafe { IsWindowVisible(overlay.window) }.as_bool());
    let non_rude = unsafe { GetPropW(overlay.window, w!("NonRudeHWND")) };
    assert!(!non_rude.is_invalid());
}
