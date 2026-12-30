use crate::task_runtime::{self, TaskClass};
use eframe::egui;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const RETRY_DELAY: Duration = Duration::from_secs(2);

struct State<T> {
    generation: u64,
    running: bool,
    value: Option<T>,
    expires: Instant,
}

/// One in-flight probe per cache, including after invalidation. A stalled probe
/// therefore cannot create an unbounded number of replacement threads.
pub(super) struct StatusCache<T> {
    state: Mutex<State<T>>,
}

impl<T: PartialEq + Clone + Send + 'static> StatusCache<T> {
    pub(super) fn new() -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(State {
                generation: 0,
                running: false,
                value: None,
                expires: Instant::now(),
            }),
        })
    }

    pub(super) fn invalidate(&self) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.generation = state.generation.wrapping_add(1);
        state.value = None;
        state.expires = Instant::now();
    }

    pub(super) fn watch(
        self: &Arc<Self>,
        ctx: &egui::Context,
        ttl: Duration,
        probe: impl FnOnce() -> T + Send + 'static,
    ) -> Option<T> {
        let (value, delay) = self.poll(ttl, probe, || {
            let wake = ctx.clone();
            move || wake.request_repaint()
        });
        // egui wakes one predicted frame early. Wait for the actual deadline
        // so a fresh card doesn't request more frames in that final interval.
        let frame = ctx.input(|i| Duration::try_from_secs_f32(i.predicted_dt).unwrap_or_default());
        ctx.request_repaint_after(delay.saturating_add(frame));
        value
    }

    #[cfg(test)]
    pub(super) fn get(
        self: &Arc<Self>,
        ttl: Duration,
        probe: impl FnOnce() -> T + Send + 'static,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Option<T> {
        self.poll(ttl, probe, || wake).0
    }

    fn poll<W: Fn() + Send + 'static>(
        self: &Arc<Self>,
        ttl: Duration,
        probe: impl FnOnce() -> T + Send + 'static,
        wake: impl FnOnce() -> W,
    ) -> (Option<T>, Duration) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        // Expiry calls for a refresh. Only a real invalidation or a failed
        // probe should take the last completed status off screen.
        let current = state.value.clone();
        if state.running {
            return (current, ttl);
        }
        let now = Instant::now();
        if now < state.expires {
            return (current, state.expires.duration_since(now).min(ttl));
        }
        state.running = true;
        // Anchor expiry to this poll, including when an identical result
        // produces no completion repaint.
        state.expires = now + ttl;
        let generation = state.generation;
        drop(state);
        let guard = ProbeGuard {
            cache: self.clone(),
            generation,
            wake: wake(),
            result: None,
        };
        task_runtime::spawn_detached(TaskClass::Io, "tool-status", move || {
            let mut guard = guard;
            guard.result = Some((ttl, probe()));
        });
        (current, ttl)
    }
}

struct ProbeGuard<T: PartialEq, W: Fn()> {
    cache: Arc<StatusCache<T>>,
    generation: u64,
    wake: W,
    result: Option<(Duration, T)>,
}

impl<T: PartialEq, W: Fn()> Drop for ProbeGuard<T, W> {
    fn drop(&mut self) {
        let mut state = self.cache.state.lock().unwrap_or_else(|e| e.into_inner());
        state.running = false;
        if state.generation == self.generation {
            if let Some((ttl, result)) = self.result.take() {
                let now = Instant::now();
                if state.expires <= now {
                    state.expires = now + ttl;
                }
                if state.value.as_ref() == Some(&result) {
                    return;
                }
                state.value = Some(result);
            } else {
                state.value = None;
                state.expires = Instant::now() + RETRY_DELAY;
            }
        }
        drop(state);
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(&self.wake));
    }
}

#[cfg(test)]
#[path = "status_cache_tests.rs"]
mod tests;
