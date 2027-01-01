//! A small lossless FLAC writer, so a recording uploads in about half the bytes
//! of its WAV file. Shared by the host and the recorder. It covers 16-bit PCM and the format's fixed predictors.

const BLOCK_SIZE: usize = 4096;
const MAX_ORDER: usize = 4;
const MAX_PARTITION_ORDER: u32 = 6;
const MAX_RICE_PARAMETER: u32 = 14;
/// STREAMINFO keeps the sample rate in 20 bits, and channels are stored one by one.
const MAX_SAMPLE_RATE: u32 = (1 << 20) - 1;
const MAX_CHANNELS: usize = 8;

/// Nothing when FLAC cannot hold this sound.
pub(crate) fn encode(samples: &[i16], sample_rate: u32, channels: usize) -> Option<Vec<u8>> {
    if !(1..=MAX_CHANNELS).contains(&channels)
        || !(1..=MAX_SAMPLE_RATE).contains(&sample_rate)
        || samples.is_empty()
        || !samples.len().is_multiple_of(channels)
    {
        return None;
    }
    let mut out = Bits::default();
    stream_info(&mut out, samples.len() / channels, sample_rate, channels);
    for (index, block) in samples.chunks(BLOCK_SIZE * channels).enumerate() {
        frame(&mut out, u32::try_from(index).ok()?, block, channels);
    }
    Some(out.bytes)
}

fn stream_info(out: &mut Bits, frames: usize, sample_rate: u32, channels: usize) {
    out.bytes.extend_from_slice(b"fLaC");
    out.write(0x80, 8); // The last metadata block, of type STREAMINFO.
    out.write(34, 24);
    out.write(BLOCK_SIZE as u32, 16);
    out.write(BLOCK_SIZE as u32, 16);
    out.write(0, 24); // Smallest and largest frame: unknown.
    out.write(0, 24);
    out.write(sample_rate, 20);
    out.write(channels as u32 - 1, 3);
    out.write(16 - 1, 5);
    out.write((frames as u64 >> 32) as u32 & 0xf, 4);
    out.write(frames as u32, 32);
    for _ in 0..4 {
        out.write(0, 32); // No checksum of the whole sound; every frame has its own.
    }
}

fn frame(out: &mut Bits, index: u32, block: &[i16], channels: usize) {
    let start = out.bytes.len();
    let length = block.len() / channels;
    out.write(0xfff8, 16); // Frame sync, with a fixed block size.
    out.write(0b0111_0000, 8); // The length follows; the sample rate is in STREAMINFO.
    out.write((channels as u32 - 1) << 4 | 0b1000, 8); // Separate channels of 16 bits.
    write_frame_number(out, index);
    out.write(length as u32 - 1, 16);
    out.write(u32::from(crc8(&out.bytes[start..])), 8);
    let mut channel = Vec::with_capacity(length);
    for offset in 0..channels {
        channel.clear();
        channel.extend(
            block
                .iter()
                .skip(offset)
                .step_by(channels)
                .map(|&s| i32::from(s)),
        );
        subframe(out, &channel);
    }
    out.align();
    out.write(u32::from(crc16(&out.bytes[start..])), 16);
}

/// The number is stored the way UTF-8 stores a character, extended to 31 bits.
fn write_frame_number(out: &mut Bits, index: u32) {
    if index < 0x80 {
        out.write(index, 8);
        return;
    }
    let bits = 32 - index.leading_zeros();
    let following = (2..=6)
        .find(|&n| bits <= n * 5 + 1)
        .map_or(5, |bytes| bytes - 1);
    let lead = 0xff00_u32 >> (following + 1) & 0xff;
    out.write(lead | index >> (following * 6), 8);
    for part in (0..following).rev() {
        out.write(0x80 | index >> (part * 6) & 0x3f, 8);
    }
}

fn subframe(out: &mut Bits, samples: &[i32]) {
    if samples.iter().all(|&sample| sample == samples[0]) {
        out.write(0, 8); // One constant value.
        out.write(samples[0] as u32 & 0xffff, 16);
        return;
    }
    let (order, residual) = best_prediction(samples);
    let plan = RicePlan::best(&residual, samples.len(), order);
    if plan.bits >= samples.len() * 16 {
        out.write(0b10, 8); // Stored as it is.
        for &sample in samples {
            out.write(sample as u32 & 0xffff, 16);
        }
        return;
    }
    out.write((0b001000 | order as u32) << 1, 8);
    for &sample in &samples[..order] {
        out.write(sample as u32 & 0xffff, 16);
    }
    plan.write(out, &residual, samples.len(), order);
}

