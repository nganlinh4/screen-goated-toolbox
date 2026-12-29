// --- INPUT CAPTURE ---
// Low-level keyboard + mouse event capture. Both hooks run for every
// recording, whatever the keystroke overlay mode is, so the overlay can be
// turned on later for an existing recording.

use crossbeam_queue::ArrayQueue;
use parking_lot::Mutex;
use serde::Serialize;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc;
use std::thread::JoinHandle;
use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetMessageW, HC_ACTION, KBDLLHOOKSTRUCT, MSG, MSLLHOOKSTRUCT,
    TranslateMessage, WH_KEYBOARD_LL, WH_MOUSE_LL, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEWHEEL, WM_QUIT, WM_RBUTTONDOWN,
    WM_RBUTTONUP, WM_SYSKEYDOWN, WM_SYSKEYUP,
};

use crate::hotkey::{MOD_ALT, MOD_CONTROL, MOD_SHIFT, MOD_WIN, names};
use windows::Win32::UI::Input::KeyboardAndMouse::HKL;

mod key_state;
mod timeline;
use key_state::{
    MOD_ALT_BIT, MOD_CTRL_BIT, MOD_SHIFT_BIT, MOD_WIN_BIT, clear_key_down, clear_key_state_bits,
    mark_key_down, snapshot_modifiers_bits,
};
pub use timeline::set_timeline_origin;

#[derive(Debug, Clone, Serialize)]
pub struct InputModifiers {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RawInputEvent {
    #[serde(rename = "type")]
    pub event_type: &'static str,
    pub timestamp: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vk: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub btn: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub direction: Option<&'static str>,
    pub modifiers: InputModifiers,
}

#[derive(Default)]
struct CaptureState {
    hook_thread_id: u32,
    hook_thread: Option<JoinHandle<()>>,
}

#[derive(Clone, Copy)]
enum QueuedEventKind {
    KeyboardDown,
    KeyboardUp,
    MouseButtonDown,
    MouseButtonUp,
    Wheel,
}

#[derive(Clone, Copy)]
struct QueuedInputEvent {
    kind: QueuedEventKind,
    timestamp_ns: u64,
    code: u32,
    modifiers: u8,
    layout: usize,
}

static CAPTURE_STATE: LazyLock<Mutex<CaptureState>> =
    LazyLock::new(|| Mutex::new(CaptureState::default()));
static EVENT_QUEUE: LazyLock<ArrayQueue<QueuedInputEvent>> =
    LazyLock::new(|| ArrayQueue::new(MAX_CAPTURE_EVENTS));

const MAX_CAPTURE_EVENTS: usize = 250_000;
static IS_RUNNING: AtomicBool = AtomicBool::new(false);
static KEYBOARD_HOOKED: AtomicBool = AtomicBool::new(false);
static DROPPED_EVENTS: AtomicU64 = AtomicU64::new(0);
pub fn start_capture() -> anyhow::Result<()> {
    {
        let mut state = CAPTURE_STATE.lock();
        if IS_RUNNING.load(Ordering::Acquire) {
            return Ok(());
        }
        state.hook_thread_id = 0;
        state.hook_thread = None;
    }
    clear_key_state_bits();
    while EVENT_QUEUE.pop().is_some() {}
    DROPPED_EVENTS.store(0, Ordering::Relaxed);
    timeline::mark_capture_start();
    IS_RUNNING.store(true, Ordering::Release);

    let (ready_tx, ready_rx) = mpsc::channel::<anyhow::Result<()>>();
    let handle = crate::bg_thread::spawn(move || unsafe {
        let thread_id = GetCurrentThreadId();

        {
            let mut state = CAPTURE_STATE.lock();
            state.hook_thread_id = thread_id;
        }

        let h_instance = GetModuleHandleW(None).ok().map(Into::into);
        let keyboard_hook = crate::overlay::shell_policy::HookGuard::install(
            WH_KEYBOARD_LL,
            Some(keyboard_hook_proc),
            h_instance,
        );
        let mouse_hook = crate::overlay::shell_policy::HookGuard::install(
            WH_MOUSE_LL,
            Some(mouse_hook_proc),
            h_instance,
        );

        let (_kb_hook, _mouse_hook) = match (keyboard_hook.ok(), mouse_hook.ok()) {
            (Some(kb), Some(ms)) => {
                KEYBOARD_HOOKED.store(true, Ordering::Release);
                let _ = ready_tx.send(Ok(()));
                (kb, ms)
            }
            _ => {
                {
                    let mut state = CAPTURE_STATE.lock();
                    state.hook_thread_id = 0;
                }
                IS_RUNNING.store(false, Ordering::Release);
                let _ = ready_tx.send(Err(anyhow::anyhow!(
                    "Failed to install low-level keyboard/mouse hooks"
                )));
                return;
            }
        };

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
            if msg.message == WM_QUIT {
                break;
            }
        }

        KEYBOARD_HOOKED.store(false, Ordering::Release);
    });

