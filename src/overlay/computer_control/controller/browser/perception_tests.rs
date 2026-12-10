use super::*;
use serde_json::json;

#[test]
fn perception_and_pointer_probe_share_one_structural_risk_rule() {
    for script in [PERCEPTION_JS, POINT_RISK_JS] {
        assert_eq!(script.matches("const riskOf =").count(), 1);
        assert_eq!(script.matches("const submitOf =").count(), 1);
        assert!(script.contains("input[type=password], input[autocomplete*=\"cc-\"]"));
        assert!(script.contains("Symbol.for('sgt.controller.private-state')"));
    }
    assert!(perception_js(12).contains("let id = 12;"));
    assert!(!perception_js(12).contains("let id = 0;"));
}

#[test]
fn a_probe_hit_carries_the_shared_element_identity_and_risk() {
    let probe = parse_probe(&json!({
        "documentId": "doc-1", "dpr": 1.25, "width": 800, "height": 600, "opaque": false,
        "hit": {"elementId": "node-a", "role": "button", "label": "Pay",
                "risk": "submits a password or payment details", "origin": "https://shop.example"}
    }))
    .unwrap();
    assert_eq!(probe.document_id, "doc-1");
    assert_eq!(probe.device_pixel_ratio, 1.25);
    assert_eq!(probe.viewport_css, (800.0, 600.0));
    let hit = probe.hit.unwrap();
    assert_eq!(hit.element_id, "node-a");
    assert_eq!(hit.risk, "submits a password or payment details");
}

#[test]
fn a_probe_without_identity_or_with_a_partial_hit_is_rejected() {
    assert!(parse_probe(&json!({"dpr": 1, "hit": null})).is_err());
    assert!(
        parse_probe(&json!({"documentId": "d", "hit": {"elementId": "", "risk": "x"}})).is_err()
    );
    assert!(parse_probe(&json!({"documentId": "d", "hit": {"elementId": "n"}})).is_err());
    let clear = parse_probe(&json!({"documentId": "d", "anyRisk": true, "hit": null})).unwrap();
    assert!(clear.any_risk);
    assert!(clear.hit.is_none());
    assert_eq!(clear.device_pixel_ratio, 1.0);
}

#[test]
fn a_non_finite_point_is_refused_before_any_page_script_runs() {
    assert!(probe_point_risk(1, Some((f64::NAN, 1.0))).is_err());
    assert!(probe_point_risk(1, Some((1.0, f64::INFINITY))).is_err());
}
