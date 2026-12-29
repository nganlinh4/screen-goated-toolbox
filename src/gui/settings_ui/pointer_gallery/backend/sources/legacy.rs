//! Reuse older downloads only through a verified copy into the current store.
//! An existing Windows cursor scheme can still reference the original paths.
use super::{CursorCollectionSpec, REQUIRED_FILES, archive_locations, staging};
use crate::component_registry::{open_regular, stream_matches};
use crate::overlay::storage_files::guard_ancestors;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

pub(in super::super) struct LegacyPack {
    spec: CursorCollectionSpec,
    dir: PathBuf,
    _guards: Vec<std::fs::File>,
}

impl LegacyPack {
    pub(in super::super) fn open(spec: CursorCollectionSpec, root: &Path) -> Option<Self> {
        let dir = spec.legacy_dir(root);
        let guards = guard_ancestors(&dir).ok()??;
        Some(Self {
            spec,
            dir,
            _guards: guards,
        })
    }

    pub(in super::super) fn copy_role(
        &self,
        index: usize,
        destination: &Path,
        stop: &AtomicBool,
    ) -> bool {
        let Some((size, hash)) = self.spec.output_pin(index) else {
            return false;
        };
        try_copy(
            &self.dir.join(REQUIRED_FILES[index]),
            destination,
            size,
            &hash,
            stop,
        )
    }

    /// Try the archive when a role is absent or out of date. Prefer any
    /// existing download in the current store, including resumable work.
    pub(in super::super) fn copy_source_if_missing(&self, current: &Path, stop: &AtomicBool) {
        let Some((name, pin)) = self.spec.archive() else {
            return;
        };
        let paths = archive_locations(&current.join(name));
        if paths.iter().all(|path| {
            std::fs::symlink_metadata(path)
                .is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound)
        }) {
            try_copy(&self.dir.join(name), &paths[0], pin.size, pin.sha256, stop);
        }
    }
}

fn try_copy(source: &Path, destination: &Path, size: u64, hash: &str, stop: &AtomicBool) -> bool {
    let stopped = || stop.load(Ordering::Relaxed);
    if stopped() {
        return false;
    }
    let Ok(file) = open_regular(source) else {
        return false;
    };
    if !file.metadata().is_ok_and(|meta| meta.len() == size) {
        return false;
    }
    staging::write_file(destination, |out| {
        let verified = stream_matches(file, out, size, hash, &stopped, &|_| {})
            .map_err(|error| error.to_string())?;
        if !verified || stopped() {
            return Err("Skipped a changed or cancelled cursor copy".to_string());
        }
        Ok(())
    })
    .is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};

    #[test]
    fn old_bytes_are_independent_and_verified_before_publication() {
        let dir = crate::paths::TestTempDir::new("legacy-pack");
        let old = dir.join("old.cur");
        let new = dir.join("new.cur");
        let stop = AtomicBool::new(false);
        let hash = format!("{:x}", Sha256::digest(b"okay"));
        std::fs::write(&old, b"edit").unwrap();
        assert!(!try_copy(&old, &new, 4, &hash, &stop));
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::write(&old, b"okay").unwrap();
        stop.store(true, Ordering::Relaxed);
        assert!(!try_copy(&old, &new, 4, &hash, &stop));
        assert!(!new.exists());
        stop.store(false, Ordering::Relaxed);
        assert!(try_copy(&old, &new, 4, &hash, &stop));
        std::fs::write(&old, b"edit").unwrap();
        assert_eq!(std::fs::read(&new).unwrap(), b"okay");
        assert_eq!(std::fs::read(&old).unwrap(), b"edit");
    }
}
