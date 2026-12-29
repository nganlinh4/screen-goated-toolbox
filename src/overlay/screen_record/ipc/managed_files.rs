//! The one confinement rule for file paths the recorder page supplies.
//!
//! The page may name a regular file that is
//! - inside an app-managed media root (`recordings/`, `composition-snapshots/`);
//! - an output this worker wrote into a user-chosen folder (exports, audio
//!   downloads, saved raw copies), remembered across restarts; or, for
//!   playback only,
//! - a media file the user dropped on the app this session.
//!
//! Outputs and dropped files are remembered by path and file identity, so a
//! different file later placed at that path is not trusted. Settings,
//! credentials, arbitrary user files, alternate data streams and `..` segments
//! are refused, and every decision is made on the opened file's real location,
//! so links and junctions cannot reach outside (see `confined_open`).

mod confined_open;
mod output_record;

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex, MutexGuard};

pub(in crate::overlay::screen_record) use self::confined_open::OpenedFile as PlayableFile;
use self::confined_open::{OpenedFile, open_regular_file};
use self::output_record::{FileKey, FileKeys};
use super::path_validation::validate_file_name;

/// Outputs remembered across restarts; the oldest are forgotten first.
const MAX_PRODUCED_OUTPUTS: usize = 256;
/// Dropped media files remembered for this session.
const MAX_PICKED_FILES: usize = 64;

static PRODUCED_OUTPUTS: LazyLock<Mutex<FileKeys>> = LazyLock::new(|| {
    Mutex::new(match produced_outputs_store() {
        Some(store) => FileKeys::persisted(store, MAX_PRODUCED_OUTPUTS),
        None => FileKeys::in_memory(MAX_PRODUCED_OUTPUTS),
    })
});
static PICKED_FILES: LazyLock<Mutex<FileKeys>> =
    LazyLock::new(|| Mutex::new(FileKeys::in_memory(MAX_PICKED_FILES)));

/// Where the produced-output record lives. Unit tests never read or write the
/// user's recorder state.
fn produced_outputs_store() -> Option<PathBuf> {
    if cfg!(test) {
        return None;
    }
    super::super::runtime_paths::optional_local_data_dir()
        .map(|base| base.join("screen-record-outputs.json"))
}

fn managed_media_roots() -> Vec<PathBuf> {
    vec![
        super::media_server::recordings_dir(),
        crate::paths::app_runtime_local_data_dir().join("composition-snapshots"),
    ]
}

fn lock(keys: &Mutex<FileKeys>) -> MutexGuard<'_, FileKeys> {
    keys.lock().unwrap_or_else(|error| error.into_inner())
}

/// Why the page may not use a path. The media server answers every variant
/// with 403; the variants exist for callers' messages, logs and tests.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::overlay::screen_record) enum MediaRefusal {
    /// Not absolute, or holds a `..` segment or an alternate data stream.
    MalformedPath,
    /// Missing, unreadable, or not a regular file (a directory or device).
    NotRegularFile,
    /// A regular file outside every root and grant the request allows.
    NotPermitted,
}

impl MediaRefusal {
    pub(in crate::overlay::screen_record) const HTTP_STATUS: u16 = 403;
}

impl fmt::Display for MediaRefusal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::MalformedPath => "Refusing a malformed media path",
            Self::NotRegularFile => "Media file is unavailable or not a regular file",
            Self::NotPermitted => "Refusing a file the recorder does not manage",
        })
    }
}

/// Which kinds of file a request may reach.
#[derive(Clone, Copy)]
struct Reach {
    managed: bool,
    produced: bool,
    picked: bool,
}

impl Reach {
    /// Project media: deleting, saving copies, sequence snapshots.
    const MANAGED: Self = Self {
        managed: true,
        produced: false,
        picked: false,
    };
    /// Results shown to the user: moving a saved raw copy.
    const PRODUCED: Self = Self {
        managed: false,
        produced: true,
        picked: false,
    };
    /// Renaming a recording or a result.
    const OWNED: Self = Self {
        managed: true,
        produced: true,
        picked: false,
    };
    /// Everything the page may play.
    const PLAYBACK: Self = Self {
        managed: true,
        produced: true,
        picked: true,
    };
}

struct Rule<'a> {
    managed_roots: Vec<PathBuf>,
    produced: &'a Mutex<FileKeys>,
    picked: &'a Mutex<FileKeys>,
}

impl Rule<'static> {
    fn global() -> Self {
        Self {
            managed_roots: managed_media_roots(),
            produced: &PRODUCED_OUTPUTS,
            picked: &PICKED_FILES,
        }
    }
}

impl Rule<'_> {
    fn open(&self, path: &Path, reach: Reach) -> Result<OpenedFile, MediaRefusal> {
        let opened = open_regular_file(path)?;
        let managed = || {
            self.managed_roots.iter().any(|root| {
                fs::canonicalize(root)
                    .ok()
                    .is_some_and(|root| opened.path.starts_with(&root) && opened.path != root)
            })
        };
        let remembered = |keys: &Mutex<FileKeys>| lock(keys).contains(&FileKey::of(&opened));
        if (reach.managed && managed())
            || (reach.produced && remembered(self.produced))
            || (reach.picked && remembered(self.picked))
        {
            Ok(opened)
        } else {
            Err(MediaRefusal::NotPermitted)
        }
    }

    fn remove(&self, path: &Path) -> Result<(), String> {
        use std::os::windows::fs::MetadataExt;
        use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
        let opened = confined_open::open_for_removal(path).map_err(|e| e.to_string())?;
        let key = FileKey::of(&opened);
        let managed = self.managed_roots.iter().any(|root| {
            root.symlink_metadata().is_ok_and(|m| {
                m.is_dir() && m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0
            }) && root
                .canonicalize()
                .is_ok_and(|base| opened.path.starts_with(base))
        });
        if !managed || lock(self.produced).contains(&key) || lock(self.picked).contains(&key) {
            return Err(MediaRefusal::NotPermitted.to_string());
        }
        crate::verified_scratch::delete_through(&opened.file)
            .map_err(|error| format!("Could not delete managed recording: {error}"))
    }

    fn resolve(&self, path: &Path, reach: Reach) -> Result<PathBuf, String> {
        self.open(path, reach)
            .map(|opened| opened.path)
            .map_err(|refusal| refusal.to_string())
    }
}

