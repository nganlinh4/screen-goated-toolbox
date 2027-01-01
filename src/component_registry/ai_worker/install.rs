//! Downloads, unpacks and publishes one version of a worker.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::PoisonError;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use anyhow::{Context, Result, bail};

use super::{AiWorker, Delivery, MAX_COMPONENT_FILES, validate_exact_tree};
use crate::component_registry::native_file::validate_x64_pe;
use crate::component_registry::receipt::{file_matches, is_reparse_point};
use crate::component_registry::verified_archive::{self, FileSpec, Policy};
use crate::component_registry::{persisted_download, staging};

static INSTALL_SEQUENCE: AtomicU64 = AtomicU64::new(0);

impl AiWorker {
    pub(super) fn install(
        &self,
        delivery: &'static Delivery,
        cancelled: &AtomicBool,
        on_progress: impl Fn(u64, u64),
    ) -> Result<()> {
        let _guard = self
            .state
            .installing
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if self.validate_install(delivery).is_ok() {
            return Ok(());
        }
        let mut install_lease = crate::component_registry::acquire(self.id)?;
        self.install_delivery(delivery, cancelled, on_progress, &mut install_lease)
    }

    fn install_delivery(
        &self,
        delivery: &Delivery,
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
            self.id,
            delivery.version,
            std::process::id()
        ));
        std::fs::create_dir(&stage)?;

        let result = (|| {
            on_progress(0, delivery.size_bytes);
            let archive =
                persisted_download::fetch(self.id, &pinned_body(delivery), cancelled, &on_progress)
                    .with_context(|| format!("{} download failed", self.id))?;
            validate_archive(delivery, &archive)?;
            extract(delivery, &archive, &stage, cancelled)?;
            self.validate_staging(delivery, &stage)?;
            crate::component_registry::write_receipt(&stage, &self.receipt(delivery))?;
            if cancelled.load(Ordering::Acquire) {
                bail!("installing {} was cancelled", self.id);
            }
            crate::component_registry::publication::publish_verified(
                self.id,
                delivery.version,
                &self.receipt(delivery).files,
                &stage,
                install_lease,
            )?;
            self.validate_install(delivery)?;
            // A failed install keeps the received archive for the next attempt.
            persisted_download::discard_leftovers(self.id);
            Ok(())
        })();
        if stage.exists() {
            let mut owned = delivery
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

    /// Transfers the detector archive of a fresh install while holding only this
    /// component's transfer guard, so the caller runs it before the registry
    /// mutation guard.
    pub(super) fn prefetch(
        &self,
        delivery: &Delivery,
        cancelled: &AtomicBool,
        on_progress: &impl Fn(u64, u64),
    ) -> Result<()> {
        if self.validate_install(delivery).is_ok() {
            return Ok(());
        }
        on_progress(0, delivery.size_bytes);
        persisted_download::prefetch(self.id, &[pinned_body(delivery)], cancelled, on_progress)
            .with_context(|| format!("{} download failed", self.id))
    }

    fn validate_staging(&self, delivery: &Delivery, stage: &Path) -> Result<()> {
        for file in delivery.files {
            if !file_matches(&stage.join(file.path), &super::owned_file(file))? {
                bail!("staged component failed integrity verification");
            }
        }
        validate_exact_tree(stage, delivery.files, false)?;
        if std::fs::symlink_metadata(stage)
            .map(|metadata| is_reparse_point(&metadata))
            .unwrap_or(true)
        {
            bail!("staged component root is unsafe");
        }
        validate_x64_pe(&stage.join(self.executable))
    }
}

fn pinned_body(delivery: &Delivery) -> persisted_download::PinnedBody<'_> {
    persisted_download::PinnedBody {
        url: delivery.download_url,
        size: delivery.size_bytes,
        sha256: delivery.sha256,
    }
}

fn validate_archive(delivery: &Delivery, path: &Path) -> Result<()> {
    let expected = crate::component_registry::OwnedComponentFile {
        path: delivery.asset.into(),
        size_bytes: delivery.size_bytes,
        sha256: delivery.sha256.to_string(),
    };
    if !file_matches(path, &expected)? {
        bail!("component archive checksum mismatch");
    }
    Ok(())
}

fn extract(
    delivery: &Delivery,
    archive_path: &Path,
    stage: &Path,
    cancelled: &AtomicBool,
) -> Result<()> {
    let files = delivery
        .files
        .iter()
        .map(|file| FileSpec::same(Path::new(file.path), file.size_bytes, file.sha256))
        .collect::<Vec<_>>();
    verified_archive::extract(
        std::fs::File::open(archive_path)?,
        &files,
        Policy::files(MAX_COMPONENT_FILES, delivery.unpacked_size_bytes),
        cancelled,
        |index, member| {
            let expected = &delivery.files[index];
            let (target, _directories) = staging::prepare_target(stage, Path::new(expected.path))?;
            let mut output = std::fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(&target)?;
            member.copy_to(&mut output, &|_| {})?;
            output.flush()?;
            drop(output);
            if !file_matches(&target, &super::owned_file(expected))? {
                bail!("extracted component file failed integrity verification");
            }

            Ok(())
        },
    )
}
