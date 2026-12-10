//! Replays `parity-fixtures/preset-system/selection-copy.json` against the
//! Windows copy probe. Windows copies with the platform Ctrl+C shortcut and
//! never invokes a control, so the fixture's unrelated "Copy" button cannot be
//! reached; the probe must still keep the prior clipboard text out of the
//! selection and accept only what the copy produced.

use super::{PollVerdict, judge_poll};

#[test]
fn shared_selection_copy_cases() {
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../../parity-fixtures/preset-system/selection-copy.json"
    ))
    .unwrap();
    let unselected = fixture["unselectedClipboard"].as_str().unwrap();
    let selected = fixture["selectedText"].as_str().unwrap();
    assert!(fixture["unrelatedButtonText"].is_string());
    assert_eq!(fixture["expectedUnrelatedButtonInvocations"], 0);

    let baseline = 41;
    assert_eq!(
        judge_poll(baseline, baseline, Some(unselected)),
        PollVerdict::Wait,
        "existing clipboard text is not the selection"
    );
    assert_eq!(
        judge_poll(baseline, baseline + 1, Some(selected)),
        PollVerdict::Accept,
        "the copied selection is the clipboard source"
    );
}
