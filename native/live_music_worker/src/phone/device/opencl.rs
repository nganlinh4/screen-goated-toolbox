//! Opens the graphics chip for work that gives way to the picture.
//!
//! A run of the sound decoder takes the chip for 50 milliseconds. Asked in the usual way,
//! every picture of the app waits for it, six times a second. So the decoder gets a queue
//! of its own here, with low priority.

use anyhow::{Context, Result, bail};
use libloading::Library;
use std::{
    ffi::{CStr, c_char, c_int, c_void},
    ptr,
};

pub(super) type Handle = *mut c_void;

/// Google's phones have their own names for the library. The app's manifest must list them
/// all.
const LIBRARIES: [&str; 3] = ["libOpenCL.so", "libOpenCL-pixel.so", "libOpenCL-car.so"];

const DEVICE_TYPE_GPU: u64 = 4;
const DEVICE_EXTENSIONS: u32 = 0x1030;
const CONTEXT_PLATFORM: isize = 0x1084;
const QUEUE_PRIORITY: u64 = 0x1096;
const PRIORITY_LOW: u64 = 4;
/// `cl_qcom_priority_hint`
const CONTEXT_PRIORITY_QCOM: isize = 0x40C9;
const PRIORITY_LOW_QCOM: isize = 0x40CC;

type GetPlatforms = unsafe extern "C" fn(u32, *mut Handle, *mut u32) -> c_int;
type GetDevices = unsafe extern "C" fn(Handle, u64, u32, *mut Handle, *mut u32) -> c_int;
type GetDeviceInfo = unsafe extern "C" fn(Handle, u32, usize, *mut c_void, *mut usize) -> c_int;
type CreateContext = unsafe extern "C" fn(
    *const isize,
    u32,
    *const Handle,
    *const c_void,
    *mut c_void,
    *mut c_int,
) -> Handle;
type CreateQueue = unsafe extern "C" fn(Handle, Handle, *const u64, *mut c_int) -> Handle;

/// The chip, opened for the whole life of the process.
pub(super) struct Chip {
    pub platform: Handle,
    pub device: Handle,
    pub context: Handle,
    pub queue: Handle,
    /// Whether the picture goes first.
    pub gives_way: bool,
}

// SAFETY: every thread may use these at any time, by the OpenCL standard.
unsafe impl Send for Chip {}
// SAFETY: the same.
unsafe impl Sync for Chip {}

impl Chip {
    pub(super) fn open() -> Result<Self> {
        let calls = Calls::find()?;
        // SAFETY: the calls are those of the OpenCL standard, and every place that they
        // write to lives through them.
        unsafe { calls.open() }
    }
}

struct Calls {
    library: Library,
    /// On some phones only this gives out the other calls.
    loader: Option<unsafe extern "C" fn(*const c_char) -> Handle>,
}

impl Calls {
    fn find() -> Result<Self> {
        let mut reason = None;
        for name in LIBRARIES {
            // SAFETY: loading the driver of the phone runs only the driver's own code.
            match unsafe { Library::new(name) } {
                Ok(library) => return Ok(Self::new(library)),
                Err(error) => reason = reason.or(Some(error)),
            }
        }
        Err(reason.context("no library")?).context("this phone offers no OpenCL")
    }

    fn new(library: Library) -> Self {
        // SAFETY: both have these types in every library that has them.
        let loader = unsafe {
            if let Ok(enable) = library.get::<unsafe extern "C" fn()>("enableOpenCL") {
                enable();
            }
            library.get("loadOpenCLPointer").ok().map(|call| *call)
        };
        Self { library, loader }
    }

    /// # Safety
    /// `T` must be the type of this call.
    unsafe fn get<T: Copy>(&self, name: &CStr) -> Result<T> {
        const { assert!(size_of::<T>() == size_of::<Handle>()) };
        if let Some(load) = self.loader {
            // SAFETY: the loader takes a name and returns the call or nothing.
            let call = unsafe { load(name.as_ptr()) };
            if !call.is_null() {
                // SAFETY: a call is a pointer, of the size that was checked above.
                return Ok(unsafe { std::mem::transmute_copy(&call) });
            }
        }
        // SAFETY: as the caller promises.
        Ok(*unsafe { self.library.get::<T>(name) }?)
    }

    /// # Safety
    /// The library must follow the OpenCL standard.
    unsafe fn open(self) -> Result<Chip> {
        // SAFETY: names and types are those of the standard.
        let (platforms, devices, info, create_context, create_queue) = unsafe {
            (
                self.get::<GetPlatforms>(c"clGetPlatformIDs")?,
                self.get::<GetDevices>(c"clGetDeviceIDs")?,
                self.get::<GetDeviceInfo>(c"clGetDeviceInfo")?,
                self.get::<CreateContext>(c"clCreateContext")?,
                self.get::<CreateQueue>(c"clCreateCommandQueueWithProperties")?,
            )
        };
        let (mut platform, mut device) = (ptr::null_mut(), ptr::null_mut());
        // SAFETY: each call gets room for one answer.
        unsafe {
            check(platforms(1, &mut platform, ptr::null_mut()), "find OpenCL")?;
            let found = devices(platform, DEVICE_TYPE_GPU, 1, &mut device, ptr::null_mut());
            check(found, "find the graphics chip")?;
        }
        // A chip may refuse a wish that it does not know, so each list has a plain one behind it.
        let polite = has_qualcomm_priority(info, device);
        let contexts: [&[isize]; 2] = [&[CONTEXT_PRIORITY_QCOM, PRIORITY_LOW_QCOM], &[]];
        let context = contexts
            .iter()
            .skip(usize::from(!polite))
            .find_map(|priority| {
                let wishes = [&[CONTEXT_PLATFORM, platform as isize], *priority, &[0]].concat();
                // SAFETY: the list ends with a zero, and there is one device.
                created(|error| unsafe {
                    create_context(
                        wishes.as_ptr(),
                        1,
                        &device,
                        ptr::null(),
                        ptr::null_mut(),
                        error,
                    )
                })
            });
        let context = context.context("the graphics chip refuses to open")?;
        let queue = |wishes: &[u64]| {
            // SAFETY: each list ends with a zero.
            created(|error| unsafe { create_queue(context, device, wishes.as_ptr(), error) })
        };
        let low = queue(&[QUEUE_PRIORITY, PRIORITY_LOW, 0]);
        // The driver stays in use until the process ends.
        std::mem::forget(self.library);
        Ok(Chip {
            platform,
            device,
            context,
            gives_way: polite || low.is_some(),
            queue: low
                .or_else(|| queue(&[0]))
                .context("the graphics chip takes no work")?,
        })
    }
}

fn has_qualcomm_priority(info: GetDeviceInfo, device: Handle) -> bool {
    let mut names = vec![0_u8; 16_384];
    // SAFETY: the driver writes at most as much as there is room for.
    let asked = unsafe {
        info(
            device,
            DEVICE_EXTENSIONS,
            names.len(),
            names.as_mut_ptr().cast(),
            ptr::null_mut(),
        )
    };
    asked == 0 && String::from_utf8_lossy(&names).contains("cl_qcom_priority_hint")
}

fn created(create: impl FnOnce(&mut c_int) -> Handle) -> Option<Handle> {
    let mut error = 0;
    let made = create(&mut error);
    (error == 0 && !made.is_null()).then_some(made)
}

fn check(error: c_int, task: &str) -> Result<()> {
    if error != 0 {
        bail!("cannot {task} (OpenCL error {error})");
    }
    Ok(())
}
