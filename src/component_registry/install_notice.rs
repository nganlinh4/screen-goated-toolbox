//! The one badge for a downloaded part that could not be installed or
//! removed: its name in the title and the cause in plain words (connection,
//! damaged download, disk full, file in use) as the hint. The full error
//! chain goes to the log only. A cancelled install shows nothing.
//!
//! ```text
//!  install error ─┬─ cancel flag set ──► log only
//!                 └─ UserFailure ──────► "Failed to install {name}" + cause hint
//!  removal error ─┬─ RemovalBlocked ─► "Failed to remove {name}" + what to remove or close first
//!                 │   (files kept) ──► "{name} removed" + where the user's files stayed
//!                 │   (not removed) ─► "{name} was not fully removed" + where its files stayed
//!                 └─ UserFailure ────► "Failed to remove {name}" + cause hint
//! ```

use std::sync::atomic::{AtomicBool, Ordering};

use super::RemovalBlocked;
use crate::gui::locale::LocaleText;
use crate::user_failure::{UserFailure, typed_cause, ui_language};

/// Shows why installing `name` failed, unless the install was cancelled
/// (by the user, by Clean All, or by the app exiting).
pub(crate) fn notify_install_failed(name: &str, error: &anyhow::Error, cancelled: &AtomicBool) {
    if cancelled.load(Ordering::Acquire) {
        crate::log_info!("[Components] {name} install cancelled: {error:#}");
        return;
    }
    crate::log_info!("[Components] {name} install failed: {error:#}");
    let failure = UserFailure::from_error(error);
    let (title, hint) = failure.component_text(name, &ui_language());
    crate::user_failure::notify_worded(&failure, Some(name), &title, &hint);
}

/// One line for a status label that already names the part: the cause.
pub(crate) fn install_failure_line(error: &anyhow::Error, lang: &str) -> String {
    UserFailure::from_error(error).local_hint(lang)
}

/// Shows why removing `name` did not finish. When only files the user
/// changed stayed behind, the part is gone and the badge says where they are.
pub(crate) fn notify_removal_failed(name: &str, error: &anyhow::Error) {
    crate::log_info!("[Components] {name} removal failed: {error:#}");
    let notice = removal_notice(name, error, &ui_language());
    if notice.removed {
        crate::overlay::auto_copy_badge::show_detailed_notification(
            &notice.title,
            &notice.hint,
            crate::overlay::auto_copy_badge::NotificationType::Info,
        );
    } else {
        let failure = UserFailure::from_error(error);
        crate::user_failure::notify_worded(&failure, Some(name), &notice.title, &notice.hint);
    }
}

/// One line for a status label that already names the part: what blocked
/// its removal, or the cause.
pub(crate) fn removal_failure_line(name: &str, error: &anyhow::Error, lang: &str) -> String {
    removal_notice(name, error, lang).hint
}

struct RemovalNotice {
    /// The part itself is gone; only the user's own files stayed.
    removed: bool,
    title: String,
    hint: String,
}

