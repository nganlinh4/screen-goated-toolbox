//! The randomness behind the choice of every sound token.

use std::hash::{BuildHasher as _, RandomState};

/// SplitMix64: small, fast and far better than music needs.
pub(crate) struct Chance(u64);

impl Chance {
    /// Starts somewhere else every time, so the same prompts play new music.
    pub(crate) fn new() -> Self {
        Self(RandomState::new().hash_one(std::time::Instant::now()))
    }

    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        mixed ^ (mixed >> 31)
    }

    /// Fills `values` with Gumbel noise: the largest of `score + noise` is a fair draw.
    pub(crate) fn fill(&mut self, values: &mut [f32]) {
        for value in values {
            // Between 0 and 1, never either, because both have no logarithm here.
            let even = ((self.next() >> 12) as f64 + 0.5) / (1_u64 << 52) as f64;
            *value = -(-even.ln()).ln() as f32;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noise_is_finite_and_has_the_right_middle_and_spread() {
        let mut noise = vec![0.0; 200_000];
        Chance(7).fill(&mut noise);
        assert!(noise.iter().all(|value| value.is_finite()));
        let mean = noise.iter().sum::<f32>() / noise.len() as f32;
        let spread = noise.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / noise.len() as f32;
        // The spread of this noise is pi squared over six.
        assert!(
            (mean - std::f32::consts::EULER_GAMMA).abs() < 0.01,
            "{mean}"
        );
        assert!((spread - 1.6449).abs() < 0.03, "{spread}");
    }
}
