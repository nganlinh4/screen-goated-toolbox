//! The user's Escape key, told apart from the ones the hands press themselves.
//!
//! A hook sees every press as it happens, however short, also while nobody
//! asks. Windows takes a hook away without a word when it once answers too
//! slowly, so whether the key is down now is asked as well.

use std::cell::Cell;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::thread::JoinHandle;

use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_ESCAPE};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetMessageW, KBDLLHOOKSTRUCT, LLKHF_INJECTED, MSG, PM_NOREMOVE, PeekMessageW,
    PostThreadMessageW, WH_KEYBOARD_LL, WM_KEYDOWN, WM_QUIT, WM_SYSKEYDOWN,
};

use crate::overlay::shell_policy::HookGuard;
use crate::win_raii::{ffi_guard, lock_unpoisoned};

/// How often the user pressed Escape since the program started.
static PRESSES: AtomicU64 = AtomicU64::new(0);
static OURS: Mutex<Ours> = Mutex::new(Ours::No);

thread_local! {
    /// A key held down repeats, which is still one press.
    static IS_DOWN: Cell<bool> = const { Cell::new(false) };
}

/// What the hands do with the key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ours {
    No,
    Down,
    /// Let go, but Windows may not have noticed yet.
    LetGo,
}

impl Ours {
    /// Whether a key that is down was pressed by the user.
    fn is_the_users(&mut self, is_down: bool) -> bool {
        match self {
            Self::No => is_down,
            Self::Down => false,
            Self::LetGo => {
                if !is_down {
                    *self = Self::No;
                }
                false
            }
        }
    }
}

pub(super) fn presses() -> u64 {
    PRESSES.load(Ordering::SeqCst)
}

pub(super) fn is_held_by_the_user() -> bool {
    let mut ours = lock_unpoisoned(&OURS);
    let is_down = unsafe { GetAsyncKeyState(i32::from(VK_ESCAPE.0)) } < 0;
    ours.is_the_users(is_down)
}

/// The hands are about to press the key.
pub(in crate::overlay::computer_control::hands) fn pressed_by_us() {
    *lock_unpoisoned(&OURS) = Ours::Down;
}

/// The hands let go of the key.
pub(in crate::overlay::computer_control::hands) fn released_by_us() {
    *lock_unpoisoned(&OURS) = Ours::LetGo;
}

/// Listens for the key while it lives.
pub(in crate::overlay::computer_control::hands) struct Watch {
    thread: Option<(u32, JoinHandle<()>)>,
}

impl Watch {
    pub(in crate::overlay::computer_control::hands) fn start() -> Self {
        let (ready, started) = channel();
        let listener = std::thread::Builder::new()
            .name("sgt-control-escape".to_string())
            .spawn(move || listen(&ready));
        let thread = listener
            .ok()
            .and_then(|listener| Some((started.recv().ok()?, listener)));
        if thread.is_none() {
            crate::log_info!("[Control] short presses of Escape cannot be noticed");
        }
        Self { thread }
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        if let Some((id, listener)) = self.thread.take() {
            let _ = unsafe { PostThreadMessageW(id, WM_QUIT, WPARAM(0), LPARAM(0)) };
            let _ = listener.join();
        }
    }
}

fn listen(ready: &Sender<u32>) {
    unsafe {
        let mut message = MSG::default();
        // Creates the queue that the end is posted to.
        let _ = PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE);
        let Ok(_hook) = HookGuard::install(WH_KEYBOARD_LL, Some(on_key), None) else {
            return;
        };
        let _ = ready.send(GetCurrentThreadId());
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {}
    }
}

unsafe extern "system" fn on_key(code: i32, what: WPARAM, event: LPARAM) -> LRESULT {
    let pass_on = || unsafe { CallNextHookEx(None, code, what, event) };
    ffi_guard(pass_on, || {
        if code >= 0 {
            let event = unsafe { &*(event.0 as *const KBDLLHOOKSTRUCT) };
            let is_down = matches!(what.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
            if event.vkCode == u32::from(VK_ESCAPE.0)
                && !event.flags.contains(LLKHF_INJECTED)
                && !IS_DOWN.replace(is_down)
                && is_down
            {
                PRESSES.fetch_add(1, Ordering::SeqCst);
            }
        }
        pass_on()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_escape_of_our_own_is_not_the_users() {
        let mut ours = Ours::No;
        assert!(ours.is_the_users(true));
        assert!(!ours.is_the_users(false));
        ours = Ours::Down;
        assert!(!ours.is_the_users(true));
        ours = Ours::LetGo;
        // Still seen as down for a moment, then it is up, then the user's.
        assert!(!ours.is_the_users(true));
        assert!(!ours.is_the_users(false));
        assert!(ours.is_the_users(true));
    }
}
