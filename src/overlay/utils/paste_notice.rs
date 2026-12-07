//! What the user is told when an auto-paste may not have landed. Every
//! notice is localized and says what to do; none blocks the paste itself.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::gui::locale::{LocaleText, OverlayLocaleText};
use crate::overlay::auto_copy_badge::{NotificationType, show_detailed_notification};

/// When the last "no text box" notice was shown (millis since the epoch).
static LAST_NO_TEXT_BOX_MS: AtomicU64 = AtomicU64::new(0);
/// Streaming typing pastes often; the notice shows at most this often.
const NO_TEXT_BOX_COOLDOWN_MS: u64 = 5000;

fn overlay_text() -> OverlayLocaleText {
    LocaleText::get(&crate::user_failure::ui_language()).overlay
}

/// No text box was detected, but the paste goes ahead because detection can
/// miss real fields; a gentle hint, not an error.
pub(super) fn no_text_box() {
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let last_ms = LAST_NO_TEXT_BOX_MS.load(Ordering::Relaxed);
    if !cooldown_elapsed(now_ms, last_ms) {
        return;
    }
    LAST_NO_TEXT_BOX_MS.store(now_ms, Ordering::Relaxed);
    let text = overlay_text();
    show_detailed_notification(
        text.paste_no_text_box,
        text.paste_no_text_box_hint,
        NotificationType::Info,
    );
}

/// The paste was abandoned because its window closed before it could run.
pub(super) fn window_closed() {
    let text = overlay_text();
    show_detailed_notification(
        text.paste_window_closed,
        text.paste_on_clipboard_hint,
        NotificationType::Error,
    );
}

/// The paste was abandoned because Windows did not bring its window to the
/// front, so Ctrl+V would have gone elsewhere.
pub(super) fn window_not_in_front() {
    let text = overlay_text();
    show_detailed_notification(
        text.paste_window_not_in_front,
        text.paste_on_clipboard_hint,
        NotificationType::Error,
    );
}

fn cooldown_elapsed(now_ms: u64, last_ms: u64) -> bool {
    now_ms.saturating_sub(last_ms) >= NO_TEXT_BOX_COOLDOWN_MS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_text_box_notice_is_rate_limited() {
        assert!(cooldown_elapsed(10_000, 0));
        assert!(!cooldown_elapsed(
            10_000 + NO_TEXT_BOX_COOLDOWN_MS - 1,
            10_000
        ));
        assert!(cooldown_elapsed(10_000 + NO_TEXT_BOX_COOLDOWN_MS, 10_000));
    }

    #[test]
    fn paste_notices_say_what_to_do_in_every_language() {
        for code in ["en", "ko", "vi"] {
            let text = LocaleText::get(code).overlay;
            for hint in [text.paste_no_text_box_hint, text.paste_on_clipboard_hint] {
                assert!(hint.contains("Ctrl+V"), "{code}: {hint}");
            }
        }
    }
}
