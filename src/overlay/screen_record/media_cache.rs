//! Shared file guards, bounded admission and verified deletion for recorder derivatives.
use std::fs::{self, File, OpenOptions};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;
use std::time::SystemTime;

use anyhow::{Result, ensure};
use windows::Win32::Storage::FileSystem::{
    DELETE, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_DELETE_ON_CLOSE, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_GENERIC_READ, FILE_GENERIC_WRITE,
};

use crate::overlay::storage_files::{guard_ancestors, mark_for_deletion};

pub(crate) struct Lease {
    _guards: Vec<File>,
    _lock: File,
}

pub(crate) fn reserve(root: &Path, lock_name: &str) -> Result<Lease> {
    let guards =
        guard_ancestors(root)?.ok_or_else(|| std::io::Error::from(std::io::ErrorKind::NotFound))?;
    let lock = OpenOptions::new()
        .write(true)
        .create_new(true)
        .access_mode(FILE_GENERIC_WRITE.0 | DELETE.0)
        .share_mode(0)
        .custom_flags(FILE_FLAG_DELETE_ON_CLOSE.0)
        .open(root.join(lock_name))?;
    Ok(Lease {
        _guards: guards,
        _lock: lock,
    })
}

pub(crate) fn open_exclusive(path: &Path) -> Result<File> {
    let file = OpenOptions::new()
        .read(true)
        .access_mode(FILE_GENERIC_READ.0 | DELETE.0)
        .share_mode(0)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
        .open(path)?;
    let metadata = file.metadata()?;
    ensure!(
        metadata.is_file() && metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0,
        "unexpected cache entry"
    );
    Ok(file)
}

fn remove_verified(path: &Path, observed: SystemTime, size: u64, policy: &Policy) -> Result<bool> {
    let file = open_exclusive(path)?;
    let metadata = file.metadata()?;
    if metadata.len() != size || metadata.modified()? != observed || !(policy.verify)(&file, path)?
    {
        return Ok(false);
    }
    mark_for_deletion(&file)?;
    Ok(true)
}

pub(crate) struct Policy {
    pub(crate) lock: &'static str,
    pub(crate) max_files: usize,
    pub(crate) max_bytes: u64,
    pub(crate) key: fn(&str) -> bool,
    pub(crate) verify: fn(&File, &Path) -> Result<bool>,
}

#[derive(Default)]
pub(crate) struct Cleanup {
    pub(crate) removed_bytes: u64,
    pub(crate) skipped: bool,
}

/// Count unknown files against the budget without making them disposable.
/// Select only the oldest validated entries needed for this publication.
pub(crate) fn trim(
    root: &Path,
    policy: &Policy,
    incoming: Option<u64>,
) -> Result<(Lease, Cleanup)> {
    let lease = reserve(root, policy.lock)?;
    let cleanup = trim_locked(root, policy, incoming, None, |_| false)?;
    Ok((lease, cleanup))
}

fn trim_locked(
    root: &Path,
    policy: &Policy,
    incoming: Option<u64>,
    keep: Option<&Path>,
    obsolete: impl Fn(&Path) -> bool,
) -> Result<Cleanup> {
    let mut files = 0;
    let mut bytes = 0_u64;
    let mut candidates = Vec::new();
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        if entry.file_name() == policy.lock {
            continue;
        }
        files += 1;
        ensure!(files <= policy.max_files * 8, "unexpected media cache size");
        let meta = entry.metadata()?;
        bytes = bytes.saturating_add(meta.len());
        if keep == Some(entry.path().as_path()) {
            continue;
        }
        if meta.is_file()
            && meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0
            && entry.file_name().to_str().is_some_and(policy.key)
            && let Ok(modified) = meta.modified()
        {
            candidates.push((!obsolete(&entry.path()), modified, entry.path(), meta.len()));
        }
    }
    let fits = |files: usize, bytes: u64| {
        incoming.is_some_and(|added| {
            files + usize::from(keep.is_none()) <= policy.max_files
                && bytes.saturating_add(added) <= policy.max_bytes
        })
    };
    let mut cleanup = Cleanup {
        skipped: incoming.is_none() && files > candidates.len(),
        ..Cleanup::default()
    };
    if keep.is_some() || !fits(files, bytes) {
        candidates.sort_unstable();
        for (current, modified, path, size) in candidates {
            if current && fits(files, bytes) {
                break;
            }
            if remove_verified(&path, modified, size, policy).unwrap_or(false) {
                files -= 1;
                bytes -= size;
                cleanup.removed_bytes += size;
            } else {
                cleanup.skipped = true;
            }
        }
    }
    ensure!(
        incoming.is_none() || fits(files, bytes),
        "media cache capacity reached"
    );
    Ok(cleanup)
}

#[cfg(feature = "recorder-worker")]
pub(crate) fn prune_after_publish(
    root: &Path,
    policy: &Policy,
    path: &Path,
    _lease: &Lease,
    obsolete: impl Fn(&Path) -> bool,
) -> Result<()> {
    trim_locked(root, policy, Some(0), Some(path), obsolete).map(drop)
}

#[cfg(feature = "recorder-worker")]
pub(crate) fn scratch(path: &Path) -> Result<File> {
    let mut nonce = [0_u8; 8];
    getrandom::fill(&mut nonce).map_err(|error| anyhow::anyhow!("media cache scratch: {error}"))?;
    let scratch = path.with_extension(format!("cache-{:016x}.part", u64::from_le_bytes(nonce)));
    Ok(OpenOptions::new()
        .create_new(true)
        .write(true)
        .access_mode(FILE_GENERIC_READ.0 | FILE_GENERIC_WRITE.0 | DELETE.0)
        .share_mode(0)
        .custom_flags(FILE_FLAG_DELETE_ON_CLOSE.0)
        .open(scratch)?)
}

/// Publish an exclusive, synced file without ever replacing an existing name.
#[cfg(feature = "recorder-worker")]
pub(crate) fn publish(file: &File, path: &Path) -> Result<()> {
    use anyhow::Context;
    use std::os::windows::{ffi::OsStrExt, io::AsRawHandle};
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::{
        FILE_DISPOSITION_FLAG_ON_CLOSE, FILE_DISPOSITION_INFO_EX, FileDispositionInfoEx,
        SetFileInformationByHandle,
    };
    let parent = path
        .parent()
        .context("media cache has no parent")?
        .canonicalize()?;
    let destination = parent.join(path.file_name().context("media cache has no name")?);
    let wide: Vec<u16> = destination.as_os_str().encode_wide().collect();
    crate::verified_scratch::rename_file_by_handle(file, &wide, false)?;
    unsafe {
        let disposition = FILE_DISPOSITION_INFO_EX {
            Flags: FILE_DISPOSITION_FLAG_ON_CLOSE,
        };
        SetFileInformationByHandle(
            HANDLE(file.as_raw_handle()),
            FileDispositionInfoEx,
            std::ptr::from_ref(&disposition).cast(),
            std::mem::size_of::<FILE_DISPOSITION_INFO_EX>() as u32,
        )?;
    }
    Ok(())
}
