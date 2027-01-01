//! Two ways to run the models, chosen by the runtime the host hands over: OpenVINO on the
//! processor, or ONNX Runtime with DirectML on a graphics card.
//!
//! Every model here takes and returns the same sizes each time, so its inputs are laid out
//! once. Callers write into them, run, and read the outputs.

use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};

mod graphics;
mod processor;

/// The numbers one input or output holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Real,
    Whole,
    /// Whole numbers of half the size.
    Small,
}

/// A named block of numbers a model takes.
pub(crate) struct Port {
    pub name: &'static str,
    pub kind: Kind,
    pub shape: Vec<usize>,
}

impl Port {
    pub(crate) fn real(name: &'static str, shape: &[usize]) -> Self {
        Self::new(name, Kind::Real, shape)
    }

    pub(crate) fn whole(name: &'static str, shape: &[usize]) -> Self {
        Self::new(name, Kind::Whole, shape)
    }

    pub(crate) fn small(name: &'static str, shape: &[usize]) -> Self {
        Self::new(name, Kind::Small, shape)
    }

    fn new(name: &'static str, kind: Kind, shape: &[usize]) -> Self {
        let shape = shape.to_vec();
        Self { name, kind, shape }
    }
}

/// A Rust number type that a block can hold.
pub(crate) trait Number: graphics::Stored + Copy {
    const KIND: Kind;
}

impl Number for f32 {
    const KIND: Kind = Kind::Real;
}

impl Number for i64 {
    const KIND: Kind = Kind::Whole;
}

impl Number for i32 {
    const KIND: Kind = Kind::Small;
}

/// How often a model runs.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Duty {
    /// For every step of the music, with this many processor threads.
    Always(usize),
    /// Only when the listener changes the mix, and beside the music. So one processor thread
    /// does it, and a graphics card is left alone.
    Sometimes,
}

pub(crate) enum Engine {
    Graphics(graphics::Runtime),
    Processor(processor::Runtime),
}

impl Engine {
    /// Loads the runtime library. A process can only do this once.
    pub(crate) fn start(directory: &Path) -> Result<Self> {
        let directory = plain(directory);
        if directory.join(processor::LIBRARY).is_file() {
            processor::Runtime::start(&directory).map(Self::Processor)
        } else {
            graphics::Runtime::start(&directory).map(Self::Graphics)
        }
    }

    pub(crate) fn is_processor(&self) -> bool {
        matches!(self, Self::Processor(_))
    }

    pub(crate) fn open(&self, model: &Path, inputs: Vec<Port>, duty: Duty) -> Result<Model> {
        let path = plain(model);
        let opened = match self {
            Self::Graphics(runtime) => runtime.open(&path, inputs, duty).map(Model::Graphics),
            Self::Processor(runtime) => runtime.open(&path, inputs, duty).map(Model::Processor),
        };
        opened.with_context(|| format!("load model {}", path.display()))
    }
}

/// A model that is ready to run, with its inputs.
pub(crate) enum Model {
    Graphics(graphics::Model),
    Processor(processor::Model),
}

impl Model {
    /// The values of an input. They stay as they are until somebody writes others.
    pub(crate) fn input<T: Number>(&mut self, name: &str) -> Result<&mut [T]> {
        match self {
            Self::Graphics(model) => model.input(name),
            Self::Processor(model) => model.input(name),
        }
    }

    pub(crate) fn run(&mut self) -> Result<()> {
        match self {
            Self::Graphics(model) => model.run(),
            Self::Processor(model) => model.run(),
        }
    }

    /// Hands an output of the last run to `read`.
    pub(crate) fn output<T: Number, R>(
        &self,
        name: &str,
        read: impl FnOnce(&[T]) -> R,
    ) -> Result<R> {
        match self {
            Self::Graphics(model) => model.output(name, read),
            Self::Processor(model) => model.output(name, read),
        }
    }

    /// Writes an output of the last run back into an input.
    pub(crate) fn feed_back(&mut self, output: &str, input: &str) -> Result<()> {
        // Outputs and inputs never share memory, but one borrow cannot show that.
        let values = self.output::<f32, _>(output, <[f32]>::to_vec)?;
        let target = self.input::<f32>(input)?;
        if target.len() != values.len() {
            bail!("{output} does not fit into {input}");
        }
        target.copy_from_slice(&values);
        Ok(())
    }
}

/// Drops the `\\?\` prefix from a drive path, which OpenVINO cannot take.
fn plain(path: &Path) -> PathBuf {
    path.to_str()
        .and_then(|text| text.strip_prefix(r"\\?\"))
        .filter(|rest| rest.as_bytes().get(1) == Some(&b':'))
        .map_or_else(|| path.to_path_buf(), PathBuf::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_drive_paths_lose_their_prefix() {
        for (given, expected) in [
            (r"\\?\C:\models\a.onnx", r"C:\models\a.onnx"),
            (r"C:\models", r"C:\models"),
            (r"\\?\UNC\server\share", r"\\?\UNC\server\share"),
        ] {
            assert_eq!(plain(Path::new(given)), PathBuf::from(expected));
        }
    }
}
