//! Exact pack ownership applies to both stores. Never recursively remove a pack
//! directory, a preview root, or a user's original cursor backup.
use super::super::preview::{PREVIEW_CACHE_VERSION, PREVIEW_RENDER_SIZE, source_file_fingerprint};
use super::catalog::VERIFIED_PACKS_DIR;
use super::scaled::SCALE_CACHE_VERSION;
use super::{
    CURSOR_BASE_SIZE_MAX, CURSOR_BASE_SIZE_MIN, CursorCollectionSpec, PREVIEW_CACHE_DIR,
    REQUIRED_FILES, catalog_collections, summary,
};
use crate::component_registry::recovery::{delete_empty_directory, delete_regular};
use crate::overlay::storage_files::guard_ancestors;
use anyhow::{Result, ensure};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::Read;
use std::path::Path;

const MAX_PREVIEWS_PER_PACK: usize = 4096;
const MAX_DERIVED_BYTES: u64 = 256 * 1024;

/// Called on the download worker only after all roles have been published.
/// A cancelled extraction keeps the verified source for the next attempt.
pub(super) fn after_install(spec: CursorCollectionSpec, root: &Path) {
    let dir = spec.local_dir(root);
    let _ = discard_archive(spec, &dir);
    let _ = clean_previews(spec, &dir, false);
    let legacy = spec.legacy_dir(root);
    if let Ok(Some(_guards)) = guard_ancestors(&legacy) {
        let _ = discard_archive(spec, &legacy);
    }
}

fn discard_archive(spec: CursorCollectionSpec, dir: &Path) -> Result<bool> {
    let Some((name, pin)) = spec.archive() else {
        return Ok(true);
    };
    let mut unchanged = true;
    for path in super::sources::archive_locations(&dir.join(name)) {
        if summary::regular_file(&path)? {
            unchanged &= delete_regular(&path, Some((pin.size, pin.sha256)))?;
        }
    }
    Ok(unchanged)
}

pub(super) fn delete_all_collections_in(root: &Path) -> Result<usize> {
    let Some(_guards) = guard_ancestors(root)? else {
        return Ok(0);
    };
    let verified = root.join(VERIFIED_PACKS_DIR);
    let mut removed = 0;
    let mut kept = 0;
    for &spec in catalog_collections() {
        let mut changed = false;
        for dir in [spec.local_dir(root), spec.legacy_dir(root)] {
            clean_previews(spec, &dir, true)?;
            let Some(guards) = guard_ancestors(&dir)? else {
                continue;
            };
            let mut edited = !discard_archive(spec, &dir)?;
            for (index, file) in REQUIRED_FILES.iter().enumerate() {
                let path = dir.join(file);
                if !summary::regular_file(&path)? {
                    continue;
                }
                let Some((size, hash)) = spec.output_pin(index) else {
                    edited = true;
                    continue;
                };
                if delete_regular(&path, Some((size, &hash)))? {
                    changed = true;
                } else {
                    edited = true;
                }
            }
            clean_scaled(&dir)?;
            drop(guards);
            if delete_empty_directory(&dir).is_ok() {
                changed = true;
            }
            kept += usize::from(edited);
        }
        removed += usize::from(changed);
    }
    for store in [root, verified.as_path()] {
        let previews = store.join(PREVIEW_CACHE_DIR);
        let _ = delete_empty_directory(&previews.join(PREVIEW_CACHE_VERSION));
        let _ = delete_empty_directory(&previews);
    }
    let _ = delete_empty_directory(&verified);
    ensure!(kept == 0, "Kept changed cursor files in {kept} folders");
    Ok(removed)
}

fn clean_scaled(dir: &Path) -> Result<()> {
    let scaled = dir.join(".scaled");
    let version = scaled.join(SCALE_CACHE_VERSION);
    let Some(guards) = guard_ancestors(&version)? else {
        return Ok(());
    };
    for entry in fs::read_dir(&version)?.take(256) {
        let entry = entry?;
        let Some(size) = entry
            .file_name()
            .to_str()
            .and_then(|s| s.parse::<u32>().ok())
        else {
            continue;
        };
        if !(CURSOR_BASE_SIZE_MIN..=CURSOR_BASE_SIZE_MAX).contains(&size)
            || entry.file_name() != size.to_string().as_str()
        {
            continue;
        }
        let folder = entry.path();
        let Some(guard) = guard_ancestors(&folder)? else {
            continue;
        };
        for file in REQUIRED_FILES.iter().filter(|name| name.ends_with(".cur")) {
            remove_render(&folder.join(file), size, true)?;
        }
        drop(guard);
        let _ = delete_empty_directory(&folder);
    }
    drop(guards);
    let _ = delete_empty_directory(&version);
    let _ = delete_empty_directory(&scaled);
    Ok(())
}

