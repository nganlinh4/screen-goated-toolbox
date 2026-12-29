//! Computer Control keeps no conversations and needs no browser extension.
//! Versions up to 5.7 did both, and this deletes what they left.

use std::path::{Path, PathBuf};

use crate::component_registry::is_reparse_point;
use crate::overlay::auto_copy_badge::{NotificationType, show_detailed_notification};

/// The app's own folders those versions wrote to.
struct Folders {
    config: PathBuf,
    local: PathBuf,
    sgt: PathBuf,
    temp: PathBuf,
}

impl Folders {
    fn of_this_app() -> Self {
        Self {
            config: crate::paths::app_runtime_config_dir(),
            local: crate::paths::app_runtime_local_data_dir(),
            sgt: crate::paths::app_sgt_dir(),
            temp: crate::paths::app_temp_dir(),
        }
    }

    /// Transcripts, screen pictures and traces, then the pairing keys and
    /// preferences of the browser extension.
    fn saved_by_earlier_versions(&self) -> Vec<PathBuf> {
        let mut saved = vec![
            self.config.join("cc_memory"),
            self.config.join("cc_mcp_registry.json"),
            self.local.join("cc-trace"),
            self.local.join("computer-control-api.json"),
            self.sgt.join("logs").join("cc-events.jsonl"),
            self.temp.join("cc-artifacts"),
            self.config.join("cc_browser_prefs.json"),
            self.config.join("cc_browser_secret.txt"),
            self.config.join("cc_browser_bootstrap.txt"),
            self.config.join("cc_browser_bootstrap_v8.txt"),
        ];
        saved.extend(unfinished_pairing_keys(&self.config));
        saved
    }

    /// Written only when the user set the extension up.
    fn browser_extension(&self) -> PathBuf {
        self.config.join("cc_browser_ext")
    }
}

/// A crash could leave a key in `.sgt-pairing-<32 hex digits>.tmp`.
fn unfinished_pairing_keys(config: &Path) -> Vec<PathBuf> {
    let is_key = |name: &str| {
        name.strip_prefix(".sgt-pairing-")
            .and_then(|rest| rest.strip_suffix(".tmp"))
            .is_some_and(|id| id.len() == 32 && id.bytes().all(|byte| byte.is_ascii_hexdigit()))
    };
    std::fs::read_dir(config)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.file_name().to_str().is_some_and(is_key))
        .map(|entry| entry.path())
        .collect()
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Cleanup {
    removed: usize,
    kept: usize,
    extension_removed: bool,
}

impl Cleanup {
    /// Whether `path` was there and is gone now.
    fn remove(&mut self, path: &Path) -> bool {
        match remove(path) {
            Ok(false) => false,
            Ok(true) => {
                self.removed += 1;
                true
            }
            Err(_) => {
                self.kept += 1;
                false
            }
        }
    }
}

/// `Ok(false)` when there is nothing at `path`. A link is left alone: what it
/// points to is not in the app's own folder.
fn remove(path: &Path) -> std::io::Result<bool> {
    let metadata = match std::fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error),
    };
    if is_reparse_point(&metadata) {
        return Err(std::io::ErrorKind::Unsupported.into());
    }
    match metadata.is_dir() {
        true => std::fs::remove_dir_all(path)?,
        false => std::fs::remove_file(path)?,
    }
    Ok(true)
}

fn clean(folders: &Folders) -> Cleanup {
    let mut cleanup = Cleanup::default();
    for path in folders.saved_by_earlier_versions() {
        cleanup.remove(&path);
    }
    cleanup.extension_removed = cleanup.remove(&folders.browser_extension());
    cleanup
}

/// Runs in the background at every start and as part of "Clear all history".
/// Once everything is gone, it finds nothing to do.
pub(crate) fn clear_retained_history() {
    std::thread::spawn(|| {
        let cleanup = clean(&Folders::of_this_app());
        if cleanup.removed + cleanup.kept > 0 {
            crate::log_info!(
                "[Control] data of earlier versions: removed={} kept={}",
                cleanup.removed,
                cleanup.kept
            );
        }
        if cleanup.extension_removed {
            // The browser still lists it; only the user can remove it there.
            let (title, hint) = super::notice::words().browser_extension_unused;
            show_detailed_notification(title, hint, NotificationType::Info);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAVED: [&str; 12] = [
        "config/cc_memory/1/transcript.json",
        "config/cc_mcp_registry.json",
        "config/cc_browser_prefs.json",
        "config/cc_browser_secret.txt",
        "config/cc_browser_bootstrap.txt",
        "config/cc_browser_bootstrap_v8.txt",
        "config/.sgt-pairing-0123456789abcdef0123456789abcdef.tmp",
        "config/cc_browser_ext/manifest.json",
        "local/cc-trace/cc-1/turn.json",
        "local/computer-control-api.json",
        "sgt/logs/cc-events.jsonl",
        "temp/cc-artifacts/picture.png",
    ];
    const IN_USE: [&str; 6] = [
        "config/config_v3.json",
        "config/.sgt-pairing-notes.tmp",
        "config/history_media/1.png",
        "local/components/other/receipt.json",
        "sgt/cc_orb_pos.json",
        "sgt/logs/control-captures/1/trace.jsonl",
    ];

    struct TestRoot(PathBuf);

    impl TestRoot {
        fn new(label: &str) -> Self {
            let name = format!("control-leftovers-{label}-{}", std::process::id());
            let root = crate::paths::test_scratch_dir().join(name);
            let _ = std::fs::remove_dir_all(&root);
            Self(root)
        }

        fn folders(&self) -> Folders {
            Folders {
                config: self.0.join("config"),
                local: self.0.join("local"),
                sgt: self.0.join("sgt"),
                temp: self.0.join("temp"),
            }
        }

        fn write(&self, file: &str) {
            let path = self.0.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "content").unwrap();
        }

        fn has(&self, file: &str) -> bool {
            self.0.join(file).exists()
        }
    }

    impl Drop for TestRoot {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn link_folder(link: &Path, target: &Path) {
        let shell = crate::system_command::system_executable("cmd.exe").unwrap();
        let linked = crate::system_command::background_command(shell)
            .args(["/d", "/c", "mklink", "/J"])
            .args([link, target])
            .stdout(std::process::Stdio::null())
            .status()
            .unwrap();
        assert!(linked.success());
    }

    #[test]
    fn only_what_earlier_versions_left_is_deleted_and_only_once() {
        let root = TestRoot::new("deleted");
        for file in SAVED.iter().chain(&IN_USE) {
            root.write(file);
        }
        let first = clean(&root.folders());
        let expected = Cleanup {
            removed: SAVED.len(),
            kept: 0,
            extension_removed: true,
        };
        assert_eq!(first, expected);
        for file in SAVED {
            assert!(!root.has(file), "{file}");
        }
        for file in IN_USE {
            assert!(root.has(file), "{file}");
        }
        assert_eq!(clean(&root.folders()), Cleanup::default());
    }

    #[test]
    fn a_folder_that_links_elsewhere_is_left_alone() {
        let root = TestRoot::new("linked");
        root.write("elsewhere/file.txt");
        root.write("config/config_v3.json");
        let link = root.0.join("config").join("cc_memory");
        link_folder(&link, &root.0.join("elsewhere"));
        let cleanup = clean(&root.folders());
        assert_eq!((cleanup.removed, cleanup.kept), (0, 1));
        assert!(root.has("elsewhere/file.txt"));
        std::fs::remove_dir(link).unwrap();
    }
}
