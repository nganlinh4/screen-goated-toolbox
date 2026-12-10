//! Replays the separation-level part of
//! `parity-fixtures/image-to-3d/worker-request-settings.json` against restored
//! Windows requests. Topology cases are replayed by the creation UI's
//! `worker-request-settings.test.ts`.

use super::restored_segmentation_level;
use serde_json::{Value, json};

fn fixture() -> Value {
    serde_json::from_str(include_str!(
        "../../../../../parity-fixtures/image-to-3d/worker-request-settings.json"
    ))
    .unwrap()
}

#[test]
fn shared_worker_request_separation_levels() {
    let fixture = fixture();
    for level in fixture["segmentationLevels"].as_array().unwrap() {
        assert_eq!(
            restored_segmentation_level(&json!({ "segmentationLevel": level })).unwrap(),
            level.as_str().unwrap()
        );
    }
    assert_eq!(
        restored_segmentation_level(&json!({})).unwrap(),
        fixture["legacySegmentationLevel"].as_str().unwrap()
    );
    let invalid = &fixture["invalidSegmentationLevel"];
    assert!(restored_segmentation_level(&json!({ "segmentationLevel": invalid })).is_err());
    assert!(
        restored_segmentation_level(&json!({ "generationSegmentationLevel": invalid })).is_err()
    );
}
