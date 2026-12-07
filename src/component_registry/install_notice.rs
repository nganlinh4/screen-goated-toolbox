//! The one badge for a downloaded part that could not be installed or
//! removed: its name in the title and the cause in plain words (connection,
//! damaged download, disk full, file in use) as the hint. The full error
//! chain goes to the log only. A cancelled install shows nothing.
//!
//! ```text
//!  install error ─┬─ cancel flag set ──► log only
//!                 └─ UserFailure ──────► "Failed to install {name}" + cause hint
//!  removal error ───► UserFailure ──────► "Failed to remove {name}" + cause hint
//! ```

use std::sync::atomic::{AtomicBool, Ordering};

use crate::user_failure::{UserFailure, ui_language};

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

/// Shows why removing `name` failed.
pub(crate) fn notify_removal_failed(name: &str, error: &anyhow::Error) {
    crate::log_info!("[Components] {name} removal failed: {error:#}");
    let failure = UserFailure::from_error(error);
    let lang = ui_language();
    let title = crate::gui::locale::LocaleText::get(&lang)
        .badge
        .component_remove_failed_fmt
        .replace("{name}", name);
    crate::user_failure::notify_worded(&failure, Some(name), &title, &failure.local_hint(&lang));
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
}
