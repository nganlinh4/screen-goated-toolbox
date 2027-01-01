//! Downloadable Windows x64 runtimes for local AI models: ONNX/DirectML for a
//! graphics card and OpenVINO for the processor.
//!
//! The module keeps its historical name because the signed delivery contract of the
//! first runtime (`windows-local-asr-v1`) and its packaging scripts are published
//! under it.

use std::path::{Path, PathBuf};
use std::sync::{
    LazyLock,
    atomic::{AtomicBool, Ordering},
};

use anyhow::{Result, anyhow, bail};

use super::ComponentLease;
use super::receipt::{
    ComponentReceipt, OwnedComponentFile, RECEIPT_NAME, file_matches, file_size_matches,
    is_reparse_point, resolve_owned_path,
};

#[cfg(not(feature = "recorder-worker"))]
mod control;
mod install;
mod staging;
#[cfg(not(feature = "recorder-worker"))]
mod update;
mod validation;

#[cfg(not(feature = "recorder-worker"))]
pub(crate) use control::ComponentStatus;
use validation::{owned_file, validate_delivery, validate_exact_tree};

const ARCHITECTURE: &str = "x64";
const VC_RUNTIME_ID: &str = "vc14-x64-runtime";
const MAX_COMPONENT_FILES: usize = 16;

/// A runtime Screen Translate can read text with. It needs only one of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Runtime {
    /// ONNX Runtime with DirectML.
    Graphics,
    /// OpenVINO.
    Processor,
}

/// Set once reading on the graphics card fails, until the app restarts.
static GRAPHICS_FAILED: AtomicBool = AtomicBool::new(false);

impl Runtime {
    pub(crate) const ALL: [Self; 2] = [Self::Graphics, Self::Processor];

    pub(crate) fn id(self) -> &'static str {
        match self {
            Self::Graphics => "onnx-directml-runtime",
            Self::Processor => "openvino-runtime",
        }
    }

    #[cfg(not(feature = "recorder-worker"))]
    fn contract(self) -> &'static str {
        match self {
            Self::Graphics => "windows-local-asr-v1",
            Self::Processor => "windows-openvino-v1",
        }
    }

    /// The runtime that reads fastest on this PC. Integrated graphics are several times
    /// slower at it than the processor, and need about a minute for their first start.
    pub(crate) fn for_this_pc() -> Self {
        /// Asked once: the settings draw this answer many times a second.
        static CARD_HAS_ROOM: LazyLock<bool> =
            LazyLock::new(sgt_screen_text_detector_protocol::adapter::has_room);
        let has_card = !GRAPHICS_FAILED.load(Ordering::Acquire) && *CARD_HAS_ROOM;
        Self::choose(has_card, processor_is_able())
    }

    fn choose(has_card: bool, processor_is_able: bool) -> Self {
        if has_card || !processor_is_able {
            Self::Graphics
        } else {
            Self::Processor
        }
    }

    /// Leaves the graphics card alone until the app restarts. False when that changes
    /// nothing, because this PC has no other way to read.
    pub(crate) fn give_up_on_graphics() -> bool {
        processor_is_able() && !GRAPHICS_FAILED.swap(true, Ordering::AcqRel)
    }
}

/// OpenVINO's fast paths need AVX2. An ARM PC only imitates it.
fn processor_is_able() -> bool {
    use windows::Win32::System::{
        SystemInformation::{IMAGE_FILE_MACHINE, IMAGE_FILE_MACHINE_AMD64},
        Threading::{GetCurrentProcess, IsWow64Process2},
    };
    let mut emulated = IMAGE_FILE_MACHINE::default();
    let mut native = IMAGE_FILE_MACHINE::default();
    // SAFETY: Both pointers are valid for the call; the handle is this process.
    let asked =
        unsafe { IsWow64Process2(GetCurrentProcess(), &mut emulated, Some(&raw mut native)) };
    asked.is_ok()
        && native == IMAGE_FILE_MACHINE_AMD64
        && std::arch::is_x86_feature_detected!("avx2")
}

