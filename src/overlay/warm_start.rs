//! Overlay renderers prepared before their first use.
//!
//! Starting a browser takes most of a second, which a user would otherwise
//! wait out on the first hotkey of a session. Both renderers that a hotkey can
//! need stay asleep until they have content, so keeping them warm costs memory
//! but no frames. Live Translate and Computer Control are opened deliberately
//! and still start on demand.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// How long the status renderer waits for the result renderer to finish first.
const RESULT_START_BUDGET: Duration = Duration::from_secs(10);

static REQUESTED: AtomicBool = AtomicBool::new(false);

/// Requires an installed WebView2 runtime. The browsers wait for the main
/// window's first frame, because starting beside it would delay that frame.
pub(crate) fn request() {
    REQUESTED.store(true, Ordering::Release);
}

/// Called once the main window has painted.
pub(crate) fn begin_if_requested() {
    if REQUESTED.swap(false, Ordering::AcqRel) {
        begin();
    }
}

fn begin() {
    super::result::scene_compositor::warmup();
    let started = crate::bg_thread::spawn_named("sgt-overlay-warm-start".to_string(), || {
        // One browser start at a time, so warming never competes with the
        // rest of application startup for more than one renderer's work.
        super::result::scene_compositor::wait_until_ready(RESULT_START_BUDGET);
        super::status_compositor::warmup();
    });
    if let Err(error) = started {
        crate::log_info!("[WarmStart] status renderer stays on demand: {error}");
    }
}
