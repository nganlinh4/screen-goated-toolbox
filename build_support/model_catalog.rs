use std::fs;
use std::path::Path;

pub(crate) const GENERATOR_SCHEMA: u32 = 12;

#[path = "model_catalog_realtime.rs"]
mod realtime;
#[path = "model_catalog_retry.rs"]
mod retry;
#[path = "model_catalog_validation.rs"]
mod validation;

pub(crate) fn generate(manifest_path: &Path, output_path: &Path, generator_schema: u32) {
    let manifest = fs::read_to_string(manifest_path)
        .unwrap_or_else(|err| panic!("Failed to read {}: {}", manifest_path.display(), err));
    let manifest: serde_json::Value = serde_json::from_str(&manifest)
        .unwrap_or_else(|err| panic!("Failed to parse {}: {}", manifest_path.display(), err));
    validation::validate(&manifest);

    let constants = manifest_object(&manifest, "constants");
    let defaults = manifest_object(&manifest, "defaults");

    let constant_mappings = [
        ("DEFAULT_IMAGE_MODEL_ID", "default_image_model_id"),
        ("DEFAULT_TEXT_MODEL_ID", "default_text_model_id"),
        ("GEMINI_EMBEDDING_API_MODEL", "gemini_embedding_api_model"),
        ("GEMINI_LIVE_API_MODEL_2_5", "gemini_live_api_model_2_5"),
        ("GEMINI_LIVE_API_MODEL_3_1", "gemini_live_api_model_3_1"),
        ("CONTROL_LIVE_API_MODEL", "control_live_api_model"),
        (
            "GEMINI_LIVE_TRANSLATE_MODEL_ID",
            "gemini_live_translate_model_id",
        ),
        (
            "GEMINI_LIVE_TRANSLATE_API_MODEL",
            "gemini_live_translate_api_model",
        ),
        (
            "GEMINI_TRANSCRIBE_BATCH_API_MODEL",
            "gemini_transcribe_batch_api_model",
        ),
        (
            "REALTIME_TRANSLATION_MODEL_LLM",
            "realtime_translation_model_llm",
        ),
        (
            "REALTIME_TRANSLATION_MODEL_GTX",
            "realtime_translation_model_gtx",
        ),
    ];

    let mut lines = vec![
        format!(
            "// Generated from catalog/model_catalog.json with generator schema {generator_schema}. Do not edit by hand."
        ),
        String::new(),
    ];

    // Constants only some builds consume. Features use role constants such as
    // CONTROL_LIVE_API_MODEL; the main app resolves Live Translate endpoints
    // from the selected row, and only the recorder worker pins the default.
    let constant_cfgs = [
        ("GEMINI_LIVE_API_MODEL_3_1", "test"),
        (
            "CONTROL_LIVE_API_MODEL",
            "not(feature = \"recorder-worker\")",
        ),
        (
            "GEMINI_LIVE_TRANSLATE_API_MODEL",
            "any(test, feature = \"recorder-worker\")",
        ),
    ];
    for (const_name, manifest_key) in constant_mappings {
        let value = manifest_string(constants, manifest_key);
        if let Some((_, cfg)) = constant_cfgs.iter().find(|(name, _)| *name == const_name) {
            lines.push(format!("#[cfg({cfg})]"));
        }
        lines.push(format!(
            "pub const {const_name}: &str = {};",
            rust_string(value)
        ));
    }

    let vision_limit = match &constants["default_vision_max_output_tokens"] {
        serde_json::Value::Null => "None".to_string(),
        value => format!(
            "Some({})",
            value
                .as_u64()
                .filter(|n| (1..=i32::MAX as u64).contains(n))
                .expect("invalid default vision output limit")
        ),
    };
    lines.push(format!(
        "pub const DEFAULT_VISION_MAX_OUTPUT_TOKENS: Option<u32> = {vision_limit};"
    ));
    lines.push(format!(
        "pub const DEFAULT_GEMINI_LIVE_TTS_MODEL: &str = {};",
        rust_string(manifest_string(defaults, "tts_gemini_live_model"))
    ));
    lines.push(format!(
        "pub const DEFAULT_REALTIME_TRANSCRIPTION_MODEL: &str = {};",
        rust_string(manifest_string(defaults, "realtime_transcription_model"))
    ));
    lines.push(String::new());

    let provider_defaults = manifest_object(&manifest, "provider_defaults");
    for (const_name, manifest_key) in [
        ("DEFAULT_USE_GROQ", "use_groq"),
        ("DEFAULT_USE_GEMINI", "use_gemini"),
        ("DEFAULT_USE_OPENROUTER", "use_openrouter"),
        ("DEFAULT_USE_NVIDIA", "use_nvidia"),
        ("DEFAULT_USE_OLLAMA", "use_ollama"),
    ] {
        lines.push(format!(
            "pub const {const_name}: bool = {};",
            manifest_bool(provider_defaults, manifest_key)
        ));
    }
    lines.push(String::new());

    lines.push(
        "pub fn generated_live_endpoint_profile(api_model: &str) -> Option<LiveEndpointProfile> {"
            .to_string(),
    );
    lines.push("    match api_model {".to_string());
    for (endpoint, metadata) in manifest_object(&manifest, "endpoints") {
        let thinking = metadata
            .get("live_thinking")
            .and_then(serde_json::Value::as_object)
            .map(|thinking| {
                let kind = manifest_string(thinking, "kind");
                let value = thinking.get("value").unwrap();
                match kind {
                    "budget" => format!(
                        "Some(LiveThinkingConfig::Budget({}))",
                        value.as_u64().unwrap()
                    ),
                    "level" => format!(
                        "Some(LiveThinkingConfig::Level({}))",
                        rust_string(value.as_str().unwrap())
                    ),
                    _ => panic!("unsupported live thinking kind {kind:?}"),
                }
            })
            .unwrap_or_else(|| "None".to_string());
        let limit = metadata
            .get("live_max_output_tokens")
            .and_then(serde_json::Value::as_u64)
            .map(|limit| format!("Some({limit})"))
            .unwrap_or_else(|| "None".to_string());
        let automatic_activity_detection_default = metadata
            .get("live_automatic_activity_detection_default")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false);
        let protocol = metadata
            .get("live_protocol")
            .and_then(serde_json::Value::as_str)
            .map(|protocol| format!("Some({})", rust_string(protocol)))
            .unwrap_or_else(|| "None".to_string());
        let require_interaction_idle = metadata
            .get("live_completion")
            .and_then(serde_json::Value::as_str)
            == Some("interaction-idle");
        lines.push(format!(
            "        {} => Some(LiveEndpointProfile {{ lifecycle: {}, thinking: {thinking}, max_output_tokens: {limit}, automatic_activity_detection_default: {automatic_activity_detection_default}, protocol: {protocol}, require_interaction_idle: {require_interaction_idle} }}),",
            rust_string(endpoint),
            rust_string(manifest_string(metadata.as_object().unwrap(), "lifecycle")),
        ));
    }
    lines.push("        _ => None,".to_string());
    lines.push("    }".to_string());
    lines.push("}".to_string());
    lines.push(String::new());

    lines.push(
        "pub fn generated_ordinary_reasoning_policy(provider: &str, api_model: &str) -> OrdinaryReasoningPolicy {"
            .to_string(),
    );
    lines.push("    match (provider, api_model) {".to_string());
    for (api_model, value) in manifest_object(&manifest, "model_profiles") {
        let profile = value
            .as_object()
            .expect("model profile entries must be objects");
        let policy = match manifest_string(profile, "reasoning_policy") {
            "not-applicable" => "OrdinaryReasoningPolicy::NotApplicable".to_string(),
            "gemini-disabled" => "OrdinaryReasoningPolicy::GeminiBudget(0)".to_string(),
            "gemini-minimal" => "OrdinaryReasoningPolicy::GeminiLevel(\"MINIMAL\")".to_string(),
            "gemini-low" => "OrdinaryReasoningPolicy::GeminiLevel(\"LOW\")".to_string(),
            "openai-none" => "OrdinaryReasoningPolicy::OpenAiEffort(\"none\")".to_string(),
            "openai-low" => "OrdinaryReasoningPolicy::OpenAiEffort(\"low\")".to_string(),
            "live-profile" => "OrdinaryReasoningPolicy::LiveProfile".to_string(),
            policy => panic!("unsupported ordinary reasoning policy {policy:?}"),
        };
        let (provider, api_model) = api_model
            .split_once(':')
            .unwrap_or_else(|| panic!("model profile key must be provider:api-model"));
        lines.push(format!(
            "        ({}, {}) => {policy},",
            rust_string(provider),
            rust_string(api_model)
        ));
    }
    lines.push("        _ => OrdinaryReasoningPolicy::NotApplicable,".to_string());
    lines.push("    }".to_string());
    lines.push("}".to_string());
    lines.push(String::new());

    // Optional endpoint wire policy for structured text requests; absent means
    // the endpoint declares none and the provider adapter keeps its default.
    lines.push(
        "pub fn text_structured_output_policy(provider: &str, api_model: &str) -> Option<StructuredOutputPolicy> {"
            .to_string(),
    );
    lines.push("    match (provider, api_model) {".to_string());
    for (endpoint, profile) in manifest_object(&manifest, "model_profiles") {
        if let Some(policy) = profile.get("text_structured_output") {
            let policy = policy
                .as_str()
                .expect("text_structured_output must be a string");
            let (provider, api_model) = endpoint.split_once(':').expect("provider endpoint key");
            lines.push(format!(
                "        ({}, {}) => Some({}),",
                rust_string(provider),
                rust_string(api_model),
                structured_output_policy(policy)
            ));
        }
    }
    lines.push("        _ => None,".to_string());
    lines.push("    }".to_string());
    lines.push("}".to_string());
    lines.push(String::new());

    lines.push(
        "pub fn generated_vision_request_profile(provider: &str, api_model: &str) -> Option<VisionRequestProfile> {"
            .to_string(),
    );
    lines.push("    match (provider, api_model) {".to_string());
    for (profile_key, value) in manifest_object(&manifest, "vision_request_profiles") {
        let profile = value
            .as_object()
            .expect("vision request profile entries must be objects");
        let input_order = match manifest_string(profile, "input_order") {
            "text-first" => "VisionInputOrder::TextFirst",
            "image-first" => "VisionInputOrder::ImageFirst",
            value => panic!("unsupported vision input order {value:?}"),
        };
        let media_resolution = match manifest_string(profile, "media_resolution") {
            "provider-default" => "VisionMediaResolutionPolicy::ProviderDefault",
            value => panic!("unsupported vision media resolution {value:?}"),
        };
        let sampling = match manifest_string(profile, "sampling") {
            "provider-default" => "VisionSamplingPolicy::ProviderDefault",
            "qwen3-groq-non-thinking" => "VisionSamplingPolicy::Qwen3GroqNonThinking",
            value => panic!("unsupported vision sampling policy {value:?}"),
        };
        let minimum_dimension = profile
            .get("minimum_dimension")
            .and_then(serde_json::Value::as_u64)
            .map_or("None".to_string(), |value| format!("Some({value})"));
        let max_output_tokens = match profile.get("max_output_tokens") {
            Some(serde_json::Value::Null) => "None".to_string(),
            Some(value) => format!(
                "Some({}u32)",
                value
                    .as_u64()
                    .expect("vision max_output_tokens must be an unsigned integer")
            ),
            None => panic!("vision request profile must declare max_output_tokens"),
        };
        let structured_output =
            structured_output_policy(manifest_string(profile, "structured_output"));
        // Absent means "no known fault", so a new endpoint is trusted until it
        // has been measured rather than guarded on suspicion.
        let restates_output = profile
            .get("restates_output")
            .map(|value| {
                value
                    .as_bool()
                    .expect("vision restates_output must be a boolean")
            })
            .unwrap_or(false);
        let (provider, api_model) = profile_key
            .split_once(':')
            .unwrap_or_else(|| panic!("vision request profile key must be provider:api-model"));
        lines.push(format!(
            "        ({}, {}) => Some(VisionRequestProfile {{ input_order: {input_order}, media_resolution: {media_resolution}, sampling: {sampling}, max_output_tokens: {max_output_tokens}, minimum_dimension: {minimum_dimension}, structured_output: {structured_output}, restates_output: {restates_output} }}),",
            rust_string(provider),
            rust_string(api_model)
        ));
    }
    lines.push("        _ => None,".to_string());
    lines.push("    }".to_string());
    lines.push("}".to_string());
    lines.push(String::new());

    let preset_defaults = manifest_object(&manifest, "preset_defaults");
    for (const_name, value) in preset_defaults {
        lines.push(format!(
            "pub const {const_name}: &str = {};",
            rust_string(value.as_str().unwrap())
        ));
    }
    if !preset_defaults.is_empty() {
        lines.push(String::new());
    }

    lines.push("pub const GENERATED_NON_LLM_IDS: &[&str] = &[".to_string());
    for value in manifest_array(&manifest, "non_llm_ids") {
        lines.push(format!("    {},", rust_string(value.as_str().unwrap())));
    }
    lines.push("];".to_string());
    lines.push(String::new());

    let priority_chains = manifest_object(&manifest, "priority_chains");
    lines.push("pub const DEFAULT_IMAGE_TO_TEXT_PRIORITY_CHAIN_IDS: &[&str] = &[".to_string());
    for value in manifest_array_from_object(priority_chains, "image_to_text") {
        lines.push(format!("    {},", rust_string(value.as_str().unwrap())));
    }
    lines.push("];".to_string());
    lines.push(String::new());
    lines.push("pub const DEFAULT_TEXT_TO_TEXT_PRIORITY_CHAIN_IDS: &[&str] = &[".to_string());
    for value in manifest_array_from_object(priority_chains, "text_to_text") {
        lines.push(format!("    {},", rust_string(value.as_str().unwrap())));
    }
    lines.push("];".to_string());
    lines.push(String::new());

    let feature_model_chains = manifest_object(&manifest, "feature_model_chains");
    lines.push("pub const HELP_ASSISTANT_MODEL_CHAIN_IDS: &[&str] = &[".to_string());
    for value in manifest_array_from_object(feature_model_chains, "help_assistant") {
        lines.push(format!("    {},", rust_string(value.as_str().unwrap())));
    }
    lines.push("];".to_string());
    lines.push(String::new());
    lines.push("pub const COMPUTER_CONTROL_GROUNDING_MODEL_CHAIN_IDS: &[&str] = &[".to_string());
    for value in manifest_array_from_object(feature_model_chains, "computer_control_grounding") {
        lines.push(format!("    {},", rust_string(value.as_str().unwrap())));
    }
    lines.push("];".to_string());
    lines.push(String::new());

    lines.push("pub const GENERATED_TTS_GEMINI_MODELS: &[(&str, &str)] = &[".to_string());
    for value in manifest_array(&manifest, "tts_gemini_models") {
        let item = value
            .as_object()
            .expect("tts model entries must be objects");
        lines.push(format!(
            "    ({}, {}),",
            rust_string(manifest_string(item, "api_model")),
            rust_string(manifest_string(item, "label"))
        ));
    }
    lines.push("];".to_string());
    lines.push(String::new());

    realtime::push_realtime_transcription(&manifest, &mut lines);
    retry::push_quality_retry_models(&manifest, &mut lines);

    lines.push("pub fn generated_models() -> Vec<ModelConfig> {".to_string());
    lines.push("    vec![".to_string());
    let profiles = manifest_object(&manifest, "model_profiles");
    let presentation_variants = manifest_object(&manifest, "presentation_variants");
    for value in manifest_array(&manifest, "models") {
        let model = value.as_object().expect("model entries must be objects");
        if !model
            .get("enabled")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false)
        {
            continue;
        }
        let model_type = manifest_string(model, "model_type");
        let provider = manifest_string(model, "provider");
        let full_name = manifest_string(model, "full_name");
        let profile_key = format!("{provider}:{full_name}");
        let profile = profiles
            .get(&profile_key)
            .and_then(serde_json::Value::as_object)
            .unwrap_or_else(|| panic!("missing model profile for {profile_key:?}"));
        let name_vi = localized_model_name(
            model,
            profile,
            presentation_variants,
            "name_vi",
            "suffix_vi",
        );
        let name_ko = localized_model_name(
            model,
            profile,
            presentation_variants,
            "name_ko",
            "suffix_ko",
        );
        let name_en = localized_model_name(
            model,
            profile,
            presentation_variants,
            "name_en",
            "suffix_en",
        );
        lines.extend([
            "        ModelConfig::new(".to_string(),
            format!("            {},", rust_string(manifest_string(model, "id"))),
            format!(
                "            {},",
                rust_string(manifest_string(model, "provider"))
            ),
            format!("            {},", rust_string(&name_vi)),
            format!("            {},", rust_string(&name_ko)),
            format!("            {},", rust_string(&name_en)),
            format!("            {},", rust_string(full_name)),
            format!("            ModelType::{},", model_type),
            "            true,".to_string(),
            format!(
                "            {},",
                rust_string(manifest_string(profile, "quota_vi"))
            ),
            format!(
                "            {},",
                rust_string(manifest_string(profile, "quota_ko"))
            ),
            format!(
                "            {},",
                rust_string(manifest_string(profile, "quota_en"))
            ),
            format!(
                "            {},",
                profile
                    .get("supports_search")
                    .and_then(serde_json::Value::as_bool)
                    .expect("supports_search must be boolean")
            ),
            format!(
                "            {},",
                profile
                    .get("search_tool_enabled_by_default")
                    .and_then(serde_json::Value::as_bool)
                    .expect("search_tool_enabled_by_default must be boolean")
            ),
            format!(
                "            {},",
                manifest_u64(profile, "intelligence_tier")
            ),
            format!("            {},", manifest_u64(model, "typical_latency_ms")),
            format!(
                "            {},",
                rust_string(manifest_string(model, "performance_source"))
            ),
            "        ),".to_string(),
        ]);
    }
    lines.push("    ]".to_string());
    lines.push("}".to_string());
    lines.push(String::new());

    // Endpoints deliberately kept out of the product, regardless of how healthy
    // they measure. A disabled row cannot express this: disabled rows are skipped
    // above, so the model simply vanishes from the build and the availability
    // feed reintroduces it under a derived id. The withdrawal has to outlive the
    // row it removed.
    lines.push(String::new());
    lines.push("/// Endpoints withdrawn from the product, as `provider:full_name`.".to_string());
    lines.push("///".to_string());
    lines.push(
        "/// Each entry carries the reason it was withdrawn, so the decision can be".to_string(),
    );
    lines.push("/// re-examined against evidence rather than folklore.".to_string());
    lines.push(
        "pub fn generated_withdrawn_endpoints() -> &'static [(&'static str, &'static str)] {"
            .to_string(),
    );
    lines.push("    &[".to_string());
    for (endpoint, reason) in manifest_object(&manifest, "withdrawn_models") {
        lines.push(format!(
            "        ({}, {}),",
            rust_string(endpoint),
            rust_string(reason.as_str().expect("a withdrawal must state a reason"))
        ));
    }
    lines.push("    ]".to_string());
    lines.push("}".to_string());
    lines.push(String::new());

    realtime::push_realtime_transcription_aliases(&manifest, &mut lines);

    lines.push("#[cfg(not(feature = \"recorder-worker\"))]".to_string());
    lines.push(
        "pub fn input_language_set(provider: &str, api_model: &str) -> Option<&'static str> {"
            .to_string(),
    );
    lines.push("    match (provider, api_model) {".to_string());
    for (endpoint, profile) in manifest_object(&manifest, "model_profiles") {
        if let Some(language_set) = profile
            .get("input_language_set")
            .and_then(serde_json::Value::as_str)
        {
            let (provider, api_model) = endpoint.split_once(':').expect("provider endpoint key");
            lines.push(format!(
                "        ({}, {}) => Some({}),",
                rust_string(provider),
                rust_string(api_model),
                rust_string(language_set)
            ));
        }
    }
    lines.push("        _ => None,".to_string());
    lines.push("    }".to_string());
    lines.push("}".to_string());

    fs::write(output_path, lines.join("\n"))
        .unwrap_or_else(|err| panic!("Failed to write {}: {}", output_path.display(), err));
}

