//! Input simulation: paste (Ctrl+V) and type text to target windows.

use super::{is_text_input_focused, paste_diagnostics, paste_notice};
use windows::Win32::Foundation::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Returns the foreground window to attempt paste on.
/// We don't filter by caret here anymore, deferring the check to force_focus_and_paste
/// where we use more robust UI Automation.
pub fn get_target_window_for_paste() -> Option<HWND> {
    unsafe {
        let hwnd_foreground = GetForegroundWindow();
        if hwnd_foreground.is_invalid() {
            return None;
        }
        Some(hwnd_foreground)
    }
}

pub fn force_focus_and_paste(
    hwnd_target: HWND,
    diagnostic_id: u64,
    clipboard_sequence: u32,
    published_text: Option<&str>,
    cancel_token: &crate::overlay::result::ChainCancelToken,
) {
    if cancel_token.is_cancelled() {
        return;
    }
    unsafe {
        paste_diagnostics::focus(diagnostic_id, "before_focus", Some(hwnd_target));
        let target_ready = is_ready_for_keys(hwnd_target);
        // Serialize the focus effect with cancellation, but never hold the
        // admission lock while waiting for focus to settle.
        let focused = cancel_token.run_if_active(|| {
        if target_ready {
            true
        } else if IsWindow(Some(hwnd_target)).as_bool() {
            let cur_thread = GetCurrentThreadId();
            let target_thread = GetWindowThreadProcessId(hwnd_target, None);

            if cur_thread != target_thread {
                let attachment =
                    crate::overlay::shell_policy::ThreadInputAttachment::attach(target_thread);
                let attached = attachment.is_attached();
                let foreground_set = SetForegroundWindow(hwnd_target).as_bool();
                // Important: Bring window to top so it receives input
                let brought_to_top = BringWindowToTop(hwnd_target).is_ok();
                // SetForegroundWindow restores the window's own focused
                // child (Scintilla, a terminal pane, a browser field).
                // Forcing focus onto the frame would take it off that field.
                let previous_focus =
                    (!focus_is_within(hwnd_target)).then(|| SetFocus(Some(hwnd_target)));
                let detached = attachment.detach();
                if paste_diagnostics::enabled() {
                    crate::log_info!(
                        "[AutoPasteBatch] id={diagnostic_id} stage=focus_calls attached={attached} foreground_set={foreground_set} brought_to_top={brought_to_top} previous_focus={previous_focus:?} detached={detached}"
                    );
                }
            } else {
                let foreground_set = SetForegroundWindow(hwnd_target).as_bool();
                if paste_diagnostics::enabled() {
                    crate::log_info!(
                        "[AutoPasteBatch] id={diagnostic_id} stage=focus_calls same_thread=true foreground_set={foreground_set}"
                    );
                }
            }
            true
        } else {
            paste_diagnostics::focus(diagnostic_id, "invalid_target", Some(hwnd_target));
            false
        }
        });
        match focused {
            Some(true) => {}
            // The window closed while the result was being prepared.
            Some(false) => return paste_notice::window_closed(),
            // Cancelled: the user stopped this paste.
            None => return,
        }

        // 2. An app that just came to the front still has to restore its text field
        if !target_ready {
            std::thread::sleep(std::time::Duration::from_millis(350));
        }
        paste_diagnostics::focus(diagnostic_id, "after_focus", Some(hwnd_target));

        // 2.5 Hint if no writable area detected (but never block — detection can miss valid targets)
        let text_input_focused = is_text_input_focused();
        if paste_diagnostics::enabled() {
            crate::log_info!(
                "[AutoPasteBatch] id={diagnostic_id} stage=caret_probe detected={text_input_focused}"
            );
        }
        if !text_input_focused {
            paste_notice::no_text_box();
            // Don't return — proceed with paste anyway since detection can be wrong
        }

        if cancel_token.is_cancelled() {
            return;
        }

        // 3. CLEANUP MODIFIERS SMARTLY
        // Only send KeyUp if the key is actually physically pressed to avoid side effects
        let Some(released_modifiers) = cancel_token.run_if_active(|| {
            let mut released_modifiers = 0;
            let mut release_if_pressed = |vk: u16| {
                let state = GetAsyncKeyState(vk as i32);
                if (state as u16 & 0x8000) != 0 {
                    let input = INPUT {
                        r#type: INPUT_KEYBOARD,
                        Anonymous: INPUT_0 {
                            ki: KEYBDINPUT {
                                wVk: VIRTUAL_KEY(vk),
                                dwFlags: KEYEVENTF_KEYUP,
                                ..Default::default()
                            },
                        },
                    };
                    released_modifiers += SendInput(&[input], std::mem::size_of::<INPUT>() as i32);
                }
            };

            release_if_pressed(VK_MENU.0); // Alt
            release_if_pressed(VK_SHIFT.0); // Shift
            release_if_pressed(VK_LWIN.0); // Win Left
            release_if_pressed(VK_RWIN.0); // Win Right
            release_if_pressed(VK_CONTROL.0); // Ctrl
            released_modifiers
        }) else {
            return;
        };

        if released_modifiers > 0 {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        paste_diagnostics::focus(diagnostic_id, "before_keys", Some(hwnd_target));

        let (current_sequence, still_published) =
            clipboard_still_published(clipboard_sequence, published_text);
        let target_is_foreground = hwnd_target == GetForegroundWindow();
        if !paste_target_is_current(clipboard_sequence, still_published, target_is_foreground) {
            crate::log_info!(
                "[AutoPasteBatch] id={diagnostic_id} stage=stale_before_keys expected_seq={clipboard_sequence} current_seq={current_sequence} still_published={still_published} target_is_foreground={target_is_foreground}"
            );
            // A replaced clipboard means the user moved on; a window Windows
            // kept in the background leaves the result unpasted.
            if still_published && !target_is_foreground && !cancel_token.is_cancelled() {
                paste_notice::window_not_in_front();
            }
            return;
        }

        // 4. Admit the Ctrl+V sequence only if the chain is still active.
        let _ = cancel_token.run_if_active(|| {
        let send_input_event = |vk: u16, flags: KEYBD_EVENT_FLAGS| {
            let input = INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VIRTUAL_KEY(vk),
                        dwFlags: flags,
                        time: 0,
                        dwExtraInfo: 0,
                        wScan: 0,
                    },
                },
            };
            SendInput(&[input], std::mem::size_of::<INPUT>() as i32)
        };

        // Ctrl Down
        let ctrl_down = send_input_event(VK_CONTROL.0, KEYBD_EVENT_FLAGS(0));
        std::thread::sleep(std::time::Duration::from_millis(50));

        if !paste_target_is_current(
            clipboard_sequence,
            clipboard_still_published(clipboard_sequence, published_text).1,
            hwnd_target == GetForegroundWindow(),
        ) {
            let _ = send_input_event(VK_CONTROL.0, KEYEVENTF_KEYUP);
            crate::log_info!("[AutoPasteBatch] id={diagnostic_id} stage=stale_before_paste");
            return;
        }

        // V Down
        let v_down = send_input_event(VK_V.0, KEYBD_EVENT_FLAGS(0));
        std::thread::sleep(std::time::Duration::from_millis(50));

        // V Up
        let v_up = send_input_event(VK_V.0, KEYEVENTF_KEYUP);
        std::thread::sleep(std::time::Duration::from_millis(50));

        // Ctrl Up
        let ctrl_up = send_input_event(VK_CONTROL.0, KEYEVENTF_KEYUP);
        if paste_diagnostics::enabled() {
            crate::log_info!(
                "[AutoPasteBatch] id={diagnostic_id} stage=keys_sent released_modifiers={released_modifiers} ctrl_down={ctrl_down} v_down={v_down} v_up={v_up} ctrl_up={ctrl_up}"
            );
        }
        paste_diagnostics::focus(diagnostic_id, "after_keys", Some(hwnd_target));
        });
    }
}

