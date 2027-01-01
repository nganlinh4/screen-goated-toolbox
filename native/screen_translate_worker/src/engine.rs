//! Two ways to run the models, chosen by the runtime the host hands over.
//!
//! DirectML needs a graphics card with memory of its own. Everywhere else OpenVINO on
//! the processor is several times faster than integrated graphics, starts in seconds
//! and returns the same text.

use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};

mod graphics;
mod processor;

/// A named block of numbers a model takes.
pub(crate) struct Input<'a> {
    pub name: &'static str,
    pub shape: &'a [usize],
    pub values: &'a [f32],
}

/// What a model is for. It decides how an engine spreads the work.
#[derive(Clone, Copy)]
pub(crate) enum Role {
    Locator,
    Layout,
    /// Reads many lines, so it may run several passes at once.
    Reader,
    /// Small enough for one processor thread. Opened this many times.
    Classifier(usize),
}

#[derive(Clone)]
pub(crate) enum Engine {
    Graphics(graphics::Runtime),
    Processor(processor::Runtime),
}

impl Engine {
    /// Loads the runtime library. A process can only do this once.
    pub(crate) fn start(directory: &Path) -> Result<Self> {
        // OpenVINO cannot take the `\\?\` form that canonical paths have.
        let directory = plain(directory);
        if directory.join(processor::LIBRARY).is_file() {
            processor::Runtime::start(&directory).map(Self::Processor)
        } else {
            graphics::Runtime::start(&directory).map(Self::Graphics)
        }
    }

    /// Opens a model. Every runner it returns can run at the same time as the others.
    pub(crate) fn open(&self, model: &Path, role: Role) -> Result<Vec<Runner>> {
        let model = plain(model);
        let runners = match self {
            Self::Graphics(runtime) => runtime.open(&model, role),
            Self::Processor(runtime) => runtime.open(&model, role),
        };
        runners.with_context(|| format!("load model {}", model.display()))
    }

    /// Opens a model that only ever runs once at a time.
    pub(crate) fn open_one(&self, model: &Path, role: Role) -> Result<Runner> {
        self.open(model, role)?.pop().context("model has no runner")
    }

    /// The processor is fastest with one large model at a time. A graphics card waits
    /// for its driver in between, so there models take turns.
    pub(crate) fn is_processor(&self) -> bool {
        matches!(self, Self::Processor(_))
    }
}

/// A model that is ready to run.
pub(crate) enum Runner {
    Graphics(graphics::Runner),
    Processor(processor::Runner),
}

impl Runner {
    /// Runs the model once and hands its outputs to `read`.
    pub(crate) fn run<T>(
        &mut self,
        inputs: &[Input<'_>],
        read: impl FnOnce(&Outputs<'_>) -> Result<T>,
    ) -> Result<T> {
        match self {
            Self::Graphics(runner) => read(&Outputs::Graphics(runner.run(inputs)?)),
            Self::Processor(runner) => read(&Outputs::Processor(runner.run(inputs)?)),
        }
    }
}

impl Runner {
    /// Brings back a large model that was put away, for inputs of these sizes.
    pub(crate) fn prepare(&mut self, sizes: &[(&'static str, &[usize])]) -> Result<()> {
        match self {
            Self::Graphics(_) => Ok(()),
            Self::Processor(runner) => runner.prepare(sizes),
        }
    }

    /// Returns the memory of a large model on the processor until it is prepared or run
    /// again. Graphics cards keep their models.
    pub(crate) fn put_away(&mut self) {
        if let Self::Processor(runner) = self {
            runner.put_away();
        }
    }
}

pub(crate) enum Outputs<'a> {
    Graphics(graphics::Outputs<'a>),
    Processor(processor::Outputs),
}

impl Outputs<'_> {
    pub(crate) fn len(&self) -> usize {
        match self {
            Self::Graphics(outputs) => outputs.len(),
            Self::Processor(outputs) => outputs.len(),
        }
    }

    pub(crate) fn scores(&self, index: usize) -> Result<(Vec<i64>, &[f32])> {
        self.check(index)?;
        match self {
            Self::Graphics(outputs) => graphics::values(outputs, index),
            Self::Processor(outputs) => processor::values(outputs, index),
        }
    }

    pub(crate) fn tokens(&self, index: usize) -> Result<(Vec<i64>, &[i64])> {
        self.check(index)?;
        match self {
            Self::Graphics(outputs) => graphics::values(outputs, index),
            Self::Processor(outputs) => processor::values(outputs, index),
        }
    }

    fn check(&self, index: usize) -> Result<()> {
        if index >= self.len() {
            bail!("model returned too few outputs");
        }
        Ok(())
    }
}

/// Drops the `\\?\` prefix from a drive path. Other paths stay as they are.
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
