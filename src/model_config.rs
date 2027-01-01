/// Centralized model API backed by generated catalog data.
use std::sync::LazyLock;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ModelType {
    Vision,
    Text,
    Audio,
}

#[cfg(not(feature = "recorder-worker"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModelSource {
    BuiltIn,
    User,
    Discovered,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LiveThinkingConfig {
    Budget(u64),
    Level(&'static str),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OrdinaryReasoningPolicy {
    NotApplicable,
    GeminiBudget(u32),
    GeminiLevel(&'static str),
    OpenAiEffort(&'static str),
    LiveProfile,
}

#[path = "model_config/vision_profile.rs"]
mod vision_profile;
pub use vision_profile::{
    StructuredOutputPolicy, VisionInputOrder, VisionMediaResolutionPolicy, VisionRequestProfile,
    VisionSamplingPolicy, supports_strict_json_schema,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LiveEndpointProfile {
    pub lifecycle: &'static str,
    pub thinking: Option<LiveThinkingConfig>,
    pub max_output_tokens: Option<u32>,
    pub automatic_activity_detection_default: bool,
    pub protocol: Option<&'static str>,
    pub require_interaction_idle: bool,
}

#[derive(Clone, Debug)]
pub struct ModelConfig {
    pub id: String,
    pub provider: String,
    pub name_vi: String,
    pub name_ko: String,
    pub name_en: String,
    pub full_name: String,
    pub model_type: ModelType,
    pub enabled: bool,
    #[cfg(not(feature = "recorder-worker"))]
    pub quota_limit_vi: String,
    #[cfg(not(feature = "recorder-worker"))]
    pub quota_limit_ko: String,
    #[cfg(not(feature = "recorder-worker"))]
    pub quota_limit_en: String,
    #[cfg(not(feature = "recorder-worker"))]
    pub source: ModelSource,
    pub supports_search_override: Option<bool>,
    pub search_tool_enabled_by_default: bool,
    pub intelligence_tier: Option<u8>,
    pub typical_latency_ms: Option<u32>,
    pub performance_source: Option<String>,
}

impl ModelConfig {
    #[expect(
        clippy::too_many_arguments,
        reason = "constructor mirrors the static model catalog fields directly"
    )]
    pub fn new(
        id: &str,
        provider: &str,
        name_vi: &str,
        name_ko: &str,
        name_en: &str,
        full_name: &str,
        model_type: ModelType,
        enabled: bool,
        _quota_limit_vi: &str,
        _quota_limit_ko: &str,
        _quota_limit_en: &str,
        supports_search: bool,
        _search_tool_enabled_by_default: bool,
        intelligence_tier: u8,
        typical_latency_ms: u32,
        performance_source: &str,
    ) -> Self {
        Self {
            id: id.to_string(),
            provider: provider.to_string(),
            name_vi: name_vi.to_string(),
            name_ko: name_ko.to_string(),
            name_en: name_en.to_string(),
            full_name: full_name.to_string(),
            model_type,
            enabled,
            #[cfg(not(feature = "recorder-worker"))]
            quota_limit_vi: _quota_limit_vi.to_string(),
            #[cfg(not(feature = "recorder-worker"))]
            quota_limit_ko: _quota_limit_ko.to_string(),
            #[cfg(not(feature = "recorder-worker"))]
            quota_limit_en: _quota_limit_en.to_string(),
            #[cfg(not(feature = "recorder-worker"))]
            source: ModelSource::BuiltIn,
            supports_search_override: Some(supports_search),
            search_tool_enabled_by_default: _search_tool_enabled_by_default,
            intelligence_tier: Some(intelligence_tier),
            typical_latency_ms: Some(typical_latency_ms),
            performance_source: Some(performance_source.to_string()),
        }
    }

    /// Display name for the given UI language (`vi`/`ko`, else English).
    pub fn localized_name(&self, lang: &str) -> &str {
        match lang {
            "vi" => &self.name_vi,
            "ko" => &self.name_ko,
            _ => &self.name_en,
        }
    }

    /// Quota label for the given UI language (`vi`/`ko`, else English).
    #[cfg(not(feature = "recorder-worker"))]
    pub fn localized_quota(&self, lang: &str) -> &str {
        match lang {
            "vi" => &self.quota_limit_vi,
            "ko" => &self.quota_limit_ko,
            _ => &self.quota_limit_en,
        }
    }
}

/// Compact provider-marked label derived from a provider endpoint.
///
/// Provider-fed catalogs can grow faster than product translations. Keeping the
/// label mechanical makes every endpoint from the same provider consistent while
/// the selector's detail line still exposes the complete endpoint name.
#[cfg(not(feature = "recorder-worker"))]
pub fn compact_provider_endpoint_name(provider: &str, full_name: &str) -> String {
    let provider_mark = provider
        .chars()
        .find(|character| character.is_alphanumeric())
        .map(|character| character.to_uppercase().collect::<String>())
        .unwrap_or_else(|| "?".to_string());
    let leaf = full_name.rsplit('/').next().unwrap_or(full_name);
    let initials: String = leaf
        .split(|character: char| !character.is_alphanumeric())
        .filter_map(|part| part.chars().next())
        .take(8)
        .flat_map(char::to_lowercase)
        .collect();
    let initials = if initials.is_empty() {
        "model"
    } else {
        &initials
    };
    format!("{provider_mark} {initials}")
}

include!(concat!(env!("OUT_DIR"), "/model_catalog_generated.rs"));

#[path = "model_config/presentation.rs"]
mod presentation;
pub use presentation::sort_models_for_display;
#[path = "model_config/ollama.rs"]
mod ollama;
#[cfg(all(test, not(feature = "recorder-worker")))]
pub(crate) use ollama::DiscoveredForTest;
pub use ollama::trigger_ollama_model_scan;
#[cfg(not(feature = "recorder-worker"))]
pub use ollama::{is_ollama_scan_in_progress, ollama_cached_model_count};
#[cfg(all(test, not(feature = "recorder-worker")))]
#[path = "model_config/realtime_routing_tests.rs"]
mod realtime_routing_tests;
#[cfg(all(test, not(feature = "recorder-worker")))]
#[path = "model_config/tests.rs"]
mod tests;

/// Check if a model is a non-LLM model (doesn't use prompts).
pub fn model_is_non_llm(model_id: &str) -> bool {
    GENERATED_NON_LLM_IDS.contains(&model_id)
}

static ALL_MODELS: LazyLock<Vec<ModelConfig>> = LazyLock::new(generated_models);

pub fn get_all_models() -> &'static [ModelConfig] {
    &ALL_MODELS[..]
}

/// Catalog rows keyed by the id the availability feed derives for them, built
/// once so resolving a feed id never hashes the whole catalog per lookup.
#[cfg(not(feature = "recorder-worker"))]
fn catalog_model_by_discovered_id(id: &str) -> Option<&'static ModelConfig> {
    static INDEX: LazyLock<std::collections::HashMap<String, usize>> = LazyLock::new(|| {
        let mut index = std::collections::HashMap::new();
        for (position, model) in get_all_models().iter().enumerate() {
            let derived =
                crate::model_feed::store::discovered_id(&model.provider, &model.full_name);
            // The first row wins, as the linear scan it replaces did.
            index.entry(derived).or_insert(position);
        }
        index
    });
    INDEX.get(id).map(|&position| &get_all_models()[position])
}

