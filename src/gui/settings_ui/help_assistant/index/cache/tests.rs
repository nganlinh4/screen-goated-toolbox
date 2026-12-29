use super::*;
use crate::paths::TestTempDir;
use flate2::{Compression, write::GzEncoder};
use std::io::Write;

fn package(label: &str) -> (String, Vec<u8>, Vec<u8>) {
    let source = serde_json::to_vec(&serde_json::json!({
        "schemaVersion": 1, "entries": [
            {"path":"help","text":label,"platforms":["windows","android"]}
        ]
    }))
    .unwrap();
    let mut encoder = GzEncoder::new(Vec::new(), Compression::fast());
    encoder.write_all(&source).unwrap();
    let gzip = encoder.finish().unwrap();
    let hash = digest(&gzip);
    let asset = format!("help-index-v1-{}.json.gz", &hash[..16]);
    let manifest = serde_json::json!({
        "schemaVersion":1, "version":"1",
        "helpIndex": {
            "id":"help-index","asset":asset,"downloadUrl":format!("{PRODUCTION_PREFIX}{asset}"),
            "format":FORMAT,"sha256":hash,"sizeBytes":gzip.len(),
            "expandedSha256":digest(&source),"expandedSizeBytes":source.len(),"entryCount":1
        }
    });
    (manifest.to_string(), gzip, source)
}

#[test]
fn upgrades_use_one_compressed_slot_and_recover_offline() {
    let root = TestTempDir::new("help-upgrade");
    let fixture: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/parity-fixtures/mobile-shell/help-assistant.json"
    )))
    .unwrap();
    let case = fixture["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|value| value["name"] == "help_index_context")
        .unwrap();
    assert_eq!(case["cache_manifest_max_bytes"], MAX_MANIFEST);
    for label in ["first", "second", "third"] {
        let (manifest, gzip, _) = package(label);
        let size = 4 + manifest.len() + gzip.len();
        assert_eq!(load(&root, &manifest, |_| Ok(gzip)).unwrap()[0].text, label);
        assert_eq!(
            load(&root, &manifest, |_| panic!("cache miss")).unwrap()[0].text,
            label
        );
        assert_eq!(
            case["compressed_cache_slots"],
            fs::read_dir(&root).unwrap().count()
        );
        assert_eq!(fs::metadata(root.join(SLOT)).unwrap().len(), size as u64);
    }
    let (next, _, _) = package("replacement");
    let before = fs::read(root.join(SLOT)).unwrap();
    for failed in [Err("offline".to_string()), Ok(vec![1, 2])] {
        assert_eq!(load(&root, &next, |_| failed).unwrap()[0].text, "third");
        assert_eq!(fs::read(root.join(SLOT)).unwrap(), before);
    }
}

#[test]
fn rejects_corrupt_oversized_and_trailing_data() {
    let root = TestTempDir::new("help-bad-slot");
    let (manifest, gzip, _) = package("selected");
    publish(&root, &manifest, gzip).unwrap();
    let path = root.join(SLOT);
    let mut corrupt = fs::read(&path).unwrap();
    *corrupt.last_mut().unwrap() ^= 1;
    let mut trailer = fs::read(&path).unwrap();
    trailer.push(1);
    for data in [vec![255; 4], vec![0; 4], corrupt, trailer] {
        fs::write(&path, data).unwrap();
        assert!(load(&root, &manifest, |_| Err("offline".into())).is_err());
    }
}

#[test]
fn only_verified_legacy_copies_retire_after_successful_publication() {
    for changed in [false, true] {
        let root = TestTempDir::new("help-migrate");
        let (manifest, gzip, mut expanded) = package("old");
        let delivery = parse_delivery(&manifest).unwrap();
        let legacy = root.join(delivery.asset);
        let json = root.join("last-good.json");
        let marker = root.join("last-good.sha256");
        let other = root.join("help-index-v1-unrelated.json.gz");
        fs::write(&other, b"untouched").unwrap();
        fs::write(&legacy, gzip).unwrap();
        fs::write(&marker, delivery.expanded_sha256).unwrap();
        if changed {
            expanded[0] ^= 1;
        }
        fs::write(&json, &expanded).unwrap();
        fs::create_dir(root.join(SLOT)).unwrap();
        assert_eq!(load(&root, &manifest, |_| panic!()).unwrap()[0].text, "old");
        assert!(legacy.exists() && json.exists() && marker.exists());
        fs::remove_dir(root.join(SLOT)).unwrap();
        load(&root, &manifest, |_| panic!()).unwrap();
        assert!(!legacy.exists());
        assert_eq!(json.exists(), changed);
        assert_eq!(marker.exists(), changed);
        assert_eq!(fs::read(other).unwrap(), b"untouched");
        assert_eq!(load(&root, &manifest, |_| panic!()).unwrap()[0].text, "old");
    }
}

#[test]
fn previous_expanded_cache_requires_a_matching_digest() {
    let root = TestTempDir::new("help-offline");
    let (manifest, _, _) = package("replacement");
    let (_, _, legacy) = package("previous");
    fs::write(root.join("last-good.json"), &legacy).unwrap();
    let marker = root.join("last-good.sha256");
    fs::write(&marker, digest(&legacy)).unwrap();
    assert_eq!(
        load(&root, &manifest, |_| Err("offline".into())).unwrap()[0].text,
        "previous"
    );
    fs::write(marker, "a".repeat(65)).unwrap();
    assert!(load(&root, &manifest, |_| Err("offline".into())).is_err());
}
