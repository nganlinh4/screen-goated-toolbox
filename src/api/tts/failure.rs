//! Text-to-speech failures in the user's words, shared by the player's badges
//! and the TTS Playground's status line.

use super::types::TtsFailure;
use crate::user_failure::{UserFailure, typed_cause};

/// The failure as the user should hear about it: attributed to the TTS
/// provider that failed, with the worker's kind where it knows better than
/// the error text.
pub(crate) fn classify(error: &anyhow::Error) -> UserFailure {
    let Some(tts) = typed_cause::<TtsFailure>(error) else {
        return UserFailure::from_error(error);
    };
    // The cause alone: the wrapper's "… text-to-speech failed" repeats the title.
    let mut failure = UserFailure::from_error(&tts.error).at(tts.provider, None);
    if let Some(kind) = tts.kind {
        failure.kind = kind;
    }
    failure
}

/// "Text-to-speech" in the UI language, naming the feature in a badge.
pub(crate) fn feature(lang: &str) -> &'static str {
    crate::gui::locale::LocaleText::get(lang)
        .failure
        .feature_text_to_speech
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::tts::types::{EDGE_PROVIDER, GOOGLE_TRANSLATE_PROVIDER};
    use crate::user_failure::FailureKind;

    #[test]
    fn worker_kind_and_provider_name_the_cause() {
        let edge = anyhow::Error::new(
            TtsFailure::new(EDGE_PROVIDER, anyhow::anyhow!("Edge connection closed"))
                .with_kind(FailureKind::ProviderOutage),
        );
        let failure = classify(&edge);
        assert_eq!(failure.kind, FailureKind::ProviderOutage);
        assert_eq!(
            failure.text("en", Some(feature("en"))).0,
            "Microsoft Edge is having problems"
        );
    }

    #[test]
    fn typed_causes_inside_a_tts_failure_still_classify() {
        let offline = anyhow::Error::new(TtsFailure::new(
            GOOGLE_TRANSLATE_PROVIDER,
            anyhow::anyhow!("failed to lookup address information (os error 11001)"),
        ));
        let failure = classify(&offline);
        assert_eq!(failure.kind, FailureKind::Offline);
        assert_eq!(failure.text("en", None).0, "Can't reach Google Translate");

        let missing_key = anyhow::Error::new(TtsFailure::new(
            crate::api::tts::types::GEMINI_PROVIDER,
            anyhow::anyhow!(crate::api::gemini_live::setup_failure::NO_API_KEY),
        ));
        assert_eq!(classify(&missing_key).kind, FailureKind::MissingKey);
    }

    #[test]
    fn unknown_causes_name_the_feature() {
        let other = anyhow::Error::new(TtsFailure::new(
            EDGE_PROVIDER,
            anyhow::anyhow!("unexpected"),
        ));
        let (title, hint) = classify(&other).text("en", Some(feature("en")));
        assert_eq!(title, "Text-to-speech failed");
        assert_eq!(hint, "unexpected");
    }
}
