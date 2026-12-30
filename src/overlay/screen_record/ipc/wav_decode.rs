use hound::WavReader;
use std::io::Cursor;

/// Decode 16 kHz mono WAV input supplied through the narration CLI.
pub(crate) fn decode_wav_mono_i16(bytes: &[u8], label: &str) -> Result<Vec<i16>, String> {
    let mut reader = WavReader::new(Cursor::new(bytes))
        .map_err(|error| format!("Read prepared {label} WAV: {error}"))?;
    let spec = reader.spec();
    if spec.channels != 1 || spec.sample_rate != 16_000 {
        return Err(format!(
            "Prepared {label} WAV must be 16 kHz mono, got {} Hz {} channel(s)",
            spec.sample_rate, spec.channels
        ));
    }
    reader
        .samples::<i16>()
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| format!("Decode prepared {label} WAV samples: {error}"))
}
