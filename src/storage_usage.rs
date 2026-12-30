//! On-demand logical file sizes for this runtime's application folder only.
//! No content reads, link traversal, or discovery of external export locations.
mod browser;
pub(crate) use browser::{HIGH_WATER_BYTES, schedule as schedule_browser_cleanup};

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use crate::overlay::{
    screen_record::{cursor_cache, waveform_cache},
    storage_files, webview_cache,
};

const ENTRY_LIMIT: usize = 250_000;
const MAX_DEPTH: usize = 64;
const CURSORS: &str = "cursor-anim-cache";
const WAVEFORMS: &str = "screen-record-waveforms";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Group {
    Recordings,
    Tools,
    Browser,
    Library,
    Creation,
    RecorderCache,
    Diagnostics,
    Other,
}

impl Group {
    pub(crate) const ALL: [Self; 8] = [
        Self::Recordings,
        Self::Tools,
        Self::Browser,
        Self::Library,
        Self::Creation,
        Self::RecorderCache,
        Self::Diagnostics,
        Self::Other,
    ];

    fn from_name(name: &str) -> Self {
        match name {
            "recordings"
            | "composition-snapshots"
            | "composition-export"
            | "backgrounds"
            | "audio-download"
            | "screen-record-outputs.json" => Self::Recordings,
            "bin"
            | "components"
            | "pointer-gallery"
            | "help-assistant"
            | "ui-assets"
            | "fonts"
            | "component-downloads"
            | "component-partials"
            | "component-staging"
            | "component-recovery"
            | "component-recovery-key.bin"
            | "component-leases"
            | "worker-workspaces"
            | "model-feed"
            | "update-catalog" => Self::Tools,
            "webview_data" | "webview-selector" => Self::Browser,
            "history.json"
            | "history_media"
            | "input_history.json"
            | "tts_playground"
            | "translation_gummy_transcripts.json"
            | "bilingual_relay_transcripts.json" => Self::Library,
            "3d-generator"
            | "vectors"
            | "images"
            | "creation-source-previews"
            | "creation-result-history.json"
            | "creation-source-snapshots"
            | "creation-staging"
            | "creation-deliveries.json"
            | "active-creation-intents.json"
            | "3d-generator-window.json"
            | "image-to-svg-window.json" => Self::Creation,
            WAVEFORMS | CURSORS => Self::RecorderCache,
            "logs" | "crashes" | "crash-dumps" | "export-debug" => Self::Diagnostics,
            _ => Self::Other,
        }
    }
}

#[derive(Default)]
pub(crate) struct Usage {
    sizes: [u64; Group::ALL.len()],
    pub(crate) disk_cache: u64,
    /// Upper bound from names and lengths. Recheck the file under lock on clear.
    pub(crate) recorder_candidates: u64,
    profiles: BTreeSet<String>,
    pending: BTreeSet<String>,
    pub(crate) recordings_folder: bool,
    pub(crate) incomplete: bool,
}

impl Usage {
    #[cfg(test)]
    pub(crate) fn layout_fixture() -> Self {
        Self {
            sizes: [
                4_500_000_000,
                3_000_000_000,
                1_000_000_000,
                20_000_000,
                800_000,
                5_500_000,
                12_000_000,
                623,
            ],
            recordings_folder: true,
            disk_cache: 600_000_000,
            recorder_candidates: 5_000_000,
            pending: BTreeSet::from(["common".to_string()]),
            incomplete: true,
            ..Self::default()
        }
    }

    pub(crate) fn total(&self) -> u64 {
        self.sizes.iter().copied().fold(0, u64::saturating_add)
    }

    pub(crate) fn bytes(&self, group: Group) -> u64 {
        self.sizes[group as usize]
    }

    pub(crate) fn can_clean(&self) -> bool {
        self.recorder_candidates > 0 || self.can_clean_browser()
    }

    pub(crate) fn can_clean_browser(&self) -> bool {
        !self.profiles.is_empty()
    }

    #[cfg(test)]
    pub(crate) fn with_browser_candidate(mut self, name: &str) -> Self {
        self.profiles.insert(name.to_string());
        self.pending.remove(name);
        self
    }

