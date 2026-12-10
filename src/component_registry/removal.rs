use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
#[cfg(any(test, not(feature = "recorder-worker")))]
use std::time::{Duration, Instant};

use anyhow::{Result, bail};

use super::catalog::validate_identifier;
use super::receipt::{RECEIPT_NAME, is_reparse_point};

pub(super) mod attention;
#[cfg(any(test, not(feature = "recorder-worker")))]
mod blocked;
mod dependents;
mod guard;
#[cfg(all(test, not(feature = "recorder-worker")))]
mod pending_tests;
mod replay;
#[cfg(all(test, not(feature = "recorder-worker")))]
mod terminal_tests;
mod transaction;
use dependents::installed_dependents;
use transaction::request_remove_with_policy;

#[cfg(any(test, not(feature = "recorder-worker")))]
pub(crate) use blocked::RemovalBlocked;
pub(super) use guard::is_transient;

static REMOVAL_LOCK: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));
const MAX_EMPTY_DIRECTORY_SCAN: usize = 4_096;
const MAX_EMPTY_DIRECTORY_DEPTH: usize = 32;
/// Versions one removal pass deletes; a request reports the rest as remaining.
pub(super) const MAX_VERSIONS_PER_REMOVAL: usize = 32;
#[cfg(any(test, not(feature = "recorder-worker")))]
const REMOVAL_WAIT_TIMEOUT: Duration = Duration::from_secs(30);
#[cfg(any(test, not(feature = "recorder-worker")))]
const REMOVAL_WAIT_INTERVAL: Duration = Duration::from_millis(20);
/// Longest pause between foreground passes retrying a transient failure.
#[cfg(any(test, not(feature = "recorder-worker")))]
const TRANSIENT_RETRY_MAX_INTERVAL: Duration = Duration::from_secs(1);

#[derive(Debug, Eq, PartialEq)]
pub(crate) enum RemovalOutcome {
    Missing,
    Removed,
    Pending,
    RequiredBy(Vec<String>),
    PreservedModified(Vec<PathBuf>),
}

#[cfg(any(test, not(feature = "recorder-worker")))]
pub(crate) fn request_remove(id: &str) -> Result<RemovalOutcome> {
    request_remove_inner(id, true)
}

/// Waits up to `REMOVAL_WAIT_TIMEOUT` for the removal to finish. Leases and
/// transient I/O failures (see `guard::is_transient`) keep it pending, so each
/// bounded pass is retried until then; afterwards the removal stays pending
/// and the background watcher keeps retrying it.
#[cfg(any(test, not(feature = "recorder-worker")))]
pub(crate) fn request_remove_and_wait(id: &str) -> Result<RemovalOutcome> {
    let deadline = Instant::now() + REMOVAL_WAIT_TIMEOUT;
    let mut transient_delay = REMOVAL_WAIT_INTERVAL;
    loop {
        let delay = match request_remove_inner(id, false) {
            Ok(RemovalOutcome::Pending) => REMOVAL_WAIT_INTERVAL,
            Ok(outcome) => return Ok(outcome),
            Err(error) if is_transient(&error) => {
                crate::log_info!("[Components] removal of {id} will retry: {error:#}");
                transient_delay = (transient_delay * 2).min(TRANSIENT_RETRY_MAX_INTERVAL);
                transient_delay
            }
            Err(error) => return Err(error),
        };
        if Instant::now() >= deadline {
            return Err(RemovalBlocked::InUse { id: id.to_string() }.into());
        }
        std::thread::sleep(delay);
    }
}

#[cfg(any(test, not(feature = "recorder-worker")))]
pub(super) fn request_remove_inner(id: &str, resume_after_removal: bool) -> Result<RemovalOutcome> {
    request_remove_with_policy(id, resume_after_removal, false)
}

fn run_reserved_removal(id: &str, replay: bool) -> Result<RemovalOutcome> {
    let _mutation = super::acquire_mutation_guard()?;
    let result = {
        let _guard = REMOVAL_LOCK
            .lock()
            .unwrap_or_else(|value| value.into_inner());
        remove_now(id)
            .or_else(|error| preserve_after_permanent_failure(id, error))
            .and_then(|outcome| {
                if matches!(outcome, RemovalOutcome::Removed | RemovalOutcome::Missing) {
                    super::persisted_download::discard_leftovers(id);
                }
                let waiting = replay && waits_for_pending_dependents(&outcome)?;
                if !waiting {
                    finish_pending(id, &outcome)?;
                }
                Ok((outcome, waiting))
            })
    };
    match result {
        Ok((outcome, waiting)) => {
            super::lease::finish_removal(id, !waiting);
            Ok(outcome)
        }
        Err(error) => {
            super::lease::finish_removal(id, false);
            Err(error)
        }
    }
}

