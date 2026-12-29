//! Canonical application data directories.
//!
//! SGT is restricted to three filesystem roots on Windows (enforced by
//! `AGENTS.md` and `source_contract_tests`):
//!   1. `%LOCALAPPDATA%/screen-goated-toolbox` — ALL live app data: config,
//!      history, binaries, components, recordings, logs, crashes, WebView2 data
//!      ([`app_runtime_config_dir`], [`app_local_data_dir`],
//!      [`app_runtime_local_data_dir`], [`app_sgt_dir`])
//!   2. `<temp>/screen-goated-toolbox` — ALL short-lived runtime and unit-test
//!      scratch ([`app_temp_dir`], [`TestTempDir`])
//!   3. `%LOCALAPPDATA%/SGT-Development` — developer/build caches, checkpoints,
//!      and temporary worktrees only (never created by end-user runtime code)
//!
//! Legacy `%LOCALAPPDATA%/SGT` (older logs/WebView2 root) and
//! `%APPDATA%/screen-goated-toolbox` (older roaming config/history root) are
//! migrated non-destructively into `%LOCALAPPDATA%/screen-goated-toolbox` once
//! at startup via [`migrate_legacy_storage_roots`].

#[cfg(any(test, not(feature = "recorder-worker")))]
use std::path::Path;
use std::path::PathBuf;

pub(crate) const RUNTIME_STATE_ROOT_ENV: &str = "SGT_RUNTIME_STATE_ROOT";

pub(crate) fn runtime_state_root() -> Option<PathBuf> {
    runtime_state_root_from(std::env::var_os(RUNTIME_STATE_ROOT_ENV))
}

#[cfg(test)]
#[path = "test_storage.rs"]
mod test_storage;

#[cfg(test)]
pub(crate) fn test_scratch_dir() -> PathBuf {
    test_storage::root().join("t")
}

pub(crate) fn effective_runtime_state_root() -> Option<PathBuf> {
    #[cfg(test)]
    {
        runtime_state_root().or_else(|| Some(test_storage::root()))
    }
    #[cfg(not(test))]
    {
        runtime_state_root()
    }
}

pub(crate) fn runtime_state_root_from(raw: Option<std::ffi::OsString>) -> Option<PathBuf> {
    let raw = raw?;
    if raw.is_empty() {
        return None;
    }
    let path = PathBuf::from(raw);
    assert!(
        path.is_absolute(),
        "{RUNTIME_STATE_ROOT_ENV} must be an absolute path"
    );
    Some(path)
}

/// Live root used as a reference when testing runtime isolation.
#[cfg(test)]
pub fn app_config_dir() -> PathBuf {
    app_local_data_dir()
}

/// Mutable config/history state root for an isolated or live runtime.
/// Consolidated with [`app_runtime_local_data_dir`] so the entire desktop app
/// lives in one folder.
pub fn app_runtime_config_dir() -> PathBuf {
    app_runtime_local_data_dir()
}

/// `%LOCALAPPDATA%/screen-goated-toolbox` — caches, recordings, downloaded tools,
/// assets, export artifacts.
pub fn app_local_data_dir() -> PathBuf {
    dirs::data_local_dir()
        .expect("Windows local application data folder is unavailable")
        .join("screen-goated-toolbox")
}

/// The user's Downloads directory. Creation results are user-owned, so callers
/// must surface an unavailable OS folder instead of falling back to app data.
#[cfg(not(feature = "recorder-worker"))]
pub fn user_downloads_dir() -> Result<PathBuf, String> {
    dirs::download_dir()
        .or_else(|| dirs::home_dir().map(|home| home.join("Downloads")))
        .ok_or_else(|| "The system Downloads folder is unavailable.".to_string())
}

/// Writable local state for bootstrap/runtime support files. Installed models
/// and runtimes continue to be read through [`app_local_data_dir`].
pub fn app_runtime_local_data_dir() -> PathBuf {
    if let Some(root) = effective_runtime_state_root() {
        return root.join("local-app-data").join("screen-goated-toolbox");
    }
    app_local_data_dir()
}

/// Machine-local runtime data root (`%LOCALAPPDATA%/screen-goated-toolbox`).
/// Consolidated with [`app_runtime_local_data_dir`] after migrating legacy
/// `%LOCALAPPDATA%/SGT` into the canonical folder.
pub fn app_sgt_dir() -> PathBuf {
    app_runtime_local_data_dir()
}

