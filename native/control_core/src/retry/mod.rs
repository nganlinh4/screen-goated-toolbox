//! Portable per-model cooldown and half-open probe state machine.

mod failure_policy;

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

pub use failure_policy::{
    ChainFailure, CooldownCause, FailureKind, ProviderError, failure_kind, http_status,
    kind_of_text,
};

/// Skip reason when a recovering model already has one probe request in flight.
pub const PROBE_IN_FLIGHT: &str = "MODEL_COOLDOWN_PROBE_IN_FLIGHT";

pub const MODEL_RATE_LIMIT_COOLDOWN: Duration = Duration::from_secs(300);
pub const MODEL_TIMEOUT_COOLDOWN: Duration = Duration::from_secs(60);
pub const MODEL_UNAVAILABLE_COOLDOWN: Duration = Duration::from_secs(6 * 60 * 60);
pub const MODEL_BILLING_COOLDOWN: Duration = Duration::from_secs(6 * 60 * 60);
pub const MODEL_INITIAL_FAILURE_COOLDOWN: Duration = Duration::from_secs(15);

const MAX_REPORTED_COOLDOWN: Duration = Duration::from_secs(6 * 60 * 60);
const MIN_REPORTED_COOLDOWN: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModelCooldownKind {
    RateLimit,
    FirstTimeout,
    SecondTimeout,
    InvalidResponse,
    Timeout,
    Unavailable,
    Billing,
}

impl ModelCooldownKind {
    pub fn duration(self) -> Duration {
        match self {
            Self::RateLimit => MODEL_RATE_LIMIT_COOLDOWN,
            Self::FirstTimeout | Self::SecondTimeout | Self::InvalidResponse => {
                MODEL_INITIAL_FAILURE_COOLDOWN
            }
            Self::Timeout => MODEL_TIMEOUT_COOLDOWN,
            Self::Unavailable => MODEL_UNAVAILABLE_COOLDOWN,
            Self::Billing => MODEL_BILLING_COOLDOWN,
        }
    }

    pub fn failure_kind(self) -> FailureKind {
        match self {
            Self::RateLimit => FailureKind::RateLimited,
            Self::FirstTimeout | Self::SecondTimeout | Self::Timeout => FailureKind::Timeout,
            Self::InvalidResponse => FailureKind::BadResponse,
            Self::Unavailable => FailureKind::ModelUnavailable,
            Self::Billing => FailureKind::QuotaExhausted,
        }
    }

