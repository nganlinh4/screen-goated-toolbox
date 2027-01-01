//! Registry-wide startup reconciliation of interrupted one-shot installs.
//!
//! One-shot installers stage into `component-staging/{id}-{version}-{pid}-{seq}`
//! and download into `component-downloads/{id}-...-{pid}-{seq}.download` under
//! the runtime data root. A crash or power loss mid-install leaves those
//! multi-GB trees behind forever, so startup removes the ones whose owning
//! process is gone. External tools resume and reconcile themselves and are
//! deliberately not listed here. The same background pass then resumes any
//! recorded prune of superseded versions (see `prune`).

use std::os::windows::io::{FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};

use anyhow::{Result, bail};

const MAX_PARENT_ENTRIES: usize = 512;
const MAX_TREE_ENTRIES: usize = 500_000;
const MAX_TREE_DEPTH: usize = 48;

/// Components whose installers stamp working paths with the owning PID and
/// never resume a previous attempt.
const ONE_SHOT_COMPONENT_IDS: [&str; 15] = [
    "creation-windows",
    super::vc_runtime::COMPONENT_ID,
    "onnx-directml-runtime",
    "openvino-runtime",
    "screen-text-detector",
    "live-music",
    "llama-vulkan-runtime",
    "visual-grounder-deixis-0.8b",
    "screen-recorder",
    "recorder-web",
    "recorder-worker",
    "prompt-dj-web",
    "tts-playground-web",
    "translation-gummy-web",
    "image-to-svg-web",
];

/// Components of earlier versions whose work is now built into the app.
const RETIRED_COMPONENT_IDS: [&str; 1] = ["computer-control-engine"];

#[derive(Debug, Default, PartialEq, Eq)]
struct ReconcileReport {
    stages_removed: usize,
    downloads_removed: usize,
}

pub(crate) fn reconcile_interrupted_installs_in_background() {
    let spawned = crate::bg_thread::spawn_named("sgt-component-reconcile".into(), || {
        let result = super::acquire_mutation_guard().and_then(|_guard| {
            reconcile_working_root(
                &crate::paths::app_runtime_local_data_dir(),
                std::process::id(),
                process_may_be_running,
            )
        });
        match result {
            Ok(report) if report != ReconcileReport::default() => crate::log_info!(
                "[Components] Removed interrupted installs: stages={} downloads={}",
                report.stages_removed,
                report.downloads_removed
            ),
            Ok(_) => {}
            Err(error) => {
                crate::log_info!("[Components] Interrupted-install maintenance failed: {error}")
            }
        }
        // Prunes of superseded versions that a crash or exit interrupted.
        super::prune::resume_recorded();
        remove_retired();
    });
    if let Err(error) = spawned {
        crate::log_info!("[Components] Interrupted-install maintenance did not start: {error}");
    }
}

fn remove_retired() {
    let installed = crate::paths::app_runtime_local_data_dir().join("components");
    for id in RETIRED_COMPONENT_IDS {
        if !installed.join(id).exists() {
            continue;
        }
        let removed =
            super::request_remove_and_wait(id).and_then(|outcome| outcome.into_result(id));
        match removed {
            Ok(()) => crate::log_info!("[Components] Removed the retired component {id}"),
            Err(error) => crate::log_info!("[Components] Kept the retired component {id}: {error}"),
        }
    }
}

fn reconcile_working_root(
    root: &Path,
    current_pid: u32,
    may_be_running: impl Fn(u32) -> bool,
) -> Result<ReconcileReport> {
    let abandoned = |pid: u32| pid != current_pid && !may_be_running(pid);
    let mut report = ReconcileReport::default();
    for (path, metadata) in parent_entries(&root.join("component-staging"))? {
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if metadata.is_dir()
            && owner_pid(name, "").is_some_and(abandoned)
            && remove_tree(&path).is_ok()
        {
            report.stages_removed += 1;
        }
    }
    for (path, metadata) in parent_entries(&root.join("component-downloads"))? {
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if metadata.is_file()
            && owner_pid(name, ".download").is_some_and(abandoned)
            && super::recovery::delete_regular(&path, None).unwrap_or(false)
        {
            report.downloads_removed += 1;
        }
    }
    Ok(report)
}

