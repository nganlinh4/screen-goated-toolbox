use crate::paths::TestTempDir;
use std::fs::OpenOptions;
use std::os::windows::fs::OpenOptionsExt;

use serde_json::Value;
use windows::Win32::Storage::FileSystem::{FILE_SHARE_READ, FILE_SHARE_WRITE};

use super::*;

fn document() -> Value {
    serde_json::from_str(include_str!(
        "../../../../../parity-fixtures/translation-gummy/transcript-persistence.json"
    ))
    .unwrap()
}

#[test]
fn transcript_failures_name_the_affected_data_and_recovery_step() {
    let messages = &document()["failureMessages"];
    for language in ["en", "vi", "ko"] {
        let locale = crate::gui::locale::LocaleText::get(language);
        let text = &locale.translation_gummy;
        let expected = &messages[language];
        assert_eq!(failure_message(text, false, false), None);
        assert_eq!(
            failure_message(text, false, true).unwrap(),
            expected["write"]
        );
        assert_eq!(failure_message(text, true, true).unwrap(), expected["load"]);
        assert_eq!(
            failure_message(text, true, false).unwrap(),
            expected["load"]
        );
    }
}

#[test]
fn gummy_persistence_preserves_old_bytes_on_replacement_failure_and_retries() {
    let contract = document();
    assert_eq!(
        contract["windowsReplacement"]["failedReplacementPreservesOldBytes"],
        true
    );
    assert_eq!(
        contract["windowsReplacement"]["retryAfterFailureSucceeds"],
        true
    );
    assert_eq!(
        contract["windowsReplacement"]["temporaryFilesRemainAfterHandledFailure"],
        false
    );
    let fixture = TestTempDir::new("transcripts");
    let path = fixture.join("history.json");
    let old = br#"[{"role":"output","text":"previous","lang":""}]"#;
    std::fs::write(&path, old).unwrap();
    assert_eq!(load_at(&path, 200).unwrap()[0].text, "previous");
    let held = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ.0 | FILE_SHARE_WRITE.0)
        .open(&path)
        .unwrap();
    let rows: Vec<PersistedTranscript> =
        serde_json::from_value(contract["cases"][0]["persisted"].clone()).unwrap();
    let result = write_snapshot(&path, &rows);
    let bytes_after_failure = std::fs::read(&path).unwrap();
    drop(held);
    assert!(
        result.is_err(),
        "replacement denial must be returned to the save caller"
    );
    assert_eq!(
        bytes_after_failure, old,
        "a failed save must retain the prior complete history"
    );
    assert_eq!(
        std::fs::read_dir(&fixture).unwrap().count(),
        1,
        "failed temporary sibling removed"
    );
    write_snapshot(&path, &rows).unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&std::fs::read(&path).unwrap()).unwrap(),
        contract["cases"][0]["persisted"]
    );
    assert_eq!(std::fs::read_dir(&fixture).unwrap().count(), 1);
}

#[test]
fn gummy_persistence_round_trips_finalized_rows_and_cleared_history() {
    let fixture = TestTempDir::new("transcripts");
    let path = fixture.join("history.json");
    let contract = document();
    assert_eq!(contract["version"], 1);
    for case in contract["cases"].as_array().unwrap() {
        let items = case["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| TranslationGummyTranscriptItem {
                id: item["id"].as_u64().unwrap(),
                role: match item["role"].as_str().unwrap() {
                    "input" => "input",
                    "output" => "output",
                    _ => "separator",
                },
                text: item["text"].as_str().unwrap().into(),
                is_final: item["isFinal"].as_bool().unwrap(),
                lang: item["lang"].as_str().unwrap().into(),
            })
            .collect::<Vec<_>>();
        write_snapshot(&path, &snapshot(&items)).unwrap();
        let saved: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(saved, case["persisted"]);
        let loaded = load_at(&path, 200).unwrap();
        assert!(loaded.iter().all(|item| item.is_final));
        assert_eq!(
            serde_json::to_value(snapshot(&loaded)).unwrap(),
            case["persisted"]
        );
        assert_eq!(std::fs::read_dir(&fixture).unwrap().count(), 1);
    }
}

#[test]
fn unreadable_snapshots_are_not_empty_transcripts() {
    let root = TestTempDir::new("invalid-transcripts");
    let path = root.join("history.json");
    assert!(load_at(&path, 50).unwrap().is_empty());
    for invalid in [
        b"[broken".as_slice(),
        br#"[{"role":"unknown","text":"preserve","lang":""}]"#,
    ] {
        std::fs::write(&path, invalid).unwrap();
        assert!(load_at(&path, 50).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), invalid);
    }
}

#[test]
fn retention_and_pair_deletion_match_the_shared_contract() {
    let rule = &document()["retention"];
    assert_eq!(rule["settingsOnly"], true);
    assert_eq!(rule["commitOnRelease"], true);
    use crate::config::types::{MAX_TRANSCRIPT_ITEMS, MIN_TRANSCRIPT_ITEMS};
    assert_eq!(rule["minimum"], MIN_TRANSCRIPT_ITEMS);
    assert_eq!(rule["maximum"], MAX_TRANSCRIPT_ITEMS);
    assert_eq!(
        rule["default"],
        crate::config::TranslationGummySettings::default().max_transcript_items
    );
    for case in rule["cases"].as_array().unwrap() {
        let mut items = case["roles"]
            .as_array()
            .unwrap()
            .iter()
            .enumerate()
            .map(|(index, role)| TranslationGummyTranscriptItem {
                id: index as u64 + 1,
                role: match role.as_str().unwrap() {
                    "input" => "input",
                    "output" => "output",
                    _ => "separator",
                },
                text: String::new(),
                is_final: true,
                lang: String::new(),
            })
            .collect::<Vec<_>>();
        if let Some(delete) = case["delete"].as_u64() {
            super::super::remove_group(&mut items, delete);
        } else {
            prune_transcripts(&mut items, case["limit"].as_u64().unwrap() as usize);
        }
        assert_eq!(
            case["keep"],
            serde_json::json!(items.iter().map(|i| i.id).collect::<Vec<_>>())
        );
    }
}
