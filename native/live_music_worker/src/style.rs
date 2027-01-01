//! Turns the listener's prompts into the style the composer follows.

use crate::{
    composer::{Style, TOKENS},
    engine::{Duty, Engine, Model, Port},
    words::Words,
};
use anyhow::{Context, Result};
use sgt_live_music_protocol::Prompt;
use std::{collections::HashMap, path::Path};

/// The longest prompt the model reads, in word pieces.
const LENGTH: usize = 128;
const MEANING: usize = 768;
const START: i32 = 1;
/// Turning a knob uses the same texts again and again.
const REMEMBERED: usize = 256;

pub(crate) struct Stylist {
    words: Words,
    reader: Model,
    mapper: Model,
    namer: Model,
    meanings: HashMap<String, Vec<f32>>,
}

impl Stylist {
    pub(crate) fn load(engine: &Engine, models: &Path) -> Result<Self> {
        let open = |name: &str, inputs| engine.open(&models.join(name), inputs, Duty::Sometimes);
        Ok(Self {
            words: Words::load(&models.join("vocabulary.json"))?,
            reader: open(
                "text.onnx",
                vec![
                    Port::small("ids", &[1, LENGTH]),
                    Port::real("paddings", &[1, LENGTH]),
                ],
            )?,
            mapper: open("mapper.onnx", vec![Port::real("embedding", &[1, MEANING])])?,
            namer: open("quantizer.onnx", vec![Port::real("style", &[1, MEANING])])?,
            meanings: HashMap::new(),
        })
    }

    /// The style in the middle of all prompts, closer to the ones with more weight.
    pub(crate) fn blend(&mut self, prompts: &[Prompt]) -> Result<Style> {
        let total: f32 = prompts.iter().map(|prompt| prompt.weight).sum();
        let mut blend = vec![0.0; MEANING];
        for prompt in prompts {
            let share = prompt.weight / total;
            for (sum, value) in blend.iter_mut().zip(self.meaning(&prompt.text)?) {
                *sum += share * value;
            }
        }
        self.mapper.input("embedding")?.copy_from_slice(&blend);
        self.mapper.run()?;
        let style = self.mapper.output::<f32, _>("style", <[f32]>::to_vec)?;
        let length = style.iter().map(|value| value * value).sum::<f32>().sqrt();
        for (target, value) in self.namer.input("style")?.iter_mut().zip(style) {
            *target = value / length;
        }
        self.namer.run()?;
        let tokens = self
            .namer
            .output::<i32, _>("tokens", |tokens| <[i32; TOKENS]>::try_from(tokens))?
            .context("the music model named the style in another way")?;
        Ok(tokens.map(i64::from))
    }

    fn meaning(&mut self, text: &str) -> Result<&[f32]> {
        if !self.meanings.contains_key(text) {
            if self.meanings.len() >= REMEMBERED {
                self.meanings.clear();
            }
            let meaning = self.read(text)?;
            self.meanings.insert(text.to_owned(), meaning);
        }
        Ok(&self.meanings[text])
    }

    fn read(&mut self, text: &str) -> Result<Vec<f32>> {
        let mut pieces = self.words.split(text);
        pieces.insert(0, START);
        pieces.truncate(LENGTH);
        let ids = self.reader.input::<i32>("ids")?;
        ids.fill(0);
        ids[..pieces.len()].copy_from_slice(&pieces);
        let empty = self.reader.input::<f32>("paddings")?;
        empty.fill(1.0);
        empty[..pieces.len()].fill(0.0);
        self.reader.run()?;
        self.reader.output::<f32, _>("embedding", <[f32]>::to_vec)
    }
}
