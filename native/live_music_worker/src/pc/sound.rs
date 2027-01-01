//! Turns sound tokens into sound.

use super::engine::{Duty, Engine, Model, Port};
use crate::{
    samples,
    score::{Step, TOKENS},
};
use anyhow::{Result, bail};
use sgt_live_music_protocol::{BLOCK_BYTES, CHANNELS, STEP_SAMPLES};
use std::path::Path;

/// What the decoder carries from one step to the next: its input, its output and its size.
const CARRIED: [(&str, &str, &[usize]); 18] = [
    ("state_u0a", "new_state_u0a", &[1, 512, 2, 5]),
    ("state_u0b", "new_state_u0b", &[1, 512, 2, 5]),
    ("state_u1a", "new_state_u1a", &[1, 1024, 2, 5]),
    ("state_u1b", "new_state_u1b", &[1, 1024, 2, 5]),
    ("state_g0a", "new_state_g0a", &[2, 256, 2, 10]),
    ("state_g0b", "new_state_g0b", &[2, 256, 2, 10]),
    ("state_g1a", "new_state_g1a", &[2, 256, 2, 20]),
    ("state_g1b", "new_state_g1b", &[2, 256, 2, 20]),
    ("state_g2a", "new_state_g2a", &[2, 256, 2, 40]),
    ("state_g2b", "new_state_g2b", &[2, 256, 2, 40]),
    ("state_g3a", "new_state_g3a", &[2, 128, 2, 120]),
    ("state_g3b", "new_state_g3b", &[2, 128, 2, 120]),
    ("state_g4a", "new_state_g4a", &[2, 128, 2, 240]),
    ("state_g4b", "new_state_g4b", &[2, 128, 2, 240]),
    ("state_g5a", "new_state_g5a", &[2, 64, 2, 480]),
    ("state_g5b", "new_state_g5b", &[2, 64, 2, 480]),
    ("state_gout", "new_state_gout", &[2, 64, 6, 480]),
    ("state_ola", "new_state_ola", &[2, 480]),
];

pub(crate) struct Sound {
    decoder: Model,
    block: Vec<u8>,
}

impl Sound {
    pub(crate) fn load(engine: &Engine, models: &Path, threads: usize) -> Result<Self> {
        let mut inputs = vec![Port::whole("tokens", &[TOKENS]), Port::real("gate", &[1])];
        inputs.extend(CARRIED.map(|(name, _, shape)| Port::real(name, shape)));
        let mut decoder = engine.open(&models.join("sound.onnx"), inputs, Duty::Always(threads))?;
        decoder.input::<f32>("gate")?.fill(1.0);
        Ok(Self {
            decoder,
            block: Vec::with_capacity(BLOCK_BYTES),
        })
    }

    pub(crate) fn start_over(&mut self) -> Result<()> {
        self.block.clear();
        for (carried, _, _) in CARRIED {
            self.decoder.input::<f32>(carried)?.fill(0.0);
        }
        Ok(())
    }

    /// Adds a step to the block, and returns the block once it is full.
    pub(crate) fn add(&mut self, tokens: &Step) -> Result<Option<Vec<u8>>> {
        self.decoder.input("tokens")?.copy_from_slice(tokens);
        self.decoder.run()?;
        for (input, output, _) in CARRIED {
            self.decoder.feed_back(output, input)?;
        }
        let block = &mut self.block;
        self.decoder
            .output::<f32, _>("audio", |audio| append(block, audio))??;
        if self.block.len() < BLOCK_BYTES {
            return Ok(None);
        }
        let empty = Vec::with_capacity(BLOCK_BYTES);
        Ok(Some(std::mem::replace(&mut self.block, empty)))
    }
}

/// Adds sound that has all left samples first.
fn append(block: &mut Vec<u8>, audio: &[f32]) -> Result<()> {
    if audio.len() != STEP_SAMPLES * CHANNELS {
        bail!("the sound decoder returned sound of another length");
    }
    let (left, right) = audio.split_at(STEP_SAMPLES);
    samples::append(block, left, right);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_whole_step_of_sound_is_taken() {
        let audio = vec![0.0; STEP_SAMPLES * CHANNELS];
        let mut block = Vec::new();
        append(&mut block, &audio).unwrap();
        assert_eq!(block.len() * 4, BLOCK_BYTES);
        assert!(append(&mut block, &audio[1..]).is_err());
    }
}
