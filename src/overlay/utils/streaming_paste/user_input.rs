//! Notices the user's own keyboard and mouse input while keyboard-delivered
//! dictation owns a provisional tail. Backspaces are only safe while the caret
//! still sits right after text we typed; any real key or click can move it.
use std::cell::RefCell;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::thread::JoinHandle;
use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_CONTROL, VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_LWIN, VK_MENU, VK_RCONTROL,
    VK_RMENU, VK_RSHIFT, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::*;

/// Real (non-injected) user edits observed by any running watch.
static USER_INPUT_EPOCH: AtomicU64 = AtomicU64::new(0);

thread_local! {
    /// Configured app hotkeys as `(virtual key, MOD_* flags)`; pressing one is
    /// a command to this app, not an edit to the target.
    static HOTKEYS: RefCell<Vec<(u32, u32)>> = const { RefCell::new(Vec::new()) };
}

const MOUSE_MIDDLE: u32 = 0x04;
const MOUSE_X1: u32 = 0x05;
const MOUSE_X2: u32 = 0x06;

pub(crate) struct UserInputWatch {
    baseline: u64,
    thread: Option<(u32, JoinHandle<()>)>,
}

impl UserInputWatch {
    /// Starts global low-level hooks. Without them keyboard delivery still
    /// works; it just cannot notice a moved caret, so the failure is logged.
    pub(crate) fn start() -> Self {
        let baseline = USER_INPUT_EPOCH.load(Ordering::SeqCst);
        let hotkeys = configured_hotkeys();
        let (ready, started) = mpsc::channel();
        let handle = std::thread::Builder::new()
            .name("sgt-autopaste-user-input".into())
            .spawn(move || run_hooks(hotkeys, ready));
        let thread = match handle {
            Ok(handle) => match started.recv() {
                Ok(Ok(thread_id)) => Some((thread_id, handle)),
                outcome => {
                    let _ = handle.join();
                    let detail = match outcome {
                        Ok(Err(detail)) => detail,
                        _ => "hook thread stopped".to_owned(),
                    };
                    crate::log_info!("[AutoPaste] user_input_watch=unavailable detail={detail}");
                    None
                }
            },
            Err(error) => {
                crate::log_info!("[AutoPaste] user_input_watch=unavailable detail={error}");
                None
            }
        };
        Self { baseline, thread }
    }

    /// True once per burst of user input since the last call.
    pub(crate) fn take_touch(&mut self) -> bool {
        let current = USER_INPUT_EPOCH.load(Ordering::SeqCst);
        std::mem::replace(&mut self.baseline, current) != current
    }
}

impl Drop for UserInputWatch {
    fn drop(&mut self) {
        if let Some((thread_id, handle)) = self.thread.take() {
            unsafe {
                let _ = PostThreadMessageW(thread_id, WM_QUIT, WPARAM(0), LPARAM(0));
            }
            let _ = handle.join();
        }
    }
}

fn run_hooks(hotkeys: Vec<(u32, u32)>, ready: mpsc::Sender<Result<u32, String>>) {
    HOTKEYS.with(|cell| *cell.borrow_mut() = hotkeys);
    unsafe {
        let mut message = MSG::default();
        // Create the queue before publishing the id PostThreadMessage targets.
        let _ = PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE);
        let keyboard = crate::overlay::shell_policy::HookGuard::install(
            WH_KEYBOARD_LL,
            Some(keyboard_proc),
            None,
        );
        let mouse =
            crate::overlay::shell_policy::HookGuard::install(WH_MOUSE_LL, Some(mouse_proc), None);
        let (_keyboard, _mouse) = match (keyboard, mouse) {
            (Ok(keyboard), Ok(mouse)) => (keyboard, mouse),
            (keyboard, mouse) => {
                let detail = format!(
                    "keyboard_hook={} mouse_hook={}",
                    keyboard.is_ok(),
                    mouse.is_ok()
                );
                let _ = ready.send(Err(detail));
                return;
            }
        };
        let _ = ready.send(Ok(GetCurrentThreadId()));
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {}
    }
}

unsafe extern "system" fn keyboard_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    crate::win_raii::ffi_guard(
        || unsafe { CallNextHookEx(None, code, wparam, lparam) },
        || unsafe { keyboard_proc_inner(code, wparam, lparam) },
    )
}

unsafe fn keyboard_proc_inner(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        if code >= 0 && matches!(wparam.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN) {
            let event = &*(lparam.0 as *const KBDLLHOOKSTRUCT);
            if !event.flags.contains(LLKHF_INJECTED) {
                record(event.vkCode);
            }
        }
        CallNextHookEx(None, code, wparam, lparam)
    }
}

unsafe extern "system" fn mouse_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    crate::win_raii::ffi_guard(
        || unsafe { CallNextHookEx(None, code, wparam, lparam) },
        || unsafe { mouse_proc_inner(code, wparam, lparam) },
    )
}

