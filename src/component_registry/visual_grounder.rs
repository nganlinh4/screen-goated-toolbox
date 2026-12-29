//! Verified delivery and leased ownership of the local visual grounder
//! (`llama-vulkan-runtime` + `visual-grounder-deixis-0.8b`), together with the
//! shared `vc14-x64-runtime` that the runtime's programs import.

use std::cell::Cell;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Result, bail};

use super::ComponentLease;
use super::receipt::{
    ComponentReceipt, OwnedComponentFile, RECEIPT_NAME, file_matches, file_size_matches,
    resolve_owned_path,
};
use super::vc_runtime::{self, VcRuntimeUse};
use crate::gui::locale::LocaleText;

mod install;
mod update;

pub(crate) const RUNTIME_ID: &str = "llama-vulkan-runtime";
pub(crate) const MODEL_ID: &str = "visual-grounder-deixis-0.8b";
const ARCHITECTURE: &str = "x64";
const EXECUTABLE_PATH: &str = "bin/x64/llama-server.exe";
const MODEL_PATH: &str = "models/deixis-0.8b/Deixis-0.8B-Q4_K_M.gguf";
const MMPROJ_PATH: &str = "models/deixis-0.8b/mmproj-Deixis-0.8B-Q8_0.gguf";
const MAX_COMPONENT_FILES: usize = 64;
const MAX_COMPONENT_ENTRIES: usize = 128;

#[derive(Clone, Copy)]
struct GrounderFile {
    path: &'static str,
    size_bytes: u64,
    sha256: &'static str,
}

struct GrounderPackage {
    id: &'static str,
    version: &'static str,
    asset: &'static str,
    download_url: &'static str,
    size_bytes: u64,
    sha256: &'static str,
    unpacked_size_bytes: u64,
    files: &'static [GrounderFile],
}

include!(concat!(env!("OUT_DIR"), "/visual_grounder_delivery.rs"));

/// Active, lease-bound handles for launching the local visual grounder worker.
pub(crate) struct VisualGrounderUse {
    executable: PathBuf,
    model: PathBuf,
    mmproj: PathBuf,
    vc_runtime: VcRuntimeUse,
    _runtime_lease: ComponentLease,
    _model_lease: ComponentLease,
    _files: Vec<std::fs::File>,
}

impl VisualGrounderUse {
    pub(crate) fn executable(&self) -> &Path {
        &self.executable
    }

    pub(crate) fn model(&self) -> &Path {
        &self.model
    }

    pub(crate) fn mmproj(&self) -> &Path {
        &self.mmproj
    }

    /// Where the DLLs are that the executable needs beside its own.
    pub(crate) fn vc_runtime_dir(&self) -> &Path {
        self.vc_runtime.bin_dir()
    }
}

/// Ensure the runtime, the model and the VC runtime are installed, verified,
/// and leased. Clean All cancels this and waits for it.
pub(crate) fn ensure(
    cancelled: &Arc<AtomicBool>,
    on_progress: impl Fn(u64, u64),
) -> Result<VisualGrounderUse> {
    if cancelled.load(Ordering::Acquire) {
        bail!("visual grounder preparation cancelled");
    }
    let _activity = crate::install_activity::register(Arc::clone(cancelled))?;
    super::update_catalog::refresh_for_use(MODEL_ID, "before-session");
    let (rt, model) = deliveries()?;
    let packages = rt.size_bytes.saturating_add(model.size_bytes);
    let vc_bytes = Cell::new(0_u64);
    let vc_runtime = vc_runtime::ensure_component_with_cancel(cancelled, |done, size| {
        vc_bytes.set(size);
        on_progress(done, size.saturating_add(packages));
    })?;
    let total = vc_bytes.get().saturating_add(packages);
    let report = |before: u64, done: u64| {
        let received = vc_bytes.get().saturating_add(before);
        on_progress(received.saturating_add(done), total);
    };
    install::prefetch(rt, cancelled, &|done, _| report(0, done))?;
    install::prefetch(model, cancelled, &|done, _| report(rt.size_bytes, done))?;
    let _mutation = super::acquire_mutation_guard_cancellable(cancelled)?;
    // Compares contents, not only sizes, so that a damaged file is replaced.
    install::ensure(rt, true, cancelled, |done, _| report(0, done))?;
    install::ensure(model, false, cancelled, |done, _| {
        report(rt.size_bytes, done)
    })?;
    acquire_verified(rt, model, vc_runtime)
}