#[derive(Clone, Copy)]
struct LocalAsrFile {
    path: &'static str,
    size_bytes: u64,
    sha256: &'static str,
}

struct LocalAsrDelivery {
    id: &'static str,
    version: &'static str,
    download_url: &'static str,
    size_bytes: u64,
    sha256: &'static str,
    unpacked_size_bytes: u64,
    files: &'static [LocalAsrFile],
}

include!(concat!(env!("OUT_DIR"), "/local_asr_delivery.rs"));

pub(crate) struct RuntimeUse {
    bin_dir: PathBuf,
    _files: Vec<std::fs::File>,
    _lease: ComponentLease,
}

impl RuntimeUse {
    pub(crate) fn bin_dir(&self) -> &Path {
        &self.bin_dir
    }
}

pub(crate) fn ensure_runtime(
    runtime: Runtime,
    cancelled: &AtomicBool,
    on_progress: impl Fn(u64, u64),
) -> Result<RuntimeUse> {
    let delivery = delivery(runtime)?;
    install::prefetch(delivery, cancelled, &on_progress)?;
    let _mutation = super::acquire_mutation_guard_cancellable(cancelled)?;
    install::ensure_delivery(delivery, cancelled, on_progress)?;
    validate_delivery(delivery)?;
    let root = version_root(delivery.id, delivery.version)?;
    let lease = super::acquire(delivery.id)?;
    let files = lock_component_files(&root, delivery.files)?;
    Ok(RuntimeUse {
        bin_dir: root.join("bin/x64"),
        _files: files,
        _lease: lease,
    })
}

fn delivery(runtime: Runtime) -> Result<&'static LocalAsrDelivery> {
    optional_delivery(runtime)
        .ok_or_else(|| anyhow!("{} download contract is unavailable", runtime.id()))
}

fn optional_delivery(runtime: Runtime) -> Option<&'static LocalAsrDelivery> {
    #[cfg(not(feature = "recorder-worker"))]
    if let Some(delivery) = update::delivery(runtime) {
        return Some(delivery);
    }
    LOCAL_ASR_DELIVERIES
        .iter()
        .find(|delivery| delivery.id == runtime.id())
}

fn version_root(id: &str, version: &str) -> Result<PathBuf> {
    super::component_version_root(id, version)
}

fn lock_component_files(root: &Path, files: &[LocalAsrFile]) -> Result<Vec<std::fs::File>> {
    files
        .iter()
        .map(|expected| {
            super::native_file::lock_verified(
                root,
                expected.path,
                expected.size_bytes,
                expected.sha256,
                "native runtime component changed while acquiring its launch lease",
            )
        })
        .collect()
}

fn dependencies(id: &str) -> Result<Vec<String>> {
    if Runtime::ALL.iter().all(|runtime| runtime.id() != id) {
        bail!("unsupported native runtime component");
    }
    Ok(vec![VC_RUNTIME_ID.to_string()])
}

fn receipt(id: &str, version: &str, files: &[LocalAsrFile]) -> Result<ComponentReceipt> {
    Ok(ComponentReceipt {
        schema_version: 1,
        id: id.to_string(),
        version: version.to_string(),
        architecture: ARCHITECTURE.to_string(),
        dependencies: dependencies(id)?,
        files: files.iter().map(owned_file).collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::{MAX_COMPONENT_FILES, Runtime, optional_delivery};

    #[test]
    fn only_a_graphics_card_or_an_old_processor_reads_with_graphics() {
        assert_eq!(Runtime::choose(true, true), Runtime::Graphics);
        assert_eq!(Runtime::choose(true, false), Runtime::Graphics);
        assert_eq!(Runtime::choose(false, true), Runtime::Processor);
        assert_eq!(Runtime::choose(false, false), Runtime::Graphics);
    }

    #[test]
    fn tracked_deliveries_contain_both_runtimes() {
        for runtime in Runtime::ALL {
            let delivery = optional_delivery(runtime).unwrap();
            assert_eq!(delivery.id, runtime.id());
            assert!(delivery.files.len() <= MAX_COMPONENT_FILES);
        }
    }
}
