use std::path::Path;

use super::{Scope, remove_root, scan_root};
use crate::component_registry::receipt::{
    ComponentReceipt, OwnedComponentFile, RECEIPT_NAME, write_receipt,
};
use crate::paths::TestTempDir;

fn write(path: &Path, bytes: usize) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, vec![7_u8; bytes]).unwrap();
}

fn receipt(root: &Path, id: &str, version: &str, file: &str) -> u64 {
    let folder = root.join("components").join(id).join(version);
    let mut input = std::fs::File::open(folder.join(file)).unwrap();
    write_receipt(
        &folder,
        &ComponentReceipt {
            schema_version: 1,
            id: id.to_owned(),
            version: version.to_owned(),
            architecture: "x64".to_string(),
            dependencies: vec![],
            files: vec![OwnedComponentFile {
                path: file.into(),
                size_bytes: input.metadata().unwrap().len(),
                sha256: crate::crypto::sha256_reader(&mut input).unwrap(),
            }],
        },
    )
    .unwrap();
    std::fs::metadata(folder.join(RECEIPT_NAME)).unwrap().len()
}

#[test]
fn sizes_and_removes_only_known_legacy_folders() {
    let state = TestTempDir::new("legacy-known");
    let root = &state.join("app");
    let legacy = [
        (root.join("models/kokoro_v1/model.onnx"), 10),
        (root.join("models/parakeet/encoder.onnx"), 20),
        (root.join("bin/qwen3_asr_reference/asr-server.exe"), 3),
        (root.join("bin/magpie_runtime/runtime/python.exe"), 5),
        (
            root.join("components/step-audio-runtime/1.0/runtime.dll"),
            7,
        ),
        (
            root.join("worker-workspaces/local-asr-worker/state.json"),
            6,
        ),
        (root.join("models/supertonic_3/model.onnx"), 8),
        (
            root.join("components/supertonic-3-model/2026.05.11-int8/voice.bin"),
            9,
        ),
        (
            root.join("components/sherpa-onnx-runtime/1.13.2/bin/x64/sherpa-onnx-c-api.dll"),
            10,
        ),
        (root.join("bin/x64/sherpa-onnx/sherpa-onnx-c-api.dll"), 11),
        (
            root.join("component-staging/vieneu-runtime-1-42-3/file.bin"),
            1,
        ),
    ];
    let legacy_files = [
        (
            root.join(format!(
                "component-partials/qwen3-cuda-runtime-{}.part.json",
                "ab12".repeat(16)
            )),
            3,
        ),
        (
            root.join("component-downloads/kokoro-82m-v1-model-42-1.download"),
            4,
        ),
        (
            root.join(format!(
                "component-partials/qwen3-cuda-runtime-{}.part",
                "ab12".repeat(16)
            )),
            2,
        ),
        (
            root.join("component-downloads/supertonic-3-model-42-1.download"),
            12,
        ),
    ];
    let kept = [
        root.join("models/kokoro_v1_notes/readme.txt"),
        root.join("config.json"),
        root.join("tts_references/reference-mic_1.wav"),
        root.join("components/screen-recorder/1.0/receipt.json"),
        root.join("component-staging/screen-recorder-1-42-3/file.bin"),
        root.join("components/onnx-directml-runtime/1.0/receipt.json"),
        root.join("bin/x64/onnxruntime.dll"),
    ];
    for (path, bytes) in legacy.iter().chain(&legacy_files) {
        write(path, *bytes);
    }
    for path in &kept {
        write(path, 1);
    }

    let receipts = receipt(root, "step-audio-runtime", "1.0", "runtime.dll")
        + receipt(root, "supertonic-3-model", "2026.05.11-int8", "voice.bin")
        + receipt(
            root,
            "sherpa-onnx-runtime",
            "1.13.2",
            "bin/x64/sherpa-onnx-c-api.dll",
        );
    let found = scan_root(root).unwrap();
    assert_eq!(found.paths.len(), legacy.len() + legacy_files.len());
    assert_eq!(found.total_bytes(), 111 + receipts);
    assert!(found.paths.iter().all(|path| path.starts_with(root)));

    remove_root(root, Scope::IncludeStandalone).unwrap();

    assert!(!root.join("models/kokoro_v1").exists());
    assert!(!root.join("models/parakeet").exists());
    assert!(!root.join("bin/qwen3_asr_reference").exists());
    assert!(!root.join("bin/magpie_runtime").exists());
    assert!(!root.join("components/step-audio-runtime").exists());
    assert!(!root.join("worker-workspaces/local-asr-worker").exists());
    assert!(!root.join("models/supertonic_3").exists());
    assert!(!root.join("components/supertonic-3-model").exists());
    assert!(!root.join("components/sherpa-onnx-runtime").exists());
    assert!(!root.join("bin/x64/sherpa-onnx").exists());
    assert!(
        !root
            .join("component-staging/vieneu-runtime-1-42-3")
            .exists()
    );
    for (path, _) in &legacy_files {
        assert!(!path.exists(), "{} should be removed", path.display());
    }
    for path in &kept {
        assert!(path.exists(), "{} must be kept", path.display());
    }
    assert!(root.join("components").is_dir());
    assert!(root.join("bin").is_dir());
    assert!(scan_root(root).unwrap().paths.is_empty());
}