/// Canonical provider name for prose surfaces: the usage dashboard, API-key
/// notifications, and provider-attributed error text. These exact strings are
/// locked by the API-key notification parity fixture.
///
/// `openai` and `anthropic` are not catalog providers, but they appear in
/// upstream error payloads and need the same spelling everywhere.
pub fn provider_full_name(provider: &str) -> &str {
    match provider {
        "google" | "gemini-live" => "Gemini",
        "google-gtx" => "Google Translate",
        "edge-tts" => "Microsoft Edge",
        "groq" => "Groq",
        "openrouter" => "OpenRouter",
        "nvidia" => "NVIDIA",
        "ollama" => "Ollama",
        "qrserver" => "QR",
        "local" => "Screen reader",
        "taalas" => "Taalas",
        "openai" => "OpenAI",
        "anthropic" => "Anthropic",
        other => other,
    }
}

pub fn get_model_by_id(id: &str) -> Option<ModelConfig> {
    let custom_models = crate::APP
        .lock()
        .ok()
        .map(|app| app.config.custom_models.clone())
        .unwrap_or_default();
    get_model_by_id_with_custom(id, &custom_models)
}

pub fn get_model_by_id_with_custom(
    id: &str,
    custom_models: &[crate::config::types::CustomModelDefinition],
) -> Option<ModelConfig> {
    if let Some(model) = get_all_models().iter().find(|m| m.id == id) {
        let model = model.clone();
        #[cfg(not(feature = "recorder-worker"))]
        let model = {
            let mut model = model;
            if model.provider == "nvidia"
                && crate::model_feed::store::cached().is_some_and(|feed| {
                    crate::model_feed::store::endpoint_is_offered(
                        &feed,
                        model.model_type,
                        &model.full_name,
                    )
                })
            {
                model.enabled = true;
            }
            model
        };
        return Some(model);
    }

    if let Some(model) = custom_models
        .iter()
        .filter_map(custom_model_definition_to_config)
        .find(|model| model.id == id)
    {
        return Some(model);
    }

    if let Some(model) = ollama::find_cached_model(id) {
        return Some(model);
    }

    #[cfg(not(feature = "recorder-worker"))]
    if let Some(model) = catalog_model_by_discovered_id(id) {
        return Some(model.clone());
    }

    #[cfg(not(feature = "recorder-worker"))]
    if let Some(model) = crate::model_feed::store::find_discovered_model(id) {
        return Some(model);
    }

    None
}

