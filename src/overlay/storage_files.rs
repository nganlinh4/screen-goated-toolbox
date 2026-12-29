//! Non-following directory guards and handle-based deletion shared by the host and worker.
use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::{Component, Path, PathBuf};

use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::{
    DELETE, FILE_ATTRIBUTE_REPARSE_POINT, FILE_DISPOSITION_INFO, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE,
    FileDispositionInfo, SetFileInformationByHandle,
};

// No delete sharing pins each component against rename or replacement while
// its path is used. OPEN_REPARSE_POINT makes inspection non-following.
pub(crate) fn open_entry(path: &Path, delete: bool) -> io::Result<File> {
    let access = FILE_READ_ATTRIBUTES.0 | if delete { DELETE.0 } else { 0 };
    let file = OpenOptions::new()
        .read(true)
        .access_mode(access)
        .share_mode(FILE_SHARE_READ.0 | FILE_SHARE_WRITE.0)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0 | FILE_FLAG_OPEN_REPARSE_POINT.0)
        .open(path)?;
    if file.metadata()?.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Managed storage path contains a reparse point",
        ));
    }
    Ok(file)
}

pub(crate) fn guard_ancestors(parent: &Path) -> io::Result<Option<Vec<File>>> {
    if !parent.is_absolute() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Managed storage path is not absolute",
        ));
    }
    let mut current = PathBuf::new();
    let mut guards = Vec::new();
    let mut seen_root = false;
    for component in parent.components() {
        if matches!(component, Component::CurDir | Component::ParentDir) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Managed storage path is not normalized",
            ));
        }
        current.push(component);
        if matches!(component, Component::RootDir) {
            seen_root = true;
        }
        if !seen_root {
            continue;
        }
        match open_entry(&current, false) {
            Ok(directory) if directory.metadata()?.is_dir() => guards.push(directory),
            Ok(_) => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "Managed storage ancestor is not a directory",
                ));
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        }
    }
    Ok(Some(guards))
}

pub(crate) fn mark_for_deletion(file: &File) -> io::Result<()> {
    let disposition = FILE_DISPOSITION_INFO { DeleteFile: true };
    // SAFETY: file remains open and disposition has the required layout and size.
    unsafe {
        SetFileInformationByHandle(
            HANDLE(file.as_raw_handle()),
            FileDispositionInfo,
            std::ptr::from_ref(&disposition).cast(),
            std::mem::size_of::<FILE_DISPOSITION_INFO>() as u32,
        )
    }
    .map_err(io::Error::from)
}
