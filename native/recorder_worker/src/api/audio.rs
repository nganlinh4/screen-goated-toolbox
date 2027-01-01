#[path = "../../../../src/api/audio/flac.rs"]
mod flac;
#[path = "../../../../src/api/audio/upload.rs"]
pub(crate) mod upload;
#[path = "../../../../src/api/audio/wav.rs"]
pub(crate) mod wav;
pub(crate) use wav::encode_wav;

pub(crate) fn resample_linear_i16(samples: &[i16], ratio: f64) -> Vec<i16> {
    if (ratio - 1.0).abs() < f64::EPSILON || samples.is_empty() {
        return samples.to_vec();
    }
    let output_len = (samples.len() as f64 * ratio) as usize;
    (0..output_len)
        .map(|index| {
            let source = index as f64 / ratio;
            let lower = source as usize;
            let upper = (lower + 1).min(samples.len() - 1);
            let fraction = source - lower as f64;
            (samples[lower] as f64 + (samples[upper] as f64 - samples[lower] as f64) * fraction)
                as i16
        })
        .collect()
}
