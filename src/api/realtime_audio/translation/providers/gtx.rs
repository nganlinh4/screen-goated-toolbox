//! Google Translate (GTX): the keyless realtime translation provider. A
//! failed call keeps its cause so Live Translate can name it.

use anyhow::{Context, bail};

use super::{TranslationResult, ValidatedTranslationResponse};
use crate::api::client::UREQ_AGENT;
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
        translate_text(text, target_language).map_err(|error| {
            UserFailure::from_error(&error)
                .at(crate::model_config::REALTIME_TRANSLATION_MODEL_GTX, None)
        })
    };
    Ok(ValidatedTranslationResponse {
        finalized_translation: translate(&request.finalized_source)?,
        draft_translation: translate(&request.draft_source)?,
    })
}

/// Unofficial Google Translate for callers that only need the text.
pub fn translate_with_google_gtx(text: &str, target_lang: &str) -> Option<String> {
    translate_text(text, target_lang).ok()
}

fn translate_text(text: &str, target_lang: &str) -> anyhow::Result<String> {
    let url = format!(
        "https://translate.googleapis.com/translate_a/single?client=gtx&sl=auto&tl={}&dt=t&q={}",
        gtx_target_code(target_lang),
        urlencoding::encode(text)
    );
    let json: serde_json::Value = UREQ_AGENT
        .get(&url)
        .header("User-Agent", "Mozilla/5.0")
        .call()
        .context("Google Translate request failed")?
        .into_body()
        .read_json()
        .context("PROVIDER_RESPONSE_INVALID:Google Translate sent an unreadable answer")?;
    let translated: String = json
        .get(0)
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|sentence| sentence.get(0)?.as_str())
        .collect();
    if translated.is_empty() {
        bail!("EMPTY_MODEL_RESPONSE:Google Translate returned no text");
    }
    Ok(translated)
}

/// Google's `tl` code for a picker name or a typed code. Names resolve first:
/// "Lao", "Ewe" and "Twi" are also three-letter shapes, and Google expects
/// their two-letter codes.
fn gtx_target_code(target_lang: &str) -> String {
    let trimmed_target = target_lang.trim();
    if let Some(code) =
        crate::config::language_from_name(trimmed_target).and_then(|lang| lang.to_639_1())
    {
        return code.to_string();
    }
    if (2..=3).contains(&trimmed_target.len())
        && trimmed_target.chars().all(|ch| ch.is_ascii_alphabetic())
    {
        return trimmed_target.to_ascii_lowercase();
    }
    "en".to_string()
}

#[cfg(test)]
mod tests {
    use super::gtx_target_code;

    #[test]
    fn short_language_names_use_their_two_letter_google_code() {
        for (name, code) in [
            ("Lao", "lo"),
            ("Ewe", "ee"),
            ("Twi", "tw"),
            ("Korean", "ko"),
        ] {
            assert_eq!(gtx_target_code(name), code, "{name}");
        }
        assert_eq!(gtx_target_code(" ko "), "ko");
        assert_eq!(gtx_target_code("Klingonish"), "en");
    }

    #[test]
    fn every_picker_name_uses_the_two_letter_code_of_the_listed_language() {
        for name in crate::config::get_all_languages() {
            let listed = crate::config::language_from_name(name)
                .and_then(|language| language.to_639_1())
                .expect("picker languages have a two-letter code");
            assert_eq!(gtx_target_code(name), listed, "{name}");
        }
    }
}
