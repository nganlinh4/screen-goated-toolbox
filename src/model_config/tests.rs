use super::*;

/// Catalog lookup that never reads the shared application state, so a test's
/// result does not depend on whichever config the process loaded.
fn catalog_model(id: &str) -> Option<ModelConfig> {
    get_model_by_id_with_custom(id, &[])
}

#[test]
fn live_translate_labels_match_shared_presentation_contract() {
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../parity-fixtures/live-translate/overlay-bootstrap.json"
    ))
    .unwrap();
    for (id, label) in realtime_transcription_model_options() {
        assert_eq!(fixture["transcriptionLabels"][id].as_str(), Some(*label));
        let direct = fixture["s2sModelIds"]
            .as_array()
            .unwrap()
            .iter()
            .any(|value| value.as_str() == Some(*id));
        assert_eq!(is_gemini_live_s2s_model_id(id), direct, "{id}");
    }
    let live_translate: Vec<&str> = fixture["liveTranslateModelIds"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value.as_str().unwrap())
        .collect();
    assert_eq!(live_translate_model_ids(), live_translate);
    assert_eq!(live_translate[0], GEMINI_LIVE_TRANSLATE_MODEL_ID);
    for (id, endpoint) in fixture["transcriptionApiModels"].as_object().unwrap() {
        assert_eq!(
            realtime_transcription_api_model(id),
            endpoint.as_str().unwrap()
        );
        assert!(model_is_non_llm(id));
    }
}

#[test]
fn every_nvidia_model_uses_the_same_endpoint_abbreviation_rule() {
    let models: Vec<ModelConfig> = get_all_models()
        .iter()
        .filter(|model| model.provider == "nvidia")
        .cloned()
        .collect();
    assert!(!models.is_empty());
    for model in models {
        let expected = compact_provider_endpoint_name(&model.provider, &model.full_name);
        assert_eq!(model.name_vi, expected);
        assert_eq!(model.name_ko, expected);
        assert_eq!(model.name_en, expected);
    }
}

#[test]
fn benchmark_balanced_vision_winner_is_default_and_first_fallback() {
    assert_eq!(DEFAULT_IMAGE_MODEL_ID, "groq-qwen-3-8-27b-vision");
    assert_eq!(
        default_image_to_text_priority_chain_ids().first().copied(),
        Some(DEFAULT_IMAGE_MODEL_ID)
    );
    let model = catalog_model(DEFAULT_IMAGE_MODEL_ID).expect("default vision model exists");
    assert_eq!(model.provider, "groq");
    assert_eq!(model.full_name, "qwen/qwen3.8-27b");
    assert_eq!(model.intelligence_tier, Some(5));
    assert!(model.typical_latency_ms.is_some());
    assert!(
        model
            .performance_source
            .as_deref()
            .is_some_and(|source| source.starts_with("benchmark-"))
    );
}

#[test]
fn recommended_defaults_match_the_shared_retry_fixture() {
    let fixture: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/parity-fixtures/preset-system/retry-runtime.json"
    )))
    .expect("preset retry fixture parses");
    let providers = &fixture["provider_settings"];
    let models = &fixture["recommended_model_defaults"];
    let update = &fixture["recommended_settings_update"];

    assert_eq!(providers["use_groq"].as_bool(), Some(DEFAULT_USE_GROQ));
    assert_eq!(providers["use_gemini"].as_bool(), Some(DEFAULT_USE_GEMINI));
    assert_eq!(
        providers["use_openrouter"].as_bool(),
        Some(DEFAULT_USE_OPENROUTER)
    );
    assert_eq!(providers["use_ollama"].as_bool(), Some(DEFAULT_USE_OLLAMA));
    assert_eq!(
        models["generic_image"].as_str(),
        Some(DEFAULT_IMAGE_MODEL_ID)
    );
    // Image presets all track the default; there is no separate pin to assert.
    assert!(models.get("accurate_image").is_none());
    assert!(models.get("image_translate").is_none());
    assert_eq!(models["image_ask"].as_str(), Some(DEFAULT_IMAGE_MODEL_ID));
    assert_eq!(models["generic_text"].as_str(), Some(DEFAULT_TEXT_MODEL_ID));
    assert_eq!(
        models["text_arena_fast"].as_str(),
        Some(PRESET_TEXT_ARENA_FAST_MODEL_ID)
    );
    assert_eq!(
        models["text_game"].as_str(),
        Some(PRESET_TEXT_GAME_MODEL_ID)
    );
    assert_eq!(models["search"].as_str(), Some(PRESET_SEARCH_MODEL_ID));
    assert_eq!(
        models["audio_transcribe"].as_str(),
        Some(PRESET_AUDIO_TRANSCRIBE_MODEL_ID)
    );
    assert_eq!(
        models["audio_continuous"].as_str(),
        Some(PRESET_AUDIO_CONTINUOUS_MODEL_ID)
    );
    assert_eq!(
        models["audio_direct_translate"].as_str(),
        Some(PRESET_AUDIO_DIRECT_TRANSLATE_MODEL_ID)
    );
    assert_eq!(
        models["audio_device_continuous"].as_str(),
        Some(PRESET_AUDIO_DEVICE_CONTINUOUS_MODEL_ID)
    );
    assert_eq!(update["enable_recommended_providers"].as_bool(), Some(true));
    assert_eq!(update["disable_other_providers"].as_bool(), Some(false));
}