/// Lists a working directory's direct entries, skipping reparse points.
fn parent_entries(parent: &Path) -> Result<Vec<(PathBuf, std::fs::Metadata)>> {
    let Some(_guards) = crate::overlay::storage_files::guard_ancestors(parent)? else {
        return Ok(Vec::new());
    };
    let mut entries = Vec::new();
    for entry in std::fs::read_dir(parent)?.take(MAX_PARENT_ENTRIES) {
        let path = entry?.path();
        let metadata = std::fs::symlink_metadata(&path)?;
        if !super::receipt::is_reparse_point(&metadata) {
            entries.push((path, metadata));
        }
    }
    Ok(entries)
}

/// Returns the owning PID of a one-shot working path named
/// `{id}-...-{pid}-{seq}{suffix}`, or `None` for anything else.
fn owner_pid(name: &str, suffix: &str) -> Option<u32> {
    working_pid(name, suffix, &ONE_SHOT_COMPONENT_IDS)
}

pub(super) fn working_pid(name: &str, suffix: &str, ids: &[&str]) -> Option<u32> {
    let stem = name.strip_suffix(suffix)?;
    let (id, body) = ids
        .iter()
        .filter_map(|&id| Some((id, stem.strip_prefix(id)?.strip_prefix('-')?)))
        .min_by_key(|(_, body)| body.len())?;
    let mut tail = body.rsplitn(3, '-');
    let sequence = tail.next()?;
    let pid = tail.next()?;
    if let Some(version) = tail.next() {
        let adoption =
            id == super::vc_runtime::COMPONENT_ID && suffix.is_empty() && version == "adopt";
        if !adoption
            && (!version.bytes().any(|b| b.is_ascii_digit())
                || super::catalog::validate_identifier(version).is_err())
        {
            return None;
        }
    } else if suffix.is_empty() {
        return None;
    }
    let owner = pid.parse::<u32>().ok()?;
    (owner > 0 && owner.to_string() == pid && sequence.parse::<u64>().ok()?.to_string() == sequence)
        .then_some(owner)
}

/// Removes a staging tree bottom-up without following reparse points. A tree
/// that contains one, or exceeds the depth/entry bounds, is left untouched.
pub(super) fn remove_tree(root: &Path) -> Result<()> {
    let mut files = Vec::new();
    let mut directories = vec![root.to_path_buf()];
    let mut pending = vec![(root.to_path_buf(), 0_usize)];
    while let Some((directory, depth)) = pending.pop() {
        if depth > MAX_TREE_DEPTH {
            bail!("staging tree is too deep");
        }
        let _guard = super::lock_ancestors(&directory)?;
        for entry in std::fs::read_dir(&directory)? {
            if files.len() + directories.len() >= MAX_TREE_ENTRIES {
                bail!("staging tree has too many entries");
            }
            let path = entry?.path();
            let metadata = std::fs::symlink_metadata(&path)?;
            if super::receipt::is_reparse_point(&metadata) {
                bail!("staging tree contains a reparse point");
            }
            if metadata.is_dir() {
                directories.push(path.clone());
                pending.push((path, depth + 1));
            } else if metadata.is_file() {
                files.push(path);
            } else {
                bail!("staging tree contains an unsafe entry");
            }
        }
    }
    for file in files {
        anyhow::ensure!(
            super::recovery::delete_regular(&file, None)?,
            "staging file changed"
        );
    }
    // Parents were recorded before their children.
    for directory in directories.into_iter().rev() {
        super::recovery::delete_empty_directory(&directory)?;
    }
    Ok(())
}