    match ready_rx.recv_timeout(std::time::Duration::from_secs(2)) {
        Ok(Ok(())) => {
            let mut state = CAPTURE_STATE.lock();
            state.hook_thread = Some(handle);
            Ok(())
        }
        Ok(Err(err)) => {
            let _ = handle.join();
            abandon_failed_start();
            Err(err)
        }
        Err(_) => {
            IS_RUNNING.store(false, Ordering::Release);
            let _ = handle.join();
            abandon_failed_start();
            Err(anyhow::anyhow!(
                "Timed out while starting key/mouse capture"
            ))
        }
    }
}

fn abandon_failed_start() {
    let mut state = CAPTURE_STATE.lock();
    state.hook_thread_id = 0;
    state.hook_thread = None;
    IS_RUNNING.store(false, Ordering::Release);
}

pub fn stop_capture_and_drain() -> Vec<RawInputEvent> {
    stop_capture();
    drain_captured_events()
}

pub fn stop_capture() {
    let (thread_id, handle_opt) = {
        let mut state = CAPTURE_STATE.lock();
        if !IS_RUNNING.load(Ordering::Acquire) && state.hook_thread.is_none() {
            clear_key_state_bits();
            return;
        }
        (state.hook_thread_id, state.hook_thread.take())
    };
    IS_RUNNING.store(false, Ordering::Release);

    if thread_id != 0 {
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::PostThreadMessageW(
                thread_id,
                WM_QUIT,
                WPARAM(0),
                LPARAM(0),
            );
        }
    }

    if let Some(handle) = handle_opt {
        let _ = handle.join();
    }
    let mut state = CAPTURE_STATE.lock();
    state.hook_thread_id = 0;
    clear_key_state_bits();
    let dropped = DROPPED_EVENTS.swap(0, Ordering::Relaxed);
    if dropped > 0 {
        eprintln!(
            "[KeyseeCapture] dropped {} hook events due to full queue",
            dropped
        );
    }
}

pub fn drain_captured_events() -> Vec<RawInputEvent> {
    let events = drain_events();
    timeline::clear_timeline_origin();
    events
}

unsafe extern "system" fn keyboard_hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    crate::win_raii::ffi_guard(
        || unsafe { CallNextHookEx(None, code, wparam, lparam) },
        || unsafe { keyboard_hook_proc_inner(code, wparam, lparam) },
    )
}

unsafe fn keyboard_hook_proc_inner(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        if code != HC_ACTION as i32 {
            return CallNextHookEx(None, code, wparam, lparam);
        }

        let kbd = &*(lparam.0 as *const KBDLLHOOKSTRUCT);
        let vk = kbd.vkCode;
        let message = wparam.0 as u32;

        match message {
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                if !IS_RUNNING.load(Ordering::Relaxed) {
                    return CallNextHookEx(None, code, wparam, lparam);
                }
                if mark_key_down(vk) {
                    return CallNextHookEx(None, code, wparam, lparam);
                }
                let _ = push_queued_event(QueuedInputEvent {
                    kind: QueuedEventKind::KeyboardDown,
                    timestamp_ns: timeline::event_stamp_ns(),
                    code: vk,
                    modifiers: snapshot_modifiers_bits(),
                    layout: names::input_layout().0 as usize,
                });
            }
            WM_KEYUP | WM_SYSKEYUP => {
                clear_key_down(vk);
                if !IS_RUNNING.load(Ordering::Relaxed) {
                    return CallNextHookEx(None, code, wparam, lparam);
                }
                let _ = push_queued_event(QueuedInputEvent {
                    kind: QueuedEventKind::KeyboardUp,
                    timestamp_ns: timeline::event_stamp_ns(),
                    code: vk,
                    modifiers: snapshot_modifiers_bits(),
                    layout: names::input_layout().0 as usize,
                });
            }
            _ => {}
        }

        CallNextHookEx(None, code, wparam, lparam)
    }
}

unsafe extern "system" fn mouse_hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    crate::win_raii::ffi_guard(
        || unsafe { CallNextHookEx(None, code, wparam, lparam) },
        || unsafe { mouse_hook_proc_inner(code, wparam, lparam) },
    )
}

