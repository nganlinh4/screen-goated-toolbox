use super::*;
use crate::hotkey::MOD_CONTROL;

fn pass(outcomes: &[(u32, Option<u32>)]) -> RegistrationPass {
    let mut pass = RegistrationPass::default();
    for (index, (code, os_error)) in outcomes.iter().enumerate() {
        let hotkey = Hotkey::new(*code, MOD_CONTROL);
        pass.record(registration_outcome(
            HotkeyRegistrationGroup::Preset(index),
            index as i32,
            &hotkey,
            *os_error,
        ));
    }
    pass
}

#[test]
fn registration_outcome_tracks_success_and_structured_failure() {
    let hotkey = Hotkey::new(0x75, MOD_CONTROL);

    assert_eq!(
        registration_outcome(
            HotkeyRegistrationGroup::ComputerControl,
            9700,
            &hotkey,
            None
        ),
        Ok((9700, (MOD_CONTROL, 0x75)))
    );
    assert_eq!(
        registration_outcome(
            HotkeyRegistrationGroup::ComputerControl,
            9700,
            &hotkey,
            Some(1409),
        ),
        Err(HotkeyRegistrationFailure {
            group: HotkeyRegistrationGroup::ComputerControl,
            registration_id: 9700,
            combo: (MOD_CONTROL, 0x75),
            hotkey_name: "Ctrl + F6".to_string(),
            os_error: 1409,
        })
    );
}

#[test]
fn every_registration_group_has_a_stable_log_name() {
    let cases = [
        (HotkeyRegistrationGroup::Preset(3), "preset[3]"),
        (HotkeyRegistrationGroup::ScreenTranslate, "screen_translate"),
        (HotkeyRegistrationGroup::ComputerControl, "computer_control"),
        (HotkeyRegistrationGroup::ScreenRecord, "screen_record"),
        (
            HotkeyRegistrationGroup::TranslationGummy,
            "translation_gummy",
        ),
    ];

    for (group, expected) in cases {
        assert_eq!(group.log_name(), expected);
    }
}

#[test]
fn a_refused_shortcut_is_announced_once_across_re_registrations() {
    let (ids, refused, notices) =
        pass(&[(0x75, None), (0x76, Some(1409))]).settle(&BTreeSet::new());
    assert_eq!(ids, [0]);
    assert_eq!(
        notices
            .iter()
            .map(|notice| notice.text("en"))
            .collect::<Vec<_>>(),
        [(
            "Shortcut Ctrl + F7 is used by another app".to_string(),
            "Choose another shortcut in Settings, or close the app that uses it."
        )]
    );

    let (_, refused_again, notices) = pass(&[(0x75, None), (0x76, Some(1409))]).settle(&refused);
    assert!(notices.is_empty(), "a re-registration repeats nothing");

    // Once it registers, a later refusal is news again.
    let (_, cleared, _) = pass(&[(0x76, None)]).settle(&refused_again);
    assert!(cleared.is_empty());
    let (_, _, notices) = pass(&[(0x76, Some(1409))]).settle(&cleared);
    assert_eq!(notices.len(), 1);
}

#[test]
fn an_in_app_duplicate_or_other_refusal_is_worded_for_what_happened() {
    let (_, _, notices) = pass(&[(0x75, None), (0x75, Some(1409))]).settle(&BTreeSet::new());
    assert!(
        notices.is_empty(),
        "the app's own binding holds the shortcut"
    );

    let (_, _, notices) = pass(&[(0x77, Some(87))]).settle(&BTreeSet::new());
    assert_eq!(
        notices[0].text("en").0,
        "Shortcut Ctrl + F8 couldn't be registered"
    );
}
