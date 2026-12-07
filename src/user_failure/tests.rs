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

#[test]
fn dropped_connections_are_a_transient_lost_connection_with_their_own_words() {
    let typed = [
        anyhow::Error::new(tungstenite::Error::AlreadyClosed),
        anyhow::Error::new(tungstenite::Error::ConnectionClosed),
        anyhow::Error::new(tungstenite::Error::Protocol(
            tungstenite::error::ProtocolError::ResetWithoutClosingHandshake,
        )),
        anyhow::Error::new(tungstenite::Error::Io(std::io::Error::from(
            std::io::ErrorKind::BrokenPipe,
        ))),
        anyhow::Error::new(std::io::Error::from(std::io::ErrorKind::ConnectionReset)),
        anyhow::Error::new(std::io::Error::from(std::io::ErrorKind::ConnectionAborted)),
        crate::api::gemini_live::ready_session::peer_close_error(None),
    ];
    for error in typed {
        let failure = UserFailure::from_error(&error.context("Gemini TTS read error"));
        assert_eq!(failure.kind, FailureKind::Offline, "{}", failure.detail);
        assert!(failure.kind.is_transient());
        assert!(failure.connection_lost, "{}", failure.detail);
        assert_eq!(
            failure.text("en", Some("Text-to-speech")),
            (
                "Lost connection to Gemini".to_string(),
                "The connection dropped. Check your internet connection and try again.".to_string()
            )
        );
    }
    // A broken pipe outside a socket (a child process) is not a connection.
    let pipe = anyhow::Error::new(std::io::Error::from(std::io::ErrorKind::BrokenPipe));
    assert_eq!(UserFailure::from_error(&pipe).kind, FailureKind::Other);

    let unreachable = from_text("io: failed to lookup address information (os error 11001)");
    assert!(!unreachable.connection_lost);
    assert_eq!(unreachable.text("en", None).0, "Can't reach API");
    for lang in ["en", "ko", "vi"] {
        let lost = from_text("Edge read: Connection reset without closing handshake");
        let (title, hint) = lost.text(lang, None);
        assert_ne!(title, unreachable.text(lang, None).0, "{lang}");
        assert_eq!(lost.local_hint(lang), hint, "{lang}");
    }
}

#[test]
fn a_close_frame_without_a_reason_is_a_lost_connection() {
    let close = crate::api::gemini_live::ready_session::LiveCloseInfo {
        code: 1000,
        reason: String::new(),
    };
    let failure = UserFailure::from_error(&anyhow::Error::new(close.report()));
    assert_eq!(failure.kind, FailureKind::Offline);
    assert!(failure.connection_lost);
    assert_eq!(failure.provider.as_deref(), Some("google"));
}

#[test]
fn a_session_hears_each_cause_once() {
    let notices = OncePerCause::default();
    assert!(notices.first(FailureKind::QuotaExhausted));
    assert!(!notices.first(FailureKind::QuotaExhausted));
    assert!(notices.first(FailureKind::MissingKey));
}
