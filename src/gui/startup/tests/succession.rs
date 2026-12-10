//! Startup ownership across copies: confirmed absence, or a verified update
//! handoff from the authorized copy.
use super::*;

#[test]
fn takeover_requires_confirmed_previous_copy_absence_and_advances_only_after_success() {
    // A verified handoff from some other copy does not stand in for absence.
    for superseded in [None, Some(Path::new(UNRELATED))] {
        for missing in [false, true] {
            for success in [false, true] {
                let mut backend = Fake::new();
                backend.missing = missing;
                backend.change_issue = (!success).then_some(Issue::UncertainState);
                let before = authorized(true, false, OLD);
                let after = reconcile::reconcile(
                    &mut backend,
                    before.clone(),
                    Path::new(NEW),
                    false,
                    superseded,
                );
                assert_eq!(backend.changes.len(), usize::from(missing));
                assert_eq!(after.running, missing && success);
                assert_eq!(
                    after.preferences.authorized,
                    if missing && success { NEW } else { OLD }
                );
            }
        }
    }
    for missing in [false, true] {
        for success in [false, true] {
            let mut backend = Fake::new();
            backend.missing = missing;
            backend.change_issue = (!success).then_some(Issue::UncertainState);
            let before = Preferences {
                normal: true,
                elevated: false,
                tray: true,
                authorized: "other.exe".into(),
            };
            let after = reconcile::reconcile(
                &mut backend,
                before.clone(),
                Path::new("current.exe"),
                false,
                None,
            );
            assert_eq!(backend.changes.len(), usize::from(missing));
            assert_eq!(after.running, missing && success);
            assert_eq!(
                after.preferences.authorized,
                if missing && success {
                    "current.exe"
                } else {
                    "other.exe"
                }
            );
        }
    }
}

const OLD: &str = r"C:\Apps\SGT\ScreenGoatedToolbox_v1.0.0.exe";
const NEW: &str = r"C:\Apps\SGT\ScreenGoatedToolbox_v1.1.0.exe";
const UNRELATED: &str = r"C:\Downloads\ScreenGoatedToolbox.exe";

fn authorized(normal: bool, elevated: bool, path: &str) -> Preferences {
    Preferences {
        normal,
        elevated,
        tray: true,
        authorized: path.into(),
    }
}

#[test]
fn verified_update_successor_takes_over_the_authorized_copy_while_it_still_exists() {
    for (normal, elevated, task) in [
        (true, false, Reconciled::Missing),
        (false, true, Reconciled::OtherCopy),
    ] {
        for success in [false, true] {
            let mut backend = Fake::new();
            backend.task = task;
            backend.change_issue = (!success).then_some(Issue::UncertainState);
            let after = reconcile::reconcile(
                &mut backend,
                authorized(normal, elevated, OLD),
                Path::new(NEW),
                true,
                Some(Path::new(OLD)),
            );
            let mode = if elevated {
                Mode::Elevated
            } else {
                Mode::Normal
            };
            // `backend.missing` stays false: the superseded copy still exists,
            // so only the verified handoff authorizes this transition.
            assert_eq!(backend.changes, vec![(mode, OLD.into())]);
            assert_eq!(after.running, success);
            assert_eq!(
                after.preferences.authorized,
                if success { NEW } else { OLD }
            );
            assert_eq!(after.release_superseded, success);
        }
    }
}

#[test]
fn a_superseded_copy_that_was_never_authorized_grants_no_takeover() {
    let mut backend = Fake::new();
    let before = authorized(true, false, UNRELATED);
    let after = reconcile::reconcile(
        &mut backend,
        before.clone(),
        Path::new(NEW),
        false,
        Some(Path::new(OLD)),
    );
    assert!(backend.changes.is_empty());
    assert_eq!(after.preferences, before);
    // Nothing references the superseded copy, so it may still be retired.
    assert!(after.release_superseded);
}

#[test]
fn an_unmigrated_elevated_registration_keeps_the_superseded_copy() {
    let mut backend = Fake::new();
    backend.task = Reconciled::OtherCopy;
    let before = authorized(false, true, OLD);
    let after = reconcile::reconcile(
        &mut backend,
        before.clone(),
        Path::new(NEW),
        false,
        Some(Path::new(OLD)),
    );
    assert!(backend.changes.is_empty());
    assert_eq!(after.preferences, before);
    assert!(!after.release_superseded);
}

#[test]
fn successor_inherits_unused_authority_only_when_nothing_is_registered() {
    for (task, inherits) in [
        (Reconciled::Missing, true),
        (Reconciled::Disabled, true),
        (Reconciled::OtherCopy, false),
    ] {
        let mut backend = Fake::new();
        backend.task = task;
        let after = reconcile::reconcile(
            &mut backend,
            authorized(false, false, OLD),
            Path::new(NEW),
            false,
            Some(Path::new(OLD)),
        );
        assert!(backend.changes.is_empty());
        assert_eq!(
            after.preferences.authorized,
            if inherits { NEW } else { OLD }
        );
        assert_eq!(after.release_superseded, inherits);
    }
}

#[test]
fn without_a_verified_handoff_nothing_is_released() {
    let mut backend = Fake::new();
    backend.missing = true;
    let after = reconcile::reconcile(
        &mut backend,
        authorized(true, false, OLD),
        Path::new(NEW),
        false,
        None,
    );
    assert_eq!(after.preferences.authorized, NEW);
    assert!(!after.release_superseded);
}
