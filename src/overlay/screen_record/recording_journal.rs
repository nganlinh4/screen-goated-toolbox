//! Durable ownership before capture creates raw files and until project commit.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest as _, Sha256};
use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::os::windows::ffi::OsStrExt as _;
use std::os::windows::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{LazyLock, Mutex};
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject};
use windows::core::PCWSTR;

static IO: Mutex<()> = Mutex::new(());
static LIVE_OWNERS: LazyLock<Mutex<HashMap<PathBuf, File>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
const JOURNAL: &str = ".pending-recording.json";
const OWNER_LOCK: &str = ".recording-session.lock";
const IO_MUTEX_WAIT_MS: u32 = 10_000;
const MEDIA: [(&str, &str); 4] = [
    ("videoFilePath", "videoUrl"),
    ("deviceAudioPath", "deviceAudioUrl"),
    ("micAudioPath", "micAudioUrl"),
    ("webcamVideoPath", "webcamVideoUrl"),
];

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Journal {
    version: u32,
    pub id: u64,
    pub paths: Vec<PathBuf>,
    pub result: Option<Value>,
    pub error: Option<String>,
}

struct Store(PathBuf);

impl Store {
    fn path(&self) -> PathBuf {
        self.0.join(JOURNAL)
    }

    fn owner_lock_path(&self) -> PathBuf {
        self.0.join(OWNER_LOCK)
    }

    fn canonical_dir(&self) -> PathBuf {
        self.0
            .canonicalize()
            .unwrap_or_else(|_| std::path::absolute(&self.0).unwrap_or_else(|_| self.0.clone()))
    }

    fn acquire_live_owner(&self) -> Result<File, String> {
        std::fs::create_dir_all(&self.0).map_err(|e| e.to_string())?;
        OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .share_mode(0)
            .open(self.owner_lock_path())
            .map_err(|error| {
                if error.raw_os_error() == Some(32) || error.raw_os_error() == Some(33) {
                    "Another recorder worker currently owns an active recording".to_string()
                } else {
                    format!("Recording ownership lock unavailable: {error}")
                }
            })
    }

    fn ensure_no_other_live_owner(&self) -> Result<(), String> {
        let dir = self.canonical_dir();
        if LIVE_OWNERS
            .lock()
            .map_err(|_| "Recording ownership lock is poisoned")?
            .contains_key(&dir)
        {
            return Ok(());
        }
        if !self.owner_lock_path().exists() {
            return Ok(());
        }
        let probe = self.acquire_live_owner()?;
        drop(probe);
        Ok(())
    }

    fn normalize(&self, path: &Path) -> Result<PathBuf, String> {
        let root = self.0.canonicalize().map_err(|e| e.to_string())?;
        let parent = path
            .parent()
            .ok_or("Recording file has no parent")?
            .canonicalize()
            .map_err(|e| e.to_string())?;
        if parent != root {
            return Err("Recording ownership must remain inside recordings".into());
        }
        Ok(root.join(path.file_name().ok_or("Recording file has no name")?))
    }