/// Acquire leases immediately only if everything is already installed.
pub(crate) fn acquire_installed() -> Result<VisualGrounderUse> {
    let (rt, model) = deliveries()?;
    if validate_status(rt).is_err() || validate_status(model).is_err() {
        bail!("visual grounder is not installed");
    }
    acquire_verified(rt, model, vc_runtime::acquire_installed()?)
}

fn acquire_verified(
    rt: &'static GrounderPackage,
    model: &'static GrounderPackage,
    vc_runtime: VcRuntimeUse,
) -> Result<VisualGrounderUse> {
    let rt_lease = super::acquire(rt.id)?;
    let model_lease = super::acquire(model.id)?;
    let rt_root = version_root(rt)?;
    let model_root = version_root(model)?;
    let mut files = lock_component_files(&rt_root, rt.files)?;
    files.extend(lock_component_files(&model_root, model.files)?);
    validate_status(rt)?;
    validate_status(model)?;
    let executable = resolve_owned_path(&rt_root, Path::new(EXECUTABLE_PATH))?;
    install::validate_x64_pe(&executable)?;
    let model_file = resolve_owned_path(&model_root, Path::new(MODEL_PATH))?;
    let mmproj_file = resolve_owned_path(&model_root, Path::new(MMPROJ_PATH))?;
    Ok(VisualGrounderUse {
        executable,
        model: model_file,
        mmproj: mmproj_file,
        vc_runtime,
        _runtime_lease: rt_lease,
        _model_lease: model_lease,
        _files: files,
    })
}

pub(crate) fn is_installed() -> bool {
    deliveries()
        .is_ok_and(|(rt, model)| validate_status(rt).is_ok() && validate_status(model).is_ok())
}

pub(crate) fn delivery_available() -> bool {
    deliveries().is_ok()
}

pub(crate) fn localized_name() -> String {
    locale().auxiliary.managed_tools.tool_visual_grounder.into()
}

/// The localized name with how much there is to download.
pub(crate) fn download_title() -> String {
    title_with_size(&locale(), download_size())
}

fn title_with_size(text: &LocaleText, bytes: u64) -> String {
    let managed = &text.auxiliary.managed_tools;
    if bytes == 0 {
        return managed.tool_visual_grounder.into();
    }
    managed
        .tool_download_title_fmt
        .replace("{name}", managed.tool_visual_grounder)
        .replace("{size}", &crate::gui::locale::storage::format_size(bytes))
}

fn locale() -> LocaleText {
    LocaleText::get(&crate::user_failure::ui_language())
}

/// The size of the packages that are not installed.
fn download_size() -> u64 {
    let Ok((rt, model)) = deliveries() else {
        return 0;
    };
    [rt, model]
        .into_iter()
        .filter(|pkg| validate_status(pkg).is_err())
        .map(|pkg| pkg.size_bytes)
        .sum()
}

pub(crate) fn installed_size() -> u64 {
    let Ok((rt, model)) = deliveries() else {
        return 0;
    };
    let mut total = 0_u64;
    if validate_status(rt).is_ok() {
        total = total.saturating_add(rt.unpacked_size_bytes);
    }
    if validate_status(model).is_ok() {
        total = total.saturating_add(model.unpacked_size_bytes);
    }
    total
}

/// Stop the running grounder worker and remove both model and runtime packages.
pub(crate) fn remove() -> Result<()> {
    crate::overlay::computer_control::shutdown_grounder();
    let model_res = super::request_remove_and_wait(MODEL_ID)?.into_result(MODEL_ID);
    let rt_res = super::request_remove_and_wait(RUNTIME_ID)?.into_result(RUNTIME_ID);
    model_res.and(rt_res)
}

fn deliveries() -> Result<(&'static GrounderPackage, &'static GrounderPackage)> {
    if let Some(pair) = update::deliveries() {
        return Ok(pair);
    }
    match (RUNTIME_DELIVERY.as_ref(), MODEL_DELIVERY.as_ref()) {
        (Some(rt), Some(model)) => Ok((rt, model)),
        _ => bail!("visual grounder delivery contract is unavailable"),
    }
}

