//! Which signed updates of the reader this app accepts.

use super::WORKER;

#[test]
fn tracked_contract_parses() {
    WORKER
        .parse(
            serde_json::from_str(include_str!(
                "../../../component-delivery/windows/screen-text-detector-v1.json"
            ))
            .unwrap(),
        )
        .unwrap();
}

/// A later version that declares no protocol; each test declares its own.
fn new_contract() -> serde_json::Value {
    let mut value: serde_json::Value = serde_json::from_str(include_str!(
        "../../../component-delivery/windows/screen-text-detector-v1.json"
    ))
    .unwrap();
    let component = value["component"].as_object_mut().unwrap();
    component.remove("protocol");
    component.insert("version".into(), "5.0.0".into());
    let asset = format!(
        "screen-text-detector-5.0.0-{}.zip",
        &component["sha256"].as_str().unwrap()[..16]
    );
    component.insert("asset".into(), asset.clone().into());
    component.insert(
        "downloadUrl".into(),
        format!(
            "{}{asset}",
            crate::component_registry::update_catalog::RUNTIME_BUNDLES_PREFIX
        )
        .into(),
    );
    value
}

#[test]
fn an_update_without_compatibility_metadata_cannot_switch_to_legacy() {
    assert!(WORKER.parse(new_contract()).is_err());
}

#[test]
fn a_compatible_update_keeps_its_declared_protocol_and_own_identity() {
    let mut value = new_contract();
    value["component"]["protocol"] = "sgts-v1".into();
    let delivery = WORKER.parse(value).unwrap();
    assert_eq!(delivery.version, "5.0.0");
}

#[test]
fn unknown_protocols_are_rejected_before_delivery_activation() {
    let mut value = new_contract();
    value["component"]["protocol"] = "sgts-v2".into();
    assert!(WORKER.parse(value).is_err());
}

/// Adds the legacy recognizer catalog, so only the protocol can refuse it.
fn with_legacy_inventory(mut value: serde_json::Value) -> serde_json::Value {
    let files = value["component"]["files"].as_array_mut().unwrap();
    let mut catalog = files[0].clone();
    catalog["path"] = "models/pp-ocr-screen-text/recognizers.json".into();
    files.push(catalog);
    value
}

#[test]
fn a_signed_update_cannot_select_the_retired_legacy_detector() {
    let mut value = with_legacy_inventory(new_contract());
    value["component"]["protocol"] = "sgtd-v4".into();
    let error = WORKER
        .parse(value)
        .err()
        .expect("legacy protocol must be refused");
    assert!(error.to_string().contains("retired"), "{error:#}");
}

#[test]
fn the_last_legacy_release_cannot_return_through_metadata_migration() {
    let mut value = with_legacy_inventory(new_contract());
    let component = value["component"].as_object_mut().unwrap();
    component.insert("version".into(), "3.2.18".into());
    let asset = format!(
        "screen-text-detector-3.2.18-{}.zip",
        &component["sha256"].as_str().unwrap()[..16]
    );
    component.insert(
        "downloadUrl".into(),
        format!(
            "{}{asset}",
            crate::component_registry::update_catalog::RUNTIME_BUNDLES_PREFIX
        )
        .into(),
    );
    component.insert("asset".into(), asset.into());
    assert!(WORKER.parse(value).is_err());
}
