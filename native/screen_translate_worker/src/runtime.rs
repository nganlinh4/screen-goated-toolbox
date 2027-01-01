//! One ONNX Runtime environment and one way to open a model, shared by every model here.

use anyhow::{Context, Result, anyhow};
use ort::{
    environment::Environment,
    session::{
        Session,
        builder::{BuilderResult, GraphOptimizationLevel, SessionBuilder},
    },
};
use std::path::Path;

#[derive(Clone)]
pub(crate) struct Runtime(Environment);

impl Runtime {
    /// Loads the runtime library. A process can only do this once.
    pub(crate) fn start(directory: &Path) -> Result<Self> {
        let environment = ort::init_from(directory.join("onnxruntime.dll"))?
            .build()
            .context("start ONNX Runtime")?;
        Ok(Self(environment))
    }

    /// Opens a model on the graphics card. DirectML needs one run at a time and
    /// no memory patterns.
    pub(crate) fn open_on_gpu(
        &self,
        model: &Path,
        optimization: GraphOptimizationLevel,
    ) -> Result<Session> {
        let builder = plain(Session::builder(&self.0)?.with_intra_threads(2))?;
        let builder = plain(builder.with_inter_threads(1))?;
        let builder = plain(builder.with_memory_pattern(false))?;
        let builder = plain(builder.with_parallel_execution(false))?;
        let builder = plain(builder.with_optimization_level(optimization))?;
        let provider = ort::ep::DirectML::default().build().error_on_failure();
        load(plain(builder.with_execution_providers([provider]))?, model)
    }

    pub(crate) fn open_on_cpu(&self, model: &Path) -> Result<Session> {
        let builder = plain(Session::builder(&self.0)?.with_intra_threads(1))?;
        let builder = plain(builder.with_inter_threads(1))?;
        let provider = ort::ep::CPU::default().build().error_on_failure();
        load(plain(builder.with_execution_providers([provider]))?, model)
    }
}

/// Builder errors carry the builder, which cannot leave its thread, so keep only the text.
fn plain(result: BuilderResult) -> Result<SessionBuilder> {
    result.map_err(|error| anyhow!(error.to_string()))
}

fn load(mut builder: SessionBuilder, model: &Path) -> Result<Session> {
    builder
        .commit_from_file(model)
        .with_context(|| format!("load model {}", model.display()))
}
