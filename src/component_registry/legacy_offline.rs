//! One-click removal of offline speech engines that earlier releases installed.
//!
//! Those engines are gone (see `docs/OFFLINE-ENGINES.md`), but their models,
//! runtimes and working files can remain on disk. This module lists only their
//! exact known folders under the app data root, so Downloaded Tools can show
//! their size and remove them when the user asks.

use std::path::{Path, PathBuf};

use anyhow::{Result, bail};

/// Registry ids of removed engines: their `components/<id>` folders and their
/// `<id>-...` entries in the registry's working directories.
const COMPONENT_IDS: [&str; 13] = [
    "kokoro-82m-v1-model",
    "step-audio-editx-model",
    "magpie-multilingual-357m-model",
    "vieneu-v2-turbo-model",
    "step-audio-runtime",
    "magpie-runtime",
    "vieneu-runtime",
    "qwen3-asr-0-6b-model",
    "qwen3-asr-1-7b-model",
    "qwen3-cuda-runtime",
    "local-asr-worker",
    "supertonic-3-model",
    "sherpa-onnx-runtime",
];

const WORKING_DIRECTORIES: [&str; 3] = [
    "component-staging",
    "component-downloads",
    "component-partials",
];

/// Former Local and Roaming paths share the same root after migration.
const RETIRED_FOLDERS: [&str; 26] = [
    "models/kokoro_v1",
    "models/supertonic_3",
    "models/voxtral_tts_2603",
    "models/magpie_multilingual_357m",
    "models/moonshine_tiny_streaming_en",
    "models/nemotron-speech-streaming-en-0-6b",
    "models/step_audio_editx",
    "models/parakeet",
    "models/parakeet_tdt_0_6b_v3",
    "models/qwen3_asr_0_6b",
    "models/qwen3_asr_1_7b",
    "models/streaming-zipformer-en-kroko",
    "models/streaming-zipformer-korean",
    "models/streaming-zipformer-zh",
    "models/streaming-zipformer-fr-kroko",
    "models/streaming-zipformer-de-kroko",
    "models/streaming-zipformer-es-kroko",
    "models/streaming-zipformer-small-ru-vosk",
    "models/streaming-zipformer-multilingual-8lang",
    "bin/qwen3_asr_reference",
    "bin/x64/sherpa-onnx",
    "bin/step_audio_runtime",
    "bin/magpie_runtime",
    "bin/vieneu_runtime",
    "tmp/magpie_tts",
    "worker-workspaces/local-asr-worker",
];

const MAX_WORKING_ENTRIES: usize = 4096;
const MAX_SIZE_ENTRIES: usize = 500_000;

/// Legacy folders and files present on disk, with their combined size.
pub(crate) struct LegacyFolders {
    pub(crate) paths: Vec<PathBuf>,
}

impl LegacyFolders {
    pub(crate) fn total_bytes(&self) -> u64 {
        self.paths.iter().map(|path| entry_size(path)).sum()
    }
}

pub(crate) fn scan() -> Result<LegacyFolders> {
    scan_root(&crate::paths::app_runtime_local_data_dir())
}

/// Only the dedicated row explicitly removes old standalone model folders.
pub(crate) fn remove() -> Result<()> {
    let _guard = super::acquire_mutation_guard()?;
    remove_root(
        &crate::paths::app_runtime_local_data_dir(),
        Scope::IncludeStandalone,
    )
}

/// Bulk cleanup has no evidence of the former contents of standalone folders.
pub(crate) fn clean_verified() -> Result<()> {
    let _guard = super::acquire_mutation_guard()?;
    remove_root(&crate::paths::app_runtime_local_data_dir(), Scope::Verified)
}

#[derive(Clone, Copy)]
enum Scope {
    Verified,
    IncludeStandalone,
}

fn scan_root(root: &Path) -> Result<LegacyFolders> {
    Ok(LegacyFolders {
        paths: present_paths(root)?,
    })
}

fn remove_root(root: &Path, scope: Scope) -> Result<()> {
    let mut failures = 0;
    for path in present_paths(root)? {
        if let Err(error) = remove_entry(root, &path, scope) {
            failures += 1;
            crate::log_info!(
                "[Components] Kept legacy offline entry {}: {error:#}",
                path.display()
            );
        }
    }
    if failures > 0 {
        bail!("{failures} legacy offline folder(s) could not be removed");
    }
    Ok(())
}

