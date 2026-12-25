//! A pending removal always ends in a state the user can act on: removed,
//! required by a named dependent, or files kept at a reported path.

use sha2::{Digest as _, Sha256};

use super::{RemovalOutcome, request_remove, resume_pending};
use crate::component_registry::{self, ComponentReceipt, OwnedComponentFile};

/// Resuming works through every pending removal, so it must not meet the one
/// that another test keeps from finishing on purpose.
fn pending_list_alone() -> std::sync::MutexGuard<'static, ()> {
    static PENDING_LIST: std::sync::Mutex<()> = std::sync::Mutex::new(());
    PENDING_LIST
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn install(id: &str, version: &str, dependencies: &[&str]) -> std::path::PathBuf {
    let root = component_registry::ensure_version_root(id, version).unwrap();
    std::fs::write(root.join("component.bin"), b"owned").unwrap();
    component_registry::write_receipt(
        &root,
        &ComponentReceipt {
            schema_version: 1,
            id: id.to_string(),
            version: version.to_string(),
            architecture: "x64".to_string(),
            dependencies: dependencies.iter().map(|id| (*id).to_string()).collect(),
            files: vec![OwnedComponentFile {
                path: "component.bin".into(),
                size_bytes: 5,
                sha256: format!("{:x}", Sha256::digest(b"owned")),
            }],
        },
    )
    .unwrap();
    root
}

fn is_pending(id: &str) -> bool {
    component_registry::pending::list()
        .unwrap()
        .contains(&id.to_string())
}

#[test]
fn leased_runtime_with_an_installed_dependent_is_not_left_pending() {
    let _mutation = component_registry::acquire_mutation_guard().unwrap();
    let runtime = "test-terminal-leased-runtime";
    let worker = "test-terminal-leased-worker";
    install(runtime, "1.0.0", &[]);
    install(worker, "1.0.0", &[runtime]);
    let lease = component_registry::acquire(runtime).unwrap();

    assert_eq!(
        request_remove(runtime).unwrap(),
        RemovalOutcome::RequiredBy(vec![worker.to_string()])
    );
    assert!(!is_pending(runtime));
    assert!(!component_registry::lease::pending(runtime));
    drop(lease);
    drop(component_registry::acquire(runtime).unwrap());

    assert_eq!(request_remove(worker).unwrap(), RemovalOutcome::Removed);
    assert_eq!(request_remove(runtime).unwrap(), RemovalOutcome::Removed);
}

#[test]
fn persisted_removal_blocked_by_a_kept_dependent_is_released_on_restart() {
    let _alone = pending_list_alone();
    let _mutation = component_registry::acquire_mutation_guard().unwrap();
    let runtime = "test-terminal-restart-runtime";
    let worker = "test-terminal-restart-worker";
    let runtime_root = install(runtime, "1.0.0", &[]);
    install(worker, "1.0.0", &[runtime]);
    // State an earlier build could persist: the runtime pending behind a
    // dependent that is not itself being removed.
    component_registry::pending::record(runtime).unwrap();

    let outcomes = resume_pending().unwrap();
    assert!(outcomes.contains(&(
        runtime.to_string(),
        RemovalOutcome::RequiredBy(vec![worker.to_string()])
    )));
    assert!(!is_pending(runtime));
    assert!(runtime_root.exists());
    drop(component_registry::acquire(runtime).unwrap());

    assert_eq!(request_remove(worker).unwrap(), RemovalOutcome::Removed);
    assert_eq!(request_remove(runtime).unwrap(), RemovalOutcome::Removed);
}

#[test]
fn version_folder_that_outlived_its_receipt_is_removed() {
    let _alone = pending_list_alone();
    let _mutation = component_registry::acquire_mutation_guard().unwrap();
    let id = "test-terminal-receiptless";
    let root = component_registry::ensure_version_root(id, "1.0.0").unwrap();
    component_registry::pending::record(id).unwrap();

    let outcomes = resume_pending().unwrap();
    assert!(outcomes.contains(&(id.to_string(), RemovalOutcome::Removed)));
    assert!(!root.exists());
    assert!(!is_pending(id));
    drop(component_registry::acquire(id).unwrap());
}

