use super::*;
use crate::paths::TestTempDir;

fn add(library: &mut Library, number: usize, limit: usize) -> Result<()> {
    let samples = vec![number as i16; 240];
    let clip = CurrentClip {
        id: format!("clip-{number}"),
        text: String::new(),
        voice_label: "voice".into(),
        created_label: String::new(),
        duration_sec: 0.01,
        sample_rate: 24_000,
    };
    library.add(
        &clip,
        TtsMethod::default(),
        &TtsCollectedAudio {
            wav_data: crate::api::audio::encode_wav(&samples, 24_000, 1),
            pcm_samples: samples,
            sample_rate: 24_000,
            duration_ms: 10,
        },
        limit,
    )
}

fn open(dir: &Path) -> Library {
    Library::open_at(dir.to_owned()).unwrap()
}

#[test]
fn bounded_list_reloads_without_decoding_or_rewriting_audio() {
    let root = TestTempDir::new("clip-rotation");
    let mut library = open(&root);
    for index in 1..=15 {
        add(&mut library, index, 5).unwrap();
        library.reconcile(Path::new(""));
    }
    let library = open(&root);
    assert_eq!(library.owned.len(), 5);
    assert_eq!(library.snapshot()[0].id, "clip-15");
    assert!(!root.join("clip-10.wav").exists());
    assert_eq!(library.audio("clip-11").unwrap().pcm_samples, vec![11; 240]);
    fs::write(root.join("clip-15.wav"), b"changed").unwrap();
    let library = open(&root);
    assert_eq!(library.snapshot().len(), 5);
    assert!(library.audio("clip-15").is_err());
    assert_eq!(fs::read(root.join("clip-15.wav")).unwrap(), b"changed");
}

#[test]
fn failed_publication_removes_only_the_new_file_and_keeps_old_index() {
    let root = TestTempDir::new("clip-failure");
    let mut library = open(&root);
    add(&mut library, 1, 1).unwrap();
    let before = fs::read(root.join(INDEX)).unwrap();
    crate::atomic_json::while_read_only(&root.join(INDEX), || {
        assert!(add(&mut library, 2, 1).is_err());
        assert!(library.retain(|_| false, 1).is_err());
    });
    assert_eq!(library.snapshot()[0].id, "clip-1");
    assert_eq!(fs::read(root.join(INDEX)).unwrap(), before);
    assert!(!root.join("clip-2.wav").exists());
    let mut reopened = open(&root);
    reopened.reconcile(Path::new(""));
    assert_eq!(reopened.owned.len(), 1);
    assert!(reopened.audio("clip-1").is_ok());
}

#[test]
fn corrupt_missing_or_ambiguous_indexes_never_authorize_a_sweep() {
    let root = TestTempDir::new("clip-ledger");
    let mut library = open(&root);
    add(&mut library, 1, 5).unwrap();
    let index = root.join(INDEX);
    fs::remove_file(&index).unwrap();
    assert!(Library::open_at(root.path().into()).is_err());
    let row = serde_json::to_value(&library.clips[0]).unwrap();
    for invalid in [
        b"{invalid".to_vec(),
        serde_json::to_vec(&[&row, &row]).unwrap(),
        serde_json::to_vec(&[serde_json::json!({"wav_file":"../clip-1.wav"})]).unwrap(),
    ] {
        fs::write(&index, &invalid).unwrap();
        assert!(Library::open_at(root.path().into()).is_err());
        assert_eq!(fs::read(&index).unwrap(), invalid);
        assert!(root.join("clip-1.wav").is_file());
    }
}

