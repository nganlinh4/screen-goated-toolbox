//! Retention for host-pinned UI assets. Only the verified installer writes an
//! ownership record. Cache hits use the same record after host upgrades.

use std::fs::{self, File};
use std::io::Read as _;
use std::os::windows::fs::OpenOptionsExt as _;
use std::path::Path;
use std::time::SystemTime;

use anyhow::{Result, ensure};
use sha2::{Digest as _, Sha256};
use windows::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;

use super::receipt::{ComponentReceipt, OwnedComponentFile, is_reparse_point};
use super::recovery::{self, authentication};
use super::{directory, native_file, owned_tree, receipt};

const LOCK: &str = ".install.lock";
const RECORD: &str = ".sgt-ui-receipt.json";
const MAX_RECORD: u64 = 256 * 1024;
const MAX_FILES: usize = 64;
const DOMAIN: &[u8] = b"ui-asset-cache-v1\0";

fn open_lock(dir: &Path, create: bool) -> Result<File> {
    let handle = File::options()
        .create(create)
        .write(true)
        .truncate(false)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
        .open(dir.join(LOCK))?;
    let info = handle.metadata()?;
    ensure!(info.is_file() && !is_reparse_point(&info) && info.len() == 0);
    Ok(handle)
}

pub(crate) fn lock_install(dir: &Path) -> Result<(File, Vec<File>)> {
    let guards = directory::ensure_directory(dir)?;
    let file = open_lock(dir, true)?;
    file.lock()?;
    Ok((file, guards))
}

pub(crate) fn write_file(dir: &Path, relative: &Path, bytes: &[u8]) -> Result<()> {
    let (target, _guards) = directory::prepare_target(dir, relative)?;
    crate::atomic_json::write_bytes_atomic(&target, bytes)?;
    Ok(())
}

