//! Test processes own a short, private scratch path and a locked ownership file.
//! A new suite can reclaim a completed run even if the process crashed.
use crate::overlay::storage_files::{guard_ancestors, mark_for_deletion, open_entry};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use windows::Win32::Storage::FileSystem::{
    DELETE, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT, FILE_GENERIC_READ,
};

const MARKER: &str = ".sgt-test-run";

struct Run {
    root: PathBuf,
    _lease: File,
}

pub(super) fn root() -> PathBuf {
    static RUN: OnceLock<Run> = OnceLock::new();
    RUN.get_or_init(|| {
        let parent = super::system_temp_root().join("unit-tests");
        fs::create_dir_all(&parent).expect("create unit test root");
        let _guards = guard_ancestors(&parent)
            .expect("verify test root")
            .expect("test root exists");
        if let Ok(entries) = fs::read_dir(&parent) {
            for entry in entries.flatten() {
                if let Some(name) = entry.file_name().to_str().filter(|name| run_name(name)) {
                    // Busy, partial and unrecognized runs stay in place.
                    let _ = retire(&parent, name);
                }
            }
        }
        create(&parent).expect("create test run")
    })
    .root
    .clone()
}

fn run_name(name: &str) -> bool {
    let Some((pid, nonce)) = name.strip_prefix("run-").and_then(|s| s.split_once('-')) else {
        return false;
    };
    pid.parse::<u32>()
        .is_ok_and(|value| value != 0 && value.to_string() == pid)
        && nonce.len() == 16
        && nonce.bytes().all(|value| value.is_ascii_hexdigit())
}

fn create(parent: &Path) -> io::Result<Run> {
    let mut random = [0u8; 8];
    getrandom::fill(&mut random).expect("test identity");
    let name = format!(
        "run-{}-{:016x}",
        std::process::id(),
        u64::from_ne_bytes(random)
    );
    let root = parent.join(&name);
    fs::create_dir(&root)?;
    let _guard = open_entry(&root, false)?;
    let mut lease = OpenOptions::new()
        .create_new(true)
        .write(true)
        .share_mode(0)
        .open(root.join(MARKER))?;
    writeln!(lease, "sgt-test-v1 {name}")?;
    fs::create_dir_all(root.join("local-app-data/screen-goated-toolbox"))?;
    fs::create_dir_all(root.join("t/screen-goated-toolbox"))?;
    Ok(Run {
        root,
        _lease: lease,
    })
}

fn retire(parent: &Path, name: &str) -> io::Result<()> {
    if !run_name(name) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let root = parent.join(name);
    let dir = open_entry(&root, true)?;
    if !dir.metadata()?.is_dir() {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut lease = OpenOptions::new()
        .read(true)
        .share_mode(0)
        .access_mode(FILE_GENERIC_READ.0 | DELETE.0)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
        .open(root.join(MARKER))?;
    let meta = lease.metadata()?;
    let expected = format!("sgt-test-v1 {name}\n");
    let mut received = vec![0; expected.len()];
    if !meta.is_file()
        || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0
        || meta.len() != expected.len() as u64
    {
        return Err(io::ErrorKind::InvalidData.into());
    }
    lease.read_exact(&mut received)?;
    if received != expected.as_bytes() {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let canonical = root.canonicalize()?;
    if canonical.parent() != Some(parent.canonicalize()?.as_path()) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    for entry in fs::read_dir(&root)? {
        let entry = entry?;
        if !matches!(
            entry.file_name().to_str(),
            Some(MARKER | "local-app-data" | "t")
        ) {
            return Err(io::ErrorKind::InvalidData.into());
        }
    }
    let mut owned = Vec::new();
    for subdir in ["local-app-data", "t"] {
        let path = root.join(subdir);
        let meta = match fs::symlink_metadata(&path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            result => result?,
        };
        if !meta.is_dir()
            || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0
            || path.canonicalize()?.parent() != Some(&canonical)
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
        owned.push(path);
    }
    for path in owned {
        fs::remove_dir_all(path)?;
    }
    mark_for_deletion(&lease)?;
    drop(lease);
    mark_for_deletion(&dir)
}

#[test]
fn cleanup_needs_an_exact_run_marker_and_exclusive_ownership() {
    let parent = super::TestTempDir::new("run-ownership");
    let run = create(&parent).unwrap();
    let name = run.root.file_name().unwrap().to_str().unwrap().to_owned();
    assert!(retire(&parent, &name).is_err());
    let file = run.root.join("t/keep");
    fs::write(&file, b"keep").unwrap();
    let root = run.root.clone();
    drop(run);
    let marker = root.join(MARKER);
    let proof = fs::read(&marker).unwrap();
    fs::write(&marker, b"unexpected").unwrap();
    assert!(retire(&parent, &name).is_err());
    assert!(file.exists());
    fs::write(&marker, proof).unwrap();
    let unknown = root.join("unrecognized");
    fs::write(&unknown, b"keep").unwrap();
    assert!(retire(&parent, &name).is_err());
    assert!(file.exists());
    fs::remove_file(&unknown).unwrap();
    retire(&parent, &name).unwrap();
    assert!(!root.exists());
    assert!(!run_name("run-123-not-a-test"));
    assert!(!run_name("sgt-unit-test-state-123-abcdef0123456789"));
}
