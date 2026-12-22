//! Tracks in-flight detached recorder worker operations (IPC handlers, HTTP
//! media uploads/imports, native exports, and provider jobs) so an editor-free
//! shutdown waits for real quiescence before authorizing process exit.

use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

static STATE: Mutex<usize> = Mutex::new(0);
static CHANGED: Condvar = Condvar::new();

/// RAII lease held across an in-flight detached worker operation.
pub(super) struct ActivityGuard {
    _private: (),
}

pub(super) fn enter() -> ActivityGuard {
    let mut active = STATE.lock().unwrap_or_else(|error| error.into_inner());
    *active = active.saturating_add(1);
    ActivityGuard { _private: () }
}

impl Drop for ActivityGuard {
    fn drop(&mut self) {
        let mut active = STATE.lock().unwrap_or_else(|error| error.into_inner());
        *active = active.saturating_sub(1);
        if *active == 0 {
            CHANGED.notify_all();
        }
    }
}

pub(super) fn is_quiescent() -> bool {
    let active = *STATE.lock().unwrap_or_else(|error| error.into_inner());
    active == 0 && !super::ipc::has_active_jobs() && !super::native_export::is_export_active()
}

/// Waits up to `timeout` for detached worker work, background IPC jobs, and
/// active native exports to drain. Never acquires the recording-receipt lock.
#[cfg(test)]
pub(super) fn wait_until_quiescent(timeout: Duration) -> Result<(), String> {
    wait_until_quiescent_or_cancelled(timeout, || false)
}

pub(super) fn wait_until_quiescent_or_cancelled(
    timeout: Duration,
    cancelled: impl Fn() -> bool,
) -> Result<(), String> {
    let deadline = Instant::now() + timeout;
    loop {
        if cancelled() {
            return Err("recorder shutdown was cancelled".to_string());
        }
        if is_quiescent() {
            return Ok(());
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err("recorder background work did not finish in time".to_string());
        }
        let guard = STATE.lock().unwrap_or_else(|error| error.into_inner());
        if *guard > 0 {
            let wait = remaining.min(Duration::from_millis(50));
            let _ = CHANGED.wait_timeout(guard, wait);
        } else {
            drop(guard);
            std::thread::sleep(remaining.min(Duration::from_millis(25)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn active_guard_blocks_quiescence_until_dropped() {
        let guard = enter();
        assert!(!is_quiescent());
        assert!(wait_until_quiescent(Duration::from_millis(40)).is_err());

        let releaser = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(30));
            drop(guard);
        });
        assert!(wait_until_quiescent(Duration::from_secs(2)).is_ok());
        releaser.join().unwrap();
    }
}
