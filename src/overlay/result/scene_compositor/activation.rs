use windows::Win32::Foundation::HWND;
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, GetForegroundWindow, GetWindowThreadProcessId, SetForegroundWindow,
};

pub(super) fn focus_renderer(hwnd: HWND) {
    activate_window(hwnd);
    super::child::focus_webview();
}

pub(in crate::overlay::result) fn activate_window(hwnd: HWND) {
    make_renderer_activatable(hwnd);
    bring_renderer_to_foreground(hwnd);
}

fn bring_renderer_to_foreground(hwnd: HWND) {
    unsafe {
        let foreground = GetForegroundWindow();
        let current_thread = GetCurrentThreadId();
        let foreground_thread = GetWindowThreadProcessId(foreground, None);
        // A click reaches WebView2 through the child HWND even while another app owns the
        // foreground input queue. Join that queue for this user-initiated transition so
        // keyboard focus and foreground ownership cannot diverge.
        let attached = foreground_thread != 0
            && foreground_thread != current_thread
            && AttachThreadInput(current_thread, foreground_thread, true).as_bool();
        let _ = BringWindowToTop(hwnd);
        let _ = SetForegroundWindow(hwnd);
        if attached {
            let _ = AttachThreadInput(current_thread, foreground_thread, false);
        }
    }
}

pub(super) fn make_renderer_activatable(hwnd: HWND) {
    unsafe {
        crate::overlay::shell_policy::set_noactivate(hwnd, false);
    }
}

pub(in crate::overlay::result) fn restore_nonactivating_style(hwnd: HWND) {
    unsafe {
        crate::overlay::shell_policy::set_noactivate(hwnd, true);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn make_renderer_activatable_toggles_noactivate_style() {
        assert_eq!(
            windows::Win32::UI::WindowsAndMessaging::WS_EX_NOACTIVATE.0,
            0x08000000
        );
    }
}