#[cfg(not(feature = "recorder-worker"))]
/// One-time non-destructive migration of legacy `%LOCALAPPDATA%/SGT` and
/// `%APPDATA%/screen-goated-toolbox` contents into the single canonical root
/// `%LOCALAPPDATA%/screen-goated-toolbox`. Runs only for normal non-isolated
/// launches and never follows reparse points or overwrites newer files.
pub(crate) fn migrate_legacy_storage_roots() {
    if effective_runtime_state_root().is_some() {
        return;
    }
    let Some(local_base) = dirs::data_local_dir() else {
        return;
    };
    let canonical = local_base.join("screen-goated-toolbox");
    migrate_directory_into(&local_base.join("SGT"), &canonical);
    if let Some(roaming_base) = dirs::config_dir() {
        let legacy_roaming = roaming_base.join("screen-goated-toolbox");
        if legacy_roaming != canonical {
            migrate_directory_into(&legacy_roaming, &canonical);
        }
    }
}

#[cfg(not(feature = "recorder-worker"))]
fn migrate_directory_into(legacy: &Path, canonical: &Path) {
    use crate::overlay::storage_files::{guard_ancestors, mark_for_deletion, open_entry};

    fn merge(source: &Path, destination: &Path, directory: std::fs::File) {
        let Ok(entries) = std::fs::read_dir(source) else {
            return;
        };
        for entry in entries.flatten() {
            let src = entry.path();
            let dst = destination.join(entry.file_name());
            let Ok(file) = open_entry(&src, true) else {
                continue;
            };
            let Ok(meta) = file.metadata() else { continue };
            if meta.is_dir() {
                if let Err(error) = std::fs::create_dir(&dst)
                    && error.kind() != std::io::ErrorKind::AlreadyExists
                {
                    continue;
                }
                let Ok(guard) = open_entry(&dst, false) else {
                    continue;
                };
                if guard.metadata().is_ok_and(|metadata| metadata.is_dir()) {
                    merge(&src, &dst, file);
                }
            } else if meta.is_file()
                && let Ok(name) = crate::verbatim_path::wide_for_file_api(&dst)
            {
                // The kernel checks for a conflict and moves this exact open
                // file as one operation. Keep conflicts and busy files in place.
                let _ = crate::verified_scratch::rename_file_by_handle(&file, &name, false);
            }
        }
        // Windows refuses to remove a directory with any remaining entries.
        let _ = mark_for_deletion(&directory);
    }

    let Some(parent) = legacy.parent() else {
        return;
    };
    let Ok(Some(_ancestors)) = guard_ancestors(parent) else {
        return;
    };
    let Ok(source) = open_entry(legacy, true) else {
        return;
    };
    if !source.metadata().is_ok_and(|metadata| metadata.is_dir()) {
        return;
    }
    let Ok(_destinations) = crate::component_registry::ensure_storage_directory(canonical) else {
        return;
    };
    merge(legacy, canonical, source);
}

fn system_temp_root() -> PathBuf {
    let base = std::env::temp_dir();
    // A helper may inherit the scoped TEMP of its parent process.
    if base
        .file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case("screen-goated-toolbox"))
    {
        base
    } else {
        base.join("screen-goated-toolbox")
    }
}

/// Short-lived sidecar artifacts are scoped to the app even outside test runs.
pub fn app_temp_dir() -> PathBuf {
    if let Some(root) = runtime_state_root() {
        return root.join("temp").join("screen-goated-toolbox");
    }
    #[cfg(test)]
    {
        // Keep the simulated OS temp and application child distinct.
        test_scratch_dir().join("screen-goated-toolbox")
    }
    #[cfg(not(test))]
    {
        system_temp_root()
    }
}

#[cfg(test)]
/// RAII scratch directory rooted under `<temp>/screen-goated-toolbox/unit-tests/`.
/// Always cleans up on drop (including unwinds) so tests never scatter loose
/// folders directly in `%TEMP%`.
pub(crate) struct TestTempDir(PathBuf);

#[cfg(test)]
impl TestTempDir {
    pub(crate) fn new(label: &str) -> Self {
        assert!(
            !label.is_empty()
                && label
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
        );
        let mut random = [0u8; 8];
        getrandom::fill(&mut random).expect("test directory identity");
        let dir = test_scratch_dir().join(format!("{label}-{:016x}", u64::from_ne_bytes(random)));
        std::fs::create_dir(&dir).expect("create private test directory");
        Self(dir)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }
}

