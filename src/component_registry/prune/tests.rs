use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use super::{Pass, backlog_version, intents, prune_pass};
use crate::component_registry::{self, ComponentReceipt, OwnedComponentFile};

fn receipt(id: &str, version: &str, files: &[(&str, &[u8])]) -> ComponentReceipt {
    ComponentReceipt {
        schema_version: 1,
        id: id.to_string(),
        version: version.to_string(),
        architecture: "x64".to_string(),
        dependencies: Vec::new(),
        files: files
            .iter()
            .map(|(path, bytes)| OwnedComponentFile {
                path: (*path).into(),
                size_bytes: bytes.len() as u64,
                sha256: crate::crypto::sha256_hex(bytes),
            })
            .collect(),
    }
}

fn write_tree(root: &Path, id: &str, version: &str, files: &[(&str, &[u8])]) {
    for (path, bytes) in files {
        std::fs::write(root.join(path), bytes).unwrap();
    }
    component_registry::write_receipt(root, &receipt(id, version, files)).unwrap();
}

/// An installed version whose receipt was written `age` ago.
fn install(id: &str, version: &str, files: &[(&str, &[u8])], age: Duration) -> PathBuf {
    let root = component_registry::ensure_version_root(id, version).unwrap();
    write_tree(&root, id, version, files);
    std::fs::OpenOptions::new()
        .write(true)
        .open(root.join("receipt.json"))
        .unwrap()
        .set_modified(SystemTime::now() - age)
        .unwrap();
    root
}

fn minutes(count: u64) -> Duration {
    Duration::from_secs(count * 60)
}

