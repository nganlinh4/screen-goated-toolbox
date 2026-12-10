//! The executable a verified update handoff superseded, and its retirement.
//!
//! An update stages `ScreenGoatedToolbox_v<version>.exe` beside the running
//! executable and starts it through the restart handoff. The successor reads
//! its predecessor's image from that exact process before waiting for it to
//! exit. Only a different file in the successor's own directory counts as
//! superseded; an ordinary or WebView recovery restart relaunches the same file
//! and never qualifies. Startup reconciliation decides when the superseded file
//! no longer backs a registration; only then is it deleted, so a stale shortcut
//! cannot start the previous version as a second primary instance.

use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The predecessor's diagnostic observer and compositor children can keep
/// its image open briefly after the predecessor itself has exited.
const RETIRE_ATTEMPTS: u32 = 60;
const RETIRE_INTERVAL: Duration = Duration::from_millis(500);

/// The executable this process replaced through a verified update handoff.
pub(crate) fn superseded_executable() -> Option<PathBuf> {
    let predecessor = crate::runtime_support::replaced_executable()?;
    let current = std::env::current_exe().ok()?;
    superseded_by(predecessor, &current)
}

fn superseded_by(predecessor: &Path, current: &Path) -> Option<PathBuf> {
    let old = predecessor.canonicalize().ok()?;
    let new = current.canonicalize().ok()?;
    (old != new && old.parent().is_some() && old.parent() == new.parent())
        .then(|| predecessor.to_path_buf())
}

/// Deletes the superseded executable in the background, retrying while its
/// last users exit. Failure leaves the file in place and is only logged.
pub(crate) fn retire_superseded(path: PathBuf) {
    let spawned = std::thread::Builder::new()
        .name("update-retire".into())
        .spawn(move || {
            let result = std::env::current_exe().and_then(|current| {
                retire_with(
                    &path,
                    &current,
                    RETIRE_ATTEMPTS,
                    |path| std::fs::remove_file(path),
                    || std::thread::sleep(RETIRE_INTERVAL),
                )
            });
            match result {
                Ok(true) => {
                    crate::log_info!("[Update] Retired superseded executable {}", path.display())
                }
                Ok(false) => {}
                Err(error) => crate::log_info!(
                    "[Update] Superseded executable {} remains: {error}",
                    path.display()
                ),
            }
        });
    if let Err(error) = spawned {
        crate::log_info!("[Update] Could not start superseded executable retirement: {error}");
    }
}

/// Returns whether this call deleted the file. Every attempt re-checks that
/// the path is still a regular file superseded by `current`.
fn retire_with(
    path: &Path,
    current: &Path,
    attempts: u32,
    mut remove: impl FnMut(&Path) -> io::Result<()>,
    mut wait: impl FnMut(),
) -> io::Result<bool> {
    for attempt in 1..=attempts {
        let metadata = match std::fs::symlink_metadata(path) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
            Err(error) => return Err(error),
        };
        if !metadata.is_file() || crate::component_registry::is_reparse_point(&metadata) {
            return Err(io::Error::other(
                "the superseded path is not a regular file",
            ));
        }
        if superseded_by(path, current).is_none() {
            return Err(io::Error::other(
                "the path is no longer a superseded executable",
            ));
        }
        match remove(path) {
            Ok(()) => return Ok(true),
            Err(error) if attempt == attempts => return Err(error),
            Err(_) => wait(),
        }
    }
    Ok(false)
}

#[cfg(test)]
#[path = "succession_tests.rs"]
mod tests;
