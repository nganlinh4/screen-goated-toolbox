//! Reset the app-owned WebView profile without traversing reparse points.
use std::fs::{self, File};
use std::io;
use std::path::Path;
use std::time::Duration;

use super::storage_files::{guard_ancestors, mark_for_deletion, open_entry};

const MAX_ENTRIES: usize = 250_000;
const MAX_DEPTH: usize = 128;

pub(crate) fn clear_webview_permissions() -> io::Result<()> {
    if std::env::var_os("SGT_CREATION_WEBVIEW2_DATA_DIR").is_some() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "external WebView profile cannot be reset automatically",
        ));
    }
    let path = crate::paths::app_sgt_dir().join("webview_data");
    let mut last = None;
    for delay in [0, 100, 500] {
        if delay != 0 {
            std::thread::sleep(Duration::from_millis(delay));
        }
        match clear_tree(&path) {
            Ok(()) => return Ok(()),
            Err(error) if error.kind() == io::ErrorKind::InvalidData => return Err(error),
            Err(error) => last = Some(error),
        }
    }
    Err(last.unwrap_or_else(|| io::Error::other("WebView data reset failed")))
}

fn remove_opened(path: &Path, file: File, entries: &mut usize, depth: usize) -> io::Result<()> {
    if depth > MAX_DEPTH {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "WebView reset tree exceeds safety limits",
        ));
    }
    let metadata = file.metadata()?;
    if metadata.is_dir() {
        for entry in fs::read_dir(path)? {
            let entry = entry?;
            *entries = entries
                .checked_add(1)
                .ok_or_else(|| io::Error::other("WebView reset entry count overflow"))?;
            if *entries > MAX_ENTRIES {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "WebView reset tree exceeds safety limits",
                ));
            }
            let child_path = entry.path();
            let child = open_entry(&child_path, true)?;
            remove_opened(&child_path, child, entries, depth + 1)?;
        }
    } else if !metadata.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "WebView reset tree contains an unsupported entry",
        ));
    }
    mark_for_deletion(&file)
}

pub(super) fn clear_tree(path: &Path) -> io::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "WebView reset has no parent"))?;
    let Some(_ancestors) = guard_ancestors(parent)? else {
        return Ok(());
    };
    let root = match open_entry(path, true) {
        Ok(root) => root,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    if !root.metadata()?.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "WebView reset root is not a directory",
        ));
    }
    remove_opened(path, root, &mut 0, 0)
}

#[cfg(test)]
#[path = "webview_reset_tests.rs"]
mod tests;