fn clean_previews(spec: CursorCollectionSpec, dir: &Path, all: bool) -> Result<()> {
    let Some(store) = dir.parent() else {
        return Ok(());
    };
    let previews = store
        .join(PREVIEW_CACHE_DIR)
        .join(PREVIEW_CACHE_VERSION)
        .join(spec.id);
    let Some(guards) = guard_ancestors(&previews)? else {
        return Ok(());
    };
    let mut current = [None; REQUIRED_FILES.len()];
    if !all {
        for (slot, name) in current.iter_mut().zip(REQUIRED_FILES) {
            *slot = source_file_fingerprint(&dir.join(name));
        }
    }
    for entry in fs::read_dir(&previews)?.take(MAX_PREVIEWS_PER_PACK) {
        let entry = entry?;
        let name = entry.file_name();
        let Some((index, fingerprint)) = name.to_str().and_then(preview_key) else {
            continue;
        };
        if all || current[index].is_some_and(|now| now != fingerprint) {
            remove_render(&entry.path(), PREVIEW_RENDER_SIZE as u32, false)?;
        }
    }
    drop(guards);
    if all {
        let _ = delete_empty_directory(&previews);
    }
    Ok(())
}

/// Match the exact v1 renderer layout, including the original cursor role.
fn preview_key(name: &str) -> Option<(usize, (u64, u128))> {
    let mut parts = name.strip_suffix(".png")?.rsplitn(5, '_');
    let step = parts.next()?.parse::<u32>().ok()?;
    if parts.next()?.parse::<i32>().ok()? != PREVIEW_RENDER_SIZE {
        return None;
    }
    let modified = parts.next()?.parse::<u128>().ok()?;
    let length = parts.next()?.parse::<u64>().ok()?;
    let (stem, extension) = parts.next()?.rsplit_once('_')?;
    let index = REQUIRED_FILES
        .iter()
        .position(|role| role.split_once('.') == Some((stem, extension)))?;
    if length == 0 || (extension == "cur" && step != 0) {
        return None;
    }
    Some((index, (length, modified)))
}

/// Only derived, single-image PNGs in the renderer's own container qualify.
/// Recheck the digest on the deletion handle so a concurrent edit is preserved.
fn remove_render(path: &Path, size: u32, cursor: bool) -> Result<()> {
    if !summary::regular_file(path)? {
        return Ok(());
    }
    let mut options = fs::File::options();
    use std::os::windows::fs::OpenOptionsExt;
    use windows::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;
    let file = options
        .read(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
        .open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() || summary::is_reparse(&meta) || meta.len() > MAX_DERIVED_BYTES {
        return Ok(());
    }
    let mut data = Vec::new();
    file.take(MAX_DERIVED_BYTES + 1).read_to_end(&mut data)?;
    if data.len() as u64 != meta.len() {
        return Ok(());
    }
    let png = if cursor {
        if data.len() < 22
            || data[..10] != [0, 0, 2, 0, 1, 0, size as u8, size as u8, 0, 0]
            || data[14..18] != ((data.len() - 22) as u32).to_le_bytes()
            || data[18..22] != 22u32.to_le_bytes()
        {
            return Ok(());
        }
        &data[22..]
    } else {
        &data[..]
    };
    if png.len() < 45
        || !png.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR")
        || png[16..20] != size.to_be_bytes()
        || png[20..24] != size.to_be_bytes()
        || png[24..26] != [8, 6]
        || !png.ends_with(b"\0\0\0\0IEND\xaeB\x60\x82")
    {
        return Ok(());
    }
    let digest = format!("{:x}", Sha256::digest(&data));
    delete_regular(path, Some((meta.len(), &digest)))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::TestTempDir;

    #[test]
    fn prune_only_stale_rendered_previews_for_this_pack_and_clear_both_stores() {
        let root = TestTempDir::new("pointer-preview");
        let spec = super::super::catalog_collections()[0];
        for dir in [spec.local_dir(&root), spec.legacy_dir(&root)] {
            fs::create_dir_all(&dir).unwrap();
            let path = dir.join("pointer.cur");
            fs::write(&path, b"test").unwrap();
            let (len, time) = source_file_fingerprint(&path).unwrap();
            let previews = dir
                .parent()
                .unwrap()
                .join(PREVIEW_CACHE_DIR)
                .join(PREVIEW_CACHE_VERSION)
                .join(spec.id);
            fs::create_dir_all(&previews).unwrap();
            let current = previews.join(format!("pointer_cur_{len}_{time}_72_0.png"));
            let stale = previews.join("pointer_cur_2_4_72_0.png");
            let other = previews.join("pointer_cur_7_5_72_0.png");
            for file in [&current, &stale] {
                image::save_buffer(
                    file,
                    &vec![127; 72 * 72 * 4],
                    72,
                    72,
                    image::ColorType::Rgba8,
                )
                .unwrap();
            }
            fs::write(&other, b"user file").unwrap();
            clean_previews(spec, &dir, false).unwrap();
            assert!(current.exists() && !stale.exists() && other.exists());
            clean_previews(spec, &dir, true).unwrap();
            assert!(!current.exists() && other.exists());
        }
    }
}
