//! Runs a model on the graphics chip with LiteRT, which lies beside this library.

use super::opencl::{Chip, Handle};
use anyhow::{Context, Result, bail, ensure};
use libloading::Library;
use std::{
    ffi::{CStr, CString, c_char, c_int, c_void},
    os::unix::ffi::OsStrExt as _,
    path::Path,
    ptr,
};

const PROCESSOR: c_int = 1;
const GRAPHICS: c_int = 2;
const READ: c_int = 0;
const WRITE: c_int = 1;
/// The chip calculates with 16 bits.
const GRAPHICS_OPTIONS: &CStr = c"precision=1";

/// `LiteRtEnvOption`
#[repr(C)]
struct Setting {
    tag: c_int,
    value: Any,
}

/// `LiteRtAny`
#[repr(C)]
struct Any {
    kind: c_int,
    value: *const c_void,
}

impl Setting {
    fn new(tag: c_int, kind: c_int, value: *const c_void) -> Self {
        let value = Any { kind, value };
        Self { tag, value }
    }
}

const TEXT: c_int = 8;
const POINTER: c_int = 9;
const LIBRARY_FOLDER: c_int = 22;
const CL_DEVICE: c_int = 2;
const CL_PLATFORM: c_int = 3;
const CL_CONTEXT: c_int = 4;
const CL_QUEUE: c_int = 5;

/// `LiteRtRankedTensorType`, which only LiteRT itself looks into.
#[repr(C, align(8))]
struct Shape([u8; 72]);

macro_rules! calls {
    ($($field:ident = $name:literal ($($argument:ty),*);)*) => {
        struct Calls {
            $($field: unsafe extern "C" fn($($argument),*) -> c_int,)*
        }

        impl Calls {
            fn find(library: &Library) -> Result<Self> {
                // SAFETY: the types are those of the library's C interface.
                Ok(unsafe { Self { $($field: *library.get($name)?,)* } })
            }
        }
    };
}

calls! {
    create_environment = "LiteRtCreateEnvironment"(c_int, *const Setting, *mut Handle);
    read_model = "LiteRtCreateModelFromFile"(Handle, *const c_char, *mut Handle);
    create_options = "LiteRtCreateOptions"(*mut Handle);
    choose_hardware = "LiteRtSetOptionsHardwareAccelerators"(Handle, c_int);
    create_extra = "LiteRtCreateOpaqueOptions"(
        *const c_char, *mut c_void, unsafe extern "C" fn(*mut c_void), *mut Handle
    );
    add_extra = "LiteRtAddOpaqueOptions"(Handle, Handle);
    compile = "LiteRtCreateCompiledModel"(Handle, Handle, Handle, *mut Handle);
    is_on_chip = "LiteRtCompiledModelIsNonCpuFullyAccelerated"(Handle, *mut bool);
    get_signature = "LiteRtGetModelSignature"(Handle, usize, *mut Handle);
    count_inputs = "LiteRtGetNumSignatureInputs"(Handle, *mut usize);
    count_outputs = "LiteRtGetNumSignatureOutputs"(Handle, *mut usize);
    input_name = "LiteRtGetSignatureInputName"(Handle, usize, *mut *const c_char);
    output_name = "LiteRtGetSignatureOutputName"(Handle, usize, *mut *const c_char);
    input_tensor = "LiteRtGetSignatureInputTensorByIndex"(Handle, usize, *mut Handle);
    output_tensor = "LiteRtGetSignatureOutputTensorByIndex"(Handle, usize, *mut Handle);
    get_shape = "LiteRtGetRankedTensorType"(Handle, *mut Shape);
    input_needs = "LiteRtGetCompiledModelInputBufferRequirements"(
        Handle, usize, usize, *mut Handle
    );
    output_needs = "LiteRtGetCompiledModelOutputBufferRequirements"(
        Handle, usize, usize, *mut Handle
    );
    create_buffer = "LiteRtCreateManagedTensorBufferFromRequirements"(
        Handle, *const Shape, Handle, *mut Handle
    );
    get_size = "LiteRtGetTensorBufferPackedSize"(Handle, *mut usize);
    lock = "LiteRtLockTensorBuffer"(Handle, *mut *mut c_void, c_int);
    unlock = "LiteRtUnlockTensorBuffer"(Handle);
    run = "LiteRtRunCompiledModel"(
        Handle, usize, usize, *const Handle, usize, *const Handle
    );
}

/// A tensor whose numbers lie on the chip.
struct Slot {
    name: String,
    buffer: Handle,
    bytes: usize,
}

/// A model that remembers something between its runs: whatever `new_…` returns becomes the
/// input of that name for the next one, without leaving the chip.
pub(super) struct Graph {
    calls: Calls,
    model: Handle,
    inputs: Vec<Slot>,
    outputs: Vec<Slot>,
    /// Places of an output and the input that it becomes.
    carried: Vec<(usize, usize)>,
}

