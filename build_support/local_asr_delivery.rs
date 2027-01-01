use std::collections::HashSet;
use std::fs;
use std::path::Path;

use serde_json::{Map, Value};

/// One contract per runtime, each with the exact files it delivers. The first keeps
/// its historical local-ASR name.
struct Runtime {
    manifest: &'static str,
    id: &'static str,
    files: &'static [&'static str],
}

const RUNTIMES: [Runtime; 2] = [
    Runtime {
        manifest: "component-delivery/windows/local-asr-v1.json",
        id: "onnx-directml-runtime",
        files: &[
            "bin/x64/onnxruntime.dll",
            "bin/x64/onnxruntime_providers_shared.dll",
            "bin/x64/DirectML.dll",
            "licenses/onnxruntime-LICENSE.txt",
            "licenses/onnxruntime-ThirdPartyNotices.txt",
            "licenses/directml-LICENSE-CODE.txt",
            "licenses/directml-LICENSE.txt",
            "licenses/directml-ThirdPartyNotices.txt",
        ],
    },
    Runtime {
        manifest: "component-delivery/windows/openvino-v1.json",
        id: "openvino-runtime",
        files: &[
            "bin/x64/openvino.dll",
            "bin/x64/openvino_c.dll",
            "bin/x64/openvino_intel_cpu_plugin.dll",
            "bin/x64/openvino_onnx_frontend.dll",
            "bin/x64/tbb12.dll",
            "licenses/LICENSE",
            "licenses/onednn_third-party-programs.txt",
            "licenses/onetbb_third-party-programs.txt",
            "licenses/runtime-third-party-programs.txt",
        ],
    },
];

pub(crate) fn generate(manifest_dir: &Path, out_dir: &Path) {
    let mut source = String::from("const LOCAL_ASR_DELIVERIES: &[LocalAsrDelivery] = &[\n");
    for runtime in &RUNTIMES {
        let selected = crate::delivery_channel::select(manifest_dir, runtime.manifest);
        assert!(
            selected.path.is_file(),
            "missing verified runtime delivery: {}",
            selected.path.display()
        );
        source.push_str(&delivery_source(runtime, &selected.path, selected.channel));
    }
    source.push_str("];\n");
    let output = out_dir.join("local_asr_delivery.rs");
    fs::write(&output, source)
        .unwrap_or_else(|error| panic!("failed to write {}: {error}", output.display()));
}

fn delivery_source(
    runtime: &Runtime,
    path: &Path,
    channel: crate::delivery_channel::DeliveryChannel,
) -> String {
    let raw = fs::read_to_string(path)
        .unwrap_or_else(|error| panic!("failed to read {}: {error}", path.display()));
    let value: Value = serde_json::from_str(&raw)
        .unwrap_or_else(|error| panic!("invalid {}: {error}", path.display()));
    assert_eq!(
        value.get("schemaVersion").and_then(Value::as_u64),
        Some(1),
        "{} uses an unsupported delivery schema",
        path.display()
    );
    let components = value
        .get("windows")
        .and_then(Value::as_object)
        .unwrap_or_else(|| panic!("{} is missing windows delivery data", path.display()));
    assert_eq!(
        required_string(components, "architecture", path),
        "x64",
        "{} must contain Windows x64 packages",
        path.display()
    );
    let entries = components
        .get("components")
        .and_then(Value::as_array)
        .unwrap_or_else(|| panic!("{} is missing windows.components", path.display()));
    let [entry] = entries.as_slice() else {
        panic!("{} must deliver exactly one runtime", path.display());
    };
    let entry = entry
        .as_object()
        .unwrap_or_else(|| panic!("{} contains an invalid component", path.display()));
    let Runtime {
        id,
        files: expected_files,
        ..
    } = *runtime;
    assert_eq!(
        required_string(entry, "id", path),
        id,
        "{} delivers another component",
        path.display()
    );
    let version = required_string(entry, "version", path);
    validate_identifier(version, path);
    let sha256 = required_string(entry, "sha256", path);
    validate_sha256(sha256, path);
    let asset = required_string(entry, "asset", path);
    assert_eq!(
        asset,
        format!("{id}-{version}-{}.zip", &sha256[..16]),
        "{} asset must be versioned and content-addressed",
        path.display()
    );
    let download_url = required_string(entry, "downloadUrl", path);
    crate::delivery_channel::assert_owned_asset_url(channel, asset, download_url, "local-ASR URL");
    let size_bytes = required_u64(entry, "sizeBytes", path);
    let unpacked_size_bytes = required_u64(entry, "unpackedSizeBytes", path);
    let files = entry
        .get("files")
        .and_then(Value::as_array)
        .unwrap_or_else(|| panic!("{} component {id} has no files", path.display()));
    assert_eq!(
        files.len(),
        expected_files.len(),
        "{} component {id} has an unexpected file count",
        path.display()
    );
    let mut seen_files = HashSet::new();
    let mut file_total = 0_u64;
    let mut file_source = String::new();
    for file in files {
        let file = file
            .as_object()
            .unwrap_or_else(|| panic!("{} contains an invalid file", path.display()));
        let relative = required_string(file, "path", path);
        assert!(
            expected_files.contains(&relative),
            "{} component {id} contains unexpected file {relative}",
            path.display()
        );
        assert!(
            seen_files.insert(relative),
            "{} component {id} repeats file {relative}",
            path.display()
        );
        let file_size = required_u64(file, "sizeBytes", path);
        file_total = file_total
            .checked_add(file_size)
            .expect("file size overflow");
        let file_sha = required_string(file, "sha256", path);
        validate_sha256(file_sha, path);
        file_source.push_str(&format!(
            "            LocalAsrFile {{ path: {relative:?}, size_bytes: {file_size}, sha256: {file_sha:?} }},\n"
        ));
    }
    assert_eq!(
        file_total,
        unpacked_size_bytes,
        "{} component {id} unpacked total is inconsistent",
        path.display()
    );
    format!(
        "    LocalAsrDelivery {{ id: {id:?}, version: {version:?}, download_url: {download_url:?}, size_bytes: {size_bytes}, sha256: {sha256:?}, unpacked_size_bytes: {unpacked_size_bytes}, files: &[\n{file_source}        ] }},\n"
    )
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
