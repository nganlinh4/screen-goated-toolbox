//! Check only the browser disk caches at startup. The full storage scan stays
//! on demand. WebView2 owns eviction on the profile's next open.
use std::fs;
use std::path::Path;

use super::{storage_files, webview_cache};
use crate::task_runtime::{self, TaskClass};

// Leave room above the 32 MiB browser hint. A normal working cache shouldn't
// be cleared on every launch just because the backend added its index.
pub(crate) const HIGH_WATER_BYTES: u64 = 64 * 1024 * 1024;
const PROFILE_LIMIT: usize = 512;
const ENTRIES_PER_CACHE: usize = 4096;
const DEPTH_LIMIT: usize = 4;

pub(crate) fn schedule() {
    task_runtime::spawn_detached(TaskClass::Maintenance, "browser-cache", || {
        let root = crate::paths::app_runtime_local_data_dir().join("webview_data");
        let count = queue_oversized(&root, HIGH_WATER_BYTES);
        if count > 0 {
            crate::log_info!("[Storage] Queued {count} oversized browser disk caches");
        }
    });
}

fn queue_oversized(root: &Path, limit: u64) -> usize {
    let Ok(Some(_guards)) = storage_files::guard_ancestors(root) else {
        return 0;
    };
    let Ok(folders) = fs::read_dir(root) else {
        return 0;
    };
    let mut queued = 0;
    for folder in folders.take(PROFILE_LIMIT).flatten() {
        let filename = folder.file_name();
        let Some(name) = filename
            .to_str()
            .filter(|name| webview_cache::can_clear(name))
        else {
            continue;
        };
        let path = folder.path();
        let cache = path.join("EBWebView/Default/Cache");
        let Ok(Some(_guards)) = storage_files::guard_ancestors(&cache) else {
            continue;
        };
        if webview_cache::pending(&path) {
            continue;
        }
        let mut remaining = limit;
        let mut entries = ENTRIES_PER_CACHE;
        if exceeds(&cache, &mut remaining, &mut entries, DEPTH_LIMIT)
            && webview_cache::queue(root, name).is_ok()
        {
            queued += 1;
        }
    }
    queued
}

// Stop as soon as the observed lower bound exceeds the threshold. Never
// count missing, unreadable or redirected files toward an automatic action.
fn exceeds(dir: &Path, remaining: &mut u64, entries: &mut usize, depth: usize) -> bool {
    let Ok(children) = fs::read_dir(dir) else {
        return false;
    };
    for child in children {
        if *entries == 0 {
            return false;
        }
        *entries -= 1;
        let Ok(child) = child else { continue };
        let Ok(meta) = child.metadata() else { continue };
        if crate::component_registry::is_reparse_point(&meta) {
            continue;
        }
        if meta.is_file() {
            let Some(left) = remaining.checked_sub(meta.len()) else {
                return true;
            };
            *remaining = left;
        } else if meta.is_dir() && depth > 0 {
            let path = child.path();
            if let Ok(_guard) = storage_files::open_entry(&path, false)
                && exceeds(&path, remaining, entries, depth - 1)
            {
                return true;
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::TestTempDir;

    fn put(root: &Path, profile: &str, relative: &str, len: usize) {
        let file = root.join(profile).join("EBWebView/Default").join(relative);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, vec![1; len]).unwrap();
    }

    #[test]
    fn only_queues_oversized_disk_caches_once_per_managed_profile() {
        let temp = TestTempDir::new("browser-high-water");
        put(&temp, "common", "Cache/Cache_Data/index", 5);
        put(&temp, "common", "Cache/cache/data", 6);
        put(&temp, "status-compositor-1", "Cache/Cache_Data/a", 10);
        put(&temp, "status-compositor-1", "IndexedDB/b", 20);
        put(&temp, "status-compositor-1", "GPUCache/c", 20);
        put(&temp, "result-compositor-9", "Cache/data", 11);
        put(&temp, "external", "Cache/cache", 20);
        put(&temp, "screen-recorder-worker", "Cache/Cache_Data/f", 11);
        assert_eq!(queue_oversized(&temp, 10), 2);
        assert_eq!(queue_oversized(&temp, 10), 0);
        for name in ["common", "screen-recorder-worker"] {
            assert!(webview_cache::pending(&temp.join(name)));
        }
        for name in ["external", "status-compositor-1", "result-compositor-9"] {
            assert!(!webview_cache::pending(&temp.join(name)));
        }
        assert_eq!(
            fs::read(temp.join("common/EBWebView/Default/Cache/cache/data")).unwrap(),
            vec![1; 6]
        );
    }

    #[test]
    fn redirected_or_missing_caches_do_not_trigger_cleanup() {
        let temp = TestTempDir::new("redirected-profile");
        let root = temp.join("webview_data");
        assert_eq!(queue_oversized(&root, 0), 0);
        let external = temp.join("outside");
        let profile = root.join("common/EBWebView/Default");
        fs::create_dir_all(&profile).unwrap();
        fs::create_dir_all(&external).unwrap();
        fs::write(external.join("untouched"), b"not cached").unwrap();
        assert_eq!(queue_oversized(&root, 0), 0);
        if std::os::windows::fs::symlink_dir(&external, profile.join("Cache")).is_ok() {
            assert_eq!(queue_oversized(&root, 0), 0);
        }
        assert!(!webview_cache::pending(&root.join("common")));
    }

    #[test]
    fn incomplete_scans_cannot_infer_cache_pressure() {
        let temp = TestTempDir::new("browser-cache-depth");
        put(&temp, "common", "Cache/a/b/c/d/e/file", 30);
        assert_eq!(queue_oversized(&temp, 10), 0);
        let mut remaining = 10;
        let mut entries = 1;
        assert!(!exceeds(&temp, &mut remaining, &mut entries, 16));
        assert_eq!((remaining, entries), (10, 0));
    }
}
