//! Multiplies with the 8-bit tables of the models.
//!
//! Almost all the time of a step goes into reading these tables from memory, so they lie in
//! the order in which the processor reads them: 16 outputs at a time, and for every 8
//! inputs the 8 weights of each of the 16. An input has 15 bits, in two halves that share
//! one pass over the weights.

mod kernel;

use super::tables::Tables;
use anyhow::Result;
#[cfg(target_os = "android")]
pub(super) use kernel::is_fast;

/// As many outputs are made in one go.
pub(super) const OUTPUTS: usize = 16;
/// As many inputs are read in one go.
const INPUTS: usize = 8;
/// The weights between them.
type Cell = [i8; OUTPUTS * INPUTS];
/// The high halves of 8 inputs, then the low ones.
type Halves = [i8; 2 * INPUTS];

/// The largest input becomes this number.
const INPUT_STEPS: f32 = 16_000.0;
const HALF_BITS: u32 = 7;

pub(super) struct Input {
    halves: Vec<Halves>,
    scale: f32,
    high_sum: i32,
    low_sum: i32,
}

impl Input {
    pub(super) fn new() -> Self {
        Self {
            halves: Vec::new(),
            scale: 1.0,
            high_sum: 0,
            low_sum: 0,
        }
    }

    pub(super) fn set(&mut self, values: &[f32]) {
        let largest = super::math::largest(values).max(1e-12);
        self.scale = largest / INPUT_STEPS;
        let to_steps = INPUT_STEPS / largest;
        let (blocks, rest) = values.as_chunks::<INPUTS>();
        debug_assert!(rest.is_empty());
        self.halves.resize(blocks.len(), [0; 2 * INPUTS]);
        (self.high_sum, self.low_sum) = (0, 0);
        for (halves, block) in self.halves.iter_mut().zip(blocks) {
            let (high, low) = halves.split_at_mut(INPUTS);
            for index in 0..INPUTS {
                let (upper, lower) = split((block[index] * to_steps).round_ties_even() as i32);
                high[index] = upper as i8;
                low[index] = lower as i8;
                self.high_sum += upper;
                self.low_sum += lower;
            }
        }
    }
}

/// Both halves fit into 8 bits with a sign, and `high * 128 + low` is the number again.
fn split(steps: i32) -> (i32, i32) {
    let high = (steps + (1 << (HALF_BITS - 1))) >> HALF_BITS;
    (high, steps - (high << HALF_BITS))
}

struct Plane {
    weights: &'static [Cell],
    scale: &'static [[f32; OUTPUTS]],
    zero: &'static [[i32; OUTPUTS]],
}

impl Plane {
    fn new(tables: &Tables, name: &str, inputs: usize, outputs: usize) -> Result<Self> {
        let weights: &[i8] = tables.sized(name, inputs * outputs)?;
        let scale: &[f32] = tables.sized(&format!("{name}.scale"), outputs)?;
        let zero: &[i32] = tables.sized(&format!("{name}.zero"), outputs)?;
        Ok(Self {
            weights: weights.as_chunks().0,
            scale: scale.as_chunks().0,
            zero: zero.as_chunks().0,
        })
    }

    fn multiply(&self, group: usize, input: &Input) -> [f32; OUTPUTS] {
        let cells = input.halves.len();
        let weights = &self.weights[group * cells..][..cells];
        let (high, low) = kernel::products(weights, &input.halves);
        let (scale, zero) = (&self.scale[group], &self.zero[group]);
        std::array::from_fn(|output| {
            let high = high[output] - zero[output] * input.high_sum;
            let low = low[output] - zero[output] * input.low_sum;
            let sum = high as f32 * (1 << HALF_BITS) as f32 + low as f32;
            sum * scale[output] * input.scale
        })
    }

