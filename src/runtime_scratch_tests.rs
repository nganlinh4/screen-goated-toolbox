use super::*;
use crate::paths::TestTempDir;

fn stale(root: &Path, name: &str) -> PathBuf {
    let path = root.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let file = fs::File::create_new(&path).unwrap();
    file.set_modified(SystemTime::now() - GRACE - Duration::from_secs(60))
        .unwrap();
    path
}

#[test]
fn interrupted_exports_leave_only_old_owned_intermediates_eligible() {
    let dir = TestTempDir::new("media-retention");
    let expired = [
        "tts_playground_123.wav",
        "tts_playground_12-4294967293-abcdef0123456789.wav",
        "export-audio/SGT_Export_1700000000000_audio_mix.f32",
        "export-audio/SGT_Export_1700000000000_audio_mix.wav",
        "export-audio/SGT_Export_1700000000000_audio_retime_19.wav",
        "subtitle-media/subtitle-1700000000000-4294967293/subtitle-source.mp4",
    ]
    .map(|name| stale(&dir, name));
    let preserved = [
        "sgt-tts-source-1.wav",
        "tts_playground_private.wav",
        "tts_playground_123.wav.saved",
        "export-audio/SGT_Export_1_audio_mix.mp4",
        "export-audio/SGT_Export_2_audio_retime_.wav",
        "subtitle-media/subtitle-1700000000000-4294967293/notes.txt",
        "subtitle-media/other-1700000000000-4294967293/subtitle-source.mp4",
        "recordings/SGT_Export_1700000000000_audio_mix.wav",
    ]
    .map(|name| stale(&dir, name));
    let live = stale(
        &dir,
        &format!(
            "subtitle-media/subtitle-1700000000000-{}/subtitle-source.mp4",
            std::process::id()
        ),
    );
    let fresh = dir.join("tts_playground_456.wav");
    fs::write(&fresh, b"fresh").unwrap();
    assert_eq!(sweep(&dir, SystemTime::now()), expired.len());
    assert!(expired.iter().all(|path| !path.exists()));
    assert!(preserved.iter().all(|path| path.exists()));
    assert!(live.exists() && fresh.exists());
    assert_eq!(sweep(&dir, SystemTime::now()), 0);
}

#[test]
fn live_legacy_wav_and_recent_scan_are_preserved() {
    let pid = std::process::id();
    assert!(!temporary_wav(&format!(
        "tts_playground_17-{pid}-abcdef0123456789.wav"
    )));
    let now = Instant::now();
    let due = Mutex::new(now);
    assert!(reserve(&due, now));
    assert!(!reserve(&due, now));
    assert!(!reserve(&due, now + RECHECK - Duration::from_millis(1)));
    assert!(reserve(&due, now + RECHECK));
}

#[test]
fn a_fresh_or_open_file_survives_a_stale_scan() {
    let dir = TestTempDir::new("media-in-use");
    let file = stale(&dir, "tts_playground_9.wav");
    let guard = crate::component_registry::open_regular(&file).unwrap();
    assert_eq!(sweep(&dir, SystemTime::now()), 0);
    drop(guard);
    fs::write(&file, b"new bytes").unwrap();
    assert!(!recovery::delete_stale_scratch(&file, SystemTime::now() - GRACE, None).unwrap());
    assert_eq!(fs::read(file).unwrap(), b"new bytes");
}

#[test]
fn only_unchanged_unassigned_pictures_expire() {
    let root = TestTempDir::new("pictures");
    let old = save_picture(&root, b"pixels").unwrap();
    let edited = save_picture(&root, b"pixels").unwrap();
    let user = stale(&root.join(PICTURES), "personal.png");
    fs::write(&edited, b"edited").unwrap();
    assert_eq!(sweep(&root, SystemTime::now()), 0);
    assert_eq!(
        sweep(
            &root,
            SystemTime::now() + PICTURE_GRACE + Duration::from_secs(1)
        ),
        1
    );
    assert!(!old.exists() && user.exists());
    assert_eq!(fs::read(edited).unwrap(), b"edited");
}

#[test]
fn scratch_backlogs_are_collected_in_bounded_passes() {
    let temp = TestTempDir::new("scratch-backlog");
    for _ in 0..=MAX_REMOVALS {
        save_picture(&temp, b"temporary").unwrap();
    }
    let now = SystemTime::now() + PICTURE_GRACE + Duration::from_secs(1);
    assert_eq!(sweep(&temp, now), MAX_REMOVALS);
    assert_eq!(sweep(&temp, now), 1);
    assert_eq!(sweep(&temp, now), 0);
}