    fn read(&self) -> Result<Option<Journal>, String> {
        let bytes = match std::fs::read(self.path()) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.to_string()),
        };
        let journal: Journal = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
        if journal.version != 1 {
            return Err("Unknown recording journal version".into());
        }
        for path in &journal.paths {
            self.normalize(path)?;
        }
        if let Some(result) = &journal.result {
            let id = result["recordingId"]
                .as_str()
                .ok_or("Recording identity is missing")?;
            if id.len() != 32
                || !id
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            {
                return Err("Recording identity is invalid".into());
            }
            for (path_key, _) in MEDIA {
                if let Some(path) = result[path_key].as_str().filter(|p| !p.is_empty()) {
                    let owned = self.normalize(Path::new(path))?;
                    if !journal.paths.contains(&owned) {
                        return Err("Recording result references an unowned file".into());
                    }
                }
            }
        }
        Ok(Some(journal))
    }

    fn write(&self, journal: &Journal) -> Result<(), String> {
        crate::atomic_json::write_json_atomic(&self.path(), journal).map_err(|e| e.to_string())
    }

    fn begin(&self, id: u64) -> Result<(), String> {
        std::fs::create_dir_all(&self.0).map_err(|e| e.to_string())?;
        let dir = self.canonical_dir();
        let mut live_owners = LIVE_OWNERS
            .lock()
            .map_err(|_| "Recording ownership lock is poisoned")?;
        let already_owned = live_owners.contains_key(&dir);
        if !already_owned {
            let file = self.acquire_live_owner()?;
            live_owners.insert(dir.clone(), file);
        }
        if self.read()?.is_some() {
            if !already_owned {
                live_owners.remove(&dir);
            }
            return Err("A recording ownership journal still needs attention".into());
        }
        if let Err(error) = self.write(&Journal {
            version: 1,
            id,
            paths: Vec::new(),
            result: None,
            error: None,
        }) {
            if !already_owned {
                live_owners.remove(&dir);
            }
            return Err(error);
        }
        Ok(())
    }

    fn track(&self, path: &Path) -> Result<(), String> {
        let mut journal = self
            .read()?
            .ok_or("Recording ownership journal is unavailable")?;
        if journal.result.is_some() {
            return Err("Recording has already been finalized".into());
        }
        let path = self.normalize(path)?;
        if journal.paths.contains(&path) {
            return Ok(());
        }
        if path.try_exists().map_err(|e| e.to_string())? {
            return Err("Recording path already exists".into());
        }
        journal.paths.push(path);
        self.write(&journal)
    }

    fn ready(&self, result: &Value) -> Result<(), String> {
        let mut journal = self
            .read()?
            .ok_or("Recording ownership journal is unavailable")?;
        let mut result = result.clone();
        for (_, url) in MEDIA {
            result
                .as_object_mut()
                .ok_or("Invalid recording result")?
                .remove(url);
        }
        journal.result = Some(result);
        journal.error = None;
        self.write(&journal)
    }

    fn failed_start(&self, error: &str) -> Result<Option<Journal>, String> {
        let Some(mut journal) = self.read()? else {
            self.release_live_owner();
            return Ok(None);
        };
        if !journal.paths.iter().any(|path| path.exists()) {
            self.clear()?;
            self.release_live_owner();
            return Ok(None);
        }
        journal.error = Some(error.to_owned());
        self.write(&journal)?;
        Ok(Some(journal))
    }

    fn clear_for_recording_id(&self, recording_id: &str) -> Result<(), String> {
        self.ensure_no_other_live_owner()?;
        let Some(journal) = self.read()? else {
            self.release_live_owner();
            return Ok(());
        };
        let on_disk_id = journal
            .result
            .as_ref()
            .and_then(|value| value["recordingId"].as_str());
        if on_disk_id != Some(recording_id) {
            return Err("On-disk recording journal belongs to another recording".to_string());
        }
        self.clear()?;
        self.release_live_owner();
        Ok(())
    }

    fn clear_for_failure_id(&self, failure_id: u64) -> Result<(), String> {
        self.ensure_no_other_live_owner()?;
        let Some(journal) = self.read()? else {
            self.release_live_owner();
            return Ok(());
        };
        if journal.id != failure_id || journal.result.is_some() {
            return Err("On-disk recording journal belongs to another recording".to_string());
        }
        self.clear()?;
        self.release_live_owner();
        Ok(())
    }

    fn release_live_owner(&self) {
        let dir = self.canonical_dir();
        if let Ok(mut live_owners) = LIVE_OWNERS.lock() {
            live_owners.remove(&dir);
        }
    }

    fn clear(&self) -> Result<(), String> {
        match std::fs::remove_file(self.path()) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.to_string()),
        }
    }
}

