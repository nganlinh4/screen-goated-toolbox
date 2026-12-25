use std::collections::HashSet;
use std::fs;
use std::path::Path;

use serde_json::{Map, Value};

const DEFAULT_MANIFEST: &str = "component-delivery/windows/visual-grounder-v1.json";
const RUNTIME_ID: &str = "llama-vulkan-runtime";
const MODEL_ID: &str = "visual-grounder-deixis-0.8b";

pub(crate) fn generate(manifest_dir: &Path, out_dir: &Path) {
    let selected = crate::delivery_channel::select(manifest_dir, DEFAULT_MANIFEST);
    let configured = selected.path;
    assert!(
        configured.is_file(),
        "missing verified visual grounder delivery: {}",
        configured.display()
    );
    let generated = delivery_source(&configured, selected.channel);
    let output = out_dir.join("visual_grounder_delivery.rs");
    fs::write(&output, generated)
        .unwrap_or_else(|error| panic!("failed to write {}: {error}", output.display()));
}

fn delivery_source(path: &Path, channel: crate::delivery_channel::DeliveryChannel) -> String {
    let raw = fs::read_to_string(path)
        .unwrap_or_else(|error| panic!("failed to read {}: {error}", path.display()));
    let value: Value = serde_json::from_str(&raw)
        .unwrap_or_else(|error| panic!("invalid {}: {error}", path.display()));
    let root = value
        .as_object()
        .unwrap_or_else(|| panic!("{} must contain an object", path.display()));
    assert_eq!(required_u64(root, "schemaVersion", path), 1);
    assert_eq!(required_string(root, "architecture", path), "x64");

    let runtime = root
        .get("runtime")
        .and_then(Value::as_object)
        .unwrap_or_else(|| panic!("{} is missing runtime", path.display()));
    let model = root
        .get("model")
        .and_then(Value::as_object)
        .unwrap_or_else(|| panic!("{} is missing model", path.display()));

    let rt_src = emit_package(
        "RUNTIME_DELIVERY",
        RUNTIME_ID,
        &["bin/x64/llama-server.exe"],
        runtime,
        path,
        channel,
    );
    let model_src = emit_package(
        "MODEL_DELIVERY",
        MODEL_ID,
        &[
            "models/deixis-0.8b/Deixis-0.8B-Q4_K_M.gguf",
            "models/deixis-0.8b/mmproj-Deixis-0.8B-Q8_0.gguf",
        ],
        model,
        path,
        channel,
    );
    format!("{rt_src}\n{model_src}")
}

fn emit_package(
    const_name: &str,
    expected_id: &str,
    required_paths: &[&str],
    pkg: &Map<String, Value>,
    path: &Path,
    channel: crate::delivery_channel::DeliveryChannel,
) -> String {
    assert_eq!(required_string(pkg, "id", path), expected_id);
    let version = required_string(pkg, "version", path);
    validate_identifier(version, path);
    let sha256 = required_string(pkg, "sha256", path);
    validate_sha256(sha256, path);
    let asset = required_string(pkg, "asset", path);
    assert_eq!(
        asset,
        format!("{expected_id}-{version}-{}.zip", &sha256[..16]),
        "{} asset must be versioned and content-addressed",
        path.display()
    );
    let download_url = required_string(pkg, "downloadUrl", path);
    crate::delivery_channel::assert_owned_asset_url(
        channel,
        asset,
        download_url,
        &format!("{expected_id} URL"),
    );
    let size_bytes = required_u64(pkg, "sizeBytes", path);
    let unpacked_size_bytes = required_u64(pkg, "unpackedSizeBytes", path);
    let files = pkg
        .get("files")
        .and_then(Value::as_array)
        .unwrap_or_else(|| panic!("{} {expected_id} has no files", path.display()));
    assert!(!files.is_empty() && files.len() <= 64);

    let mut seen = HashSet::new();
    let mut file_total = 0_u64;
    let mut file_source = String::new();
    for file in files {
        let file = file
            .as_object()
            .unwrap_or_else(|| panic!("{} contains an invalid file", path.display()));
        let relative = required_string(file, "path", path);
        assert!(
            !relative.starts_with('/')
                && !relative.contains('\\')
                && !relative.contains("..")
                && seen.insert(relative),
            "{} contains invalid or duplicate path {relative}",
            path.display()
        );
        let file_size = required_u64(file, "sizeBytes", path);
        file_total = file_total
            .checked_add(file_size)
            .expect("file size overflow");
        let file_sha = required_string(file, "sha256", path);
        validate_sha256(file_sha, path);
        file_source.push_str(&format!(
            "        GrounderFile {{ path: {relative:?}, size_bytes: {file_size}, sha256: {file_sha:?} }},\n"
        ));
    }
    for req in required_paths {
        assert!(
            seen.contains(*req),
            "{} {expected_id} is missing required file {req}",
            path.display()
        );
    }
    assert_eq!(file_total, unpacked_size_bytes);
    format!(
        "const {const_name}: Option<GrounderPackage> = Some(GrounderPackage {{ id: {expected_id:?}, version: {version:?}, asset: {asset:?}, download_url: {download_url:?}, size_bytes: {size_bytes}, sha256: {sha256:?}, unpacked_size_bytes: {unpacked_size_bytes}, files: &[\n{file_source}    ] }});\n"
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
        "{} contains an invalid identifier {value:?}",
        path.display()
    );
}

fn validate_sha256(value: &str, path: &Path) {
    assert!(
        value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit()),
        "{} contains an invalid sha256 {value:?}",
        path.display()
    );
}
