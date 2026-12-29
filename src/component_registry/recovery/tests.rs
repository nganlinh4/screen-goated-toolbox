use super::*;

#[test]
fn failed_publish_preserves_quarantine_and_cleanup_preserves_modified_bytes() {
    let _mutation = super::super::acquire_mutation_guard().unwrap();
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let id = format!("recovery-test-{unique}");
    let parent = super::super::ensure_component_parent(&id).unwrap();
    let old = parent.join("old");
    let selected = parent.join("new");
    std::fs::create_dir(&old).unwrap();
    std::fs::create_dir(&selected).unwrap();
    std::fs::write(old.join("data"), b"old").unwrap();
    std::fs::write(selected.join("data"), b"modified").unwrap();
    std::fs::write(selected.join("unknown"), b"user data").unwrap();
    std::fs::create_dir(selected.join("empty")).unwrap();
    let expected = [OwnedComponentFile {
        path: "data".into(),
        size_bytes: 8,
        sha256: format!("{:x}", Sha256::digest(b"expected")),
    }];
    super::super::write_receipt(
        &selected,
        &ComponentReceipt {
            schema_version: 1,
            id: id.clone(),
            version: "new".into(),
            architecture: "x64".into(),
            dependencies: Vec::new(),
            files: expected.to_vec(),
        },
    )
    .unwrap();
    let mut lease = super::super::acquire(&id).unwrap();
    let exclusive = super::super::lease::upgrade_to_exclusive(&mut lease).unwrap();
    let missing_stage = parent.join("missing-stage");
    assert!(
        publish_verified(&id, "new", &expected, "invalid", &missing_stage, &exclusive).is_err()
    );
    assert_eq!(std::fs::read(old.join("data")).unwrap(), b"old");
    assert!(!selected.exists());
    drop(exclusive);
    let entry = cleanup::list()
        .unwrap()
        .into_iter()
        .find(|entry| {
            entry
                .path
                .parent()
                .and_then(Path::file_name)
                .and_then(|name| name.to_str())
                == Some(id.as_str())
        })
        .unwrap();
    assert!(entry.can_clean);
    let sidecar = entry.path.with_file_name(format!(
        "{}{}",
        entry.path.file_name().unwrap().to_str().unwrap(),
        SUFFIX
    ));
    let original = std::fs::read(&sidecar).unwrap();
    let record: Record = serde_json::from_slice(&original).unwrap();
    assert!(
        record
            .files
            .iter()
            .any(|file| file.path == Path::new("empty") && file.directory)
    );
    std::fs::write(&sidecar, b"tampered").unwrap();
    assert!(cleanup::clean(&entry).is_err());
    assert_eq!(
        std::fs::read(entry.path.join("unknown")).unwrap(),
        b"user data"
    );
    // A well-formed record that was edited or never tagged proves nothing.
    let mut forged: Record = serde_json::from_slice(&original).unwrap();
    forged.reason = "edited".into();
    std::fs::write(&sidecar, serde_json::to_vec(&forged).unwrap()).unwrap();
    assert!(cleanup::purge(&entry).is_err());
    forged.reason = record.reason.clone();
    forged.authentication = None;
    std::fs::write(&sidecar, serde_json::to_vec(&forged).unwrap()).unwrap();
    assert!(cleanup::purge(&entry).is_err());
    assert!(
        !cleanup::list()
            .unwrap()
            .iter()
            .any(|listed| listed.path == entry.path && listed.can_clean)
    );
    assert_eq!(std::fs::read(entry.path.join("data")).unwrap(), b"modified");
    std::fs::write(&sidecar, &original).unwrap();
    // The proof outlives the process: a restart reloads the key from disk.
    authentication::forget_cached_key();
    assert!(
        cleanup::list()
            .unwrap()
            .iter()
            .any(|listed| listed.path == entry.path && listed.can_clean)
    );
    let outcome = cleanup::clean(&entry).unwrap();
    assert!(!outcome.preserved_paths.is_empty());
    assert_eq!(std::fs::read(entry.path.join("data")).unwrap(), b"modified");
    assert_eq!(
        std::fs::read(entry.path.join("unknown")).unwrap(),
        b"user data"
    );
    assert!(entry.path.join("empty").is_dir());

    let outcome = cleanup::purge(&entry).unwrap();
    assert!(!outcome.preserved_paths.is_empty());
    assert!(!entry.path.join("data").exists());
    assert_eq!(
        std::fs::read(entry.path.join("unknown")).unwrap(),
        b"user data"
    );
    std::fs::remove_file(entry.path.join("unknown")).unwrap();
    std::fs::remove_dir(entry.path.join("empty")).unwrap();
    std::fs::remove_dir(&entry.path).unwrap();
    std::fs::remove_file(sidecar).unwrap();
    std::fs::remove_dir(entry.path.parent().unwrap()).unwrap();
    std::fs::remove_file(old.join("data")).unwrap();
    std::fs::remove_dir(old).unwrap();
    std::fs::remove_dir(parent).unwrap();
}