struct ProcessMutexGuard(HANDLE);

impl ProcessMutexGuard {
    fn acquire(dir: &Path) -> Result<Self, String> {
        let canonical = dir
            .canonicalize()
            .unwrap_or_else(|_| std::path::absolute(dir).unwrap_or_else(|_| dir.to_path_buf()));
        let normalized = canonical
            .to_string_lossy()
            .replace('/', "\\")
            .to_ascii_lowercase();
        let digest = Sha256::digest(normalized.as_bytes());
        let mut suffix = String::with_capacity(32);
        for byte in digest.iter().take(16) {
            suffix.push_str(&format!("{byte:02x}"));
        }
        let name: Vec<u16> = std::ffi::OsStr::new(&format!("Local\\SGT-RecordingJournal-{suffix}"))
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let handle = unsafe { CreateMutexW(None, false, PCWSTR(name.as_ptr())) }
            .map_err(|error| format!("Recording journal cross-process mutex failed: {error}"))?;
        let wait = unsafe { WaitForSingleObject(handle, IO_MUTEX_WAIT_MS) };
        if wait != WAIT_OBJECT_0 && wait != WAIT_ABANDONED {
            unsafe {
                let _ = CloseHandle(handle);
            }
            return Err("Timed out waiting for recording journal lock".to_string());
        }
        Ok(Self(handle))
    }
}

impl Drop for ProcessMutexGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = ReleaseMutex(self.0);
            let _ = CloseHandle(self.0);
        }
    }
}

fn with_store<T>(work: impl FnOnce(Store) -> Result<T, String>) -> Result<T, String> {
    let _lock = IO
        .lock()
        .map_err(|_| "Recording journal lock is unavailable")?;
    let dir = crate::paths::app_runtime_local_data_dir().join("recordings");
    let _process_lock = ProcessMutexGuard::acquire(&dir)?;
    work(Store(dir))
}

pub(super) fn read_for_recovery() -> Result<Option<Journal>, String> {
    with_store(|s| {
        s.ensure_no_other_live_owner()?;
        s.read()
    })
}
pub(super) fn begin(id: u64) -> Result<(), String> {
    with_store(|s| s.begin(id))
}
pub(super) fn track(path: &Path) -> Result<(), String> {
    with_store(|s| s.track(path))
}
pub(super) fn ready(result: &Value) -> Result<(), String> {
    with_store(|s| s.ready(result))
}
pub(super) fn failed_start(error: &str) -> Result<Option<Journal>, String> {
    with_store(|s| s.failed_start(error))
}
pub(super) fn clear_for_recording_id(recording_id: &str) -> Result<(), String> {
    with_store(|s| s.clear_for_recording_id(recording_id))
}
pub(super) fn clear_for_failure_id(failure_id: u64) -> Result<(), String> {
    with_store(|s| s.clear_for_failure_id(failure_id))
}
#[cfg(test)]
pub(super) fn clear() -> Result<(), String> {
    with_store(|s| {
        s.clear()?;
        s.release_live_owner();
        Ok(())
    })
}

pub(super) fn refresh_media_urls(result: &Value) -> Result<Value, String> {
    let mut port = super::SERVER_PORT.load(Ordering::SeqCst);
    if port == 0 {
        port = super::ipc::start_global_media_server().map_err(|e| e.to_string())?;
    }
    let token = super::MEDIA_SERVER_TOKEN
        .get()
        .ok_or("Recording media server is unavailable")?;
    let mut value = result.clone();
    for (path, url) in MEDIA {
        value[url] = value[path]
            .as_str()
            .filter(|path| !path.is_empty())
            .map_or_else(
                || Value::String(String::new()),
                |path| Value::String(super::ipc::media_server::media_url(port, token, path)),
            );
    }
    Ok(value)
}

#[cfg(test)]
#[path = "recording_journal_tests.rs"]
mod tests;