fn wait_until(what: &str, done: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !done() {
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

const OWNED: [(&str, &[u8]); 1] = [("component.bin", b"owned")];

#[test]
fn publish_prunes_superseded_versions_once_unused_keeping_one_for_rollback() {
    let id = "test-prune-after-publish";
    let (oldest, older, previous) = {
        let _mutation = component_registry::acquire_mutation_guard().unwrap();
        // An earlier run in the same profile left its 4.0.0, and replacing a version
        // takes another path that ends the lease.
        let _ = std::fs::remove_dir_all(component_registry::components_root().join(id));
        (
            install(id, "1.0.0", &OWNED, minutes(30)),
            install(id, "2.0.0", &OWNED, minutes(20)),
            install(id, "3.0.0", &OWNED, minutes(10)),
        )
    };
    let stage =
        crate::paths::test_scratch_dir().join(format!("sgt-prune-stage-{}", std::process::id()));
    std::fs::create_dir_all(&stage).unwrap();
    write_tree(&stage, id, "4.0.0", &OWNED);
    let files = receipt(id, "4.0.0", &OWNED).files;

    let mut lease = component_registry::acquire(id).unwrap();
    component_registry::publication::publish_verified(id, "4.0.0", &files, &stage, &mut lease)
        .unwrap();
    // The publisher still holds its lease, so nothing is pruned yet.
    std::thread::sleep(Duration::from_millis(300));
    assert!(oldest.exists() && older.exists());
    drop(lease);

    wait_until("superseded versions were not pruned", || {
        !oldest.exists() && !older.exists() && intents::get(id).unwrap().is_none()
    });
    let current = previous.with_file_name("4.0.0");
    for kept in [&previous, &current] {
        assert_eq!(std::fs::read(kept.join("component.bin")).unwrap(), b"owned");
    }
    assert!(!stage.exists());
}

#[test]
fn leased_component_keeps_every_version_until_its_use_ends() {
    let _mutation = component_registry::acquire_mutation_guard().unwrap();
    let id = "test-prune-leased";
    let oldest = install(id, "1.0.0", &OWNED, minutes(30));
    let previous = install(id, "2.0.0", &OWNED, minutes(20));
    let current = install(id, "3.0.0", &OWNED, minutes(10));
    intents::record(id, "3.0.0").unwrap();

    let lease = component_registry::acquire(id).unwrap();
    assert_eq!(prune_pass(id).unwrap(), Pass::Busy);
    assert!(oldest.join("component.bin").exists());
    assert_eq!(intents::get(id).unwrap().as_deref(), Some("3.0.0"));
    drop(lease);

    assert_eq!(prune_pass(id).unwrap(), Pass::Done);
    assert!(!oldest.exists());
    assert!(previous.join("component.bin").exists() && current.join("component.bin").exists());
    assert_eq!(intents::get(id).unwrap(), None);
}

#[test]
fn modified_or_unverifiable_old_versions_are_preserved() {
    let _mutation = component_registry::acquire_mutation_guard().unwrap();
    let id = "test-prune-preserved";
    let corrupt = component_registry::ensure_version_root(id, "0.1.0").unwrap();
    std::fs::write(corrupt.join("receipt.json"), b"not json").unwrap();
    std::fs::write(corrupt.join("component.bin"), b"owned").unwrap();
    let foreign = install(id, "0.2.0", &OWNED, minutes(50));
    write_tree(&foreign, "test-prune-other", "0.2.0", &OWNED);
    let receiptless = component_registry::ensure_version_root(id, "0.3.0").unwrap();
    let modified = install(id, "1.0.0", &OWNED, minutes(30));
    std::fs::write(modified.join("component.bin"), b"mine!").unwrap();
    std::fs::write(modified.join("notes.txt"), b"user").unwrap();
    let previous = install(id, "2.0.0", &OWNED, minutes(20));
    let current = install(id, "3.0.0", &OWNED, minutes(10));
    intents::record(id, "3.0.0").unwrap();

    assert_eq!(prune_pass(id).unwrap(), Pass::Done);
    assert_eq!(
        std::fs::read(corrupt.join("component.bin")).unwrap(),
        b"owned"
    );
    assert_eq!(
        std::fs::read(foreign.join("component.bin")).unwrap(),
        b"owned"
    );
    assert!(receiptless.is_dir());
    // Pruning deletes only recorded, unchanged files, like removal.
    assert_eq!(
        std::fs::read(modified.join("component.bin")).unwrap(),
        b"mine!"
    );
    assert_eq!(std::fs::read(modified.join("notes.txt")).unwrap(), b"user");
    assert!(modified.join("receipt.json").exists());
    for kept in [&previous, &current] {
        assert!(kept.join("component.bin").exists());
    }
    assert_eq!(intents::get(id).unwrap(), None);
    std::fs::remove_dir_all(current.parent().unwrap()).unwrap();
}

#[test]
fn interrupted_prune_resumes_from_its_record() {
    use std::os::windows::fs::OpenOptionsExt as _;
    use windows::Win32::Storage::FileSystem::FILE_SHARE_READ;

    let id = "test-prune-resume";
    let files: [(&str, &[u8]); 2] = [("a.bin", b"first"), ("b.bin", b"second")];
    let (oldest, previous, current) = {
        let _mutation = component_registry::acquire_mutation_guard().unwrap();
        let roots = (
            install(id, "1.0.0", &files, minutes(30)),
            install(id, "2.0.0", &files, minutes(20)),
            install(id, "3.0.0", &files, minutes(10)),
        );
        intents::record(id, "3.0.0").unwrap();
        roots
    };
    // A reader without delete sharing stops the pass after its first file.
    let holder = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ.0)
        .open(oldest.join("b.bin"))
        .unwrap();
    let error = prune_pass(id).unwrap_err();
    assert!(super::removal::is_transient(&error), "{error:#}");
    assert!(!oldest.join("a.bin").exists());
    assert!(oldest.join("receipt.json").exists());
    assert_eq!(intents::get(id).unwrap().as_deref(), Some("3.0.0"));
    drop(holder);

    // A restart finds the record and finishes the prune.
    super::resume_recorded();
    wait_until("the interrupted prune did not resume", || {
        !oldest.exists() && intents::get(id).unwrap().is_none()
    });
    for kept in [&previous, &current] {
        assert!(kept.join("a.bin").exists() && kept.join("b.bin").exists());
    }
}

#[test]
fn pending_removal_takes_over_and_unverified_current_prunes_nothing() {
    let _mutation = component_registry::acquire_mutation_guard().unwrap();
    let id = "test-prune-pending";
    let versions = [
        install(id, "1.0.0", &OWNED, minutes(30)),
        install(id, "2.0.0", &OWNED, minutes(20)),
        install(id, "3.0.0", &OWNED, minutes(10)),
    ];
    component_registry::pending::record(id).unwrap();
    intents::record(id, "3.0.0").unwrap();
    assert_eq!(prune_pass(id).unwrap(), Pass::Done);
    assert_eq!(intents::get(id).unwrap(), None);
    component_registry::pending::clear(id).unwrap();
    assert!(
        versions
            .iter()
            .all(|root| root.join("component.bin").exists())
    );

    // A published version that is not on disk proves nothing.
    intents::record(id, "4.0.0").unwrap();
    assert_eq!(prune_pass(id).unwrap(), Pass::Done);
    assert!(
        versions
            .iter()
            .all(|root| root.join("component.bin").exists())
    );
    assert_eq!(intents::get(id).unwrap(), None);
    std::fs::remove_dir_all(versions[0].parent().unwrap()).unwrap();
}

#[test]
fn a_backlog_from_before_pruning_is_recorded_against_the_newest_version() {
    let id = "test-prune-backlog";
    let component_root = {
        let _mutation = component_registry::acquire_mutation_guard().unwrap();
        install(id, "1.0.0", &OWNED, minutes(30));
        install(id, "2.0.0", &OWNED, minutes(20))
            .parent()
            .unwrap()
            .to_path_buf()
    };
    // A current version and its rollback target are not a backlog.
    assert_eq!(backlog_version(id, &component_root), None);
    {
        let _mutation = component_registry::acquire_mutation_guard().unwrap();
        install(id, "3.0.0", &OWNED, minutes(10));
    }
    assert_eq!(
        backlog_version(id, &component_root).as_deref(),
        Some("3.0.0")
    );
    // A folder whose receipt names another version never becomes current.
    {
        let _mutation = component_registry::acquire_mutation_guard().unwrap();
        let stray = component_registry::ensure_version_root(id, "9.0.0").unwrap();
        write_tree(&stray, id, "4.0.0", &OWNED);
    }
    assert_eq!(
        backlog_version(id, &component_root).as_deref(),
        Some("3.0.0")
    );
    std::fs::remove_dir_all(&component_root).unwrap();
}