fn valid_key(key: &str) -> bool {
    key.len() == 16
        && key
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

fn tagged_body(receipt: &ComponentReceipt) -> Result<Vec<u8>> {
    let mut body = DOMAIN.to_vec();
    serde_json::to_writer(&mut body, receipt)?;
    Ok(body)
}

/// The current version has just passed the compiled contract's digest checks.
/// This runs on the background installer while it owns the version lock.
pub(crate) fn record_verified(
    dir: &Path,
    id: &str,
    version: &str,
    files: impl Iterator<Item = OwnedComponentFile>,
) -> Result<()> {
    ensure!(valid_key(version) && dir.file_name().is_some_and(|name| name == version));
    let receipt = ComponentReceipt {
        schema_version: 1,
        id: id.to_owned(),
        version: version.to_owned(),
        architecture: "windows".into(),
        dependencies: Vec::new(),
        files: files.collect(),
    };
    receipt.validate()?;
    ensure!(receipt.files.len() <= MAX_FILES);
    let path = dir.join(RECORD);
    let body = tagged_body(&receipt)?;
    if path.try_exists()? {
        let (existing, _, _) = read_record(dir, id)?;
        ensure!(
            body == tagged_body(&existing)?,
            "unexpected UI asset inventory"
        );
    } else {
        let tag = authentication::sign(&body)
            .ok_or_else(|| anyhow::anyhow!("UI asset ownership unavailable"))?;
        let bytes = serde_json::to_vec(&(receipt, tag))?;
        ensure!(bytes.len() as u64 <= MAX_RECORD);
        write_file(dir, Path::new(RECORD), &bytes)?;
    }
    prune(dir, id, fs::symlink_metadata(path)?.modified()?)
}

fn read_record(dir: &Path, id: &str) -> Result<(ComponentReceipt, SystemTime, Vec<u8>)> {
    let _guards = directory::lock_ancestors(dir)?;
    let handle = native_file::open_regular(&dir.join(RECORD))?;
    let info = handle.metadata()?;
    ensure!(info.len() <= MAX_RECORD);
    let mut bytes = Vec::new();
    handle.take(MAX_RECORD + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 == info.len());
    let (record, tag): (ComponentReceipt, String) = serde_json::from_slice(&bytes)?;
    record.validate()?;
    ensure!(record.id == id && valid_key(&record.version));
    ensure!(
        dir.file_name()
            .is_some_and(|name| name == record.version.as_str())
    );
    ensure!(record.files.len() <= MAX_FILES);
    ensure!(authentication::verify(&tagged_body(&record)?, Some(&tag)));
    Ok((record, info.modified()?, bytes))
}

fn prune(current: &Path, id: &str, installed: SystemTime) -> Result<()> {
    let parent = current
        .parent()
        .ok_or_else(|| anyhow::anyhow!("missing UI asset parent"))?;
    let mut previous = Vec::new();
    for entry in fs::read_dir(parent)? {
        let path = entry?.path();
        if path == current
            || !path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(valid_key)
        {
            continue;
        }
        if let Ok((_, time, _)) = read_record(&path, id)
            && time < installed
        {
            previous.push((time, path));
        }
    }
    previous.sort_unstable_by(|a, b| b.cmp(a));
    if previous.len() < 2 {
        return Ok(());
    }
    // Verify the actual rollback payload before touching older versions. A
    // valid inventory alone says nothing about damage since installation.
    let mut rollback = None;
    for (_, path) in previous.into_iter().take(9) {
        match preflight(&path, id, installed) {
            Ok(pack) if rollback.is_none() => rollback = Some(pack),
            Ok(pack) => {
                if let Err(error) = remove_verified(&path, pack) {
                    crate::log_info!("[UIAssets] Preserving previous pack: {error:#}");
                }
            }
            Err(error) => crate::log_info!("[UIAssets] Preserving previous pack: {error:#}"),
        }
    }
    Ok(())
}

struct VerifiedPack {
    guards: Vec<File>,
    lock: File,
    record: ComponentReceipt,
    bytes: Vec<u8>,
}

fn preflight(dir: &Path, id: &str, installed: SystemTime) -> Result<VerifiedPack> {
    let guards = directory::lock_ancestors(dir)?;
    let lock = open_lock(dir, false)?;
    lock.try_lock()?;
    let (record, time, bytes) = read_record(dir, id)?;
    ensure!(time < installed);
    let files = owned_tree::regular_files(dir, "UI assets", MAX_FILES + 2)?;
    ensure!(files.len() == record.files.len() + 2);
    // Preflight the entire inventory before removing any file. A changed
    // payload, extra user file, or redirect preserves the version as a unit.
    for file in &record.files {
        let path = receipt::resolve_owned_path(dir, &file.path)?;
        ensure!(files.contains(&file.path) && receipt::file_matches(&path, file)?);
    }
    Ok(VerifiedPack {
        guards,
        lock,
        record,
        bytes,
    })
}

fn remove_verified(dir: &Path, pack: VerifiedPack) -> Result<()> {
    let VerifiedPack {
        guards,
        lock,
        record,
        bytes,
    } = pack;
    for file in &record.files {
        let path = receipt::resolve_owned_path(dir, &file.path)?;
        ensure!(recovery::delete_regular(
            &path,
            Some((file.size_bytes, &file.sha256))
        )?);
        recovery::remove_empty_parents(path.parent(), dir);
    }
    let hash = format!("{:x}", Sha256::digest(&bytes));
    ensure!(recovery::delete_regular(
        &dir.join(RECORD),
        Some((bytes.len() as u64, &hash))
    )?);
    drop(lock);
    let empty_hash = format!("{:x}", Sha256::digest([]));
    ensure!(recovery::delete_regular(
        &dir.join(LOCK),
        Some((0, &empty_hash))
    )?);
    drop(guards);
    recovery::delete_empty_directory(dir)
}

#[cfg(test)]
#[path = "ui_cache_tests.rs"]
mod tests;
