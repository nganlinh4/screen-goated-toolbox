/// Plain-words text for each kind of user-facing failure. Every pair is a
/// short headline (the badge title) and a hint about what to do next.
/// `{provider}` is a provider name, `{target}` a model or, failing that,
/// the provider, and `{wait}` one of the `wait_*` phrases.
pub struct FailureLocaleText {
    pub missing_key: (&'static str, &'static str),
    pub invalid_key: (&'static str, &'static str),
    pub quota_exhausted: (&'static str, &'static str),
    pub rate_limited: (&'static str, &'static str),
    pub model_unavailable: (&'static str, &'static str),
    /// A local model server (Ollama) does not have the model.
    pub local_model_missing: (&'static str, &'static str),
    pub unsupported: (&'static str, &'static str),
    pub provider_disabled: (&'static str, &'static str),
    /// The app paused a rate-limited model until `{wait}`.
    pub rate_limited_until: (&'static str, &'static str),
    /// The app paused a model after repeated failures until `{wait}`.
    pub paused_until: (&'static str, &'static str),
    pub region_unsupported: (&'static str, &'static str),
    pub input_too_large: (&'static str, &'static str),
    pub content_blocked: (&'static str, &'static str),
    pub offline: (&'static str, &'static str),
    /// An open connection dropped (reset, aborted, closed without a reason).
    pub connection_lost: (&'static str, &'static str),
    /// A local model server (Ollama) is not running or not reachable.
    pub local_server_offline: (&'static str, &'static str),
    pub timeout: (&'static str, &'static str),
    pub provider_outage: (&'static str, &'static str),
    pub bad_response: (&'static str, &'static str),
    pub access_denied: (&'static str, &'static str),
    pub microphone_unavailable: (&'static str, &'static str),
    pub audio_output_unavailable: (&'static str, &'static str),
    pub disk_full: (&'static str, &'static str),
    pub file_access_denied: (&'static str, &'static str),
    pub download_damaged: (&'static str, &'static str),
    /// `{feature}` names what failed; the hint is the cause itself.
    pub other_title: &'static str,
    /// What to do about a failure whose cause is internal; the cause is logged.
    pub other_hint: &'static str,
    pub unnamed_feature: &'static str,
    pub feature_text_to_speech: &'static str,
    /// `{wait}` phrases; `{n}` is a whole number, rounded up.
    pub wait_moment: &'static str,
    pub wait_seconds: &'static str,
    pub wait_minutes: &'static str,
    pub wait_hours: &'static str,
}
