//! Ownership and lifecycle boundary for optional downloaded components.

#[cfg(not(feature = "recorder-worker"))]
pub(crate) mod ai_worker;
#[cfg(not(feature = "recorder-worker"))]
pub(crate) mod capabilities;
mod catalog;
#[cfg(not(feature = "recorder-worker"))]
pub(crate) mod creation;
mod directory;
#[cfg(not(feature = "recorder-worker"))]
pub(crate) use directory::{ensure_directory as ensure_storage_directory, lock_ancestors};
#[cfg(not(feature = "recorder-worker"))]
pub(crate) mod external_tools;
mod file_lock;
#[cfg(not(feature = "recorder-worker"))]
pub(crate) mod install_notice;
#[cfg(not(feature = "recorder-worker"))]
mod interrupted_installs;
mod lease;
#[cfg(not(feature = "recorder-worker"))]
pub(crate) mod legacy_offline;
#[cfg(not(feature = "recorder-worker"))]
pub(crate) mod live_music;
pub(crate) mod local_asr;
mod mutation;
mod native_file;
mod owned_tree;
mod pending;
mod persisted_download;
#[cfg(not(feature = "recorder-worker"))]
mod prune;
mod publication;
mod receipt;
#[cfg(not(feature = "recorder-worker"))]
pub(crate) mod recorder;
pub(crate) mod recovery;
mod removal;
mod resumable_download;
#[cfg(not(feature = "recorder-worker"))]
pub(crate) mod screen_text_detector;
#[cfg(not(feature = "recorder-worker"))]
mod staging;
#[cfg(not(feature = "recorder-worker"))]
pub(crate) mod ui_cache;
#[cfg(not(feature = "recorder-worker"))]
pub(crate) mod update_catalog;
pub(crate) mod vc_runtime;
mod verified_archive;
mod verified_cache;
mod verified_copy;
#[cfg(not(feature = "recorder-worker"))]
pub(crate) mod visual_grounder;
#[cfg(not(feature = "recorder-worker"))]
pub(crate) mod web_assets;
mod windows_path;

pub(crate) use catalog::embedded_catalog;
#[cfg(not(feature = "recorder-worker"))]
pub(crate) use catalog::validate_identifier;
#[cfg(not(feature = "recorder-worker"))]
pub(crate) use interrupted_installs::{
    process_may_be_running, reconcile_interrupted_installs_in_background,
};
pub(crate) use lease::{ComponentLease, acquire};
pub(crate) use mutation::{acquire_mutation_guard, acquire_mutation_guard_cancellable};
// Only runtime_support (host-only) takes a transfer guard through this path.
#[cfg(not(feature = "recorder-worker"))]
pub(crate) use mutation::acquire_transfer_guard_cancellable;
/// The one reparse-safe way to open and classify a delivered file, also used
/// by downloads that are not registry components.
#[cfg(not(feature = "recorder-worker"))]
pub(crate) use native_file::{canonical_regular_dir, canonical_regular_file, open_regular};
pub(crate) use receipt::is_reparse_point;
pub(crate) use receipt::write_receipt;
#[cfg(not(feature = "recorder-worker"))]
pub(crate) use receipt::{ComponentReceipt, OwnedComponentFile};
#[cfg(not(feature = "recorder-worker"))]
pub(crate) use removal::RemovalBlocked;
pub(crate) use removal::RemovalOutcome;
#[cfg(not(feature = "recorder-worker"))]
pub(crate) use removal::clean_all;
#[cfg(not(feature = "recorder-worker"))]
pub(crate) use removal::request_remove;
#[cfg(not(feature = "recorder-worker"))]
pub(crate) use removal::request_remove_and_wait;
#[cfg(not(feature = "recorder-worker"))]
pub(crate) use verified_copy::stream_matches;

#[cfg(not(feature = "recorder-worker"))]
pub(crate) fn resume_pending_removals() -> anyhow::Result<Vec<(String, RemovalOutcome)>> {
    removal::resume_pending()
}

pub(crate) fn components_root() -> std::path::PathBuf {
    crate::paths::app_runtime_local_data_dir().join("components")
}

#[cfg(not(feature = "recorder-worker"))]
pub(crate) fn worker_workspace(id: &str) -> anyhow::Result<std::path::PathBuf> {
    catalog::validate_identifier(id)?;
    let root = crate::paths::app_runtime_local_data_dir().join("worker-workspaces");

    ensure_regular_directory(&root)?;
    let workspace = root.join(id);
    ensure_regular_directory(&workspace)?;
    let canonical = std::fs::canonicalize(&workspace)?;
    validate_regular_directory(&canonical)?;
    Ok(canonical)
}

pub(crate) fn component_version_root(
    id: &str,
    version: &str,
) -> anyhow::Result<std::path::PathBuf> {
    catalog::validate_identifier(id)?;
    catalog::validate_identifier(version)?;
    Ok(components_root().join(id).join(version))
}

pub(crate) fn ensure_component_parent(id: &str) -> anyhow::Result<std::path::PathBuf> {
    catalog::validate_identifier(id)?;
    let root = components_root();
    let app_root = root
        .parent()
        .ok_or_else(|| anyhow::anyhow!("component registry root has no parent"))?;
    std::fs::create_dir_all(app_root)?;
    validate_regular_directory(app_root)?;
    ensure_regular_directory(&root)?;
    let component = root.join(id);
    ensure_regular_directory(&component)?;
    Ok(component)
}

#[cfg(all(test, not(feature = "recorder-worker")))]
pub(crate) fn ensure_version_root(id: &str, version: &str) -> anyhow::Result<std::path::PathBuf> {
    catalog::validate_identifier(version)?;
    let version_root = ensure_component_parent(id)?.join(version);
    ensure_regular_directory(&version_root)?;
    Ok(version_root)
}

pub(crate) fn validate_version_root(id: &str, version: &str) -> anyhow::Result<std::path::PathBuf> {
    let version_root = component_version_root(id, version)?;
    validate_regular_directory(&version_root)?;
    Ok(version_root)
}

fn ensure_regular_directory(path: &std::path::Path) -> anyhow::Result<()> {
    match std::fs::create_dir(path) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let Some(parent) = path.parent() else {
                return Err(error.into());
            };
            std::fs::create_dir_all(parent)?;
            match std::fs::create_dir(path) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error.into()),
            }
        }
        Err(error) => return Err(error.into()),
    }
    validate_regular_directory(path)
}

fn validate_regular_directory(path: &std::path::Path) -> anyhow::Result<()> {
    let metadata = std::fs::symlink_metadata(path)?;
    if !metadata.is_dir() || receipt::is_reparse_point(&metadata) {
        anyhow::bail!("component registry path is not a regular directory");
    }
    Ok(())
}