/// Predicts each sample from the ones before it and keeps the smallest error.
fn best_prediction(samples: &[i32]) -> (usize, Vec<u32>) {
    let mut difference = samples.to_vec();
    let mut best = (0, difference.clone(), magnitude(&difference));
    for order in 1..=MAX_ORDER.min(samples.len() - 1) {
        for at in (order..samples.len()).rev() {
            difference[at] -= difference[at - 1];
        }
        let size = magnitude(&difference[order..]);
        if size < best.2 {
            best = (order, difference[order..].to_vec(), size);
        }
    }
    let folded = best.1.iter().map(|&value| fold(value)).collect();
    (best.0, folded)
}

fn magnitude(values: &[i32]) -> u64 {
    values
        .iter()
        .map(|value| u64::from(value.unsigned_abs()))
        .sum()
}

/// Interleaves negative and positive numbers, so small ones stay small.
fn fold(value: i32) -> u32 {
    (value << 1 ^ value >> 31) as u32
}

/// How the prediction errors are split and written.
struct RicePlan {
    partition_order: u32,
    parameters: Vec<u32>,
    bits: usize,
}

impl RicePlan {
    fn best(residual: &[u32], length: usize, order: usize) -> Self {
        (0..=MAX_PARTITION_ORDER)
            .filter(|&split| length.is_multiple_of(1 << split) && length >> split > order)
            .map(|split| Self::with_partitions(residual, length, order, split))
            .min_by_key(|plan| plan.bits)
            .expect("an unsplit block is always possible")
    }

    fn with_partitions(residual: &[u32], length: usize, order: usize, split: u32) -> Self {
        let mut bits = order * 16 + 8;
        let parameters = partitions(residual, length, order, split)
            .map(|part| {
                let (parameter, size) = rice_parameter(part);
                bits += 4 + size;
                parameter
            })
            .collect();
        Self {
            partition_order: split,
            parameters,
            bits,
        }
    }

    fn write(&self, out: &mut Bits, residual: &[u32], length: usize, order: usize) {
        out.write(self.partition_order, 6);
        let parts = partitions(residual, length, order, self.partition_order);
        for (part, &parameter) in parts.zip(&self.parameters) {
            out.write(parameter, 4);
            for &value in part {
                out.write_zeros(value >> parameter);
                out.write(
                    1 << parameter | value & ((1 << parameter) - 1),
                    parameter + 1,
                );
            }
        }
    }
}

/// The first part is shorter, because the opening samples have no prediction.
fn partitions(
    residual: &[u32],
    length: usize,
    order: usize,
    split: u32,
) -> impl Iterator<Item = &[u32]> {
    let size = length >> split;
    let (first, rest) = residual.split_at(size - order);
    std::iter::once(first).chain(rest.chunks(size))
}

fn rice_parameter(part: &[u32]) -> (u32, usize) {
    let sum: u64 = part.iter().map(|&value| u64::from(value)).sum();
    let mean = sum / part.len().max(1) as u64;
    let guess = mean.max(1).ilog2().min(MAX_RICE_PARAMETER);
    (guess.saturating_sub(1)..=(guess + 1).min(MAX_RICE_PARAMETER))
        .map(|parameter| {
            let quotients: usize = part
                .iter()
                .map(|&value| (value >> parameter) as usize)
                .sum();
            (parameter, quotients + part.len() * (parameter as usize + 1))
        })
        .min_by_key(|&(_, bits)| bits)
        .expect("at least one parameter is tried")
}

#[derive(Default)]
struct Bits {
    bytes: Vec<u8>,
    pending: u64,
    count: u32,
}

impl Bits {
    fn write(&mut self, value: u32, bits: u32) {
        self.pending = self.pending << bits | u64::from(value);
        self.count += bits;
        while self.count >= 8 {
            self.count -= 8;
            self.bytes.push((self.pending >> self.count) as u8);
        }
    }

    fn write_zeros(&mut self, mut bits: u32) {
        while bits > 32 {
            self.write(0, 32);
            bits -= 32;
        }
        self.write(0, bits);
    }

    fn align(&mut self) {
        self.write(0, (8 - self.count) % 8);
    }
}

fn crc8(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0, |crc, &byte| {
        (0..8).fold(crc ^ byte, |crc, _| {
            crc << 1 ^ if crc & 0x80 != 0 { 0x07 } else { 0 }
        })
    })
}

fn crc16(bytes: &[u8]) -> u16 {
    bytes.iter().fold(0, |crc, &byte| {
        (0..8).fold(crc ^ u16::from(byte) << 8, |crc, _| {
            crc << 1 ^ if crc & 0x8000 != 0 { 0x8005 } else { 0 }
        })
    })
}

#[cfg(test)]
#[path = "flac_tests.rs"]
pub(crate) mod tests;
