//! ONNX Runtime with DirectML.

use super::{Input, Role, Runner as AnyRunner};
use anyhow::{Context, Result, anyhow};
use ort::{
    environment::Environment,
    session::{
        Session, SessionInputValue, SessionOutputs,
        builder::{BuilderResult, GraphOptimizationLevel, SessionBuilder},
    },
    value::{PrimitiveTensorElementType, TensorRef},
};
use std::path::Path;

pub(crate) type Outputs<'a> = SessionOutputs<'a>;

#[derive(Clone)]
pub(crate) struct Runtime {
    environment: Environment,
    adapter: i32,
}

impl Runtime {
    pub(super) fn start(directory: &Path) -> Result<Self> {
        let environment = ort::init_from(directory.join("onnxruntime.dll"))?
            .build()
            .context("start ONNX Runtime")?;
        let adapter = sgt_screen_text_detector_protocol::adapter::roomiest();
        Ok(Self {
            environment,
            adapter: i32::try_from(adapter)?,
        })
    }

    pub(super) fn open(&self, model: &Path, role: Role) -> Result<Vec<AnyRunner>> {
        let (optimization, count) = match role {
            Role::Locator => (GraphOptimizationLevel::Disable, 1),
            Role::Layout => (GraphOptimizationLevel::All, 1),
            Role::Reader => (GraphOptimizationLevel::Level3, 1),
            Role::Classifier(count) => {
                return (0..count)
                    .map(|_| self.open_on_processor(model).map(runner))
                    .collect();
            }
        };
        (0..count)
            .map(|_| self.open_on_graphics(model, optimization).map(runner))
            .collect()
    }

    /// DirectML needs one run at a time and no memory patterns.
    fn open_on_graphics(
        &self,
        model: &Path,
        optimization: GraphOptimizationLevel,
    ) -> Result<Session> {
        let builder = text(Session::builder(&self.environment)?.with_intra_threads(2))?;
        let builder = text(builder.with_inter_threads(1))?;
        let builder = text(builder.with_memory_pattern(false))?;
        let builder = text(builder.with_parallel_execution(false))?;
        let builder = text(builder.with_optimization_level(optimization))?;
        let provider = ort::ep::DirectML::default()
            .with_device_id(self.adapter)
            .build()
            .error_on_failure();
        load(text(builder.with_execution_providers([provider]))?, model)
    }

    fn open_on_processor(&self, model: &Path) -> Result<Session> {
        let builder = text(Session::builder(&self.environment)?.with_intra_threads(1))?;
        let builder = text(builder.with_inter_threads(1))?;
        let provider = ort::ep::CPU::default().build().error_on_failure();
        load(text(builder.with_execution_providers([provider]))?, model)
    }
}

pub(crate) struct Runner(Session);

impl Runner {
    pub(super) fn run(&mut self, inputs: &[Input<'_>]) -> Result<Outputs<'_>> {
        let values = inputs
            .iter()
            .map(|input| {
                let tensor = TensorRef::from_array_view((input.shape.to_vec(), input.values))?;
                Ok((input.name, SessionInputValue::from(tensor)))
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(self.0.run(values)?)
    }
}

pub(super) fn values<'a, T: PrimitiveTensorElementType>(
    outputs: &'a Outputs<'_>,
    index: usize,
) -> Result<(Vec<i64>, &'a [T])> {
    let (shape, values) = outputs[index].try_extract_tensor::<T>()?;
    Ok((shape.to_vec(), values))
}

fn runner(session: Session) -> AnyRunner {
    AnyRunner::Graphics(Runner(session))
}

/// Builder errors carry the builder, which cannot leave its thread, so keep only the text.
fn text(result: BuilderResult) -> Result<SessionBuilder> {
    result.map_err(|error| anyhow!(error.to_string()))
}

fn load(mut builder: SessionBuilder, model: &Path) -> Result<Session> {
    Ok(builder.commit_from_file(model)?)
}