fn present_paths(root: &Path) -> Result<Vec<PathBuf>> {
    let mut present = Vec::new();
    let folders = RETIRED_FOLDERS.iter().map(PathBuf::from).chain(
        COMPONENT_IDS
            .iter()
            .map(|id| Path::new("components").join(id)),
    );
    for relative in folders {
        if !regular_parents(root, &relative)? {
            continue;
        }
        let path = root.join(relative);
        match std::fs::symlink_metadata(&path) {
            Ok(meta) if meta.is_dir() && !super::is_reparse_point(&meta) => present.push(path),
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }
    for directory in WORKING_DIRECTORIES {
        let parent = root.join(directory);
        let Some(_guards) = crate::overlay::storage_files::guard_ancestors(&parent)? else {
            continue;
        };
        for entry in std::fs::read_dir(&parent)?.take(MAX_WORKING_ENTRIES) {
            let entry = entry?;
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            let is_stage = directory == "component-staging";
            if !owned_working_entry(directory, &name) {
                continue;
            }
            let meta = std::fs::symlink_metadata(entry.path())?;
            if !super::is_reparse_point(&meta)
                && if is_stage {
                    meta.is_dir()
                } else {
                    meta.is_file()
                }
            {
                present.push(entry.path());
            }
        }
    }
    Ok(present)
}

fn owned_working_entry(directory: &str, name: &str) -> bool {
    if directory == "component-partials" {
        return COMPONENT_IDS.iter().any(|id| {
            name.strip_prefix(id)
                .and_then(|tail| tail.strip_prefix('-'))
                .and_then(|tail| {
                    tail.strip_suffix(".part")
                        .or_else(|| tail.strip_suffix(".part.json"))
                })
                .is_some_and(|digest| {
                    digest.len() == 64 && digest.bytes().all(|byte| byte.is_ascii_hexdigit())
                })
        });
    }
    let suffix = if directory == "component-staging" {
        ""
    } else {
        ".download"
    };
    super::interrupted_installs::working_pid(name, suffix, &COMPONENT_IDS)
        .is_some_and(|pid| !super::interrupted_installs::process_may_be_running(pid))
}

/// True when `root` and every directory between it and `relative` exist as
/// regular directories, never reparse points.
fn regular_parents(root: &Path, relative: &Path) -> Result<bool> {
    let mut current = root.to_path_buf();
    let mut directories = vec![current.clone()];
    if let Some(parent) = relative.parent() {
        for component in parent.components() {
            current.push(component);
            directories.push(current.clone());
        }
    }
    for directory in directories {
        match std::fs::symlink_metadata(&directory) {
            Ok(metadata) if metadata.is_dir() && !super::is_reparse_point(&metadata) => {}
            Ok(_) => return Ok(false),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            Err(error) => return Err(error.into()),
        }
    }
    Ok(true)
}

fn remove_entry(root: &Path, path: &Path, scope: Scope) -> Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| anyhow::anyhow!("missing parent"))?;
    if parent == root.join("components") {
        let id = path
            .file_name()
            .and_then(|name| name.to_str())
            .filter(|name| COMPONENT_IDS.contains(name))
            .ok_or_else(|| anyhow::anyhow!("unknown component"))?;
        let _lease = super::lease::reserve_exclusive_mutation(id)?;
        let guards = super::lock_ancestors(path)?;
        let (versions, truncated) =
            super::removal::directories_up_to(path, super::removal::MAX_VERSIONS_PER_REMOVAL)?;
        let mut kept = truncated;
        for version in versions {
            kept |= !super::removal::remove_superseded_version(id, &version)?.is_empty();
        }
        drop(guards);
        anyhow::ensure!(!kept, "retained modified or unverified component files");
        return super::recovery::delete_empty_directory(path);
    }
    if parent == root.join("component-downloads") || parent == root.join("component-partials") {
        anyhow::ensure!(
            super::recovery::delete_regular(path, None)?,
            "download changed"
        );
        return Ok(());
    }
    anyhow::ensure!(
        parent == root.join("component-staging") || matches!(scope, Scope::IncludeStandalone),
        "standalone models can only be removed from the legacy model row"
    );
    super::interrupted_installs::remove_tree(path)
}

/// Bytes under `path`, without following reparse points and stopping after a
/// bounded number of entries.
fn entry_size(path: &Path) -> u64 {
    let mut total = 0;
    let mut visited = 0;
    let mut pending = vec![path.to_path_buf()];
    while let Some(current) = pending.pop() {
        let Ok(metadata) = std::fs::symlink_metadata(&current) else {
            continue;
        };
        if super::is_reparse_point(&metadata) {
            continue;
        }
        if metadata.is_file() {
            total += metadata.len();
            continue;
        }
        let Ok(Some(_guards)) = crate::overlay::storage_files::guard_ancestors(&current) else {
            continue;
        };
        let Ok(entries) = std::fs::read_dir(&current) else {
            continue;
        };
        for entry in entries.flatten() {
            visited += 1;
            if visited > MAX_SIZE_ENTRIES {
                return total;
            }
            pending.push(entry.path());
        }
    }
    total
}

#[cfg(test)]
mod tests;