/// A replayed removal stays pending behind its dependents only while every
/// one of them is itself pending removal; otherwise the dependents decide and
/// the request ends as `RequiredBy`, releasing its hold on new leases.
fn waits_for_pending_dependents(outcome: &RemovalOutcome) -> Result<bool> {
    let RemovalOutcome::RequiredBy(dependents) = outcome else {
        return Ok(false);
    };
    let pending = super::pending::list()?;
    Ok(dependents
        .iter()
        .all(|dependent| pending.contains(dependent)))
}

/// A transient failure (a file another process holds open, a folder still
/// listing an entry whose deletion is pending) is retried while the removal
/// stays pending. Anything else, from access denied to registry state that
/// does not match, will not change by itself, so the removal ends with the
/// component folder reported as not fully removed instead of blocking the
/// component forever. Nothing is deleted on this path.
fn preserve_after_permanent_failure(id: &str, error: anyhow::Error) -> Result<RemovalOutcome> {
    if is_transient(&error) {
        return Err(error);
    }
    crate::log_info!("[Components] removal of {id} kept its files: {error:#}");
    Ok(RemovalOutcome::PreservedModified(vec![
        super::components_root().join(id),
    ]))
}

#[cfg(all(test, not(feature = "recorder-worker")))]
fn lock_removal_filesystem() -> std::sync::MutexGuard<'static, ()> {
    REMOVAL_LOCK
        .lock()
        .unwrap_or_else(|value| value.into_inner())
}

pub(super) fn finish_pending(id: &str, outcome: &RemovalOutcome) -> Result<()> {
    match outcome {
        RemovalOutcome::PreservedModified(_) => attention::set_preserved(id, true)?,
        RemovalOutcome::Missing | RemovalOutcome::Removed => attention::set_preserved(id, false)?,
        _ => {}
    }
    if matches!(
        outcome,
        RemovalOutcome::Missing
            | RemovalOutcome::Removed
            | RemovalOutcome::RequiredBy(_)
            | RemovalOutcome::PreservedModified(_)
    ) {
        super::pending::clear(id)?;
    }
    Ok(())
}

pub(super) fn resume_pending() -> Result<Vec<(String, RemovalOutcome)>> {
    replay::resume_pending()
}

pub(super) fn retry_pending_removal(id: &str) -> Result<Option<RemovalOutcome>> {
    replay::retry_pending_removal(id)
}

pub(super) fn remove_now(id: &str) -> Result<RemovalOutcome> {
    validate_identifier(id)?;
    if !super::embedded_catalog().is_removable(id) {
        bail!("component is not removable by this host");
    }
    let dependents = installed_dependents(id)?;
    if !dependents.is_empty() {
        return Ok(RemovalOutcome::RequiredBy(dependents));
    }
    let component_root = super::components_root().join(id);
    let Some(metadata) = metadata_if_present(&component_root)? else {
        return Ok(RemovalOutcome::Missing);
    };
    if !metadata.is_dir() || is_reparse_point(&metadata) {
        bail!("component root is not a regular directory");
    }
    let mut preserved = Vec::new();
    let (versions, more_versions) = directories_up_to(&component_root, MAX_VERSIONS_PER_REMOVAL)?;
    for version in versions {
        remove_version_or_keep(&version, id, &mut preserved)?;
    }
    if more_versions {
        // The rest stay for the next request; the outcome says files remain.
        preserved.push(component_root.clone());
    }
    if preserved.is_empty() {
        match guard::delete_directory(&component_root) {
            Ok(()) => Ok(RemovalOutcome::Removed),
            Err(_) if metadata_if_present(&component_root)?.is_none() => {
                Ok(RemovalOutcome::Removed)
            }
            Err(error) => Err(error),
        }
    } else {
        Ok(RemovalOutcome::PreservedModified(preserved))
    }
}

