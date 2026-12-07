//! The device an audio preset records from: the microphone, or, for the
//! "device" source, what this computer plays (loopback). Failures carry the
//! kind the user can act on, never just a closed overlay.

use cpal::traits::{DeviceTrait, HostTrait};

use crate::user_failure::{FailureKind, local};

/// The preset source that records what the computer plays.
const LOOPBACK_SOURCE: &str = "device";

/// A capture failure for `source`: loopback needs an output device, every
/// other source a microphone.
pub(crate) fn failure(source: &str, detail: impl Into<String>) -> anyhow::Error {
    let kind = if source == LOOPBACK_SOURCE {
        FailureKind::AudioOutputUnavailable
    } else {
        FailureKind::MicrophoneUnavailable
    };
    local(kind, detail)
}

/// Opens the device and its native format for `source`.
pub(crate) fn open(source: &str) -> anyhow::Result<(cpal::Device, cpal::SupportedStreamConfig)> {
    if source == LOOPBACK_SOURCE {
        #[cfg(target_os = "windows")]
        let host = cpal::host_from_id(cpal::HostId::Wasapi).unwrap_or(cpal::default_host());
        #[cfg(not(target_os = "windows"))]
        let host = cpal::default_host();
        let device = host
            .default_output_device()
            .ok_or_else(|| failure(source, "no default output device for loopback"))?;
        let config = device
            .default_output_config()
            .or_else(|_| device.default_input_config())
            .map_err(|error| failure(source, format!("query loopback config: {error}")))?;
        return Ok((device, config));
    }
    let device = crate::audio_input::microphone_device()
        .ok_or_else(|| failure(source, "no default input device"))?;
    let config = device
        .default_input_config()
        .map_err(|error| failure(source, format!("query microphone config: {error}")))?;
    Ok((device, config))
}

/// Badge title and hint for a recording that captured no audio at all.
pub(crate) fn nothing_captured_text(source: &str, lang: &str) -> (&'static str, &'static str) {
    let text = crate::gui::locale::LocaleText::get(lang).overlay;
    let hint = if source == LOOPBACK_SOURCE {
        text.audio_nothing_captured_device_hint
    } else {
        text.audio_nothing_captured_mic_hint
    };
    (text.audio_nothing_captured, hint)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::user_failure::UserFailure;

    #[test]
    fn capture_failures_name_the_device_the_source_needs() {
        let mic = UserFailure::from_error(&failure("mic", "Access is denied. (os error 5)"));
        assert_eq!(mic.kind, FailureKind::MicrophoneUnavailable);
        let loopback = UserFailure::from_error(&failure(LOOPBACK_SOURCE, "device in use"));
        assert_eq!(loopback.kind, FailureKind::AudioOutputUnavailable);
    }

    #[test]
    fn an_empty_recording_says_what_to_check_for_its_source() {
        let (title, mic_hint) = nothing_captured_text("mic", "en");
        assert_eq!(title, "No audio was captured");
        assert!(mic_hint.contains("microphone"));
        let (_, loopback_hint) = nothing_captured_text(LOOPBACK_SOURCE, "en");
        assert_ne!(mic_hint, loopback_hint);
    }
}
