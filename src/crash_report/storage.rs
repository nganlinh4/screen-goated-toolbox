use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::os::windows::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};

pub(super) use super::retention::{
    EXIT_TEMP_FILE, OBSERVER_LOCK, acquire_observer_lock, prune, purge_finished,
};

const REPORT_BYTES: usize = 256 * 1024;

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Identity {
    pub pid: u32,
    pub created: u64,
    pub role: String,
    pub version: String,
    pub executable: PathBuf,
    pub image_base: String,
    pub architecture: String,
    pub profile: String,
}

impl Identity {
    pub fn current() -> Result<Self> {
        // The image hash is left to the observer process: hashing a large
        // executable here would put that work on every launch's critical path.
        let executable = std::env::current_exe().context("resolve diagnostic executable")?;
        Ok(Self {
            pid: std::process::id(),
            created: super::monitor::current_creation_time()?,
            role: role().to_owned(),
            version: env!("CARGO_PKG_VERSION").to_owned(),
            executable,
            image_base: format!(
                "0x{:X}",
                unsafe { windows::Win32::System::LibraryLoader::GetModuleHandleW(None)? }.0
                    as usize
            ),
            architecture: std::env::consts::ARCH.to_owned(),
            profile: if cfg!(debug_assertions) {
                "debug"
            } else {
                "release"
            }
            .to_owned(),
        })
    }

    pub fn session(&self) -> String {
        format!("sgt-{}-{}", self.pid, self.created)
    }
}

/// SHA-256 of the executable image. A running image cannot be replaced on
/// disk, so the observer's hash identifies the binary the process runs.
pub(super) fn image_sha256(executable: &Path) -> Result<String> {
    let mut image = File::open(executable).context("open diagnostic executable")?;
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 64 * 1024];
    loop {
        let read = image.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hash.update(&buffer[..read]);
    }
    Ok(format!("{:x}", hash.finalize()))
}

pub(super) fn role() -> &'static str {
    for argument in std::env::args_os().skip(1) {
        match argument.to_str() {
            Some("--internal-result-compositor") => return "result-compositor",
            Some("--internal-status-compositor") => return "status-compositor",
            Some("--internal-realtime-compositor") => return "realtime-compositor",
            _ => {}
        }
    }
    "host"
}

pub(super) fn root() -> PathBuf {
    crate::paths::app_sgt_dir().join("crashes")
}

