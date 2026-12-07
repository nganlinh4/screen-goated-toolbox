//! Failure causes the recorder frontend words itself
//! (`screen-record/src/lib/failureCause.ts`). Raw text never reaches the
//! screen: a rejected request carries a cause code and keeps its message for
//! the frontend log, and a failed job adds the code and provider to its status.
//!
//! ```text
//!  shared FailureKind (missing key, quota, disk full, ...) ──┐
//!  recorder cause (recording active, export running, ...) ──┼─► code ─► { failureKind, provider?, message }
//!                                                            └────────► status.failureKind / failureProvider
//! ```

use serde::Serialize;
use serde_json::{Value, json};

use crate::user_failure::{FailureKind, kind_of_text, provider_of_text};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RecorderCause {
    Shared(FailureKind),
    FileMissing,
    EncoderUnavailable,
    GpuUnavailable,
    UnsupportedMedia,
    RecorderClosing,
    RecordingPending,
    RecordingActive,
    ExportRunning,
}

impl RecorderCause {
    /// The code the frontend has words for; `None` for an unclassified
    /// cause, whose plain text the frontend still reads for its own media
    /// and encoder causes.
    pub(crate) fn code(self) -> Option<&'static str> {
        Some(match self {
            Self::Shared(FailureKind::Other) => return None,
            Self::Shared(kind) => kind.code(),
            Self::FileMissing => "file_missing",
            Self::EncoderUnavailable => "encoder_unavailable",
            Self::GpuUnavailable => "gpu_unavailable",
            Self::UnsupportedMedia => "unsupported_media",
            Self::RecorderClosing => "recorder_closing",
            Self::RecordingPending => "recording_pending",
            Self::RecordingActive => "recording_active",
            Self::ExportRunning => "export_running",
        })
    }

    /// The cause of an export failure. The export pipeline reports in text,
    /// so this reads its own messages once at the IPC boundary: a disk or
    /// file problem, then the recorder's media steps, then a provider cause
    /// (narration audio) only when a provider is named.
    pub(crate) fn of_export_message(message: &str) -> Option<Self> {
        let text = message.to_ascii_lowercase();
        let kind = kind_of_text(&text);
        if matches!(
            kind,
            FailureKind::DiskFull | FailureKind::FileAccessDenied | FailureKind::DownloadDamaged
        ) {
            return Some(Self::Shared(kind));
        }
        let has = |markers: &[&str]| markers.iter().any(|marker| text.contains(marker));
        let local = [
            (Self::ExportRunning, &["export already in progress"][..]),
            (
                Self::FileMissing,
                &[
                    "missing its source",
                    "source missing",
                    "no such file",
                    "cannot find the file",
                    "cannot find the path",
                    "os error 2)",
                    "os error 3)",
                ][..],
            ),
            (
                Self::UnsupportedMedia,
                &[
                    "unsupported format",
                    "unsupported codec",
                    "format not supported",
                    "could not decode",
                    "invalid data found",
                ][..],
            ),
            (
                Self::GpuUnavailable,
                &[
                    "gpu",
                    "wgpu",
                    "graphics adapter",
                    "device lost",
                    "dxgi_error_device",
                    "direct3d",
                ][..],
            ),
            (
                Self::EncoderUnavailable,
                &["encoder", "nvenc", "mft", "media foundation", "0xc00d"][..],
            ),
        ];
        if let Some((cause, _)) = local.into_iter().find(|(_, markers)| has(markers)) {
            return Some(cause);
        }
        provider_of_text(&text).map(|_| Self::Shared(kind))
    }
}

/// A rejected IPC request: the cause the frontend words, and the message it
/// logs. Without a cause the reply stays a plain string, as before.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct IpcRejection {
    cause: Option<RecorderCause>,
    provider: Option<String>,
    message: String,
}

impl IpcRejection {
    pub(crate) fn new(cause: RecorderCause, message: impl Into<String>) -> Self {
        Self {
            cause: Some(cause),
            provider: None,
            message: message.into(),
        }
    }

    /// An export failure, classified from the pipeline's message.
    pub(crate) fn export(message: String) -> Self {
        Self {
            cause: RecorderCause::of_export_message(&message),
            provider: provider_of_text(&message.to_ascii_lowercase()),
            message,
        }
    }

    /// The rejection a failed anyhow chain carries, or its text.
    pub(crate) fn from_error(error: &anyhow::Error) -> Self {
        crate::user_failure::typed_cause::<Self>(error)
            .cloned()
            .unwrap_or_else(|| format!("{error:#}").into())
    }

    pub(crate) fn message(&self) -> &str {
        &self.message
    }

    pub(crate) fn to_json(&self) -> Value {
        match self.cause.and_then(RecorderCause::code) {
            Some(code) => {
                let mut value = json!({ "failureKind": code, "message": self.message });
                if let Some(provider) = &self.provider {
                    value["provider"] = json!(provider);
                }
                value
            }
            None => json!(self.message),
        }
    }
}

impl From<String> for IpcRejection {
    fn from(message: String) -> Self {
        Self {
            cause: None,
            provider: None,
            message,
        }
    }
}

impl From<&str> for IpcRejection {
    fn from(message: &str) -> Self {
        message.to_string().into()
    }
}

impl std::fmt::Display for IpcRejection {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for IpcRejection {}

/// The cause fields of a failed async job's status. Both stay `null` while
/// the job runs or when the classifier has no words for the cause.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct JobFailure {
    failure_kind: Option<&'static str>,
    failure_provider: Option<String>,
}

impl JobFailure {
    /// `provider` is the provider the job used, which is surer than any name
    /// read from the error text.
    pub(crate) fn of_text(error: &str, provider: Option<&str>) -> Self {
        let text = error.to_ascii_lowercase();
        let failure_kind = RecorderCause::Shared(kind_of_text(&text)).code();
        Self {
            failure_kind,
            failure_provider: failure_kind.and(
                provider
                    .map(crate::user_failure::provider_key)
                    .or_else(|| provider_of_text(&text)),
            ),
        }
    }

    pub(crate) fn kind(&self) -> Option<&'static str> {
        self.failure_kind
    }

    pub(crate) fn provider(&self) -> Option<&str> {
        self.failure_provider.as_deref()
    }
}

#[cfg(test)]
#[path = "failure_cause_tests.rs"]
mod tests;