#[cfg(not(feature = "recorder-worker"))]
pub(crate) fn clean_all(excluded: &[&str]) -> Result<Vec<(String, RemovalOutcome)>> {
    let root = super::components_root();
    let Some(metadata) = metadata_if_present(&root)? else {
        return Ok(Vec::new());
    };
    if !metadata.is_dir() || is_reparse_point(&metadata) {
        bail!("component registry root is not a regular directory");
    }
    let mut remaining = Vec::new();
    for component in bounded_directories(&root, 256)? {
        let Some(id) = component_directory_id(&component) else {
            continue;
        };
        if !excluded.contains(&id.as_str()) {
            remaining.push(id);
        }
    }
    let mut outcomes = Vec::new();
    while !remaining.is_empty() {
        let mut blocked = Vec::new();
        let mut progress = false;
        for id in remaining {
            let outcome = match request_remove_inner(&id, false) {
                Ok(outcome) => outcome,
                Err(error) => {
                    let path = root.join(&id);
                    crate::log_info!(
                        "[Components] could not remove {} during Clean All: {error:#}",
                        id
                    );
                    outcomes.push((id, RemovalOutcome::PreservedModified(vec![path])));
                    progress = true;
                    continue;
                }
            };
            if matches!(outcome, RemovalOutcome::RequiredBy(_)) {
                blocked.push(id);
            } else {
                outcomes.push((id, outcome));
                progress = true;
            }
        }
        if !progress {
            for id in blocked {
                let outcome = request_remove_inner(&id, false).unwrap_or_else(|error| {
                    crate::log_info!(
                        "[Components] could not remove {} during Clean All: {error:#}",
                        id
                    );
                    RemovalOutcome::PreservedModified(vec![root.join(&id)])
                });
                outcomes.push((id, outcome));
            }
            break;
        }
        remaining = blocked;
    }
    Ok(outcomes)
}

fn component_directory_id(component_root: &Path) -> Option<String> {
    let name = component_root.file_name().and_then(|name| name.to_str());
    match name.filter(|name| validate_identifier(name).is_ok()) {
        Some(name) => Some(name.to_string()),
        None => {
            crate::log_info!(
                "[Components] skipping unrecognized registry directory {}",
                component_root.display()
            );
            None
        }
    }
}

/// Deletes one superseded version of `id` through the same receipt-verified
/// path as removal, for pruning after an update, and returns what it kept.
/// The caller holds the registry mutation guard and an exclusive reservation
/// of `id`. A transient failure is returned so the caller retries later.
#[cfg(not(feature = "recorder-worker"))]
pub(super) fn remove_superseded_version(id: &str, version_root: &Path) -> Result<Vec<PathBuf>> {
    let _guard = REMOVAL_LOCK
        .lock()
        .unwrap_or_else(|value| value.into_inner());
    let mut preserved = Vec::new();
    remove_version_or_keep(version_root, id, &mut preserved)?;
    Ok(preserved)
}

/// Removes one version. A transient failure is returned so the pass is
/// retried; a permanent one keeps the whole version and reports it, so the
/// outcome says the component was not fully removed.
fn remove_version_or_keep(
    version_root: &Path,
    expected_id: &str,
    preserved: &mut Vec<PathBuf>,
) -> Result<()> {
    match remove_version(version_root, expected_id, preserved) {
        Ok(()) => Ok(()),
        Err(error) if is_transient(&error) => Err(error),
        Err(error) => {
            crate::log_info!(
                "[Components] kept {} after a permanent failure: {error:#}",
                version_root.display()
            );
            if !preserved.iter().any(|path| path == version_root) {
                preserved.push(version_root.to_path_buf());
            }
            Ok(())
        }
    }
}

fn remove_version(
    version_root: &Path,
    expected_id: &str,
    preserved: &mut Vec<PathBuf>,
) -> Result<()> {
    let root_guards = guard::lock_directory(version_root)?;
    let receipt_path = version_root.join(RECEIPT_NAME);
    let (receipt, receipt_handle, receipt_body) = match guard::read_receipt(&receipt_path) {
        Ok(read) => read,
        // The receipt is deleted last, so its folder can outlive it when the
        // process stops or another handle keeps the folder open.
        Err(error) if guard::is_not_found(&error) => {
            drop(root_guards);
            return remove_receiptless_version(version_root, preserved);
        }
        Err(error) if guard::is_io_error(&error) => return Err(error),
        Err(error) => {
            crate::log_info!(
                "[Components] preserving {} with an unreadable receipt: {error:#}",
                version_root.display()
            );
            preserved.push(version_root.to_path_buf());
            return Ok(());
        }
    };
    if receipt.id != expected_id
        || version_root.file_name().and_then(|name| name.to_str()) != Some(receipt.version.as_str())
    {
        crate::log_info!(
            "[Components] preserving {}: its receipt names another component or version",
            version_root.display()
        );
        preserved.push(version_root.to_path_buf());
        return Ok(());
    }
    let preserved_before = preserved.len();
    for owned in &receipt.files {
        let path = version_root.join(&owned.path);
        match guard::delete_file(&path, guard::Expected::Owned(owned)) {
            Ok(true) => {
                remove_empty_parents(path.parent(), version_root)?;
            }
            Ok(false) => preserved.push(path),
            Err(error) if guard::is_io_error(&error) => return Err(error),
            Err(_) => preserved.push(path),
        }
    }
    prune_empty_directories(version_root, version_root, 0, &mut 0)?;
    for entry in std::fs::read_dir(version_root)? {
        let path = entry?.path();
        if path != receipt_path && !preserved.contains(&path) {
            preserved.push(path);
        }
    }
    if preserved.len() == preserved_before {
        drop(receipt_handle);
        if !guard::delete_file(&receipt_path, guard::Expected::Receipt(&receipt_body))? {
            preserved.push(receipt_path);
            return Ok(());
        }
        drop(root_guards);
        if let Err(error) = guard::delete_directory(version_root)
            && metadata_if_present(version_root)?.is_some()
        {
            return Err(error);
        }
    }
    Ok(())
}

