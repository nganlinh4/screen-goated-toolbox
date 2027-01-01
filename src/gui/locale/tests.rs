use std::collections::BTreeMap;

use super::LocaleText;

const FIXTURE: &str = include_str!("../../../parity-fixtures/mobile-shell/ui-language-theme.json");

fn fixture_case<'a>(fixture: &'a serde_json::Value, name: &str) -> &'a serde_json::Value {
    fixture["cases"]
        .as_array()
        .expect("fixture cases")
        .iter()
        .find(|case| case["name"] == name)
        .unwrap_or_else(|| panic!("missing fixture case {name}"))
}

#[test]
fn locale_resolution_matches_shared_fixture() {
    let fixture: serde_json::Value = serde_json::from_str(FIXTURE).expect("valid fixture");
    let case = fixture_case(
        &fixture,
        "locale_resolution_uses_explicit_code_and_falls_back_to_english",
    );

    for resolution in case["cases"].as_array().expect("resolution cases") {
        let input = resolution["input"].as_str().expect("input");
        let expected = resolution["expected_locale_code"]
            .as_str()
            .expect("expected locale code");
        assert_eq!(
            LocaleText::get(input).locale_code,
            expected,
            "input {input:?}"
        );
    }
}

#[test]
fn localized_preview_templates_match_shared_fixture() {
    let fixture: serde_json::Value = serde_json::from_str(FIXTURE).expect("valid fixture");
    let case = fixture_case(
        &fixture,
        "localized_preview_text_comes_from_ui_language_bundle",
    );
    let voice_name = case["voice_name"].as_str().expect("voice name");
    let expected_count = case["expected_template_count"]
        .as_u64()
        .expect("template count") as usize;

    for expected in case["locales"].as_array().expect("preview locales") {
        let language = expected["ui_language"].as_str().expect("UI language");
        let prefix = expected["expected_prefix"].as_str().expect("prefix");
        let expected_first = expected["expected_first_rendered"]
            .as_str()
            .expect("rendered preview");
        let locale = LocaleText::get(language);
        assert_eq!(
            locale.tts_settings.tts_preview_texts.len(),
            expected_count,
            "{language}"
        );
        let rendered = locale.tts_settings.tts_preview_texts[0].replace("{}", voice_name);
        assert!(rendered.starts_with(prefix), "{language}: {rendered}");
        assert_eq!(rendered, expected_first, "{language}");
    }
}

fn public_field_names(source: &str) -> Vec<&str> {
    source
        .lines()
        .filter_map(|line| line.trim().strip_prefix("pub "))
        .filter_map(|line| line.split_once(':').map(|(name, _)| name.trim()))
        .collect()
}

#[test]
fn locale_root_contains_only_the_twenty_typed_sections() {
    let LocaleText {
        locale_code: _,
        badge: _,
        workspace: _,
        preset_basics: _,
        desktop_settings: _,
        preset_editor: _,
        global_settings: _,
        tts_playground: _,
        model_catalog: _,
        tts_settings: _,
        tts_advanced: _,
        realtime: _,
        live_translate: _,
        screen_translate: _,
        shell: _,
        translation_gummy: _,
        tool_runtime: _,
        overlay: _,
        auxiliary: _,
        failure: _,
        computer_control: _,
    } = LocaleText::get("en");

    assert_eq!(
        public_field_names(include_str!("text.rs")),
        [
            "locale_code",
            "badge",
            "workspace",
            "preset_basics",
            "desktop_settings",
            "preset_editor",
            "global_settings",
            "tts_playground",
            "model_catalog",
            "tts_settings",
            "tts_advanced",
            "realtime",
            "live_translate",
            "screen_translate",
            "shell",
            "translation_gummy",
            "tool_runtime",
            "overlay",
            "auxiliary",
            "failure",
            "computer_control",
        ]
    );
}