#[test]
fn benchmark_balanced_text_winner_is_default_and_first_fallback() {
    assert_eq!(DEFAULT_TEXT_MODEL_ID, "groq-qwen-3-8-27b-text");
    assert_eq!(
        default_text_to_text_priority_chain_ids().first().copied(),
        Some(DEFAULT_TEXT_MODEL_ID)
    );
    let model = catalog_model(DEFAULT_TEXT_MODEL_ID).expect("default text model exists");
    assert_eq!(model.provider, "groq");
    assert_eq!(model.full_name, "qwen/qwen3.8-27b");
    assert_eq!(model.intelligence_tier, Some(5));
    assert!(model.typical_latency_ms.is_some());
    assert!(
        model
            .performance_source
            .as_deref()
            .is_some_and(|source| source.starts_with("benchmark-"))
    );
    for (index, expected) in [
        (1, "groq-gpt-oss-120b-text"),
        (2, "google-gemini-3-1-flash-lite-text"),
        (3, "google-gemini-3-5-flash-lite-text"),
    ] {
        assert_eq!(
            default_text_to_text_priority_chain_ids()
                .get(index)
                .copied(),
            Some(expected)
        );
    }
    let chain = default_text_to_text_priority_chain_ids();
    assert_eq!(chain.last().copied(), Some("groq-gpt-oss-20b-text"));
    assert_eq!(
        default_image_to_text_priority_chain_ids().last().copied(),
        Some("google-gemini-3-8-live-vision")
    );
    let gemini_38 =
        catalog_model("google-gemini-3-8-flash-text").expect("Gemini 3.8 text model exists");
    assert!(gemini_38.enabled);
    assert!(gemini_38.typical_latency_ms.is_some());
    assert!(!chain.contains(&gemini_38.id.as_str()));
    let image_chain = default_image_to_text_priority_chain_ids();
    for (id, chain) in [
        ("google-gemini-4-hydrogen-text", chain),
        ("google-gemini-4-hydrogen-vision", image_chain),
    ] {
        assert!(catalog_model(id).is_some_and(|model| model.enabled));
        assert!(!chain.contains(&id));
    }
    for (id, chain) in [
        ("openrouter-dots-3-note-text", chain),
        ("openrouter-dots-3-note-vision", image_chain),
        ("openrouter-ling-3-2-flash-text", chain),
        ("openrouter-ling-3-2-flash-vision", image_chain),
        ("openrouter-particle-1-text", chain),
        ("openrouter-particle-1-vision", image_chain),
        ("google-gemini-3-7-flash-text", chain),
        ("google-gemini-3-7-flash-vision", image_chain),
    ] {
        assert!(catalog_model(id).is_none());
        assert!(!chain.contains(&id));
    }
}