fn manifest_object<'a>(
    manifest: &'a serde_json::Value,
    key: &str,
) -> &'a serde_json::Map<String, serde_json::Value> {
    manifest
        .get(key)
        .and_then(serde_json::Value::as_object)
        .unwrap_or_else(|| panic!("manifest key {key:?} must be an object"))
}

fn manifest_array<'a>(manifest: &'a serde_json::Value, key: &str) -> &'a Vec<serde_json::Value> {
    manifest
        .get(key)
        .and_then(serde_json::Value::as_array)
        .unwrap_or_else(|| panic!("manifest key {key:?} must be an array"))
}

fn manifest_array_from_object<'a>(
    manifest: &'a serde_json::Map<String, serde_json::Value>,
    key: &str,
) -> &'a Vec<serde_json::Value> {
    manifest
        .get(key)
        .and_then(serde_json::Value::as_array)
        .unwrap_or_else(|| panic!("manifest object key {key:?} must be an array"))
}

fn structured_output_policy(value: &str) -> &'static str {
    match value {
        // Both attach no schema; a prompt-only caller states the structure in
        // its own prompt, so the Windows wire request is the same.
        "unsupported" | "prompt-only" => "StructuredOutputPolicy::Unsupported",
        "json-object" => "StructuredOutputPolicy::JsonObject",
        "strict-json-schema" => "StructuredOutputPolicy::StrictJsonSchema",
        value => panic!("unsupported structured output policy {value:?}"),
    }
}

