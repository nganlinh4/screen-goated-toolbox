//! Explicit, one-time local data reset. The app has one runtime root. Never
//! look for older profiles or use a recursive fallback for entries in use.
use super::{storage_files, webview_reset};
use std::io;
use std::path::Path;

pub(crate) fn clear_all_app_data() -> anyhow::Result<()> {
    let root = crate::paths::app_runtime_local_data_dir();
    let Some(_guard) = storage_files::guard_ancestors(&root)? else {
        return Ok(());
    };
    let history = crate::APP
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .history
        .clone();
    // Only the library knows which media it wrote and which files changed.
    let cleared = history.clear_for_reset();
    let inputs = super::input_history::clear_all();
    clear_reset_data(&root)?;
    anyhow::ensure!(cleared && inputs, "could not finish clearing library data");
    Ok(())
}

fn clear_reset_data(root: &Path) -> anyhow::Result<()> {
    let Some(_guard) = storage_files::guard_ancestors(root)? else {
        return Ok(());
    };
    let mut failures = 0;
    let mut record = |result: anyhow::Result<()>| {
        if let Err(error) = result {
            crate::log_info!("[reset] retained local data: {error:#}");
            failures += 1;
        }
    };
    // The recorder's exported files live elsewhere. Only forget its grants.
    record(clear_output_record(root));
    for name in [
        "recordings",
        "composition-snapshots",
        "webview-selector",
        "export-debug",
        "composition-export",
        "logs",
        "fonts",
    ] {
        record(webview_reset::clear_tree(&root.join(name)).map_err(Into::into));
    }
    record(
        super::screen_record::waveform_cache::clear(&root.join("screen-record-waveforms"))
            .map(|_| ()),
    );
    record(super::screen_record::cursor_cache::clear(&root.join("cursor-anim-cache")).map(|_| ()));
    record(crate::crash_report::clear_for_reset(
        &root.join("crashes"),
        root,
    ));
    // WebView2 must be shut down first. The saved startup flag is consumed
    // only by the owning instance before it opens any profiles.
    anyhow::ensure!(
        failures == 0,
        "could not clear {failures} local data locations"
    );
    Ok(())
}

fn clear_output_record(root: &Path) -> anyhow::Result<()> {
    match storage_files::open_entry(&root.join("screen-record-outputs.json"), true) {
        Ok(file) => {
            anyhow::ensure!(file.metadata()?.is_file(), "invalid recorder output record");
            storage_files::mark_for_deletion(&file)?;
            Ok(())
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::TestTempDir;
    use std::fs;

    #[test]
    fn explicit_reset_is_scoped_to_the_current_runtime_and_keeps_other_owners() {
        let temp = TestTempDir::new("isolated-reset");
        let root = temp.join("runtime");
        let protected = [
            "runtime/config_v3.json",
            "runtime/bin/tool.exe",
            "runtime/models/weights.bin",
            "runtime/history_media/unclaimed.wav",
            "runtime/crash-dumps/unrelated.dmp",
            "runtime/crash-dumps/notes.txt",
            "runtime/webview_data/common/store",
            "runtime/pointer-gallery/pack",
            "runtime/unknown",
            "elsewhere/recordings/keep.mp4",
            "roaming/SGT/store",
            "runtime/tts_playground/clips.json",
        ];
        let selected = [
            "runtime/recordings/test.mp4",
            "runtime/fonts/font.ttf",
            "runtime/logs/log",
            "runtime/crashes/bootstrap-0/events.log",
            "runtime/crash-dumps/screen-goated-toolbox.exe.42.dmp",
            "runtime/screen-record-outputs.json",
        ];
        for path in protected.iter().chain(selected.iter()) {
            let path = temp.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, b"data").unwrap();
        }
        fs::write(
            root.join("crash-dumps/screen-goated-toolbox.exe.42.dmp"),
            crate::crash_report::test_legacy_header(),
        )
        .unwrap();
        clear_reset_data(&root).unwrap();
        for path in protected {
            assert!(temp.join(path).exists(), "{path}");
        }
        for path in selected {
            assert!(!temp.join(path).exists(), "{path}");
        }
    }

    #[test]
    fn linked_recording_directory_never_triggers_a_recursive_retry() {
        let temp = TestTempDir::new("reset-link");
        let root = temp.join("runtime");
        let exports = temp.join("exports");
        fs::create_dir(&root).unwrap();
        fs::create_dir(&exports).unwrap();
        fs::write(exports.join("keep.mp4"), b"user").unwrap();
        if std::os::windows::fs::symlink_dir(&exports, root.join("recordings")).is_ok() {
            assert!(clear_reset_data(&root).is_err());
            assert_eq!(fs::read(exports.join("keep.mp4")).unwrap(), b"user");
        }
    }
}
