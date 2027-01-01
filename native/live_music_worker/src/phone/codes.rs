//! What the sound decoder knows about each token.

use super::tables::Tables;
use crate::score::{CHOICES, Step, TOKENS};
use anyhow::{Context, Result};

pub(super) const SIZE: usize = 256;
/// The tokens before the first sound.
const FIRST: i64 = 6;

pub(super) struct Codes {
    /// Numbers of 16 bits.
    rows: &'static [[u16; SIZE]],
}

impl Codes {
    pub(super) fn load(tables: &Tables) -> Result<Self> {
        let numbers: &[u16] = tables.sized("codes", TOKENS * CHOICES * SIZE)?;
        Ok(Self {
            rows: numbers.as_chunks().0,
        })
    }

    /// The sum over all tokens of a step.
    pub(super) fn sum(&self, step: &Step) -> Result<[f32; SIZE]> {
        let mut sum = [0.0; SIZE];
        for token in step {
            let row = usize::try_from(token - FIRST)
                .ok()
                .and_then(|row| self.rows.get(row))
                .with_context(|| format!("{token} is no sound"))?;
            for (sum, &half) in sum.iter_mut().zip(row) {
                *sum += from_half(half);
            }
        }
        Ok(sum)
    }
}

/// A 16-bit number as a 32-bit one. None of the codes is infinite.
fn from_half(half: u16) -> f32 {
    /// The difference between the exponents of both.
    const EXPONENTS: f32 = 5.192_297e33;
    let size = f32::from_bits(u32::from(half & 0x7fff) << 13) * EXPONENTS;
    f32::from_bits(size.to_bits() | u32::from(half & 0x8000) << 16)
}

#[cfg(test)]
mod tests {
    use super::{super::tables::tests::file, *};

    #[test]
    fn a_step_is_the_sum_of_its_tokens() {
        let mut rows = vec![[0_u16; SIZE]; TOKENS * CHOICES];
        rows[2][0] = 0x3c00;
        rows[3][0] = 0xc100;
        let tables = file(&[("codes", bytemuck::cast_slice(rows.as_flattened()))]);
        let codes = Codes::load(&tables).unwrap();
        let mut step = [FIRST; TOKENS];
        (step[0], step[1]) = (FIRST + 2, FIRST + 3);
        assert_eq!(codes.sum(&step).unwrap()[..2], [-1.5, 0.0]);
        step[2] = FIRST - 1;
        assert!(codes.sum(&step).is_err());
    }

    #[test]
    fn halves_become_the_same_numbers() {
        for (half, number) in [
            (0x0000, 0.0),
            (0x3c00, 1.0),
            (0xc100, -2.5),
            (0x7bff, 65_504.0),
            (0x0001, 5.960_464_5e-8),
            (0x8400, -6.103_515_6e-5),
        ] {
            assert_eq!(from_half(half), number, "{half:x}");
        }
    }
}
