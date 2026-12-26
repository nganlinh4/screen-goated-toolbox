//! Portable failure classification for retry and cooldown policy.

use std::fmt;

/// High-level cause of a provider or local runtime failure.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FailureKind {
    MissingKey,
    InvalidKey,
    QuotaExhausted,
    RateLimited,
    ModelUnavailable,
    Unsupported,
    ProviderDisabled,
    RegionUnsupported,
    InputTooLarge,
    ContentBlocked,
    Offline,
    Timeout,
    ProviderOutage,
    BadResponse,
    AccessDenied,
    MicrophoneUnavailable,
    AudioOutputUnavailable,
    DiskFull,
    FileAccessDenied,
    DownloadDamaged,
    Other,
}

impl FailureKind {
    pub fn is_transient(self) -> bool {
        matches!(
            self,
            Self::RateLimited
                | Self::Offline
                | Self::Timeout
                | Self::ProviderOutage
                | Self::BadResponse
                | Self::Other
        )
    }

    pub fn code(self) -> &'static str {
        match self {
            Self::MissingKey => "missing_key",
            Self::InvalidKey => "invalid_key",
            Self::QuotaExhausted => "quota_exhausted",
            Self::RateLimited => "rate_limited",
            Self::ModelUnavailable => "model_unavailable",
            Self::Unsupported => "unsupported",
            Self::ProviderDisabled => "provider_disabled",
            Self::RegionUnsupported => "region_unsupported",
            Self::InputTooLarge => "input_too_large",
            Self::ContentBlocked => "content_blocked",
            Self::Offline => "offline",
            Self::Timeout => "timeout",
            Self::ProviderOutage => "provider_outage",
            Self::BadResponse => "bad_response",
            Self::AccessDenied => "access_denied",
            Self::MicrophoneUnavailable => "microphone_unavailable",
            Self::AudioOutputUnavailable => "audio_output_unavailable",
            Self::DiskFull => "disk_full",
            Self::FileAccessDenied => "file_access_denied",
            Self::DownloadDamaged => "download_damaged",
            Self::Other => "other",
        }
    }
}

/// Structured error reported by a model provider.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProviderError {
    pub provider: Option<String>,
    pub http_status: Option<u16>,
    pub status: Option<String>,
    pub code: Option<String>,
    pub close_code: Option<u16>,
    pub message: String,
}

impl fmt::Display for ProviderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let label = match self.provider.as_deref() {
            Some("google" | "gemini" | "gemini-live") => "Google",
            Some("groq") => "Groq",
            Some("openrouter") => "OpenRouter",
            Some("nvidia") => "NVIDIA",
            Some("ollama") => "Ollama",
            Some(other) if !other.is_empty() => other,
            _ => "Provider",
        };
        write!(f, "{label}")?;
        if let Some(status) = self.http_status {
            write!(f, " HTTP {status}")?;
        }
        if let Some(code) = self.close_code {
            write!(f, " closed (code {code})")?;
        }
        if let Some(status) = self.status.as_deref().or(self.code.as_deref()) {
            write!(f, " {status}")?;
        }
        write!(f, ": {}", self.message)
    }
}

impl std::error::Error for ProviderError {}

impl ProviderError {
    pub fn kind(&self) -> FailureKind {
        match kind_of_text(&self.to_string().to_ascii_lowercase()) {
            FailureKind::Other => match self.status.as_deref() {
                Some("UNAVAILABLE" | "INTERNAL" | "ABORTED") => FailureKind::ProviderOutage,
                _ => FailureKind::Other,
            },
            kind => kind,
        }
    }
}

/// How long the circuit breaker benches a model after a failure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CooldownCause {
    RateLimit,
    Timeout,
    Unavailable,
    Billing,
    InvalidResponse,
}

/// One failed attempt classified once for every retry decision.
#[derive(Clone, Debug)]
pub struct ChainFailure {
    kind: FailureKind,
    text: String,
}

