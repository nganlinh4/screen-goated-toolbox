//! Recordings in the form that reaches a provider soonest. Shared by the host and
//! the recorder.

use std::borrow::Cow;

/// A recording as it is sent to a provider.
pub(crate) struct Upload<'a> {
    pub bytes: Cow<'a, [u8]>,
    pub file_name: &'static str,
    pub media_type: &'static str,
}

impl<'a> Upload<'a> {
    /// Nothing when compressing would not make the sound smaller.
    pub(crate) fn compressed(samples: &[i16], sample_rate: u32, channels: u16) -> Option<Self> {
        let flac = super::flac::encode(samples, sample_rate, usize::from(channels))?;
        (flac.len() < size_of_val(samples)).then_some(Self {
            bytes: Cow::Owned(flac),
            file_name: "audio.flac",
            media_type: "audio/flac",
        })
    }

    pub(crate) fn uncompressed(wav: Cow<'a, [u8]>) -> Self {
        Self {
            bytes: wav,
            file_name: "audio.wav",
            media_type: "audio/wav",
        }
    }
}
