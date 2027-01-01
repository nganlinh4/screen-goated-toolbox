//! Delivery of native AI workers: one verified archive with a program and its models.
//!
//! A worker reads its AI runtime from a separate component, so a PC downloads only the
//! runtime it can use. What differs between workers is their description; how they are
//! downloaded, checked, updated and held while in use is the same.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Result, bail};

use super::ComponentLease;
use super::local_asr::Runtime;
use super::receipt::{
    ComponentReceipt, OwnedComponentFile, RECEIPT_NAME, file_matches, file_size_matches,
    resolve_owned_path,
};

mod install;
pub(crate) mod launch;
mod update;

const ARCHITECTURE: &str = "x64";
const MAX_COMPONENT_FILES: usize = 64;
const MAX_COMPONENT_ENTRIES: usize = 128;

pub(crate) struct DeliveredFile {
    pub path: &'static str,
    pub size_bytes: u64,
    pub sha256: &'static str,
}

/// One version of a worker.
pub(crate) struct Delivery {
    pub version: &'static str,
    pub asset: &'static str,
    pub download_url: &'static str,
    pub size_bytes: u64,
    pub sha256: &'static str,
    pub unpacked_size_bytes: u64,
    pub files: &'static [DeliveredFile],
}

/// What a worker is called and what makes a delivery of it usable.
pub(crate) struct AiWorker {
    pub id: &'static str,
    /// Its contract in the signed update catalog.
    pub contract: &'static str,
    pub executable: &'static str,
    pub model_dir: &'static str,
    /// Files its protocol relies on, beside the program.
    pub needs: &'static [&'static str],
    /// Whether this app can talk to a version with the declared protocol.
    pub compatible: fn(version: &str, declared: Option<&str>) -> Result<(), &'static str>,
    pub built_in: &'static Delivery,
    pub state: State,
}

pub(crate) struct State {
    updated: Mutex<Option<(u64, &'static Delivery)>>,
    installing: Mutex<()>,
}

impl State {
    pub(crate) const fn new() -> Self {
        Self {
            updated: Mutex::new(None),
            installing: Mutex::new(()),
        }
    }
}

/// An installed worker that cannot change or disappear while this is held.
pub(crate) struct WorkerUse {
    version: &'static str,
    executable: PathBuf,
    model_dir: PathBuf,
    _lease: ComponentLease,
    _files: Vec<std::fs::File>,
}

impl WorkerUse {
    pub(crate) fn version(&self) -> &str {
        self.version
    }

    pub(crate) fn executable(&self) -> &Path {
        &self.executable
    }

    pub(crate) fn model_dir(&self) -> &Path {
        &self.model_dir
    }
}

impl AiWorker {
    /// Downloads and installs the worker unless it is here, and holds it.
    pub(crate) fn ensure(
        &'static self,
        cancelled: &AtomicBool,
        on_progress: impl Fn(u64, u64),
    ) -> Result<WorkerUse> {
        if cancelled.load(Ordering::Acquire) {
            bail!("preparing {} was cancelled", self.id);
        }
        super::update_catalog::refresh_for_use(self.id, "before-session");
        let delivery = self.delivery();
        // The transfer holds only this component's transfer guard.
        self.prefetch(delivery, cancelled, &on_progress)?;
        let _mutation = super::acquire_mutation_guard_cancellable(cancelled)?;
        // Inventory checks are cheap. Content is verified once, through handles
        // that deny writes/deletion and remain held for the entire worker lease.
        if self.validate_status(delivery).is_err() {
            self.install(delivery, cancelled, on_progress)?;
        }
        let lease = super::acquire(self.id)?;
        let root = self.version_root(delivery)?;
        let files = lock_component_files(&root, delivery.files)?;
        self.validate_status(delivery)?;
        let executable = resolve_owned_path(&root, Path::new(self.executable))?;
        super::native_file::validate_x64_pe(&executable)?;
        Ok(WorkerUse {
            version: delivery.version,
            executable,
            model_dir: root.join(self.model_dir),
            _lease: lease,
            _files: files,
        })
    }

    pub(crate) fn is_installed(&self) -> bool {
        self.validate_status(self.delivery()).is_ok()
    }

    pub(crate) fn installed_size(&self) -> u64 {
        if self.is_installed() {
            self.delivery().unpacked_size_bytes
        } else {
            0
        }
    }

    /// The folder that holds every installed version.
    pub(crate) fn dir(&self) -> PathBuf {
        super::components_root().join(self.id)
    }

