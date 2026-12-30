//! Replays `parity-fixtures/history-ui/legacy-media.json` through the Windows
//! persistence worker: removal of media saved before proofs, the gates that
//! refuse non-regular or non-leaf targets, and the startup orphan sweep.

use super::super::media_names::legacy_media_name;
use super::*;
use serde_json::Value;
use std::fs;
use std::os::windows::fs::MetadataExt;
use std::sync::mpsc;

const ERROR_PRIVILEGE_NOT_HELD: i32 = 1314;
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;

struct Root {
    root: PathBuf,
    media: PathBuf,
    db: PathBuf,
    link_target: PathBuf,
}

impl Root {
    fn new() -> Self {
        let root = crate::paths::test_scratch_dir().join(format!(
            "sgt-history-legacy-{}-{}",
            std::process::id(),
            MEDIA_SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        let media = root.join("media");
        fs::create_dir_all(&media).unwrap();
        Self {
            db: root.join("history.json"),
            link_target: root.join("link-target"),
            media,
            root,
        }
    }

    fn create(&self, name: &str, entry: &str) {
        let path = self.media.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        match entry {
            "file" => fs::write(path, b"legacy").unwrap(),
            "directory" => fs::create_dir(path).unwrap(),
            "link" => self.link(&path),
            "missing" => {}
            other => panic!("unknown entry {other}"),
        }
    }

    /// A file symbolic link when the host may create one, otherwise a
    /// directory junction. Both are reparse points whose target lies outside.
    fn link(&self, path: &Path) {
        fs::create_dir(&self.link_target).unwrap();
        let target = self.link_target.join("target.txt");
        fs::write(&target, b"outside").unwrap();
        match std::os::windows::fs::symlink_file(&target, path) {
            Ok(()) => {}
            Err(error) if error.raw_os_error() == Some(ERROR_PRIVILEGE_NOT_HELD) => {
                let junction = std::process::Command::new("cmd")
                    .args(["/C", "mklink", "/J"])
                    .arg(path)
                    .arg(&self.link_target)
                    .output()
                    .unwrap();
                assert!(junction.status.success(), "{junction:?}");
            }
            Err(error) => panic!("{error}"),
        }
        let attributes = fs::symlink_metadata(path).unwrap().file_attributes();
        assert_ne!(attributes & FILE_ATTRIBUTE_REPARSE_POINT, 0);
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn stored(value: &Value) -> HistoryItem {
    HistoryItem {
        id: value["id"].as_i64().unwrap(),
        timestamp: String::new(),
        item_type: match value["itemType"].as_str().unwrap() {
            "IMAGE" => HistoryType::Image,
            "AUDIO" => HistoryType::Audio,
            "TEXT" => HistoryType::Text,
            other => panic!("unknown item type {other}"),
        },
        text: value["text"].as_str().unwrap().into(),
        media_path: value["mediaPath"].as_str().unwrap().into(),
        media_proof: None,
    }
}

fn strings(value: &Value) -> Vec<&str> {
    value.as_array().map_or_else(Vec::new, |values| {
        values.iter().map(|value| value.as_str().unwrap()).collect()
    })
}

/// Starts a worker over `cache` (startup retention, then the sweep), processes
/// `action`, and reports whether persistence failed.
fn run(
    root: &Root,
    cache: &Arc<HistoryCache>,
    action: Option<HistoryAction>,
    persists: bool,
) -> bool {
    let (tx, rx) = mpsc::channel();
    if let Some(action) = action {
        tx.send(action).unwrap();
    }
    drop(tx);
    let failed = Arc::new(AtomicBool::new(false));
    process_queue_with(
        rx,
        cache.clone(),
        10,
        Arc::new(AtomicU64::new(0)),
        &root.media,
        failed.clone(),
        |items| persists && save_db_at(&root.db, items),
    );
    failed.load(Ordering::Acquire)
}

fn operation(cache: &HistoryCache, operation: &Value) -> HistoryAction {
    match operation["type"].as_str().unwrap() {
        "delete" => HistoryAction::Delete {
            item: cache
                .snapshot()
                .iter()
                .find(|item| item.id == operation["id"].as_i64().unwrap())
                .unwrap()
                .clone(),
        },
        "clear_all" => HistoryAction::ClearAll(None),
        other => panic!("unknown operation {other}"),
    }
}

fn start(root: &Root, case: &Value, stored: Vec<HistoryItem>) {
    let name = case["name"].as_str().unwrap();
    match case["startup"].as_str() {
        None => {
            assert!(save_db_at(&root.db, &stored));
            let cache = Arc::new(HistoryCache::new(
                super::super::load_items(&root.db).unwrap(),
            ));
            assert!(!run(root, &cache, None, true), "{name}");
            if let Some(value) = case.get("operation") {
                let action = operation(&cache, value);
                assert!(!run(root, &cache, Some(action), true), "{name}");
            }
        }
        Some("load_failed") => {
            fs::write(&root.db, b"{").unwrap();
            let history = super::super::HistoryManager::new_with_paths(
                50,
                root.db.clone(),
                root.media.clone(),
            );
            assert!(
                history.load_failed() && history.persistence_failed(),
                "{name}"
            );
        }
        Some("retention_commit_failed") => {
            let over_limit = (0..11)
                .map(|id| HistoryItem {
                    id,
                    timestamp: String::new(),
                    item_type: HistoryType::Text,
                    text: id.to_string(),
                    media_path: String::new(),
                    media_proof: None,
                })
                .collect();
            assert!(
                run(root, &Arc::new(HistoryCache::new(over_limit)), None, false),
                "{name}"
            );
        }
        Some(other) => panic!("{name}: unknown startup {other}"),
    }
}

#[test]
fn shared_legacy_media_cases_match_windows() {
    let fixture: Value = serde_json::from_str(include_str!(
        "../../parity-fixtures/history-ui/legacy-media.json"
    ))
    .unwrap();
    assert_eq!(fixture["schema_version"], 1);
    for case in fixture["cases"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let root = Root::new();
        let values = case["stored"].as_array().cloned().unwrap_or_default();
        let items: Vec<_> = values.iter().map(stored).collect();
        for (item, value) in items.iter().zip(&values) {
            root.create(&item.media_path, value["entry"].as_str().unwrap_or("file"));
        }
        for file in strings(&case["files"]) {
            root.create(file, "file");
        }
        for directory in strings(&case["directories"]) {
            root.create(directory, "directory");
        }
        start(&root, case, items);
        for path in strings(&case["expected_deleted"]) {
            let remaining = fs::symlink_metadata(root.media.join(path));
            assert!(remaining.is_err(), "{name}: {path} remains");
        }
        for path in strings(&case["expected_retained"]) {
            let remaining = fs::symlink_metadata(root.media.join(path));
            assert!(remaining.is_ok(), "{name}: {path} was deleted");
        }
        if root.link_target.exists() {
            let target = fs::read(root.link_target.join("target.txt")).unwrap();
            assert_eq!(target, b"outside", "{name}");
        }
    }
}

/// Current writers never produce a legacy name, so neither an in-flight
/// creation nor a committed file the snapshot no longer names is swept.
#[test]
fn current_writer_media_is_never_swept() {
    let root = Root::new();
    let held: Vec<_> = [("img", "png"), ("audio", "wav"), ("text", "txt")]
        .into_iter()
        .map(|(prefix, extension)| PendingMedia::create(&root.media, prefix, extension).unwrap())
        .collect();
    let mut kept = write_bytes(&root.media, "text", "txt", b"unreferenced").unwrap();
    kept.committed = true;
    let kept_path = root.media.join(&kept.filename);
    drop(kept);
    sweep_legacy_orphans(&root.media, &HistoryCache::new(Vec::new()));
    for media in &held {
        assert!(!legacy_media_name(&media.filename), "{}", media.filename);
        assert!(root.media.join(&media.filename).exists());
    }
    assert!(kept_path.exists());
}
