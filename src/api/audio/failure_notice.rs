//! One user-visible reporter for audio preset failures (record, stream and
//! file-drop paths), so a failed run never just closes the overlay silently.

use std::sync::Arc;

use crate::overlay::result::ChainCancelToken;
use crate::user_failure::UserFailure;

/// Shows the classified cause (missing or rejected key, quota, offline, ...)
/// once, while the recording that failed is still current.
pub(crate) fn report_audio_failure(token: &Arc<ChainCancelToken>, error: &anyhow::Error) {
    crate::log_info!("[Audio] preset failure: {error:#}");
    if token.is_cancelled() {
        return;
    }
    let failure = UserFailure::from_error(error);
    crate::overlay::recording::show_if_current_recording(token, || {
        let language = crate::user_failure::ui_language();
        let feature = crate::gui::locale::LocaleText::get(&language)
            .preset_basics
            .preset_type_audio;
        crate::user_failure::notify(&failure, Some(feature));
    });
}

#[cfg(test)]
mod tests {
    use crate::api::gemini_live::ready_session::LiveCloseInfo;
    use crate::user_failure::{FailureKind, UserFailure};

    #[test]
    fn live_audio_failures_classify_to_what_the_user_can_fix() {
        let missing = UserFailure::from_error(&anyhow::anyhow!(
            crate::api::gemini_live::setup_failure::NO_API_KEY
        ));
        assert_eq!(missing.kind, FailureKind::MissingKey);
        assert_eq!(missing.provider.as_deref(), Some("google"));
        let close = |code, reason: &str| {
            UserFailure::from_error(&anyhow::Error::new(
                LiveCloseInfo {
                    code,
                    reason: reason.into(),
                }
                .report(),
            ))
        };
        let revoked = close(1007, "API key not valid. Please pass a valid API key.");
        assert_eq!(revoked.kind, FailureKind::InvalidKey);
        let quota = close(1011, "You exceeded your current quota.");
        assert_eq!(quota.kind, FailureKind::QuotaExhausted);
        assert_eq!(quota.provider.as_deref(), Some("google"));
    }
}
