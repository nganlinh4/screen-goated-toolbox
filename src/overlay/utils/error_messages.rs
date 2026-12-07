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

/// An outcome that is not a provider failure but still ends the step, in
/// its own words: a QR scan that found no code.
pub(crate) fn outcome_message(error: &anyhow::Error, lang: &str) -> Option<String> {
    crate::user_failure::typed_cause::<crate::api::QrNotFound>(error)
        .map(|_| LocaleText::get(lang).overlay.qr_not_found.to_string())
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
