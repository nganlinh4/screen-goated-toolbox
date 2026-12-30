//! Replays `parity-fixtures/history-ui/media-namespace-races.json` through the
//! Windows removal gate and the History open resolver.

use super::*;
use std::fs;
use std::sync::mpsc;

/// Cases whose mechanism exists only on Android: retirement slots, the
/// History FileProvider descriptor/grant, and open-proof preparation.
const ANDROID_ONLY: &[&str] = &[
    "replacement_before_retirement_move",
    "identical_replacement_before_retirement_move",
    "replacement_name_reoccupied_before_restore",
    "descriptor_replaced_before_verification",
    "snapshot_changes_before_handoff",
    "snapshot_changes_during_handoff",
    "item_metadata_changes_after_grant",
    "legacy_open_proof",
    "changed_media_before_prepare",
];

struct MediaDir(PathBuf);

impl MediaDir {
    fn new() -> Self {
        let id = MEDIA_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let path = crate::paths::test_scratch_dir().join(format!(
            "sgt-history-namespace-race-{}-{id}",
            std::process::id()
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    /// Writes owned media through the production writer and returns its proof.
    fn owned(&self) -> (String, MediaProof) {
        let mut media = write_bytes(&self.0, "text", "txt", b"owned").unwrap();
        let proof = media.proof.clone().expect("file identity");
        media.committed = true;
        (media.filename.clone(), proof)
    }

    /// Moves the observed object aside and installs a new object at its name.
    fn replace(&self, filename: &str, bytes: &[u8]) {
        let path = self.0.join(filename);
        fs::rename(&path, self.0.join("original.txt")).unwrap();
        fs::write(path, bytes).unwrap();
    }
}

impl Drop for MediaDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn replacement_bytes(case: &serde_json::Value) -> &'static [u8] {
    match case["replacement"].as_str().unwrap() {
        "owned" => b"owned",
        "foreign" => b"foreign",
        other => panic!("unknown replacement {other}"),
    }
}

fn removal(case: &serde_json::Value) -> &'static str {
    let media = MediaDir::new();
    let (filename, proof) = media.owned();
    let replacement = replacement_bytes(case);
    media.replace(&filename, replacement);
    remove_unreferenced(
        &media.0,
        &HistoryCache::new(Vec::new()),
        &[MediaRef {
            filename: filename.clone(),
            item_type: HistoryType::Text,
            proof: Some(proof),
        }],
    );
    let kept = fs::read(media.0.join(&filename)).ok();
    let original = fs::read(media.0.join("original.txt")).unwrap();
    if kept.as_deref() == Some(replacement) && original == b"owned" {
        "preserved"
    } else {
        "deleted"
    }
}

fn open(case: &serde_json::Value) -> &'static str {
    let media = MediaDir::new();
    let (filename, proof) = media.owned();
    let item = HistoryItem {
        id: 7,
        timestamp: String::new(),
        item_type: HistoryType::Text,
        text: "current".into(),
        media_path: filename.clone(),
        media_proof: Some(proof),
    };
    let mut items = vec![item.clone()];
    let mut requested = item.clone();
    let mut failed = false;
    match (case["item_state"].as_str(), case["replacement"].as_str()) {
        (Some("stale"), None) => requested.text = "stale".into(),
        (Some("duplicate_id"), None) => items.push(HistoryItem {
            text: "duplicate".into(),
            ..item.clone()
        }),
        (Some("unavailable"), None) => failed = true,
        (None, Some(_)) => media.replace(&filename, replacement_bytes(case)),
        other => panic!("unknown open scenario {other:?}"),
    }
    let (tx, _rx) = mpsc::channel();
    let history = super::super::HistoryManager {
        tx,
        items: Arc::new(HistoryCache::new(items)),
        persistence_failed: Arc::new(AtomicBool::new(failed)),
        load_failed: failed,
        submission: std::sync::Mutex::new(()),
        clear_epoch: Arc::new(AtomicU64::new(0)),
    };
    match history.media_open_for(&media.0, &requested) {
        Some(open) => match open.verify() {
            Ok(_) => "opened",
            Err(_) => "not_opened",
        },
        None => "rejected",
    }
}

#[test]
fn shared_media_namespace_race_cases_match_windows() {
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../parity-fixtures/history-ui/media-namespace-races.json"
    ))
    .unwrap();
    assert_eq!(fixture["schema_version"], 1);
    let cases = fixture["cases"].as_array().unwrap();
    let names: Vec<&str> = cases.iter().map(|c| c["name"].as_str().unwrap()).collect();
    for listed in ANDROID_ONLY {
        assert!(names.contains(listed), "stale exemption {listed}");
    }
    for case in cases {
        let name = case["name"].as_str().unwrap();
        if ANDROID_ONLY.contains(&name) {
            continue;
        }
        let observed = match case["action"].as_str().unwrap() {
            "remove" => removal(case),
            "open" => open(case),
            other => panic!("{name}: action {other} has no Windows scenario"),
        };
        let expected = case
            .get("expected_replacement")
            .or_else(|| case.get("expected"))
            .and_then(serde_json::Value::as_str)
            .unwrap();
        assert_eq!(observed, expected, "{name}");
    }
}

/// The opened object is the checked one: once verified, the media can be read
/// but not rewritten, renamed or replaced until the launch has finished.
#[test]
fn verified_media_is_held_against_replacement_until_launch() {
    let media = MediaDir::new();
    let (filename, proof) = media.owned();
    let path = media.0.join(&filename);
    let verified = super::super::MediaOpen {
        path: path.clone(),
        proof: Some(proof),
    }
    .verify()
    .expect("unchanged media verifies");
    assert_eq!(fs::read(&path).unwrap(), b"owned");
    assert!(fs::write(&path, b"foreign").is_err());
    assert!(fs::rename(&path, media.0.join("moved.txt")).is_err());
    drop(verified);
    fs::rename(&path, media.0.join("moved.txt")).unwrap();
}