    fn weights_of(&self, output: usize, inputs: usize) -> impl Iterator<Item = f32> {
        let (group, place) = (output / OUTPUTS, output % OUTPUTS);
        let (scale, zero) = (self.scale[group][place], self.zero[group][place]);
        let cells = inputs / INPUTS;
        self.weights[group * cells..][..cells]
            .iter()
            .flat_map(move |cell| &cell[place * INPUTS..][..INPUTS])
            .map(move |&weight| (i32::from(weight) - zero) as f32 * scale)
    }
}

pub(super) struct Matrix {
    coarse: Plane,
    /// What the 8 bits of the first table round away, where that matters.
    fine: Option<Plane>,
    bias: &'static [[f32; OUTPUTS]],
    inputs: usize,
}

impl Matrix {
    pub(super) fn new(tables: &Tables, name: &str, inputs: usize, outputs: usize) -> Result<Self> {
        let fine = format!("{name}.fine");
        let fine = tables
            .has(&fine)
            .then(|| Plane::new(tables, &fine, inputs, outputs))
            .transpose()?;
        let bias: &[f32] = tables.sized(&format!("{name}.bias"), outputs)?;
        Ok(Self {
            coarse: Plane::new(tables, name, inputs, outputs)?,
            fine,
            bias: bias.as_chunks().0,
            inputs,
        })
    }

    /// Weights without a meaning, to measure how fast this phone reads them. They stay until
    /// the process ends.
    #[cfg(target_os = "android")]
    pub(super) fn made_up(inputs: usize, outputs: usize, seed: i32) -> Self {
        let weights: Vec<i8> = (0..inputs * outputs)
            .map(|place| (place as i32).wrapping_mul(seed | 1) as i8)
            .collect();
        let groups = outputs / OUTPUTS;
        Self {
            coarse: Plane {
                weights: weights.leak().as_chunks().0,
                scale: vec![[1.0; OUTPUTS]; groups].leak(),
                zero: vec![[0; OUTPUTS]; groups].leak(),
            },
            fine: None,
            bias: vec![[0.0; OUTPUTS]; groups].leak(),
            inputs,
        }
    }

    pub(super) fn inputs(&self) -> usize {
        self.inputs
    }

    pub(super) fn outputs(&self) -> usize {
        self.bias.len() * OUTPUTS
    }

    /// 16 neighbouring outputs.
    pub(super) fn multiply(&self, group: usize, input: &Input) -> [f32; OUTPUTS] {
        let mut sums = self.coarse.multiply(group, input);
        if let Some(fine) = &self.fine {
            let rest = fine.multiply(group, input);
            for (sum, rest) in sums.iter_mut().zip(rest) {
                *sum += rest;
            }
        }
        for (sum, bias) in sums.iter_mut().zip(&self.bias[group]) {
            *sum += bias;
        }
        sums
    }

