//! Sound as the host wants it.

/// Adds left and right samples in turns, as 16-bit numbers.
pub(crate) fn append(block: &mut Vec<u8>, left: &[f32], right: &[f32]) {
    for (left, right) in left.iter().zip(right) {
        for sample in [left, right] {
            let sample = (sample.clamp(-1.0, 1.0) * f32::from(i16::MAX)) as i16;
            block.extend(sample.to_le_bytes());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_take_turns_and_stay_in_range() {
        let mut block = Vec::new();
        append(&mut block, &[1.5, 0.0], &[-0.5, 0.0]);
        assert_eq!(block.len(), 8);
        assert_eq!(block[..2], i16::MAX.to_le_bytes());
        assert_eq!(block[2..4], (-16_383_i16).to_le_bytes());
    }
}
