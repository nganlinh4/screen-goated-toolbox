//! ONNX Runtime with DirectML.

use super::{Duty, Kind, Number, Port};
use anyhow::{Context, Result, anyhow};
use ort::{
    environment::Environment,
    session::{
        Session, SessionInputValue,
        builder::{BuilderResult, SessionBuilder},
    },
    value::TensorRef,
};
use std::path::Path;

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

    pub(super) fn open(&self, path: &Path, inputs: Vec<Port>, duty: Duty) -> Result<Model> {
        let builder = Session::builder(&self.environment)?;
        // The weights are packed in 8 bits. This unpacks them while loading, because
        // otherwise the card would do it again for every step.
        let builder = text(builder.with_config_entry("session.disable_quant_qdq", "1"))?;
        let mut builder = match duty {
            Duty::Always(_) => {
                // DirectML needs one run at a time and no memory patterns.
                let builder = text(builder.with_intra_threads(1))?;
                let builder = text(builder.with_memory_pattern(false))?;
                let builder = text(builder.with_parallel_execution(false))?;
                let provider = ort::ep::DirectML::default()
                    .with_device_id(self.adapter)
                    .build()
                    .error_on_failure();
                text(builder.with_execution_providers([provider]))?
            }
            Duty::Sometimes => {
                let builder = text(builder.with_intra_threads(1))?;
                let provider = ort::ep::CPU::default().build().error_on_failure();
                text(builder.with_execution_providers([provider]))?
            }
        };
        let session = builder.commit_from_file(path)?;
        let inputs = inputs
            .into_iter()
            .map(|port| {
                let values = Values::zeros(port.kind, port.shape.iter().product());
                (port, values)
            })
            .collect();
        Ok(Model {
            session,
            inputs,
            outputs: Vec::new(),
        })
    }
}

pub(crate) struct Model {
    session: Session,
    inputs: Vec<(Port, Values)>,
    outputs: Vec<(String, Values)>,
}

impl Model {
    pub(super) fn input<T: Number>(&mut self, name: &str) -> Result<&mut [T]> {
        let (_, values) = self
            .inputs
            .iter_mut()
            .find(|(port, _)| port.name == name)
            .with_context(|| format!("the model has no input {name}"))?;
        T::stored_mut(values).with_context(|| format!("{name} holds other numbers"))
    }

    pub(super) fn run(&mut self) -> Result<()> {
        let inputs = self
            .inputs
            .iter()
            .map(|(port, values)| {
                let shape = port.shape.clone();
                let value = match values {
                    Values::Real(values) => {
                        SessionInputValue::from(TensorRef::from_array_view((shape, &values[..]))?)
                    }
                    Values::Whole(values) => {
                        SessionInputValue::from(TensorRef::from_array_view((shape, &values[..]))?)
                    }
                    Values::Small(values) => {
                        SessionInputValue::from(TensorRef::from_array_view((shape, &values[..]))?)
                    }
                };
                Ok((port.name, value))
            })
            .collect::<Result<Vec<_>>>()?;
        let outputs = self.session.run(inputs)?;
        self.outputs.clear();
        for (name, value) in &outputs {
            let values = if let Ok((_, values)) = value.try_extract_tensor::<f32>() {
                Values::Real(values.to_vec())
            } else if let Ok((_, values)) = value.try_extract_tensor::<i64>() {
                Values::Whole(values.to_vec())
            } else {
                Values::Small(value.try_extract_tensor::<i32>()?.1.to_vec())
            };
            self.outputs.push((name.to_owned(), values));
        }
        Ok(())
    }

    pub(super) fn output<T: Number, R>(
        &self,
        name: &str,
        read: impl FnOnce(&[T]) -> R,
    ) -> Result<R> {
        let (_, values) = self
            .outputs
            .iter()
            .find(|(output, _)| output == name)
            .with_context(|| format!("the model has no output {name}"))?;
        T::stored(values)
            .map(read)
            .with_context(|| format!("{name} holds other numbers"))
    }
}

pub(crate) enum Values {
    Real(Vec<f32>),
    Whole(Vec<i64>),
    Small(Vec<i32>),
}

impl Values {
    fn zeros(kind: Kind, count: usize) -> Self {
        match kind {
            Kind::Real => Self::Real(vec![0.0; count]),
            Kind::Whole => Self::Whole(vec![0; count]),
            Kind::Small => Self::Small(vec![0; count]),
        }
    }
}

pub(crate) trait Stored: Sized {
    fn stored(values: &Values) -> Option<&[Self]>;
    fn stored_mut(values: &mut Values) -> Option<&mut [Self]>;
}

macro_rules! stored {
    ($number:ty, $variant:ident) => {
        impl Stored for $number {
            fn stored(values: &Values) -> Option<&[Self]> {
                match values {
                    Values::$variant(values) => Some(values),
                    _ => None,
                }
            }

            fn stored_mut(values: &mut Values) -> Option<&mut [Self]> {
                match values {
                    Values::$variant(values) => Some(values),
                    _ => None,
                }
            }
        }
    };
}

stored!(f32, Real);
stored!(i64, Whole);
stored!(i32, Small);

/// Builder errors carry the builder, which cannot leave its thread, so keep only the text.
fn text(result: BuilderResult) -> Result<SessionBuilder> {
    result.map_err(|error| anyhow!(error.to_string()))
}