    pub(crate) fn pending_count(&self) -> usize {
        self.pending.len()
    }
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Cleaned {
    pub(crate) recorder_bytes: u64,
    pub(crate) queued: usize,
    pub(crate) skipped: bool,
}

pub(crate) fn refresh(clean: Option<&Usage>) -> (Usage, Option<Cleaned>) {
    let root = crate::paths::app_runtime_local_data_dir();
    let result = clean.map(|prior| clean_at(&root, prior));
    (measure(&root, ENTRY_LIMIT), result)
}

pub(crate) fn open_recordings() -> anyhow::Result<()> {
    let path = crate::paths::app_runtime_local_data_dir().join("recordings");
    let _guards = storage_files::guard_ancestors(&path)?
        .ok_or_else(|| anyhow::anyhow!("recordings directory unavailable"))?;
    open::that(path)?;
    Ok(())
}

fn clean_at(root: &Path, prior: &Usage) -> Cleaned {
    let mut result = Cleaned::default();
    if prior.recorder_candidates > 0 {
        for cache in [
            waveform_cache::clear(&root.join(WAVEFORMS)),
            cursor_cache::clear(&root.join(CURSORS)),
        ] {
            match cache {
                Ok(cleaned) => {
                    result.recorder_bytes += cleaned.removed_bytes;
                    result.skipped |= cleaned.skipped;
                }
                Err(_) => result.skipped = true,
            }
        }
    }
    for name in &prior.profiles {
        match webview_cache::queue(&root.join("webview_data"), name) {
            Ok(()) => result.queued += 1,
            Err(_) => result.skipped = true,
        }
    }
    result
}

fn measure(root: &Path, mut limit: usize) -> Usage {
    let mut usage = Usage::default();
    match storage_files::guard_ancestors(root) {
        Ok(Some(_guards)) => walk(root, root, 0, &mut limit, &mut usage),
        Ok(None) => {}
        Err(_) => usage.incomplete = true,
    }
    usage
}

fn walk(root: &Path, dir: &Path, depth: usize, left: &mut usize, usage: &mut Usage) {
    let Ok(entries) = fs::read_dir(dir) else {
        usage.incomplete = true;
        return;
    };
    let Ok(relative) = dir.strip_prefix(root) else {
        usage.incomplete = true;
        return;
    };
    // All direct files in a subdirectory have the same top-level category.
    // Keep the directory guard alive while summing their enumeration metadata.
    let mut folder_bytes = 0u64;
    let candidate: Option<fn(&str, u64) -> bool> = match relative.to_str() {
        Some(WAVEFORMS) => Some(waveform_cache::candidate),
        Some(CURSORS) => Some(cursor_cache::candidate),
        _ => None,
    };
    for entry in entries {
        if *left == 0 {
            usage.incomplete = true;
            break;
        }
        *left -= 1;
        let Ok(entry) = entry else {
            usage.incomplete = true;
            continue;
        };
        let Ok(meta) = entry.metadata() else {
            usage.incomplete = true;
            continue;
        };
        if crate::component_registry::is_reparse_point(&meta) {
            usage.incomplete = true;
            continue;
        }
        if meta.is_dir() {
            if depth >= MAX_DEPTH {
                usage.incomplete = true;
                continue;
            }
            let path = entry.path();
            let Ok(_guard) = storage_files::open_entry(&path, false) else {
                usage.incomplete = true;
                continue;
            };
            if depth == 0 && entry.file_name() == "recordings" {
                usage.recordings_folder = true;
            }
            if depth == 1
                && relative == Path::new("webview_data")
                && entry
                    .file_name()
                    .to_str()
                    .is_some_and(webview_cache::can_clear)
                && webview_cache::pending(&path)
            {
                usage
                    .pending
                    .insert(entry.file_name().to_string_lossy().into_owned());
            }
            walk(root, &path, depth + 1, left, usage);
        } else if meta.is_file() {
            let bytes = meta.len();
            if depth == 0 {
                account(Path::new(&entry.file_name()), bytes, usage);
            } else {
                folder_bytes = folder_bytes.saturating_add(bytes);
                if let Some(check) = candidate
                    && entry
                        .file_name()
                        .to_str()
                        .is_some_and(|name| check(name, bytes))
                {
                    usage.recorder_candidates = usage.recorder_candidates.saturating_add(bytes);
                }
            }
        } else {
            usage.incomplete = true;
        }
    }
    if folder_bytes > 0 {
        account(relative, folder_bytes, usage);
    }
}

// Called once per nonempty directory and once for each file at the root.
fn account(relative: &Path, bytes: u64, usage: &mut Usage) {
    let mut parts = relative.iter();
    let first = parts.next().and_then(|s| s.to_str()).unwrap_or_default();
    let group = Group::from_name(first);
    let size = &mut usage.sizes[group as usize];
    *size = size.saturating_add(bytes);
    if first == "webview_data"
        && bytes != 0
        && let Some(name) = parts.next().and_then(|s| s.to_str())
        && webview_cache::can_clear(name)
        && parts.next().is_some_and(|part| part == "EBWebView")
        && parts.next().is_some_and(|part| part == "Default")
        && parts.next().is_some_and(|part| part == "Cache")
    {
        usage.disk_cache = usage.disk_cache.saturating_add(bytes);
        if !usage.profiles.contains(name) && !usage.pending.contains(name) {
            usage.profiles.insert(name.to_owned());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::TestTempDir;

    /// Compare the exact Settings counters across upgrades without opening
    /// any UI, mutating the profile, or logging paths or document names.
    #[test]
    #[ignore = "requires an explicit SGT_STORAGE_MEASURE_ROOT for a read-only scan"]
    fn measure_storage_folder() {
        let root = std::path::PathBuf::from(
            std::env::var_os("SGT_STORAGE_MEASURE_ROOT").expect("provide SGT_STORAGE_MEASURE_ROOT"),
        );
        assert!(storage_files::guard_ancestors(&root).unwrap().is_some());
        let start = std::time::Instant::now();
        let usage = measure(&root, ENTRY_LIMIT);
        let elapsed = start.elapsed();
        let mut groups = serde_json::Map::new();
        for group in Group::ALL {
            groups.insert(format!("{group:?}"), usage.bytes(group).into());
        }
        let report = serde_json::json!({
            "groupBytes": groups,
            "totalBytes": usage.total(),
            "incomplete": usage.incomplete,
            "recorderCandidateBytes": usage.recorder_candidates,
            "browserDiskCacheBytes": usage.disk_cache,
            "eligibleBrowserProfiles": usage.profiles.len(),
            "pendingBrowserProfiles": usage.pending_count(),
            "elapsedMs": elapsed.as_millis(),
        });
        println!("Storage measurement {report}");
        assert!(usage.disk_cache <= usage.bytes(Group::Browser));
        assert!(usage.recorder_candidates <= usage.bytes(Group::RecorderCache));
        assert!(usage.profiles.is_disjoint(&usage.pending));
    }

    fn put(root: &Path, name: &str, bytes: usize) {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, vec![1; bytes]).unwrap();
    }

    #[test]
    fn sizes_are_disjoint_and_cleanup_only_queues_the_browser_disk_cache() {
        let temp = TestTempDir::new("storage-usage");
        let root = temp.path();
        put(
            root,
            "webview_data/common/EBWebView/Default/Cache/Cache_Data/a",
            30,
        );
        put(
            root,
            "webview_data/common/EBWebView/Default/IndexedDB/b",
            12,
        );
        put(root, "webview_data/unrelated/EBWebView/Default/Cache/a", 5);
        put(
            root,
            "webview_data/common/EBWebView/Default/Service Worker/CacheStorage/a",
            3,
        );
        put(root, "components/model", 9);
        put(root, "help-assistant/index-v1.cache", 11);
        put(root, "component-recovery/stale", 3);
        put(root, "recordings/take.mp4", 13);
        put(root, "history_media/image", 6);
        put(root, "vectors/output", 1);
        put(root, "images/render.png", 2);
        put(root, "logs/log", 7);
        put(root, "unknown", 10);
        put(root, "screen-record-waveforms/keep.bin", 4);
        put(root, "cursor-anim-cache/keep.bin", 5);
        let usage = measure(root, ENTRY_LIMIT);
        assert!(usage.can_clean() && usage.recordings_folder && !usage.incomplete);
        assert_eq!(usage.total(), 121);
        assert_eq!(usage.bytes(Group::Browser), 50);
        assert_eq!(usage.disk_cache, 30);
        assert_eq!(usage.bytes(Group::Tools), 23);
        assert_eq!(usage.bytes(Group::Creation), 3);
        assert_eq!(usage.bytes(Group::RecorderCache), 9);
        assert_eq!(usage.bytes(Group::Recordings), 13);
        assert_eq!(usage.bytes(Group::Other), 10);
        let result = clean_at(root, &usage);
        assert_eq!(result.queued, 1);
        assert_eq!(result.recorder_bytes, 0);
        assert!(!result.skipped);
        let after = measure(root, ENTRY_LIMIT);
        assert_eq!(after.pending_count(), 1);
        assert_eq!(after.disk_cache, 30);
        assert!(after.profiles.is_empty());
        assert!(!after.can_clean());
        assert_eq!(
            fs::read(root.join("recordings/take.mp4")).unwrap().len(),
            13
        );
        assert_eq!(
            fs::read(root.join("screen-record-waveforms/keep.bin"))
                .unwrap()
                .len(),
            4
        );
        assert_eq!(
            fs::read(root.join("cursor-anim-cache/keep.bin"))
                .unwrap()
                .len(),
            5
        );
        assert_eq!(
            fs::read(root.join("webview_data/common/EBWebView/Default/IndexedDB/b"))
                .unwrap()
                .len(),
            12
        );
    }

    #[test]
    fn estimates_exclude_unknown_pending_and_nested_files_and_recheck_candidates() {
        let temp = TestTempDir::new("cleanup-estimate");
        let root = temp.path();
        let key = "a".repeat(64);
        put(root, &format!("{WAVEFORMS}/sub/{key}.bin"), 25);
        put(root, &format!("{WAVEFORMS}/{key}.bin"), 20);
        put(root, &format!("{CURSORS}/keep.bin"), 100);
        put(
            root,
            "webview-selector/common/EBWebView/Default/Cache/a",
            32,
        );
        put(root, "webview_data/common/EBWebView/Default/Cache/empty", 0);
        let usage = measure(root, ENTRY_LIMIT);
        assert!(!usage.can_clean());
        assert_eq!(usage.disk_cache, 0);
        let waveform = format!("{WAVEFORMS}/{key}.bin");
        put(root, &waveform, 25);
        put(root, &format!("{CURSORS}/slot_2_hash.bin"), 80);
        let usage = measure(root, ENTRY_LIMIT);
        assert!(usage.can_clean());
        assert_eq!(usage.recorder_candidates, 105);
        let result = clean_at(root, &usage);
        assert_eq!(result.recorder_bytes, 0);
        assert!(result.skipped);
        assert!(root.join(waveform).exists());
        assert!(root.join(CURSORS).join("slot_2_hash.bin").exists());
    }

    #[test]
    fn directory_subtotals_keep_direct_files_and_profile_boundaries() {
        let root = TestTempDir::new("storage-subtotals");
        put(&root, "history.json", 7);
        put(&root, "unknown", 3);
        put(&root, "history_media/a", 12);
        put(&root, "history_media/b", 17);
        put(&root, "history_media/nested/c", 4);
        let profile = "webview_data/common/EBWebView/Default";
        put(&root, &format!("{profile}/Cache/a"), 20);
        put(&root, &format!("{profile}/Cache/Cache_Data/b"), 11);
        put(&root, &format!("{profile}/Cache/Cache_Data/c"), 21);
        put(&root, &format!("{profile}/CacheStorage/not-http"), 30);
        put(&root, "webview_data/other/EBWebView/Default/Cache/a", 2);
        put(&root, "cursor-anim-cache/slot_2_hash.bin", 80);
        put(&root, "cursor-anim-cache/sub/slot_2_hash.bin", 90);
        let usage = measure(&root, ENTRY_LIMIT);
        assert!(!usage.incomplete);
        assert_eq!(usage.bytes(Group::Library), 40);
        assert_eq!(usage.bytes(Group::Other), 3);
        assert_eq!(usage.bytes(Group::Browser), 84);
        assert_eq!(usage.disk_cache, 52);
        assert_eq!(usage.profiles.len(), 1);
        assert_eq!(usage.bytes(Group::RecorderCache), 170);
        assert_eq!(usage.recorder_candidates, 80);
        assert_eq!(usage.total(), 297);
    }

    #[test]
    fn scan_is_bounded_and_does_not_follow_links() {
        let temp = TestTempDir::new("storage-links");
        let root = temp.join("profile");
        put(&root, "logs/a", 8);
        put(&root, "logs/b", 6);
        assert!(measure(&root, 1).incomplete);
        put(&temp, "external/recording.mp4", 50);
        if std::os::windows::fs::symlink_dir(temp.join("external"), root.join("recordings")).is_ok()
        {
            let usage = measure(&root, ENTRY_LIMIT);
            assert_eq!(usage.total(), 14);
            assert!(!usage.recordings_folder && usage.incomplete);
        }
    }
}