pub fn live_endpoint_profile(api_model: &str) -> Option<LiveEndpointProfile> {
    generated_live_endpoint_profile(api_model)
}

/// Whether an endpoint has been withdrawn from the product.
///
/// Withdrawal is a curated judgement and outranks every live signal. The
/// availability feed can only report that an endpoint answers; a model can answer
/// promptly, consistently, and with invented content, and score perfectly on
/// every measure availability has. Removing its catalog row is not enough,
/// because a row that is gone is exactly what the feed treats as "a model the
/// catalog has never heard of" and re-introduces under a derived id.
pub fn is_withdrawn_endpoint(provider: &str, full_name: &str) -> bool {
    let key = format!("{provider}:{full_name}");
    generated_withdrawn_endpoints()
        .iter()
        .any(|(endpoint, _)| *endpoint == key)
}

pub fn ordinary_reasoning_policy(provider: &str, api_model: &str) -> OrdinaryReasoningPolicy {
    generated_ordinary_reasoning_policy(provider, api_model)
}

pub fn vision_request_profile(provider: &str, api_model: &str) -> VisionRequestProfile {
    generated_vision_request_profile(provider, api_model)
        .unwrap_or(VisionRequestProfile::SAFE_DEFAULT)
}

fn live_thinking_json(config: Option<LiveThinkingConfig>) -> Option<serde_json::Value> {
    match config {
        Some(LiveThinkingConfig::Budget(value)) => {
            Some(serde_json::json!({ "thinkingBudget": value }))
        }
        Some(LiveThinkingConfig::Level(value)) => {
            Some(serde_json::json!({ "thinkingLevel": value }))
        }
        None => None,
    }
}

pub fn apply_live_generation_config(generation_config: &mut serde_json::Value, api_model: &str) {
    let Some(profile) = live_endpoint_profile(api_model) else {
        return;
    };
    if let Some(limit) = profile.max_output_tokens {
        generation_config["maxOutputTokens"] = limit.into();
    }
    if let Some(config) = live_thinking_json(profile.thinking) {
        generation_config["thinkingConfig"] = config;
    }
}

#[cfg(not(feature = "recorder-worker"))]
pub fn normalize_realtime_transcription_model_id(model_id: &str) -> String {
    generated_normalize_realtime_transcription_model_id(model_id).to_string()
}

#[cfg(not(feature = "recorder-worker"))]
pub fn realtime_transcription_api_model(model_id: &str) -> String {
    let normalized = normalize_realtime_transcription_model_id(model_id);
    get_all_models()
        .iter()
        .find(|model| model.id == normalized)
        .map(|model| model.full_name.clone())
        .unwrap_or_else(|| GEMINI_LIVE_API_MODEL_2_5.to_string())
}

