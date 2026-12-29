use super::*;

fn fixture(label: &str) -> PathBuf {
    let root = crate::paths::test_scratch_dir().join(format!(
        "sgt-managed-recording-{label}-{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    root
}

/// Grant sets private to one test, so tests never see each other's grants.
struct Grants {
    produced: Mutex<FileKeys>,
    picked: Mutex<FileKeys>,
}

impl Grants {
    fn new() -> Self {
        Self::with_produced(FileKeys::in_memory(8))
    }

    fn with_produced(produced: FileKeys) -> Self {
        Self {
            produced: Mutex::new(produced),
            picked: Mutex::new(FileKeys::in_memory(8)),
        }
    }

    fn rule(&self, managed_roots: &[PathBuf]) -> Rule<'_> {
        Rule {
            managed_roots: managed_roots.to_vec(),
            produced: &self.produced,
            picked: &self.picked,
        }
    }
}

fn refusal(rule: &Rule, path: &Path, reach: Reach) -> MediaRefusal {
    rule.open(path, reach)
        .err()
        .unwrap_or_else(|| panic!("{} was allowed", path.display()))
}

#[test]
fn removal_preserves_exports_import_sources_and_busy_media_in_the_same_folder() {
    let root = crate::paths::TestTempDir::new("recording-ownership");
    let recordings = root.join("recordings");
    fs::create_dir(&recordings).unwrap();
    let raw = recordings.join("take.mp4");
    let export = recordings.join("copy.mp4");
    let picked = recordings.join("source.wav");
    let outside = root.join("outside.mp4");
    let grants = Grants::new();
    let rule = grants.rule(std::slice::from_ref(&recordings));
    for path in [&raw, &export, &picked, &outside] {
        fs::write(path, b"media").unwrap();
    }
    remember(&grants.produced, &export);
    remember(&grants.picked, &picked);
    let held = fs::File::open(&raw).unwrap();
    for path in [&raw, &export, &picked, &outside] {
        assert!(rule.remove(path).is_err());
        assert!(path.is_file());
    }
    drop(held);
    rule.remove(&raw).unwrap();
    assert!(!raw.exists());
}

#[test]
fn only_files_below_an_approved_root_are_managed() {
    let root = fixture("confined");
    let recordings = root.join("recordings");
    fs::create_dir_all(&recordings).unwrap();
    let managed = recordings.join("raw.mp4");
    let outside = root.join("exported.mp4");
    fs::write(&managed, b"managed").unwrap();
    fs::write(&outside, b"user export").unwrap();
    let grants = Grants::new();
    let rule = grants.rule(std::slice::from_ref(&recordings));

    assert!(rule.open(&managed, Reach::MANAGED).is_ok());
    assert_eq!(
        refusal(&rule, &recordings, Reach::MANAGED),
        MediaRefusal::NotRegularFile
    );
    assert_eq!(
        refusal(&rule, &outside, Reach::PLAYBACK),
        MediaRefusal::NotPermitted
    );
    remember(&grants.produced, &outside);
    assert_eq!(
        refusal(&rule, &outside, Reach::MANAGED),
        MediaRefusal::NotPermitted,
        "a produced output is not project media"
    );
    assert!(rule.open(&outside, Reach::PRODUCED).is_ok());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn playback_allows_managed_files_registered_outputs_and_picked_files() {
    let root = fixture("playback");
    let recordings = root.join("recordings");
    fs::create_dir_all(&recordings).unwrap();
    let [managed, output, picked] = [
        recordings.join("raw.mp4"),
        root.join("export.mp4"),
        root.join("dropped.mov"),
    ];
    for path in [&managed, &output, &picked] {
        fs::write(path, b"media").unwrap();
    }
    let grants = Grants::new();
    let rule = grants.rule(std::slice::from_ref(&recordings));
    remember(&grants.produced, &output);
    remember(&grants.picked, &picked);

    for path in [&managed, &output, &picked] {
        let mut opened = rule.open(path, Reach::PLAYBACK).unwrap();
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(&mut opened.file, &mut bytes).unwrap();
        assert_eq!(bytes, b"media");
        assert_eq!(opened.path, fs::canonicalize(path).unwrap());
    }
    assert_eq!(
        refusal(&rule, &picked, Reach::OWNED),
        MediaRefusal::NotPermitted,
        "a dropped file may be played, never renamed"
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn playback_refuses_a_file_in_the_user_profile() {
    // The temp directory lives in the user profile and outside every root.
    let root = fixture("profile");
    let secret = root.join("credentials.mp4");
    fs::write(&secret, b"secret").unwrap();
    assert_eq!(
        open_playable(&secret).err(),
        Some(MediaRefusal::NotPermitted)
    );
    let profile_file = std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .and_then(|profile| {
            fs::read_dir(profile)
                .ok()?
                .flatten()
                .map(|entry| entry.path())
                .find(|path| path.is_file())
        });
    if let Some(profile_file) = profile_file {
        assert!(open_playable(&profile_file).is_err());
    }
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn playback_refuses_traversal_and_alternate_data_streams() {
    let root = fixture("lexical");
    let recordings = root.join("recordings");
    fs::create_dir_all(&recordings).unwrap();
    let managed = recordings.join("raw.mp4");
    fs::write(&managed, b"media").unwrap();
    let outside = root.join("outside.mp4");
    fs::write(&outside, b"secret").unwrap();
    let hidden = PathBuf::from(format!("{}:hidden", managed.display()));
    fs::write(&hidden, b"stream").unwrap();
    let grants = Grants::new();
    let rule = grants.rule(std::slice::from_ref(&recordings));

    let display = managed.display();
    let malformed = [
        recordings.join("..").join("outside.mp4"),
        hidden,
        PathBuf::from(format!("{display}::$DATA")),
        PathBuf::from(format!("{display}:hidden:$DATA")),
        PathBuf::from("recordings\\raw.mp4"),
        PathBuf::from(format!(r"\\.\{display}")),
    ];
    for path in &malformed {
        assert_eq!(
            refusal(&rule, path, Reach::PLAYBACK),
            MediaRefusal::MalformedPath,
            "{}",
            path.display()
        );
    }
    assert_eq!(
        refusal(
            &rule,
            &PathBuf::from(format!(r"{display}\..\..\outside.mp4")),
            Reach::PLAYBACK
        ),
        MediaRefusal::MalformedPath
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn links_inside_a_managed_root_cannot_reach_outside_it() {
    let root = fixture("reparse");
    let recordings = root.join("recordings");
    let outside = root.join("outside");
    fs::create_dir_all(&recordings).unwrap();
    fs::create_dir_all(&outside).unwrap();
    let secret = outside.join("secret.mp4");
    fs::write(&secret, b"secret").unwrap();
    let grants = Grants::new();
    let rule = grants.rule(std::slice::from_ref(&recordings));

    let junction = recordings.join("linked");
    let created = std::process::Command::new("cmd.exe")
        .args(["/d", "/c", "mklink", "/J"])
        .arg(&junction)
        .arg(&outside)
        .stdout(std::process::Stdio::null())
        .status()
        .unwrap();
    assert!(created.success(), "junction fixture");
    assert_eq!(
        refusal(&rule, &junction.join("secret.mp4"), Reach::PLAYBACK),
        MediaRefusal::NotPermitted,
        "a junction inside a root cannot reach a file outside it"
    );
    fs::remove_dir(&junction).unwrap();

    let link = recordings.join("link.mp4");
    if std::os::windows::fs::symlink_file(&secret, &link).is_ok() {
        assert_eq!(
            refusal(&rule, &link, Reach::PLAYBACK),
            MediaRefusal::NotPermitted,
            "a file symlink inside a root cannot reach a file outside it"
        );
        assert!(rename_owned_media_file(&link, "moved.mp4", &rule).is_err());
    }
    assert_eq!(fs::read(&secret).unwrap(), b"secret");
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn renaming_refuses_unowned_files_and_follows_produced_grants() {
    let root = fixture("rename-owned");
    let grants = Grants::new();
    let rule = grants.rule(&[]);
    let foreign = root.join("settings.mp4");
    fs::write(&foreign, b"foreign").unwrap();
    assert!(rename_owned_media_file(&foreign, "renamed.mp4", &rule).is_err());
    assert_eq!(fs::read(&foreign).unwrap(), b"foreign");

    let export = root.join("export.mp4");
    fs::write(&export, b"export").unwrap();
    remember(&grants.produced, &export);
    let renamed = rename_owned_media_file(&export, "first.mp4", &rule).unwrap();
    let renamed_again = rename_owned_media_file(&renamed, "second.mp4", &rule).unwrap();
    assert_eq!(fs::read(&renamed_again).unwrap(), b"export");
    fs::write(&renamed, b"a new file at a released name").unwrap();
    assert!(
        rule.open(&renamed, Reach::PRODUCED).is_err(),
        "the grant moved with the file"
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn only_successful_exports_grant_their_primary_and_artifact_paths() {
    let root = fixture("export-grants");
    let [mp4, gif, failed] = ["a.mp4", "a.gif", "failed.mp4"].map(|name| {
        let path = root.join(name);
        fs::write(&path, b"output").unwrap();
        path
    });
    grant_export_outputs(&serde_json::json!({
        "status": "success",
        "path": mp4.to_string_lossy(),
        "artifacts": [{"path": mp4.to_string_lossy()}, {"path": gif.to_string_lossy()}],
    }));
    grant_export_outputs(&serde_json::json!({
        "status": "cancelled",
        "path": failed.to_string_lossy(),
    }));
    assert!(resolve_produced_output(&mp4).is_ok());
    assert!(resolve_produced_output(&gif).is_ok());
    assert!(resolve_produced_output(&failed).is_err());
    assert!(open_playable(&gif).is_ok(), "a result is playable");
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn renaming_can_change_only_the_letter_case() {
    let root = fixture("rename-case");
    let clip = root.join("Clip.mp4");
    fs::write(&clip, b"clip").unwrap();
    let grants = Grants::new();

    let renamed =
        rename_owned_media_file(&clip, "clip.mp4", &grants.rule(std::slice::from_ref(&root)))
            .unwrap();
    assert_eq!(renamed, root.join("clip.mp4"));
    let names: Vec<_> = fs::read_dir(&root)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(names, ["clip.mp4"]);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn renaming_never_replaces_another_file() {
    let root = fixture("rename-keep");
    let clip = root.join("a.mp4");
    let other = root.join("b.mp4");
    fs::write(&clip, b"a").unwrap();
    fs::write(&other, b"b").unwrap();
    let grants = Grants::new();
    let rule = grants.rule(std::slice::from_ref(&root));

    assert!(rename_owned_media_file(&clip, "b.mp4", &rule).is_err());
    assert!(rename_owned_media_file(&clip, "c.mov", &rule).is_err());
    assert_eq!(fs::read(&other).unwrap(), b"b");
    assert_eq!(fs::read(&clip).unwrap(), b"a");
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn renaming_an_earlier_output_works_after_a_restart() {
    let root = fixture("restart");
    let store = root.join("state").join("outputs.json");
    let export = root.join("export.mp4");
    fs::write(&export, b"export").unwrap();
    remember(&Mutex::new(FileKeys::persisted(store.clone(), 8)), &export);

    let restarted = Grants::with_produced(FileKeys::persisted(store.clone(), 8));
    let renamed = rename_owned_media_file(&export, "kept.mp4", &restarted.rule(&[])).unwrap();

    let restarted_again = Grants::with_produced(FileKeys::persisted(store, 8));
    let rule = restarted_again.rule(&[]);
    assert!(
        rule.open(&renamed, Reach::OWNED).is_ok(),
        "the rename was recorded"
    );
    assert!(rename_owned_media_file(&renamed, "again.mp4", &rule).is_ok());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn the_record_forgets_outputs_that_are_gone_or_replaced() {
    let root = fixture("record-prune");
    let store = root.join("outputs.json");
    let [replaced, deleted, kept] = ["replaced.mp4", "deleted.mp4", "kept.mp4"].map(|name| {
        let path = root.join(name);
        fs::write(&path, b"export").unwrap();
        path
    });
    let record = Mutex::new(FileKeys::persisted(store.clone(), 8));
    for path in [&replaced, &deleted, &kept] {
        remember(&record, path);
    }
    drop(record);
    fs::remove_file(&replaced).unwrap();
    fs::write(&replaced, b"a different file at the same path").unwrap();
    fs::remove_file(&deleted).unwrap();

    let grants = Grants::with_produced(FileKeys::persisted(store.clone(), 8));
    let rule = grants.rule(&[]);
    assert_eq!(
        refusal(&rule, &replaced, Reach::PLAYBACK),
        MediaRefusal::NotPermitted
    );
    assert!(rule.open(&kept, Reach::PLAYBACK).is_ok());
    let saved = fs::read_to_string(&store).unwrap();
    assert!(saved.contains("kept.mp4"), "{saved}");
    assert!(
        !saved.contains("replaced.mp4") && !saved.contains("deleted.mp4"),
        "{saved}"
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_file_replaced_during_the_session_loses_its_grant() {
    let root = fixture("session-replace");
    let export = root.join("export.mp4");
    fs::write(&export, b"export").unwrap();
    let grants = Grants::new();
    remember(&grants.produced, &export);
    fs::remove_file(&export).unwrap();
    fs::write(&export, b"planted").unwrap();
    assert_eq!(
        refusal(&grants.rule(&[]), &export, Reach::PLAYBACK),
        MediaRefusal::NotPermitted
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn the_record_is_bounded_and_ignores_a_foreign_store() {
    let root = fixture("record-bound");
    let store = root.join("outputs.json");
    let outputs = ["a.mp4", "b.mp4", "c.mp4"].map(|name| {
        let path = root.join(name);
        fs::write(&path, b"export").unwrap();
        path
    });
    let record = Mutex::new(FileKeys::persisted(store.clone(), 2));
    for path in &outputs {
        remember(&record, path);
    }
    drop(record);
    let grants = Grants::with_produced(FileKeys::persisted(store.clone(), 2));
    let rule = grants.rule(&[]);
    assert!(
        rule.open(&outputs[0], Reach::PRODUCED).is_err(),
        "oldest forgotten"
    );
    assert!(rule.open(&outputs[1], Reach::PRODUCED).is_ok());
    assert!(rule.open(&outputs[2], Reach::PRODUCED).is_ok());

    fs::write(&store, br#"{"version":99,"files":[]}"#).unwrap();
    let foreign = Grants::with_produced(FileKeys::persisted(store, 2));
    assert!(
        foreign
            .rule(&[])
            .open(&outputs[2], Reach::PRODUCED)
            .is_err()
    );
    fs::remove_dir_all(root).unwrap();
}
