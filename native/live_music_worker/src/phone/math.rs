//! Small steps between the large tables, written so that the compiler does many at once.

const LANES: usize = 16;

fn sum(lanes: [f32; LANES]) -> f32 {
    lanes.iter().sum()
}

/// Adds up `of(a, b)` over both lists.
fn total(a: &[f32], b: &[f32], of: impl Fn(f32, f32) -> f32) -> f32 {
    debug_assert!(a.len() == b.len() && a.len().is_multiple_of(LANES));
    let mut sums = [0.0; LANES];
    for (a, b) in a
        .as_chunks::<LANES>()
        .0
        .iter()
        .zip(b.as_chunks::<LANES>().0)
    {
        for lane in 0..LANES {
            sums[lane] += of(a[lane], b[lane]);
        }
    }
    sum(sums)
}

pub(super) fn dot(a: &[f32], b: &[f32]) -> f32 {
    total(a, b, |a, b| a * b)
}

pub(super) fn largest(values: &[f32]) -> f32 {
    let mut lanes = [0.0_f32; LANES];
    let (chunks, rest) = values.as_chunks::<LANES>();
    for chunk in chunks {
        for lane in 0..LANES {
            let size = chunk[lane].abs();
            lanes[lane] = if size > lanes[lane] {
                size
            } else {
                lanes[lane]
            };
        }
    }
    lanes
        .iter()
        .chain(rest)
        .fold(0.0, |top, value| top.max(value.abs()))
}

pub(super) fn add_scaled(to: &mut [f32], values: &[f32], factor: f32) {
    for (to, value) in to.iter_mut().zip(values) {
        *to += value * factor;
    }
}

/// Keeps the squares of the norms away from zero, as the models were trained.
const LITTLE: f32 = 1e-6;

/// What brings `values` to the usual size.
pub(super) fn even_out(values: &[f32]) -> f32 {
    (dot(values, values) / values.len() as f32 + LITTLE)
        .sqrt()
        .recip()
}

/// `values`, brought to the usual size, times `scale`.
pub(super) fn norm(values: &[f32], scale: &[f32], out: &mut [f32]) {
    let even = even_out(values);
    for ((out, value), scale) in out.iter_mut().zip(values).zip(scale) {
        *out = value * even * scale;
    }
}

/// Adds the same to `to`.
pub(super) fn add_norm(to: &mut [f32], values: &[f32], scale: &[f32]) {
    let even = even_out(values);
    for ((to, value), scale) in to.iter_mut().zip(values).zip(scale) {
        *to += value * even * scale;
    }
}

/// The other kind of norm: it takes away the mean as well and adds a bias.
pub(super) struct LayerNorm {
    pub scale: &'static [f32],
    pub bias: &'static [f32],
}

impl LayerNorm {
    pub(super) fn apply(&self, values: &[f32], out: &mut [f32]) {
        let size = values.len() as f32;
        let mean = total(values, values, |value, _| value) / size;
        let spread = total(values, values, |value, _| (value - mean) * (value - mean)) / size;
        let even = (spread + LITTLE).sqrt().recip();
        let own = self.scale.iter().zip(self.bias);
        for ((out, value), (scale, bias)) in out.iter_mut().zip(values).zip(own) {
            *out = (value - mean) * even * scale + bias;
        }
    }
}

/// e to the power of `x`, without a branch.
pub(super) fn exp(x: f32) -> f32 {
    /// Adding this leaves the nearest whole number in the last bits.
    const WHOLE: f32 = 12_582_912.0;
    let x = x.clamp(-87.0, 87.0);
    let shifted = x * std::f32::consts::LOG2_E + WHOLE;
    let whole = shifted - WHOLE;
    let rest = x - whole * 0.693_145_75 - whole * 1.428_606_8e-6;
    let power = [
        1.0 / 720.0,
        1.0 / 120.0,
        1.0 / 24.0,
        1.0 / 6.0,
        0.5,
        1.0,
        1.0,
    ]
    .into_iter()
    .fold(0.0, |sum, factor| sum * rest + factor);
    f32::from_bits(power.to_bits().wrapping_add(shifted.to_bits() << 23))
}