impl ChainFailure {
    pub fn of_error(error: &anyhow::Error) -> Self {
        let kind = failure_kind(error);
        Self {
            kind,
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

    pub fn kind(&self) -> FailureKind {
        self.kind
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// Whether another model can succeed where this one failed.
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

    /// Whether every sibling model on the same provider would fail identically.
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

    /// Whether waiting alone can clear the failure.
    pub fn reopens_by_itself(&self) -> bool {
        match self.kind {
            FailureKind::QuotaExhausted => !self.account_wide_quota() && !self.zero_allowance(),
            kind => kind.is_transient(),
        }
    }

    pub fn cooldown(&self) -> Option<CooldownCause> {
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
            FailureKind::ModelUnavailable if self.has(&["model", "deployment"]) => {
                Some(CooldownCause::Unavailable)
            }
            FailureKind::ProviderOutage => Some(CooldownCause::InvalidResponse),
            FailureKind::BadResponse if !self.text.contains("completion token limit") => {
                Some(CooldownCause::InvalidResponse)
            }
            _ => None,
        }
    }

    fn has(&self, markers: &[&str]) -> bool {
        markers.iter().any(|marker| self.text.contains(marker))
    }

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

    fn zero_allowance(&self) -> bool {
        self.text.match_indices("limit: 0").any(|(index, marker)| {
            !self.text[index + marker.len()..]
                .chars()
                .next()
                .is_some_and(|next| next.is_ascii_digit() || next == '.')
        })
    }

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

/// Classify any `anyhow::Error`, preferring typed [`ProviderError`] causes.
pub fn failure_kind(error: &anyhow::Error) -> FailureKind {
    if let Some(report) = error.downcast_ref::<ProviderError>().or_else(|| {
        error
            .chain()
            .find_map(|c| c.downcast_ref::<ProviderError>())
    }) {
        return report.kind();
    }
    kind_of_text(&format!("{error:#}").to_ascii_lowercase())
}

fn has(text: &str, markers: &[&str]) -> bool {
    markers.iter().any(|marker| text.contains(marker))
}

/// Extract an explicit HTTP error status from lowercase text.
pub fn http_status(text: &str) -> Option<u16> {
    ["http ", "status code ", "status: ", "http error: "]
        .iter()
        .find_map(|prefix| {
            text.match_indices(prefix).find_map(|(index, _)| {
                let digits: String = text[index + prefix.len()..]
                    .chars()
                    .take_while(char::is_ascii_digit)
                    .collect();
                let status: u16 = (digits.len() == 3).then(|| digits.parse().ok())??;
                (400..=599).contains(&status).then_some(status)
            })
        })
}

/// Classify lowercase failure text into a [`FailureKind`].
pub fn kind_of_text(text: &str) -> FailureKind {
    let status = http_status(text);
    if has(
        text,
        &[
            "no_api_key",
            "api key is not configured",
            "api key is missing",
            "missing api key",
        ],
    ) {
        return FailureKind::MissingKey;
    }
    if has(
        text,
        &[
            "invalid_api_key",
            "api key not valid",
            "api_key_invalid",
            "api key expired",
            "api_key_expired",
            "invalid api key",
            "incorrect api key",
            "invalid x-api-key",
            "api key is not valid",
            "api key is invalid",
            "reported as leaked",
        ],
    ) || status == Some(401)
    {
        return FailureKind::InvalidKey;
    }
    if text.contains("provider_disabled") {
        return FailureKind::ProviderDisabled;
    }
    if has(
        text,
        &[
            "user location is not supported",
            "not available in your country",
            "unsupported_country",
            "region is not supported",
        ],
    ) {
        return FailureKind::RegionUnsupported;
    }
    if has(
        text,
        &[
            "blocked response",
            "prohibited_content",
            "blocklist",
            "content_filter",
            "content filter",
            "image_safety",
            "\"safety\"",
            "reason: safety",
            "blockreason",
            "\"recitation\"",
            "\"spii\"",
            "was flagged",
        ],
    ) {
        return FailureKind::ContentBlocked;
    }
    if has(
        text,
        &[
            "insufficient_quota",
            "exceeded your current quota",
            "check your plan and billing",
            "payment required",
            "insufficient credit",
            "out of credits",
            "credit balance is too low",
            "insufficient funds",
            "resource_exhausted",
            "quota exceeded",
            "quota_exceeded",
            "spending limit",
        ],
    ) || status == Some(402)
    {
        return FailureKind::QuotaExhausted;
    }
    if has(
        text,
        &[
            "provider_request_limit",
            "request too large",
            "payload too large",
            "request entity too large",
            "context_length_exceeded",
            "maximum context length",
            "too many tokens",
            "local byte limit",
            "file too large",
            "payload size exceeds",
            "too large for",
            "request-size budget",
            "reduce the length",
            "exceeds the maximum number of tokens",
        ],
    ) || status == Some(413)
    {
        return FailureKind::InputTooLarge;
    }
    if has(
        text,
        &[
            "model_rate_limit_cooldown",
            "rate limit",
            "rate_limit",
            "too many requests",
        ],
    ) || status == Some(429)
    {
        return FailureKind::RateLimited;
    }
    if has(
        text,
        &[
            "search_unsupported",
            "search_requires_explicit_opt_in",
            "search_structured_output_unsupported",
            "structured_output_unsupported",
        ],
    ) {
        return FailureKind::Unsupported;
    }
    if has(
        text,
        &[
            "model_unavailable",
            "model config not found",
            "model_not_found",
            "model not found",
            "is not found for api version",
            "not supported for bidigeneratecontent",
            "not supported for generatecontent",
            "does not exist",
            "decommissioned",
            "try pulling it",
        ],
    ) || status == Some(404)
    {
        return FailureKind::ModelUnavailable;
    }
    if has(text, &["permission_denied", "permission denied"]) || status == Some(403) {
        return FailureKind::AccessDenied;
    }
    if has(
        text,
        &[
            "no space left",
            "disk full",
            "not enough space",
            "os error 112",
        ],
    ) {
        return FailureKind::DiskFull;
    }
    if has(
        text,
        &[
            "being used by another process",
            "os error 32",
            "access is denied",
            "os error 5)",
        ],
    ) {
        return FailureKind::FileAccessDenied;
    }
    if has(
        text,
        &[
            "pinned digest",
            "checksum",
            "download ended at byte",
            "archive contains an undeclared",
        ],
    ) {
        return FailureKind::DownloadDamaged;
    }
    if has(
        text,
        &["no input device", "no default input device", "microphone"],
    ) {
        return FailureKind::MicrophoneUnavailable;
    }
    if has(
        text,
        &[
            "no output device",
            "no default output device",
            "no audio output",
        ],
    ) {
        return FailureKind::AudioOutputUnavailable;
    }
    if has(
        text,
        &[
            "provider_transport_unavailable",
            "no such host",
            "host not found",
            "failed to lookup address",
            "could not resolve",
            "name or service not known",
            "network is unreachable",
            "network unreachable",
            "connection refused",
            "connection failed",
            "actively refused",
            "connection reset",
            "connection aborted",
            "forcibly closed",
            "connection closed normally",
            "without a close frame",
            "(code 1000",
            "(code 1001",
            "(code 1006",
        ],
    ) {
        return FailureKind::Offline;
    }
    if has(
        text,
        &[
            "timed out",
            "timeout",
            "deadline exceeded",
            "deadline_exceeded",
        ],
    ) || matches!(status, Some(408 | 504))
    {
        return FailureKind::Timeout;
    }
    if has(
        text,
        &[
            "overloaded",
            "service unavailable",
            "\"unavailable\"",
            "internal server error",
            "internal error",
            "bad gateway",
            "(code 1011)",
        ],
    ) || matches!(status, Some(500..=599))
    {
        return FailureKind::ProviderOutage;
    }
    if has(text, &["provider_response_invalid", "empty_model_response"]) {
        return FailureKind::BadResponse;
    }
    FailureKind::Other
}
