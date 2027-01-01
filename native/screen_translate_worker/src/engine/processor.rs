//! OpenVINO on the processor.

use super::{Input, Role, Runner as AnyRunner};
use anyhow::{Context, Result, anyhow, bail};
use openvino::{
    CompiledModel, Core, DeviceType, ElementType, InferRequest, PartialShape, PropertyKey,
    RwPropertyKey, Shape, Tensor,
};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
};

pub(super) const LIBRARY: &str = "openvino_c.dll";

pub(crate) type Outputs = Vec<Tensor>;
type Shapes = Vec<(&'static str, Vec<i64>)>;

#[derive(Clone)]
pub(crate) struct Runtime(Arc<Mutex<Core>>);

impl Runtime {
    pub(super) fn start(directory: &Path) -> Result<Self> {
        openvino_sys::library::load_from(directory.join(LIBRARY))
            .map_err(|error| anyhow!(error))
            .context("load OpenVINO")?;
        Ok(Self(Arc::new(Mutex::new(Core::new()?))))
    }

    pub(super) fn open(&self, model: &Path, role: Role) -> Result<Vec<AnyRunner>> {
        let count = match role {
            Role::Locator | Role::Layout => {
                return Ok(vec![AnyRunner::Processor(Runner::Fixed(Fixed {
                    runtime: self.clone(),
                    model: model.to_path_buf(),
                    role,
                    ready: None,
                }))]);
            }
            Role::Classifier(count) => Some(count),
            Role::Reader => None,
        };
        let compiled = self.compile(model, role, &Shapes::new())?;
        let count = match count {
            Some(count) => count,
            None => compiled
                .get_property(&PropertyKey::OptimalNumberOfInferRequests)?
                .parse()
                .context("read how many passes may run at once")?,
        };
        (0..count)
            .map(|_| Request::new(&compiled).map(Runner::Open))
            .map(|runner| runner.map(AnyRunner::Processor))
            .collect()
    }

    /// Prepares a model for the given sizes, or for any size when there are none.
    fn compile(&self, model: &Path, role: Role, shapes: &Shapes) -> Result<CompiledModel> {
        let path = model.to_str().context("model path is not Unicode")?;
        let shapes = shapes
            .iter()
            .map(|(name, sides)| Ok((*name, PartialShape::new_static(sides.len() as i64, sides)?)))
            .collect::<Result<Vec<_>>>()?;
        let one_at_a_time = ("LATENCY", "1".to_owned(), "0".to_owned());
        let (hint, streams, threads) = match role {
            Role::Locator | Role::Layout => one_at_a_time,
            Role::Reader => ("THROUGHPUT", "AUTO".into(), "0".into()),
            Role::Classifier(count) => ("THROUGHPUT", count.to_string(), count.to_string()),
        };
        // OpenVINO keeps what it prepared for every size. Classifiers see a new width
        // with almost every line, which would add up to gigabytes.
        let remembered = match role {
            Role::Classifier(_) => "0",
            _ => "100",
        };
        let mut core = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        core.set_properties(
            &DeviceType::CPU,
            [
                (RwPropertyKey::HintPerformanceMode, hint),
                (RwPropertyKey::NumStreams, streams.as_str()),
                (RwPropertyKey::InferenceNumThreads, threads.as_str()),
                (
                    RwPropertyKey::Other("CPU_RUNTIME_CACHE_CAPACITY".into()),
                    remembered,
                ),
            ],
        )?;
        let mut model = core.read_model_from_file(path, "")?;
        if !shapes.is_empty() {
            let shapes = shapes.iter().map(|(name, shape)| (*name, shape));
            model.reshape(&shapes.collect::<Vec<_>>())?;
        }
        Ok(core.compile_model(&model, DeviceType::CPU)?)
    }
}

pub(crate) enum Runner {
    /// Takes any size.
    Open(Request),
    Fixed(Fixed),
}

/// A large model prepared for one size. Knowing the size saves memory, and between
/// passes the model can be put away, which returns gigabytes.
pub(crate) struct Fixed {
    runtime: Runtime,
    model: PathBuf,
    role: Role,
    ready: Option<(Shapes, Request)>,
}

impl Runner {
    pub(super) fn run(&mut self, inputs: &[Input<'_>]) -> Result<Outputs> {
        match self {
            Self::Open(request) => request.run(inputs),
            Self::Fixed(model) => {
                let shapes = inputs.iter().map(|input| (input.name, sides(input.shape)));
                model.prepare(shapes.collect())?.run(inputs)
            }
        }
    }

    pub(super) fn prepare(&mut self, sizes: &[(&'static str, &[usize])]) -> Result<()> {
        if let Self::Fixed(model) = self {
            model.prepare(
                sizes
                    .iter()
                    .map(|(name, size)| (*name, sides(size)))
                    .collect(),
            )?;
        }
        Ok(())
    }

    pub(super) fn put_away(&mut self) {
        if let Self::Fixed(model) = self {
            model.ready = None;
        }
    }
}

impl Fixed {
    fn prepare(&mut self, shapes: Shapes) -> Result<&mut Request> {
        let ready = match self.ready.take() {
            Some(ready) if ready.0 == shapes => ready,
            // The one for the old size is gone by now, so both are never in memory.
            _ => {
                let compiled = self.runtime.compile(&self.model, self.role, &shapes)?;
                (shapes, Request::new(&compiled)?)
            }
        };
        Ok(&mut self.ready.insert(ready).1)
    }
}

pub(crate) struct Request {
    request: InferRequest,
    outputs: usize,
}

impl Request {
    fn new(model: &CompiledModel) -> Result<Self> {
        Ok(Self {
            request: model.create_infer_request()?,
            outputs: model.get_output_size()?,
        })
    }

    fn run(&mut self, inputs: &[Input<'_>]) -> Result<Outputs> {
        for input in inputs {
            let mut tensor = Tensor::new(ElementType::F32, &Shape::new(&sides(input.shape))?)?;
            let target = tensor.get_data_mut::<f32>()?;
            if target.len() != input.values.len() {
                bail!("model input does not match its shape");
            }
            target.copy_from_slice(input.values);
            self.request.set_tensor(input.name, &tensor)?;
        }
        self.request.infer()?;
        (0..self.outputs)
            .map(|index| Ok(self.request.get_output_tensor_by_index(index)?))
            .collect()
    }
}

fn sides(shape: &[usize]) -> Vec<i64> {
    shape.iter().map(|&side| side as i64).collect()
}

/// Number types an output may hold.
pub(super) trait Number: Sized {
    const TYPE: ElementType;
}

impl Number for f32 {
    const TYPE: ElementType = ElementType::F32;
}

impl Number for i64 {
    const TYPE: ElementType = ElementType::I64;
}

pub(super) fn values<T: Number>(outputs: &Outputs, index: usize) -> Result<(Vec<i64>, &[T])> {
    let tensor = &outputs[index];
    if tensor.get_element_type()? != T::TYPE {
        bail!("model output has another number type");
    }
    Ok((
        tensor.get_shape()?.get_dimensions().to_vec(),
        tensor.get_data::<T>()?,
    ))
}
