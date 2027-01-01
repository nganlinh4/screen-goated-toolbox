//! Writes the music, one step of 40 milliseconds at a time.
//!
//! A large model looks at the last steps and the wanted style and describes the next step.
//! A small one turns that into twelve sound tokens.

use super::engine::{Duty, Engine, Model, Port};
use crate::{
    chance::Chance,
    score::{self, BEST_CHOICES, CHOICES, Step, Style, TEMPERATURE, TOKENS, WISHES},
};
use anyhow::{Result, bail};
use std::path::Path;

const LAYERS: usize = 12;
/// How many steps the model remembers.
const MEMORY: usize = 41;
const HEADS: usize = 8;
const HEAD: usize = 128;
const HIDDEN: usize = 1_024;

/// Hides an empty place in the memory.
const HIDDEN_PLACE: f32 = -1e9;

const MEMORIES: [(&str, &str); 4] = [
    ("self_k", "new_self_k"),
    ("self_v", "new_self_v"),
    ("cross_k", "new_cross_k"),
    ("cross_v", "new_cross_v"),
];

pub(crate) struct Composer {
    writer: Model,
    picker: Model,
    chance: Chance,
    steps: usize,
}

impl Composer {
    pub(crate) fn load(engine: &Engine, models: &Path, threads: usize) -> Result<Self> {
        let mut inputs = vec![
            Port::whole("cond", &[1, WISHES]),
            Port::whole("prev_tokens", &[TOKENS]),
            Port::real("cache_bias", &[MEMORY]),
        ];
        inputs
            .extend(MEMORIES.map(|(name, _)| Port::real(name, &[LAYERS, 1, MEMORY, HEADS, HEAD])));
        let duty = Duty::Always(threads);
        let writer = engine.open(&models.join("composer.onnx"), inputs, duty)?;
        let mut picker = engine.open(
            &models.join("sampler.onnx"),
            vec![
                Port::real("hidden", &[1, HIDDEN]),
                Port::real("temperature", &[1]),
                Port::whole("top_k", &[1]),
                Port::real("gumbel", &[TOKENS, CHOICES]),
                Port::whole("forced", &[TOKENS]),
            ],
            duty,
        )?;
        picker.input::<f32>("temperature")?.fill(TEMPERATURE);
        picker.input::<i64>("top_k")?.fill(BEST_CHOICES as i64);
        // Every token is the model's own choice.
        picker.input::<i64>("forced")?.fill(-1);
        let mut composer = Self {
            writer,
            picker,
            chance: Chance::new(),
            steps: 0,
        };
        composer.start_over()?;
        Ok(composer)
    }

    /// Forgets the music so far.
    pub(crate) fn start_over(&mut self) -> Result<()> {
        self.steps = 0;
        self.writer.input::<i64>("prev_tokens")?.fill(0);
        self.writer.input::<f32>("cache_bias")?.fill(HIDDEN_PLACE);
        for (memory, _) in MEMORIES {
            self.writer.input::<f32>(memory)?.fill(0.0);
        }
        Ok(())
    }

    /// Steers every step from now on.
    pub(crate) fn follow(&mut self, style: &Style, drums: bool) -> Result<()> {
        self.writer
            .input("cond")?
            .copy_from_slice(&score::wishes(style, drums));
        Ok(())
    }

    pub(crate) fn step(&mut self) -> Result<Step> {
        self.writer.run()?;
        let place = self.steps % MEMORY;
        for (memory, new) in MEMORIES {
            let values = self.writer.output::<f32, _>(new, <[f32]>::to_vec)?;
            remember(self.writer.input(memory)?, &values, place)?;
        }
        self.writer.input::<f32>("cache_bias")?[place] = 0.0;
        self.steps += 1;

        let hidden = self.writer.output::<f32, _>("hidden", <[f32]>::to_vec)?;
        self.picker.input("hidden")?.copy_from_slice(&hidden);
        self.chance.fill(self.picker.input("gumbel")?);
        self.picker.run()?;
        let tokens = self
            .picker
            .output::<i64, _>("tokens", |tokens| Step::try_from(tokens))??;
        self.writer.input("prev_tokens")?.copy_from_slice(&tokens);
        Ok(tokens)
    }
}

/// Puts what the model noted about a step into its place, in every layer.
fn remember(memory: &mut [f32], new: &[f32], place: usize) -> Result<()> {
    const NOTE: usize = HEADS * HEAD;
    if new.len() != LAYERS * NOTE || memory.len() != LAYERS * MEMORY * NOTE {
        bail!("the music model returned notes of another size");
    }
    let layers = memory.as_chunks_mut::<{ MEMORY * NOTE }>().0;
    for (layer, note) in layers.iter_mut().zip(new.as_chunks::<NOTE>().0) {
        layer[place * NOTE..][..NOTE].copy_from_slice(note);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_step_is_remembered_in_every_layer_at_its_own_place() {
        const NOTE: usize = HEADS * HEAD;
        let mut memory = vec![0.0; LAYERS * MEMORY * NOTE];
        let new: Vec<f32> = (0..LAYERS * NOTE).map(|i| (i / NOTE + 1) as f32).collect();
        remember(&mut memory, &new, 40).unwrap();
        for layer in 0..LAYERS {
            let start = (layer * MEMORY + 40) * NOTE;
            assert!(
                memory[start..start + NOTE]
                    .iter()
                    .all(|&v| v == (layer + 1) as f32)
            );
            assert!(memory[start - NOTE..start].iter().all(|&v| v == 0.0));
        }
        assert!(remember(&mut memory, &new[1..], 0).is_err());
    }
}