    /// Removes every version. The caller stops the worker first.
    pub(crate) fn remove(&self) -> Result<()> {
        super::request_remove_and_wait(self.id)?.into_result(self.id)
    }

    fn delivery(&self) -> &'static Delivery {
        self.updated_delivery().unwrap_or(self.built_in)
    }

    fn version_root(&self, delivery: &Delivery) -> Result<PathBuf> {
        super::component_version_root(self.id, delivery.version)
    }

    fn validate_install(&self, delivery: &Delivery) -> Result<()> {
        self.validate_receipt(delivery, file_matches)
    }

    fn validate_status(&self, delivery: &Delivery) -> Result<()> {
        self.validate_receipt(delivery, file_size_matches)
    }

    fn validate_receipt(
        &self,
        delivery: &Delivery,
        matches: fn(&Path, &OwnedComponentFile) -> Result<bool>,
    ) -> Result<()> {
        let root = super::validate_version_root(self.id, delivery.version)?;
        let receipt = ComponentReceipt::read(&root.join(RECEIPT_NAME))?;
        if receipt.id != self.id
            || receipt.version != delivery.version
            || receipt.architecture != ARCHITECTURE
            || !Runtime::ALL
                .iter()
                .any(|runtime| receipt.dependencies == [runtime.id()])
            || receipt.files.len() != delivery.files.len()
        {
            bail!("{} receipt does not match this build", self.id);
        }
        for expected in delivery.files {
            let owned = owned_file(expected);
            if !receipt.files.iter().any(|entry| same_file(entry, &owned)) {
                bail!("{} receipt inventory does not match this build", self.id);
            }
            let path = resolve_owned_path(&root, Path::new(expected.path))?;
            if !matches(&path, &owned)? {
                bail!("{} failed integrity verification", self.id);
            }
        }
        validate_exact_tree(&root, delivery.files, true)
    }

    fn receipt(&self, delivery: &Delivery) -> ComponentReceipt {
        ComponentReceipt {
            schema_version: 1,
            id: self.id.to_string(),
            version: delivery.version.to_string(),
            architecture: ARCHITECTURE.to_string(),
            dependencies: vec![Runtime::for_this_pc().id().to_string()],
            files: delivery.files.iter().map(owned_file).collect(),
        }
    }
}

fn validate_exact_tree(root: &Path, files: &[DeliveredFile], include_receipt: bool) -> Result<()> {
    let actual = super::staging::collect_tree(root, MAX_COMPONENT_ENTRIES)?;
    let mut expected_files = files
        .iter()
        .map(|file| PathBuf::from(file.path))
        .collect::<HashSet<_>>();
    if include_receipt {
        expected_files.insert(PathBuf::from(RECEIPT_NAME));
    }
    let mut expected_directories = HashSet::new();
    for file in files {
        let mut parent = Path::new(file.path).parent();
        while let Some(directory) = parent {
            if directory.as_os_str().is_empty() {
                break;
            }
            expected_directories.insert(directory.to_path_buf());
            parent = directory.parent();
        }
    }
    if actual.files.into_iter().collect::<HashSet<_>>() != expected_files
        || actual.directories.into_iter().collect::<HashSet<_>>() != expected_directories
    {
        bail!("component tree does not match its inventory");
    }
    Ok(())
}

fn owned_file(file: &DeliveredFile) -> OwnedComponentFile {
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

fn lock_component_files(root: &Path, files: &[DeliveredFile]) -> Result<Vec<std::fs::File>> {
    files
        .iter()
        .map(|expected| {
            super::native_file::lock_verified(
                root,
                expected.path,
                expected.size_bytes,
                expected.sha256,
                "a component file changed while acquiring its lease",
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launch_verification_rejects_same_size_changes_and_keeps_files_locked() {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = crate::paths::test_scratch_dir()
            .join(format!("sgt-worker-lock-{}-{nonce}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        let path = root.join("model.bin");
        let files = [DeliveredFile {
            path: "model.bin",
            size_bytes: 3,
            sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        }];
        std::fs::write(&path, b"abd").unwrap();
        assert!(lock_component_files(&root, &files).is_err());
        std::fs::write(&path, b"abc").unwrap();
        let locked = lock_component_files(&root, &files).unwrap();
        assert!(std::fs::write(&path, b"abd").is_err());
        assert!(std::fs::remove_file(&path).is_err());
        drop(locked);
        std::fs::remove_file(path).unwrap();
        std::fs::remove_dir(root).unwrap();
    }
}
