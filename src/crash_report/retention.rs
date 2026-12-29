use super::storage::{is_reparse, owned_file, read_identity};
use anyhow::{Context, Result, bail};
use sha2::{Digest, Sha256};
use std::fs::{File, OpenOptions};
use std::os::windows::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::{HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject};
use windows::core::PCWSTR;

const RETAIN_SESSIONS: usize = 8;
const RETAIN_BYTES: u64 = 128 * 1024 * 1024;
const RETENTION_MUTEX_WAIT_MS: u32 = 5_000;
pub(super) const OBSERVER_LOCK: &str = ".observer.lock";
pub(super) const EXIT_TEMP_FILE: &str = ".exit.txt.tmp";

/// Bootstrap logs are written before a session exists; once stale they hold
/// nothing a later launch needs.
const BOOTSTRAP_MAX_AGE: std::time::Duration = std::time::Duration::from_secs(7 * 24 * 60 * 60);

type ScannedSession = (bool, std::time::SystemTime, u64, PathBuf, u64);

struct RetentionMutexGuard {
    _handle: std::os::windows::io::OwnedHandle,
    raw: HANDLE,
    locked: bool,
}

impl Drop for RetentionMutexGuard {
    fn drop(&mut self) {
        if self.locked {
            unsafe {
                let _ = ReleaseMutex(self.raw);
            }
        }
    }
}

fn acquire_retention_mutex(canonical_root: &Path) -> Option<RetentionMutexGuard> {
    let normalized = canonical_root
        .to_string_lossy()
        .replace('/', "\\")
        .to_ascii_lowercase();
    let digest = Sha256::digest(normalized.as_bytes());
    let mut suffix = String::with_capacity(16);
    for byte in digest.iter().take(8) {
        suffix.push_str(&format!("{byte:02x}"));
    }
    let wide: Vec<u16> = format!("Local\\SGTCrashRetention-{suffix}")
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let raw = unsafe { CreateMutexW(None, false, PCWSTR(wide.as_ptr())) }.ok()?;
    let handle = unsafe { crate::win_raii::own_handle(raw) }?;
    let wait = unsafe { WaitForSingleObject(raw, RETENTION_MUTEX_WAIT_MS) };
    let locked = wait == WAIT_OBJECT_0 || wait == WAIT_ABANDONED;
    if !locked {
        return None;
    }
    Some(RetentionMutexGuard {
        _handle: handle,
        raw,
        locked,
    })
}

/// Exclusive OS-enforced lock held by the diagnostic observer until `exit.txt`
/// has been atomically published.
pub(super) fn acquire_observer_lock(directory: &Path) -> Result<File> {
    OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .share_mode(0)
        .open(directory.join(OBSERVER_LOCK))
        .with_context(|| format!("acquire observer lock in {}", directory.display()))
}

pub(super) fn observer_is_active(directory: &Path) -> bool {
    let path = directory.join(OBSERVER_LOCK);
    match std::fs::symlink_metadata(&path) {
        Ok(metadata) if metadata.is_file() && !is_reparse(&metadata) => {}
        Ok(_) => return true,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return false,
        Err(_) => return true,
    }
    match OpenOptions::new()
        .read(true)
        .write(true)
        .share_mode(0)
        .open(&path)
    {
        Ok(_) => false,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
        Err(_) => true,
    }
}

// Only completed, verified SGT session directories are disposable. Running or
// uncertain state, active observers, and unfamiliar files are preserved.
pub(super) fn prune(root: &Path) -> Result<()> {
    let Some(_pins) = crate::overlay::storage_files::guard_ancestors(root)? else {
        return Ok(());
    };
    let canonical_root = root.canonicalize()?;
    let _mutex = acquire_retention_mutex(&canonical_root).context("diagnostic retention busy")?;
    prune_locked(root, &canonical_root, None)
}

/// Count the pending report in the same pass that retires old sessions. Keep
/// the retention lock through publication so two observers cannot both claim
/// the last slot. Observing an exit takes priority over a failed cleanup.
pub(super) fn finish_session(directory: &Path, report: &str, observer: File) -> Result<()> {
    let root = directory.parent().context("missing diagnostic root")?;
    let pins = crate::overlay::storage_files::guard_ancestors(root)
        .ok()
        .flatten();
    let canonical = pins.as_ref().and_then(|_| root.canonicalize().ok());
    let mutex = canonical.as_deref().and_then(acquire_retention_mutex);
    if let (Some(_), Some(canonical)) = (&mutex, &canonical)
        && let Err(error) = prune_locked(root, canonical, Some((directory, report)))
    {
        let _ = super::storage::append_event(directory, &format!("retention deferred: {error:#}"));
    }
    super::storage::write_report_atomic(&directory.join("exit.txt"), report)?;
    drop(observer);
    let _ = std::fs::remove_file(directory.join(OBSERVER_LOCK));
    Ok(())
}

