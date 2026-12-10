//! Browser-control environment an elevated instance refuses to inherit.
//!
//! The elevated logon task runs with the user's environment, which any
//! unelevated process of that user can change through `HKCU\Environment`.
//! WebView2 reads `WEBVIEW2_*` variables (browser folder, extra browser
//! arguments, debugger pipes) and SGT reads `SGT_*WEBVIEW2*` overrides (debug
//! ports, profile folders). Honouring them would let a lower-integrity process
//! steer a browser inside the elevated process, so they are removed at entry.
//! Explicit test flags still set their own values afterwards: the task's fixed
//! arguments cannot carry them.

use std::ffi::{OsStr, OsString};

/// Whether `name` steers WebView2 creation in this process or its children.
fn is_browser_override(name: &OsStr) -> bool {
    let name = name.to_string_lossy().to_ascii_uppercase();
    name.starts_with("WEBVIEW2_") || (name.starts_with("SGT_") && name.contains("WEBVIEW2"))
}

fn browser_overrides(names: impl IntoIterator<Item = OsString>) -> Vec<OsString> {
    names
        .into_iter()
        .filter(|name| is_browser_override(name))
        .collect()
}

/// Runs in the root process after the restart handoff consumed its marker and
/// before any WebView, compositor or worker is created. Compositor children
/// skip it: their parent already sanitized the environment it passes them.
/// An unreadable elevation state is treated as elevated.
pub(super) fn remove_untrusted_browser_overrides() {
    if matches!(crate::gui::utils::process_is_elevated(), Ok(false)) {
        return;
    }
    let names = browser_overrides(std::env::vars_os().map(|(name, _)| name));
    for name in &names {
        // Windows environment mutation is thread-safe, and no application
        // thread has read these variables yet.
        unsafe { std::env::remove_var(name) };
    }
    if !names.is_empty() {
        crate::log_info!(
            "[Startup] Ignored {} inherited WebView2 override(s) in an elevated process",
            names.len()
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn webview2_and_sgt_browser_overrides_are_selected_case_insensitively() {
        let names = [
            "WEBVIEW2_BROWSER_EXECUTABLE_FOLDER",
            "webview2_additional_browser_arguments",
            "WEBVIEW2_USER_DATA_FOLDER",
            "WEBVIEW2_PIPE_FOR_SCRIPT_DEBUGGER",
            "SGT_CREATION_WEBVIEW2_DEBUG_PORT",
            "SGT_CREATION_WEBVIEW2_DATA_DIR",
            "SGT_RECORDER_WEBVIEW2_DEBUG_PORT",
            "sgt_screen_record_webview2_data_dir",
            "PATH",
            "SGT_RUNTIME_STATE_ROOT",
            "SGT_VERBOSE_LOGS",
            "MY_WEBVIEW2_NOTE",
            "COREWEBVIEW2",
        ]
        .map(OsString::from);
        let selected = browser_overrides(names.clone());
        assert_eq!(selected, names[..8].to_vec());
    }
}
