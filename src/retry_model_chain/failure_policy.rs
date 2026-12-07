//! What the retry chain does with one failed attempt: try another model,
//! pass over the provider's other models, or bench the model for a while.
//! Every decision starts from the shared [`FailureKind`], so the badge the
//! user sees and the fallback the chain takes always agree.

use crate::user_failure::{FailureKind, failure_kind, http_status, kind_of_text};

/// One failed attempt, classified once for every retry decision.
#[derive(Clone, Debug)]
pub struct ChainFailure {
    kind: FailureKind,
    /// The whole error chain in lowercase, for the few facts a kind leaves
    /// open (how wide a quota is, a provider-reported wait).
    text: String,
}

/// How long the circuit breaker benches a model after a failure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CooldownCause {
    RateLimit,
    Timeout,
    Unavailable,
    Billing,
    InvalidResponse,
}

impl ChainFailure {
    pub fn of_error(error: &anyhow::Error) -> Self {
        Self {
            kind: failure_kind(error),
            text: format!("{error:#}").to_ascii_lowercase(),
        }
    }

    pub fn of_text(text: &str) -> Self {
        let text = text.to_ascii_lowercase();
        Self {
            kind: kind_of_text(&text),
            text,
        }
    }

    pub(super) fn text(&self) -> &str {
        &self.text
    }

    /// Whether another model can succeed where this one failed. A blocked
    /// prompt is not resent elsewhere, and a failure on this computer
    /// follows the request to every model.
    pub fn advances_chain(&self) -> bool {
        match self.kind {
            FailureKind::ContentBlocked
            | FailureKind::MicrophoneUnavailable
            | FailureKind::AudioOutputUnavailable
            | FailureKind::DiskFull
            | FailureKind::FileAccessDenied
            | FailureKind::DownloadDamaged => false,
            FailureKind::Other => self.other_is_model_scoped(),
            _ => true,
        }
    }

    /// Whether every model of the same provider fails this request the same
    /// way: its key, its switch in Settings, its account balance, the
    /// region, or a connection that never reached it. A model-level refusal
    /// (403 on one model, a per-model quota) leaves its siblings eligible.
    pub fn blocks_provider(&self) -> bool {
        match self.kind {
            FailureKind::MissingKey
            | FailureKind::InvalidKey
            | FailureKind::ProviderDisabled
            | FailureKind::RegionUnsupported
            | FailureKind::Offline => true,
            FailureKind::QuotaExhausted => self.account_wide_quota(),
            _ => self.text.contains("structured_output_rejected"),
        }
    }

    /// Whether waiting alone can clear it, so an in-place retry may help: a
    /// per-minute quota window reopens, a used-up balance or a zero
    /// allowance never does.
    pub(crate) fn reopens_by_itself(&self) -> bool {
        match self.kind {
            FailureKind::QuotaExhausted => !self.account_wide_quota() && !self.zero_allowance(),
            kind => kind.is_transient(),
        }
    }

    pub(super) fn cooldown(&self) -> Option<CooldownCause> {
        match self.kind {
            FailureKind::RateLimited => Some(CooldownCause::RateLimit),
            FailureKind::QuotaExhausted if self.account_wide_quota() || self.zero_allowance() => {
                Some(CooldownCause::Billing)
            }
            FailureKind::QuotaExhausted => Some(CooldownCause::RateLimit),
            FailureKind::Timeout => Some(CooldownCause::Timeout),
            FailureKind::Offline if self.has(&["timeout", "timed out"]) => {
                Some(CooldownCause::Timeout)
            }
            // A 404 about something other than the model (a file, a route)
            // says nothing about the model itself.
            FailureKind::ModelUnavailable if self.has(&["model", "deployment"]) => {
                Some(CooldownCause::Unavailable)
            }
            FailureKind::ProviderOutage => Some(CooldownCause::InvalidResponse),
            // A reply cut at the output limit is the request's size, not the model's health.
            FailureKind::BadResponse if !self.text.contains("completion token limit") => {
                Some(CooldownCause::InvalidResponse)
            }
            _ => None,
        }
    }

    fn has(&self, markers: &[&str]) -> bool {
        markers.iter().any(|marker| self.text.contains(marker))
    }