#[cfg(not(feature = "recorder-worker"))]
pub fn realtime_transcription_live_protocol(model_id: &str) -> Option<&'static str> {
    let api_model = realtime_transcription_api_model(model_id);
    live_endpoint_profile(&api_model).and_then(|profile| profile.protocol)
}

#[cfg(not(feature = "recorder-worker"))]
pub fn is_gemini_live_translate_model_id(model_id: &str) -> bool {
    // Endpoint protocol and the logical row's speech-output capability are
    // separate facts: an input-only row may share a translation endpoint.
    get_all_models()
        .iter()
        .find(|model| model.id == model_id)
        .filter(|model| {
            model.provider == "gemini-live"
                && model.model_type == ModelType::Audio
                && GENERATED_REALTIME_S2S_MODEL_IDS.contains(&model.id.as_str())
        })
        .and_then(|model| live_endpoint_profile(&model.full_name))
        .is_some_and(|profile| profile.protocol == Some("live-translate"))
}

#[cfg(not(feature = "recorder-worker"))]
pub fn is_gemini_live_s2s_model_id(model_id: &str) -> bool {
    GENERATED_REALTIME_S2S_MODEL_IDS
        .contains(&normalize_realtime_transcription_model_id(model_id).as_str())
}

pub fn tts_gemini_model_options() -> &'static [(&'static str, &'static str)] {
    GENERATED_TTS_GEMINI_MODELS
}

#[cfg(not(feature = "recorder-worker"))]
pub fn realtime_transcription_model_options() -> &'static [(&'static str, &'static str)] {
    GENERATED_REALTIME_TRANSCRIPTION_OPTIONS
}

/// Realtime selectors that run the dedicated Live Translate contract.
#[cfg(not(feature = "recorder-worker"))]
pub fn live_translate_model_ids() -> Vec<&'static str> {
    realtime_transcription_model_options()
        .iter()
        .map(|(id, _)| *id)
        .filter(|id| is_gemini_live_translate_model_id(id))
        .collect()
}

/// Realtime selectors that run the dedicated live transcription contract.
#[cfg(not(feature = "recorder-worker"))]
pub fn live_transcribe_model_ids() -> Vec<&'static str> {
    realtime_transcription_model_options()
        .iter()
        .map(|(id, _)| *id)
        .filter(|id| realtime_transcription_live_protocol(id) == Some("live-transcribe"))
        .collect()
}

/// Whether a realtime transcription selector transcribes only an explicitly
/// chosen source language, so Live Translate must offer that choice.
#[cfg(not(feature = "recorder-worker"))]
pub fn realtime_transcription_requires_source_language(model_id: &str) -> bool {
    GENERATED_REALTIME_SOURCE_LANGUAGE_MODEL_IDS
        .contains(&normalize_realtime_transcription_model_id(model_id).as_str())
}

pub fn normalize_tts_gemini_model(api_model: &str) -> &'static str {
    GENERATED_TTS_GEMINI_MODELS
        .iter()
        .find(|(candidate, _)| *candidate == api_model)
        .map(|(candidate, _)| *candidate)
        .unwrap_or(DEFAULT_GEMINI_LIVE_TTS_MODEL)
}

pub fn default_image_to_text_priority_chain_ids() -> &'static [&'static str] {
    DEFAULT_IMAGE_TO_TEXT_PRIORITY_CHAIN_IDS
}

pub fn default_text_to_text_priority_chain_ids() -> &'static [&'static str] {
    DEFAULT_TEXT_TO_TEXT_PRIORITY_CHAIN_IDS
}

/// Get all models including dynamically fetched Ollama models.
#[cfg(not(feature = "recorder-worker"))]
pub fn get_all_models_with_ollama() -> Vec<ModelConfig> {
    let custom_models = crate::APP
        .lock()
        .ok()
        .map(|app| app.config.custom_models.clone())
        .unwrap_or_default();
    let mut models = get_all_models_with_custom(&custom_models);
    sort_models_for_display(&mut models);
    models
}