/// True unless Windows reports that no process has this PID. Access denied
/// and any other uncertainty keep the staging tree.
pub(crate) fn process_may_be_running(pid: u32) -> bool {
    use windows::Win32::Foundation::{HANDLE, WAIT_TIMEOUT};
    use windows::Win32::System::Threading::{
        OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, WaitForSingleObject,
    };
    const E_INVALIDARG_FOR_MISSING_PID: u32 = 0x8007_0057;
    let access = PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE;
    match unsafe { OpenProcess(access, false, pid) } {
        Ok(raw) => {
            let process = unsafe { OwnedHandle::from_raw_handle(raw.0) };
            let handle = HANDLE(std::os::windows::io::AsRawHandle::as_raw_handle(&process));
            let wait = unsafe { WaitForSingleObject(handle, 0) };
            wait == WAIT_TIMEOUT
        }
        Err(error) => error.code().0 as u32 != E_INVALIDARG_FOR_MISSING_PID,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let root = crate::paths::test_scratch_dir().join(format!(
            "sgt-interrupted-installs-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("component-staging")).unwrap();
        std::fs::create_dir_all(root.join("component-downloads")).unwrap();
        root
    }

    fn deep_stage(root: &Path, name: &str) -> PathBuf {
        let stage = root.join("component-staging").join(name);
        let mut leaf = stage.clone();
        for depth in 0..12 {
            leaf.push(format!("d{depth}"));
        }
        std::fs::create_dir_all(&leaf).unwrap();
        std::fs::write(leaf.join("python311.dll"), b"x").unwrap();
        std::fs::write(stage.join("receipt.json"), b"{}").unwrap();
        std::fs::create_dir_all(stage.join("empty")).unwrap();
        stage
    }

    #[test]
    fn crashed_one_shot_installs_are_removed_and_live_or_resumable_ones_kept() {
        let root = scratch("reconcile");
        let current = std::process::id();
        let crashed = deep_stage(&root, "onnx-directml-runtime-1.2.0-90001-0");
        let adopt = deep_stage(&root, "vc14-x64-runtime-adopt-90001-4");
        let running = deep_stage(&root, "screen-recorder-2.0.0-90002-1");
        let ours = deep_stage(&root, &format!("recorder-web-1.0-{current}-2"));
        let resumable = deep_stage(&root, "yt-dlp-x64-2026-10-29");
        let downloads = root.join("component-downloads");
        let stale_downloads = [
            "creation-windows-90001-3.download",
            "onnx-directml-runtime-1-90001-0.download",
        ];
        for name in stale_downloads {
            std::fs::write(downloads.join(name), b"partial").unwrap();
        }
        let foreign_download = downloads.join("yt-dlp-x64-90001-1.download");
        std::fs::write(&foreign_download, b"partial").unwrap();

        let report = reconcile_working_root(&root, current, |pid| pid == 90002).unwrap();

        assert_eq!(
            report,
            ReconcileReport {
                stages_removed: 2,
                downloads_removed: 2
            }
        );
        assert!(!crashed.exists() && !adopt.exists());
        for kept in [&running, &ours, &resumable, &foreign_download] {
            assert!(kept.exists(), "{}", kept.display());
        }
        for name in stale_downloads {
            assert!(!downloads.join(name).exists(), "{name}");
        }
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn owner_pid_requires_a_listed_id_and_numeric_pid_and_sequence() {
        assert_eq!(owner_pid("recorder-worker-3.1-512-7", ""), Some(512));
        assert_eq!(
            owner_pid("recorder-web-512-0.download", ".download"),
            Some(512)
        );
        assert_eq!(owner_pid("recorder-web-1.0-abc-0", ""), None);
        assert_eq!(owner_pid("yt-dlp-x64-1.0-512-0", ""), None);
        assert_eq!(owner_pid("onnx-directml-runtime-512", ""), None);
        assert_eq!(owner_pid("recorder-web-1.0-512-0", ".download"), None);
        assert_eq!(owner_pid("recorder-web-512-0", ""), None);
        assert_eq!(owner_pid("recorder-web--512-0", ""), None);
        assert_eq!(owner_pid("recorder-web-notes-512-0", ""), None);
        assert_eq!(owner_pid("recorder-web-1.0.-512-0", ""), None);
        assert_eq!(owner_pid("recorder-web-V1+notes-512-0", ""), None);
        assert_eq!(owner_pid("vc14-x64-runtime-adopt-512-0", ""), Some(512));
        assert_eq!(owner_pid("recorder-web-adopt-512-0", ""), None);
        assert_eq!(
            owner_pid("vc14-x64-runtime-adopt-512-0.download", ".download"),
            None
        );
        assert_eq!(owner_pid("recorder-web-1.0-0-0", ""), None);
        assert_eq!(owner_pid("recorder-web-1.0-512-001", ""), None);
    }

    #[test]
    fn listed_ids_exist_in_the_component_catalog() {
        let catalog = super::super::catalog::embedded_catalog();
        for id in ONE_SHOT_COMPONENT_IDS {
            assert!(
                catalog
                    .components
                    .iter()
                    .any(|component| component.id == id),
                "{id}"
            );
        }
    }

    #[test]
    fn missing_pid_is_not_running_but_this_process_is() {
        assert!(process_may_be_running(std::process::id()));
        // PIDs are multiples of four on Windows, so this one never exists.
        assert!(!process_may_be_running(u32::MAX - 2));
    }
}