#[test]
fn live_thinking_schema_follows_exact_endpoint() {
    assert_eq!(
        live_endpoint_profile(GEMINI_LIVE_API_MODEL_2_5).and_then(|profile| profile.thinking),
        Some(LiveThinkingConfig::Budget(0))
    );
    assert_eq!(
        live_endpoint_profile(GEMINI_LIVE_API_MODEL_3_1).and_then(|profile| profile.thinking),
        Some(LiveThinkingConfig::Level("minimal"))
    );
}

#[test]
fn live_output_limits_match_shared_parity_fixture() {
    let fixture: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/parity-fixtures/preset-system/gemini-live-socket-protocol.json"
    )))
    .expect("Gemini Live socket fixture parses");
    let limits = fixture["modelOutputLimits"]
        .as_object()
        .expect("modelOutputLimits must be an object");
    assert!(!limits.is_empty(), "modelOutputLimits must not be empty");

    for (api_model, expected) in limits {
        let expected = u32::try_from(
            expected
                .as_u64()
                .expect("model output limit must be an unsigned integer"),
        )
        .expect("model output limit must fit u32");
        assert_eq!(
            live_endpoint_profile(api_model).and_then(|profile| profile.max_output_tokens),
            Some(expected),
            "catalog output limit drifted for {api_model}"
        );
    }
}

#[test]
fn tts_model_normalization_uses_catalog_default() {
    for persisted in ["", "gemini", "unknown-live-model"] {
        assert_eq!(
            normalize_tts_gemini_model(persisted),
            DEFAULT_GEMINI_LIVE_TTS_MODEL,
            "legacy or invalid TTS model must use the catalog default"
        );
    }

    for (api_model, _) in tts_gemini_model_options() {
        assert_eq!(normalize_tts_gemini_model(api_model), *api_model);
    }
}

#[test]
fn translation_controls_do_not_inherit_the_realtime_default() {
    for model in get_all_models()
        .iter()
        .filter(|model| model.provider != "gemini-live")
    {
        assert!(
            !is_gemini_live_translate_model_id(&model.id),
            "non-live models must not inherit live translation controls: {}",
            model.id
        );
    }
    for model_id in ["", "unknown-audio-model"] {
        assert!(!is_gemini_live_translate_model_id(model_id));
    }
}

#[test]
fn live_translate_routing_uses_logical_row_and_endpoint_profile() {
    assert_eq!(
        realtime_transcription_live_protocol(GEMINI_LIVE_TRANSLATE_MODEL_ID),
        Some("live-translate")
    );
    assert!(is_gemini_live_translate_model_id(
        GEMINI_LIVE_TRANSLATE_MODEL_ID
    ));
    let input_only_id = "google-gemini-4-live-translate-transcribe-audio";
    assert_eq!(
        catalog_model(input_only_id).unwrap().full_name,
        catalog_model(GEMINI_LIVE_TRANSLATE_MODEL_ID)
            .unwrap()
            .full_name
    );
    assert!(!is_gemini_live_translate_model_id(input_only_id));
    assert!(!is_gemini_live_translate_model_id(
        "google-gemini-3-1-live-transcribe-audio"
    ));
    let transcribe_id = "google-gemini-3-5-transcribe-live-audio";
    assert_eq!(
        realtime_transcription_live_protocol(transcribe_id),
        Some("live-transcribe")
    );
    assert_eq!(
        realtime_transcription_api_model(transcribe_id),
        "gemini-3.5-transcribe-live"
    );
}

