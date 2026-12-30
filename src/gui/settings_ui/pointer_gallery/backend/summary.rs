use super::{PointerCollectionSummary, cache_root, catalog_collections, downloading_ids};
use std::fs;
use std::path::Path;

pub(super) fn regular_file(path: &Path) -> std::io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() && !is_reparse(&meta) => Ok(true),
        Ok(_) => Err(std::io::Error::other("unsafe pointer collection entry")),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

pub(crate) fn scan_downloaded_collections() -> std::io::Result<PointerCollectionSummary> {
    let root = cache_root();
    ensure_directory_or_missing(&root)?;
    let mut downloaded_count = 0;
    let mut downloaded_bytes = 0u64;
    let mut remaining = 100_000usize;
    for spec in catalog_collections().iter().copied() {
        let directory = spec.local_dir(&root);
        if let Some(store) = directory.parent() {
            ensure_directory_or_missing(store)?;
        }
        ensure_directory_or_missing(&directory)?;
        let mut complete = true;
        for name in super::REQUIRED_FILES {
            complete &= regular_file(&directory.join(name))?;
        }
        if complete {
            downloaded_count += 1;
        }
        // Folder size includes older packs and any protected, edited files.
        let legacy = spec.legacy_dir(&root);
        ensure_directory_or_missing(&legacy)?;
        downloaded_bytes = downloaded_bytes
            .saturating_add(bounded_dir_size(&directory, 0, &mut remaining)?)
            .saturating_add(bounded_dir_size(&legacy, 0, &mut remaining)?);
    }
    Ok(PointerCollectionSummary {
        downloaded_count,
        total_count: catalog_collections().len(),
        downloading_count: downloading_ids().lock().unwrap().len(),
        downloaded_bytes,
    })
}

pub(super) fn ensure_directory_or_missing(path: &Path) -> std::io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_dir() && !is_reparse(&meta) => Ok(()),
        Ok(_) => Err(std::io::Error::other("unsafe pointer collection directory")),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

fn bounded_dir_size(path: &Path, depth: usize, remaining: &mut usize) -> std::io::Result<u64> {
    if depth > 32 {
        return Err(std::io::Error::other("pointer collection is too deep"));
    }
    let entries = match fs::read_dir(path) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(error) => return Err(error),
    };
    let mut total = 0u64;
    for entry in entries {
        *remaining = remaining
            .checked_sub(1)
            .ok_or_else(|| std::io::Error::other("pointer collection is too large"))?;
        let entry = entry?;
        let meta = fs::symlink_metadata(entry.path())?;
        if is_reparse(&meta) {
            return Err(std::io::Error::other("unsafe pointer collection entry"));
        } else if meta.file_type().is_dir() {
            total = total.saturating_add(bounded_dir_size(&entry.path(), depth + 1, remaining)?);
        } else if meta.file_type().is_file() {
            total = total.saturating_add(meta.len());
        } else {
            return Err(std::io::Error::other("unsafe pointer collection entry"));
        }
    }
    Ok(total)
}

#[cfg(target_os = "windows")]
pub(super) fn is_reparse(meta: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    meta.file_attributes() & 0x400 != 0
}

#[cfg(not(target_os = "windows"))]
pub(super) fn is_reparse(meta: &fs::Metadata) -> bool {
    meta.file_type().is_symlink()
}

#[cfg(test)]
mod bounded_tests {
    use super::*;

    #[test]
    fn bounded_size_counts_owned_files_and_rejects_exhausted_budget() {
        let name = format!(
            "sgt-pack-scan-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let root = crate::paths::test_scratch_dir().join(name);
        fs::create_dir(&root).unwrap();
        fs::write(root.join("sample"), b"abc").unwrap();
        assert!(ensure_directory_or_missing(&root).is_ok());
        assert!(ensure_directory_or_missing(&root.join("missing")).is_ok());
        assert!(ensure_directory_or_missing(&root.join("sample")).is_err());
        assert_eq!(bounded_dir_size(&root, 0, &mut 2).unwrap(), 3);
        assert!(bounded_dir_size(&root, 0, &mut 0).is_err());
        assert_eq!(
            bounded_dir_size(&root.join("missing"), 0, &mut 2).unwrap(),
            0
        );
        fs::remove_file(root.join("sample")).unwrap();
        fs::remove_dir(&root).unwrap();
    }
}

/// Return only catalog roles found in a real pack directory. Directory entries
/// already carry attributes on Windows, including the reparse flag.
pub(super) fn installed_roles(dir: &Path) -> Vec<&'static str> {
    let Ok(Some(_parents)) = crate::overlay::storage_files::guard_ancestors(dir) else {
        return Vec::new();
    };
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for entry in entries.flatten() {
        let file = entry.file_name();
        let Some(name) = super::REQUIRED_FILES
            .iter()
            .copied()
            .find(|name| file.eq_ignore_ascii_case(std::ffi::OsStr::new(*name)))
        else {
            continue;
        };
        if entry
            .metadata()
            .is_ok_and(|m| m.is_file() && !is_reparse(&m))
            && !found.contains(&name)
        {
            found.push(name);
        }
        if found.len() == super::REQUIRED_FILES.len() {
            break;
        }
    }
    found
}

#[cfg(test)]
mod role_tests {
    use super::*;

    #[test]
    fn catalog_scan_ignores_directories_and_unrelated_files() {
        let tmp = crate::paths::TestTempDir::new("catalog-roles");
        let pack = tmp.path().join("pack");
        let [first, second, ..] = super::super::REQUIRED_FILES;
        assert!(installed_roles(&pack).is_empty());
        fs::create_dir(&pack).unwrap();
        fs::write(pack.join(first), b"file").unwrap();
        fs::create_dir(pack.join(second)).unwrap();
        fs::write(pack.join("extra.bin"), b"extra").unwrap();
        assert_eq!(installed_roles(&pack), vec![first]);
        fs::remove_dir(pack.join(second)).unwrap();
        for name in super::super::REQUIRED_FILES {
            fs::write(pack.join(name), b"file").unwrap();
        }
        assert_eq!(
            installed_roles(&pack).len(),
            super::super::REQUIRED_FILES.len()
        );
    }
}