/// Without a receipt nothing in the folder is provably owned, so only an
/// empty folder is deleted; anything inside it is preserved and reported.
fn remove_receiptless_version(version_root: &Path, preserved: &mut Vec<PathBuf>) -> Result<()> {
    if std::fs::read_dir(version_root)?.next().is_some() {
        preserved.push(version_root.to_path_buf());
        return Ok(());
    }
    match guard::delete_directory(version_root) {
        Ok(()) => Ok(()),
        Err(_) if metadata_if_present(version_root)?.is_none() => Ok(()),
        Err(error) if guard::is_directory_not_empty(&error) => {
            preserved.push(version_root.to_path_buf());
            Ok(())
        }
        Err(error) => Err(error),
    }
}

pub(super) fn metadata_if_present(path: &Path) -> Result<Option<std::fs::Metadata>> {
    match std::fs::symlink_metadata(path) {
        Ok(metadata) => Ok(Some(metadata)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

fn prune_empty_directories(
    root: &Path,
    directory: &Path,
    depth: usize,
    visited: &mut usize,
) -> Result<()> {
    if depth > MAX_EMPTY_DIRECTORY_DEPTH {
        bail!("component directory tree is too deep");
    }
    let directory_guards = guard::lock_directory(directory)?;
    for entry in std::fs::read_dir(directory)? {
        let path = entry?.path();
        let metadata = std::fs::symlink_metadata(&path)?;
        if !metadata.is_dir() || is_reparse_point(&metadata) {
            continue;
        }
        *visited += 1;
        if *visited > MAX_EMPTY_DIRECTORY_SCAN {
            bail!("component directory tree contains too many directories");
        }
        prune_empty_directories(root, &path, depth + 1, visited)?;
    }
    if directory != root {
        drop(directory_guards);
        if let Err(error) = guard::delete_directory(directory)
            && !guard::is_directory_not_empty(&error)
            && metadata_if_present(directory)?.is_some()
        {
            return Err(error);
        }
    }
    Ok(())
}

fn bounded_directories(root: &Path, maximum: usize) -> Result<Vec<PathBuf>> {
    let (directories, more) = directories_up_to(root, maximum)?;
    if more {
        bail!("component registry contains too many directories");
    }
    Ok(directories)
}

/// Up to `maximum` real subdirectories of `root`, and whether more exist.
pub(super) fn directories_up_to(root: &Path, maximum: usize) -> Result<(Vec<PathBuf>, bool)> {
    let mut result = Vec::new();
    for entry in std::fs::read_dir(root)? {
        let path = entry?.path();
        let metadata = std::fs::symlink_metadata(&path)?;
        if !metadata.is_dir() || is_reparse_point(&metadata) {
            crate::log_info!(
                "[Components] skipping non-directory registry entry {}",
                path.display()
            );
            continue;
        }
        if result.len() >= maximum {
            return Ok((result, true));
        }
        result.push(path);
    }
    Ok((result, false))
}

fn remove_empty_parents(mut parent: Option<&Path>, stop: &Path) -> Result<()> {
    while let Some(directory) = parent {
        if directory == stop {
            break;
        }
        match guard::delete_directory(directory) {
            Ok(()) => parent = directory.parent(),
            Err(_) => break,
        }
    }
    Ok(())
}

#[cfg(all(test, not(feature = "recorder-worker")))]
mod tests;
