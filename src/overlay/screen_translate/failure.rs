//! Every Screen Translate failure the user sees: one badge in the UI
//! language that names the real cause. Raw error chains stay in the log.
//!
//! ```text
//!  step tag (Stage) on the error ──────────────┐
//!  provider / local cause (user_failure) ──────┼─► Notice { title, hint, style } ─► badge
//!  partial result (n of total + main cause) ───┘
//! ```

use std::collections::HashSet;
use std::sync::Mutex;

use crate::gui::locale::LocaleText;
use crate::overlay::auto_copy_badge::NotificationType;
use crate::user_failure::{self, FailureKind, UserFailure};

/// The step a Screen Translate job failed in, attached to the error as
/// context so the badge names the step instead of quoting internal text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stage {
    Capture,
    ReaderStart,
    Reading,
    /// A part failed to download or install; carries its localized name.
    ComponentDownload(&'static str),
    NoModel,
    LayoutChanged,
    SavedDisplayMissing,
    SelectionBusy,
    EditorClosed,
    Display,
}

impl std::fmt::Display for Stage {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let step = match self {
            Self::Capture => "screen capture failed",
            Self::ReaderStart => "text reader could not start",
            Self::Reading => "text reading failed",
            Self::ComponentDownload(name) => return write!(formatter, "{name} install failed"),
            Self::NoModel => "no text translation model is available",
            Self::LayoutChanged => "display layout changed",
            Self::SavedDisplayMissing => "saved display is unavailable",
            Self::SelectionBusy => "another screen selection is active",
            Self::EditorClosed => "region editor closed unexpectedly",
            Self::Display => "translation overlay failed",
        };
        formatter.write_str(step)
    }
}

impl std::error::Error for Stage {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Notice {
    pub title: String,
    pub hint: String,
    pub style: NotificationType,
}

impl Notice {
    fn error((title, hint): (String, String)) -> Self {
        Self {
            title,
            hint,
            style: NotificationType::Error,
        }
    }
}

/// The badge for a failed job or step.
pub(crate) fn notice(error: &anyhow::Error, lang: &str) -> Notice {
    let text = LocaleText::get(lang);
    let words = &text.screen_translate;
    let pair = |(title, hint): (&str, &str)| (title.to_string(), hint.to_string());
    let failure = UserFailure::from_error(error);
    let worded = match user_failure::typed_cause::<Stage>(error).copied() {
        Some(Stage::Capture) => pair(words.screen_translate_capture_failed),
        Some(Stage::ReaderStart) => pair(words.screen_translate_reader_failed),
        Some(Stage::Reading) => pair(words.screen_translate_reading_failed),
        Some(Stage::ComponentDownload(name)) => failure.component_text(name, lang),
        Some(Stage::NoModel) => pair(words.screen_translate_no_model),
        Some(Stage::LayoutChanged) => pair(words.screen_translate_layout_changed),
        Some(Stage::SavedDisplayMissing) => pair(words.screen_translate_display_missing),
        Some(Stage::SelectionBusy) => {
            return Notice {
                style: NotificationType::Info,
                ..Notice::error(pair(words.screen_translate_selection_busy))
            };
        }
        Some(Stage::EditorClosed) => pair(words.screen_translate_editor_closed),
        Some(Stage::Display) => pair(words.screen_translate_display_failed),
        // An internal cause is titled by what failed; its text stays in the log.
        None if failure.kind == FailureKind::Other => (
            words.screen_translate_error.to_string(),
            text.failure.other_hint.to_string(),
        ),
        None => failure.text(lang, None),
    };
    Notice::error(worded)
}

/// The badge after a run that left `untranslated` of `total` text parts in
/// their original text. Nothing translated is a failure; part of it is a
/// notice. `cause` is the main reason the models gave, when one is known.
pub(crate) fn partial_notice(
    untranslated: usize,
    total: usize,
    cause: Option<&UserFailure>,
    lang: &str,
) -> Notice {
    let words = LocaleText::get(lang).screen_translate;
    let cause = cause.filter(|cause| cause.kind != FailureKind::Other);
    if untranslated >= total {
        return Notice::error(cause.map_or_else(
            || {
                (
                    words.screen_translate_error.to_string(),
                    LocaleText::get(lang).failure.other_hint.to_string(),
                )
            },
            |cause| cause.text(lang, None),
        ));
    }
    let (title, hint) = words.screen_translate_partial_fmt;
    Notice {
        title: title
            .replace("{n}", &untranslated.to_string())
            .replace("{total}", &total.to_string()),
        hint: cause.map_or_else(|| hint.to_string(), |cause| cause.sentence(lang, None)),
        style: NotificationType::Info,
    }
}

pub(crate) fn show(notice: &Notice) {
    crate::overlay::auto_copy_badge::show_detailed_notification(
        &notice.title,
        &notice.hint,
        notice.style,
    );
}

/// Log the whole chain, then show its badge.
pub(crate) fn notify(error: &anyhow::Error) {
    crate::log_info!("[Screen Translate] failure: {error:#}");
    show(&notice(error, &user_failure::ui_language()));
}

/// A long-running session repeats the same failure on every batch; the user
/// is told once per cause.
#[derive(Default)]
pub(crate) struct OncePerCause(Mutex<HashSet<FailureKind>>);

impl OncePerCause {
    pub(crate) fn first(&self, kind: FailureKind) -> bool {
        self.0
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .insert(kind)
    }
}

#[cfg(test)]
#[path = "failure_tests.rs"]
mod tests;