#[cfg(test)]
thread_local! {
    /// Merged catalogs built on this thread, so tests can bound per-frame work.
    pub(crate) static CATALOG_BUILDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Every model this app can route to right now.
///
/// Four sources, merged in one place: the compiled catalog, the user's own
/// definitions, a local Ollama scan, and the signed availability feed. Keeping
/// the merge here is the point -- a caller that assembled its own view would
/// silently miss whichever source was added last, which is exactly what happened
/// to the feed.
pub fn get_all_models_with_custom(
    custom_models: &[crate::config::types::CustomModelDefinition],
) -> Vec<ModelConfig> {
    #[cfg(test)]
    CATALOG_BUILDS.with(|builds| builds.set(builds.get() + 1));
    let mut models: Vec<ModelConfig> = ALL_MODELS.iter().cloned().collect();

    models.extend(
        custom_models
            .iter()
            .filter_map(custom_model_definition_to_config),
    );

    models.extend(ollama::cached_models());

    #[cfg(not(feature = "recorder-worker"))]
    {
        if let Some(feed) = crate::model_feed::store::cached() {
            crate::model_feed::store::project_provider_inventory(&mut models, &feed);
        }
        let discovered = crate::model_feed::store::discovered_models();
        extend_unique_endpoint_models(&mut models, discovered);
    }

    models
}

#[cfg(not(feature = "recorder-worker"))]
fn extend_unique_endpoint_models(
    models: &mut Vec<ModelConfig>,
    incoming: impl IntoIterator<Item = ModelConfig>,
) {
    for model in incoming {
        let duplicate = models.iter().any(|existing| {
            existing.id == model.id
                || (existing.provider == model.provider && existing.full_name == model.full_name)
        });
        if !duplicate {
            models.push(model);
        }
    }
}

pub fn custom_model_definition_to_config(
    custom: &crate::config::types::CustomModelDefinition,
) -> Option<ModelConfig> {
    let id = custom.id.trim();
    let provider = custom.provider.trim();
    let full_name = custom.full_name.trim();
    if id.is_empty() || provider.is_empty() || full_name.is_empty() {
        return None;
    }

    let model_type = match custom.model_type {
        crate::config::types::CustomModelType::Text => ModelType::Text,
        crate::config::types::CustomModelType::Vision => ModelType::Vision,
    };
    let display_name = if custom.display_name.trim().is_empty() {
        full_name
    } else {
        custom.display_name.trim()
    };

    Some(ModelConfig {
        id: id.to_string(),
        provider: provider.to_string(),
        name_vi: display_name.to_string(),
        name_ko: display_name.to_string(),
        name_en: display_name.to_string(),
        full_name: full_name.to_string(),
        model_type,
        enabled: custom.enabled,
        #[cfg(not(feature = "recorder-worker"))]
        quota_limit_vi: custom.quota_vi.clone(),
        #[cfg(not(feature = "recorder-worker"))]
        quota_limit_ko: custom.quota_ko.clone(),
        #[cfg(not(feature = "recorder-worker"))]
        quota_limit_en: custom.quota_en.clone(),
        #[cfg(not(feature = "recorder-worker"))]
        source: ModelSource::User,
        supports_search_override: custom.supports_search,
        search_tool_enabled_by_default: false,
        intelligence_tier: None,
        typical_latency_ms: None,
        performance_source: None,
    })
}

/// Check if a provider endpoint supports search capabilities.
pub fn model_supports_search_by_provider_and_name(provider: &str, full_name: &str) -> bool {
    get_all_models()
        .iter()
        .find(|model| model.provider == provider && model.full_name == full_name)
        .and_then(|model| model.supports_search_override)
        .unwrap_or(false)
}

/// Whether the ordinary text adapter can honor this model's explicit search request.
pub fn model_supports_text_search(model: &ModelConfig) -> bool {
    model.model_type == ModelType::Text
        && matches!(model.provider.as_str(), "google" | "groq")
        && model.supports_search_override.unwrap_or_else(|| {
            model_supports_search_by_provider_and_name(&model.provider, &model.full_name)
        })
}

#[cfg(all(test, not(feature = "recorder-worker")))]
fn model_supports_search_by_id_with_custom(
    id: &str,
    custom_models: &[crate::config::types::CustomModelDefinition],
) -> bool {
    if let Some(conf) = get_model_by_id_with_custom(id, custom_models) {
        if let Some(supports_search) = conf.supports_search_override {
            return supports_search;
        }
        return model_supports_search_by_provider_and_name(&conf.provider, &conf.full_name);
    }

    false
}