// SAFETY: a graph is used by one thread at a time, and LiteRT does not care by which one.
unsafe impl Send for Graph {}

fn check(status: c_int, task: &str) -> Result<()> {
    if status != 0 {
        bail!("LiteRT cannot {task} (error {status})");
    }
    Ok(())
}

/// Asks for a pointer that a call writes to the place it gets.
fn ask(task: &str, call: impl FnOnce(*mut Handle) -> c_int) -> Result<Handle> {
    let mut answer = ptr::null_mut();
    check(call(&mut answer), task)?;
    Ok(answer)
}

/// The options are a constant, so there is nothing to give back.
unsafe extern "C" fn keep(_: *mut c_void) {}

fn text(path: &Path) -> Result<CString> {
    Ok(CString::new(path.as_os_str().as_bytes())?)
}

impl Graph {
    /// `libraries` is the folder with LiteRT.
    pub(super) fn load(libraries: &Path, model: &Path, chip: &Chip) -> Result<Self> {
        // SAFETY: the libraries come with the pack, and each call follows the header files
        // of this version of LiteRT. What it keeps lives until the process ends.
        unsafe {
            let library = Library::new(libraries.join("libLiteRt.so")).context("load LiteRT")?;
            let calls = Calls::find(&library)?;
            std::mem::forget(library);
            let environment = calls.open(libraries, chip)?;
            let path = text(model)?;
            let model = ask("read the sound decoder", |out| {
                (calls.read_model)(environment, path.as_ptr(), out)
            })?;
            Self::compile(calls, environment, model)
        }
    }

    unsafe fn compile(calls: Calls, environment: Handle, model: Handle) -> Result<Self> {
        // SAFETY: as in `load`.
        unsafe {
            let options = calls.options()?;
            let compiled = ask("prepare the sound decoder", |out| {
                (calls.compile)(environment, model, options, out)
            })?;
            let mut on_chip = false;
            check(
                (calls.is_on_chip)(compiled, &mut on_chip),
                "ask about the graphics chip",
            )?;
            ensure!(on_chip, "the graphics chip cannot run the sound decoder");
            let signature = ask("read the decoder's inputs", |out| {
                (calls.get_signature)(model, 0, out)
            })?;
            let (mut inputs, mut outputs) = (0, 0);
            check(
                (calls.count_inputs)(signature, &mut inputs),
                "count the inputs",
            )?;
            check(
                (calls.count_outputs)(signature, &mut outputs),
                "count the outputs",
            )?;
            let whole = Whole {
                environment,
                compiled,
                signature,
            };
            let slots = |count, side: &Side| -> Result<Vec<Slot>> {
                (0..count)
                    .map(|index| calls.slot(&whole, side, index))
                    .collect()
            };
            let inputs = slots(inputs, &calls.input_side())?;
            let outputs = slots(outputs, &calls.output_side())?;
            Ok(Self {
                carried: carried(&inputs, &outputs)?,
                calls,
                model: compiled,
                inputs,
                outputs,
            })
        }
    }

    /// Forgets everything that earlier runs left behind.
    pub(super) fn start_over(&mut self) -> Result<()> {
        for slot in &self.inputs {
            self.calls.access(slot, WRITE, |bytes| bytes.fill(0))?;
        }
        Ok(())
    }

    /// Gives the model `values` under `input` and returns what it says under `output`.
    pub(super) fn run(&mut self, input: &str, values: &[f32], output: &str) -> Result<Vec<f32>> {
        let bytes: &[u8] = bytemuck::cast_slice(values);
        let slot = named(&self.inputs, input)?;
        ensure!(slot.bytes == bytes.len(), "{input} has another size");
        self.calls
            .access(slot, WRITE, |to| to.copy_from_slice(bytes))?;
        let inputs: Vec<Handle> = self.inputs.iter().map(|slot| slot.buffer).collect();
        let outputs: Vec<Handle> = self.outputs.iter().map(|slot| slot.buffer).collect();
        // SAFETY: all buffers were made for this model.
        let status = unsafe {
            (self.calls.run)(
                self.model,
                0,
                inputs.len(),
                inputs.as_ptr(),
                outputs.len(),
                outputs.as_ptr(),
            )
        };
        check(status, "run the sound decoder")?;
        let slot = named(&self.outputs, output)?;
        let mut answer = vec![0.0; slot.bytes / size_of::<f32>()];
        let to = bytemuck::cast_slice_mut(&mut answer);
        self.calls
            .access(slot, READ, |from| to.copy_from_slice(from))?;
        for &(output, input) in &self.carried {
            std::mem::swap(
                &mut self.outputs[output].buffer,
                &mut self.inputs[input].buffer,
            );
        }
        Ok(answer)
    }
}

