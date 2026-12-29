use crate::gui::locale::FailureLocaleText;

pub(super) const fn get() -> FailureLocaleText {
    FailureLocaleText {
        missing_key: (
            "No {provider} API key",
            "Add your {provider} API key in Settings.",
        ),
        invalid_key: (
            "{provider} rejected the API key",
            "Check the key in Settings. It may be mistyped, expired or revoked.",
        ),
        quota_exhausted: (
            "{provider} quota reached",
            "Your plan's request limit is used up. Wait a minute, or check your plan and billing with {provider}.",
        ),
        rate_limited: (
            "{provider} is limiting requests",
            "Too many requests at once. Wait a few seconds and try again.",
        ),
        model_unavailable: (
            "{target} is not available",
            "This model was removed, or your key can't use it. Choose another model.",
        ),
        local_model_missing: (
            "{target} isn't installed in Ollama",
            "Download it with Ollama, or choose another model.",
        ),
        unsupported: (
            "{target} can't do what this step asks",
            "It doesn't support a feature the step uses, such as web search. Choose another model for the step.",
        ),
        provider_disabled: (
            "{provider} is turned off in Settings",
            "Turn it on in Settings, or choose a model from another provider.",
        ),
        rate_limited_until: (
            "{target} is rate-limited",
            "Available again {wait}. Choose another model meanwhile.",
        ),
        paused_until: (
            "{target} is paused after recent failures",
            "Available again {wait}.",
        ),
        region_unsupported: (
            "{provider} isn't available in your region",
            "Choose a model from another provider.",
        ),
        input_too_large: (
            "Too much input for {target}",
            "Use shorter text, a smaller image or shorter audio.",
        ),
        content_blocked: (
            "{provider} blocked this request",
            "The provider's safety filter refused this content.",
        ),
        offline: ("Can't reach {provider}", "Check your internet connection."),
        connection_lost: (
            "Lost connection to {provider}",
            "The connection dropped. Check your internet connection and try again.",
        ),
        local_server_offline: (
            "Ollama isn't running",
            "Start Ollama, or check its address in Settings.",
        ),
        timeout: (
            "{provider} took too long to respond",
            "Try again in a moment.",
        ),
        provider_outage: (
            "{provider} is having problems",
            "The service is down or overloaded. Try again later.",
        ),
        bad_response: (
            "{target} sent an unusable answer",
            "Try again, or choose another model.",
        ),
        access_denied: (
            "{provider} refused access",
            "Your account or key isn't allowed to use this. Check your plan or the model's access.",
        ),
        microphone_unavailable: (
            "Microphone unavailable",
            "Connect a microphone, close apps that use it, and allow microphone access in Windows privacy settings.",
        ),
        audio_output_unavailable: (
            "No audio output",
            "Connect speakers or headphones, or choose an output device in Windows sound settings.",
        ),
        disk_full: (
            "Not enough disk space",
            "Free up space on the drive and try again.",
        ),
        file_access_denied: (
            "File is in use or protected",
            "Close programs using the file, or choose another folder.",
        ),
        download_damaged: (
            "Download was damaged or incomplete",
            "Check your internet connection and try again.",
        ),
        other_title: "{feature} failed",
        other_hint: "Try again. If it keeps happening, the app log has the details.",
        unnamed_feature: "The request",
        feature_text_to_speech: "Text-to-speech",
        wait_moment: "in a moment",
        wait_seconds: "in about {n} s",
        wait_minutes: "in about {n} min",
        wait_hours: "in about {n} h",
    }
}
