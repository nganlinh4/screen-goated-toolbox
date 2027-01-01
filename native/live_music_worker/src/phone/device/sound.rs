//! Turns sound tokens into sound: the decoder on the graphics chip, the rest beside it.

use super::{litert::Graph, pace::Pace};
use crate::{
    phone::{
        codes::{self, Codes},
        waves::{self, Waves},
    },
    samples,
    score::Step,
};
use anyhow::Result;
use sgt_live_music_protocol::{BLOCK_BYTES, STEPS_PER_BLOCK};

pub(crate) struct Sound {
    graph: Graph,
    codes: Codes,
    waves: Waves,
    pace: Pace,
    /// The steps of a block that is not complete yet.
    waiting: Vec<f32>,
}

impl Sound {
    pub(super) fn new(graph: Graph, codes: Codes, waves: Waves, pace: Pace) -> Self {
        Self {
            graph,
            codes,
            waves,
            pace,
            waiting: Vec::with_capacity(STEPS_PER_BLOCK * codes::SIZE),
        }
    }

    pub(crate) fn start_over(&mut self) -> Result<()> {
        self.pace.settle();
        self.waiting.clear();
        self.waves.start_over();
        self.graph.start_over()
    }

    /// Adds a step to the block, and returns the block once it is full.
    pub(crate) fn add(&mut self, tokens: &Step) -> Result<Option<Vec<u8>>> {
        let Self {
            graph,
            codes,
            waves,
            pace,
            waiting,
        } = self;
        pace.step(|| {
            waiting.extend(codes.sum(tokens)?);
            if waiting.len() < STEPS_PER_BLOCK * codes::SIZE {
                return Ok(None);
            }
            let spectrum = graph.run("x", waiting, "spectrum")?;
            waiting.clear();
            let [left, right] = waves.play(&spectrum)?;
            let mut block = Vec::with_capacity(BLOCK_BYTES);
            samples::append(&mut block, &left, &right);
            Ok(Some(block))
        })
    }
}

pub(super) const WINDOW: usize = waves::FRAME;

#[cfg(test)]
mod tests {
    use crate::{
        phone::{
            device::Stage,
            tables::{Reading, Tables},
            test_models,
        },
        score::TOKENS,
    };

    #[test]
    #[ignore = "needs the pack on a phone"]
    fn samples_are_those_of_the_original() {
        let models = test_models();
        let pack = models.parent().unwrap().parent().unwrap();
        let reference = models.join("reference-music.safetensors");
        let reference = Tables::open(&reference, Reading::Now).unwrap();
        let tokens: &[i32] = reference.get("tokens").unwrap();
        let wanted: &[f32] = reference.get("sound").unwrap();
        let mut sound = Stage::at(pack).unwrap().sound().unwrap();
        // The second time shows whether anything of the first one stays behind.
        for _ in 0..2 {
            sound.start_over().unwrap();
            let mut samples = Vec::new();
            for step in tokens.chunks_exact(TOKENS) {
                let step = std::array::from_fn(|index| step[index].into());
                samples.extend(sound.add(&step).unwrap().unwrap_or_default());
            }
            let (mut signal, mut noise) = (0.0, 0.0);
            for (sample, wanted) in samples.as_chunks().0.iter().zip(wanted) {
                let sample = f32::from(i16::from_le_bytes(*sample)) / f32::from(i16::MAX);
                signal += wanted * wanted;
                noise += (sample - wanted.clamp(-1.0, 1.0)).powi(2);
            }
            let distance = 10.0 * (signal / noise).log10();
            // The chip calculates with 16 bits. On a Pixel 9 this is 30.3 dB.
            println!("the difference is {distance:.1} dB below the music");
            assert!(samples.len() == 2 * wanted.len() && distance > 28.0);
        }
    }
}
