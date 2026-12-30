//! Process-local progress for independently owned installs.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, LazyLock, Mutex};

type Repaint = fn();
static REGISTRY: LazyLock<Arc<Registry>> = LazyLock::new(|| Arc::new(Registry::default()));

#[derive(Default)]
struct Registry {
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    next: u64,
    changed: u64,
    repaint: Option<Repaint>,
    entries: HashMap<Arc<str>, BTreeMap<u64, Entry>>,
}

#[derive(Default)]
struct Entry {
    measured: Option<(u64, f32)>,
}

pub(crate) struct Guard {
    registry: Arc<Registry>,
    key: Arc<str>,
    generation: u64,
}

pub(crate) fn begin(key: &'static str) -> Guard {
    REGISTRY
        .start(key.into(), false)
        .expect("unconditional start")
}

pub(crate) fn try_begin(key: &'static str) -> Option<Guard> {
    REGISTRY.start(key.into(), true)
}

pub(crate) fn snapshot(key: &str) -> Option<f32> {
    REGISTRY.snapshot(key)
}

pub(crate) fn begin_external(key: &str) -> Guard {
    REGISTRY
        .start(key.into(), false)
        .expect("unconditional start")
}

/// Arm one wake before the visible panel reads its snapshots. The next frame
/// reads the latest value even if more progress arrived while it was queued.
pub(crate) fn set_repaint_callback(callback: Option<Repaint>) {
    REGISTRY
        .state
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .repaint = callback;
}

fn repaint(callback: Option<Repaint>) {
    if let Some(callback) = callback {
        // Installers may hold other locks. Keep egui off their call stack.
        crate::task_runtime::spawn_detached(
            crate::task_runtime::TaskClass::Interactive,
            "install-progress-repaint",
            callback,
        );
    }
}

impl Registry {
    fn start(self: &Arc<Self>, key: Arc<str>, exclusive: bool) -> Option<Guard> {
        let (generation, wake) = {
            let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            if exclusive && state.entries.contains_key(key.as_ref()) {
                return None;
            }
            state.next = state
                .next
                .checked_add(1)
                .expect("install generation exhausted");
            let generation = state.next;
            state
                .entries
                .entry(key.clone())
                .or_default()
                .insert(generation, Entry::default());
            (generation, state.repaint.take())
        };
        repaint(wake);
        Some(Guard {
            registry: self.clone(),
            key,
            generation,
        })
    }

    fn snapshot(&self, key: &str) -> Option<f32> {
        let state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        state.entries.get(key).map(|entries| {
            entries
                .values()
                .filter_map(|entry| entry.measured)
                .max_by_key(|(changed, _)| *changed)
                .map_or(-1.0, |(_, percent)| percent)
        })
    }

    fn report(&self, key: &str, generation: u64, percent: f32) {
        if !percent.is_finite() {
            return;
        }
        let wake = {
            let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            let State {
                entries, changed, ..
            } = &mut *state;
            let Some(entry) = entries
                .get_mut(key)
                .and_then(|owners| owners.get_mut(&generation))
            else {
                return;
            };
            let percent = percent.clamp(0.0, 100.0);
            if entry.measured == Some((*changed, percent)) {
                return;
            }
            *changed = changed
                .checked_add(1)
                .expect("install progress sequence exhausted");
            entry.measured = Some((*changed, percent));
            state.repaint.take()
        };
        repaint(wake);
    }

    fn finish(&self, key: &str, generation: u64) {
        let wake = {
            let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            let Some(entries) = state.entries.get_mut(key) else {
                return;
            };
            if entries.remove(&generation).is_none() {
                return;
            }
            if entries.is_empty() {
                state.entries.remove(key);
            }
            state.repaint.take()
        };
        repaint(wake);
    }
}

impl Guard {
    pub(crate) fn report(&self, percent: f32) {
        self.registry.report(&self.key, self.generation, percent);
    }

    pub(crate) fn clear_measurement(&self) {
        let wake = {
            let mut state = self
                .registry
                .state
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            if state
                .entries
                .get_mut(self.key.as_ref())
                .and_then(|entries| entries.get_mut(&self.generation))
                .and_then(|entry| entry.measured.take())
                .is_none()
            {
                return;
            }
            state.repaint.take()
        };
        repaint(wake);
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        self.registry.finish(&self.key, self.generation);
    }
}

#[cfg(test)]
mod tests;
