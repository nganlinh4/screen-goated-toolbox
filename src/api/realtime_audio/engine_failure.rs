//! What the user is told when a realtime engine run fails: one classified
//! badge for the final cause, one notice while the audio device is reopened,
//! and the device's own cause when it never comes back.

use std::fmt;

use crate::gui::locale::LocaleText;
use crate::overlay::auto_copy_badge::{NotificationType, show_detailed_notification};
use crate::user_failure::{self, FailureKind, UserFailure};

/// The app selector closed without a choice, so per-app capture never started.
#[derive(Debug)]
pub(crate) struct NoAppSelected;

impl fmt::Display for NoAppSelected {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("no app was selected for audio capture")
    }
}

impl std::error::Error for NoAppSelected {}

/// Which capture an engine run was using.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CaptureSource {
    Microphone,
    DeviceOutput,
    SelectedApp,
}

impl CaptureSource {
    pub(super) fn of(audio_source: &str, app_capture: bool) -> Self {
        match (audio_source, app_capture) {
            ("device", true) => Self::SelectedApp,
            ("device", false) => Self::DeviceOutput,
            _ => Self::Microphone,
        }
    }
}

/// Notifies the user that no capturable application window was selected.
pub(crate) fn notify_no_app_selected() {
    let language = user_failure::ui_language();
    let text = LocaleText::get(&language);
    show_detailed_notification(
        text.realtime.realtime_no_app_selected,
        text.realtime.realtime_no_app_selected_hint,
        NotificationType::Error,
    );
}

/// Shows the final cause of an engine run once. The caller filters out user
/// stops and restarts.
pub(super) fn report_engine_failure(error: &anyhow::Error) {
    crate::log_info!("[Realtime] engine failure: {error:#}");
    if user_failure::typed_cause::<NoAppSelected>(error).is_some() {
        notify_no_app_selected();
        return;
    }
    let language = user_failure::ui_language();
    let text = LocaleText::get(&language);
    user_failure::notify_error(error, Some(text.live_translate.live_translate_title));
}

/// Shown when a device loss starts a reconnect streak.
pub(super) fn notify_device_reconnecting() {
    let language = user_failure::ui_language();
    show_detailed_notification(
        LocaleText::get(&language)
            .realtime
            .realtime_device_reconnecting,
        "",
        NotificationType::Info,
    );
}

/// The final cause once device reconnects are spent.
pub(super) fn report_device_lost(source: CaptureSource, run_error: Option<&anyhow::Error>) {
    let language = user_failure::ui_language();
    let text = LocaleText::get(&language);
    let failure = match device_failure(source, run_error) {
        Some(failure) => failure,
        None => {
            show_detailed_notification(
                text.realtime.realtime_selected_app_closed,
                text.realtime.realtime_selected_app_closed_hint,
                NotificationType::Error,
            );
            return;
        }
    };
    user_failure::notify(&failure, Some(text.live_translate.live_translate_title));
}

/// The run's own device failure when it had one, else what losing the source
/// means. `None` stands for the selected app, which has its own wording.
fn device_failure(source: CaptureSource, run_error: Option<&anyhow::Error>) -> Option<UserFailure> {
    let (kind, detail) = match source {
        CaptureSource::SelectedApp => return None,
        CaptureSource::Microphone => (FailureKind::MicrophoneUnavailable, "the microphone stopped"),
        CaptureSource::DeviceOutput => (
            FailureKind::AudioOutputUnavailable,
            "the output device stopped",
        ),
    };
    let own = run_error
        .map(UserFailure::from_error)
        .filter(|failure| failure.kind == kind);
    Some(own.unwrap_or_else(|| UserFailure::from_error(&user_failure::local(kind, detail))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_loss_names_the_lost_source() {
        assert_eq!(
            CaptureSource::of("device", true),
            CaptureSource::SelectedApp
        );
        assert_eq!(device_failure(CaptureSource::SelectedApp, None), None);
        let microphone = device_failure(CaptureSource::Microphone, None).unwrap();
        assert_eq!(microphone.kind, FailureKind::MicrophoneUnavailable);
        let output = device_failure(CaptureSource::DeviceOutput, None).unwrap();
        assert_eq!(output.kind, FailureKind::AudioOutputUnavailable);
        let own = user_failure::local(
            FailureKind::MicrophoneUnavailable,
            "no default input device",
        );
        assert_eq!(
            device_failure(CaptureSource::Microphone, Some(&own))
                .unwrap()
                .detail,
            "no default input device"
        );
    }

    #[test]
    fn no_app_selection_is_recognized_through_context() {
        let error = anyhow::Error::new(NoAppSelected).context("start capture");
        assert!(user_failure::typed_cause::<NoAppSelected>(&error).is_some());
        for language in ["en", "ko", "vi"] {
            let realtime = LocaleText::get(language).realtime;
            for text in [
                realtime.realtime_no_app_selected,
                realtime.realtime_no_app_selected_hint,
                realtime.realtime_selected_app_closed,
                realtime.realtime_selected_app_closed_hint,
                realtime.realtime_device_reconnecting,
            ] {
                assert!(!text.trim().is_empty(), "{language}");
            }
        }
    }
}
