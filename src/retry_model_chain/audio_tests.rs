use super::*;

fn fixture() -> serde_json::Value {
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../parity-fixtures/preset-system/retry-runtime.json"
    ))
    .unwrap();
    fixture["audio_retry"].clone()
}

fn config() -> Config {
    Config {
        api_key: "test-groq".into(),
        gemini_api_key: "test-gemini".into(),
        use_groq: true,
        use_gemini: true,
        ..Default::default()
    }
}

fn takes_over(chosen: &str, blocked: &HashSet<String>, config: &Config) -> Vec<String> {
    let mut failed = vec![chosen.to_string()];
    if let Some(order) = AudioRetryOrder::for_model(chosen) {
        while let Some(next) = order.next(chosen, &failed, blocked, false, config) {
            failed.push(next.id);
        }
    }
    failed.split_off(1)
}

#[test]
fn a_recording_moves_only_to_models_that_do_the_same_job() {
    let fixture = fixture();
    let ids = |value: &serde_json::Value| -> Vec<String> {
        serde_json::from_value(value.clone()).unwrap()
    };
    assert_eq!(
        ids(&fixture["transcription_order"]),
        AUDIO_TRANSCRIPTION_MODEL_CHAIN_IDS
    );
    assert_eq!(
        ids(&fixture["instruction_order"]),
        AUDIO_INSTRUCTION_MODEL_CHAIN_IDS
    );
    for case in fixture["chosen_model_cases"].as_array().unwrap() {
        let chosen = case["chosen"].as_str().unwrap();
        assert_eq!(
            takes_over(chosen, &HashSet::new(), &config()),
            ids(&case["takes_over"]),
            "{chosen}"
        );
    }
    for id in AUDIO_TRANSCRIPTION_MODEL_CHAIN_IDS {
        assert!(model_is_non_llm(id), "{id}");
    }
    for id in AUDIO_INSTRUCTION_MODEL_CHAIN_IDS {
        assert!(!model_is_non_llm(id), "{id}");
    }
}

#[test]
fn blocked_and_unavailable_providers_never_receive_the_recording() {
    let chosen = "google-gemini-3-5-transcribe-live-audio";
    let blocked = HashSet::from(["groq".to_string()]);
    assert_eq!(
        takes_over(chosen, &blocked, &config()),
        ["google-gemini-3-5-transcribe-audio"]
    );
    let mut without_google = config();
    without_google.use_gemini = false;
    assert_eq!(
        takes_over(chosen, &HashSet::new(), &without_google),
        [
            "groq-whisper-large-v3-audio",
            "groq-whisper-large-v3-turbo-audio"
        ]
    );
}

#[test]
fn the_allowed_silence_grows_with_the_recording_and_the_model() {
    let fixture = fixture();
    let limits = &fixture["silence_after_upload"];
    assert_eq!(limits["minimum_ms"], MIN_SILENCE_MS);
    assert_eq!(limits["latency_multiplier"], SILENCE_LATENCY_MULTIPLIER);
    assert_eq!(limits["wav_bytes_per_ms"], WAV_BYTES_PER_SILENCE_MS);
    for case in limits["cases"].as_array().unwrap() {
        let wav_bytes = case["wav_bytes"].as_u64().unwrap() as usize;
        let timeouts =
            audio_request_timeouts(case["model_id"].as_str().unwrap(), wav_bytes, &config());
        let expected = Duration::from_millis(case["limit_ms"].as_u64().unwrap());
        assert_eq!(timeouts.first_token, expected, "{case}");
        assert_eq!(timeouts.response_start, expected, "{case}");
        assert!(timeouts.total > expected, "{case}");
    }
}