fn paste_target_is_current(
    expected: u32,
    still_published: bool,
    target_is_foreground: bool,
) -> bool {
    expected != 0 && still_published && target_is_foreground
}

/// A clipboard manager or history service may re-publish the same text,
/// advancing the sequence; a paste is stale only once the clipboard no
/// longer holds what this job published.
fn clipboard_still_published(expected: u32, published_text: Option<&str>) -> (u32, bool) {
    let current = paste_diagnostics::clipboard_sequence();
    let still_published = current == expected
        || published_text
            .is_some_and(|text| super::clipboard::clipboard_text().as_deref() == Some(text));
    (current, still_published)
}

/// Whether keyboard focus (read while attached to the target's input queue)
/// is already on the target or one of its descendants.
unsafe fn focus_is_within(target: HWND) -> bool {
    is_within(target, unsafe { GetFocus() })
}

fn is_within(target: HWND, focus: HWND) -> bool {
    !focus.is_invalid() && (focus == target || unsafe { IsChild(target, focus) }.as_bool())
}

/// Whether the target is in front and already holds keyboard focus, so nothing has to change.
fn is_ready_for_keys(target: HWND) -> bool {
    let mut info = GUITHREADINFO {
        cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        GetForegroundWindow() == target
            && GetGUIThreadInfo(GetWindowThreadProcessId(target, None), &mut info).is_ok()
            && is_within(target, info.hwndFocus)
    }
}

#[cfg(test)]
mod tests {
    use super::paste_target_is_current;

    #[test]
    fn paste_requires_unchanged_clipboard_and_foreground() {
        assert!(paste_target_is_current(123, true, true));
        assert!(!paste_target_is_current(123, false, true));
        assert!(!paste_target_is_current(0, true, true));
        assert!(!paste_target_is_current(123, true, false));
    }
}
