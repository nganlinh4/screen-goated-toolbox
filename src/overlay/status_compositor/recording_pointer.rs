//! Native pointer input for the recording overlay.
//!
//! The visual host is click-through, so a small sibling window over the
//! recording receives its drag and button input.

use super::child::{SCENE, emit_event, execute_script};
use super::protocol::{ChildEvent, RecordingScene};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::HBRUSH;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

pub(super) fn create_input_window() -> anyhow::Result<HWND> {
    unsafe {
        let instance = GetModuleHandleW(None)?;
        let class_name = w!("SGTStatusCompositorInput");
        let class = WNDCLASSW {
            lpfnWndProc: Some(input_window_proc),
            hInstance: instance.into(),
            lpszClassName: class_name,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hbrBackground: HBRUSH(std::ptr::null_mut()),
            ..Default::default()
        };
        RegisterClassW(&class);
        Ok(CreateWindowExW(
            WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class_name,
            w!("SGT Status Input"),
            WS_POPUP,
            -32_000,
            -32_000,
            1,
            1,
            None,
            None,
            Some(instance.into()),
            None,
        )
        .and_then(crate::overlay::shell_policy::prepare)?)
    }
}

unsafe extern "system" fn input_window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        match message {
            WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
            WM_MOUSEMOVE if super::input::active() => {
                move_recording_drag();
                LRESULT(0)
            }
            WM_MOUSEMOVE => {
                update_recording_pointer_feedback();
                LRESULT(0)
            }
            WM_LBUTTONDOWN => {
                begin_recording_interaction(hwnd);
                LRESULT(0)
            }
            WM_LBUTTONUP => {
                finish_recording_interaction();
                LRESULT(0)
            }
            WM_CAPTURECHANGED | WM_CANCELMODE => {
                cancel_recording_interaction();
                LRESULT(0)
            }
            WM_SETCURSOR => set_recording_cursor(hwnd, message, wparam, lparam),
            WM_ERASEBKGND => LRESULT(1),
            _ => DefWindowProcW(hwnd, message, wparam, lparam),
        }
    }
}

fn move_recording_drag() {
    let Some(rect) = super::input::update() else {
        return;
    };
    if let Some(recording) = SCENE.lock().unwrap().recording.as_mut() {
        recording.rect = rect;
    }
    super::first_frame::sync_input_window(Some(&RecordingScene {
        session_id: String::new(),
        rect,
        visible: true,
        state: String::new(),
        rms: 0.0,
        subtext: String::new(),
    }));
    if let Ok(rect) = serde_json::to_string(&rect) {
        execute_script(&format!("window.moveStatusRecording({rect});"));
    }
}

fn finish_recording_drag() -> bool {
    if !super::input::finish() {
        return false;
    }
    if let Some(recording) = SCENE.lock().unwrap().recording.as_ref() {
        emit_event(ChildEvent::RecordingMoved {
            rect: recording.rect,
        });
    }
    true
}

fn begin_recording_interaction(hwnd: HWND) {
    let recording = SCENE
        .lock()
        .unwrap()
        .recording
        .as_ref()
        .filter(|recording| recording.visible)
        .cloned();
    if let Some(recording) = recording {
        if let Some(target) = super::input::target_at_cursor() {
            super::input::begin_button(hwnd, target, recording.session_id);
        } else {
            super::input::begin(hwnd, recording.rect);
        }
    }
    update_recording_pointer_feedback();
}

fn finish_recording_interaction() {
    if super::input::active() {
        finish_recording_drag();
    } else if super::input::button_pressed() {
        match super::input::finish_button() {
            Some((super::input::RecordingTarget::Pause, session_id)) => {
                emit_event(ChildEvent::RecordingPauseToggle { session_id })
            }
            Some((super::input::RecordingTarget::Cancel, session_id)) => {
                emit_event(ChildEvent::RecordingCancel { session_id })
            }
            None => {}
        }
    }
    update_recording_pointer_feedback();
}

fn cancel_recording_interaction() {
    finish_recording_drag();
    super::input::cancel_button();
    update_recording_pointer_feedback();
}

fn update_recording_pointer_feedback() {
    let Some((hovered, active)) = super::input::feedback_change() else {
        return;
    };
    let hovered = match hovered {
        Some(super::input::RecordingTarget::Pause) => "pause",
        Some(super::input::RecordingTarget::Cancel) => "cancel",
        None => "",
    };
    execute_script(&format!(
        "window.setStatusRecordingPointer({hovered:?},{active});"
    ));
}

unsafe fn set_recording_cursor(
    _hwnd: HWND,
    _message: u32,
    _wparam: WPARAM,
    _lparam: LPARAM,
) -> LRESULT {
    let resource = if super::input::target_at_cursor().is_some() {
        IDC_HAND
    } else {
        IDC_ARROW
    };
    unsafe { SetCursor(Some(LoadCursorW(None, resource).unwrap_or_default())) };
    LRESULT(1)
}
