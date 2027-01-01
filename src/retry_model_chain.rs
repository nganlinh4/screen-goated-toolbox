use crate::config::Config;
use crate::model_config::{
    ModelConfig, ModelType, get_all_models_with_custom, get_model_by_id_with_custom,
    model_is_non_llm, model_supports_text_search,
};
use std::collections::HashSet;
#[cfg(not(feature = "recorder-worker"))]
use std::time::Duration;

#[cfg(not(feature = "recorder-worker"))]
#[path = "retry_model_chain/audio.rs"]
mod audio;
#[cfg(not(feature = "recorder-worker"))]
#[path = "retry_model_chain/budget.rs"]
mod budget;
#[cfg(not(feature = "recorder-worker"))]
#[path = "retry_model_chain/cooldown.rs"]
mod cooldown;
#[cfg(not(feature = "recorder-worker"))]
#[path = "retry_model_chain/failure_policy.rs"]
mod failure_policy;
#[cfg(not(feature = "recorder-worker"))]
#[path = "retry_model_chain/skip.rs"]
mod skip;
#[cfg(not(feature = "recorder-worker"))]
pub(crate) use audio::{AudioRetryOrder, audio_request_timeouts};
#[cfg(not(feature = "recorder-worker"))]
pub use failure_policy::ChainFailure;
#[cfg(not(feature = "recorder-worker"))]
pub use skip::skip_failure;
#[cfg(not(feature = "recorder-worker"))]
mod priority_order;
#[cfg(not(feature = "recorder-worker"))]
pub(crate) use priority_order::{
    CHOSEN_MODEL_ROW, PresetRetryOrder, RetryOrder, editable_priority_order,
    normalized_chosen_after, split_priority_order,
};

#[cfg(not(feature = "recorder-worker"))]
const INTERACTIVE_DEFAULT_LATENCY_MS: u64 = 3_000;
#[cfg(not(feature = "recorder-worker"))]
const INTERACTIVE_REQUEST_BYTES_PER_SECOND: u64 = 262_144;
#[cfg(not(feature = "recorder-worker"))]
const MAX_INTERACTIVE_REQUEST_ALLOWANCE_MS: u64 = 3_000;
#[cfg(not(feature = "recorder-worker"))]
const INTERACTIVE_RESPONSE_START_LATENCY_MULTIPLIER: u64 = 3;
#[cfg(not(feature = "recorder-worker"))]
const INTERACTIVE_FIRST_TOKEN_LATENCY_MULTIPLIER: u64 = 2;
#[cfg(not(feature = "recorder-worker"))]
const INTERACTIVE_ATTEMPT_LATENCY_MULTIPLIER: u64 = 4;
#[cfg(not(feature = "recorder-worker"))]
const INTERACTIVE_CONNECT_TIMEOUT_MS: u64 = 5_000;
#[cfg(not(feature = "recorder-worker"))]
const INTERACTIVE_SEND_BASE_MS: u64 = 2_000;
#[cfg(not(feature = "recorder-worker"))]
const MAX_INTERACTIVE_SEND_TIMEOUT_MS: u64 = 10_000;
#[cfg(not(feature = "recorder-worker"))]
const MIN_INTERACTIVE_RESPONSE_START_MS: u64 = 2_500;
#[cfg(not(feature = "recorder-worker"))]
const MAX_INTERACTIVE_RESPONSE_START_MS: u64 = 15_000;
#[cfg(not(feature = "recorder-worker"))]
const MIN_INTERACTIVE_FIRST_TOKEN_MS: u64 = 3_000;
#[cfg(not(feature = "recorder-worker"))]
const MAX_INTERACTIVE_FIRST_TOKEN_MS: u64 = 8_000;
#[cfg(not(feature = "recorder-worker"))]
const MIN_INTERACTIVE_ATTEMPT_TIMEOUT_MS: u64 = 5_000;
#[cfg(not(feature = "recorder-worker"))]
const MAX_INTERACTIVE_ATTEMPT_TIMEOUT_MS: u64 = 30_000;
/// A model that searches the web reads pages before its first word: 3.5 to 6 s
/// where the same model needs one second without.
#[cfg(not(feature = "recorder-worker"))]
const WEB_SEARCH_ALLOWANCE_MS: u64 = 10_000;
const UNBENCHMARKED_FEED_QUALITY_TIER: u8 = 4;

#[cfg(not(feature = "recorder-worker"))]
use cooldown::model_cooldown_skip_reason;
#[cfg(not(feature = "recorder-worker"))]
pub use cooldown::{
    claim_model_attempt, is_model_resting, record_chain_failure, record_model_failure,
    record_model_success, release_model_probe,
};

