//! OpenVINO on the processor.

use super::{Duty, Kind, Number, Port};
use anyhow::{Context, Result, anyhow, bail};
use openvino::{Core, DeviceType, ElementType, InferRequest, RwPropertyKey, Shape, Tensor};
use std::{
    path::Path,
    sync::{Mutex, PoisonError},
};

pub(super) const LIBRARY: &str = "openvino_c.dll";

pub(crate) struct Runtime(Mutex<Core>);

impl Runtime {
    pub(super) fn start(directory: &Path) -> Result<Self> {
        openvino_sys::library::load_from(directory.join(LIBRARY))
            .map_err(|error| anyhow!(error))
            .context("load OpenVINO")?;
        Ok(Self(Mutex::new(Core::new()?)))
    }

    pub(super) fn open(&self, path: &Path, inputs: Vec<Port>, duty: Duty) -> Result<Model> {
        let path = path.to_str().context("model path is not Unicode")?;
        let threads = match duty {
            Duty::Always(threads) => threads.to_string(),
            // All of them, for a moment.
            Duty::Sometimes => "0".to_owned(),
        };
        let compiled = {
            let mut core = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            core.set_properties(
                &DeviceType::CPU,
                [
                    (RwPropertyKey::HintPerformanceMode, "LATENCY"),
                    (RwPropertyKey::NumStreams, "1"),
                    (RwPropertyKey::InferenceNumThreads, threads.as_str()),
                ],
            )?;
            let model = core.read_model_from_file(path, "")?;
            core.compile_model(&model, DeviceType::CPU)?
        };
        let mut request = compiled.create_infer_request()?;
        let inputs = inputs
            .into_iter()
            .map(|port| {
                let sides: Vec<i64> = port.shape.iter().map(|&side| side as i64).collect();
                let mut tensor = Tensor::new(element(port.kind), &Shape::new(&sides)?)?;
                // New memory holds whatever was there before.
                tensor.get_raw_data_mut()?.fill(0);
                request.set_tensor(port.name, &tensor)?;
                Ok((port, tensor))
            })
            .collect::<Result<_>>()?;
        Ok(Model { request, inputs })
    }
}

/// The request reads its inputs straight from the tensors kept here.
pub(crate) struct Model {
    request: InferRequest,
    inputs: Vec<(Port, Tensor)>,
}

impl Model {
    pub(super) fn input<T: Number>(&mut self, name: &str) -> Result<&mut [T]> {
        let (port, tensor) = self
            .inputs
            .iter_mut()
            .find(|(port, _)| port.name == name)
            .with_context(|| format!("the model has no input {name}"))?;
        if port.kind != T::KIND {
            bail!("{name} holds other numbers");
        }
        Ok(tensor.get_data_mut::<T>()?)
    }

    pub(super) fn run(&mut self) -> Result<()> {
        Ok(self.request.infer()?)
    }

    pub(super) fn output<T: Number, R>(
        &self,
        name: &str,
        read: impl FnOnce(&[T]) -> R,
    ) -> Result<R> {
        let tensor = self.request.get_tensor(name)?;
        if tensor.get_element_type()? != element(T::KIND) {
            bail!("{name} holds other numbers");
        }
        Ok(read(tensor.get_data::<T>()?))
    }
}

fn element(kind: Kind) -> ElementType {
    match kind {
        Kind::Real => ElementType::F32,
        Kind::Whole => ElementType::I64,
        Kind::Small => ElementType::I32,
    }
}