unsafe fn mouse_hook_proc_inner(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        if code != HC_ACTION as i32 {
            return CallNextHookEx(None, code, wparam, lparam);
        }

        let mouse = &*(lparam.0 as *const MSLLHOOKSTRUCT);
        let message = wparam.0 as u32;
        if !IS_RUNNING.load(Ordering::Relaxed) {
            return CallNextHookEx(None, code, wparam, lparam);
        }
        let modifiers = snapshot_modifiers_bits();

        match message {
            WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_LBUTTONUP | WM_RBUTTONUP
            | WM_MBUTTONUP => {
                let kind = match message {
                    WM_LBUTTONUP | WM_RBUTTONUP | WM_MBUTTONUP => QueuedEventKind::MouseButtonUp,
                    _ => QueuedEventKind::MouseButtonDown,
                };

                let _ = push_queued_event(QueuedInputEvent {
                    kind,
                    timestamp_ns: timeline::event_stamp_ns(),
                    code: message,
                    modifiers,
                    layout: 0,
                });
            }
            WM_MOUSEWHEEL => {
                let delta = ((mouse.mouseData >> 16) & 0xFFFF) as u16 as i16;
                let _ = push_queued_event(QueuedInputEvent {
                    kind: QueuedEventKind::Wheel,
                    timestamp_ns: timeline::event_stamp_ns(),
                    code: delta as i32 as u32,
                    modifiers,
                    layout: 0,
                });
            }
            _ => {}
        }

        CallNextHookEx(None, code, wparam, lparam)
    }
}

fn mouse_button_name(message: u32) -> &'static str {
    match message {
        WM_LBUTTONDOWN | WM_LBUTTONUP => "left",
        WM_RBUTTONDOWN | WM_RBUTTONUP => "right",
        WM_MBUTTONDOWN | WM_MBUTTONUP => "middle",
        _ => "",
    }
}

fn push_queued_event(event: QueuedInputEvent) -> bool {
    if EVENT_QUEUE.push(event).is_err() {
        DROPPED_EVENTS.fetch_add(1, Ordering::Relaxed);
        return false;
    }
    true
}

fn drain_events() -> Vec<RawInputEvent> {
    let mut events = Vec::new();
    while let Some(event) = EVENT_QUEUE.pop() {
        if events.len() >= MAX_CAPTURE_EVENTS {
            break;
        }
        events.push(event);
    }
    events.into_iter().map(convert_event).collect()
}

fn convert_event(event: QueuedInputEvent) -> RawInputEvent {
    let timestamp = timeline::seconds_on_timeline(event.timestamp_ns);
    let modifiers = modifiers_from_bits(event.modifiers);
    let mut result = match event.kind {
        QueuedEventKind::KeyboardDown => RawInputEvent {
            event_type: "keyboard",
            timestamp,
            vk: Some(event.code),
            key: Some(names::key_name_for_layout(
                event.code,
                HKL(event.layout as *mut _),
            )),
            btn: None,
            direction: Some("down"),
            modifiers,
            label: String::new(),
        },
        QueuedEventKind::KeyboardUp => RawInputEvent {
            event_type: "keyboard",
            timestamp,
            vk: Some(event.code),
            key: Some(names::key_name_for_layout(
                event.code,
                HKL(event.layout as *mut _),
            )),
            btn: None,
            direction: Some("up"),
            modifiers,
            label: String::new(),
        },
        QueuedEventKind::MouseButtonDown => RawInputEvent {
            event_type: "mousedown",
            timestamp,
            vk: None,
            key: None,
            btn: Some(mouse_button_name(event.code)),
            direction: Some("down"),
            modifiers,
            label: String::new(),
        },
        QueuedEventKind::MouseButtonUp => RawInputEvent {
            event_type: "mousedown",
            timestamp,
            vk: None,
            key: None,
            btn: Some(mouse_button_name(event.code)),
            direction: Some("up"),
            modifiers,
            label: String::new(),
        },
        QueuedEventKind::Wheel => {
            let delta = event.code as i32 as i16;
            let direction = if delta > 0 {
                "up"
            } else if delta < 0 {
                "down"
            } else {
                "none"
            };
            RawInputEvent {
                event_type: "wheel",
                timestamp,
                vk: None,
                key: None,
                btn: None,
                direction: Some(direction),
                modifiers,
                label: String::new(),
            }
        }
    };
    let flags = (if result.modifiers.ctrl {
        MOD_CONTROL
    } else {
        0
    }) | (if result.modifiers.alt { MOD_ALT } else { 0 })
        | (if result.modifiers.shift { MOD_SHIFT } else { 0 })
        | (if result.modifiers.win { MOD_WIN } else { 0 });
    let key = match result.event_type {
        "keyboard" => result.key.clone().unwrap_or_default(),
        "mousedown" => names::key_name(match result.btn {
            Some("left") => 0x01,
            Some("right") => 0x02,
            _ => 0x04,
        }),
        _ => match result.direction {
            Some("up") => "\u{2191} Scroll",
            Some("down") => "\u{2193} Scroll",
            _ => "Scroll",
        }
        .to_string(),
    };
    result.label = names::with_modifiers(&key, flags);
    result
}

fn modifiers_from_bits(bits: u8) -> InputModifiers {
    InputModifiers {
        ctrl: (bits & MOD_CTRL_BIT) != 0,
        alt: (bits & MOD_ALT_BIT) != 0,
        shift: (bits & MOD_SHIFT_BIT) != 0,
        win: (bits & MOD_WIN_BIT) != 0,
    }
}

#[cfg(test)]
mod tests;
