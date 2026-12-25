use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex};

use anyhow::{Context, Result, bail};

pub(super) use super::super::native_file::validate_x64_pe;
use super::{
    EXECUTABLE_PATH, GrounderPackage, MAX_COMPONENT_FILES, owned_file, receipt,
    validate_exact_tree, validate_install,
};
use crate::component_registry::receipt::{file_matches, is_reparse_point};
use crate::component_registry::verified_archive::{self, FileSpec, Policy};
use crate::component_registry::{persisted_download, staging};

static INSTALL_LOCK: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));
static INSTALL_SEQUENCE: AtomicU64 = AtomicU64::new(0);

pub(super) fn prefetch(
    pkg: &'static GrounderPackage,
    cancelled: &AtomicBool,
    on_progress: &impl Fn(u64, u64),
) -> Result<()> {
    if validate_install(pkg).is_ok() {
        return Ok(());
    }
    on_progress(0, pkg.size_bytes);
    persisted_download::prefetch(pkg.id, &[pinned_body(pkg)], cancelled, on_progress)
        .with_context(|| format!("{} download failed", pkg.id))
}

/// Installs `pkg`, or replaces it when a file no longer has its contents.
pub(super) fn ensure(
    pkg: &'static GrounderPackage,
    verify_exe: bool,
    cancelled: &AtomicBool,
    on_progress: impl Fn(u64, u64),
) -> Result<()> {
    let _guard = INSTALL_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if validate_install(pkg).is_ok() {
        // Another installer finished first; the archive has no use any more.
        persisted_download::discard_leftovers(pkg.id);
        return Ok(());
    }
    let mut lease = crate::component_registry::acquire(pkg.id)?;
    install_package(pkg, verify_exe, cancelled, on_progress, &mut lease)
}

fn install_package(
    pkg: &GrounderPackage,
    verify_exe: bool,
    cancelled: &AtomicBool,
    on_progress: impl Fn(u64, u64),
    install_lease: &mut crate::component_registry::ComponentLease,
) -> Result<()> {
    let sequence = INSTALL_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let app_data = crate::paths::app_runtime_local_data_dir();
    let staging_parent = app_data.join("component-staging");
    staging::ensure_directory_tree(&app_data, &staging_parent)?;
    let stage = staging_parent.join(format!(
        "{}-{}-{}-{sequence}",
        pkg.id,
        pkg.version,
        std::process::id()
    ));
    std::fs::create_dir(&stage)?;

    let result = (|| {
        on_progress(0, pkg.size_bytes);
        let archive = persisted_download::fetch(pkg.id, &pinned_body(pkg), cancelled, &on_progress)
            .with_context(|| format!("{} download failed", pkg.id))?;
        validate_archive(pkg, &archive)?;
        extract(pkg, &archive, &stage, cancelled)?;
        validate_staging(pkg, &stage, verify_exe)?;
        crate::component_registry::write_receipt(&stage, &receipt(pkg))?;
        if cancelled.load(Ordering::Acquire) {
            bail!("{} installation was cancelled", pkg.id);
        }
        crate::component_registry::publication::publish_verified(
            pkg.id,
            pkg.version,
            &receipt(pkg).files,
            &stage,
            install_lease,
        )?;
        validate_install(pkg)?;
        persisted_download::discard_leftovers(pkg.id);
        Ok(())
    })();
    if stage.exists() {
        let mut owned = pkg
            .files
            .iter()
            .map(|file| PathBuf::from(file.path))
            .collect::<Vec<_>>();
        owned.push(PathBuf::from(
            crate::component_registry::receipt::RECEIPT_NAME,
        ));
        let _ = staging::cleanup_owned(&stage, &owned);
    }
    result
}

fn pinned_body(pkg: &GrounderPackage) -> persisted_download::PinnedBody<'_> {
    persisted_download::PinnedBody {
        url: pkg.download_url,
        size: pkg.size_bytes,
        sha256: pkg.sha256,
    }
}

fn validate_archive(pkg: &GrounderPackage, path: &Path) -> Result<()> {
    let expected = crate::component_registry::OwnedComponentFile {
        path: pkg.asset.into(),
        size_bytes: pkg.size_bytes,
        sha256: pkg.sha256.to_string(),
    };
    if !file_matches(path, &expected)? {
        bail!("{} archive checksum mismatch", pkg.id);
    }
    Ok(())
}

fn extract(
    pkg: &GrounderPackage,
    archive_path: &Path,
    stage: &Path,
    cancelled: &AtomicBool,
) -> Result<()> {
    let files = pkg
        .files
        .iter()
        .map(|file| FileSpec::same(Path::new(file.path), file.size_bytes, file.sha256))
        .collect::<Vec<_>>();
    verified_archive::extract(
        std::fs::File::open(archive_path)?,
        &files,
        Policy::files(MAX_COMPONENT_FILES, pkg.unpacked_size_bytes),
        cancelled,
        |index, member| {
            let expected = &pkg.files[index];
            let (target, _dirs) = staging::prepare_target(stage, Path::new(expected.path))?;
            let mut output = std::fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(&target)?;
            member.copy_to(&mut output, &|_| {})?;
            output.flush()?;
            drop(output);
            if !file_matches(&target, &owned_file(expected))? {
                bail!("extracted {} file failed integrity verification", pkg.id);
            }
            Ok(())
        },
    )
}

fn validate_staging(pkg: &GrounderPackage, stage: &Path, verify_exe: bool) -> Result<()> {
    for file in pkg.files {
        if !file_matches(&stage.join(file.path), &owned_file(file))? {
            bail!("staged {} failed integrity verification", pkg.id);
        }
    }
    validate_exact_tree(stage, pkg.files, false)?;
    if std::fs::symlink_metadata(stage)
        .map(|metadata| is_reparse_point(&metadata))
        .unwrap_or(true)
    {
        bail!("staged {} root is unsafe", pkg.id);
    }
    if verify_exe {
        validate_x64_pe(&stage.join(EXECUTABLE_PATH))?;
    }
    Ok(())
}
