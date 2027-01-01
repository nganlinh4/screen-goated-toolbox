//! A finished recording as an upload.

use std::borrow::Cow;
use std::io::Cursor;

use crate::api::audio::upload::Upload;

/// The same sound in fewer bytes, or the WAV itself when it cannot be compressed.
pub(super) fn upload(wav: &[u8]) -> Upload<'_> {
    compress(wav).unwrap_or_else(|| Upload::uncompressed(Cow::Borrowed(wav)))
}

fn compress(wav: &[u8]) -> Option<Upload<'static>> {
    let mut reader = hound::WavReader::new(Cursor::new(wav)).ok()?;
    let spec = reader.spec();
    if spec.sample_format != hound::SampleFormat::Int || spec.bits_per_sample != 16 {
        return None;
    }
    let samples = reader
        .samples::<i16>()
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    Upload::compressed(&samples, spec.sample_rate, spec.channels)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::audio::{encode_wav, flac::tests::voice};

    #[test]
    fn a_recording_uploads_in_fewer_bytes() {
        let wav = encode_wav(&voice(160_000), 16_000, 1);
        let upload = upload(&wav);
        assert_eq!(
            (upload.file_name, upload.media_type),
            ("audio.flac", "audio/flac")
        );
        assert!(
            upload.bytes.len() * 10 < wav.len() * 7,
            "{}",
            upload.bytes.len()
        );
    }

    #[test]
    fn what_cannot_be_compressed_is_sent_as_it_is() {
        let empty = encode_wav(&[], 16_000, 1);
        for wav in [&b"not a recording"[..], &empty] {
            let upload = upload(wav);
            assert_eq!(
                (upload.file_name, upload.media_type),
                ("audio.wav", "audio/wav")
            );
            assert_eq!(&*upload.bytes, wav);
        }
    }
}
