use std::collections::HashSet;
use std::fmt::Write;
use std::fs;
use std::path::Path;

use serde_json::{Map, Value};

const FONTS_MANIFEST: &str = "component-delivery/fonts-v1.json";
const RESULT_ASSETS_MANIFEST: &str = "component-delivery/result-assets-v1.json";

pub(crate) fn generate(manifest_dir: &Path, out_dir: &Path) {
    generate_one(
        manifest_dir,
        out_dir,
        FONTS_MANIFEST,
        "windows",
        "product-fonts-windows",
        "sgt-fonts-windows-v1",
        "fonts_delivery.rs",
    );
    generate_one(
        manifest_dir,
        out_dir,
        RESULT_ASSETS_MANIFEST,
        "resultAssets",
        "result-rendering-assets",
        "sgt-result-assets-v1",
        "result_assets_delivery.rs",
    );
}

fn generate_one(
    manifest_dir: &Path,
    out_dir: &Path,
    manifest_rel: &str,
    section_key: &str,
    expected_id: &str,
    asset_prefix: &str,
    output_name: &str,
) {
    let selected = crate::delivery_channel::select(manifest_dir, manifest_rel);
    let raw = fs::read_to_string(&selected.path).unwrap_or_else(|error| {
        panic!(
            "failed to read UI asset delivery {}: {error}",
            selected.path.display()
        )
    });
    let root: Value = serde_json::from_str(&raw)
        .unwrap_or_else(|error| panic!("invalid UI asset delivery {manifest_rel}: {error}"));
    assert_eq!(
        root["schemaVersion"].as_u64(),
        Some(1),
        "{manifest_rel} uses an unsupported delivery schema"
    );
    let record = root[section_key]
        .as_object()
        .unwrap_or_else(|| panic!("{manifest_rel} is missing {section_key}"));
    assert_eq!(
        required_str(record, "id", manifest_rel),
        expected_id,
        "{manifest_rel} id mismatch"
    );
    let asset = required_str(record, "asset", manifest_rel);
    let url = required_str(record, "downloadUrl", manifest_rel);
    let sha256 = required_str(record, "sha256", manifest_rel);
    let digest = decode_sha(sha256, manifest_rel);
    assert_eq!(
        asset,
        format!("{asset_prefix}-{}.zip", &sha256[..16]),
        "{manifest_rel} asset is not content-addressed"
    );
    crate::delivery_channel::assert_candidate_asset_url(selected.channel, asset, url, expected_id);
    let size_bytes = record["sizeBytes"].as_u64().unwrap_or(0);
    let unpacked_bytes = record["unpackedSizeBytes"].as_u64().unwrap_or(0);
    assert!(
        (1..=(64 << 20)).contains(&size_bytes) && (1..=(64 << 20)).contains(&unpacked_bytes),
        "{manifest_rel} sizes out of bounds"
    );
    let files = record["files"]
        .as_array()
        .unwrap_or_else(|| panic!("{manifest_rel} has no files"));
    assert!(!files.is_empty() && files.len() <= 64);
    let mut paths = HashSet::new();
    let mut entries = String::new();
    let mut sum = 0_u64;
    for file in files {
        let obj = file.as_object().expect("file entry must be an object");
        let path = required_str(obj, "path", manifest_rel);
        assert!(
            !path.is_empty()
                && !path.contains(['\\', ':', '\0'])
                && paths.insert(path.to_ascii_lowercase())
                && path
                    .split('/')
                    .all(|seg| !seg.is_empty() && seg != "." && seg != ".."),
            "{manifest_rel} contains an unsafe or repeated path {path}"
        );
        let fsize = obj["sizeBytes"].as_u64().unwrap_or(0);
        assert!(fsize > 0, "{manifest_rel} file {path} has invalid size");
        let hash = decode_sha(required_str(obj, "sha256", manifest_rel), path);
        writeln!(
            entries,
            "PackFile {{ path: {path:?}, size_bytes: {fsize}, sha256: {hash:?} }},"
        )
        .unwrap();
        sum = sum.checked_add(fsize).expect("size overflow");
    }
    assert_eq!(
        sum, unpacked_bytes,
        "{manifest_rel} unpackedSizeBytes mismatch"
    );
    // Only the selected host's records enter the binary. The compiled
    // contract never needs JSON parsing or owned strings during launch.
    let key = &sha256[..16];
    let generated = format!(
        "PackContract {{ id: {expected_id:?}, asset: {asset:?}, download_url: {url:?},
        size_bytes: {size_bytes}, sha256: {digest:?}, cache_key: {key:?},
        unpacked_size_bytes: {unpacked_bytes}, files: &[{entries}] }}"
    );
    fs::write(out_dir.join(output_name), generated)
        .unwrap_or_else(|error| panic!("failed to write {output_name}: {error}"));
}

fn required_str<'a>(map: &'a Map<String, Value>, key: &str, manifest: &str) -> &'a str {
    map.get(key)
        .and_then(Value::as_str)
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| panic!("{manifest} is missing {key}"))
}

fn decode_sha(value: &str, label: &str) -> [u8; 32] {
    assert!(
        value.len() == 64
            && value
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
        "{label} has invalid sha256"
    );
    std::array::from_fn(|i| u8::from_str_radix(&value[i * 2..i * 2 + 2], 16).unwrap())
}
