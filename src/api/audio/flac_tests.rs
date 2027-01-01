use super::*;
use crate::overlay::screen_record::mf_audio::MfAudioDecoder;

/// Speech-like sound: a tone that swells and fades, with a little noise. Android builds the
/// same samples from the fixture's rule.
pub(crate) fn voice(length: usize) -> Vec<i16> {
    let mut noise = 0x1234_5678_u32;
    (0..length as i32)
        .map(|at| {
            noise ^= noise << 13;
            noise ^= noise >> 17;
            noise ^= noise << 5;
            let tone = (at % 160 - 80).abs() - 40;
            let loudness = (at % 24_000 - 12_000).abs() / 100;
            (tone * loudness + (noise % 41) as i32 - 20) as i16
        })
        .collect()
}

/// Reads the file back with Windows' own FLAC decoder.
fn decode(flac: &[u8]) -> (Vec<i16>, u32, u32) {
    let folder = crate::paths::TestTempDir::new("flac");
    let path = folder.join("sound.flac");
    std::fs::write(&path, flac).unwrap();
    let decoder =
        MfAudioDecoder::new_with_output_format(path.to_str().unwrap(), None, None).unwrap();
    let mut samples = Vec::new();
    while let Some((bytes, _)) = decoder.read_samples().unwrap() {
        for sample in bytes.as_chunks::<4>().0 {
            samples.push((f32::from_le_bytes(*sample) * 32_768.0).round() as i16);
        }
    }
    (samples, decoder.sample_rate(), decoder.channels())
}

#[test]
fn windows_reads_back_exactly_the_same_sound() {
    let mut loud = voice(20_000);
    for (at, sample) in loud.iter_mut().enumerate().skip(9_000).take(4_000) {
        *sample = if at % 3 == 0 { i16::MAX } else { i16::MIN };
    }
    let long = voice(BLOCK_SIZE * 130 + 77); // Frame numbers need two bytes.
    let quiet = vec![0; 16_000];
    for (samples, rate, channels) in [
        (long, 16_000, 1),
        (loud.clone(), 48_000, 2),
        (quiet, 16_000, 1),
        (loud, 44_100, 1),
    ] {
        let flac = encode(&samples, rate, channels as usize).unwrap();
        assert!(
            decode(&flac) == (samples, rate, channels),
            "{rate} {channels}"
        );
    }
}

#[test]
fn both_platforms_write_the_same_bytes() {
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../../parity-fixtures/preset-system/flac-encoding.json"
    ))
    .unwrap();
    for case in fixture["cases"].as_array().unwrap() {
        let samples = voice(case["samples"].as_u64().unwrap() as usize);
        let flac = encode(&samples, 16_000, 1).unwrap();
        assert_eq!(flac.len() as u64, case["bytes"].as_u64().unwrap());
        assert_eq!(
            crate::crypto::sha256_hex(&flac),
            case["sha256"].as_str().unwrap()
        );
    }
}