#[test]
fn unreadable_or_mismatched_receipts_keep_files_and_release_the_component() {
    let _mutation = component_registry::acquire_mutation_guard().unwrap();
    let id = "test-terminal-unreadable";
    let corrupt = component_registry::ensure_version_root(id, "1.0.0").unwrap();
    std::fs::write(corrupt.join("receipt.json"), b"not json").unwrap();
    std::fs::write(corrupt.join("component.bin"), b"owned").unwrap();
    let mismatched = install(id, "2.0.0", &[]);
    std::fs::rename(&mismatched, corrupt.with_file_name("3.0.0")).unwrap();
    let mismatched = corrupt.with_file_name("3.0.0");
    let receiptless = component_registry::ensure_version_root(id, "4.0.0").unwrap();
    std::fs::write(receiptless.join("user.txt"), b"user").unwrap();

    let RemovalOutcome::PreservedModified(paths) = request_remove(id).unwrap() else {
        panic!("unprovable ownership must preserve files");
    };
    for kept in [&corrupt, &mismatched, &receiptless] {
        assert!(paths.contains(kept), "{}", kept.display());
    }
    assert_eq!(
        std::fs::read(corrupt.join("component.bin")).unwrap(),
        b"owned"
    );
    assert_eq!(
        std::fs::read(mismatched.join("component.bin")).unwrap(),
        b"owned"
    );
    assert_eq!(
        std::fs::read(receiptless.join("user.txt")).unwrap(),
        b"user"
    );
    assert!(!is_pending(id));
    drop(component_registry::acquire(id).unwrap());
    std::fs::remove_dir_all(corrupt.parent().unwrap()).unwrap();
}

#[test]
fn permanent_io_failure_ends_as_not_fully_removed_instead_of_pending() {
    let _mutation = component_registry::acquire_mutation_guard().unwrap();
    let id = "test-terminal-access-denied";
    let root = install(id, "1.0.0", &[]);
    let file = root.join("component.bin");

    // A read-only file cannot be deleted (access denied) until the user acts.
    let outcome = crate::atomic_json::while_read_only(&file, || request_remove(id).unwrap());
    let RemovalOutcome::PreservedModified(paths) = &outcome else {
        panic!("a permanent failure must end the removal: {outcome:?}");
    };
    assert!(paths.contains(&root));
    assert!(!is_pending(id));
    assert!(!component_registry::lease::pending(id));
    assert_eq!(std::fs::read(&file).unwrap(), b"owned");
    let blocked = outcome.into_result(id).unwrap_err();
    assert!(matches!(
        blocked.downcast_ref(),
        Some(super::RemovalBlocked::NotRemoved { .. })
    ));

    drop(component_registry::acquire(id).unwrap());
    assert_eq!(request_remove(id).unwrap(), RemovalOutcome::Removed);
}

#[test]
fn transient_io_failure_is_retried_by_the_waiting_request() {
    use std::os::windows::fs::OpenOptionsExt as _;
    use windows::Win32::Storage::FileSystem::FILE_SHARE_READ;

    let _alone = pending_list_alone();
    let id = "test-terminal-sharing-violation";
    let root = {
        let _mutation = component_registry::acquire_mutation_guard().unwrap();
        install(id, "1.0.0", &[])
    };
    // Another reader without delete sharing makes deletion a sharing violation.
    let holder = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ.0)
        .open(root.join("component.bin"))
        .unwrap();
    let release = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(300));
        drop(holder);
    });

    let outcome = super::request_remove_and_wait(id).unwrap();
    release.join().unwrap();
    assert!(
        matches!(outcome, RemovalOutcome::Removed | RemovalOutcome::Missing),
        "{outcome:?}"
    );
    assert!(!root.exists());
    assert!(!is_pending(id));
}

#[test]
fn many_versions_are_removed_across_requests_without_leaving_pending() {
    let _mutation = component_registry::acquire_mutation_guard().unwrap();
    let id = "test-terminal-many-versions";
    let versions = (0..=super::MAX_VERSIONS_PER_REMOVAL)
        .map(|minor| install(id, &format!("1.{minor}.0"), &[]))
        .collect::<Vec<_>>();
    let component_root = versions[0].parent().unwrap().to_path_buf();

    assert_eq!(
        request_remove(id).unwrap(),
        RemovalOutcome::PreservedModified(vec![component_root.clone()])
    );
    assert!(!is_pending(id));
    assert_eq!(
        versions.iter().filter(|version| version.exists()).count(),
        1
    );
    assert_eq!(request_remove(id).unwrap(), RemovalOutcome::Removed);
    assert!(!component_root.exists());
}
