//! Interleaved 16-bit PCM, shared by the host and the recorder.
pub(crate) const MAX_WAV_HEADER: usize = 68;
const PCM_HEADER: usize = 44;
const PCM_SUBFORMAT: &[u8; 16] = b"\x01\0\0\0\0\0\x10\0\x80\0\0\xaa\0\x38\x9b\x71";

pub fn encode_wav(samples: &[i16], sample_rate: u32, channels: u16) -> Vec<u8> {
    try_encode_wav(samples, sample_rate, channels).expect("valid in-memory PCM")
}

pub(crate) fn try_encode_wav(
    samples: &[i16],
    sample_rate: u32,
    channels: u16,
) -> Result<Vec<u8>, &'static str> {
    let mut wav = Vec::new();
    append_wav(&mut wav, samples, sample_rate, channels)?;
    Ok(wav)
}

/// Append a complete RIFF file without disturbing any preceding form fields.
pub(crate) fn append_wav(
    dest: &mut Vec<u8>,
    samples: &[i16],
    sample_rate: u32,
    channels: u16,
) -> Result<(), &'static str> {
    if channels == 0 || sample_rate == 0 || !samples.len().is_multiple_of(channels as usize) {
        return Err("Incomplete PCM frame or invalid audio format");
    }
    let align = channels.checked_mul(2).ok_or("Too many PCM channels")?;
    let byte_rate = sample_rate
        .checked_mul(u32::from(align))
        .ok_or("Invalid PCM rate")?;
    let extended = channels > 2;
    let header_size = if extended { MAX_WAV_HEADER } else { PCM_HEADER };
    let bytes = std::mem::size_of_val(samples);
    let data_size = u32::try_from(bytes).map_err(|_| "WAV payload too large")?;
    let riff_size = data_size
        .checked_add(header_size as u32 - 8)
        .ok_or("WAV file too large")?;
    dest.try_reserve_exact(header_size + bytes)
        .map_err(|_| "Could not allocate WAV")?;
    dest.extend_from_slice(b"RIFF");
    dest.extend_from_slice(&riff_size.to_le_bytes());
    dest.extend_from_slice(b"WAVEfmt ");
    let (format_length, format_tag) = if extended {
        (40u32, 0xfffeu16)
    } else {
        (16, 1)
    };
    dest.extend_from_slice(&format_length.to_le_bytes());
    dest.extend_from_slice(&format_tag.to_le_bytes());
    dest.extend_from_slice(&channels.to_le_bytes());
    dest.extend_from_slice(&sample_rate.to_le_bytes());
    dest.extend_from_slice(&byte_rate.to_le_bytes());
    dest.extend_from_slice(&align.to_le_bytes());
    dest.extend_from_slice(&16u16.to_le_bytes());
    if extended {
        // WAVEFORMATEXTENSIBLE: valid bits, speaker mask and PCM subformat.
        let mask = (1u32 << channels.min(18)) - 1;
        dest.extend_from_slice(&22u16.to_le_bytes());
        dest.extend_from_slice(&16u16.to_le_bytes());
        dest.extend_from_slice(&mask.to_le_bytes());
        dest.extend_from_slice(PCM_SUBFORMAT);
    }
    dest.extend_from_slice(b"data");
    dest.extend_from_slice(&data_size.to_le_bytes());
    #[cfg(target_endian = "little")]
    dest.extend_from_slice(bytemuck::cast_slice(samples));
    #[cfg(target_endian = "big")]
    for sample in samples {
        dest.extend_from_slice(&sample.to_le_bytes());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn interleaved_pcm_matches_the_reference_writer() {
        for (count, channels, rate) in [
            (0, 1, 16000),
            (1, 1, 16000),
            (8191, 1, 24000),
            (8194, 2, 44100),
            (12294, 6, 48000),
            (63, 3, 96000),
            (80, 8, 192000),
            (60, 20, 8000),
            (65536, 1, 16000),
        ] {
            let samples: Vec<_> = (0..count).map(|i| (i as i16).wrapping_mul(15939)).collect();
            let mut reference = std::io::Cursor::new(Vec::new());
            let spec = hound::WavSpec {
                channels,
                sample_rate: rate,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            };
            let mut writer = hound::WavWriter::new(&mut reference, spec).unwrap();
            for &sample in &samples {
                writer.write_sample(sample).unwrap();
            }
            writer.finalize().unwrap();
            assert_eq!(
                super::encode_wav(&samples, rate, channels),
                reference.into_inner()
            );
        }
    }

    #[test]
    fn appending_wav_preserves_prefix_and_rejects_partial_or_invalid_audio() {
        let mut form = b"file part\r\n".to_vec();
        let prefix = form.clone();
        for (samples, rate, channels) in [
            (&[1][..], 16000, 2),
            (&[][..], 16000, 0),
            (&[][..], 0, 1),
            (&[][..], u32::MAX, 1),
            (&[][..], 16000, u16::MAX),
        ] {
            assert!(super::append_wav(&mut form, samples, rate, channels).is_err());
            assert_eq!(form, prefix);
        }

        let samples = [i16::MIN, i16::MAX, -1, 0];
        super::append_wav(&mut form, &samples, 44_100, 2).unwrap();
        assert_eq!(&form[..prefix.len()], prefix);
        let mut wav = hound::WavReader::new(&form[prefix.len()..]).unwrap();
        assert_eq!(wav.duration(), 2);
        assert!(wav.samples::<i16>().map(Result::unwrap).eq(samples));
    }
}