/// A replaced key (one that could not be unsealed) leaves every record it
/// tagged unproven, so cleanup and Clean All keep that copy's files.
#[test]
fn record_tagged_by_a_replaced_key_is_preserved() {
    let _mutation = super::super::acquire_mutation_guard().unwrap();
    let id = format!("recovery-test-old-key-{}", std::process::id());
    let parent = recovery_root().join(&id);
    std::fs::create_dir_all(&parent).unwrap();
    let directory = "1.0.0-quarantined".to_string();
    let target = parent.join(&directory);
    std::fs::create_dir(&target).unwrap();
    std::fs::write(target.join("data"), b"recorded").unwrap();
    let mut record = Record {
        schema_version: 1,
        id: id.clone(),
        version: "1.0.0".into(),
        directory: directory.clone(),
        reason: "invalid".into(),
        files: vec![Snapshot {
            path: "data".into(),
            size_bytes: 8,
            sha256: Some(format!("{:x}", Sha256::digest(b"recorded"))),
            owned: true,
            declared: true,
            directory: false,
        }],
        authentication: None,
    };
    let sidecar = parent.join(format!("{directory}{SUFFIX}"));
    let listed = |record: &Record| {
        std::fs::write(&sidecar, serde_json::to_vec(record).unwrap()).unwrap();
        cleanup::list()
            .unwrap()
            .into_iter()
            .find(|entry| entry.path == target)
            .unwrap()
    };
    let unsigned = record.unsigned_body().unwrap();

    record.authentication = Some(authentication::tag_with(&[3; 32], &unsigned));
    let entry = listed(&record);
    assert!(!entry.can_clean);
    let outcome = cleanup::purge(&entry).unwrap();
    assert_eq!(outcome.preserved_paths, vec![target.clone()]);
    assert_eq!(std::fs::read(target.join("data")).unwrap(), b"recorded");

    // The same record under the current key is cleanable.
    record.authentication = authentication::sign(&unsigned);
    assert!(listed(&record).can_clean);
    std::fs::remove_dir_all(parent).unwrap();
}

#[test]
fn move_does_not_replace_existing_target() {
    let root = crate::paths::test_scratch_dir().join(format!(
        "sgt-move-test-{}-{}",
        std::process::id(),
        SEQUENCE.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir(&root).unwrap();
    let source = root.join("source");
    let target = root.join("target");
    std::fs::create_dir(&source).unwrap();
    std::fs::create_dir(&target).unwrap();
    std::fs::write(target.join("data"), b"existing").unwrap();
    assert!(no_replace_move(&source, &target).is_err());
    assert_eq!(std::fs::read(target.join("data")).unwrap(), b"existing");
    std::fs::remove_file(target.join("data")).unwrap();
    std::fs::remove_dir(target).unwrap();
    std::fs::remove_dir(source).unwrap();
    std::fs::remove_dir(root).unwrap();
}

#[test]
fn missing_invalid_or_mismatched_receipt_never_authorizes_inventory() {
    let root = crate::paths::test_scratch_dir().join(format!(
        "sgt-recovery-proof-{}-{}",
        std::process::id(),
        SEQUENCE.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir(&root).unwrap();
    std::fs::write(root.join("payload"), b"expected").unwrap();
    let expected = OwnedComponentFile {
        path: "payload".into(),
        size_bytes: 8,
        sha256: format!("{:x}", Sha256::digest(b"expected")),
    };
    let owned = HashMap::from([(expected.path.clone(), &expected)]);
    let receipt = ComponentReceipt {
        schema_version: 1,
        id: "different-component".into(),
        version: "1.0.0".into(),
        architecture: "x64".into(),
        dependencies: Vec::new(),
        files: vec![expected.clone()],
    };
    for body in [
        None,
        Some(b"invalid".to_vec()),
        Some(serde_json::to_vec(&receipt).unwrap()),
    ] {
        if let Some(body) = body {
            std::fs::write(root.join(RECEIPT_NAME), body).unwrap();
        }
        assert!(validated_receipt_hash(&root, "expected-component", "1.0.0", &owned).is_err());
        let mut inventory = Inventory {
            root: &root,
            owned: &owned,
            receipt_hash: None,
            files: Vec::new(),
            bytes: 0,
            count: 0,
        };
        inventory.walk(&root, 0).unwrap();
        assert!(
            inventory
                .files
                .iter()
                .all(|file| !file.owned && !file.declared)
        );
    }
    std::fs::remove_file(root.join(RECEIPT_NAME)).unwrap();
    std::fs::remove_file(root.join("payload")).unwrap();
    std::fs::remove_dir(root).unwrap();
}