fn version_root(pkg: &GrounderPackage) -> Result<PathBuf> {
    super::component_version_root(pkg.id, pkg.version)
}

fn validate_install(pkg: &GrounderPackage) -> Result<()> {
    validate_receipt(pkg, file_matches)
}

fn validate_status(pkg: &GrounderPackage) -> Result<()> {
    validate_receipt(pkg, file_size_matches)
}

fn validate_receipt(
    pkg: &GrounderPackage,
    matches: fn(&Path, &OwnedComponentFile) -> Result<bool>,
) -> Result<()> {
    let root = super::validate_version_root(pkg.id, pkg.version)?;
    let rec = ComponentReceipt::read(&root.join(RECEIPT_NAME))?;
    if rec.id != pkg.id
        || rec.version != pkg.version
        || rec.architecture != ARCHITECTURE
        || rec.dependencies != dependencies(pkg.id)
        || rec.files.len() != pkg.files.len()
    {
        bail!("{} receipt does not match this build", pkg.id);
    }
    for expected in pkg.files {
        let owned = owned_file(expected);
        if !rec.files.iter().any(|entry| same_file(entry, &owned)) {
            bail!("{} receipt inventory mismatch", pkg.id);
        }
        let path = resolve_owned_path(&root, Path::new(expected.path))?;
        if !matches(&path, &owned)? {
            bail!("{} failed integrity verification", pkg.id);
        }
    }
    validate_exact_tree(&root, pkg.files, true)
}

fn validate_exact_tree(root: &Path, files: &[GrounderFile], include_receipt: bool) -> Result<()> {
    let actual = super::staging::collect_tree(root, MAX_COMPONENT_ENTRIES)?;
    let mut expected_files = files
        .iter()
        .map(|file| PathBuf::from(file.path))
        .collect::<HashSet<_>>();
    if include_receipt {
        expected_files.insert(PathBuf::from(RECEIPT_NAME));
    }
    let mut expected_dirs = HashSet::new();
    for file in files {
        let mut parent = Path::new(file.path).parent();
        while let Some(dir) = parent {
            if dir.as_os_str().is_empty() {
                break;
            }
            expected_dirs.insert(dir.to_path_buf());
            parent = dir.parent();
        }
    }
    if actual.files.into_iter().collect::<HashSet<_>>() != expected_files
        || actual.directories.into_iter().collect::<HashSet<_>>() != expected_dirs
    {
        bail!("visual grounder tree does not match its inventory");
    }
    Ok(())
}

fn owned_file(file: &GrounderFile) -> OwnedComponentFile {
    OwnedComponentFile {
        path: file.path.into(),
        size_bytes: file.size_bytes,
        sha256: file.sha256.to_string(),
    }
}

fn same_file(left: &OwnedComponentFile, right: &OwnedComponentFile) -> bool {
    left.path == right.path
        && left.size_bytes == right.size_bytes
        && left.sha256.eq_ignore_ascii_case(&right.sha256)
}

fn lock_component_files(root: &Path, files: &[GrounderFile]) -> Result<Vec<std::fs::File>> {
    files
        .iter()
        .map(|expected| {
            super::native_file::lock_verified(
                root,
                expected.path,
                expected.size_bytes,
                expected.sha256,
                "visual grounder component changed while acquiring its lease",
            )
        })
        .collect()
}

/// The weights are data; the runtime's programs import the VC runtime.
fn dependencies(id: &str) -> &'static [&'static str] {
    match id {
        RUNTIME_ID => &[vc_runtime::COMPONENT_ID],
        _ => &[],
    }
}

fn receipt(pkg: &GrounderPackage) -> ComponentReceipt {
    ComponentReceipt {
        schema_version: 1,
        id: pkg.id.to_string(),
        version: pkg.version.to_string(),
        architecture: ARCHITECTURE.to_string(),
        dependencies: dependencies(pkg.id)
            .iter()
            .map(ToString::to_string)
            .collect(),
        files: pkg.files.iter().map(owned_file).collect(),
    }
}

#[cfg(test)]
mod tests;
