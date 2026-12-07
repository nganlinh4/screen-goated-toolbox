use super::classify::from_text;
use super::*;

#[test]
fn shared_classification_fixture() {
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../parity-fixtures/user-failures/classification.json"
    ))
    .unwrap();
    for case in fixture["cases"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let failure = from_text(case["raw"].as_str().unwrap());
        assert_eq!(
            failure.kind.code(),
            case["kind"].as_str().unwrap(),
            "{name}"
        );
        assert_eq!(
            failure.provider.as_deref(),
            case["provider"].as_str(),
            "{name}"
        );
        assert_eq!(
            failure.kind.is_transient(),
            case["transient"].as_bool().unwrap(),
            "{name}"
        );
    }
}

#[test]
fn typed_causes_win_over_the_outer_context_text() {
    let provider = anyhow::Error::new(ProviderError {
        provider: Some("google"),
        close_code: Some(1011),
        message: "You exceeded your current quota, please check your plan and billing details."
            .into(),
        ..ProviderError::default()
    })
    .context("initial setup failed twice with the complete catalog");
    let failure = UserFailure::from_error(&provider);
    assert_eq!(failure.kind, FailureKind::QuotaExhausted);
    assert_eq!(failure.provider.as_deref(), Some("google"));
    assert_eq!(
        failure.text("en", None),
        (
            "Gemini quota reached".to_string(),
            "Your plan's request limit is used up. Wait a minute, or check your plan and billing with Gemini.".to_string()
        )
    );

    let device = local(
        FailureKind::MicrophoneUnavailable,
        "no default input device",
    )
    .context("start capture");
    assert_eq!(
        UserFailure::from_error(&device).kind,
        FailureKind::MicrophoneUnavailable
    );
}

#[test]
fn context_chains_are_read_in_full_when_untyped() {
    let error =
        anyhow::anyhow!("API key not valid. Please pass a valid API key.").context("reconnect");
    assert_eq!(
        UserFailure::from_error(&error).kind,
        FailureKind::InvalidKey
    );
}

#[test]
fn credential_titles_stay_the_shared_parity_text_and_other_names_the_feature() {
    let missing = from_text("NO_API_KEY:gemini");
    assert_eq!(
        missing.text("en", None).0,
        "You haven't entered a Gemini API key!"
    );
    let unnamed = from_text("API key not valid");
    assert_eq!(unnamed.text("en", None).0, "Invalid API key!");
    let other = from_text("Synthesizer returned an unknown voice id");
    assert_eq!(
        other.text("en", Some("Text-to-speech")),
        (
            "Text-to-speech failed".to_string(),
            "Synthesizer returned an unknown voice id".to_string()
        )
    );
    let unusable = from_text("PROVIDER_RESPONSE_INVALID:Provider stream ended before completion")
        .at("groq", Some("Llama"));
    assert_eq!(
        unusable.sentence("en", None),
        "Llama sent an unusable answer. Try again, or choose another model."
    );
    // A credential headline already ends a sentence.
    assert_eq!(
        missing.sentence("en", None),
        "You haven't entered a Gemini API key! Add your Gemini API key in Settings."
    );
    for lang in ["en", "ko", "vi"] {
        let (title, hint) = from_text("Gemini API HTTP 503").text(lang, None);
        assert!(title.contains("Gemini") && !hint.is_empty(), "{lang}");
    }
}

#[test]
fn the_known_provider_and_model_win_over_text_scraping() {
    // An OpenRouter model named after Gemini is still OpenRouter's.
    let failure = from_text("OpenRouter API Error HTTP 429: google/gemini-flash is rate limited")
        .at("openrouter", Some("Gemini via OpenRouter"));
    assert_eq!(failure.provider.as_deref(), Some("openrouter"));
    assert_eq!(failure.model.as_deref(), Some("Gemini via OpenRouter"));
    assert_eq!(
        from_text("x").at("gemini", None).provider.as_deref(),
        Some("google")
    );
}

#[test]
fn long_causes_are_one_bounded_line() {
    let text = format!("first line\nsecond {}", "x".repeat(400));
    let line = one_line(&text);
    assert!(!line.contains('\n'));
    assert_eq!(line.chars().count(), DETAIL_LIMIT);
}
