use super::preferences::Preferences;
use crate::admin_startup::{self, Issue, Mode, Reconciled, provider::CurrentUserStartup};
use anyhow::Result;
use std::path::{Path, PathBuf};

pub(super) trait Backend {
    fn normal_enabled(&mut self, authorized: &str) -> Result<bool>;
    fn reconcile(&mut self, authorized: &str) -> (Reconciled, Option<Issue>);
    fn previous_missing(&mut self, authorized: &str) -> bool;
    fn change(&mut self, mode: Mode, authorized: &str) -> Result<()>;
}

pub(super) struct Native {
    pub path: PathBuf,
}

impl Backend for Native {
    fn normal_enabled(&mut self, authorized: &str) -> Result<bool> {
        CurrentUserStartup::new(&self.path, authorized).is_enabled()
    }

    fn reconcile(&mut self, authorized: &str) -> (Reconciled, Option<Issue>) {
        let state = admin_startup::reconcile(authorized);
        (state, admin_startup::last_issue())
    }

    fn previous_missing(&mut self, authorized: &str) -> bool {
        admin_startup::previous_copy_is_missing(authorized)
    }

    fn change(&mut self, mode: Mode, authorized: &str) -> Result<()> {
        let launcher = CurrentUserStartup::new(&self.path, authorized);
        if admin_startup::set_mode(&launcher, mode, authorized) {
            Ok(())
        } else {
            Err(admin_startup::last_issue()
                .unwrap_or(Issue::OperationFailed)
                .into())
        }
    }
}

pub(super) struct Outcome {
    pub preferences: Preferences,
    pub running: bool,
    pub issue: Option<Issue>,
    pub success: bool,
    /// The superseded executable backs no registration and may be retired.
    pub release_superseded: bool,
}

pub(super) fn failed(preferences: Preferences, running: bool, issue: Issue) -> Outcome {
    Outcome {
        preferences,
        running,
        issue: Some(issue),
        success: false,
        release_superseded: false,
    }
}

pub(super) fn change(
    backend: &mut impl Backend,
    mut preferences: Preferences,
    running: bool,
    mode: Mode,
    path: &Path,
) -> Outcome {
    if let Err(error) = backend.change(mode, &preferences.authorized) {
        let issue = error
            .downcast_ref::<Issue>()
            .copied()
            .unwrap_or(Issue::OperationFailed);
        return failed(preferences, running, issue);
    }
    preferences.set_mode(mode, path);
    Outcome {
        preferences,
        running: !matches!(mode, Mode::Off),
        issue: None,
        success: true,
        release_superseded: false,
    }
}

/// Repairs startup for this executable. `superseded` is the copy a verified
/// update handoff replaced (see `updater::superseded_executable`): when it is
/// the authorized copy, this successor inherits its authority even though the
/// file still exists. Any other copy is taken over only once it is confirmed
/// absent.
pub(super) fn reconcile(
    backend: &mut impl Backend,
    mut preferences: Preferences,
    path: &Path,
    administrator: bool,
    superseded: Option<&Path>,
) -> Outcome {
    let is_superseded = |authorized: &str| {
        superseded.is_some_and(|old| admin_startup::same_startup_path(old, Path::new(authorized)))
    };
    let registry = backend.normal_enabled(&preferences.authorized);
    let normal = registry.as_ref().copied().unwrap_or(false);
    if normal && !preferences.normal && !preferences.elevated {
        preferences.normal = true;
        if preferences.authorized.is_empty() {
            preferences.adopt(path);
        }
    }
    let (state, mut issue) = backend.reconcile(&preferences.authorized);
    if registry.is_err() {
        issue = Some(Issue::OperationFailed);
    }
    let elevated = state == Reconciled::Enabled;
    if elevated && !preferences.elevated {
        preferences.elevated = true;
        if preferences.authorized.is_empty() {
            preferences.adopt(path);
        }
    }
    let successor = is_superseded(&preferences.authorized);
    let authorized = preferences.authorized.is_empty()
        || path
            .to_str()
            .is_some_and(|path| path == preferences.authorized)
        || successor
        || backend.previous_missing(&preferences.authorized);
    let mut running = if preferences.elevated {
        elevated
    } else {
        normal && preferences.normal
    };
    let mut transitioned = false;
    if authorized {
        let mode = if preferences.elevated {
            ((!elevated || normal) && (administrator || elevated) && state != Reconciled::Unknown)
                .then_some(Mode::Elevated)
        } else {
            preferences.normal.then_some(Mode::Normal)
        };
        if let Some(mode) = mode {
            match backend.change(mode, &preferences.authorized) {
                Ok(()) => {
                    preferences.adopt(path);
                    running = true;
                    issue = None;
                    transitioned = true;
                }
                Err(error) => {
                    issue = Some(
                        error
                            .downcast_ref::<Issue>()
                            .copied()
                            .unwrap_or(Issue::OperationFailed),
                    );
                    if matches!(mode, Mode::Normal) {
                        running = false;
                    }
                }
            }
        }
    }
    // With startup off, the successor inherits authority no registration uses.
    let unregistered = !normal && matches!(state, Reconciled::Missing | Reconciled::Disabled);
    if successor
        && !transitioned
        && issue.is_none()
        && unregistered
        && !preferences.normal
        && !preferences.elevated
    {
        preferences.adopt(path);
    }
    // A registration that could still launch the superseded copy keeps it.
    let release_superseded = superseded.is_some()
        && issue.is_none()
        && (transitioned || !matches!(state, Reconciled::OtherCopy | Reconciled::Unknown))
        && !is_superseded(&preferences.authorized);
    Outcome {
        preferences,
        running,
        issue,
        success: true,
        release_superseded,
    }
}
