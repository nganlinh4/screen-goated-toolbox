//! Turns the tracked contracts of the native AI workers into constants of the app.

use std::collections::HashSet;
use std::fs;
use std::path::Path;

use serde_json::{Map, Value};

#[path = "../src/component_registry/screen_text_detector/protocol.rs"]
mod reader_protocol;

struct Worker {
    id: &'static str,
    manifest: &'static str,
    generated: &'static str,
    /// The file that pins what goes into the package.
    inputs: &'static str,
    /// What the packager adds to the pinned models and licenses.
    added: &'static [&'static str],
    compatible: fn(&str, Option<&str>) -> Result<(), &'static str>,
}

const WORKERS: [Worker; 2] = [
    Worker {
        id: "screen-text-detector",
        manifest: "component-delivery/windows/screen-text-detector-v1.json",
        generated: "screen_text_detector_delivery.rs",
        inputs: include_str!("../native/screen_translate_worker/package-inputs.json"),
        added: &[
            "bin/x64/sgt-screen-text-detector-worker.exe",
            "models/pp-ocr-screen-text/readers.json",
            "models/pp-ocr-screen-text/icons.onnx",
        ],
        compatible: reader_protocol::validate,
    },
    Worker {
        id: "live-music",
        manifest: "component-delivery/windows/live-music-v1.json",
        generated: "live_music_delivery.rs",
        inputs: include_str!("../native/live_music_worker/package-inputs.json"),
        added: &["bin/x64/sgt-live-music-worker.exe", "licenses/NOTICE.txt"],
        compatible: music_protocol,
    },
];

/// Every package of a worker carries these.
const ALWAYS_ADDED: [&str; 3] = [
    "licenses/THIRD-PARTY-LICENSES.json",
    "licenses/THIRD-PARTY-NOTICES.txt",
    "licenses/PACKAGE-INPUTS.json",
];

fn music_protocol(_version: &str, declared: Option<&str>) -> Result<(), &'static str> {
    let source = include_str!("../native/live_music_protocol/src/lib.rs");
    let constant = format!(
        "pub const PROTOCOL: &str = {:?};",
        declared.unwrap_or_default()
    );
    if source.contains(&constant) {
        Ok(())
    } else {
        Err("the music engine speaks another protocol than this app")
    }
}

pub(crate) fn generate(manifest_dir: &Path, out_dir: &Path) {
    for worker in &WORKERS {
        let selected = crate::delivery_channel::select(manifest_dir, worker.manifest);
        assert!(
            selected.path.is_file(),
            "missing verified delivery: {}",
            selected.path.display()
        );
        let generated = delivery_source(worker, &selected.path, selected.channel);
        let output = out_dir.join(worker.generated);
        fs::write(&output, generated)
            .unwrap_or_else(|error| panic!("failed to write {}: {error}", output.display()));
    }
}

