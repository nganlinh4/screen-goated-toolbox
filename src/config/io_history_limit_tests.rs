//! A loaded history limit follows `maxItemsRange` from
//! `parity-fixtures/history-ui/state-machine.json`; an out-of-range saved value
//! must not prune the whole history at startup.

use super::migrate_config;
use crate::config::Config;

#[test]
fn existing_limit_migrates_once_then_the_collections_change_independently() {
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../parity-fixtures/history-ui/state-machine.json"
    ))
    .unwrap();
    let rule = &fixture["retention"];
    let value = |key: &str| rule[key].as_u64().unwrap() as usize;
    let mut config: Config = serde_json::from_value(serde_json::json!({
        "max_history_items": value("legacyMaxItems")
    }))
    .unwrap();
    migrate_config(&mut config);
    assert_eq!(config.max_creation_items, value("migratedCreationItems"));
    config.max_history_items = value("libraryAfterApply");
    let mut reloaded: Config =
        serde_json::from_value(serde_json::to_value(config).unwrap()).unwrap();
    assert_eq!(
        reloaded.max_creation_items,
        value("creationAfterLibraryChange")
    );
    reloaded.max_creation_items = value("creationAfterApply");
    migrate_config(&mut reloaded);
    assert_eq!(
        reloaded.max_history_items,
        value("libraryAfterCreationChange")
    );
    assert_eq!(
        Config::default().max_creation_items as u64,
        fixture["defaultMaxItems"].as_u64().unwrap()
    );
}

#[test]
fn recorder_cleanup_requires_explicit_opt_in_and_limits_survive_reload() {
    for (saved, expected) in [(0, (5, 10, 4)), (999, (50, 100, 24))] {
        let mut config: Config = serde_json::from_value(serde_json::json!({
            "max_screen_record_projects": saved,
            "max_screen_record_recent_uploads": saved,
        }))
        .unwrap();
        config.tts_playground.recent_clip_limit = saved;
        migrate_config(&mut config);
        assert!(!config.auto_delete_recorded_projects);
        config.auto_delete_recorded_projects = true;
        let mut reloaded: Config =
            serde_json::from_value(serde_json::to_value(config).unwrap()).unwrap();
        migrate_config(&mut reloaded);
        assert!(reloaded.auto_delete_recorded_projects);
        assert_eq!(
            (
                reloaded.tts_playground.recent_clip_limit,
                reloaded.max_screen_record_projects,
                reloaded.max_screen_record_recent_uploads
            ),
            expected
        );
    }
}

#[test]
fn loaded_history_limit_is_bounded_by_the_shared_range() {
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../parity-fixtures/history-ui/state-machine.json"
    ))
    .unwrap();
    let minimum = fixture["maxItemsRange"]["min"].as_u64().unwrap() as usize;
    let maximum = fixture["maxItemsRange"]["max"].as_u64().unwrap() as usize;
    let default = fixture["defaultMaxItems"].as_u64().unwrap() as usize;
    assert_eq!(
        (minimum, maximum),
        (
            crate::config::types::MIN_HISTORY_LIMIT,
            crate::config::types::MAX_HISTORY_LIMIT
        )
    );
    for (saved, expected) in [
        (0, minimum),
        (minimum - 1, minimum),
        (minimum, minimum),
        (default, default),
        (maximum, maximum),
        (maximum + 1, maximum),
        (usize::MAX, maximum),
    ] {
        let mut config = Config {
            max_history_items: saved,
            max_creation_items: saved,
            ..Default::default()
        };
        migrate_config(&mut config);
        assert_eq!(config.max_history_items, expected, "saved {saved}");
        assert_eq!(config.max_creation_items, expected, "saved {saved}");
    }
}
