//! Restart and GPU-fallback policy shared by every compositor supervisor
//! (result scenes, status overlay and realtime overlay), so a fix to backoff
//! or software-rendering fallback reaches all three.

use std::ffi::{OsStr, OsString};
use std::sync::LazyLock;
use std::time::Instant;

pub(crate) const SOFTWARE_RENDERING_ARGUMENT: &str = "--disable-gpu";
pub(crate) const BROWSER_ARGUMENTS_ENV: &str = "WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS";
/// Switches every compositor renderer launches with.
///
/// A compositor page stays hidden until it has something to show, and
/// Chromium treats a hidden page as background work: it lowers the renderer's
/// process priority and throttles its timers. Under load that stretched a
/// millisecond bootstrap into tens of seconds, so renderers opt out of
/// backgrounding. The feature list matches the default every wry-hosted app
/// WebView runs with; the environment variable replaces that default, so it
/// is restated here.
const RENDERER_ARGUMENTS: [&str; 6] = [
    super::webview_runtime::CACHE_ARGS[0],
    super::webview_runtime::CACHE_ARGS[1],
    "--disable-renderer-backgrounding",
    "--disable-background-timer-throttling",
    "--disable-backgrounding-occluded-windows",
    "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection",
];
const INITIAL_RESTART_DELAY_MS: u64 = 250;
const MAX_RESTART_DELAY_MS: u64 = 30_000;
const GPU_FAILURE_WINDOW_MS: u64 = 60_000;
const GPU_FAILURE_THRESHOLD: u32 = 3;

static MONOTONIC_EPOCH: LazyLock<Instant> = LazyLock::new(Instant::now);

/// Monotonic milliseconds for supervisor deadlines; immune to clock changes.
pub(crate) fn now_ms() -> u64 {
    MONOTONIC_EPOCH.elapsed().as_millis() as u64
}

/// Exponential restart backoff for the `failure`th consecutive failure.
pub(crate) fn restart_delay_ms(failure: u32) -> u64 {
    let shift = failure.saturating_sub(1).min(7);
    INITIAL_RESTART_DELAY_MS
        .saturating_mul(1_u64 << shift)
        .min(MAX_RESTART_DELAY_MS)
}

/// Counts a GPU process failure. Returns the new count and whether the
/// renderer must fall back to software rendering.
pub(crate) fn gpu_failure_state(previous_at: u64, previous_count: u32, now: u64) -> (u32, bool) {
    let count = if now.saturating_sub(previous_at) <= GPU_FAILURE_WINDOW_MS {
        previous_count.saturating_add(1)
    } else {
        1
    };
    (count, count >= GPU_FAILURE_THRESHOLD)
}

pub(crate) fn has_software_rendering_argument(arguments: &OsStr) -> bool {
    arguments
        .to_string_lossy()
        .split_whitespace()
        .any(|argument| argument == SOFTWARE_RENDERING_ARGUMENT)
}

/// Browser arguments for a compositor renderer: the renderer switches, then
/// any inherited arguments (so an explicit override still wins), then the
/// software-rendering switch when the GPU fallback is required. An elevated
/// process removes inherited WebView2 variables at entry, so it never forwards
/// arguments an unelevated process placed in the user environment.
pub(crate) fn renderer_browser_arguments(
    inherited: Option<OsString>,
    software_rendering: bool,
) -> OsString {
    let inherited = inherited.unwrap_or_default();
    let mut arguments = OsString::from(RENDERER_ARGUMENTS.join(" "));
    if !inherited.is_empty() {
        arguments.push(" ");
        arguments.push(&inherited);
    }
    if software_rendering && !has_software_rendering_argument(&arguments) {
        arguments.push(" ");
        arguments.push(SOFTWARE_RENDERING_ARGUMENT);
    }
    arguments
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restart_backoff_is_exponential_and_bounded() {
        assert_eq!(restart_delay_ms(0), 250);
        assert_eq!(restart_delay_ms(1), 250);
        assert_eq!(restart_delay_ms(2), 500);
        assert_eq!(restart_delay_ms(3), 1_000);
        assert_eq!(restart_delay_ms(8), 30_000);
        assert_eq!(restart_delay_ms(u32::MAX), 30_000);
    }

    #[test]
    fn repeated_gpu_failures_request_software_rendering() {
        assert_eq!(gpu_failure_state(1_000, 1, 2_000), (2, false));
        assert_eq!(gpu_failure_state(2_000, 2, 3_000), (3, true));
        assert_eq!(gpu_failure_state(1_000, 3, 70_000), (1, false));
    }

    #[test]
    fn renderers_always_opt_out_of_backgrounding() {
        let arguments = renderer_browser_arguments(None, false)
            .into_string()
            .unwrap();
        for switch in RENDERER_ARGUMENTS {
            assert!(
                arguments
                    .split_whitespace()
                    .any(|argument| argument == switch)
            );
        }
        assert!(!has_software_rendering_argument(OsStr::new(&arguments)));
    }

    #[test]
    fn inherited_arguments_follow_the_defaults_and_fallback_is_added_once() {
        let arguments = renderer_browser_arguments(Some("--foo".into()), true)
            .into_string()
            .unwrap();
        let foo = arguments.find("--foo").unwrap();
        assert!(foo > arguments.find("--disable-renderer-backgrounding").unwrap());
        assert!(arguments.ends_with(" --disable-gpu"));
        let inherited_fallback = renderer_browser_arguments(Some("--disable-gpu".into()), true);
        assert_eq!(
            inherited_fallback
                .to_string_lossy()
                .matches(SOFTWARE_RENDERING_ARGUMENT)
                .count(),
            1
        );
        assert!(!has_software_rendering_argument(OsStr::new(
            "--disable-gpu-compositing"
        )));
    }
}