#[test]
fn changed_same_byte_replaced_and_unregistered_files_survive_clear() {
    let root = TestTempDir::new("clip-change");
    let mut library = open(&root);
    for i in 1..=3 {
        add(&mut library, i, 5).unwrap();
    }
    fs::write(root.join("clip-1.wav"), b"unrelated").unwrap();
    fs::rename(root.join("clip-2.wav"), root.join("original")).unwrap();
    fs::copy(root.join("original"), root.join("clip-2.wav")).unwrap();
    for name in [
        "clip-4.wav",
        "mic_123.wav",
        "mic_personal.wav",
        "clip_1779116029141.wav",
    ] {
        fs::write(root.join(name), b"unregistered").unwrap();
    }
    assert!(add(&mut library, 4, 5).is_err());
    library.retain(|_| false, 5).unwrap();
    library.reconcile(Path::new(""));
    assert!(!root.join("clip-3.wav").exists());
    for name in [
        "clip-1.wav",
        "clip-2.wav",
        "clip-4.wav",
        "mic_123.wav",
        "mic_personal.wav",
        "clip_1779116029141.wav",
    ] {
        assert!(root.join(name).exists(), "{name}");
    }
}

#[test]
fn source_and_locked_clips_are_retired_only_after_release() {
    let root = TestTempDir::new("clip-release");
    let mut library = open(&root);
    add(&mut library, 1, 5).unwrap();
    add(&mut library, 2, 5).unwrap();
    let source = root.join("CLIP-1.WAV");
    let held = open_regular(&root.join("clip-2.wav")).unwrap();
    library.retain(|_| false, 5).unwrap();
    library.reconcile(&source);
    assert_eq!(library.owned.len(), 2);
    drop(held);
    let mut reopened = open(&root);
    reopened.reconcile(Path::new(""));
    assert!(reopened.owned.is_empty());
    assert!(!source.exists());
    assert!(!root.join("clip-2.wav").exists());
}

#[test]
fn selecting_microphone_audio_only_retires_the_previous_source_after_commit() {
    let root = TestTempDir::new("clip-mic");
    let mut library = open(&root);
    let mut previous = PathBuf::new();
    library
        .microphone(&[0; 32], |path| {
            previous = path.to_owned();
            Ok(())
        })
        .unwrap();
    assert!(
        library
            .microphone(&[1; 32], |_| anyhow::bail!("Settings failed"))
            .is_err()
    );
    library.reconcile(&previous);
    assert!(previous.is_file());
    assert_eq!(library.owned.len(), 1);
    let mut active = PathBuf::new();
    library
        .microphone(&[2; 32], |path| {
            active = path.to_owned();
            Ok(())
        })
        .unwrap();
    library.reconcile(&active);
    assert!(!previous.exists());
    assert!(active.exists());
}

#[test]
fn only_single_managed_audio_leaf_names_are_accepted() {
    for name in [
        "../clip-1.wav",
        "clip-.wav",
        "clip-abc.wav",
        "clip-1.mp3",
        "mic_reference.wav",
        "mic_1.wav:stream",
    ] {
        assert!(!audio_name(name));
    }
}

#[test]
fn microphone_wav_retains_the_beginning_beyond_the_live_backlog() -> Result<()> {
    let root = TestTempDir::new("clip-mic-duration");
    let mut library = open(&root);
    let clip =
        crate::api::audio::capture_buffer::CaptureBuffer::recording(|| panic!("unexpected limit"));
    clip.append(&[137, -523]);
    for _ in 0..61 {
        clip.append(&[0; 16_000]);
    }
    clip.append(&[-789, 16]);
    let samples = clip.take();
    let mut saved = PathBuf::new();
    library.microphone(&samples, |path| {
        saved = path.to_owned();
        Ok(())
    })?;
    let mut wav = hound::WavReader::open(saved)?;
    assert_eq!(wav.spec().channels, 1);
    assert_eq!(wav.spec().sample_rate, 16_000);
    assert_eq!(wav.duration(), 61 * 16_000 + 4);
    assert_eq!(wav.samples::<i16>().next().unwrap()?, 137);
    wav.seek(61 * 16_000 + 2)?;
    assert_eq!(wav.samples::<i16>().next().unwrap()?, -789);
    assert_eq!(wav.samples::<i16>().next().unwrap()?, 16);
    Ok(())
}