/// A model whose provider reported too few tokens left this minute.
#[cfg(not(feature = "recorder-worker"))]
const MODEL_TOKEN_BUDGET: &str = "MODEL_TOKEN_BUDGET";

/// Stores the token balance a provider reported for one endpoint.
///
/// Only the per-minute token window is tracked; request-count windows are far
/// larger than a single call and are already handled by the cooldown.
#[cfg(not(feature = "recorder-worker"))]
pub fn record_token_budget(provider: &str, api_model: &str, headers: &ureq::http::HeaderMap) {
    // Counts are plain integers; only the reset carries a duration suffix.
    let count =
        |name: &str| -> Option<u32> { headers.get(name)?.to_str().ok()?.trim().parse().ok() };
    let reset = headers
        .get("x-ratelimit-reset-tokens")
        .and_then(|value| value.to_str().ok())
        .and_then(cooldown::parse_duration_seconds)
        .and_then(|seconds| Duration::try_from_secs_f64(seconds).ok());
    let (Some(limit), Some(remaining), Some(reset)) = (
        count("x-ratelimit-limit-tokens"),
        count("x-ratelimit-remaining-tokens"),
        reset,
    ) else {
        return;
    };
    budget::record(&budget_key(provider, api_model), limit, remaining, reset);
}

/// Key a token budget by the exact provider-qualified endpoint.
#[cfg(not(feature = "recorder-worker"))]
fn budget_key(provider: &str, api_model: &str) -> String {
    format!("{}:{}", provider.trim(), api_model.trim())
}

#[cfg(not(feature = "recorder-worker"))]
#[path = "retry_model_chain/workload.rs"]
mod workload;
#[cfg(not(feature = "recorder-worker"))]
pub use workload::InteractiveRequestWorkload;

#[cfg(not(feature = "recorder-worker"))]
pub fn interactive_request_timeouts(
    model_id: &str,
    config: &Config,
    workload: InteractiveRequestWorkload,
) -> crate::api::client::RequestTimeouts {
    let mut timeouts = request_timeouts_from_latency(
        model_latency_ms(model_id, config),
        workload.encoded_request_bytes,
    );
    // Large structured replies may be buffered before their first usable
    // chunk. Input transfer time alone does not cover response generation.
    let generation = Duration::from_millis(
        workload
            .expected_response_bytes
            .saturating_mul(1000)
            .div_ceil(1024)
            .min(MAX_INTERACTIVE_ATTEMPT_TIMEOUT_MS),
    );
    timeouts.total = (timeouts.total + generation)
        .min(Duration::from_millis(MAX_INTERACTIVE_ATTEMPT_TIMEOUT_MS));
    timeouts.response_start = (timeouts.response_start + generation).min(timeouts.total);
    timeouts.first_token = (timeouts.first_token + generation).min(timeouts.total);
    if workload.searches_web {
        let search = Duration::from_millis(WEB_SEARCH_ALLOWANCE_MS);
        timeouts.total += search;
        timeouts.response_start += search;
        timeouts.first_token += search;
    }
    timeouts
}

#[cfg(not(feature = "recorder-worker"))]
fn model_latency_ms(model_id: &str, config: &Config) -> u64 {
    get_model_by_id_with_custom(model_id, &config.custom_models)
        .and_then(|model| model.typical_latency_ms)
        .map(u64::from)
        .unwrap_or(INTERACTIVE_DEFAULT_LATENCY_MS)
}

#[cfg(not(feature = "recorder-worker"))]
fn request_allowance_ms(encoded_request_bytes: u64) -> u64 {
    encoded_request_bytes
        .saturating_mul(1_000)
        .div_ceil(INTERACTIVE_REQUEST_BYTES_PER_SECOND)
        .min(MAX_INTERACTIVE_REQUEST_ALLOWANCE_MS)
}

