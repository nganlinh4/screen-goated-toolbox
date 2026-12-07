//! The failure kinds, the typed provider report, and the classifier that
//! decides between them. Free of UI so the recorder worker, which shares the
//! Live session code, makes the same retry decisions as the host.

use std::fmt;

/// The cause of a failure, as the user needs to understand it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum FailureKind {
    MissingKey,
    InvalidKey,
    /// The plan's request or spending allowance is used up (Gemini reports
    /// per-minute and per-day free-tier limits the same way).
    QuotaExhausted,
    /// A short burst limit; retrying shortly helps.
    RateLimited,
    ModelUnavailable,
    /// The chosen model can't do what the step asks (web search, structured
    /// output, an input type).
    Unsupported,
    /// The user turned the provider off in Settings.
    ProviderDisabled,
    RegionUnsupported,
    InputTooLarge,
    ContentBlocked,
    Offline,
    Timeout,
    ProviderOutage,
    /// The model answered, but with nothing usable (empty, cut off, malformed).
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
    /// Whether the same request can succeed by itself if retried soon.
    /// Everything else needs the user to change something first.
    pub(crate) fn is_transient(self) -> bool {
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
}

impl FailureKind {
    /// The stable name shared with the recorder frontend, Android and logs.
    pub(crate) fn code(self) -> &'static str {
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

/// What a provider reported, kept field by field where the API layer has it.
/// Its text keeps the familiar "Provider HTTP 429: message" shape, so logs and
/// older string checks still read it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ProviderError {
    /// Provider key as in the model catalog ("google", "groq", ...).
    pub provider: Option<&'static str>,
    pub http_status: Option<u16>,
    /// Structured status such as `RESOURCE_EXHAUSTED`.
    pub status: Option<String>,
    /// Machine code or reason such as `insufficient_quota` or `API_KEY_INVALID`.
    pub code: Option<String>,
    /// WebSocket close code when the provider ended a live session.
    pub close_code: Option<u16>,
    pub message: String,
}

impl fmt::Display for ProviderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let provider = self
            .provider
            .map_or("Provider", crate::model_config::provider_full_name);
        write!(f, "{provider}")?;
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
    /// The report as an error whose text is `summary`, for callers and logs
    /// that read the familiar one-line shape; the typed report stays its cause.
    pub(crate) fn into_error(self, summary: String) -> anyhow::Error {
        anyhow::Error::new(self).context(summary)
    }
}

impl ProviderError {
    /// What the report means for the user: its words and codes first, then
    /// the structured status for reports whose text names no cause.
    pub(crate) fn kind(&self) -> FailureKind {
        match kind_of_text(&self.to_string().to_ascii_lowercase()) {
            FailureKind::Other => match self.status.as_deref() {
                Some("UNAVAILABLE" | "INTERNAL" | "ABORTED") => FailureKind::ProviderOutage,
                _ => FailureKind::Other,
            },
            kind => kind,
        }
    }
}

/// A typed cause anywhere in the error, including one attached as context.
pub(crate) fn typed_cause<T>(error: &anyhow::Error) -> Option<&T>
where
    T: std::error::Error + Send + Sync + 'static,
{
    error
        .downcast_ref::<T>()
        .or_else(|| error.chain().find_map(|cause| cause.downcast_ref::<T>()))
}

/// The kind of any error: typed causes win, then the whole chain's text.
pub(crate) fn failure_kind(error: &anyhow::Error) -> FailureKind {
    #[cfg(not(feature = "recorder-worker"))]
    if let Some(local) = typed_cause::<super::LocalFailure>(error) {
        return local.kind;
    }
    if let Some(report) = typed_cause::<ProviderError>(error) {
        return report.kind();
    }
    match kind_of_text(&format!("{error:#}").to_ascii_lowercase()) {
        FailureKind::Other if error.chain().any(cause_dropped_connection) => FailureKind::Offline,
        kind => kind,
    }
}

