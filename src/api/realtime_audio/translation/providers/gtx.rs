//! Google Translate (GTX): the keyless realtime translation provider. A
//! failed call keeps its cause so Live Translate can name it.

use super::{TranslationResult, ValidatedTranslationResponse};
use crate::api::google_translate::translate_with_google_gtx;
use crate::api::realtime_audio::state::TranslationRequest;
use crate::user_failure::UserFailure;

pub(super) fn translate_request(
    request: &TranslationRequest,
    target_language: &str,
) -> TranslationResult {
    let translate = |text: &str| {
        if text.is_empty() {
            return Ok(String::new());
        }
        translate_with_google_gtx(text, target_language).map_err(|error| {
            UserFailure::from_error(&error)
                .at(crate::model_config::REALTIME_TRANSLATION_MODEL_GTX, None)
        })
    };
    Ok(ValidatedTranslationResponse {
        finalized_translation: translate(&request.finalized_source)?,
        draft_translation: translate(&request.draft_source)?,
    })
}