fn prune_locked(root: &Path, canonical_root: &Path, closing: Option<(&Path, &str)>) -> Result<()> {
    let mut sessions = Vec::new();
    let mut first_error = None;
    // The ordinary scan always skips sessions with an active observer lock.
    if let Some((path, exit)) = closing
        && let Some((bytes, _, has_panic)) = owned_files(path)?
    {
        let identity = read_identity(path)?;
        let intent = std::fs::read_to_string(path.join("exit-intent.txt")).unwrap_or_default();
        sessions.push((
            is_incident(&identity.role, has_panic, exit, &intent),
            std::time::SystemTime::now(),
            identity.created,
            path.to_owned(),
            bytes.saturating_add(exit.len() as u64),
        ));
    }
    for entry in std::fs::read_dir(root)? {
        // Another process may be pruning the same root: an entry that vanishes
        // or cannot be read is skipped instead of abandoning the whole pass.
        match scan_session(entry, canonical_root) {
            Ok(Some(session)) => sessions.push(session),
            Ok(None) => {}
            Err(error) => {
                first_error.get_or_insert(error);
            }
        }
    }
    // Routine launches must not evict the only evidence of an earlier crash.
    sessions.sort_by_key(|(incident, newest, created, _, _)| {
        std::cmp::Reverse((*incident, *newest, *created))
    });
    let mut total = 0_u64;
    let mut retained = [0_usize; 2];
    for (incident, _, _, path, bytes) in sessions {
        let count = &mut retained[usize::from(incident)];
        if *count < RETAIN_SESSIONS && total.saturating_add(bytes) <= RETAIN_BYTES {
            *count += 1;
            total = total.saturating_add(bytes);
            continue;
        }
        if closing.is_some_and(|(current, _)| current == path) {
            continue;
        }
        if let Err(error) = remove_session(&path, canonical_root) {
            first_error.get_or_insert(error);
        }
    }
    first_error.map_or(Ok(()), Err)
}

/// Local-data reset: removes every finished session and other processes'
/// bootstrap logs. Sessions of running processes (this one included) and
/// anything this module did not write are preserved.
pub(super) fn purge_finished(root: &Path) -> Result<()> {
    let Some(_pins) = crate::overlay::storage_files::guard_ancestors(root)? else {
        return Ok(());
    };
    let canonical_root = match root.canonicalize() {
        Ok(path) => path,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.into()),
    };
    let _mutex = acquire_retention_mutex(&canonical_root).context("diagnostic retention busy")?;
    let own_bootstrap = format!("bootstrap-{}", std::process::id());
    let mut first_error = None;
    for entry in std::fs::read_dir(root)? {
        let removed = entry.map_err(anyhow::Error::from).and_then(|entry| {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if !name.starts_with("bootstrap-") {
                return match scan_session(Ok(entry), &canonical_root)? {
                    Some((_, _, _, path, _)) => remove_session(&path, &canonical_root),
                    None => Ok(()),
                };
            }
            let metadata = entry.metadata()?;
            let path = entry.path();
            if name != own_bootstrap
                && metadata.is_dir()
                && !is_reparse(&metadata)
                && owned_files(&path)?.is_some()
            {
                remove_session(&path, &canonical_root)?;
            }
            Ok(())
        });
        if let Err(error) = removed {
            first_error.get_or_insert(error);
        }
    }
    first_error.map_or(Ok(()), Err)
}

