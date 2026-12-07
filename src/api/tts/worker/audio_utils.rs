use anyhow::{Context, bail};
use std::io::Cursor;
use symphonia::core::codecs::audio::{AudioDecoderOptions, CODEC_ID_NULL_AUDIO};
use symphonia::core::formats::FormatOptions;
use symphonia::core::formats::probe::Hint;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;

/// Decode in-memory MP3 bytes to mono PCM16 and its sample rate (stereo is
/// downmixed via `(L + R) / 2`).
///
/// Cancellation (`is_interrupted`, polled before each packet) returns
/// `Ok(None)`. Bytes that are not MP3 audio, or that decode to nothing, are an
/// error. `strict` also fails on a damaged packet instead of skipping it.
pub(crate) fn decode_mp3_to_pcm(
    mp3_data: Vec<u8>,
    strict: bool,
    is_interrupted: impl Fn() -> bool,
) -> anyhow::Result<Option<(Vec<i16>, u32)>> {
    if is_interrupted() {
        return Ok(None);
    }
    let mut samples = Vec::new();
    let mut sample_rate = 24_000;
    if !decode_mp3_inner(
        mp3_data,
        &mut samples,
        &mut sample_rate,
        is_interrupted,
        strict,
    )? {
        return Ok(None);
    }
    if samples.is_empty() {
        bail!("TTS response contained no decodable audio");
    }
    Ok(Some((samples, sample_rate)))
}

fn decode_mp3_inner(
    mp3_data: Vec<u8>,
    all_samples: &mut Vec<i16>,
    source_sample_rate: &mut u32,
    is_interrupted: impl Fn() -> bool,
    strict: bool,
) -> anyhow::Result<bool> {
    let mss = MediaSourceStream::new(Box::new(Cursor::new(mp3_data)), Default::default());

    let mut hint = Hint::new();
    hint.with_extension("mp3");

    let mut format = symphonia::default::get_probe()
        .probe(
            &hint,
            mss,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .context("probe TTS MP3")?;

    let (track_id, codec_params) = format
        .tracks()
        .iter()
        .find_map(|track| {
            let params = track.codec_params.as_ref()?.audio()?;
            (params.codec != CODEC_ID_NULL_AUDIO).then_some((track.id, params.clone()))
        })
        .context("TTS MP3 has no audio track")?;

    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(&codec_params, &AudioDecoderOptions::default())
        .context("initialize TTS MP3 decoder")?;

    loop {
        if is_interrupted() {
            return Ok(false);
        }

        let packet = match format.next_packet() {
            Ok(Some(packet)) => packet,
            Ok(None) => break,
            Err(error) if strict => return Err(error).context("read TTS MP3 packet"),
            // A lenient decode keeps what it read before a trailing read error.
            Err(_) => break,
        };

        if packet.track_id != track_id {
            continue;
        }

        let decoded = match decoder.decode(&packet) {
            Ok(d) => d,
            Err(error) if strict => return Err(error).context("decode TTS MP3 packet"),
            Err(_) => continue,
        };

        let spec = decoded.spec();
        *source_sample_rate = spec.rate();
        let mut samples = vec![0_i16; decoded.samples_interleaved()];
        decoded.copy_to_slice_interleaved(&mut samples);

        if spec.channels().count() == 2 {
            for chunk in samples.as_chunks::<2>().0 {
                let sample = ((chunk[0] as i32 + chunk[1] as i32) / 2) as i16;
                all_samples.push(sample);
            }
        } else {
            all_samples.extend_from_slice(&samples);
        }
    }

    Ok(true)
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
