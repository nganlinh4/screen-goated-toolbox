//! Every user-visible Computer Control failure goes through here, so each one
//! shows its real cause once, in the UI language, through the shared badge.
//!
//! ```text
//!  session error ──► classify (user_failure) ──► badge + red orb caption ──► last_failure (status API)
//!  part unavailable (mic, audio out, engine, orb, integrations, browser) ──► one badge per session
//!  uncertain action / rejected typed command ──► one badge
//! ```

use std::sync::Mutex;

use serde_json::{Value, json};

use crate::gui::locale::LocaleText;
use crate::overlay::auto_copy_badge::{NotificationType, enqueue_notification_with_duration};
use crate::user_failure::{self, FailureKind, UserFailure};

/// How long the orb keeps its red failure caption before it leaves.
pub(super) const ORB_FAILURE_HOLD: std::time::Duration = std::time::Duration::from_millis(1800);
/// A possible unconfirmed effect stays up long enough to be read and acted on.
const UNCERTAIN_ACTION_MS: u32 = 15_000;

/// Marks a session that ended because the downloaded engine could not start.
#[derive(Debug)]
pub(super) struct EngineUnavailable;

impl std::fmt::Display for EngineUnavailable {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Computer Control engine could not start")
    }
}

impl std::error::Error for EngineUnavailable {}

/// The last session failure, for the external status endpoint.
static LAST_FAILURE: Mutex<Option<Value>> = Mutex::new(None);

fn locale() -> LocaleText {
    if cfg!(test) {
        return LocaleText::get("en");
    }
    LocaleText::get(&user_failure::ui_language())
}

/// Unit tests exercise these paths without starting the badge renderer.
fn display(title: &str, hint: &str, kind: NotificationType, duration_ms: Option<u32>) {
    if !cfg!(test) {
        enqueue_notification_with_duration(title.to_string(), hint.to_string(), kind, duration_ms);
    }
}

fn display_failure(failure: &UserFailure, feature: &str, title: &str, hint: &str) {
    if !cfg!(test) {
        user_failure::notify_worded(failure, Some(feature), title, hint);
    }
}

/// Classify a failed session, show its badge, and remember it for status.
/// Returns the one-line title for the orb caption. An unclassified cause is
/// internal to the session, so the hint says what to do and the log says why.
pub(super) fn session_failed(error: &anyhow::Error, command_dropped: bool) -> String {
    let failure = UserFailure::from_error(error);
    let text = locale();
    let feature = text.shell.computer_control_title;
    let (mut title, hint) = failure.plain_text(text.locale_code, Some(feature));
    if user_failure::typed_cause::<EngineUnavailable>(error).is_some() {
        title = text.computer_control.engine_failed_title.to_string();
    }
    display_failure(&failure, feature, &title, &hint);
    remember(&failure, &title, &hint, command_dropped);
    title
}

fn remember(failure: &UserFailure, title: &str, hint: &str, command_dropped: bool) {
    let message = if hint.is_empty() {
        title.to_string()
    } else {
        format!("{title}. {hint}")
    };
    *LAST_FAILURE
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = Some(json!({
        "kind": failure.kind.code(),
        "message": message,
        "command_dropped": command_dropped,
    }));
}

pub(super) fn clear_last_failure() {
    LAST_FAILURE
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .take();
}

pub(super) fn last_failure() -> Option<Value> {
    LAST_FAILURE
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .clone()
}

/// A device or part the session can run without: the shared kind's words,
/// then what still works.
fn part_unavailable(kind: FailureKind, detail: String, still_works: &str) {
    let failure = UserFailure::from_error(&user_failure::local(kind, detail));
    let text = locale();
    let feature = text.shell.computer_control_title;
    let (title, hint) = failure.text(text.locale_code, Some(feature));
    display_failure(&failure, feature, &title, &format!("{hint} {still_works}"));
}

pub(super) fn microphone_unavailable(error: &anyhow::Error) {
    part_unavailable(
        FailureKind::MicrophoneUnavailable,
        format!("{error:#}"),
        locale().computer_control.microphone_typing_hint,
    );
}

pub(super) fn audio_output_unavailable() {
    part_unavailable(
        FailureKind::AudioOutputUnavailable,
        "no usable audio output device".to_string(),
        locale().computer_control.audio_text_only_hint,
    );
}

/// The orb could not be built: without it the session would run invisibly.
pub(super) fn orb_unavailable(error: &str) {
    let failure = UserFailure::from_error(&anyhow::anyhow!("{error}"));
    let text = locale();
    display_failure(
        &failure,
        text.shell.computer_control_title,
        text.computer_control.orb_unavailable_title,
        text.badge.install_webview2_hint,
    );
}

pub(super) fn integrations_failed(names: &[String]) {
    if names.is_empty() {
        return;
    }
    let (title, hint) = locale().computer_control.integrations_failed;
    display(
        title,
        &hint.replace("{names}", &names.join(", ")),
        NotificationType::Error,
        None,
    );
}

pub(super) fn browser_not_connected() {
    let (title, hint) = locale().computer_control.browser_not_connected;
    display(title, hint, NotificationType::Info, None);
}

pub(super) fn action_uncertain() {
    let (title, hint) = locale().computer_control.action_uncertain;
    display(
        title,
        hint,
        NotificationType::Error,
        Some(UNCERTAIN_ACTION_MS),
    );
}

pub(super) fn command_rejected(disposition: super::runtime::control::TextCommandDisposition) {
    use super::runtime::control::{MAXIMUM_TEXT_COMMAND_CHARS, TextCommandDisposition};
    let text = locale().computer_control;
    let (title, hint) = match disposition {
        TextCommandDisposition::Queued => return,
        TextCommandDisposition::Busy => (text.command_busy.0, text.command_busy.1.to_string()),
        TextCommandDisposition::Invalid => (
            text.command_too_long.0,
            text.command_too_long
                .1
                .replace("{limit}", &MAXIMUM_TEXT_COMMAND_CHARS.to_string()),
        ),
    };
    display(title, &hint, NotificationType::Info, None);
}

/// Shows its notice at most once per session.
#[derive(Default)]
pub(super) struct OnceNotice {
    shown: bool,
}

impl OnceNotice {
    pub(super) fn show(&mut self, notice: impl FnOnce()) {
        if !std::mem::replace(&mut self.shown, true) {
            notice();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn once_notice_shows_only_the_first_time() {
        let mut notice = OnceNotice::default();
        let mut shown = 0;
        for _ in 0..3 {
            notice.show(|| shown += 1);
        }
        assert_eq!(shown, 1);
    }

    #[test]
    fn unclassified_session_failures_never_quote_the_internal_cause() {
        clear_last_failure();
        let error = anyhow::anyhow!("action executor disconnected").context("session ended");
        let title = session_failed(&error, false);
        assert_eq!(title, "Computer Control failed");
        let message = last_failure().unwrap()["message"]
            .as_str()
            .unwrap()
            .to_string();
        assert!(!message.contains("executor"), "{message}");
        assert!(message.ends_with(LocaleText::get("en").failure.other_hint));
        clear_last_failure();
    }

    #[test]
    fn engine_failures_keep_their_classified_hint() {
        let error = anyhow::anyhow!("failed to lookup address information (os error 11001)")
            .context(EngineUnavailable);
        assert!(user_failure::typed_cause::<EngineUnavailable>(&error).is_some());
        let failure = UserFailure::from_error(&error);
        assert_eq!(failure.kind, FailureKind::Offline);
        assert_eq!(
            failure.text("en", Some("Computer Control")).1,
            "Check your internet connection."
        );
    }
}