#[test]
fn vision_request_shapes_are_exact_endpoint_profiles() {
    let google_gemma = vision_request_profile("google", "gemma-4-31b-it");
    assert_eq!(google_gemma.input_order, VisionInputOrder::ImageFirst);
    assert_eq!(
        google_gemma.media_resolution,
        VisionMediaResolutionPolicy::ProviderDefault
    );
    assert_eq!(
        google_gemma.structured_output,
        StructuredOutputPolicy::StrictJsonSchema
    );
    for model in [
        "gemini-3.5-flash-lite",
        "gemini-robotics-er-2-preview",
        "gemini-3.8-flash",
    ] {
        let profile = vision_request_profile("google", model);
        assert_eq!(profile.input_order, VisionInputOrder::ImageFirst);
        assert_eq!(
            profile.structured_output,
            StructuredOutputPolicy::StrictJsonSchema
        );
    }

    let qwen = vision_request_profile("groq", "qwen/qwen3.8-27b");
    assert_eq!(qwen.sampling, VisionSamplingPolicy::Qwen3GroqNonThinking);
    assert_eq!(qwen.max_output_tokens, None);
    assert_eq!(qwen.minimum_dimension, Some(32));
    assert_eq!(
        qwen.structured_output,
        StructuredOutputPolicy::StrictJsonSchema
    );
    let qwen_model = catalog_model("groq-qwen-3-8-27b-vision").expect("Qwen vision model exists");
    assert!(qwen_model.typical_latency_ms.is_some());
    assert!(
        qwen_model
            .performance_source
            .as_deref()
            .is_some_and(|source| source.starts_with("benchmark-"))
    );
    let qwen_38 = vision_request_profile("groq", "qwen/qwen3.8-27b");
    assert_eq!(
        qwen_38.structured_output,
        StructuredOutputPolicy::StrictJsonSchema
    );
    assert!(qwen_38.restates_output);

    let dots = vision_request_profile("openrouter", "dots-studio/dots-3-note-preview:free");
    assert_eq!(dots.input_order, VisionInputOrder::TextFirst);
    assert_eq!(
        ordinary_reasoning_policy("openrouter", "dots-studio/dots-3-note-preview:free"),
        OrdinaryReasoningPolicy::OpenAiEffort("none")
    );
    let particle = vision_request_profile("openrouter", "particle-ai/particle-1:free");
    assert_eq!(particle.input_order, VisionInputOrder::TextFirst);
    assert_eq!(
        ordinary_reasoning_policy("openrouter", "particle-ai/particle-1:free"),
        OrdinaryReasoningPolicy::OpenAiEffort("none")
    );
    assert_eq!(
        &default_image_to_text_priority_chain_ids()[..4],
        &[
            "groq-qwen-3-8-27b-vision",
            "google-gemini-3-5-flash-lite-vision",
            "google-gemini-robotics-er-2-vision",
            "google-gemini-3-1-flash-lite-vision",
        ]
    );

    let future = vision_request_profile("future-provider", "future-model");
    assert_eq!(future, VisionRequestProfile::SAFE_DEFAULT);
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../parity-fixtures/preset-system/vision-payload.json"
    ))
    .unwrap();
    assert_eq!(
        future.max_output_tokens.map(u64::from),
        fixture["ordinary_llm_profiles"]["default_max_output_tokens"].as_u64()
    );
}

#[test]
fn search_capability_uses_exact_catalog_profiles() {
    for id in [
        "google-gemini-3-flash-text",
        "google-gemini-3-1-flash-lite-text",
        "google-gemini-3-5-flash-lite-text",
        "google-gemini-3-6-flash-text",
        "google-gemini-3-6-flash-vision",
        "google-gemini-3-8-flash-text",
        "google-gemini-robotics-er-2-text",
        "groq-gpt-oss-120b-text",
        "groq-gpt-oss-20b-text",
    ] {
        assert!(model_supports_search_by_id_with_custom(id, &[]), "{id}");
    }
    for id in [
        "google-gemma-4-31b-text",
        "google-gemini-3-1-live-text",
        "groq-compound-mini-search",
        "groq-compound-search",
        "unknown-compound-text",
    ] {
        assert!(!model_supports_search_by_id_with_custom(id, &[]), "{id}");
    }
}

#[test]
fn text_search_requires_both_model_capability_and_supported_adapter() {
    let mut custom = crate::config::types::CustomModelDefinition {
        id: "custom-search".to_string(),
        provider: "google".to_string(),
        full_name: "custom-endpoint".to_string(),
        supports_search: Some(true),
        ..Default::default()
    };
    assert!(model_supports_text_search(
        &custom_model_definition_to_config(&custom).unwrap()
    ));
    custom.supports_search = Some(false);
    assert!(!model_supports_text_search(
        &custom_model_definition_to_config(&custom).unwrap()
    ));
    custom.supports_search = Some(true);
    custom.provider = "openrouter".to_string();
    assert!(!model_supports_text_search(
        &custom_model_definition_to_config(&custom).unwrap()
    ));
    custom.provider = "groq".to_string();
    custom.model_type = crate::config::types::CustomModelType::Vision;
    assert!(!model_supports_text_search(
        &custom_model_definition_to_config(&custom).unwrap()
    ));
}