    /// The weights between all inputs and one output.
    pub(super) fn weights_of(&self, output: usize) -> Vec<f32> {
        let mut weights: Vec<f32> = self.coarse.weights_of(output, self.inputs).collect();
        if let Some(fine) = &self.fine {
            for (weight, rest) in weights.iter_mut().zip(fine.weights_of(output, self.inputs)) {
                *weight += rest;
            }
        }
        weights
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::{super::tables, *};
    use crate::chance::Chance;

    /// Rounds `weights [inputs][outputs]` as the export does and returns what is left over.
    fn plane(weights: &[Vec<f32>]) -> ([Vec<u8>; 3], Vec<Vec<f32>>) {
        let (inputs, outputs) = (weights.len(), weights[0].len());
        let column = |output: usize| weights.iter().map(move |row| row[output]);
        let steps: Vec<(f32, f32)> = (0..outputs)
            .map(|output| {
                let low = column(output).fold(0.0, f32::min);
                let scale = ((column(output).fold(0.0, f32::max) - low) / 255.0).max(1e-14);
                (scale, (-low / scale).round())
            })
            .collect();
        let step = |input: usize, output: usize| {
            let (scale, zero) = steps[output];
            ((weights[input][output] / scale).round() + zero).clamp(0.0, 255.0)
        };
        let mut packed = Vec::new();
        for group in 0..outputs / OUTPUTS {
            for block in 0..inputs / INPUTS {
                for output in group * OUTPUTS..(group + 1) * OUTPUTS {
                    for input in block * INPUTS..(block + 1) * INPUTS {
                        packed.push(step(input, output) as u8 ^ 0x80);
                    }
                }
            }
        }
        let scale: Vec<f32> = steps.iter().map(|step| step.0).collect();
        let zero: Vec<i32> = steps.iter().map(|step| step.1 as i32 - 128).collect();
        let rest = (0..inputs)
            .map(|input| {
                let rounded =
                    |output: usize| (step(input, output) - steps[output].1) * scale[output];
                (0..outputs)
                    .map(|output| weights[input][output] - rounded(output))
                    .collect()
            })
            .collect();
        let bytes = [
            packed,
            bytemuck::cast_slice(&scale).to_vec(),
            bytemuck::cast_slice(&zero).to_vec(),
        ];
        (bytes, rest)
    }

    pub(in crate::phone) fn random(chance: &mut Chance, size: usize) -> Vec<f32> {
        let mut values = vec![0.0; size];
        chance.fill(&mut values);
        values
    }

    /// A matrix of random weights, and the weights.
    pub(in crate::phone) fn matrix(
        inputs: usize,
        outputs: usize,
        fine: bool,
    ) -> (Matrix, Vec<Vec<f32>>) {
        let mut chance = Chance::new();
        let weights: Vec<_> = (0..inputs).map(|_| random(&mut chance, outputs)).collect();
        let bias = random(&mut chance, outputs);
        let ([w, scale, zero], rest) = plane(&weights);
        let ([fine_w, fine_scale, fine_zero], _) = plane(&rest);
        let bias_bytes: &[u8] = bytemuck::cast_slice(&bias);
        let mut list: Vec<(&str, &[u8])> = vec![
            ("m", &w),
            ("m.bias", bias_bytes),
            ("m.scale", &scale),
            ("m.zero", &zero),
        ];
        if fine {
            list.extend([
                ("m.fine", &fine_w[..]),
                ("m.fine.scale", &fine_scale),
                ("m.fine.zero", &fine_zero),
            ]);
        }
        let matrix = tables::tests::file(&list)
            .matrix("m", inputs, outputs)
            .unwrap();
        (matrix, weights)
    }

    fn largest_error(fine: bool) -> f32 {
        let (matrix, weights) = matrix(64, 48, fine);
        let values = random(&mut Chance::new(), 64);
        let mut input = Input::new();
        input.set(&values);
        let mut largest = 0.0_f32;
        for group in 0..3 {
            for (place, sum) in matrix.multiply(group, &input).into_iter().enumerate() {
                let output = group * OUTPUTS + place;
                let exact: f32 = (0..64).map(|i| values[i] * weights[i][output]).sum();
                let wanted = exact + matrix.bias[group][place];
                largest = largest.max((sum - wanted).abs());
            }
        }
        for (weight, wanted) in matrix.weights_of(37).iter().zip(&weights) {
            largest = largest.max((weight - wanted[37]).abs());
        }
        largest
    }

    #[test]
    fn products_are_as_exact_as_their_tables() {
        let (coarse, fine) = (largest_error(false), largest_error(true));
        assert!(coarse < 1.5, "{coarse}");
        assert!(fine < 0.03, "{fine}");
    }

    #[test]
    fn both_halves_of_an_input_make_the_number_again() {
        for steps in -16_000..=16_000 {
            let (high, low) = split(steps);
            assert_eq!(high * 128 + low, steps);
            assert!(i8::try_from(high).is_ok() && i8::try_from(low).is_ok());
        }
    }

    #[test]
    fn silence_stays_silence() {
        let (matrix, _) = matrix(16, 16, false);
        let mut input = Input::new();
        input.set(&[0.0; 16]);
        assert_eq!(matrix.multiply(0, &input), matrix.bias[0]);
    }
}