fn removal_notice(name: &str, error: &anyhow::Error, lang: &str) -> RemovalNotice {
    let badge = LocaleText::get(lang).badge;
    let failed = badge.component_remove_failed_fmt.replace("{name}", name);
    let (removed, title, hint) = match typed_cause::<RemovalBlocked>(error) {
        Some(RemovalBlocked::RequiredBy { dependents, .. }) => (
            false,
            failed,
            badge
                .component_required_by_fmt
                .replace("{name}", name)
                .replace("{other}", &dependents.join(", ")),
        ),
        Some(RemovalBlocked::FilesKept { folder, .. }) => (
            true,
            badge.component_removed_fmt.replace("{name}", name),
            badge
                .component_kept_files_fmt
                .replace("{folder}", &folder.display().to_string()),
        ),
        Some(RemovalBlocked::NotRemoved { folder, .. }) => (
            false,
            badge
                .component_not_fully_removed_fmt
                .replace("{name}", name),
            badge
                .component_kept_unremoved_fmt
                .replace("{folder}", &folder.display().to_string()),
        ),
        Some(RemovalBlocked::InUse { .. }) => (
            false,
            failed,
            badge.component_in_use_fmt.replace("{name}", name),
        ),
        None => (
            false,
            failed,
            UserFailure::from_error(error).local_hint(lang),
        ),
    };
    RemovalNotice {
        removed,
        title,
        hint,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::user_failure::FailureKind;

    fn hint(raw: &str) -> String {
        install_failure_line(&anyhow::anyhow!("{raw}"), "en")
    }

    #[test]
    fn install_causes_are_worded_without_internal_text() {
        let en = crate::gui::locale::LocaleText::get("en").failure;
        let cases = [
            (
                "delivered content differs from its pinned digest",
                FailureKind::DownloadDamaged,
            ),
            (
                "download ended at byte 10 of 20",
                FailureKind::DownloadDamaged,
            ),
            (
                "archive contains an undeclared file",
                FailureKind::DownloadDamaged,
            ),
            (
                "write: There is not enough space on the disk. (os error 112)",
                FailureKind::DiskFull,
            ),
            (
                "replace: The process cannot access the file because it is being used by another process. (os error 32)",
                FailureKind::FileAccessDenied,
            ),
            (
                "io: An existing connection was forcibly closed by the remote host. (os error 10054)",
                FailureKind::Offline,
            ),
        ];
        for (raw, kind) in cases {
            let error = anyhow::anyhow!("{raw}").context("install component");
            assert_eq!(UserFailure::from_error(&error).kind, kind, "{raw}");
            let line = hint(raw);
            assert!(!line.contains("os error"), "{line}");
            assert!(!line.contains("digest"), "{line}");
        }
        assert_eq!(hint("connection failed"), en.offline.1);
        assert_eq!(hint("registry receipt was rejected"), en.other_hint);
    }

    #[test]
    fn blocked_removals_say_what_to_do_in_every_language() {
        let required = anyhow::Error::new(RemovalBlocked::RequiredBy {
            id: "vc14-x64-runtime".into(),
            dependents: vec!["Local AI runtime".into()],
        });
        let notice = removal_notice("VC runtime", &required, "en");
        assert!(!notice.removed);
        assert_eq!(notice.title, "Failed to remove VC runtime");
        assert_eq!(
            notice.hint,
            "VC runtime is needed by Local AI runtime. Remove Local AI runtime first."
        );

        let kept = anyhow::Error::new(RemovalBlocked::FilesKept {
            id: "yt-dlp-x64".into(),
            folder: "C:/components/yt-dlp-x64".into(),
            count: 2,
        })
        .context("remove tool");
        let notice = removal_notice("yt-dlp", &kept, "en");
        assert!(notice.removed);
        assert_eq!(notice.title, "yt-dlp removed");
        assert_eq!(
            notice.hint,
            "Files you changed were kept in C:/components/yt-dlp-x64."
        );

        // Removal that kept a whole version or the folder never says "removed".
        let not_removed = anyhow::Error::new(RemovalBlocked::NotRemoved {
            id: "yt-dlp-x64".into(),
            folder: "C:/components/yt-dlp-x64".into(),
            count: 1,
        });
        let notice = removal_notice("yt-dlp", &not_removed, "en");
        assert!(!notice.removed);
        assert_eq!(notice.title, "yt-dlp was not fully removed");
        assert_eq!(
            notice.hint,
            "Files that could not be removed safely were kept in C:/components/yt-dlp-x64."
        );

        let in_use = anyhow::Error::new(RemovalBlocked::InUse { id: "x".into() });
        assert_eq!(
            removal_failure_line("FFmpeg", &in_use, "en"),
            "FFmpeg is in use. Close apps using it and try again."
        );
        for lang in ["en", "ko", "vi"] {
            let removed = removal_notice("Part", &kept, lang).title;
            assert_ne!(removal_notice("Part", &not_removed, lang).title, removed);
            for error in [&required, &kept, &not_removed, &in_use] {
                let notice = removal_notice("Part", error, lang);
                assert!(notice.title.contains("Part") && !notice.title.contains('{'));
                assert!(notice.hint.contains("Part") || notice.hint.contains("C:/"));
                assert!(!notice.hint.contains('{'), "{lang}: {}", notice.hint);
                assert!(!notice.hint.contains("vc14"), "{lang}: {}", notice.hint);
            }
        }
        let other = anyhow::anyhow!("component root is not a regular directory");
        assert_eq!(
            removal_failure_line("Part", &other, "en"),
            LocaleText::get("en").failure.other_hint
        );
    }
}
