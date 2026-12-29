use super::*;
use crate::paths::TestTempDir;
use std::path::PathBuf;
use std::time::Duration;

const ID: &str = "ui-assets";
const PAYLOAD: &[u8] = b"verified bytes";

fn install(root: &Path, number: u64) -> PathBuf {
    let version = format!("{number:016x}");
    let path = root.join(&version);
    let _guard = lock_install(&path).unwrap();
    let files = ["data/a", "data/b"].into_iter().map(|name| {
        write_file(&path, Path::new(name), PAYLOAD).unwrap();
        OwnedComponentFile {
            path: name.into(),
            size_bytes: PAYLOAD.len() as u64,
            sha256: format!("{:x}", Sha256::digest(PAYLOAD)),
        }
    });
    record_verified(&path, ID, &version, files).unwrap();
    File::options()
        .write(true)
        .open(path.join(RECORD))
        .unwrap()
        .set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000 + number))
        .unwrap();
    path
}

#[test]
fn keeps_current_previous_and_unmarked_versions() {
    let root = TestTempDir::new("cache-versions");
    let unknown = root.join("ffffffffffffffff");
    fs::create_dir(&unknown).unwrap();
    fs::write(unknown.join("notes"), b"preserved").unwrap();
    let old = install(&root, 1);
    let previous = install(&root, 2);
    let current = install(&root, 3);
    assert!(!old.exists());
    assert!(previous.join("data/a").exists());
    assert!(current.join("data/b").exists());
    assert!(unknown.join("notes").exists());
    let earlier = fs::metadata(previous.join(RECORD))
        .unwrap()
        .modified()
        .unwrap();
    prune(&previous, ID, earlier).unwrap();
    assert!(current.join("data/b").exists());
}

#[test]
fn changed_or_extra_files_and_unverified_inventory_preserve_the_whole_pack() {
    let root = TestTempDir::new("cache-preserved");
    let changed = install(&root, 1);
    fs::write(changed.join("data/b"), b"modified bytes").unwrap();
    let extra = install(&root, 2);
    fs::write(extra.join("notes"), b"preserved").unwrap();
    let invalid = install(&root, 3);
    let receipt = invalid.join(RECORD);
    let (body, _): (ComponentReceipt, String) =
        serde_json::from_slice(&fs::read(&receipt).unwrap()).unwrap();
    fs::write(receipt, serde_json::to_vec(&(body, "invalid")).unwrap()).unwrap();
    install(&root, 4);
    install(&root, 5);
    for saved in [changed, extra, invalid] {
        assert_eq!(fs::read(saved.join("data/a")).unwrap(), PAYLOAD);
        assert!(saved.join(RECORD).exists());
    }
}

#[test]
fn a_damaged_newer_pack_never_displaces_the_last_good_rollback() {
    let root = TestTempDir::new("cache-rollback");
    let good = install(&root, 1);
    let damaged = install(&root, 2);
    fs::write(damaged.join("data/b"), b"modified bytes").unwrap();
    let newer = install(&root, 3);
    assert_eq!(fs::read(good.join("data/a")).unwrap(), PAYLOAD);
    install(&root, 4);
    assert!(!good.exists());
    assert!(newer.join("data/a").exists());
    assert_eq!(fs::read(damaged.join("data/b")).unwrap(), b"modified bytes");
}

#[test]
fn a_concurrent_install_defers_pruning_until_the_next_pass() {
    let root = TestTempDir::new("cache-lock");
    let first = install(&root, 1);
    let guard = lock_install(&first).unwrap();
    install(&root, 2);
    let latest = install(&root, 3);
    assert!(first.join("data/a").exists());
    drop(guard);
    prune(&latest, ID, SystemTime::now()).unwrap();
    assert!(!first.exists());
}