#[test]
fn search_marker_follows_search_capability_without_enabling_default_tools() {
    let fixture: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/parity-fixtures/model-catalog/presentation.json"
    )))
    .expect("model catalog presentation fixture parses");
    let mut expected = fixture["search_marker"]["built_in_model_ids"]
        .as_array()
        .expect("search marker model IDs must be an array")
        .iter()
        .map(|value| value.as_str().unwrap().to_string())
        .collect::<Vec<_>>();
    expected.sort();

    let mut actual = get_all_models()
        .iter()
        .filter(|model| crate::gui::settings_ui::model_selector::model_shows_search_marker(model))
        .map(|model| model.id.clone())
        .collect::<Vec<_>>();
    actual.sort();
    assert_eq!(actual, expected);

    for id in [
        "google-gemini-3-1-flash-lite-text",
        "google-gemini-3-5-flash-lite-vision",
        "google-gemini-3-6-flash-text",
        "google-gemini-robotics-er-2-text",
        "groq-gpt-oss-20b-text",
    ] {
        assert!(model_supports_search_by_id_with_custom(id, &[]), "{id}");
        assert!(
            !get_model_by_id_with_custom(id, &[])
                .unwrap()
                .search_tool_enabled_by_default,
            "{id}"
        );
    }
}

#[test]
fn behavioral_model_names_match_the_shared_presentation_fixture() {
    let fixture: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/parity-fixtures/model-catalog/presentation.json"
    )))
    .expect("model catalog presentation fixture parses");
    let cases = fixture["localized_name_cases"]
        .as_array()
        .expect("localized_name_cases must be an array");

    for case in cases {
        let model_id = case["model_id"]
            .as_str()
            .expect("model_id must be a string");
        let model = catalog_model(model_id).expect("fixture model must exist");
        for language in ["vi", "ko", "en"] {
            assert_eq!(
                model.localized_name(language),
                case[language]
                    .as_str()
                    .expect("localized fixture name must be a string"),
                "localized name drifted for {model_id} in {language}"
            );
        }
    }
}

#[test]
fn a_promoted_discovered_id_resolves_to_its_curated_catalog_row() {
    let endpoint = "openai/gpt-oss-120b";
    let discovered_id = crate::model_feed::store::discovered_id("nvidia", endpoint);
    let promoted = get_model_by_id_with_custom(&discovered_id, &[])
        .expect("a historical discovered pin must survive catalog promotion");

    assert_eq!(promoted.id, "nvidia-gpt-oss-120b-text");
    assert_eq!(promoted.provider, "nvidia");
    assert_eq!(promoted.full_name, endpoint);
}

#[test]
fn discovery_does_not_duplicate_an_existing_endpoint_or_id() {
    let mut models = vec![catalog_model("nvidia-gpt-oss-120b-text").unwrap()];
    let mut same_endpoint = models[0].clone();
    same_endpoint.id = "feed-derived-id".to_string();
    let mut same_id = models[0].clone();
    same_id.full_name = "different/endpoint".to_string();

    extend_unique_endpoint_models(&mut models, [same_endpoint, same_id]);

    assert_eq!(models.len(), 1);
}

#[test]
fn every_catalog_row_resolves_by_its_feed_id_through_the_index() {
    use crate::model_feed::store::discovered_id;
    for model in get_all_models() {
        let derived = discovered_id(&model.provider, &model.full_name);
        let first_match = get_all_models()
            .iter()
            .find(|row| discovered_id(&row.provider, &row.full_name) == derived)
            .map(|row| row.id.as_str());
        assert_eq!(
            catalog_model_by_discovered_id(&derived).map(|row| row.id.as_str()),
            first_match,
            "{derived}"
        );
    }
    assert!(catalog_model_by_discovered_id("not-a-feed-id").is_none());
}
