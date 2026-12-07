//! A [`UserFailure`] in the UI language: a short headline and what to do.

use std::time::Duration;

use super::{FailureKind, UserFailure};
use crate::gui::locale::{FailureLocaleText, LocaleText};

pub(super) fn text(failure: &UserFailure, lang: &str, feature: Option<&str>) -> (String, String) {
    let locale = LocaleText::get(lang).failure;
    let provider = failure.provider.as_deref().map_or_else(
        || "API".to_string(),
        |key| crate::model_config::provider_full_name(key).to_string(),
    );
    let target = failure.model.clone().unwrap_or_else(|| provider.clone());
    let wait = failure.retry_after.map(|wait| wait_text(&locale, wait));
    let fill = |template: &str| {
        template
            .replace("{provider}", &provider)
            .replace("{target}", &target)
            .replace("{wait}", wait.as_deref().unwrap_or_default())
    };
    let local_server = failure.provider.as_deref() == Some("ollama");
    let pair = match failure.kind {
        FailureKind::MissingKey | FailureKind::InvalidKey => {
            return credential_text(failure, lang, &locale, fill);
        }
        FailureKind::RateLimited if wait.is_some() => locale.rate_limited_until,
        _ if wait.is_some() && failure.kind.is_transient() => locale.paused_until,
        FailureKind::QuotaExhausted => locale.quota_exhausted,
        FailureKind::RateLimited => locale.rate_limited,
        FailureKind::ModelUnavailable if local_server => locale.local_model_missing,
        FailureKind::ModelUnavailable => locale.model_unavailable,
        FailureKind::Unsupported => locale.unsupported,
        FailureKind::ProviderDisabled => locale.provider_disabled,
        FailureKind::RegionUnsupported => locale.region_unsupported,
        FailureKind::InputTooLarge => locale.input_too_large,
        FailureKind::ContentBlocked => locale.content_blocked,
        FailureKind::Offline if failure.connection_lost => locale.connection_lost,
        FailureKind::Offline if local_server => locale.local_server_offline,
        FailureKind::Offline => locale.offline,
        FailureKind::Timeout => locale.timeout,
        FailureKind::ProviderOutage => locale.provider_outage,
        FailureKind::BadResponse => locale.bad_response,
        FailureKind::AccessDenied => locale.access_denied,
        FailureKind::MicrophoneUnavailable => locale.microphone_unavailable,
        FailureKind::AudioOutputUnavailable => locale.audio_output_unavailable,
        FailureKind::DiskFull => locale.disk_full,
        FailureKind::FileAccessDenied => locale.file_access_denied,
        FailureKind::DownloadDamaged => locale.download_damaged,
        FailureKind::Other => {
            let feature = feature.unwrap_or(locale.unnamed_feature);
            return (
                locale.other_title.replace("{feature}", feature),
                failure.detail.clone(),
            );
        }
    };
    (fill(pair.0), fill(pair.1))
}

pub(super) fn plain_text(
    failure: &UserFailure,
    lang: &str,
    feature: Option<&str>,
) -> (String, String) {
    let (title, hint) = text(failure, lang, feature);
    if failure.kind == FailureKind::Other {
        (title, LocaleText::get(lang).failure.other_hint.to_string())
    } else {
        (title, hint)
    }
}

/// A download has no provider to name: connection causes keep only their
/// hint, causes on this computer keep their provider-free headline too.
pub(super) fn component_text(failure: &UserFailure, name: &str, lang: &str) -> (String, String) {
    let title = LocaleText::get(lang)
        .badge
        .component_install_failed_fmt
        .replace("{name}", name);
    (title, local_hint(failure, lang))
}

/// The cause in words that name no provider, for downloads, installs and
/// files: the connection, the disk, a file in use, a damaged download, or
/// what to do when the cause is internal.
pub(super) fn local_hint(failure: &UserFailure, lang: &str) -> String {
    local_cause(failure, lang)
        .unwrap_or_else(|| LocaleText::get(lang).failure.other_hint.to_string())
}

/// [`local_hint`] for the causes it can name; `None` for the rest.
pub(super) fn local_cause(failure: &UserFailure, lang: &str) -> Option<String> {
    let locale = LocaleText::get(lang).failure;
    let sentence = |(title, hint): (&str, &str)| format!("{title}. {hint}");
    Some(match failure.kind {
        FailureKind::Offline if failure.connection_lost => locale.connection_lost.1.to_string(),
        FailureKind::Offline => locale.offline.1.to_string(),
        FailureKind::Timeout => locale.timeout.1.to_string(),
        FailureKind::ProviderOutage => locale.provider_outage.1.to_string(),
        FailureKind::RateLimited => locale.rate_limited.1.to_string(),
        FailureKind::DiskFull => sentence(locale.disk_full),
        FailureKind::FileAccessDenied => sentence(locale.file_access_denied),
        FailureKind::DownloadDamaged => sentence(locale.download_damaged),
        _ => return None,
    })
}

/// The credential headline is the text shared with Android and preset results.
fn credential_text(
    failure: &UserFailure,
    lang: &str,
    locale: &FailureLocaleText,
    fill: impl Fn(&str) -> String,
) -> (String, String) {
    let (marker, pair) = if failure.kind == FailureKind::MissingKey {
        ("NO_API_KEY", locale.missing_key)
    } else {
        ("INVALID_API_KEY", locale.invalid_key)
    };
    let code = failure
        .provider
        .as_deref()
        .map_or_else(|| marker.to_string(), |key| format!("{marker}:{key}"));
    let title = crate::credential_error::message(&code, lang).unwrap_or_else(|| fill(pair.0));
    (title, fill(pair.1))
}

/// "in about 5 min": rounded up, so the model is free by the time stated.
fn wait_text(locale: &FailureLocaleText, wait: Duration) -> String {
    let seconds = wait.as_secs_f64().ceil() as u64;
    let (template, count) = match seconds {
        0 => return locale.wait_moment.to_string(),
        1..60 => (locale.wait_seconds, seconds),
        60..3600 => (locale.wait_minutes, seconds.div_ceil(60)),
        _ => (locale.wait_hours, seconds.div_ceil(3600)),
    };
    template.replace("{n}", &count.to_string())
}