/// Earlier builds wrote full-memory crash dumps under
/// `<local app data>/crash-dumps`. Nothing reads them and they can hold API
/// keys or screen text, so they are removed once found.
pub(super) fn remove_legacy_dump_directory(local_app_data: &Path) -> std::io::Result<bool> {
    let directory = local_app_data.join("crash-dumps");
    match std::fs::symlink_metadata(&directory) {
        Ok(metadata) if metadata.is_dir() && !is_reparse(&metadata) => {
            std::fs::remove_dir_all(&directory)?;
            Ok(true)
        }
        Ok(_) => Ok(false),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

pub(super) fn create_session(identity: &Identity) -> Result<PathBuf> {
    let root = root();
    std::fs::create_dir_all(&root).context("create diagnostic root")?;
    let directory = root.join(identity.session());
    std::fs::create_dir(&directory).context("create diagnostic session")?;
    write_report(
        &directory.join("identity.json"),
        &serde_json::to_string_pretty(identity)?,
    )?;
    // Retention problems belong to this session's own log, never to a new
    // unowned directory that nothing would ever prune.
    if let Err(error) = prune(&root) {
        let _ = append_event(&directory, &format!("[CrashRetention] deferred: {error:#}"));
    }
    Ok(directory)
}

pub(super) fn read_identity(directory: &Path) -> Result<Identity> {
    let mut content = String::new();
    File::open(directory.join("identity.json"))?
        .take(REPORT_BYTES as u64)
        .read_to_string(&mut content)?;
    serde_json::from_str(&content).context("decode diagnostic identity")
}

pub(super) fn write_report(path: &Path, message: &str) -> Result<()> {
    let parent = path.parent().context("diagnostic path has no parent")?;
    std::fs::create_dir_all(parent)?;
    let mut end = message.len().min(REPORT_BYTES);
    while !message.is_char_boundary(end) {
        end -= 1;
    }
    let mut file = OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .open(path)
        .with_context(|| format!("open diagnostic report {}", path.display()))?;
    file.write_all(&message.as_bytes()[..end])
        .context("write diagnostic report")?;
    file.sync_all().context("sync diagnostic report")
}

/// Atomically publish a diagnostic report by writing and syncing a sibling
/// temp file and replacing the destination via `MoveFileExW`.
pub(super) fn write_report_atomic(path: &Path, message: &str) -> Result<()> {
    use windows::Win32::Storage::FileSystem::{
        MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
    };
    use windows::core::PCWSTR;

    let parent = path.parent().context("diagnostic path has no parent")?;
    let name = path
        .file_name()
        .context("diagnostic path has no file name")?
        .to_string_lossy();
    let temp = parent.join(format!(".{name}.tmp"));
    write_report(&temp, message)?;
    let from: Vec<u16> = temp.as_os_str().encode_wide().chain(Some(0)).collect();
    let to: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let moved = unsafe {
        MoveFileExW(
            PCWSTR(from.as_ptr()),
            PCWSTR(to.as_ptr()),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    };
    if let Err(error) = moved {
        let _ = std::fs::remove_file(&temp);
        return Err(error).with_context(|| format!("publish diagnostic report {}", path.display()));
    }
    Ok(())
}

pub(super) fn append_event(directory: &Path, message: &str) -> Result<()> {
    static WRITER: std::sync::Mutex<()> = std::sync::Mutex::new(());
    thread_local! {
        static WRITING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }
    struct Writing;
    impl Drop for Writing {
        fn drop(&mut self) {
            WRITING.with(|writing| writing.set(false));
        }
    }
    // Concurrent writers (several renderers exiting together) wait in turn. A
    // panic or exception that interrupts a writer on its own thread re-enters
    // here and is refused instead of waiting on a lock it already holds.
    if WRITING.with(|writing| writing.replace(true)) {
        bail!("diagnostic event writer re-entered");
    }
    let _writing = Writing;
    let _guard = WRITER
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    const LIMIT: usize = 64 * 1024;
    let path = directory.join("events.log");
    let mut content = String::new();
    match File::open(&path) {
        Ok(file) => {
            file.take(LIMIT as u64).read_to_string(&mut content)?;
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error).context("read diagnostic event log"),
    }
    let mut end = message.len().min(8 * 1024);
    while !message.is_char_boundary(end) {
        end -= 1;
    }
    let line = format!(
        "{} {}\n",
        chrono::Local::now().to_rfc3339(),
        message[..end].replace(['\r', '\n'], " | ")
    );
    if content.len() + line.len() > LIMIT {
        let start = content.len() + line.len() - LIMIT;
        let boundary = content.as_bytes()[start..]
            .iter()
            .position(|byte| *byte == b'\n')
            .map_or(content.len(), |index| start + index + 1);
        content.drain(..boundary);
    }
    content.push_str(&line);
    write_report(&path, &content)
}

pub(super) fn owned_file(name: &str) -> bool {
    matches!(
        name,
        "identity.json"
            | "events.log"
            | "exit-intent.txt"
            | "exit.txt"
            | EXIT_TEMP_FILE
            | OBSERVER_LOCK
            | "observer-error.txt"
            | "snapshot.request"
            | super::monitor::PANIC_DUMP
            | super::monitor::LATEST_PANIC_DUMP
            | "native.dmp"
            | "snapshot.txt"
    ) || (0..super::MAX_PANIC_REPORTS)
        .any(|n| name == format!("panic-{n}.txt") || name == format!("panic-{n}-stack.txt"))
}

pub(super) fn is_reparse(metadata: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    metadata.file_attributes() & 0x400 != 0
}

#[cfg(test)]
mod reset_tests {
    use super::*;

    #[test]
    fn reset_removes_finished_reports_but_keeps_live_and_unfamiliar_data() {
        let root = std::env::temp_dir().join(format!(
            "sgt-crash-reset-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let reports = root.join("SGT").join("crashes");
        std::fs::create_dir_all(&reports).unwrap();
        let write_session = |identity: &Identity, extra: &str| {
            let directory = reports.join(identity.session());
            std::fs::create_dir(&directory).unwrap();
            write_report(
                &directory.join("identity.json"),
                &serde_json::to_string(identity).unwrap(),
            )
            .unwrap();
            std::fs::write(directory.join(extra), "x").unwrap();
            directory
        };
        let mut identity = Identity::current().unwrap();
        let live = write_session(&identity, "events.log");
        identity.pid = u32::MAX;
        identity.created = 1;
        let finished = write_session(&identity, "panic-0.txt");
        identity.created = 2;
        let unfamiliar_session = write_session(&identity, "user-notes.txt");
        let other_bootstrap = reports.join("bootstrap-4294967295");
        std::fs::create_dir(&other_bootstrap).unwrap();
        std::fs::write(other_bootstrap.join("events.log"), "x").unwrap();
        let own_bootstrap = reports.join(format!("bootstrap-{}", std::process::id()));
        std::fs::create_dir(&own_bootstrap).unwrap();
        std::fs::write(own_bootstrap.join("events.log"), "x").unwrap();
        let legacy = root.join("crash-dumps");
        std::fs::create_dir_all(&legacy).unwrap();
        std::fs::write(legacy.join("old.dmp"), "dump").unwrap();

        let result = crate::crash_report::clear_for_reset(&reports, &root);
        let outcome = (
            live.join("identity.json").exists(),
            finished.exists(),
            unfamiliar_session.join("user-notes.txt").exists(),
            other_bootstrap.exists(),
            own_bootstrap.exists(),
            legacy.exists(),
        );
        std::fs::remove_dir_all(&root).unwrap();
        result.unwrap();
        assert_eq!(outcome, (true, false, true, false, true, false));
    }

    #[test]
    fn reset_without_any_reports_is_a_no_op() {
        let missing =
            std::env::temp_dir().join(format!("sgt-crash-reset-missing-{}", std::process::id()));
        assert!(!missing.exists());
        crate::crash_report::clear_for_reset(&missing.join("crashes"), &missing).unwrap();
    }
}