#[cfg(test)]
impl std::ops::Deref for TestTempDir {
    type Target = Path;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

#[cfg(test)]
impl AsRef<Path> for TestTempDir {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

#[cfg(test)]
impl Drop for TestTempDir {
    fn drop(&mut self) {
        let parent = test_scratch_dir();
        if self.0.parent() == Some(&parent)
            && let Ok(Some(_guards)) = crate::overlay::storage_files::guard_ancestors(&parent)
            && let (Ok(actual), Ok(base)) = (self.0.canonicalize(), parent.canonicalize())
            && actual.parent() == Some(&base)
        {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

#[cfg(not(feature = "recorder-worker"))]
/// Temporary directory passed to child processes, including normal launches.
pub fn child_process_temp_dir() -> std::io::Result<PathBuf> {
    let path = app_temp_dir();
    std::fs::create_dir_all(&path)?;
    Ok(path)
}

#[cfg(not(feature = "recorder-worker"))]
pub(crate) trait ChildEnvironment {
    fn set_environment(&mut self, name: &std::ffi::OsStr, value: &std::ffi::OsStr);
    fn remove_environment(&mut self, name: &std::ffi::OsStr);
}

#[cfg(not(feature = "recorder-worker"))]
impl ChildEnvironment for std::process::Command {
    fn set_environment(&mut self, name: &std::ffi::OsStr, value: &std::ffi::OsStr) {
        self.env(name, value);
    }
    fn remove_environment(&mut self, name: &std::ffi::OsStr) {
        self.env_remove(name);
    }
}

#[cfg(not(feature = "recorder-worker"))]
impl ChildEnvironment for crate::process_job::HelperCommand {
    fn set_environment(&mut self, name: &std::ffi::OsStr, value: &std::ffi::OsStr) {
        self.env(name, value);
    }
    fn remove_environment(&mut self, name: &std::ffi::OsStr) {
        self.env_remove(name);
    }
}

#[cfg(not(feature = "recorder-worker"))]
pub(crate) fn configure_isolated_child_environment(
    command: &mut impl ChildEnvironment,
) -> std::io::Result<()> {
    let path = child_process_temp_dir()?;
    command.set_environment(std::ffi::OsStr::new("TEMP"), path.as_os_str());
    command.set_environment(std::ffi::OsStr::new("TMP"), path.as_os_str());
    if runtime_state_root().is_some() {
        for (name, _) in std::env::vars_os() {
            if is_credential_environment_name(&name) {
                command.remove_environment(&name);
            }
        }
    }
    Ok(())
}

fn is_credential_environment_name(name: &std::ffi::OsStr) -> bool {
    let value = name.to_string_lossy().to_ascii_uppercase();
    let parts: Vec<_> = value.split('_').collect();
    value.ends_with("KEY")
        || value.ends_with("TOKEN")
        || value.contains("SECRET")
        || value.contains("PASSWORD")
        || parts.iter().any(|part| {
            matches!(
                *part,
                "TOKEN"
                    | "SECRET"
                    | "PASSWORD"
                    | "CREDENTIAL"
                    | "CREDENTIALS"
                    | "KEY"
                    | "AUTH"
                    | "BEARER"
            )
        })
        || parts
            .windows(2)
            .any(|pair| pair == ["API", "KEY"] || pair == ["ACCESS", "KEY"])
}

/// Called at process entry, before app threads and children are started.
pub(crate) fn isolate_inherited_credentials(preserved_names: &[&str]) {
    if runtime_state_root().is_some() {
        for (name, _) in std::env::vars_os() {
            if is_credential_environment_name(&name)
                && !preserved_names
                    .iter()
                    .any(|allowed| name.eq_ignore_ascii_case(allowed))
            {
                // On Windows environment mutation is thread-safe. Run this at
                // entry as well so no application code can observe inherited keys.
                unsafe { std::env::remove_var(name) };
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{RUNTIME_STATE_ROOT_ENV, is_credential_environment_name, runtime_state_root_from};
    use std::ffi::OsString;

    #[test]
    fn runtime_state_override_is_optional() {
        assert!(runtime_state_root_from(None).is_none());
        assert!(runtime_state_root_from(Some(OsString::new())).is_none());
        assert_eq!(
            runtime_state_root_from(Some(OsString::from(r"C:\isolated-run"))),
            Some(r"C:\isolated-run".into())
        );
    }

    #[test]
    #[should_panic(expected = "SGT_RUNTIME_STATE_ROOT must be an absolute path")]
    fn runtime_state_override_rejects_relative_paths() {
        let _ = runtime_state_root_from(Some(OsString::from("relative")));
    }

    #[test]
    fn unit_tests_default_to_isolated_runtime_directories() {
        let local = super::app_runtime_local_data_dir();
        let config = super::app_runtime_config_dir();
        let sgt = super::app_sgt_dir();
        assert_ne!(local, super::app_local_data_dir());
        assert_ne!(config, super::app_config_dir());
        assert_eq!(config, local);
        assert_eq!(sgt, local);
    }

    #[test]
    fn test_temp_dir_cleans_up_on_drop() {
        let dir_path = {
            let dir = super::TestTempDir::new("raii-drop-check");
            assert!(dir.path().starts_with(super::test_scratch_dir()));
            std::fs::write(dir.join("probe.txt"), b"ok").unwrap();
            dir.path().to_path_buf()
        };
        assert!(!dir_path.exists());
    }

    #[cfg(not(feature = "recorder-worker"))]
    #[test]
    fn legacy_local_sgt_migration_merges_without_overwriting() {
        let root = super::TestTempDir::new("legacy-sgt-migration");
        let legacy = root.join("SGT");
        let canonical = root.join("screen-goated-toolbox");
        std::fs::create_dir_all(legacy.join("logs")).unwrap();
        std::fs::write(legacy.join("logs").join("old.log"), b"old").unwrap();
        std::fs::write(legacy.join("cc_orb_pos.json"), b"{}").unwrap();
        std::fs::create_dir_all(canonical.join("logs")).unwrap();
        std::fs::write(canonical.join("logs").join("session.log"), b"new").unwrap();

        super::migrate_directory_into(&legacy, &canonical);

        assert!(!legacy.exists());
        assert_eq!(
            std::fs::read(canonical.join("logs").join("session.log")).unwrap(),
            b"new"
        );
        assert_eq!(
            std::fs::read(canonical.join("logs").join("old.log")).unwrap(),
            b"old"
        );
        assert_eq!(
            std::fs::read(canonical.join("cc_orb_pos.json")).unwrap(),
            b"{}"
        );
        assert!(root.path().starts_with(super::test_scratch_dir()));
    }

    #[test]
    #[should_panic]
    fn scratch_label_cannot_supply_a_parent_path() {
        let _ = super::TestTempDir::new("../outside");
    }

    #[cfg(not(feature = "recorder-worker"))]
    #[test]
    fn migration_keeps_collisions_and_never_follows_directory_redirects() {
        let root = super::TestTempDir::new("migration-guard");
        let legacy = root.join("old");
        let canonical = root.join("live");
        let outside = root.join("outside");
        std::fs::create_dir_all(legacy.join("data")).unwrap();
        std::fs::create_dir(&canonical).unwrap();
        std::fs::create_dir(&outside).unwrap();
        std::fs::write(legacy.join("config"), b"previous").unwrap();
        std::fs::write(canonical.join("config"), b"current").unwrap();
        std::fs::write(legacy.join("data/kept"), b"kept").unwrap();
        std::fs::write(outside.join("private"), b"private").unwrap();
        for link in [canonical.join("data"), legacy.join("linked")] {
            let shell = crate::system_command::system_executable("cmd.exe").unwrap();
            assert!(
                crate::system_command::background_command(shell)
                    .args(["/d", "/c", "mklink", "/J"])
                    .args([&link, &outside])
                    .stdout(std::process::Stdio::null())
                    .status()
                    .unwrap()
                    .success()
            );
        }
        super::migrate_directory_into(&legacy, &canonical);
        assert_eq!(std::fs::read(legacy.join("config")).unwrap(), b"previous");
        assert_eq!(std::fs::read(canonical.join("config")).unwrap(), b"current");
        assert!(legacy.join("data/kept").exists());
        assert!(!outside.join("kept").exists());
        assert!(outside.join("private").exists());
        assert!(!canonical.join("linked").exists());
        std::fs::remove_dir(canonical.join("data")).unwrap();
        std::fs::remove_dir(legacy.join("linked")).unwrap();
    }

    #[test]
    fn runtime_state_override_name_is_stable() {
        assert_eq!(RUNTIME_STATE_ROOT_ENV, "SGT_RUNTIME_STATE_ROOT");
    }

    #[test]
    fn credential_names_cover_custom_providers_without_removing_system_paths() {
        for name in [
            "CUSTOM_PROVIDER_KEY",
            "PLUGIN_AUTH_TOKEN",
            "PLUGINSECRET",
            "EXAMPLE_PASSWORD",
            "CUSTOM_API_KEY_7",
        ] {
            assert!(is_credential_environment_name(name.as_ref()), "{name}");
        }
        for name in ["PATH", "SystemRoot", "TEMP", "SGT_RUNTIME_STATE_ROOT"] {
            assert!(!is_credential_environment_name(name.as_ref()), "{name}");
        }
    }

    #[test]
    fn isolation_is_the_first_application_action_in_both_entry_points() {
        for source in [
            include_str!("main.rs"),
            include_str!("../native/recorder_worker/src/main.rs"),
        ] {
            let main = source.split_once("fn main()").unwrap().1;
            let body = main.split_once('{').unwrap().1.trim_start();
            assert!(body.starts_with("paths::isolate_inherited_credentials("));
        }
    }
}