/// Opens a file for the media server's GET route, which streams this handle.
pub(in crate::overlay::screen_record) fn open_playable(
    path: &Path,
) -> Result<PlayableFile, MediaRefusal> {
    Rule::global().open(path, Reach::PLAYBACK)
}

/// Refuses a path the page may not play. Commands that read, import or reveal
/// a file the page names use the media server's own rule, so they reach no
/// further than playback does; they keep using the path they were given.
pub(in crate::overlay::screen_record) fn require_playable(path: &Path) -> Result<(), String> {
    open_playable(path)
        .map(drop)
        .map_err(|refusal| refusal.to_string())
}

/// Canonical path of a regular file inside an app-managed media root.
pub(in crate::overlay::screen_record) fn resolve_managed_file(
    path: &Path,
) -> Result<PathBuf, String> {
    Rule::global().resolve(path, Reach::MANAGED)
}

/// Canonical path of an output the recorder wrote into a user folder.
pub(in crate::overlay::screen_record) fn resolve_produced_output(
    path: &Path,
) -> Result<PathBuf, String> {
    Rule::global().resolve(path, Reach::PRODUCED)
}

fn remember(keys: &Mutex<FileKeys>, path: &Path) {
    if let Ok(opened) = open_regular_file(path) {
        lock(keys).insert(FileKey::of(&opened));
    }
}

/// Lets the page act on a file the recorder just wrote into a user folder.
pub(in crate::overlay::screen_record) fn grant_produced_output(path: &Path) {
    remember(&PRODUCED_OUTPUTS, path);
}

/// Lets the page play a media file the user dropped on the app.
pub(in crate::overlay::screen_record) fn grant_picked_file(path: &Path) {
    remember(&PICKED_FILES, path);
}

/// Grants the primary path and every artifact of a successful export result.
pub(super) fn grant_export_outputs(result: &serde_json::Value) {
    if result["status"] != "success" {
        return;
    }
    let artifacts = result["artifacts"].as_array().into_iter().flatten();
    for path in std::iter::once(&result["path"])
        .chain(artifacts.map(|artifact| &artifact["path"]))
        .filter_map(serde_json::Value::as_str)
    {
        grant_produced_output(Path::new(path));
    }
}

/// Moves a produced-output grant from `from` (a resolved path) to the file's
/// new location.
pub(in crate::overlay::screen_record) fn transfer_produced_output(from: &Path, to: &Path) {
    transfer(&PRODUCED_OUTPUTS, from, to);
}

fn transfer(keys: &Mutex<FileKeys>, from: &Path, to: &Path) {
    if let Ok(opened) = open_regular_file(to) {
        lock(keys).transfer(from, FileKey::of(&opened));
    }
}

pub fn delete_recording_file(path: &str) -> Result<(), String> {
    Rule::global().remove(Path::new(path))
}

/// Renames a managed or produced media file in place, keeping its extension.
pub(super) fn rename_media_file(path: &Path, new_name: &str) -> Result<PathBuf, String> {
    rename_owned_media_file(path, new_name, &Rule::global())
}

fn rename_owned_media_file(path: &Path, new_name: &str, rule: &Rule) -> Result<PathBuf, String> {
    let new_name = validate_file_name(new_name)?;
    let resolved = rule.resolve(path, Reach::OWNED)?;
    let old_extension = path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default();
    let new_extension = Path::new(&new_name)
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default();
    if old_extension.is_empty() || !old_extension.eq_ignore_ascii_case(new_extension) {
        return Err("Renaming must preserve the media file extension".to_string());
    }
    // Move the verified file itself, not whatever the page's spelling of the
    // path names by now.
    let renamed = resolved.with_file_name(&new_name);
    rename_without_replacing(&resolved, &renamed)?;
    transfer(rule.produced, &resolved, &renamed);
    Ok(path.with_file_name(new_name))
}

/// `fs::rename` replaces an existing target, and an `exists()` pre-check both
/// races and rejects a case-only rename (the old file "exists" under the new
/// name on NTFS). Without MOVEFILE_REPLACE_EXISTING the OS does both right.
fn rename_without_replacing(from: &Path, to: &Path) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, ERROR_FILE_EXISTS};
    use windows::Win32::Storage::FileSystem::{MOVE_FILE_FLAGS, MoveFileExW};
    use windows::core::{HRESULT, PCWSTR};

    let wide = |path: &Path| -> Vec<u16> { path.as_os_str().encode_wide().chain([0]).collect() };
    let (from, to) = (wide(from), wide(to));
    unsafe {
        MoveFileExW(
            PCWSTR(from.as_ptr()),
            PCWSTR(to.as_ptr()),
            MOVE_FILE_FLAGS(0),
        )
    }
    .map_err(|error| {
        let exists = [ERROR_ALREADY_EXISTS, ERROR_FILE_EXISTS]
            .into_iter()
            .any(|code| error.code() == HRESULT::from_win32(code.0));
        if exists {
            "A file with that name already exists".to_string()
        } else {
            format!("Rename failed: {error}")
        }
    })
}

#[cfg(test)]
#[path = "managed_files_tests.rs"]
mod tests;
