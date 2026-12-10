//! History media name rules shared with Android: the leaf rule, the extension
//! each item type produces, and the names only pre-proof writers produced.

use super::HistoryType;
use std::ops::RangeInclusive;
use std::path::{Component, Path};

pub(super) fn history_media_leaf(name: &str) -> bool {
    if name.trim().is_empty()
        || name == "."
        || name == ".."
        || name
            .chars()
            .any(|character| matches!(character, '/' | '\\' | ':') || (character as u32) < 32)
    {
        return false;
    }
    let mut components = Path::new(name).components();
    matches!(
        (components.next(), components.next()),
        (Some(Component::Normal(_)), None)
    )
}

pub(super) fn history_media_name_matches(item_type: &HistoryType, name: &str) -> bool {
    if !history_media_leaf(name) {
        return false;
    }
    let expected = match item_type {
        HistoryType::Image => "png",
        HistoryType::Audio => "wav",
        HistoryType::Text => "txt",
    };
    Path::new(name)
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case(expected))
}

/// True only for names a writer from before media proofs produced:
/// `img_*.png`, `audio_*.wav` or `text_*.txt`, where `*` is
/// `yyyyMMdd_HHmmss_` followed by nine fraction digits (Windows) or three
/// millisecond digits with an optional `_` and decimal id (Android). Current
/// writers append a process id and sequence (Windows) or use a UUID (Android),
/// so a match is never an in-flight creation or a proved file's name.
pub(super) fn legacy_media_name(name: &str) -> bool {
    let Some((stem, extension)) = name.rsplit_once('.') else {
        return false;
    };
    let Some((prefix, stamp)) = stem.split_once('_') else {
        return false;
    };
    if !matches!(
        (prefix, extension),
        ("img", "png") | ("audio", "wav") | ("text", "txt")
    ) {
        return false;
    }
    let digits = |field: &str, lengths: RangeInclusive<usize>| {
        lengths.contains(&field.len()) && field.bytes().all(|byte| byte.is_ascii_digit())
    };
    match stamp.split('_').collect::<Vec<_>>().as_slice() {
        [date, time, fraction] => {
            digits(date, 8..=8)
                && digits(time, 6..=6)
                && (digits(fraction, 9..=9) || digits(fraction, 3..=3))
        }
        [date, time, millis, id] => {
            digits(date, 8..=8)
                && digits(time, 6..=6)
                && digits(millis, 3..=3)
                && digits(id, 1..=19)
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> serde_json::Value {
        let text = match name {
            "media-names" => include_str!("../../parity-fixtures/history-ui/media-names.json"),
            "media-types" => include_str!("../../parity-fixtures/history-ui/media-types.json"),
            "legacy-media" => include_str!("../../parity-fixtures/history-ui/legacy-media.json"),
            other => panic!("unknown fixture {other}"),
        };
        let fixture: serde_json::Value = serde_json::from_str(text).unwrap();
        assert_eq!(fixture["schema_version"], 1);
        fixture
    }

    #[test]
    fn shared_media_name_cases_reject_non_leaf_paths() {
        for case in fixture("media-names")["cases"].as_array().unwrap() {
            assert_eq!(
                history_media_leaf(case["value"].as_str().unwrap()),
                case["valid"].as_bool().unwrap(),
                "{}",
                case["name"].as_str().unwrap()
            );
        }
    }

    #[test]
    fn shared_media_type_cases_reject_wrong_file_types() {
        for case in fixture("media-types")["cases"].as_array().unwrap() {
            let item_type = match case["type"].as_str().unwrap() {
                "IMAGE" => HistoryType::Image,
                "AUDIO" => HistoryType::Audio,
                "TEXT" => HistoryType::Text,
                _ => panic!("unknown media type"),
            };
            assert_eq!(
                history_media_name_matches(&item_type, case["name"].as_str().unwrap()),
                case["valid"].as_bool().unwrap(),
                "{}",
                case["name"].as_str().unwrap()
            );
        }
    }

    #[test]
    fn shared_legacy_name_cases_match_only_pre_proof_writers() {
        for case in fixture("legacy-media")["names"].as_array().unwrap() {
            let name = case["name"].as_str().unwrap();
            assert_eq!(
                legacy_media_name(name),
                case["legacy"].as_bool().unwrap(),
                "{name}"
            );
        }
    }
}