    pub fn reason(self) -> &'static str {
        match self {
            Self::RateLimit => "MODEL_RATE_LIMIT_COOLDOWN",
            Self::FirstTimeout => "MODEL_FIRST_TIMEOUT_COOLDOWN",
            Self::InvalidResponse => "MODEL_INVALID_RESPONSE_COOLDOWN",
            Self::SecondTimeout | Self::Timeout => "MODEL_TIMEOUT_COOLDOWN",
            Self::Unavailable => "MODEL_UNAVAILABLE_COOLDOWN",
            Self::Billing => "MODEL_BILLING_COOLDOWN",
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum ModelCircuitState {
    Monitoring,
    Open {
        kind: ModelCooldownKind,
        until: Instant,
    },
    HalfOpen {
        kind: ModelCooldownKind,
    },
}

/// Thread-safe per-model circuit breaker table.
#[derive(Default)]
pub struct CooldownRegistry {
    circuits: Mutex<HashMap<String, ModelCircuitState>>,
}

impl CooldownRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn record_model_failure(&self, model_id: &str, error: &str) {
        self.record_chain_failure(model_id, &ChainFailure::of_text(error));
    }

    pub fn record_chain_failure(&self, model_id: &str, failure: &ChainFailure) {
        self.record_model_failure_at(model_id, failure, Instant::now());
    }

    pub fn record_model_failure_at(&self, model_id: &str, failure: &ChainFailure, now: Instant) {
        let Some(cause) = failure.cooldown() else {
            if let Ok(mut circuits) = self.circuits.lock()
                && let Some(ModelCircuitState::HalfOpen { .. }) = circuits.get(model_id)
            {
                circuits.remove(model_id);
            }
            return;
        };
        let cooldown_for = |kind: ModelCooldownKind| match kind {
            ModelCooldownKind::RateLimit => {
                reported_cooldown(failure.text()).unwrap_or_else(|| kind.duration())
            }
            other => other.duration(),
        };

        let Ok(mut circuits) = self.circuits.lock() else {
            return;
        };
        let state = circuits
            .entry(model_id.to_string())
            .or_insert(ModelCircuitState::Monitoring);

        if let ModelCircuitState::Open { kind, until } = *state
            && until <= now
        {
            *state = ModelCircuitState::HalfOpen { kind };
        }

        let kind = match (*state, cause) {
            (ModelCircuitState::Open { until, .. }, _) if until > now => return,
            (ModelCircuitState::HalfOpen { kind }, CooldownCause::Timeout) => match kind {
                ModelCooldownKind::FirstTimeout => ModelCooldownKind::SecondTimeout,
                ModelCooldownKind::SecondTimeout | ModelCooldownKind::Timeout => {
                    ModelCooldownKind::Timeout
                }
                _ => ModelCooldownKind::FirstTimeout,
            },
            (_, CooldownCause::Timeout) => ModelCooldownKind::FirstTimeout,
            (_, CooldownCause::RateLimit) => ModelCooldownKind::RateLimit,
            (_, CooldownCause::Unavailable) => ModelCooldownKind::Unavailable,
            (_, CooldownCause::Billing) => ModelCooldownKind::Billing,
            (_, CooldownCause::InvalidResponse) => ModelCooldownKind::InvalidResponse,
        };
        *state = ModelCircuitState::Open {
            kind,
            until: now + cooldown_for(kind),
        };
    }

    pub fn record_model_success(&self, model_id: &str) {
        if let Ok(mut circuits) = self.circuits.lock() {
            circuits.remove(model_id);
        }
    }

    pub fn release_model_probe(&self, model_id: &str) {
        if let Ok(mut circuits) = self.circuits.lock()
            && let Some(ModelCircuitState::HalfOpen { kind }) = circuits.get(model_id).copied()
        {
            circuits.insert(
                model_id.to_string(),
                ModelCircuitState::Open {
                    kind,
                    until: Instant::now(),
                },
            );
        }
    }

    pub fn claim_model_attempt(&self, model_id: &str) -> Option<String> {
        self.claim_model_attempt_at(model_id, Instant::now())
    }

    pub fn claim_model_attempt_at(&self, model_id: &str, now: Instant) -> Option<String> {
        let mut circuits = self.circuits.lock().ok()?;
        let state = circuits.get_mut(model_id)?;

        match *state {
            ModelCircuitState::Monitoring => None,
            ModelCircuitState::Open { kind, until } if until > now => Some(format!(
                "{}:{model_id}:{}s",
                kind.reason(),
                until.saturating_duration_since(now).as_secs().max(1)
            )),
            ModelCircuitState::Open { kind, .. } => {
                *state = ModelCircuitState::HalfOpen { kind };
                None
            }
            ModelCircuitState::HalfOpen { .. } => Some(format!("{PROBE_IN_FLIGHT}:{model_id}")),
        }
    }

    pub fn is_model_resting(&self, model_id: &str) -> bool {
        self.model_cooldown_skip_reason_at(model_id, Instant::now())
            .is_some()
    }

    pub fn model_cooldown_skip_reason_at(&self, model_id: &str, now: Instant) -> Option<String> {
        let mut circuits = self.circuits.lock().ok()?;
        let state = circuits.get_mut(model_id)?;

        match *state {
            ModelCircuitState::Monitoring => None,
            ModelCircuitState::Open { kind, until } if until > now => Some(format!(
                "{}:{model_id}:{}s",
                kind.reason(),
                until.saturating_duration_since(now).as_secs().max(1)
            )),
            ModelCircuitState::Open { .. } => None,
            ModelCircuitState::HalfOpen { .. } => Some(format!("{PROBE_IN_FLIGHT}:{model_id}")),
        }
    }
}

static GLOBAL_CIRCUITS: LazyLock<CooldownRegistry> = LazyLock::new(CooldownRegistry::new);

pub fn record_model_failure(model_id: &str, error: &str) {
    GLOBAL_CIRCUITS.record_model_failure(model_id, error);
}

pub fn record_chain_failure(model_id: &str, failure: &ChainFailure) {
    GLOBAL_CIRCUITS.record_chain_failure(model_id, failure);
}

pub fn record_model_success(model_id: &str) {
    GLOBAL_CIRCUITS.record_model_success(model_id);
}

pub fn release_model_probe(model_id: &str) {
    GLOBAL_CIRCUITS.release_model_probe(model_id);
}

pub fn claim_model_attempt(model_id: &str) -> Option<String> {
    GLOBAL_CIRCUITS.claim_model_attempt(model_id)
}

pub fn is_model_resting(model_id: &str) -> bool {
    GLOBAL_CIRCUITS.is_model_resting(model_id)
}

/// Extract a provider-reported rate-limit backoff clamped to safe bounds.
pub fn reported_cooldown(error: &str) -> Option<Duration> {
    let lower = error.to_ascii_lowercase();
    let tail = [
        "try again in ",
        "retry in ",
        "retry after ",
        "retry-after: ",
    ]
    .into_iter()
    .find_map(|marker| lower.split_once(marker).map(|(_, rest)| rest.to_string()))?;
    let seconds = parse_duration_seconds(tail.trim())?;
    Some(Duration::from_secs_f64(seconds.clamp(
        MIN_REPORTED_COOLDOWN.as_secs_f64(),
        MAX_REPORTED_COOLDOWN.as_secs_f64(),
    )))
}

/// Parse `22.012s`, `1m30s`, `2m`, `500ms`, or bare `22` into seconds.
pub fn parse_duration_seconds(text: &str) -> Option<f64> {
    let bytes = text.as_bytes();
    let mut total = 0.0;
    let mut number = String::new();
    let mut matched = false;
    let mut index = 0;
    while index < bytes.len() {
        let ch = bytes[index] as char;
        match ch {
            '0'..='9' | '.' => number.push(ch),
            'h' | 'm' | 's' if !number.is_empty() => {
                let value: f64 = number.parse().ok()?;
                let is_millis = ch == 'm' && bytes.get(index + 1).is_some_and(|next| *next == b's');
                total += match ch {
                    'h' => value * 3600.0,
                    'm' if !is_millis => value * 60.0,
                    'm' => value / 1000.0,
                    _ => value,
                };
                if is_millis {
                    index += 1;
                }
                number.clear();
                matched = true;
            }
            _ => break,
        }
        index += 1;
    }
    if !number.is_empty() && !matched {
        total = number.parse().ok()?;
        matched = true;
    }
    matched.then_some(total).filter(|value| *value > 0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_provider_retry_durations_and_clamps_bounds() {
        assert_eq!(parse_duration_seconds("22.012s"), Some(22.012));
        assert_eq!(parse_duration_seconds("1m30s"), Some(90.0));
        assert_eq!(parse_duration_seconds("500ms"), Some(0.5));
        assert_eq!(
            reported_cooldown("HTTP 429: Please retry in 32.5s"),
            Some(Duration::from_secs_f64(32.5))
        );
        assert_eq!(
            reported_cooldown("try again in 1s"),
            Some(MIN_REPORTED_COOLDOWN)
        );
        assert_eq!(
            reported_cooldown("retry after 48h"),
            Some(MAX_REPORTED_COOLDOWN)
        );
    }

    #[test]
    fn circuit_escalates_repeated_timeouts_and_allows_single_half_open_probe() {
        let reg = CooldownRegistry::new();
        let start = Instant::now();
        let timeout = ChainFailure::of_text("request timed out");

        reg.record_model_failure_at("m1", &timeout, start);
        assert!(
            reg.claim_model_attempt_at("m1", start + Duration::from_secs(5))
                .unwrap()
                .starts_with("MODEL_FIRST_TIMEOUT_COOLDOWN")
        );

        let after_first = start + MODEL_INITIAL_FAILURE_COOLDOWN;
        assert_eq!(reg.claim_model_attempt_at("m1", after_first), None);
        assert!(
            reg.claim_model_attempt_at("m1", after_first)
                .unwrap()
                .starts_with(PROBE_IN_FLIGHT)
        );

        reg.record_model_failure_at("m1", &timeout, after_first);
        let after_second = after_first + MODEL_INITIAL_FAILURE_COOLDOWN;
        assert_eq!(reg.claim_model_attempt_at("m1", after_second), None);
        reg.record_model_failure_at("m1", &timeout, after_second);
        assert!(
            reg.claim_model_attempt_at("m1", after_second + Duration::from_secs(30))
                .unwrap()
                .starts_with("MODEL_TIMEOUT_COOLDOWN")
        );

        reg.record_model_success("m1");
        assert!(!reg.is_model_resting("m1"));
    }

    #[test]
    fn failure_policy_classifies_blocked_quota_and_provider_wide_errors() {
        let blocked = ChainFailure::of_text("HTTP 403: Your input was flagged for \"safety\"");
        assert_eq!(blocked.kind(), FailureKind::ContentBlocked);
        assert!(!blocked.advances_chain());
        assert!(!blocked.blocks_provider());
        assert_eq!(blocked.cooldown(), None);

        let balance = ChainFailure::of_text("HTTP 402: Payment required");
        assert!(balance.advances_chain() && balance.blocks_provider());
        assert_eq!(balance.cooldown(), Some(CooldownCause::Billing));

        let per_model = ChainFailure::of_text(
            "HTTP 429 RESOURCE_EXHAUSTED: Quota exceeded, please retry in 32s",
        );
        assert!(per_model.advances_chain() && !per_model.blocks_provider());
        assert!(per_model.reopens_by_itself());
        assert_eq!(per_model.cooldown(), Some(CooldownCause::RateLimit));

        let no_allowance = ChainFailure::of_text("HTTP 429 RESOURCE_EXHAUSTED: limit: 0, model: x");
        assert!(!no_allowance.blocks_provider() && !no_allowance.reopens_by_itself());
        assert_eq!(no_allowance.cooldown(), Some(CooldownCause::Billing));

        let limit = ChainFailure::of_text("PROVIDER_REQUEST_LIMIT: HTTP 429 Request too large");
        assert_eq!(limit.kind(), FailureKind::InputTooLarge);
        assert!(limit.advances_chain() && !limit.blocks_provider());
        assert_eq!(limit.cooldown(), None);
    }
}
