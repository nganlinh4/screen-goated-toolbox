//! Opens a page-supplied path as one regular file, then reports where the
//! opened file really is and which file it is. Every confinement decision is
//! made on the opened handle's final path, so a link, a junction, or a path
//! swapped for one between the check and the read only ever reaches a file the
//! rule allows at its real location. (Links are followed rather than refused:
//! cloud-synced folders such as OneDrive mark ordinary files as reparse points.)

use std::fs::File;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::{Component, Path, PathBuf, Prefix};

use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::{
    GETFINALPATHNAMEBYHANDLE_FLAGS, GetFinalPathNameByHandleW,
};

use super::MediaRefusal;

/// A regular file opened from a page-supplied path.
pub(in crate::overlay::screen_record) struct OpenedFile {
    pub(in crate::overlay::screen_record) file: File,
    /// Final path of the opened file (`\\?\` form, as `fs::canonicalize`).
    pub(in crate::overlay::screen_record) path: PathBuf,
    /// Volume serial and file index; a different file at `path` differs.
    pub(super) identity: String,
}

/// Opens `path` if it names one regular file by an absolute path with no
/// `..` segment and no alternate data stream (`name:stream`).
pub(super) fn open_regular_file(path: &Path) -> Result<OpenedFile, MediaRefusal> {
    if !is_plain_absolute(path) {
        return Err(MediaRefusal::MalformedPath);
    }
    let file = File::open(path).map_err(|_| MediaRefusal::NotRegularFile)?;
    describe(file)
}

/// Removals never follow a reparse point or reopen the validated path by name.
pub(super) fn open_for_removal(path: &Path) -> Result<OpenedFile, MediaRefusal> {
    use windows::Win32::Storage::FileSystem::{
        DELETE, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT, FILE_GENERIC_READ,
    };
    if !is_plain_absolute(path) {
        return Err(MediaRefusal::MalformedPath);
    }
    let file = File::options()
        .access_mode(FILE_GENERIC_READ.0 | DELETE.0)
        .share_mode(0)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
        .open(path)
        .map_err(|_| MediaRefusal::NotRegularFile)?;
    if file
        .metadata()
        .map_err(|_| MediaRefusal::NotRegularFile)?
        .file_attributes()
        & FILE_ATTRIBUTE_REPARSE_POINT.0
        != 0
    {
        return Err(MediaRefusal::NotRegularFile);
    }
    describe(file)
}

fn describe(file: File) -> Result<OpenedFile, MediaRefusal> {
    let metadata = file.metadata().map_err(|_| MediaRefusal::NotRegularFile)?;
    if !metadata.is_file() {
        return Err(MediaRefusal::NotRegularFile);
    }
    let path = final_path(&file).ok_or(MediaRefusal::NotRegularFile)?;
    if !is_plain_absolute(&path) {
        return Err(MediaRefusal::MalformedPath);
    }
    let identity = crate::overlay::creation_file_identity::from_file(&file)
        .map_err(|_| MediaRefusal::NotRegularFile)?;
    Ok(OpenedFile {
        file,
        path,
        identity,
    })
}

/// A drive or UNC path whose every segment is a plain name: no `..` and no
/// `name:stream` suffix. (`Path::components` already drops inner `.`.)
fn is_plain_absolute(path: &Path) -> bool {
    let mut components = path.components();
    let rooted = matches!(
        components.next(),
        Some(Component::Prefix(prefix)) if matches!(
            prefix.kind(),
            Prefix::Disk(_) | Prefix::VerbatimDisk(_) | Prefix::UNC(..) | Prefix::VerbatimUNC(..)
        )
    ) && components.next() == Some(Component::RootDir);
    rooted
        && components.all(|component| {
            matches!(component, Component::Normal(name) if !name.to_string_lossy().contains(':'))
        })
}

fn final_path(file: &File) -> Option<PathBuf> {
    let mut buffer = vec![0u16; 32_768];
    let length = unsafe {
        GetFinalPathNameByHandleW(
            HANDLE(file.as_raw_handle()),
            &mut buffer,
            GETFINALPATHNAMEBYHANDLE_FLAGS(0),
        )
    } as usize;
    if length == 0 || length >= buffer.len() {
        return None;
    }
    buffer.truncate(length);
    Some(PathBuf::from(std::ffi::OsString::from_wide(&buffer)))
}