#[test]
fn bulk_cleanup_never_erases_standalone_models_or_modified_registry_files() {
    let state = TestTempDir::new("legacy-protected");
    let root = &state.join("app");
    let custom = root.join("models/parakeet/custom.json");
    let version = root.join("components/step-audio-runtime/1.0");
    let edited = version.join("runtime.dll");
    let unknown = version.join("user.txt");
    let original = root.join("components/supertonic-3-model/2/voice.bin");
    let no_receipt = root.join("components/sherpa-onnx-runtime/3/user.txt");
    for path in [&custom, &edited, &unknown, &original, &no_receipt] {
        write(path, 2);
    }
    receipt(root, "step-audio-runtime", "1.0", "runtime.dll");
    receipt(root, "supertonic-3-model", "2", "voice.bin");
    std::fs::write(&edited, b"ab").unwrap();

    assert!(remove_root(root, Scope::Verified).is_err());
    assert!(!original.exists());
    assert!(custom.exists());
    assert!(remove_root(root, Scope::IncludeStandalone).is_err());
    assert!(!custom.exists());
    for path in [&edited, &unknown, &no_receipt] {
        assert!(path.exists(), "{} must be kept", path.display());
    }
}

#[test]
fn unrelated_files_with_retired_prefixes_are_never_inventory_or_cleanup_targets() {
    let state = TestTempDir::new("legacy-similar");
    let root = &state.join("app");
    let keep = [
        "component-staging/magpie-runtime-notes/doc",
        "component-downloads/step-audio-runtime-copy.download",
        "component-partials/kokoro-82m-v1-model-photos.zip",
        "component-partials/kokoro-82m-v1-model-backup.part",
        "component-downloads/vieneu-runtime-42-3.download/saved",
        "component-staging/vieneu-runtime-1-42-3",
        "components/kokoro-82m-v1-model",
        "models/magpie_multilingual_357m",
    ];
    for path in keep {
        write(&root.join(path), 1);
    }
    assert!(scan_root(root).unwrap().paths.is_empty());
    remove_root(root, Scope::IncludeStandalone).unwrap();
    for path in keep {
        assert!(root.join(path).exists());
    }
}

#[test]
fn a_junctioned_models_folder_is_neither_listed_nor_followed() {
    let state = TestTempDir::new("legacy-junction");
    let root = &state.join("app");
    let outside = state.join("outside");
    let outside_model = outside.join("kokoro_v1/model.onnx");
    write(&outside_model, 9);
    std::fs::create_dir_all(root).unwrap();
    let link = root.join("models");
    let executable = crate::system_command::system_executable("cmd.exe").unwrap();
    let status = crate::system_command::background_command(executable)
        .args(["/d", "/c", "mklink", "/J"])
        .arg(&link)
        .arg(&outside)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap();
    assert!(status.success(), "junction fixture failed: {status}");

    assert!(scan_root(root).unwrap().paths.is_empty());
    remove_root(root, Scope::IncludeStandalone).unwrap();

    assert!(outside_model.exists());
    std::fs::remove_dir(&link).unwrap();
}
