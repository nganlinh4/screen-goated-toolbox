//! Private cursor staging for downloads, ZIP entries and the Windows archive reader.
//! A cancelled write is discarded by the OS even if the host stops mid-transfer.
use crate::overlay::storage_files::{guard_ancestors, mark_for_deletion};
use std::fs::{File, OpenOptions};
use std::io::Write as _;
use std::os::windows::ffi::OsStrExt as _;
use std::os::windows::fs::OpenOptionsExt as _;
use std::os::windows::io::AsRawHandle as _;
use std::path::Path;

use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::{
    DELETE, FILE_DISPOSITION_INFO, FILE_FLAG_OPEN_REPARSE_POINT, FILE_GENERIC_READ,
    FILE_GENERIC_WRITE, FileDispositionInfo, GetFinalPathNameByHandleW, SetFileInformationByHandle,
    VOLUME_NAME_GUID,
};

pub(super) fn write_file(
    destination: &Path,
    write: impl FnOnce(&mut File) -> Result<(), String>,
) -> Result<(), String> {
    let parent = destination
        .parent()
        .ok_or_else(|| "Cursor destination has no parent".to_string())?;
    let directories = guard_ancestors(parent)
        .map_err(|error| format!("Could not lock cursor directories: {error}"))?
        .ok_or_else(|| "Missing cursor directory".to_string())?;
    let parent_handle = directories
        .last()
        .ok_or_else(|| "Cursor destination has no directory".to_string())?;

    let mut nonce = [0_u8; 16];
    getrandom::fill(&mut nonce).map_err(|error| format!("Cursor staging identity: {error}"))?;
    let staging = parent.join(format!(
        ".sgt-cursor-{:032x}.tmp",
        u128::from_le_bytes(nonce)
    ));
    let output = OpenOptions::new()
        .write(true)
        .create_new(true)
        .access_mode(FILE_GENERIC_READ.0 | FILE_GENERIC_WRITE.0 | DELETE.0)
        .share_mode(0)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
        .open(staging)
        .map_err(|error| format!("Could not create cursor staging file: {error}"))?;
    let mut scratch = Scratch {
        file: output,
        published: false,
    };
    mark_for_deletion(&scratch.file)
        .map_err(|error| format!("Could not mark temporary cursor file: {error}"))?;
    write(&mut scratch.file)?;
    scratch
        .file
        .flush()
        .map_err(|error| format!("Could not flush cursor file: {error}"))?;
    publish(&scratch.file, parent_handle, destination)?;
    scratch.published = true;
    Ok(())
}

struct Scratch {
    file: File,
    published: bool,
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if !self.published {
            let _ = mark_for_deletion(&self.file);
        }
    }
}

fn publish(file: &File, parent: &File, destination: &Path) -> Result<(), String> {
    let leaf = destination
        .file_name()
        .ok_or_else(|| "Cursor destination has no filename".to_string())?
        .encode_wide()
        .collect::<Vec<_>>();
    // Use the pinned directory's volume identity while its entire ancestor
    // chain is held against replacement. Win32 rename requires an absolute name.
    let mut name = vec![0_u16; 32768];
    let length = unsafe {
        GetFinalPathNameByHandleW(HANDLE(parent.as_raw_handle()), &mut name, VOLUME_NAME_GUID)
    } as usize;
    if length == 0 || length >= name.len() {
        return Err("Could not resolve the pinned cursor directory".to_string());
    }
    name.truncate(length);
    if name.last() != Some(&u16::from(b'\\')) {
        name.push(u16::from(b'\\'));
    }
    name.extend(leaf);
    // Keep exclusive access until the no-replace rename has completed.
    let keep = FILE_DISPOSITION_INFO { DeleteFile: false };
    // SAFETY: the file is open with DELETE access and keep is a valid disposition.
    unsafe {
        SetFileInformationByHandle(
            HANDLE(file.as_raw_handle()),
            FileDispositionInfo,
            std::ptr::from_ref(&keep).cast(),
            std::mem::size_of::<FILE_DISPOSITION_INFO>() as u32,
        )
    }
    .map_err(|error| format!("Could not keep the completed cursor file: {error}"))?;
    crate::verified_scratch::rename_file_by_handle(file, &name, false)
        .map_err(|error| format!("Could not publish cursor file: {error}"))?;
    Ok(())
}