    /// The account's balance or spending allowance, shared by every model.
    fn account_wide_quota(&self) -> bool {
        http_status(&self.text) == Some(402)
            || self.has(&[
                "insufficient_quota",
                "payment required",
                "insufficient credit",
                "insufficient funds",
                "out of credits",
                "credit balance is too low",
                "spending limit",
            ])
    }

    /// A plan with no allowance at all for this model ("limit: 0").
    fn zero_allowance(&self) -> bool {
        self.text.match_indices("limit: 0").any(|(index, marker)| {
            !self.text[index + marker.len()..]
                .chars()
                .next()
                .is_some_and(|next| next.is_ascii_digit() || next == '.')
        })
    }

    /// An unclassified failure another model may avoid: a rejected request
    /// shape, a dropped stream, or a model-specific refusal.
    fn other_is_model_scoped(&self) -> bool {
        if http_status(&self.text)
            .is_some_and(|status| matches!(status, 400 | 409 | 422 | 425) || status >= 500)
        {
            return true;
        }
        self.has(&[
            "peer disconnected",
            "connection reset",
            "connection aborted",
            "connection closed",
            "broken pipe",
            "not found",
            "unsupported",
            "not support",
        ])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(text: &str) -> ChainFailure {
        ChainFailure::of_text(text)
    }

    #[test]
    fn a_blocked_prompt_is_not_resent_and_does_not_bench_the_model() {
        for blocked in [
            "PROVIDER_RESPONSE_INVALID:Provider blocked response: SAFETY",
            "PROVIDER_RESPONSE_INVALID:Provider completion did not succeed: \"SAFETY\"",
            "PROVIDER_RESPONSE_INVALID:Provider completion did not succeed: \"content_filter\"",
            "OpenRouter API Error HTTP 403: Your input was flagged for \"violence\"",
        ] {
            let failure = of(blocked);
            assert_eq!(failure.kind, FailureKind::ContentBlocked, "{blocked}");
            assert!(!failure.advances_chain(), "{blocked}");
            assert!(!failure.blocks_provider(), "{blocked}");
            assert_eq!(failure.cooldown(), None, "{blocked}");
        }
    }

    #[test]
    fn an_account_balance_blocks_the_provider_but_a_model_quota_does_not() {
        let balance = of("OpenRouter API Error HTTP 402: Payment required");
        assert!(balance.advances_chain() && balance.blocks_provider());
        assert_eq!(balance.cooldown(), Some(CooldownCause::Billing));
        let openai = anyhow::Error::new(crate::user_failure::ProviderError {
            provider: Some("groq"),
            http_status: Some(429),
            code: Some("insufficient_quota".into()),
            message: "You exceeded your current quota".into(),
            ..Default::default()
        })
        .context("Groq API HTTP 429: You exceeded your current quota");
        let openai = ChainFailure::of_error(&openai);
        assert_eq!(openai.kind, FailureKind::QuotaExhausted);
        assert!(openai.blocks_provider() && !openai.reopens_by_itself());

        let per_model = of(
            "Gemini API HTTP 429 RESOURCE_EXHAUSTED: Quota exceeded for metric: generate_content_free_tier_requests, limit: 15. Please retry in 32s",
        );
        assert_eq!(per_model.kind, FailureKind::QuotaExhausted);
        assert!(per_model.advances_chain() && !per_model.blocks_provider());
        assert!(per_model.reopens_by_itself());
        assert_eq!(per_model.cooldown(), Some(CooldownCause::RateLimit));

        let no_allowance = of(
            "Gemini API HTTP 429 RESOURCE_EXHAUSTED: Quota exceeded for metric: x, limit: 0, model: gemini-pro",
        );
        assert!(!no_allowance.blocks_provider() && !no_allowance.reopens_by_itself());
        assert_eq!(no_allowance.cooldown(), Some(CooldownCause::Billing));
    }

    #[test]
    fn blocks_provider_only_for_provider_wide_failures() {
        for raw in [
            "OpenRouter API Error HTTP 402: Payment required to access this resource.",
            "credit balance is too low",
            "NO_API_KEY:groq",
            "INVALID_API_KEY",
            "PROVIDER_DISABLED:google",
            "Groq transport error: PROVIDER_TRANSPORT_UNAVAILABLE: timeout: send request",
            "STRUCTURED_OUTPUT_REJECTED:google:HTTP 400 INVALID_ARGUMENT",
        ] {
            assert!(of(raw).blocks_provider(), "{raw}");
        }
        for raw in [
            "Error 429: quota exceeded, please retry",
            // A 403 can refuse one model while its siblings work.
            "request failed with status code 403",
            "request failed with status code 404",
            "Groq transport error: timeout: receive response",
            "Groq transport error: timeout: receive body",
            "Groq transport error: timeout: global",
        ] {
            assert!(!of(raw).blocks_provider(), "{raw}");
        }
    }

    #[test]
    fn a_model_level_refusal_leaves_sibling_models_eligible() {
        let forbidden = of("Groq API HTTP 403: Model blocked at the organization level");
        assert_eq!(forbidden.kind, FailureKind::AccessDenied);
        assert!(forbidden.advances_chain() && !forbidden.blocks_provider());
        let region = of("Gemini API HTTP 400: User location is not supported for the API use.");
        assert!(region.advances_chain() && region.blocks_provider());
        let disabled = of("PROVIDER_DISABLED:google");
        assert!(disabled.advances_chain() && disabled.blocks_provider());
    }

    #[test]
    fn oversized_requests_fall_back_without_benching_the_model() {
        let limit = of("PROVIDER_REQUEST_LIMIT:Groq API HTTP 429: Request too large for model");
        assert_eq!(limit.kind, FailureKind::InputTooLarge);
        assert!(limit.advances_chain() && !limit.blocks_provider());
        assert_eq!(limit.cooldown(), None);
    }

    #[test]
    fn cooldowns_follow_the_failure_kind() {
        assert_eq!(
            of("vision API HTTP 429: quota exceeded").cooldown(),
            Some(CooldownCause::RateLimit)
        );
        assert_eq!(
            of("vision API HTTP 503").cooldown(),
            Some(CooldownCause::InvalidResponse)
        );
        assert_eq!(
            of("API HTTP 404: Model example is archived and unavailable").cooldown(),
            Some(CooldownCause::Unavailable)
        );
        assert_eq!(of("API HTTP 404: file not found").cooldown(), None);
        assert_eq!(
            of("Groq transport error: PROVIDER_TRANSPORT_UNAVAILABLE: timeout: connect").cooldown(),
            Some(CooldownCause::Timeout)
        );
        assert_eq!(
            of("PROVIDER_RESPONSE_INVALID:Provider completion token limit reached").cooldown(),
            None
        );
    }

    #[test]
    fn local_and_unknown_failures_stay_with_the_request() {
        for stays in ["Cancelled", "Missing image context", "Failed to load image"] {
            assert!(!of(stays).advances_chain(), "{stays}");
        }
        for moves in [
            "request failed with status code 422",
            "connection reset by peer",
            "EMPTY_MODEL_RESPONSE:model",
        ] {
            assert!(of(moves).advances_chain(), "{moves}");
        }
    }

    #[test]
    fn failure_policy_matches_shared_fixture() {
        let fixture: serde_json::Value = serde_json::from_str(include_str!(
            "../../parity-fixtures/preset-system/retry-runtime.json"
        ))
        .unwrap();
        for case in fixture["retry_circuit"]["failure_policy_cases"]
            .as_array()
            .unwrap()
        {
            let error = case["error"].as_str().unwrap();
            let failure = of(error);
            assert_eq!(
                failure.advances_chain(),
                case["advances_chain"].as_bool().unwrap(),
                "{error}"
            );
            assert_eq!(
                failure.blocks_provider(),
                case["blocks_provider"].as_bool().unwrap(),
                "{error}"
            );
            let cooldown = match failure.cooldown() {
                None => "",
                Some(CooldownCause::RateLimit) => "rate_limit",
                Some(CooldownCause::Timeout) => "timeout",
                Some(CooldownCause::Unavailable) => "unavailable",
                Some(CooldownCause::Billing) => "billing",
                Some(CooldownCause::InvalidResponse) => "invalid_response",
            };
            assert_eq!(cooldown, case["cooldown"].as_str().unwrap(), "{error}");
        }
    }
}
