//! Ownership of intermediate or not-yet-published files.
//!
//! A worker step that creates a file it may have to abandon holds it in an
//! [`OwnedFile`]. Every early return, `?`, or panic then removes the file; only
//! an explicit [`OwnedFile::keep`] hands the path on to the caller.

use std::path::{Path, PathBuf};

pub(crate) struct OwnedFile {
    path: Option<PathBuf>,
}

impl OwnedFile {
    pub(crate) fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: Some(path.into()),
        }
    }

    /// Exclusively creates a new file and returns deletion ownership only if
    /// creation succeeded, so a colliding pre-existing path can never be removed.
    #[cfg(feature = "recorder-worker")]
    pub(crate) fn create_new(path: impl Into<PathBuf>) -> std::io::Result<(Self, std::fs::File)> {
        let path = path.into();
        let file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)?;
        Ok((Self { path: Some(path) }, file))
    }

    /// Copies `source` into an exclusively created destination file, syncing
    /// its bytes to disk and removing the copy on any I/O failure.
    #[cfg(feature = "recorder-worker")]
    pub(crate) fn copy_from_exclusive(
        source: &Path,
        dest: impl Into<PathBuf>,
    ) -> std::io::Result<(Self, u64)> {
        let mut reader = std::fs::File::open(source)?;
        let (owned, mut writer) = Self::create_new(dest)?;
        let bytes = std::io::copy(&mut reader, &mut writer)?;
        writer.sync_all()?;
        Ok((owned, bytes))
    }

    pub(crate) fn path(&self) -> &Path {
        self.path
            .as_deref()
            .expect("owned file path is present until kept")
    }

    /// Atomically publishes this owned file to `final_path` without overwriting
    /// any pre-existing file. On error, `self` still drops and deletes only the
    /// temporary owned file.
    #[cfg(feature = "recorder-worker")]
    pub(crate) fn publish_to(mut self, final_path: impl Into<PathBuf>) -> std::io::Result<PathBuf> {
        use std::os::windows::ffi::OsStrExt as _;
        use windows::Win32::Storage::FileSystem::{MOVE_FILE_FLAGS, MoveFileExW};
        use windows::core::PCWSTR;

        let final_path = final_path.into();
        let source = self
            .path
            .as_deref()
            .expect("owned file path is present until kept");
        let src_wide: Vec<u16> = source
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let dst_wide: Vec<u16> = final_path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        unsafe {
            MoveFileExW(
                PCWSTR(src_wide.as_ptr()),
                PCWSTR(dst_wide.as_ptr()),
                MOVE_FILE_FLAGS(0),
            )
            .map_err(|error| std::io::Error::from_raw_os_error(error.code().0))?;
        }
        self.path = None;
        Ok(final_path)
    }

    /// Releases ownership: the file survives this guard.
    pub(crate) fn keep(mut self) -> PathBuf {
        self.path
            .take()
            .expect("owned file path is present until kept")
    }
}

impl Drop for OwnedFile {
    fn drop(&mut self) {
        if let Some(path) = self.path.take() {
            let _ = std::fs::remove_file(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::OwnedFile;

    fn temp_file(name: &str) -> std::path::PathBuf {
        let mut random = [0u8; 8];
        getrandom::fill(&mut random).unwrap();
        let path = crate::paths::test_scratch_dir().join(format!(
            "sgt-owned-file-{name}-{}-{}",
            std::process::id(),
            u64::from_ne_bytes(random)
        ));
        std::fs::write(&path, b"data").unwrap();
        path
    }

    #[test]
    fn dropped_guard_removes_the_file_and_kept_guard_does_not() {
        let abandoned = temp_file("abandoned");
        drop(OwnedFile::new(&abandoned));
        assert!(!abandoned.exists());

        let published = temp_file("published");
        let kept = OwnedFile::new(&published).keep();
        assert!(kept.exists());
        std::fs::remove_file(kept).unwrap();
    }

    #[cfg(feature = "recorder-worker")]
    #[test]
    fn exclusive_create_and_publish_preserve_existing_files() {
        let existing = temp_file("existing");
        assert!(OwnedFile::create_new(&existing).is_err());
        assert_eq!(std::fs::read(&existing).unwrap(), b"data");

        let mut random = [0u8; 8];
        getrandom::fill(&mut random).unwrap();
        let staging = crate::paths::test_scratch_dir().join(format!(
            "sgt-owned-staging-{}-{}",
            std::process::id(),
            u64::from_ne_bytes(random)
        ));
        let (owned, mut file) = OwnedFile::create_new(&staging).unwrap();
        std::io::Write::write_all(&mut file, b"new-bytes").unwrap();
        drop(file);
        assert!(owned.publish_to(&existing).is_err());
        assert!(!staging.exists(), "failed publish must remove only staging");
        assert_eq!(
            std::fs::read(&existing).unwrap(),
            b"data",
            "failed publish must preserve pre-existing destination"
        );
        std::fs::remove_file(&existing).unwrap();
    }
}