#[cfg(not(feature = "recorder-worker"))]
fn request_timeouts_from_latency(
    latency_ms: u64,
    encoded_request_bytes: u64,
) -> crate::api::client::RequestTimeouts {
    let request_ms = request_allowance_ms(encoded_request_bytes);
    let total_ms = latency_ms
        .saturating_mul(INTERACTIVE_ATTEMPT_LATENCY_MULTIPLIER)
        .saturating_add(request_ms)
        .clamp(
            MIN_INTERACTIVE_ATTEMPT_TIMEOUT_MS,
            MAX_INTERACTIVE_ATTEMPT_TIMEOUT_MS,
        );
    let total = Duration::from_millis(total_ms);
    crate::api::client::RequestTimeouts {
        connect: Duration::from_millis(INTERACTIVE_CONNECT_TIMEOUT_MS).min(total),
        send: Duration::from_millis(
            INTERACTIVE_SEND_BASE_MS
                .saturating_add(request_ms)
                .min(MAX_INTERACTIVE_SEND_TIMEOUT_MS),
        )
        .min(total),
        response_start: Duration::from_millis(
            latency_ms
                .saturating_mul(INTERACTIVE_RESPONSE_START_LATENCY_MULTIPLIER)
                .saturating_add(request_ms)
                .clamp(
                    MIN_INTERACTIVE_RESPONSE_START_MS,
                    MAX_INTERACTIVE_RESPONSE_START_MS,
                ),
        )
        .min(total),
        first_token: Duration::from_millis(
            latency_ms
                .saturating_mul(INTERACTIVE_FIRST_TOKEN_LATENCY_MULTIPLIER)
                .clamp(
                    MIN_INTERACTIVE_FIRST_TOKEN_MS,
                    MAX_INTERACTIVE_FIRST_TOKEN_MS,
                ),
        )
        .min(total),
        total,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RetryChainKind {
    #[cfg(not(feature = "recorder-worker"))]
    ImageToText,
    TextToText,
}

impl RetryChainKind {
    #[cfg(not(feature = "recorder-worker"))]
    pub fn from_block_type(block_type: &str) -> Option<Self> {
        match block_type {
            "image" => Some(Self::ImageToText),
            "text" => Some(Self::TextToText),
            _ => None,
        }
    }

    pub fn target_model_type(self) -> ModelType {
        match self {
            #[cfg(not(feature = "recorder-worker"))]
            Self::ImageToText => ModelType::Vision,
            Self::TextToText => ModelType::Text,
        }
    }

    pub fn configured_chain(self, config: &Config) -> &[String] {
        match self {
            #[cfg(not(feature = "recorder-worker"))]
            Self::ImageToText => &config.model_priority_chains.image_to_text,
            Self::TextToText => &config.model_priority_chains.text_to_text,
        }
    }

    pub fn adaptive_enabled(self, config: &Config) -> bool {
        match self {
            #[cfg(not(feature = "recorder-worker"))]
            Self::ImageToText => config.adaptive_model_priority.image_to_text,
            Self::TextToText => config.adaptive_model_priority.text_to_text,
        }
    }

    pub fn live_overrides(self, config: &Config) -> &crate::config::types::LiveModelOverrides {
        match self {
            #[cfg(not(feature = "recorder-worker"))]
            Self::ImageToText => &config.adaptive_model_priority.image_to_text_overrides,
            Self::TextToText => &config.adaptive_model_priority.text_to_text_overrides,
        }
    }

    /// The chain to actually walk, with eligible availability-feed models
    /// interleaved below the protected authored prefix by quality-adjusted latency.
    ///
    /// The feed can lengthen the fallback but cannot displace the configured
    /// leading choices. With no feed, no
    /// credential, or the provider disabled, this is the configured chain unchanged.
    pub fn effective_chain(self, config: &Config) -> Vec<String> {
        let configured = self.configured_chain(config);
        if !self.adaptive_enabled(config) {
            return configured.to_vec();
        }
        self.adaptive_chain(config, configured, self.live_overrides(config))
    }

    /// Resolves an adaptive chain from editor-owned rows without cloning the
    /// rest of [`Config`]. The priority UI holds those rows mutably, while feed
    /// eligibility and model ranks still come from the same frame's config.
    pub(crate) fn adaptive_chain(
        self,
        config: &Config,
        configured: &[String],
        overrides: &crate::config::types::LiveModelOverrides,
    ) -> Vec<String> {
        let wanted = self.target_model_type();
        let configured =
            crate::model_feed::store::reconcile_configured_chain(config, wanted, configured);
        let offered = crate::model_feed::store::offered_models(config, wanted);
        let offered_ids: Vec<String> = offered.iter().map(|(id, _)| id.clone()).collect();
        if offered_ids.is_empty() {
            configured
        } else {
            let rank_for = |id: &str| {
                let model =
                    crate::model_config::get_model_by_id_with_custom(id, &config.custom_models);
                candidate_rank(model.as_ref(), &offered, id)
            };
            let protected = crate::model_feed::protected_local_leaders(wanted);
            #[cfg(not(feature = "recorder-worker"))]
            if configured.iter().any(|row| row == CHOSEN_MODEL_ROW) {
                return priority_order::merge_priority_rows(
                    configured,
                    &offered_ids,
                    overrides,
                    protected,
                    rank_for,
                );
            }
            crate::model_feed::merge_into_chain_with_overrides(
                &configured,
                &offered_ids,
                &overrides.pinned,
                &overrides.excluded,
                protected,
                rank_for,
            )
        }
    }
}

fn candidate_rank(
    model: Option<&ModelConfig>,
    offered: &[(String, u32)],
    id: &str,
) -> crate::model_feed::CandidateRank {
    crate::model_feed::CandidateRank {
        // A live-only model has operational evidence but no durable
        // cross-provider catalog benchmark yet. Tier 4 keeps it
        // useful without inventing premium quality evidence.
        quality_tier: model
            .and_then(|model| model.intelligence_tier)
            .unwrap_or(UNBENCHMARKED_FEED_QUALITY_TIER),
        latency_ms: offered
            .iter()
            .find_map(|(offered_id, latency)| (offered_id == id).then_some(*latency))
            .or_else(|| model.and_then(|model| model.typical_latency_ms))
            .unwrap_or(u32::MAX),
    }
}

pub fn provider_is_available(provider: &str, config: &Config) -> bool {
    provider_preflight_skip_reason(provider, config).is_none()
}

/// Why no request can go to `provider` now: switched off in Settings, or no key.
pub(crate) fn provider_preflight_skip_reason(provider: &str, config: &Config) -> Option<String> {
    let (enabled, environment, saved) = match provider {
        "groq" => (config.use_groq, "GROQ_API_KEY", &config.api_key),
        "google" | "gemini-live" => (config.use_gemini, "GEMINI_API_KEY", &config.gemini_api_key),
        "openrouter" => (
            config.use_openrouter,
            "OPENROUTER_API_KEY",
            &config.openrouter_api_key,
        ),
        "nvidia" => (config.use_nvidia, "NVIDIA_API_KEY", &config.nvidia_api_key),
        "ollama" => {
            return (!config.use_ollama).then(|| "PROVIDER_DISABLED:ollama".to_string());
        }
        "google-gtx" | "qrserver" | "taalas" | "local" => return None,
        _ => return Some(format!("Provider {provider} is disabled.")),
    };
    if !enabled {
        Some(format!("PROVIDER_DISABLED:{provider}"))
    } else if !credential_present(environment, saved) {
        Some(format!("NO_API_KEY:{provider}"))
    } else {
        None
    }
}

fn credential_present(environment: &str, saved: &str) -> bool {
    !crate::api::provider_credentials::resolve(environment, saved).is_empty()
}

/// Why this model should be passed over for the request about to be made.
pub fn preflight_skip_reason(
    model_id: &str,
    provider: &str,
    config: &Config,
    blocked_providers: &HashSet<String>,
) -> Option<String> {
    #[cfg(not(feature = "recorder-worker"))]
    if let Some(reason) = model_cooldown_skip_reason(model_id) {
        return Some(reason);
    }
    // Only a known exhausted window blocks admission; image and output costs are
    // provider-owned and must not be inferred from an output ceiling.
    #[cfg(not(feature = "recorder-worker"))]
    if let Some(model) = get_model_by_id_with_custom(model_id, &config.custom_models)
        && let Some(wait) = budget::shortfall(&budget_key(&model.provider, &model.full_name), 1)
    {
        return Some(format!(
            "{MODEL_TOKEN_BUDGET}:{model_id}:{}s",
            wait.as_secs().max(1)
        ));
    }
    if blocked_providers.contains(provider) {
        return Some(format!("Provider {} is unavailable for retry.", provider));
    }

    if let Some(reason) = provider_preflight_skip_reason(provider, config) {
        return Some(reason);
    }

    if get_model_by_id_with_custom(model_id, &config.custom_models).is_none() {
        return Some(format!("Model config not found: {}", model_id));
    }

    None
}

pub fn resolve_next_retry_model(
    current_model_id: &str,
    failed_model_ids: &[String],
    blocked_providers: &HashSet<String>,
    chain_kind: RetryChainKind,
    must_support_search: bool,
    config: &Config,
) -> Option<ModelConfig> {
    resolve_next_configured_model(
        current_model_id,
        failed_model_ids,
        blocked_providers,
        chain_kind,
        must_support_search,
        config,
    )
    .or_else(|| {
        resolve_auto_retry_model(
            current_model_id,
            failed_model_ids,
            blocked_providers,
            chain_kind,
            must_support_search,
            config,
        )
    })
}

pub fn resolve_next_configured_model(
    current_model_id: &str,
    failed_model_ids: &[String],
    blocked_providers: &HashSet<String>,
    chain_kind: RetryChainKind,
    must_support_search: bool,
    config: &Config,
) -> Option<ModelConfig> {
    let chain = chain_kind.effective_chain(config);
    resolve_configured_candidates(
        &chain,
        current_model_id,
        failed_model_ids,
        blocked_providers,
        chain_kind,
        must_support_search,
        config,
    )
}

fn resolve_configured_candidates(
    chain: &[String],
    current_model_id: &str,
    failed_model_ids: &[String],
    blocked_providers: &HashSet<String>,
    chain_kind: RetryChainKind,
    must_support_search: bool,
    config: &Config,
) -> Option<ModelConfig> {
    for candidate_id in chain {
        if candidate_id == current_model_id
            || failed_model_ids
                .iter()
                .any(|failed_id| failed_id == candidate_id)
        {
            continue;
        }

        let Some(model) = get_model_by_id_with_custom(candidate_id, &config.custom_models) else {
            continue;
        };

        if is_retry_candidate_compatible(
            &model,
            &chain_kind.target_model_type(),
            must_support_search,
            blocked_providers,
            config,
        ) {
            return Some(model);
        }
    }
    None
}

/// Picks a model outside the exhausted chain. The user's Live exclusions still
/// apply, and the candidate the adaptive merge would rank first wins, so
/// listing order never decides which fallback runs.
fn resolve_auto_retry_model(
    current_model_id: &str,
    failed_model_ids: &[String],
    blocked_providers: &HashSet<String>,
    chain_kind: RetryChainKind,
    must_support_search: bool,
    config: &Config,
) -> Option<ModelConfig> {
    let wanted = chain_kind.target_model_type();
    let excluded = &chain_kind.live_overrides(config).excluded;
    let offered = crate::model_feed::store::offered_models(config, wanted);
    let all_models: Vec<ModelConfig> = get_all_models_with_custom(&config.custom_models);
    let current_provider = get_model_by_id_with_custom(current_model_id, &config.custom_models)
        .map(|m| m.provider)
        .unwrap_or_default();
    let candidates = all_models.iter().filter(|model| {
        model.id != current_model_id
            && !failed_model_ids
                .iter()
                .any(|failed_id| failed_id == &model.id)
            && !excluded.iter().any(|excluded_id| excluded_id == &model.id)
            && is_retry_candidate_compatible(
                model,
                &wanted,
                must_support_search,
                blocked_providers,
                config,
            )
    });
    preferred_candidate(candidates, &current_provider, &offered).cloned()
}

/// Same provider first, then the order the adaptive merge uses, so a retry
/// never picks a fallback the chain itself would have ranked lower.
fn preferred_candidate<'a>(
    candidates: impl Iterator<Item = &'a ModelConfig> + Clone,
    current_provider: &str,
    offered: &[(String, u32)],
) -> Option<&'a ModelConfig> {
    let best = |same_provider: bool| {
        candidates
            .clone()
            .filter(|model| (model.provider == current_provider) == same_provider)
            .min_by_key(|model| candidate_rank(Some(model), offered, &model.id).preference_key())
    };
    best(true).or_else(|| best(false))
}

fn is_retry_candidate_compatible(
    model: &ModelConfig,
    current_model_type: &ModelType,
    must_support_search: bool,
    blocked_providers: &HashSet<String>,
    config: &Config,
) -> bool {
    (model.enabled
        || (model.provider == "nvidia"
            && crate::model_feed::store::is_authoritative(config)
            && crate::model_feed::store::runtime_allows_model(config, model)))
        && model.model_type == *current_model_type
        && crate::model_feed::store::runtime_allows_model(config, model)
        && !model_is_non_llm(&model.id)
        && !blocked_providers.contains(&model.provider)
        && provider_is_available(&model.provider, config)
        && (must_support_search || !model_requires_search_tool(model))
        && (!must_support_search || model_supports_text_search(model))
}

fn model_requires_search_tool(model: &ModelConfig) -> bool {
    model.search_tool_enabled_by_default
}

#[cfg(all(test, not(feature = "recorder-worker")))]
mod tests;

#[cfg(all(test, feature = "recorder-worker"))]
#[path = "retry_model_chain/worker_tests.rs"]
mod worker_tests;

#[cfg(all(test, not(feature = "recorder-worker")))]
#[path = "retry_model_chain/auto_retry_tests.rs"]
mod auto_retry_tests;
