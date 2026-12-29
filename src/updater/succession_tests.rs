use super::*;

struct Directory(PathBuf);

impl Directory {
    fn new(label: &str) -> Self {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = crate::paths::test_scratch_dir().join(format!(
            "sgt-succession-{label}-{}-{nonce}",
            std::process::id()
        ));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn file(&self, name: &str) -> PathBuf {
        let path = self.0.join(name);
        std::fs::write(&path, name).unwrap();
        path
    }
}

impl Drop for Directory {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn only_a_different_file_beside_the_successor_is_superseded() {
    let install = Directory::new("install");
    let old = install.file("ScreenGoatedToolbox_v1.0.0.exe");
    let new = install.file("ScreenGoatedToolbox_v1.1.0.exe");
    assert_eq!(superseded_by(&old, &new), Some(old.clone()));
    // An ordinary restart relaunches the same file.
    assert_eq!(superseded_by(&new, &new), None);
    // A copy elsewhere is unrelated, whatever its name.
    let elsewhere = Directory::new("elsewhere");
    let unrelated = elsewhere.file("ScreenGoatedToolbox_v1.0.0.exe");
    assert_eq!(superseded_by(&unrelated, &new), None);
    // A predecessor that no longer exists has nothing left to supersede.
    std::fs::remove_file(&old).unwrap();
    assert_eq!(superseded_by(&old, &new), None);
}

#[test]
fn retirement_retries_while_the_image_is_busy_then_deletes_only_that_file() {
    let install = Directory::new("retire");
    let old = install.file("old.exe");
    let new = install.file("new.exe");
    let neighbour = install.file("notes.txt");
    let mut busy = 2;
    let mut waits = 0;
    let removed = retire_with(
        &old,
        &new,
        5,
        |path| {
            if busy > 0 {
                busy -= 1;
                return Err(io::Error::from(io::ErrorKind::PermissionDenied));
            }
            std::fs::remove_file(path)
        },
        || waits += 1,
    )
    .unwrap();
    assert!(removed && waits == 2);
    assert!(!old.exists() && new.exists() && neighbour.exists());
    // Already gone is not an error and deletes nothing else.
    assert!(!retire_with(&old, &new, 5, |_| unreachable!(), || ()).unwrap());
}

#[test]
fn retirement_never_deletes_the_running_or_an_unrelated_executable() {
    let install = Directory::new("guard");
    let current = install.file("current.exe");
    let refuse = |_: &Path| -> io::Result<()> { panic!("must not delete") };
    assert!(retire_with(&current, &current, 3, refuse, || ()).is_err());
    let elsewhere = Directory::new("guard-elsewhere");
    let unrelated = elsewhere.file("old.exe");
    assert!(retire_with(&unrelated, &current, 3, refuse, || ()).is_err());
    let folder = install.0.join("folder.exe");
    std::fs::create_dir(&folder).unwrap();
    assert!(retire_with(&folder, &current, 3, refuse, || ()).is_err());
    assert!(current.exists() && unrelated.exists() && folder.exists());
}

#[test]
fn a_persistently_busy_image_is_kept_after_the_bounded_attempts() {
    let install = Directory::new("busy");
    let old = install.file("old.exe");
    let new = install.file("new.exe");
    let mut attempts = 0;
    let result = retire_with(
        &old,
        &new,
        3,
        |_| {
            attempts += 1;
            Err(io::Error::from(io::ErrorKind::PermissionDenied))
        },
        || (),
    );
    assert!(result.is_err() && attempts == 3 && old.exists());
}