pub(super) fn tanh(x: f32) -> f32 {
    1.0 - 2.0 / (exp(2.0 * x) + 1.0)
}

/// Never larger than `limit`, and almost `x` where it is far from that.
pub(super) fn soft_limit(x: f32, limit: f32) -> f32 {
    limit * tanh(x / limit)
}

/// The curve between the two tables of a feed-forward step, as the music model knows it.
pub(super) fn gelu(x: f32) -> f32 {
    let inner = 0.797_884_6 * x * (1.0 + 0.044_715 * x * x);
    0.5 * x * (1.0 + tanh(inner))
}

/// The same curve, exactly, for the model that reads words.
pub(super) fn exact_gelu(x: f32) -> f32 {
    let z = x.abs() * std::f32::consts::FRAC_1_SQRT_2;
    let t = 1.0 / (1.0 + 0.327_591_1 * z);
    let tail = [
        1.061_405_4,
        -1.453_152,
        1.421_413_8,
        -0.284_496_74,
        0.254_829_6,
    ]
    .into_iter()
    .fold(0.0, |sum, factor| sum * t + factor);
    let erf = 1.0 - tail * t * exp(-z * z);
    0.5 * (x + x.abs() * erf)
}

/// Turns scores into shares that add up to one.
pub(super) fn softmax(scores: &mut [f32]) {
    let top = scores.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let mut sum = 0.0;
    for score in scores.iter_mut() {
        *score = exp(*score - top);
        sum += *score;
    }
    for score in scores {
        *score /= sum;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn points() -> impl Iterator<Item = f32> {
        (-900..=900).map(|point| point as f32 / 100.0)
    }

    #[test]
    fn the_quick_curves_follow_the_exact_ones() {
        for x in points() {
            assert!((exp(x) / x.exp() - 1.0).abs() < 1e-6, "exp {x}");
            assert!((tanh(x) - x.tanh()).abs() < 1e-6, "tanh {x}");
            let inner = 0.797_884_6 * (x + 0.044_715 * x.powi(3));
            assert!(
                (gelu(x) - 0.5 * x * (1.0 + inner.tanh())).abs() < 2e-6,
                "gelu {x}"
            );
        }
        for (x, wanted) in [
            (0.0, 0.0),
            (1.0, 0.841_344_7),
            (-1.0, -0.158_655_3),
            (3.0, 2.995_95),
        ] {
            assert!((exact_gelu(x) - wanted).abs() < 1e-5, "{x}");
        }
    }

    #[test]
    fn shares_add_up_to_one_and_keep_their_order() {
        let mut shares = [1_000.0, 1_001.0, 900.0];
        softmax(&mut shares);
        assert!((shares.iter().sum::<f32>() - 1.0).abs() < 1e-6);
        assert!((shares[1] / shares[0] - std::f32::consts::E).abs() < 1e-4);
        assert!(shares[2] < 1e-30);
    }

    #[test]
    fn norms_bring_values_to_the_same_size() {
        let values: Vec<f32> = (0..32).map(|value| value as f32).collect();
        let (scale, mut out) = ([1.0; 32], [0.0; 32]);
        norm(&values, &scale, &mut out);
        assert!((dot(&out, &out) / 32.0 - 1.0).abs() < 1e-5);
        let bias = [0.5; 32];
        let layer = LayerNorm {
            scale: Vec::leak(scale.to_vec()),
            bias: Vec::leak(bias.to_vec()),
        };
        layer.apply(&values, &mut out);
        assert!((out.iter().sum::<f32>() / 32.0 - 0.5).abs() < 1e-5);
    }

    #[test]
    fn the_largest_value_counts_without_its_sign() {
        let mut values = vec![0.25; 35];
        values[3] = -2.0;
        assert_eq!(largest(&values), 2.0);
        values[34] = 3.0;
        assert_eq!(largest(&values), 3.0);
    }
}