/// Whether a cause is an open connection that dropped without the other side
/// saying why: reset, aborted, or closed without a close frame. Such a loss
/// is [`FailureKind::Offline`] and passes by itself.
pub(crate) fn cause_dropped_connection(cause: &(dyn std::error::Error + 'static)) -> bool {
    use tungstenite::error::ProtocolError;
    if let Some(socket) = cause.downcast_ref::<tungstenite::Error>() {
        return match socket {
            tungstenite::Error::ConnectionClosed | tungstenite::Error::AlreadyClosed => true,
            tungstenite::Error::Protocol(ProtocolError::ResetWithoutClosingHandshake) => true,
            tungstenite::Error::Io(io) => {
                io_dropped_connection(io) || io.kind() == std::io::ErrorKind::BrokenPipe
            }
            _ => false,
        };
    }
    cause
        .downcast_ref::<std::io::Error>()
        .is_some_and(io_dropped_connection)
}

fn io_dropped_connection(error: &std::io::Error) -> bool {
    matches!(
        error.kind(),
        std::io::ErrorKind::ConnectionReset | std::io::ErrorKind::ConnectionAborted
    )
}

/// [`connection_dropped`] for lowercase text that arrived as a string.
pub(crate) fn dropped_connection_text(text: &str) -> bool {
    has(text, DROPPED_CONNECTION)
}

/// How a dropped connection reads once it is text: tungstenite's and the
/// OS's own words for a reset, an abort or a socket already closed, the Live
/// session's own for a close without a frame, and a normal, going-away or
/// abnormal close code whose reason names no other cause. Refusals (1007,
/// 1008, ...) are not among them: retrying cannot clear those.
const DROPPED_CONNECTION: &[&str] = &[
    "connection reset",
    "connection aborted",
    "forcibly closed",
    "connection closed normally",
    "trying to work with closed connection",
    "without a close frame",
    "(code 1000",
    "(code 1001",
    "(code 1006",
    "os error 10053",
    "os error 10054",
];

/// The provider named by lowercase error text, as a catalog key: a key
/// marker's provider (`no_api_key:groq`) first, then a provider's name or
/// API host.
pub(crate) fn provider_of_text(text: &str) -> Option<String> {
    if let Some((_, tail)) = ["no_api_key:", "invalid_api_key:", "provider_disabled:"]
        .into_iter()
        .find_map(|marker| text.split_once(marker))
    {
        let key: String = tail
            .trim_start()
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
            .collect();
        if !key.is_empty() {
            return Some(provider_key(&key));
        }
    }
    [
        ("generativelanguage", "google"),
        ("gemini", "google"),
        ("groq", "groq"),
        ("openrouter", "openrouter"),
        ("nvidia", "nvidia"),
        ("taalas", "taalas"),
        ("ollama", "ollama"),
        ("openai", "openai"),
        ("anthropic", "anthropic"),
    ]
    .into_iter()
    .find_map(|(needle, key)| text.contains(needle).then(|| key.to_string()))
}

/// The catalog's provider key for a name the code or a marker uses.
pub(crate) fn provider_key(name: &str) -> String {
    let key = name.trim().to_ascii_lowercase();
    match key.as_str() {
        "gemini" | "gemini-live" => "google".into(),
        _ => key,
    }
}

fn has(text: &str, markers: &[&str]) -> bool {
    markers.iter().any(|marker| text.contains(marker))
}

/// The kind named by lowercase error text. Text markers remain only for errors
/// that still arrive as strings, and this is the one place they live.
pub(crate) fn kind_of_text(text: &str) -> FailureKind {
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
            "getaddrinfo failed",
            "os error 10061",
            "os error 11001",
            "os error 10051",
            "os error 10065",
        ],
    ) || dropped_connection_text(text)
    {
        return FailureKind::Offline;
    }
    if has(
        text,
        &[
            "timed out",
            "timeout",
            "deadline exceeded",
            "deadline_exceeded",
            "os error 10060",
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

/// An HTTP status only where the text says it is one, so numbers inside
/// provider messages ("limit: 250") are never taken for a status.
pub(crate) fn http_status(text: &str) -> Option<u16> {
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