#[test]
fn locale_leaf_fields_have_one_section_owner() {
    let sections = [
        ("badge", include_str!("badge.rs"), 54),
        ("workspace", include_str!("workspace.rs"), 27),
        ("preset_basics", include_str!("preset_basics.rs"), 40),
        ("desktop_settings", include_str!("desktop_settings.rs"), 43),
        ("preset_editor", include_str!("preset_editor.rs"), 51),
        ("global_settings", include_str!("global_settings.rs"), 41),
        ("tts_playground", include_str!("tts_playground.rs"), 41),
        ("model_catalog", include_str!("model_catalog.rs"), 34),
        ("tts_settings", include_str!("tts_settings.rs"), 30),
        ("tts_advanced", include_str!("tts_advanced.rs"), 8),
        ("realtime", include_str!("realtime.rs"), 40),
        ("live_translate", include_str!("live_translate.rs"), 11),
        ("screen_translate", include_str!("screen_translate.rs"), 42),
        ("shell", include_str!("shell.rs"), 69),
        (
            "translation_gummy",
            include_str!("translation_gummy.rs"),
            32,
        ),
        ("tool_runtime", include_str!("tool_runtime.rs"), 2),
        ("overlay", include_str!("overlay.rs"), 51),
        ("auxiliary", include_str!("auxiliary.rs"), 12),
        ("failure", include_str!("failure.rs"), 33),
        ("computer_control", include_str!("computer_control.rs"), 20),
    ];
    let mut owners = BTreeMap::new();

    for (section, source, expected_count) in sections {
        let fields = public_field_names(source);
        assert_eq!(fields.len(), expected_count, "{section}");
        for field in fields {
            assert!(
                owners.insert(field, section).is_none(),
                "{field} has more than one section owner"
            );
        }
    }

    assert_eq!(owners.len(), 681);
    assert_eq!(owners["transcript_load_failed"], "translation_gummy");
    assert_eq!(owners["transcript_write_failed"], "translation_gummy");
    assert_eq!(owners["history_write_failed"], "workspace");
    assert_eq!(owners["history_load_failed"], "workspace");
    for field in [
        "admin_startup_protected_location",
        "admin_startup_conflict",
        "admin_startup_operation_failed",
        "admin_startup_uncertain",
        "admin_startup_path_too_long",
    ] {
        assert_eq!(owners[field], "desktop_settings");
    }
    assert_eq!(owners["tts_preview_english_sample"], "tts_settings");
    assert_eq!(
        owners["screen_translate_subtitle_display_changed"],
        "screen_translate"
    );
    assert_eq!(owners["cancel_label"], "preset_basics");
    assert_eq!(owners["favorites_keep_open"], "shell");
    assert_eq!(owners["download"], "auxiliary");
    assert_eq!(owners["managed_tools"], "auxiliary");
    assert_eq!(owners["realtime_app_loading"], "realtime");
    assert_eq!(owners["live_translate_title"], "live_translate");
    assert_eq!(owners["restart_in_progress_title"], "badge");
    assert_eq!(owners["restart_in_progress_body"], "badge");
    assert_eq!(owners["restart_launch_failed_title"], "shell");
    assert_eq!(owners["restart_launch_failed_body"], "shell");
    assert_eq!(owners["restart_launch_retry"], "shell");
    assert_eq!(owners["restart_launch_cancel"], "shell");
    assert_eq!(owners["drop_unsupported"], "shell");
    assert_eq!(owners["drop_too_large"], "shell");
    assert_eq!(owners["drop_read_failed"], "shell");
    assert_eq!(owners["drop_busy"], "shell");
    assert_eq!(owners["drop_process_failed"], "shell");
    assert_eq!(owners["text_input_unavailable"], "shell");
    assert_eq!(owners["text_input_delivery_failed"], "shell");
    assert_eq!(owners["text_input_delivery_uncertain"], "shell");
    assert_eq!(owners["graph_invalid_readonly"], "preset_editor");
    assert_eq!(owners["feature_text_to_speech"], "failure");
    assert_eq!(owners["auto_paste_stopped_focus"], "overlay");
    assert_eq!(owners["overlay_copy_color_failed"], "overlay");
    assert_eq!(owners["paste_no_text_box"], "overlay");
    assert_eq!(owners["hotkey_taken_fmt"], "preset_basics");
    assert_eq!(owners["tts_playground_generated_fmt"], "tts_playground");
}

#[test]
fn templated_notices_keep_their_placeholders_in_every_language() {
    for code in ["en", "ko", "vi"] {
        let locale = LocaleText::get(code);
        for template in [
            locale.preset_basics.hotkey_taken_fmt,
            locale.preset_basics.hotkey_unavailable_fmt,
        ] {
            assert!(template.contains("{hotkey}"), "{code}: {template}");
        }
        let generated = locale.tts_playground.tts_playground_generated_fmt;
        assert!(generated.contains("{ms}"), "{code}: {generated}");
        for (template, placeholder) in [
            (locale.tts_playground.tts_playground_saved_fmt, "{path}"),
            (
                locale.tts_playground.tts_playground_previewing_fmt,
                "{voice}",
            ),
            (
                locale.tts_playground.tts_playground_mic_saved_fmt,
                "{seconds}",
            ),
        ] {
            assert!(template.contains(placeholder), "{code}: {template}");
        }
    }
}

