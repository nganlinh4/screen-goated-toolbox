//! Preset-flow wording for failures. The kind comes from the shared
//! [`crate::user_failure`] classifier; retry decisions from
//! [`crate::retry_model_chain::ChainFailure`].

use crate::gui::locale::LocaleText;
use crate::user_failure::{FailureKind, UserFailure};

/// The text a result window shows for a failure. A key problem keeps the
/// shared credential headline (Android shows the same words); everything
/// else is the headline and what to do.
pub(crate) fn failure_message(failure: &UserFailure, lang: &str, feature: Option<&str>) -> String {
    match failure.kind {
        FailureKind::MissingKey | FailureKind::InvalidKey => failure.text(lang, feature).0,
        _ => failure.sentence(lang, feature),
    }
}

/// An outcome that is not a provider failure but still ends the step, in its
/// own words: a QR scan that found no code, a picture without text, a recording
/// without speech, or the reader on this PC that could not do its part.
pub(crate) fn outcome_message(error: &anyhow::Error, lang: &str) -> Option<String> {
    use crate::overlay::screen_translate::{NoTextFound, failure};
    use crate::user_failure::{join_sentence, typed_cause};
    let overlay = LocaleText::get(lang).overlay;
    if typed_cause::<crate::api::QrNotFound>(error).is_some() {
        Some(overlay.qr_not_found.to_string())
    } else if typed_cause::<crate::api::audio::NoSpeech>(error).is_some() {
        Some(overlay.no_speech_heard.to_string())
    } else if typed_cause::<NoTextFound>(error).is_some() {
        Some(overlay.text_not_found.to_string())
    } else if typed_cause::<failure::Stage>(error).is_some() {
        let notice = failure::notice(error, lang);
        Some(join_sentence(&notice.title, &notice.hint))
    } else {
        None
    }
}

/// The label shown while a chain step falls back to another model, naming
/// why the previous one failed.
pub(crate) fn retry_message(lang: &str, failure: &UserFailure, next_model: &str) -> String {
    LocaleText::get(lang)
        .overlay
        .chain_retrying
        .replace("{reason}", &failure.headline(lang))
        .replace("{model}", next_model)
}

#[cfg(test)]
mod tests;
