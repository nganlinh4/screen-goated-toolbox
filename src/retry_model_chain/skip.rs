//! Why the chain passed over a model without sending anything, in the
//! user's terms. The reasons are the strings [`super::preflight_skip_reason`]
//! and [`super::claim_model_attempt`] return; this module owns reading them.

use std::time::Duration;

use super::MODEL_TOKEN_BUDGET;
use super::cooldown::{ModelCooldownKind, PROBE_IN_FLIGHT};
use crate::user_failure::{FailureKind, UserFailure};

/// The failure a skip reason stands for. A benched model reports the cause
/// that benched it and, while that cause clears by itself, when it is free.
pub fn skip_failure(reason: &str) -> UserFailure {
    // "<marker>:<model id>:<seconds>s"; a model id may itself contain ':'.
    let marker = reason.split(':').next().unwrap_or_default();
    let wait = reason
        .rsplit_once(':')
        .and_then(|(_, wait)| wait.strip_suffix('s')?.parse().ok())
        .map(Duration::from_secs);
    let benched = if marker == MODEL_TOKEN_BUDGET {
        Some((FailureKind::RateLimited, wait))
    } else if marker == PROBE_IN_FLIGHT {
        Some((FailureKind::BadResponse, Some(Duration::ZERO)))
    } else {
        ModelCooldownKind::ALL
            .into_iter()
            .find(|kind| kind.reason() == marker)
            .map(|kind| {
                let kind = kind.failure_kind();
                (kind, wait.filter(|_| kind.is_transient()))
            })
    };
    match benched {
        Some((kind, retry_after)) => UserFailure {
            kind,
            provider: None,
            model: None,
            retry_after,
            detail: reason.to_string(),
            connection_lost: false,
        },
        None => UserFailure::from_text(reason),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn benched_models_say_why_and_until_when() {
        let rate = skip_failure("MODEL_RATE_LIMIT_COOLDOWN:groq-x:287s");
        assert_eq!(rate.kind, FailureKind::RateLimited);
        assert_eq!(rate.retry_after, Some(Duration::from_secs(287)));
        let rate = rate.at("groq", Some("Llama"));
        assert_eq!(
            rate.text("en", None),
            (
                "Llama is rate-limited".to_string(),
                "Available again in about 5 min. Choose another model meanwhile.".to_string()
            )
        );

        let budget = skip_failure("MODEL_TOKEN_BUDGET:custom:model:12s");
        assert_eq!(budget.kind, FailureKind::RateLimited);
        assert_eq!(budget.retry_after, Some(Duration::from_secs(12)));

        let timeout = skip_failure("MODEL_TIMEOUT_COOLDOWN:m:60s").at("google", Some("Flash"));
        assert_eq!(
            timeout.sentence("en", None),
            "Flash is paused after recent failures. Available again in about 1 min."
        );

        let billing = skip_failure("MODEL_BILLING_COOLDOWN:m:21000s");
        assert_eq!(billing.kind, FailureKind::QuotaExhausted);
        assert_eq!(billing.retry_after, None);
        let probe = skip_failure("MODEL_COOLDOWN_PROBE_IN_FLIGHT:m").at("groq", Some("Qwen"));
        assert!(
            probe
                .sentence("en", None)
                .ends_with("Available again in a moment.")
        );
    }

    #[test]
    fn settings_skips_name_the_provider_and_model() {
        let disabled = skip_failure("PROVIDER_DISABLED:google");
        assert_eq!(disabled.kind, FailureKind::ProviderDisabled);
        assert_eq!(
            disabled.text("en", None).0,
            "Gemini is turned off in Settings"
        );
        assert_eq!(
            skip_failure("NO_API_KEY:groq").text("en", None).0,
            "You haven't entered a Groq API key!"
        );
        assert_eq!(
            skip_failure("Model config not found: retired-model").kind,
            FailureKind::ModelUnavailable
        );
        for lang in ["en", "ko", "vi"] {
            for reason in [
                "MODEL_RATE_LIMIT_COOLDOWN:m:30s",
                "MODEL_INVALID_RESPONSE_COOLDOWN:m:15s",
                "PROVIDER_DISABLED:openrouter",
            ] {
                let text = skip_failure(reason)
                    .at("openrouter", Some("M"))
                    .sentence(lang, None);
                assert!(
                    !text.contains('{') && !text.contains("MODEL_"),
                    "{lang}: {text}"
                );
            }
        }
    }
}