fn named<'a>(slots: &'a [Slot], name: &str) -> Result<&'a Slot> {
    slots
        .iter()
        .find(|slot| slot.name == name)
        .with_context(|| format!("the sound decoder has no {name}"))
}

fn carried(inputs: &[Slot], outputs: &[Slot]) -> Result<Vec<(usize, usize)>> {
    outputs
        .iter()
        .enumerate()
        .filter_map(|(place, output)| Some((place, output.name.strip_prefix("new_")?)))
        .map(|(place, name)| {
            let input = inputs.iter().position(|input| input.name == name);
            Ok((
                place,
                input.with_context(|| format!("nothing takes {name}"))?,
            ))
        })
        .collect()
}

/// What belongs to every slot of a model.
struct Whole {
    environment: Handle,
    compiled: Handle,
    signature: Handle,
}

/// The calls about inputs, or those about outputs.
struct Side {
    name: unsafe extern "C" fn(Handle, usize, *mut *const c_char) -> c_int,
    tensor: unsafe extern "C" fn(Handle, usize, *mut Handle) -> c_int,
    needs: unsafe extern "C" fn(Handle, usize, usize, *mut Handle) -> c_int,
}

impl Calls {
    fn input_side(&self) -> Side {
        Side {
            name: self.input_name,
            tensor: self.input_tensor,
            needs: self.input_needs,
        }
    }

    fn output_side(&self) -> Side {
        Side {
            name: self.output_name,
            tensor: self.output_tensor,
            needs: self.output_needs,
        }
    }

    unsafe fn open(&self, libraries: &Path, chip: &Chip) -> Result<Handle> {
        let folder = text(libraries)?;
        let settings = [
            Setting::new(LIBRARY_FOLDER, TEXT, folder.as_ptr().cast()),
            Setting::new(CL_PLATFORM, POINTER, chip.platform),
            Setting::new(CL_DEVICE, POINTER, chip.device),
            Setting::new(CL_CONTEXT, POINTER, chip.context),
            Setting::new(CL_QUEUE, POINTER, chip.queue),
        ];
        ask("start", |out| {
            // SAFETY: LiteRT copies the settings before it returns.
            unsafe { (self.create_environment)(settings.len() as c_int, settings.as_ptr(), out) }
        })
    }

    /// The chip for the model, the processor only for what lies around it.
    unsafe fn options(&self) -> Result<Handle> {
        // SAFETY: the text of the extra options is a constant and ends with a zero.
        unsafe {
            let options = ask("make options", |out| (self.create_options)(out))?;
            check(
                (self.choose_hardware)(options, PROCESSOR | GRAPHICS),
                "choose the chip",
            )?;
            let extra = ask("make options for the chip", |out| {
                let payload = GRAPHICS_OPTIONS.as_ptr().cast_mut().cast();
                (self.create_extra)(c"gpu_options".as_ptr(), payload, keep, out)
            })?;
            check((self.add_extra)(options, extra), "add options for the chip")?;
            Ok(options)
        }
    }

    unsafe fn slot(&self, whole: &Whole, side: &Side, index: usize) -> Result<Slot> {
        // SAFETY: `index` is below the number of slots on this side, and every answer has
        // its place.
        unsafe {
            let mut name = ptr::null();
            check(
                (side.name)(whole.signature, index, &mut name),
                "name a tensor",
            )?;
            let name = CStr::from_ptr(name).to_str()?.to_owned();
            let tensor = ask("find a tensor", |out| {
                (side.tensor)(whole.signature, index, out)
            })?;
            let mut shape = Shape([0; 72]);
            check((self.get_shape)(tensor, &mut shape), "measure a tensor")?;
            let needs = ask("ask for a buffer", |out| {
                (side.needs)(whole.compiled, 0, index, out)
            })?;
            let buffer = ask("make a buffer", |out| {
                (self.create_buffer)(whole.environment, &shape, needs, out)
            })?;
            let mut bytes = 0;
            check((self.get_size)(buffer, &mut bytes), "measure a buffer")?;
            Ok(Slot {
                name,
                buffer,
                bytes,
            })
        }
    }

    fn access(&self, slot: &Slot, mode: c_int, work: impl FnOnce(&mut [u8])) -> Result<()> {
        let task = if mode == READ {
            "read a buffer"
        } else {
            "fill a buffer"
        };
        let start = ask(task, |out| {
            // SAFETY: the buffer exists as long as the graph.
            unsafe { (self.lock)(slot.buffer, out, mode) }
        })?;
        // SAFETY: a locked buffer has its bytes there until it is unlocked.
        work(unsafe { std::slice::from_raw_parts_mut(start.cast(), slot.bytes) });
        // SAFETY: it was locked just before.
        check(unsafe { (self.unlock)(slot.buffer) }, task)
    }
}
