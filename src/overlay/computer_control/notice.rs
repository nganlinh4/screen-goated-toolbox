//! Problems the user has to know about, in their language, on the app's badge.

use crate::gui::locale::{ComputerControlLocaleText, LocaleText};
use crate::overlay::auto_copy_badge::{NotificationType, enqueue_notification_with_duration};
use crate::user_failure::{self, FailureKind, UserFailure};

fn locale() -> LocaleText {
    if cfg!(test) {
        return LocaleText::get("en");
    }
    LocaleText::get(&user_failure::ui_language())
}

/// The feature's own words in the user's language.
pub(super) fn words() -> ComputerControlLocaleText {
    locale().computer_control
}

/// Unit tests come through here without starting the badge.
fn display(failure: &UserFailure, title: &str, hint: &str) {
    if !cfg!(test) {
        let feature = locale().shell.computer_control_title;
        user_failure::notify_worded(failure, Some(feature), title, hint);
    }
}

pub(super) fn session_failed(error: &anyhow::Error) {
    let failure = UserFailure::from_error(error);
    let text = locale();
    let feature = text.shell.computer_control_title;
    let (title, hint) = failure.plain_text(text.locale_code, Some(feature));
    display(&failure, &title, &hint);
}

/// Something the session can go on without: what is missing, then what still
/// works.
fn part_unavailable(kind: FailureKind, detail: String, still_works: &str) {
    let failure = UserFailure::from_error(&user_failure::local(kind, detail));
    let text = locale();
    let feature = text.shell.computer_control_title;
    let (title, hint) = failure.text(text.locale_code, Some(feature));
    display(&failure, &title, &format!("{hint} {still_works}"));
}

pub(super) fn microphone_unavailable(error: &anyhow::Error) {
    part_unavailable(
        FailureKind::MicrophoneUnavailable,
        format!("{error:#}"),
        words().microphone_typing_hint,
    );
}

pub(super) fn audio_output_unavailable() {
    part_unavailable(
        FailureKind::AudioOutputUnavailable,
        "no usable audio output device".to_string(),
        words().audio_text_only_hint,
    );
}

/// Without the orb a session would run invisibly.
pub(super) fn orb_unavailable(error: &str) {
    let failure = UserFailure::from_error(&anyhow::anyhow!("{error}"));
    let hint = locale().badge.install_webview2_hint;
    display(&failure, words().orb_unavailable_title, hint);
}

pub(super) fn command_too_long(limit: usize) {
    let (title, hint) = words().command_too_long;
    let hint = hint.replace("{limit}", &limit.to_string());
    if !cfg!(test) {
        enqueue_notification_with_duration(title.to_string(), hint, NotificationType::Error, None);
    }
}
