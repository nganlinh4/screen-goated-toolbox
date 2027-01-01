//! The three models that know what words mean to the music model.

use super::engine::{Duty, Engine, Model, Port};
use crate::{
    score::{Style, TOKENS},
    style::MEANING,
    words::LENGTH,
};
use anyhow::{Context, Result};
use std::path::Path;

pub(crate) struct Meaning {
    reader: Model,
    mapper: Model,
    namer: Model,
}

impl Meaning {
    pub(crate) fn load(engine: &Engine, models: &Path) -> Result<Self> {
        let open = |name: &str, inputs| engine.open(&models.join(name), inputs, Duty::Sometimes);
        Ok(Self {
            reader: open(
                "text.onnx",
                vec![
                    Port::small("ids", &[1, LENGTH]),
                    Port::real("paddings", &[1, LENGTH]),
                ],
            )?,
            mapper: open("mapper.onnx", vec![Port::real("embedding", &[1, MEANING])])?,
            namer: open("quantizer.onnx", vec![Port::real("style", &[1, MEANING])])?,
        })
    }

    /// What a text means, from its word pieces.
    pub(crate) fn read(&mut self, pieces: &[i32]) -> Result<Vec<f32>> {
        let ids = self.reader.input::<i32>("ids")?;
        ids.fill(0);
        ids[..pieces.len()].copy_from_slice(pieces);
        let empty = self.reader.input::<f32>("paddings")?;
        empty.fill(1.0);
        empty[..pieces.len()].fill(0.0);
        self.reader.run()?;
        self.reader.output::<f32, _>("embedding", <[f32]>::to_vec)
    }

    /// The sound that belongs to a meaning.
    pub(crate) fn map(&mut self, meaning: &[f32]) -> Result<Vec<f32>> {
        self.mapper.input("embedding")?.copy_from_slice(meaning);
        self.mapper.run()?;
        self.mapper.output::<f32, _>("style", <[f32]>::to_vec)
    }

    /// The tokens for a sound that has the length one.
    pub(crate) fn name(&mut self, sound: &[f32]) -> Result<Style> {
        self.namer.input("style")?.copy_from_slice(sound);
        self.namer.run()?;
        let tokens = self
            .namer
            .output::<i32, _>("tokens", |tokens| <[i32; TOKENS]>::try_from(tokens))?
            .context("the music model named the style in another way")?;
        Ok(tokens.map(i64::from))
    }
}