fn localized_model_name(
    model: &serde_json::Map<String, serde_json::Value>,
    profile: &serde_json::Map<String, serde_json::Value>,
    variants: &serde_json::Map<String, serde_json::Value>,
    name_field: &str,
    suffix_field: &str,
) -> String {
    let mut name = manifest_string(profile, name_field).to_string();
    if let Some(variant_key) = model
        .get("presentation_variant")
        .and_then(serde_json::Value::as_str)
    {
        let variant = variants[variant_key]
            .as_object()
            .expect("presentation variant must be an object");
        name.push_str(manifest_string(variant, suffix_field));
    }
    name
}

fn manifest_string<'a>(
    manifest: &'a serde_json::Map<String, serde_json::Value>,
    key: &str,
) -> &'a str {
    manifest
        .get(key)
        .and_then(serde_json::Value::as_str)
        .unwrap_or_else(|| panic!("manifest object key {key:?} must be a string"))
}

fn manifest_u64(manifest: &serde_json::Map<String, serde_json::Value>, key: &str) -> u64 {
    manifest
        .get(key)
        .and_then(serde_json::Value::as_u64)
        .unwrap_or_else(|| panic!("manifest object key {key:?} must be an unsigned integer"))
}

fn manifest_bool(manifest: &serde_json::Map<String, serde_json::Value>, key: &str) -> bool {
    manifest
        .get(key)
        .and_then(serde_json::Value::as_bool)
        .unwrap_or_else(|| panic!("manifest object key {key:?} must be a boolean"))
}

fn rust_string(value: &str) -> String {
    let escaped = value.replace('\\', "\\\\").replace('"', "\\\"");
    format!("\"{escaped}\"")
}
