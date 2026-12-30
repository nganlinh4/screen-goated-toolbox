use super::super::status_cache::StatusCache;
use eframe::egui;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use crate::component_registry::is_reparse_point;
use crate::gui::settings_ui::pointer_gallery;
use crate::overlay::screen_record::bg_download;

const TTL: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct PointerStatus {
    pub(crate) summary: pointer_gallery::PointerCollectionSummary,
    pub(crate) backup: bool,
}

// The outer option is the pending state. Failed scans are cached explicitly
// so the card shows "unavailable" and never offers actions on a stale count.
type Pack<T> = Result<T, ()>;
type PackCache<T> = LazyLock<Arc<StatusCache<Pack<T>>>>;
static BACKGROUNDS: PackCache<bg_download::DownloadableBackgroundSummary> =
    LazyLock::new(StatusCache::new);
static POINTERS: PackCache<PointerStatus> = LazyLock::new(StatusCache::new);

pub(crate) fn backgrounds(
    ctx: &egui::Context,
) -> Option<Pack<bg_download::DownloadableBackgroundSummary>> {
    BACKGROUNDS.watch(ctx, TTL, || scan_backgrounds().map_err(|_| ()))
}

fn scan_backgrounds() -> std::io::Result<bg_download::DownloadableBackgroundSummary> {
    scan_backgrounds_in(&crate::paths::app_runtime_local_data_dir().join("backgrounds"))
}

type BackgroundEntries = Vec<(std::ffi::OsString, std::fs::DirEntry)>;
const BACKGROUND_EXTENSIONS: [&str; 4] = ["png", "jpg", "jpeg", "webp"];

fn scan_backgrounds_in(
    root: &std::path::Path,
) -> std::io::Result<bg_download::DownloadableBackgroundSummary> {
    let items = bg_download::downloadable_backgrounds();
    let entries = background_entries(root, items.len() * BACKGROUND_EXTENSIONS.len())?;
    let mut count = 0;
    let mut bytes = 0u64;
    for item in items {
        // The ID is already a catalog member. Still validate its filename syntax.
        bg_download::validate_background_id(&item.id).map_err(std::io::Error::other)?;
        if entries.as_ref().is_some_and(Vec::is_empty) {
            continue;
        }
        for ext in BACKGROUND_EXTENSIONS {
            let name = format!("{}.{ext}", item.id);
            let metadata = if let Some(entries) = &entries {
                let expected = std::ffi::OsStr::new(&name);
                match entries
                    .iter()
                    .find(|(file, _)| file.eq_ignore_ascii_case(expected))
                {
                    None => continue,
                    Some((file, entry)) if file == expected => entry.metadata(),
                    Some(_) => std::fs::symlink_metadata(root.join(name)),
                }
            } else {
                std::fs::symlink_metadata(root.join(name))
            };
            match metadata {
                Ok(meta) if meta.file_type().is_file() && !is_reparse_point(&meta) => {
                    count += 1;
                    bytes = bytes.saturating_add(meta.len());
                    break;
                }
                Ok(_) => return Err(std::io::Error::other("unsafe background entry")),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
        }
    }
    Ok(bg_download::DownloadableBackgroundSummary {
        downloaded_count: count,
        total_count: items.len(),
        downloading_count: 0,
        downloaded_bytes: bytes,
    })
}

/// Windows already supplies metadata with each directory entry. Use direct
/// lookups for unusual casing and cap enumeration in unrelated large folders.
fn background_entries(
    root: &std::path::Path,
    limit: usize,
) -> std::io::Result<Option<BackgroundEntries>> {
    // Remember only which method to use. Always re-read the actual files.
    static DIRECT: std::sync::Mutex<Option<std::time::SystemTime>> = std::sync::Mutex::new(None);
    let changed = match std::fs::symlink_metadata(root) {
        Ok(meta) if meta.file_type().is_dir() && !is_reparse_point(&meta) => meta.modified().ok(),
        Ok(_) => return Err(std::io::Error::other("unsafe background directory")),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Some(Vec::new())),
        Err(error) => return Err(error),
    };
    if changed.is_some() && *DIRECT.lock().unwrap_or_else(|e| e.into_inner()) == changed {
        return Ok(None);
    }
    let mut entries = Vec::new();
    // Allow one staged file per catalog path. Beyond that, probing known
    // paths directly bounds the work regardless of directory size.
    let Ok(files) = std::fs::read_dir(root) else {
        return Ok(None);
    };
    for (seen, entry) in files.enumerate() {
        let Ok(entry) = entry else { return Ok(None) };
        let name = entry.file_name();
        if seen >= 2 * limit || !name.is_ascii() {
            *DIRECT.lock().unwrap_or_else(|e| e.into_inner()) = changed;
            return Ok(None);
        }
        if let Some((_, ext)) = name.to_str().and_then(|name| name.rsplit_once('.'))
            && BACKGROUND_EXTENSIONS
                .iter()
                .any(|known| known.eq_ignore_ascii_case(ext))
        {
            entries.push((name, entry));
        }
    }
    Ok(Some(entries))
}

pub(crate) fn pointers(ctx: &egui::Context) -> Option<Pack<PointerStatus>> {
    POINTERS.watch(ctx, TTL, || {
        Ok(PointerStatus {
            summary: pointer_gallery::scan_downloaded_collections().map_err(|_| ())?,
            backup: pointer_gallery::inspect_cursor_backup().map_err(|_| ())?,
        })
    })
}

pub(crate) fn invalidate_backgrounds() {
    BACKGROUNDS.invalidate();
}

pub(crate) fn invalidate_pointers() {
    POINTERS.invalidate();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::TestTempDir;
    use std::fs;

    #[test]
    fn background_scan_counts_only_the_first_known_image_and_rechecks_sizes() {
        let root = TestTempDir::new("background-scan");
        let id = &bg_download::downloadable_backgrounds()[0].id;
        let png = root.join(format!("{id}.png"));
        let jpg = root.join(format!("{id}.jpg"));
        let bytes = || {
            let result = scan_backgrounds_in(&root).unwrap();
            (result.downloaded_count, result.downloaded_bytes)
        };
        assert_eq!(bytes(), (0, 0));
        fs::write(root.join("other.png"), b"ignored").unwrap();
        fs::write(&jpg, b"large").unwrap();
        fs::write(&png, b"one").unwrap();
        assert_eq!(bytes(), (1, 3));
        fs::write(&png, b"four").unwrap();
        assert_eq!(bytes(), (1, 4));
        fs::remove_file(&png).unwrap();
        assert_eq!(bytes(), (1, 5));
        fs::create_dir(&png).unwrap();
        assert!(scan_backgrounds_in(&root).is_err());
        assert!(scan_backgrounds_in(&jpg).is_err());
    }

    #[test]
    fn background_scan_respects_filesystem_casing_and_direct_lookup_fallback() {
        let root = TestTempDir::new("background-lookup");
        let id = &bg_download::downloadable_backgrounds()[0].id;
        let expected = root.join(format!("{id}.jpeg"));
        fs::write(root.join(format!("{id}.JPEG")), b"jpeg").unwrap();
        let found = u64::from(expected.exists()) * 4;
        let bytes = || scan_backgrounds_in(&root).unwrap().downloaded_bytes;
        assert_eq!(bytes(), found);
        fs::write(root.join("图.png"), b"ignored").unwrap();
        assert_eq!(bytes(), found);
        fs::write(root.join(format!("{id}.png")), b"first").unwrap();
        assert_eq!(bytes(), 5);
    }
}
