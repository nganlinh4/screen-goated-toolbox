//! Why a removal did not finish, kept typed so the badge can say what to do
//! instead of a generic "Try again".
//!
//! ```text
//!  RemovalOutcome::RequiredBy ──────► RequiredBy  ─► "{name} is needed by {other}. Remove {other} first."
//!  RemovalOutcome::PreservedModified ► FilesKept   ─► "{name} removed" + "Files you changed were kept in …"
//!  still in use after waiting ──────► InUse       ─► "{name} is in use. Close apps using it and try again."
//! ```

use std::fmt;
use std::path::PathBuf;

use super::RemovalOutcome;

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum RemovalBlocked {
    /// Installed components still depend on it; their catalog names.
    RequiredBy { id: String, dependents: Vec<String> },
    /// Its recorded files are gone; files the user changed or added were
    /// left in `folder`.
    FilesKept {
        id: String,
        folder: PathBuf,
        count: usize,
    },
    /// It stayed in use for the whole removal wait.
    InUse { id: String },
}

impl fmt::Display for RemovalBlocked {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::RequiredBy { id, dependents } => write!(
                f,
                "{id} is required by installed components: {}",
                dependents.join(", ")
            ),
            Self::FilesKept { id, folder, count } => write!(
                f,
                "{id} kept {count} unrecorded or modified path(s) in {}",
                folder.display()
            ),
            Self::InUse { id } => write!(
                f,
                "component {id} is still in use; its removal is pending until that use ends"
            ),
        }
    }
}

impl std::error::Error for RemovalBlocked {}

impl RemovalOutcome {
    /// `Ok` once nothing of `id` remains to remove (a pending removal
    /// finishes by itself when its use ends); otherwise why it stopped.
    pub(crate) fn into_result(self, id: &str) -> anyhow::Result<()> {
        let blocked = match self {
            Self::Missing | Self::Removed | Self::Pending => return Ok(()),
            Self::RequiredBy(dependents) => RemovalBlocked::RequiredBy {
                id: id.to_string(),
                dependents: dependents.iter().map(|id| display_name(id)).collect(),
            },
            Self::PreservedModified(paths) => RemovalBlocked::FilesKept {
                id: id.to_string(),
                folder: super::super::components_root().join(id),
                count: paths.len(),
            },
        };
        Err(blocked.into())
    }
}

/// The catalog's name for a component id; the id itself when unlisted.
fn display_name(id: &str) -> String {
    super::super::embedded_catalog()
        .components
        .iter()
        .find(|component| component.id == id)
        .map_or_else(
            || id.to_string(),
            |component| component.display_name.clone(),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outcomes_become_typed_reasons_with_catalog_names() {
        assert!(RemovalOutcome::Removed.into_result("x").is_ok());
        assert!(RemovalOutcome::Pending.into_result("x").is_ok());
        let required = RemovalOutcome::RequiredBy(vec!["onnx-directml-runtime".into()])
            .into_result("vc14-x64-runtime")
            .unwrap_err();
        assert_eq!(
            required.downcast_ref::<RemovalBlocked>(),
            Some(&RemovalBlocked::RequiredBy {
                id: "vc14-x64-runtime".into(),
                dependents: vec!["Local AI runtime".into()],
            })
        );
        let kept = RemovalOutcome::PreservedModified(vec!["a".into(), "b".into()])
            .into_result("yt-dlp-x64")
            .unwrap_err();
        let Some(RemovalBlocked::FilesKept { folder, count, .. }) = kept.downcast_ref() else {
            panic!("{kept:#}");
        };
        assert!(folder.ends_with("yt-dlp-x64"));
        assert_eq!(*count, 2);
    }
}
