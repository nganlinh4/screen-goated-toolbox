use super::*;
use crate::paths::TestTempDir;

fn library(count: usize) -> (TestTempDir, PathBuf, ResultHistoryStore) {
    let root = TestTempDir::new("creation-history-batch");
    let index = root.join("history.json");
    let mut store = ResultHistoryStore::default();
    for i in 0..count {
        let name = format!("output-{i}.svg");
        let path = root.join(&name);
        std::fs::write(&path, format!("sample-{i}")).unwrap();
        let output_path = path.to_str().unwrap().to_owned();
        let artifact = inspect_delivery_artifact(&output_path).unwrap();
        store.entries.push(ResultHistoryEntry {
            tool: "svg".into(),
            id: i.to_string(),
            output_path,
            output_name: name,
            source_path: String::new(),
            artifact_size_bytes: artifact.size_bytes,
            artifact_sha256: artifact.sha256,
            created_at_ms: i as u64,
            managed_artifact: false,
            companion_origin_path: None,
            metadata: Value::Null,
        });
        store.delivery_identities.push(HistoryDeliveryIdentity {
            tool: "svg".into(),
            dispatch_id: format!("dispatch-{i}"),
            entry_id: i.to_string(),
            artifact_file_identity: artifact.file_identity,
        });
    }
    save_store(&index, &store).unwrap();
    (root, index, store)
}

#[test]
fn clear_checks_every_entry_before_removing_the_first_file() {
    let fixture: Value = serde_json::from_str(include_str!(
        "../../../../parity-fixtures/creation/destination-availability.json"
    ))
    .unwrap();
    for case in fixture["historyClearCases"].as_array().unwrap() {
        let (root, index, mut store) = library(2);
        let last = root.join("output-1.svg");
        match case["lastFile"].as_str().unwrap() {
            "changed" => std::fs::write(&last, b"modified").unwrap(),
            "noProof" => {
                store.delivery_identities.pop();
                save_store(&index, &store).unwrap();
            }
            "unchanged" => {}
            other => panic!("Unknown history case: {other}"),
        }
        let before = std::fs::read(&index).unwrap();
        let result = delete_all_at(&index, "svg");
        assert_eq!(case["accepted"], result.is_ok(), "{case}");
        if result.is_err() {
            assert_eq!(std::fs::read(index).unwrap(), before);
        }
        assert_eq!(case["keepFirst"], root.join("output-0.svg").exists());
        assert_eq!(case["keepLast"], last.exists());
    }
}

#[test]
fn missing_unrelated_file_does_not_block_an_independent_removal() {
    let (root, index, _) = library(3);
    std::fs::remove_file(root.join("output-2.svg")).unwrap();
    delete_at(&index, "svg", "0").unwrap();
    assert!(!root.join("output-0.svg").exists());
    assert!(root.join("output-1.svg").exists());
}

#[test]
fn offline_result_location_cannot_be_treated_as_an_absent_file() {
    let (root, index, mut store) = library(2);
    store.entries[1].output_path = root
        .join("unavailable")
        .join("output-1.svg")
        .to_str()
        .unwrap()
        .to_owned();
    save_store(&index, &store).unwrap();
    assert!(delete_at(&index, "svg", "0").is_err());
    assert!(root.join("output-0.svg").exists());
    assert_eq!(load_store(&index).unwrap().entries.len(), 2);
}