#[test]
fn downloaded_tools_progress_and_cards_are_localized() {
    assert_eq!(
        public_field_names(include_str!("managed_tools.rs")).len(),
        127
    );
    let english = LocaleText::get("en");
    for code in ["en", "ko", "vi"] {
        let locale = LocaleText::get(code);
        let badge = &locale.badge;
        for template in [
            badge.downloading_component_fmt,
            badge.preparing_component_fmt,
            badge.checking_component_fmt,
            badge.finalizing_component_fmt,
            badge.component_installed_fmt,
            badge.component_install_failed_fmt,
            badge.removing_component_fmt,
            badge.component_removed_fmt,
            badge.component_remove_failed_fmt,
        ] {
            assert!(template.contains("{name}"), "{code}: {template}");
        }
        let managed = &locale.auxiliary.managed_tools;
        assert!(managed.tool_version_fmt.contains("{version}"));
        for template in [
            managed.tool_recovery_removed_fmt,
            managed.tool_recovery_kept_fmt,
            managed.downloaded_tools_clean_complete_with_errors_fmt,
        ] {
            assert!(template.contains("{count}"), "{code}: {template}");
        }
        for value in [
            managed.tool_recovery_details,
            managed.tool_recovery_unverified,
            managed.tool_recovery_inventory_error,
            managed.tool_recovery_cleanup_failed,
            managed.tool_installed,
            managed.tool_screen_recorder_card,
            managed.tool_screen_translate_card,
            managed.tool_screen_translate_detector,
            managed.tool_desc_screen_translate_detector,
            managed.tool_visual_grounder_card,
            managed.tool_visual_grounder,
            managed.tool_desc_visual_grounder,
            managed.tool_visual_grounder_details,
            managed.tool_creation_payload,
            managed.tool_desc_creation_product,
            managed.tool_creation_interface,
            managed.tool_prompt_dj_interface,
            managed.tool_prompt_dj_engine,
            managed.tool_desc_prompt_dj_engine,
            managed.tool_tts_playground_interface,
            managed.tool_desc_first_use_interface,
            managed.tool_desc_tts_playground_interface,
            managed.tool_legacy_offline_card,
            managed.tool_legacy_offline_files,
            managed.tool_desc_legacy_offline,
            managed.downloaded_tools_clean_confirm_title,
            managed.downloaded_tools_clean_confirm_body,
            managed.downloaded_tools_clean_recovery_warning,
            managed.downloaded_tools_clean_progress_title,
            managed.downloaded_tools_clean_complete,
            managed.tool_status_unavailable,
            managed.tool_status_repair_required,
            managed.tool_action_repair,
        ] {
            assert!(!value.trim().is_empty(), "{code}");
        }
    }
    for code in ["ko", "vi"] {
        let localized = LocaleText::get(code);
        assert_ne!(
            localized
                .auxiliary
                .managed_tools
                .tool_screen_recorder_payload,
            english.auxiliary.managed_tools.tool_screen_recorder_payload
        );
        assert_ne!(
            localized.auxiliary.managed_tools.tool_creation_payload,
            english.auxiliary.managed_tools.tool_creation_payload
        );
        assert_ne!(
            localized.auxiliary.managed_tools.tool_desc_creation_product,
            english.auxiliary.managed_tools.tool_desc_creation_product
        );
        assert_ne!(
            localized.badge.preparing_component_fmt,
            english.badge.preparing_component_fmt
        );
        assert_ne!(
            localized
                .auxiliary
                .managed_tools
                .downloaded_tools_clean_confirm_body,
            english
                .auxiliary
                .managed_tools
                .downloaded_tools_clean_confirm_body
        );
        assert_ne!(
            localized
                .auxiliary
                .managed_tools
                .tool_status_repair_required,
            english.auxiliary.managed_tools.tool_status_repair_required
        );
        assert_ne!(
            localized.auxiliary.managed_tools.tool_action_repair,
            english.auxiliary.managed_tools.tool_action_repair
        );
        assert_ne!(
            localized.auxiliary.managed_tools.tool_desc_visual_grounder,
            english.auxiliary.managed_tools.tool_desc_visual_grounder
        );
        assert_ne!(
            localized
                .auxiliary
                .managed_tools
                .tool_visual_grounder_details,
            english.auxiliary.managed_tools.tool_visual_grounder_details
        );
    }
}

#[test]
fn hotkey_conflicts_are_localized_from_structured_owners() {
    use crate::config::{GlobalHotkeyOwner, HotkeyConflict};

    let global = HotkeyConflict::Global {
        owner: GlobalHotkeyOwner::ComputerControl,
        hotkey_name: "Ctrl + F6".to_string(),
    };
    let preset = HotkeyConflict::Preset {
        hotkey_name: "Ctrl + F7".to_string(),
        preset_name: "Work".to_string(),
    };

    assert_eq!(
        LocaleText::get("en").hotkey_conflict_message(&global),
        "Hotkey 'Ctrl + F6' conflicts with Computer Control."
    );
    assert_eq!(
        LocaleText::get("ko").hotkey_conflict_message(&global),
        "'Ctrl + F6' 단축키가 컴퓨터 제어 단축키와 충돌합니다."
    );
    assert_eq!(
        LocaleText::get("vi").hotkey_conflict_message(&preset),
        "Phím 'Ctrl + F7' xung đột với cấu hình 'Work'."
    );
}
