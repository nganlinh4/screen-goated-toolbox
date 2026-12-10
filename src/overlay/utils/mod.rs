pub(crate) mod bounded_cache;
mod clipboard;
mod error_messages;
mod input;
pub(crate) mod mouse_buttons;
pub(crate) mod paste_diagnostics;
mod paste_notice;
mod script_json;
mod streaming_paste;

pub(crate) use clipboard::{
    copy_image_with_sequence, copy_private_text_with_sequence, copy_text_with_sequence,
};
pub use clipboard::{copy_to_clipboard, get_clipboard_image_bytes, try_copy_image_to_clipboard};
pub(crate) use error_messages::{failure_message, outcome_message, retry_message};
pub use input::{force_focus_and_paste, get_target_window_for_paste};
pub use script_json::inline_script_json;
pub(crate) use streaming_paste::StreamingAutoPaste;

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Shared overlay accent colors used by the realtime/translation WebView overlays.
/// Orange glow for translation windows.
pub const GLOW_TRANSLATION: &str = "#ff9633";
/// Cyan glow for transcription windows.
pub const GLOW_TRANSCRIPTION: &str = "#00c8ff";
/// MD3 primary accent (purple) as raw RGB components, used across egui + WebView surfaces.
pub const ACCENT_PRIMARY_RGB: (u8, u8, u8) = (93u8, 95u8, 239u8);

/// Returns the glow accent color for a realtime overlay window.
/// Translation windows glow orange; transcription windows glow cyan.
pub fn glow_color(is_translation: bool) -> &'static str {
    if is_translation {
        GLOW_TRANSLATION
    } else {
        GLOW_TRANSCRIPTION
    }
}

/// Escape a string for safe insertion as HTML text content / attribute values.
///
/// Escapes `&`, `<`, `>`, `"`, and `'`. Escaping the single quote is a safe
/// superset that keeps the output valid whether it lands inside a double- or
/// single-quoted attribute.
pub fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

/// Escape a string for safe insertion inside a double-quoted JavaScript string
/// literal (e.g. `"..."`).
///
/// Escapes the backslash, double quote, newline (as `\n`) and strips carriage
/// returns. Does not escape single quotes (they are safe inside `"..."`).
pub fn escape_js_double_quoted(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
        .replace('\r', "")
}

/// A complete, quoted JavaScript string literal for `text`, with every quote,
/// backslash, control character and line separator escaped.
pub fn js_string_literal(text: &str) -> String {
    serde_json::to_string(text)
        .unwrap_or_else(|_| "\"\"".to_owned())
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029")
}

/// Initiate a native window drag from a WebView/IPC handler.
///
/// Releases any active mouse capture, then synchronously posts a non-client
/// left-button-down on the caption so Windows takes over the move loop.
pub fn begin_window_drag(hwnd: HWND) {
    unsafe {
        let _ = ReleaseCapture();
        let _ = SendMessageW(
            hwnd,
            WM_NCLBUTTONDOWN,
            Some(WPARAM(HTCAPTION as usize)),
            Some(LPARAM(0)),
        );
    }
}

/// Checks if there's a text input element focused using UI Automation.
/// This works for modern apps (Chrome, VS Code, Electron) unlike the legacy caret API.
/// Returns true if a text input is focused, false otherwise.
pub fn is_text_input_focused() -> bool {
    unsafe {
        // Try UI Automation first (works for modern apps)
        // We use a pattern-based approach which is robust for Chrome/Electron/VSCode
        if let Ok(uia) =
            CoCreateInstance::<_, IUIAutomation>(&CUIAutomation, None, CLSCTX_INPROC_SERVER)
            && let Ok(focused) = uia.GetFocusedElement()
        {
            // Check for ValuePattern (simpler text inputs)
            // UIA_ValuePatternId = 10002
            if focused.GetCurrentPattern(UIA_ValuePatternId).is_ok() {
                return true;
            }

            // Check for TextPattern (rich text editors)
            // UIA_TextPatternId = 10014
            if focused.GetCurrentPattern(UIA_TextPatternId).is_ok() {
                return true;
            }
        }

        // Fallback: Check legacy Win32 caret (for traditional Win32 apps like Notepad)
        let hwnd_foreground = GetForegroundWindow();
        if !hwnd_foreground.is_invalid() {
            let thread_id = GetWindowThreadProcessId(hwnd_foreground, None);
            if thread_id != 0 {
                let mut gui_info = GUITHREADINFO {
                    cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
                    ..Default::default()
                };

                if GetGUIThreadInfo(thread_id, &mut gui_info).is_ok() {
                    let has_caret = !gui_info.hwndCaret.is_invalid();
                    let blinking = (gui_info.flags & GUI_CARETBLINKING).0 != 0;

                    if has_caret || blinking {
                        return true;
                    }
                }
            }
        }

        false
    }
}

pub fn to_wstring(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn get_context_quote(text: &str) -> String {
    let words: Vec<&str> = text.split_whitespace().collect();
    let len = words.len();
    if len > 50 {
        format!("\"... {}\"", words[len - 50..].join(" "))
    } else {
        format!("\"... {}\"", words.join(" "))
    }
}
