//! Endpoint lifecycle and Gemini Live profile checks.

use super::{array, object, string};

pub(super) fn validate(manifest: &serde_json::Value, models: &[serde_json::Value]) {
    let endpoints = object(manifest, "endpoints");
    for (endpoint, value) in endpoints {
        let metadata = value
            .as_object()
            .expect("endpoint lifecycle must be an object");
        let lifecycle = string(metadata, "lifecycle");
        assert!(
            ["stable", "preview", "experimental", "deprecated", "retired"].contains(&lifecycle),
            "invalid lifecycle for {endpoint}"
        );
        assert!(
            !string(metadata, "verified_at").is_empty(),
            "missing verified_at for {endpoint}"
        );
        if let Some(replacement) = metadata
            .get("replacement")
            .and_then(serde_json::Value::as_str)
        {
            assert!(
                endpoints.contains_key(replacement),
                "unknown replacement {replacement:?}"
            );
        }
        validate_live_profile(endpoint, metadata);
    }

    let forbidden = |endpoint: &str| {
        endpoints
            .get(endpoint)
            .and_then(|value| value.get("lifecycle"))
            .and_then(serde_json::Value::as_str)
            .is_some_and(|stage| matches!(stage, "deprecated" | "retired"))
    };
    let constants = object(manifest, "constants");
    for key in [
        "gemini_live_api_model_2_5",
        "gemini_live_api_model_3_1",
        "control_live_api_model",
        "phone_control_live_api_model",
    ] {
        let endpoint = string(constants, key);
        let profile = endpoints
            .get(endpoint)
            .and_then(serde_json::Value::as_object)
            .unwrap_or_else(|| panic!("{key} must reference a catalog endpoint"));
        assert_eq!(
            profile
                .get("live_protocol")
                .and_then(serde_json::Value::as_str),
            Some("native-audio"),
            "{key} endpoint must use the native-audio protocol"
        );
    }
    for model in models.iter().filter_map(serde_json::Value::as_object) {
        if model.get("enabled").and_then(serde_json::Value::as_bool) == Some(true) {
            let endpoint = string(model, "full_name");
            assert!(
                !forbidden(endpoint),
                "enabled model uses deprecated/retired endpoint {endpoint:?}"
            );
        }
    }
    let defaults = object(manifest, "defaults");
    assert!(
        !forbidden(string(defaults, "tts_gemini_live_model")),
        "default TTS endpoint is deprecated/retired"
    );
    for item in array(manifest, "tts_gemini_models") {
        let endpoint = string(item.as_object().unwrap(), "api_model");
        assert!(
            !forbidden(endpoint),
            "TTS option is deprecated/retired: {endpoint}"
        );
    }
}

fn validate_live_profile(endpoint: &str, metadata: &serde_json::Map<String, serde_json::Value>) {
    if let Some(thinking) = metadata
        .get("live_thinking")
        .filter(|value| !value.is_null())
    {
        let thinking = thinking
            .as_object()
            .unwrap_or_else(|| panic!("live_thinking for {endpoint} must be an object"));
        let kind = string(thinking, "kind");
        let value = thinking
            .get("value")
            .unwrap_or_else(|| panic!("live_thinking value is required for {endpoint}"));
        match kind {
            "budget" => assert!(
                value
                    .as_u64()
                    .is_some_and(|budget| budget <= i32::MAX as u64),
                "live_thinking budget for {endpoint} must be a non-negative 32-bit integer"
            ),
            "level" => assert!(
                value.as_str().is_some_and(|level| !level.trim().is_empty()),
                "live_thinking level for {endpoint} must be a non-empty string"
            ),
            _ => panic!("unsupported live_thinking kind {kind:?} for {endpoint}"),
        }
    }
    if let Some(limit) = metadata.get("live_max_output_tokens") {
        assert!(
            limit
                .as_u64()
                .is_some_and(|limit| (1..=u32::MAX as u64).contains(&limit)),
            "live_max_output_tokens for {endpoint} must be a positive u32"
        );
    }
    if let Some(completion) = metadata.get("live_completion") {
        assert!(
            matches!(
                completion.as_str(),
                Some("turn-or-generation" | "interaction-idle")
            ),
            "invalid live_completion for {endpoint}"
        );
    }
    if let Some(value) = metadata.get("live_automatic_activity_detection_default") {
        assert!(
            value.is_boolean(),
            "live_automatic_activity_detection_default for {endpoint} must be boolean"
        );
    }
    if let Some(value) = metadata.get("live_protocol") {
        assert!(
            value.as_str().is_some_and(|value| !value.trim().is_empty()),
            "live_protocol for {endpoint} must be a non-empty string"
        );
    }
    if metadata
        .get("live_protocol")
        .and_then(serde_json::Value::as_str)
        == Some("native-audio")
    {
        assert!(
            metadata.get("live_thinking").is_some(),
            "native-audio endpoint {endpoint} must define live_thinking"
        );
        assert!(
            metadata.get("live_max_output_tokens").is_some(),
            "native-audio endpoint {endpoint} must define live_max_output_tokens"
        );
    }
}
