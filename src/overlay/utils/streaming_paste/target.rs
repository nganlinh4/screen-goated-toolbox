//! The destination a session writes into, from most to least verifiable.
use super::capture;
use super::editor::{self, AppendTarget, BestEffortTarget, Editor};
use windows::Win32::Foundation::HWND;

pub(super) enum Target {
    Replace(Editor),
    Append(AppendTarget),
    BestEffort(BestEffortTarget),
}
impl Target {
    pub(super) fn backend(&self) -> &'static str {
        match self {
            Self::Replace(_) => "verified_range",
            Self::Append(_) => "verified_append",
            Self::BestEffort(_) => "unverified_keyboard",
        }
    }
    /// Whether provisional text can be revised in place.
    pub(super) fn replaceable(&self) -> bool {
        matches!(self, Self::Replace(_) | Self::BestEffort(_))
    }
    /// Keyboard revisions cannot see the caret, so the user's own key or click
    /// ends ownership of everything typed so far.
    pub(super) fn take_user_touch(&mut self) -> bool {
        match self {
            Self::BestEffort(target) => target.take_user_touch(),
            Self::Replace(_) | Self::Append(_) => false,
        }
    }
    #[cfg(test)]
    pub(super) fn capture(foreground: HWND) -> anyhow::Result<Self> {
        Self::capture_guarded(foreground, &|| true)
    }
    pub(super) fn capture_guarded(
        foreground: HWND,
        allowed: &dyn Fn() -> bool,
    ) -> anyhow::Result<Self> {
        anyhow::ensure!(allowed(), editor::UnsafeCapture);
        Editor::capture_guarded(foreground, allowed)
            .map(Self::Replace)
            .or_else(|error| {
                if !capture::may_fallback(&error, allowed()) {
                    return Err(error);
                }
                crate::log_info!(
                    "[AutoPaste] fallback=keyboard_revisions_best_effort detail={error:#}"
                );
                BestEffortTarget::capture(foreground).map(Self::BestEffort)
            })
            .or_else(|error| {
                if !capture::may_fallback(&error, allowed()) {
                    return Err(error);
                }
                AppendTarget::capture(foreground).map(Self::Append)
            })
    }
    pub(super) fn check(&self) -> anyhow::Result<()> {
        match self {
            Self::Replace(e) => e.check(),
            Self::Append(e) => e.check(),
            Self::BestEffort(e) => e.check(),
        }
    }
    pub(super) fn replace(
        &mut self,
        old: &str,
        new: &str,
        allowed: &dyn Fn() -> bool,
    ) -> anyhow::Result<()> {
        match self {
            Self::Replace(e) => e.replace(old, new, allowed),
            Self::Append(e) => {
                anyhow::ensure!(old.is_empty());
                e.append(new, allowed)
            }
            Self::BestEffort(e) => e.replace(old, new, allowed),
        }
    }
}
