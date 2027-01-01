use super::{failure_message, outcome_message, retry_message};
use crate::retry_model_chain::ChainFailure;

fn should_advance_retry_chain(error: &str) -> bool {
    ChainFailure::of_text(error).advances_chain()
}
use crate::user_failure::{FailureKind, UserFailure};

fn worded(raw: &str, provider: &str, model: &str, lang: &str) -> String {
    failure_message(
        &UserFailure::from_text(raw).at(provider, Some(model)),
        lang,
        Some("Translate"),
    )
}

#[test]
fn advances_chain_for_billing_auth_payload_and_transport_failures() {
    for raw in [
        "OpenRouter API Error HTTP 402: Payment required to access this resource.",
        "insufficient_quota",
        "request failed with status code 422",
        "deadline exceeded",
        "PROVIDER_TRANSPORT_UNAVAILABLE: TLS handshake failed",
        "NO_API_KEY:google",
        "INVALID_API_KEY",
        "request failed with status code 401",
        "request failed with status code 404",
        "unsupported model",
        "EMPTY_MODEL_RESPONSE:qwen/qwen3.8-27b",
        "SEARCH_UNSUPPORTED:groq:model",
    ] {
        assert!(should_advance_retry_chain(raw), "{raw}");
    }
    assert!(!should_advance_retry_chain(
        "PROVIDER_RESPONSE_INVALID:Provider blocked response: PROHIBITED_CONTENT"
    ));
}

#[test]
fn credential_errors_keep_the_shared_notice_text() {
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../parity-fixtures/api-key-notifications/triggers.json"
    ))
    .unwrap();
    for case in fixture["cases"].as_array().unwrap() {
        let raw = case["raw_error"].as_str().unwrap();
        if !raw.contains("API_KEY") {
            continue;
        }
        assert_eq!(
            failure_message(&UserFailure::from_text(raw), "en", None),
            case["expected_en"].as_str().unwrap(),
            "{}",
            case["name"]
        );
    }
}

#[test]
fn result_windows_name_the_real_cause_in_plain_words() {
    assert_eq!(
        worded(
            "Gemini Refine Error: transport error: PROVIDER_TRANSPORT_UNAVAILABLE: host not found",
            "google",
            "Flash",
            "en"
        ),
        "Can't reach Gemini. Check your internet connection."
    );
    assert_eq!(
        worded(
            "Gemini API HTTP 429 RESOURCE_EXHAUSTED: You exceeded your current quota",
            "google",
            "Flash",
            "en"
        ),
        "Gemini quota reached. Your plan's request limit is used up. Wait a minute, or check your plan and billing with Gemini."
    );
    assert_eq!(
        worded(
            "PROVIDER_RESPONSE_INVALID:Provider blocked response: SAFETY",
            "google",
            "Flash",
            "en"
        ),
        "Gemini blocked this request. The provider's safety filter refused this content."
    );
    assert_eq!(
        worded(
            "Ollama API Error: io: No connection could be made because the target machine actively refused it. (os error 10061)",
            "ollama",
            "llama3",
            "en"
        ),
        "Ollama isn't running. Start Ollama, or check its address in Settings."
    );
    assert_eq!(
        worded(
            "Ollama API Error: http status: 404",
            "ollama",
            "llama3",
            "en"
        ),
        "llama3 isn't installed in Ollama. Download it with Ollama, or choose another model."
    );
    let other = worded("socket closed", "groq", "Llama", "en");
    assert_eq!(other, "Translate failed. socket closed");
}

#[test]
fn every_ui_language_words_every_kind_without_placeholders_or_markers() {
    let raws = [
        "NO_API_KEY:groq",
        "INVALID_API_KEY:openrouter",
        "insufficient_quota",
        "Groq API HTTP 429: rate limit",
        "Gemini API HTTP 404: models/x is not found",
        "SEARCH_UNSUPPORTED:groq:x",
        "PROVIDER_DISABLED:nvidia",
        "User location is not supported",
        "PROVIDER_REQUEST_LIMIT:Groq API HTTP 429: too big",
        "blockReason",
        "PROVIDER_TRANSPORT_UNAVAILABLE: x",
        "request timed out",
        "Gemini API HTTP 503",
        "EMPTY_MODEL_RESPONSE:x",
        "Groq API HTTP 403: nope",
        "socket closed",
    ];
    for lang in ["en", "vi", "ko"] {
        for raw in raws {
            let message = worded(raw, "groq", "Model-X", lang);
            assert!(!message.contains('{'), "{lang} {raw}: {message}");
            for marker in ["PROVIDER_", "EMPTY_MODEL", "SEARCH_", "Error 4", "Error 5"] {
                assert!(!message.contains(marker), "{lang} {raw}: {message}");
            }
        }
        let failure = UserFailure::from_text("Groq API HTTP 429: slow down").at("groq", None);
        let retry = retry_message(lang, &failure, "Model-X");
        assert!(
            retry.contains("Model-X") && retry.contains("Groq") && !retry.contains('{'),
            "{retry}"
        );
    }
}

#[test]
fn ui_languages_without_a_locale_table_read_english() {
    let failure = UserFailure::from_text("status code 503 from api.openai.com");
    assert_eq!(failure.kind, FailureKind::ProviderOutage);
    for lang in ["ja", "zh"] {
        assert_eq!(
            failure_message(&failure, lang, None),
            failure_message(&failure, "en", None)
        );
    }
}

#[test]
fn the_reader_on_this_pc_speaks_of_itself_and_not_of_a_provider() {
    use crate::gui::locale::LocaleText;
    use crate::overlay::screen_translate::{NoTextFound, failure::Stage};
    use anyhow::{Context as _, anyhow};

    for lang in ["en", "vi", "ko"] {
        let text = LocaleText::get(lang);
        let said = |error: anyhow::Error| outcome_message(&error, lang).unwrap();
        assert_eq!(said(NoTextFound.into()), text.overlay.text_not_found);
        let failed = |stage| Err::<(), _>(anyhow!("worker pipe closed")).context(stage);
        for (stage, (title, _)) in [
            (
                Stage::Reading,
                text.screen_translate.screen_translate_reading_failed,
            ),
            (
                Stage::ReaderStart,
                text.screen_translate.screen_translate_reader_failed,
            ),
        ] {
            let message = said(failed(stage).unwrap_err());
            assert!(
                message.starts_with(title) && !message.contains("pipe"),
                "{message}"
            );
        }
    }
    assert_eq!(outcome_message(&anyhow!("HTTP 500"), "en"), None);
}
