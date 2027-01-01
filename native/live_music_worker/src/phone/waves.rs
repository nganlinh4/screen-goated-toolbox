//! Turns the spectrum that the sound decoder returns into samples.

use anyhow::{Context, Result, ensure};
use realfft::{ComplexToReal, RealFftPlanner, num_complex::Complex32};
use std::sync::Arc;

/// Every frame is so many samples long, and the next one starts in its middle.
pub(super) const FRAME: usize = 960;
const HOP: usize = FRAME / 2;
/// The highest tone of a frame is always silent and not in the spectrum.
const TONES: usize = FRAME / 2;
const SIDES: usize = 2;

pub(super) struct Waves {
    back: Arc<dyn ComplexToReal<f32>>,
    window: &'static [f32],
    tones: Vec<Complex32>,
    frame: Vec<f32>,
    rest: Vec<Complex32>,
    /// The second half of the last frame of each side.
    tails: [Vec<f32>; SIDES],
}

impl Waves {
    pub(super) fn new(window: &'static [f32]) -> Self {
        let back = RealFftPlanner::new().plan_fft_inverse(FRAME);
        Self {
            tones: back.make_input_vec(),
            frame: back.make_output_vec(),
            rest: back.make_scratch_vec(),
            back,
            window,
            tails: std::array::from_fn(|_| vec![0.0; HOP]),
        }
    }

    pub(super) fn start_over(&mut self) {
        for tail in &mut self.tails {
            tail.fill(0.0);
        }
    }

    /// Takes the frames of the left side and then those of the right one. Each tone has two
    /// numbers.
    pub(super) fn play(&mut self, spectrum: &[f32]) -> Result<[Vec<f32>; SIDES]> {
        let (frames, rest) = spectrum.as_chunks::<{ 2 * TONES }>();
        ensure!(
            rest.is_empty() && frames.len().is_multiple_of(SIDES),
            "the sound decoder returned a spectrum of another size"
        );
        let size = frames.len() / SIDES;
        let mut sides: [Vec<f32>; SIDES] = std::array::from_fn(|_| Vec::with_capacity(size * HOP));
        for (side, samples) in sides.iter_mut().enumerate() {
            for frame in &frames[side * size..][..size] {
                self.add(frame, side, samples)?;
            }
        }
        Ok(sides)
    }

    fn add(&mut self, spectrum: &[f32], side: usize, samples: &mut Vec<f32>) -> Result<()> {
        self.tones.fill(Complex32::default());
        for (tone, pair) in self.tones.iter_mut().zip(spectrum.as_chunks::<2>().0) {
            *tone = Complex32::new(pair[0], pair[1]);
        }
        // The lowest tone stands still and has no second number.
        self.tones[0].im = 0.0;
        self.back
            .process_with_scratch(&mut self.tones, &mut self.frame, &mut self.rest)
            .context("turn tones into samples")?;
        for (sample, window) in self.frame.iter_mut().zip(self.window) {
            *sample *= window;
        }
        let (now, later) = self.frame.split_at(HOP);
        samples.extend(now.iter().zip(&self.tails[side]).map(|(a, b)| a + b));
        self.tails[side].copy_from_slice(later);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TONE: usize = 5;

    fn spectrum() -> Vec<f32> {
        let mut spectrum = vec![0.0; 4 * 2 * TONES];
        for frame in 0..2 {
            // Each frame starts half a frame later, so an odd tone has turned by half.
            let sign = if frame % 2 == 0 { 1.0 } else { -1.0 };
            spectrum[frame * 2 * TONES + 2 * TONE] = 0.5 * sign;
        }
        spectrum
    }

    #[test]
    fn a_tone_goes_on_from_frame_to_frame() {
        // Two halves of this window add up to one.
        let window: Vec<f32> = (0..FRAME)
            .map(|place| {
                let turn = std::f32::consts::TAU * place as f32 / FRAME as f32;
                0.5 - 0.5 * turn.cos()
            })
            .collect();
        let mut waves = Waves::new(window.leak());
        let [left, right] = waves.play(&spectrum()).unwrap();
        assert!(right.iter().all(|&sample| sample == 0.0));
        for (place, sample) in left.iter().enumerate().skip(HOP) {
            let turn = std::f32::consts::TAU * (TONE * place) as f32 / FRAME as f32;
            assert!((sample - turn.cos()).abs() < 1e-4, "{place}: {sample}");
        }
        assert!(waves.play(&[0.0; 3]).is_err());
        waves.start_over();
        assert_eq!(waves.play(&spectrum()).unwrap()[0], left);
    }
}