#[test]
fn interrupted_batch_resumes_without_removing_replacements() {
    let (root, index, mut store) = library(3);
    let selection = batch::prepare(
        &mut store,
        "svg",
        None,
        &protected::ProtectedPaths::default(),
    )
    .unwrap();
    save_store(&index, &store).unwrap();
    for i in 0..3 {
        assert!(root.join(format!("output-{i}.svg")).exists());
    }
    std::fs::remove_file(root.join("output-0.svg")).unwrap();
    let replacement = root.join("output-1.svg");
    std::fs::write(&replacement, b"replacement").unwrap();
    let mut reloaded = load_store(&index).unwrap();
    assert!(reconcile_pending_deletes(&mut reloaded));
    assert!(reloaded.pending_deletes.is_empty());
    assert_eq!(reloaded.entries.len(), 1);
    assert_eq!(reloaded.entries[0].id, "1");
    assert_eq!(reloaded.delivery_identities.len(), 1);
    let mut forgotten = Vec::new();
    let result = selection
        .outcome(&reloaded, "svg")
        .notify(|path| forgotten.push(PathBuf::from(path)));
    assert!(result.is_err());
    assert_eq!(
        forgotten,
        [root.join("output-0.svg"), root.join("output-2.svg")]
    );
    assert_eq!(std::fs::read(replacement).unwrap(), b"replacement");
    assert!(!root.join("output-2.svg").exists());
}

#[test]
fn single_and_bulk_removal_notify_only_the_accepted_paths() {
    let (root, index, _) = library(3);
    let mut completed = Vec::new();
    let protection = protected::ProtectedPaths::default();
    let single = delete_at_protected(&index, "svg", Some("1"), &protection).unwrap();
    assert_eq!(
        single
            .notify(|path| completed.push(PathBuf::from(path)))
            .unwrap(),
        1
    );
    assert_eq!(completed, [root.join("output-1.svg")]);
    let all = delete_at_protected(&index, "svg", None, &protection).unwrap();
    assert_eq!(
        all.notify(|path| completed.push(PathBuf::from(path)))
            .unwrap(),
        2
    );
    assert_eq!(
        completed,
        [
            root.join("output-1.svg"),
            root.join("output-0.svg"),
            root.join("output-2.svg"),
        ]
    );
}

#[test]
fn a_shared_link_outside_the_batch_protects_the_original() {
    let (root, index, mut store) = library(2);
    let alias = root.join("alias.svg");
    std::fs::hard_link(root.join("output-1.svg"), &alias).unwrap();
    let mut other = store.entries[1].clone();
    other.tool = "image".to_owned();
    other.id = "retained".to_owned();
    other.output_path = alias.to_str().unwrap().to_owned();
    store.entries.push(other);
    save_store(&index, &store).unwrap();
    assert!(delete_all_at(&index, "svg").is_err());
    assert_eq!(load_store(&index).unwrap().entries.len(), 3);
    assert!(root.join("output-1.svg").exists());
    assert!(alias.exists());
}

#[test]
fn legacy_results_without_ownership_proof_only_lose_their_entries() {
    let (root, index, mut store) = library(3);
    store.delivery_identities.remove(1);
    save_store(&index, &store).unwrap();
    assert_eq!(delete_all_at(&index, "svg").unwrap(), 3);
    let store = load_store(&index).unwrap();
    assert!(store.entries.is_empty() && store.pending_deletes.is_empty());
    assert!(store.delivery_identities.is_empty());
    assert!(root.join("output-1.svg").exists());
    assert!(!root.join("output-0.svg").exists());
    assert!(!root.join("output-2.svg").exists());
}

#[test]
#[ignore = "paired local timings with fresh result files and durable index writes"]
fn measure_batch_clear() {
    for trial in 0..5 {
        // Alternate order so cold file system access is shared between the paths.
        for together in [trial % 2 == 0, trial % 2 != 0] {
            let (_root, index, original) = library(DEFAULT_RESULTS_PER_TOOL);
            let start = std::time::Instant::now();
            if together {
                assert_eq!(
                    delete_all_at(&index, "svg").unwrap(),
                    original.entries.len()
                );
            } else {
                for entry in &original.entries {
                    delete_at(&index, "svg", &entry.id).unwrap();
                }
            }
            let elapsed = start.elapsed();
            let method = if together { "batch" } else { "separate" };
            println!(
                "Clear {DEFAULT_RESULTS_PER_TOOL} results {method} {} us",
                elapsed.as_micros()
            );
            let after = load_store(&index).unwrap();
            assert!(after.entries.is_empty() && after.pending_deletes.is_empty());
            assert!(
                original
                    .entries
                    .iter()
                    .all(|entry| !Path::new(&entry.output_path).exists())
            );
        }
    }
}