unsafe fn mouse_proc_inner(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        if code >= 0 {
            let event = &*(lparam.0 as *const MSLLHOOKSTRUCT);
            let x_button = || match (event.mouseData >> 16) as u16 {
                XBUTTON1 => MOUSE_X1,
                _ => MOUSE_X2,
            };
            let button = match wparam.0 as u32 {
                WM_LBUTTONDOWN => Some(0x01),
                WM_RBUTTONDOWN => Some(0x02),
                WM_MBUTTONDOWN => Some(MOUSE_MIDDLE),
                WM_XBUTTONDOWN => Some(x_button()),
                _ => None,
            };
            if let Some(button) = button
                && event.flags & LLMHF_INJECTED == 0
                && !clicks_this_app(event.pt)
            {
                record(button);
            }
        }
        CallNextHookEx(None, code, wparam, lparam)
    }
}

fn record(key: u32) {
    let edit = HOTKEYS.with(|hotkeys| is_user_edit(key, held_modifiers(), &hotkeys.borrow()));
    if edit {
        USER_INPUT_EPOCH.fetch_add(1, Ordering::SeqCst);
    }
}

/// Clicking this app's own overlay or badge does not move the target caret.
fn clicks_this_app(point: windows::Win32::Foundation::POINT) -> bool {
    let mut process = 0;
    unsafe { GetWindowThreadProcessId(WindowFromPoint(point), Some(&mut process)) };
    process == std::process::id()
}

fn held_modifiers() -> u32 {
    use crate::hotkey::{MOD_ALT, MOD_CONTROL, MOD_SHIFT, MOD_WIN};
    let down = |key: windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY| unsafe {
        GetAsyncKeyState(key.0 as i32) < 0
    };
    [
        (VK_MENU, MOD_ALT),
        (VK_CONTROL, MOD_CONTROL),
        (VK_SHIFT, MOD_SHIFT),
        (VK_LWIN, MOD_WIN),
        (VK_RWIN, MOD_WIN),
    ]
    .into_iter()
    .filter(|(key, _)| down(*key))
    .fold(0, |flags, (_, flag)| flags | flag)
}

/// A key or button counts unless it is a bare modifier or one of this app's
/// own hotkeys (including a held push-to-talk key repeating).
fn is_user_edit(key: u32, modifiers: u32, hotkeys: &[(u32, u32)]) -> bool {
    let modifier_keys = [
        VK_SHIFT,
        VK_CONTROL,
        VK_MENU,
        VK_LSHIFT,
        VK_RSHIFT,
        VK_LCONTROL,
        VK_RCONTROL,
        VK_LMENU,
        VK_RMENU,
        VK_LWIN,
        VK_RWIN,
    ];
    !modifier_keys.iter().any(|vk| u32::from(vk.0) == key) && !hotkeys.contains(&(key, modifiers))
}

fn configured_hotkeys() -> Vec<(u32, u32)> {
    let Ok(app) = crate::APP.lock() else {
        return Vec::new();
    };
    let config = &app.config;
    config
        .presets
        .iter()
        .flat_map(|preset| &preset.hotkeys)
        .chain(&config.computer_control_hotkeys)
        .chain(&config.screen_translate.hotkeys)
        .chain(&config.screen_translate.fullscreen_hotkeys)
        .chain(&config.screen_translate.subtitle_hotkeys)
        .chain(&config.live_translate.hotkeys)
        .chain(&config.screen_record_hotkeys)
        .chain(&config.translation_gummy.hotkeys)
        .map(|hotkey| (hotkey.code, hotkey.modifiers))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hotkey::{MOD_CONTROL, MOD_SHIFT};

    #[test]
    fn typing_and_clicks_count_but_modifiers_and_app_hotkeys_do_not() {
        let hotkeys = [
            (0x22, 0),
            (u32::from(b'D'), MOD_CONTROL | MOD_SHIFT),
            (MOUSE_X1, 0),
        ];
        assert!(is_user_edit(u32::from(b'A'), 0, &hotkeys));
        assert!(is_user_edit(0x08, 0, &hotkeys), "Backspace");
        assert!(is_user_edit(0x01, 0, &hotkeys), "left click");
        assert!(is_user_edit(u32::from(b'D'), MOD_CONTROL, &hotkeys));
        assert!(!is_user_edit(
            u32::from(b'D'),
            MOD_CONTROL | MOD_SHIFT,
            &hotkeys
        ));
        assert!(!is_user_edit(0x22, 0, &hotkeys), "Page Down hotkey");
        assert!(is_user_edit(0x22, MOD_SHIFT, &hotkeys));
        assert!(!is_user_edit(MOUSE_X1, 0, &hotkeys));
        assert!(!is_user_edit(u32::from(VK_LSHIFT.0), MOD_SHIFT, &hotkeys));
    }

    #[test]
    fn touch_is_reported_once_per_new_input() {
        let mut watch = UserInputWatch {
            baseline: USER_INPUT_EPOCH.load(Ordering::SeqCst),
            thread: None,
        };
        assert!(!watch.take_touch());
        USER_INPUT_EPOCH.fetch_add(1, Ordering::SeqCst);
        assert!(watch.take_touch());
        assert!(!watch.take_touch());
    }
}
