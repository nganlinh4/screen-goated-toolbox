//! On-disk ownership gates for history media. Every check opens the name
//! itself, never a reparse point's target, and every removal deletes through
//! the handle that was checked.

use super::super::media_names::{history_media_name_matches, legacy_media_name};
use super::{HistoryItem, MediaProof, MediaRef, file_identity};
use sha2::{Digest, Sha256};
use std::fs::{File, OpenOptions};
use std::io::{self, Read};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use std::sync::Mutex;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::{
    DELETE, FILE_ATTRIBUTE_REPARSE_POINT, FILE_DISPOSITION_INFO, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_GENERIC_READ, FILE_SHARE_READ, FileDispositionInfo, SetFileInformationByHandle,
};

/// Removes the backing files of items that left the committed snapshot. A
/// proved file goes only while it is still the object history wrote; a file
/// saved before media proofs goes if its name holds a regular file.
pub(super) fn remove_unreferenced(
    directory: &Path,
    cache: &Mutex<Vec<HistoryItem>>,
    removed: &[MediaRef],
) {
    for media in removed {
        let filename = &media.filename;
        if !history_media_name_matches(&media.item_type, filename) || is_referenced(cache, filename)
        {
            continue;
        }
        let path = directory.join(filename);
        let _ = match &media.proof {
            Some(proof) => remove_verified_file(&path, proof),
            None => remove_unproven_file(&path),
        };
    }
}

/// Reclaims files that versions before media proofs orphaned. Only names a
/// pre-proof writer produced qualify, so in-flight creations and proved files,
/// including preserved replacements, are never candidates. Runs once the
/// committed snapshot is loaded and persisted.
pub(super) fn sweep_legacy_orphans(directory: &Path, cache: &Mutex<Vec<HistoryItem>>) {
    let Ok(entries) = std::fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if legacy_media_name(name) && !is_referenced(cache, name) {
            let _ = remove_unproven_file(&directory.join(name));
        }
    }
}

/// Windows names ignore case, so any spelling of a committed name keeps its file.
fn is_referenced(cache: &Mutex<Vec<HistoryItem>>, name: &str) -> bool {
    cache
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .iter()
        .any(|item| item.media_path.eq_ignore_ascii_case(name))
}

/// Opens `path` itself without following a reparse point and admits only a
/// regular file. The handle keeps the requested access and sharing.
fn open_regular(path: &Path, access: u32, share: u32) -> io::Result<File> {
    let file = OpenOptions::new()
        .read(true)
        .access_mode(access)
        .share_mode(share)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
        .open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
        return Err(io::Error::other("history media is not a regular file"));
    }
    Ok(file)
}

/// Opens `path` and confirms it is still the object history wrote: same file
/// identity, length and SHA-256. The caller acts on the object that was checked.
fn open_verified(path: &Path, proof: &MediaProof, access: u32, share: u32) -> io::Result<File> {
    let mut file = open_regular(path, access, share)?;
    if file.metadata()?.len() != proof.bytes || file_identity(&file)? != proof.file_identity {
        return Err(io::Error::other("history media identity changed"));
    }
    let mut hash = Sha256::new();
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        let count = file.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        hash.update(&buffer[..count]);
    }
    if !format!("{:x}", hash.finalize()).eq_ignore_ascii_case(&proof.sha256) {
        return Err(io::Error::other("history media content changed"));
    }
    Ok(file)
}

/// Verified media held for reading. Other openers may read it, but nobody can
/// write, delete or rename it until the handle is dropped.
pub(in crate::history) fn hold_verified_media(path: &Path, proof: &MediaProof) -> io::Result<File> {
    open_verified(path, proof, FILE_GENERIC_READ.0, FILE_SHARE_READ.0)
}

pub(super) fn remove_verified_file(path: &Path, proof: &MediaProof) -> io::Result<()> {
    let file = open_verified(path, proof, FILE_GENERIC_READ.0 | DELETE.0, 0)?;
    delete_through(&file)
}

/// Media saved before proofs cannot be tied to history's write, so only a
/// regular file is deleted, through the exclusive handle that checked it.
pub(super) fn remove_unproven_file(path: &Path) -> io::Result<()> {
    let file = open_regular(path, FILE_GENERIC_READ.0 | DELETE.0, 0)?;
    delete_through(&file)
}

/// Marks the open object for deletion; its name goes when the handle closes.
pub(super) fn delete_through(file: &File) -> io::Result<()> {
    let disposition = FILE_DISPOSITION_INFO { DeleteFile: true };
    unsafe {
        SetFileInformationByHandle(
            HANDLE(file.as_raw_handle()),
            FileDispositionInfo,
            std::ptr::from_ref(&disposition).cast(),
            std::mem::size_of::<FILE_DISPOSITION_INFO>() as u32,
        )
    }
    .map_err(io::Error::other)
}
