/// Decode in-memory MP3 bytes to mono PCM16 and its sample rate (stereo is
/// downmixed via `(L + R) / 2`).
///
/// Cancellation (`is_interrupted`, polled before each read) returns
/// `Ok(None)`. Bytes that are not MP3 audio, or that decode to nothing, are an
/// error. `strict` also fails on a damaged sample instead of skipping it.
pub(crate) fn decode_mp3_to_pcm(
    mp3_data: Vec<u8>,
    strict: bool,
    is_interrupted: impl Fn() -> bool,
) -> anyhow::Result<Option<(Vec<i16>, u32)>> {
    crate::mp3_decode::decode_mp3_i16_mono(&mp3_data, strict, is_interrupted)
}

/// Linear-interpolation resampler for mono PCM16 by source/target rate. Shared by
/// the TTS workers and the TTS playground; delegates to the canonical
/// [`crate::api::audio::resample_linear_i16`] (also used by realtime capture).
pub(crate) fn resample_audio(samples: &[i16], from_rate: u32, to_rate: u32) -> Vec<i16> {
    crate::api::audio::resample_linear_i16(samples, to_rate as f64 / from_rate as f64)
}

#[cfg(test)]
#[path = "audio_utils_tests.rs"]
mod tests;