fn delivery_source(
    worker: &Worker,
    path: &Path,
    channel: crate::delivery_channel::DeliveryChannel,
) -> String {
    let raw = fs::read_to_string(path)
        .unwrap_or_else(|error| panic!("failed to read {}: {error}", path.display()));
    let value: Value = serde_json::from_str(&raw)
        .unwrap_or_else(|error| panic!("invalid {}: {error}", path.display()));
    let root = value
        .as_object()
        .unwrap_or_else(|| panic!("{} must contain an object", path.display()));
    assert_eq!(required_u64(root, "schemaVersion", path), 1);
    assert_eq!(required_string(root, "architecture", path), "x64");
    let component = root
        .get("component")
        .and_then(Value::as_object)
        .unwrap_or_else(|| panic!("{} is missing component", path.display()));
    assert_eq!(required_string(component, "id", path), worker.id);
    let version = required_string(component, "version", path);
    validate_identifier(version, path);
    let declared = component
        .get("protocol")
        .map(|value| value.as_str().expect("a protocol must be a string"));
    (worker.compatible)(version, declared)
        .unwrap_or_else(|error| panic!("incompatible {}: {error}", path.display()));
    let required_files = packaged_files(worker);
    let sha256 = required_string(component, "sha256", path);
    validate_sha256(sha256, path);
    let asset = required_string(component, "asset", path);
    assert_eq!(
        asset,
        format!("{}-{version}-{}.zip", worker.id, &sha256[..16]),
        "{} asset must be versioned and content-addressed",
        path.display()
    );
    let download_url = required_string(component, "downloadUrl", path);
    crate::delivery_channel::assert_owned_asset_url(
        channel,
        asset,
        download_url,
        "native worker URL",
    );
    let size_bytes = required_u64(component, "sizeBytes", path);
    let unpacked_size_bytes = required_u64(component, "unpackedSizeBytes", path);
    let files = component
        .get("files")
        .and_then(Value::as_array)
        .unwrap_or_else(|| panic!("{} component has no files", path.display()));
    assert_eq!(
        files.len(),
        required_files.len(),
        "{} inventory must match package-inputs.json",
        path.display()
    );
    let mut seen = HashSet::new();
    let mut file_total = 0_u64;
    let mut file_source = String::new();
    for file in files {
        let file = file
            .as_object()
            .unwrap_or_else(|| panic!("{} contains an invalid file", path.display()));
        let relative = required_string(file, "path", path);
        assert!(
            required_files.iter().any(|required| required == relative) && seen.insert(relative),
            "{} lists an unexpected or duplicate file {relative}",
            path.display()
        );
        let file_size = required_u64(file, "sizeBytes", path);
        file_total = file_total
            .checked_add(file_size)
            .expect("file size overflow");
        let file_sha = required_string(file, "sha256", path);
        validate_sha256(file_sha, path);
        file_source.push_str(&format!(
            "        DeliveredFile {{ path: {relative:?}, size_bytes: {file_size}, sha256: {file_sha:?} }},\n"
        ));
    }
    assert!(
        required_files
            .iter()
            .all(|relative| seen.contains(relative.as_str()))
    );
    assert_eq!(file_total, unpacked_size_bytes);
    format!(
        "static BUILT_IN: Delivery = Delivery {{ version: {version:?}, asset: {asset:?}, download_url: {download_url:?}, size_bytes: {size_bytes}, sha256: {sha256:?}, unpacked_size_bytes: {unpacked_size_bytes}, files: &[\n{file_source}    ] }};\n"
    )
}

fn packaged_files(worker: &Worker) -> Vec<String> {
    let inputs: Value = serde_json::from_str(worker.inputs).expect("invalid package inputs");
    let pinned = ["models", "licenses"]
        .into_iter()
        .flat_map(|section| inputs[section].as_array().expect("package inventory"))
        .map(|item| item["path"].as_str().expect("package file"));
    worker
        .added
        .iter()
        .chain(&ALWAYS_ADDED)
        .copied()
        .chain(pinned)
        .map(str::to_owned)
        .collect()
}

fn required_string<'a>(value: &'a Map<String, Value>, field: &str, path: &Path) -> &'a str {
    value
        .get(field)
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| panic!("{} is missing {field}", path.display()))
}

fn required_u64(value: &Map<String, Value>, field: &str, path: &Path) -> u64 {
    value
        .get(field)
        .and_then(Value::as_u64)
        .filter(|value| *value > 0)
        .unwrap_or_else(|| panic!("{} has invalid {field}", path.display()))
}

fn validate_identifier(value: &str, path: &Path) {
    assert!(
        value.len() <= 80
            && value.bytes().all(|byte| {
                byte.is_ascii_lowercase()
                    || byte.is_ascii_digit()
                    || matches!(byte, b'.' | b'-' | b'_')
            }),
        "{} contains an invalid identifier",
        path.display()
    );
}

fn validate_sha256(value: &str, path: &Path) {
    assert!(
        value.len() == 64
            && value
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)),
        "{} contains an invalid SHA-256",
        path.display()
    );
}
