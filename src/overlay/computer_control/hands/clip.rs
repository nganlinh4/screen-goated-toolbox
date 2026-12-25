//! Direct system clipboard read and write tool.

use std::time::Duration;

use serde_json::{Value, json};
use windows::Win32::Foundation::{HANDLE, HGLOBAL, HWND};
use windows::Win32::System::DataExchange::GetClipboardData;

use crate::overlay::computer_control::trace;
use crate::overlay::utils::clipboard::copy_to_clipboard;
use crate::win_raii::{ClipboardGuard, GlobalLockGuard};

const CF_UNICODETEXT: u32 = 13;
const MAX_READ_CHARS: usize = 12_000;
const MAX_WRITE_CHARS: usize = 200_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::overlay::computer_control) enum Request {
    Read,
    Write(String),
}

pub(in crate::overlay::computer_control) fn parse(args: &Value) -> Result<Request, String> {
    match args["action"].as_str() {
        Some("read") => Ok(Request::Read),
        Some("write") => {
            let text = args
                .get("text")
                .and_then(Value::as_str)
                .ok_or_else(|| "clipboard write requires text".to_string())?;
            if text.chars().count() > MAX_WRITE_CHARS {
                return Err(format!("text exceeds {MAX_WRITE_CHARS} characters"));
            }
            Ok(Request::Write(text.to_string()))
        }
        _ => Err("clipboard requires action read or write".into()),
    }
}

pub(super) fn execute(request: &Request) -> Value {
    match request {
        Request::Read => match read_text() {
            Ok(text) => {
                let total_chars = text.chars().count();
                let (shown, truncated) = match text.char_indices().nth(MAX_READ_CHARS) {
                    Some((end, _)) => (text[..end].to_string(), true),
                    None => (text, false),
                };
                trace::event!("event=clipboard action=read chars={total_chars}");
                json!({
                    "status": "done",
                    "text": shown,
                    "chars": total_chars,
                    "truncated": truncated,
                })
            }
            Err(problem) => {
                trace::event!("event=clipboard action=read status=problem");
                json!({ "status": "problem", "problem": problem })
            }
        },
        Request::Write(text) => {
            if copy_to_clipboard(text, HWND::default()) {
                trace::event!(
                    "event=clipboard action=write chars={}",
                    text.chars().count()
                );
                json!({
                    "status": "done",
                    "chars": text.chars().count(),
                })
            } else {
                trace::event!("event=clipboard action=write status=problem");
                json!({
                    "status": "problem",
                    "problem": "Windows clipboard is busy; could not write text",
                })
            }
        }
    }
}

fn read_text() -> Result<String, String> {
    let Some(_guard) = ClipboardGuard::open_with_retry(None, 5, Duration::from_millis(10)) else {
        return Err("Windows clipboard is busy; could not read text".into());
    };
    let handle: HANDLE = unsafe { GetClipboardData(CF_UNICODETEXT) }
        .map_err(|_| "clipboard does not currently contain text".to_string())?;
    let Some(lock) = (unsafe { GlobalLockGuard::lock(HGLOBAL(handle.0)) }) else {
        return Err("could not lock clipboard text buffer".into());
    };
    let ptr = lock.as_ptr().cast::<u16>();
    let mut len = 0_usize;
    unsafe {
        while *ptr.add(len) != 0 && len < MAX_WRITE_CHARS {
            len += 1;
        }
        let slice = std::slice::from_raw_parts(ptr, len);
        Ok(String::from_utf16_lossy(slice))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_validates_clipboard_actions() {
        assert_eq!(parse(&json!({"action": "read"})).unwrap(), Request::Read);
        assert_eq!(
            parse(&json!({"action": "write", "text": "hello"})).unwrap(),
            Request::Write("hello".to_string())
        );
        assert!(parse(&json!({"action": "write"})).is_err());
        assert!(parse(&json!({"action": "clear"})).is_err());
    }
}