fn scan_session(
    entry: std::io::Result<std::fs::DirEntry>,
    canonical_root: &Path,
) -> Result<Option<ScannedSession>> {
    let entry = match entry {
        Ok(entry) => entry,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let path = entry.path();
    let metadata = match entry.metadata() {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    if !metadata.is_dir() || is_reparse(&metadata) {
        return Ok(None);
    }
    if entry
        .file_name()
        .to_string_lossy()
        .starts_with("bootstrap-")
    {
        let stale = metadata
            .modified()
            .ok()
            .and_then(|modified| modified.elapsed().ok())
            .is_some_and(|age| age >= BOOTSTRAP_MAX_AGE);
        if stale && owned_files(&path)?.is_some() {
            remove_session(&path, canonical_root)?;
        }
        return Ok(None);
    }
    let Ok(identity) = read_identity(&path) else {
        return Ok(None);
    };
    if entry.file_name() != identity.session().as_str()
        || super::monitor::process_may_be_alive(identity.pid, identity.created)
        || observer_is_active(&path)
    {
        return Ok(None);
    }
    let Some((bytes, newest, has_panic)) = owned_files(&path)? else {
        return Ok(None);
    };
    let exit = std::fs::read_to_string(path.join("exit.txt")).unwrap_or_default();
    let exit_intent = std::fs::read_to_string(path.join("exit-intent.txt")).unwrap_or_default();
    let incident = is_incident(&identity.role, has_panic, &exit, &exit_intent);
    Ok(Some((incident, newest, identity.created, path, bytes)))
}

/// Sessions retention protects first. A crash artifact always counts. An
/// unexplained exit counts only for the host: renderers are torn down with
/// their job whenever the host retires or quits, and the host already logs
/// each renderer's exit status, so those teardowns must not evict the
/// evidence of a real crash. Intentional host exits — including console-control
/// stops (`0x00000082` / `0xC000013A` matched by `reason=console-control`) —
/// stay routine so development restarts never evict real crash evidence.
pub(super) fn is_incident(role: &str, has_panic: bool, exit: &str, exit_intent: &str) -> bool {
    if has_panic {
        return true;
    }
    if role != "host" {
        return false;
    }
    if !exit.contains("exit_intent_recorded=true\n") {
        return true;
    }
    if exit.contains("exit_code=0x00000000\n") {
        return false;
    }
    let is_console_control = exit_intent
        .lines()
        .any(|line| line.trim() == "reason=console-control");
    if is_console_control
        && (exit.contains("exit_code=0x00000082\n") || exit.contains("exit_code=0xC000013A\n"))
    {
        return false;
    }
    true
}

/// Total bytes, newest modification and whether a crash artifact exists, or
/// `None` when the directory holds anything this module did not write.
fn owned_files(path: &Path) -> Result<Option<(u64, std::time::SystemTime, bool)>> {
    let mut bytes = 0_u64;
    let mut newest = std::time::UNIX_EPOCH;
    let mut has_panic = false;
    for file in std::fs::read_dir(path)? {
        let file = file?;
        let name = file.file_name();
        let name = name.to_string_lossy();
        let metadata = file.metadata()?;
        if !file.file_type()?.is_file() || is_reparse(&metadata) || !owned_file(&name) {
            return Ok(None);
        }
        bytes = bytes.saturating_add(metadata.len());
        newest = newest.max(metadata.modified()?);
        has_panic |= name.starts_with("panic-") || name == "native.dmp";
    }
    Ok(Some((bytes, newest, has_panic)))
}

pub(super) fn remove_session(path: &Path, canonical_root: &Path) -> Result<()> {
    let resolved = match path.canonicalize() {
        Ok(resolved) => resolved,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.into()),
    };
    if resolved.parent() != Some(canonical_root) {
        bail!("diagnostic retention target escaped root");
    }
    if observer_is_active(&resolved) {
        return Ok(());
    }
    let name = resolved
        .file_name()
        .map(|value| value.to_string_lossy().into_owned())
        .unwrap_or_default();
    if !name.starts_with("bootstrap-") {
        let Ok(identity) = read_identity(&resolved) else {
            return Ok(());
        };
        if identity.session() != name
            || super::monitor::process_may_be_alive(identity.pid, identity.created)
        {
            return Ok(());
        }
    }
    // Revalidate complete directory ownership immediately before unlinking so
    // an unfamiliar file appearing after scan is never removed.
    if owned_files(&resolved)?.is_none() {
        return Ok(());
    }
    // The files that identify and classify a session go last: one interrupted
    // part way (a file held open, or the process killed) stays recognisable,
    // keeps its routine/incident class and is retried by a later pass instead
    // of becoming an orphan or a false incident.
    const LAST: [&str; 2] = ["exit.txt", "identity.json"];
    let files = match std::fs::read_dir(&resolved) {
        Ok(files) => files,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error).context("list old diagnostic session"),
    };
    for file in files {
        let file = file?;
        let file_name = file.file_name();
        let file_name_str = file_name.to_string_lossy();
        let metadata = match file.metadata() {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error.into()),
        };
        if !file.file_type()?.is_file() || is_reparse(&metadata) || !owned_file(&file_name_str) {
            return Ok(());
        }
        if !LAST.iter().any(|last| file_name == *last) {
            remove_if_present(&file.path(), |path| std::fs::remove_file(path))?;
        }
    }
    for last in LAST {
        remove_if_present(&resolved.join(last), |path| std::fs::remove_file(path))?;
    }
    remove_if_present(&resolved, |path| std::fs::remove_dir(path))
}

fn remove_if_present(path: &Path, remove: impl FnOnce(&Path) -> std::io::Result<()>) -> Result<()> {
    match remove(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => {
            Err(error).with_context(|| format!("prune old diagnostic file {}", path.display()))
        }
    }
}

#[cfg(test)]
#[path = "retention_tests.rs"]
mod tests;
