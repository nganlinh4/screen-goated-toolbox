//! The innermost loop: 16 outputs, two halves of every input.

use super::{Cell, Halves, INPUTS, OUTPUTS};

type Sums = ([i32; OUTPUTS], [i32; OUTPUTS]);

/// Whether this processor multiplies 8-bit tables in hardware (`i8mm`). Without that the
/// music cannot keep up.
#[cfg(target_arch = "aarch64")]
pub(in crate::phone) fn is_fast() -> bool {
    std::arch::is_aarch64_feature_detected!("i8mm")
}

/// The sums of `weight * high half` and of `weight * low half` for each output.
pub(super) fn products(weights: &[Cell], input: &[Halves]) -> Sums {
    #[cfg(target_arch = "aarch64")]
    if is_fast() {
        // SAFETY: the processor has just been asked for the instruction.
        return unsafe { fast(weights, input) };
    }
    simple(weights, input)
}

fn simple(weights: &[Cell], input: &[Halves]) -> Sums {
    let (mut high, mut low) = ([0; OUTPUTS], [0; OUTPUTS]);
    for (cell, halves) in weights.iter().zip(input) {
        for (output, weights) in cell.as_chunks::<INPUTS>().0.iter().enumerate() {
            for (index, &weight) in weights.iter().enumerate() {
                high[output] += i32::from(weight) * i32::from(halves[index]);
                low[output] += i32::from(weight) * i32::from(halves[INPUTS + index]);
            }
        }
    }
    (high, low)
}

/// One `smmla` takes the weights of two outputs and both halves of 8 inputs.
#[cfg(target_arch = "aarch64")]
#[target_feature(enable = "neon,i8mm")]
fn fast(weights: &[Cell], input: &[Halves]) -> Sums {
    use std::arch::{
        aarch64::{int32x4_t, vdupq_n_s32, vld1q_s8, vst1q_s32, vuzp1q_s32, vuzp2q_s32},
        asm,
    };
    const PAIRS: usize = OUTPUTS / 2;
    let mut sums: [int32x4_t; PAIRS] = [vdupq_n_s32(0); PAIRS];
    for (cell, halves) in weights.iter().zip(input) {
        // SAFETY: an input cell holds the 16 bytes that are read.
        let halves = unsafe { vld1q_s8(halves.as_ptr()) };
        for (sum, weights) in sums.iter_mut().zip(cell.as_chunks::<{ 2 * INPUTS }>().0) {
            // SAFETY: the same for the weights. The instruction, which the compiler does not
            // offer yet, only reads and writes these registers.
            unsafe {
                let weights = vld1q_s8(weights.as_ptr());
                asm!(
                    "smmla {sum:v}.4s, {weights:v}.16b, {halves:v}.16b",
                    sum = inout(vreg) *sum,
                    weights = in(vreg) weights,
                    halves = in(vreg) halves,
                    options(pure, nomem, nostack, preserves_flags),
                );
            }
        }
    }
    let (mut high, mut low) = ([0; OUTPUTS], [0; OUTPUTS]);
    for (half, pair) in sums.as_chunks::<2>().0.iter().enumerate() {
        // SAFETY: each place is followed by four numbers of its own.
        unsafe {
            vst1q_s32(high[4 * half..].as_mut_ptr(), vuzp1q_s32(pair[0], pair[1]));
            vst1q_s32(low[4 * half..].as_mut_ptr(), vuzp2q_s32(pair[0], pair[1]));
        }
    }
    (high, low)
}

#[cfg(all(test, target_arch = "aarch64"))]
mod tests {
    use super::*;

    #[test]
    fn the_fast_way_gives_the_same_sums() {
        let number = |index: usize| (index * 167 % 255) as i32 as i8;
        let weights: Vec<Cell> = (0..50)
            .map(|cell| std::array::from_fn(|index| number(cell * 128 + index)))
            .collect();
        let input: Vec<Halves> = (0..50)
            .map(|cell| std::array::from_fn(|index| number(cell * 41 + index * 3)))
            .collect();
        assert!(is_fast(), "this phone has no i8mm");
        assert_eq!(products(&weights, &input), simple(&weights, &input));
    }
}
