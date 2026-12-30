//! Per-key values computed on a background thread for downloaded-tool cards.
//!
//! A card reads the last known value immediately and a stale entry is
//! recomputed off the UI thread. Invalidating one key marks only that entry
//! stale and keeps its value on screen until the new one arrives, so removing
//! one tool never flashes every other card to "Missing" or "0 MB".

use crate::task_runtime::{self, TaskClass};
use std::collections::HashMap;
use std::hash::Hash;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

/// Shared across caches so a removed-then-recreated entry never matches the
/// generation of a computation started for its predecessor.
static NEXT_GENERATION: AtomicU64 = AtomicU64::new(1);

fn next_generation() -> u64 {
    NEXT_GENERATION.fetch_add(1, Ordering::Relaxed)
}

struct Entry<V> {
    value: V,
    updated_at: Option<Instant>,
    calculating: Option<u64>,
    generation: u64,
}

pub(super) struct KeyedCache<K, V> {
    entries: LazyLock<Mutex<HashMap<K, Entry<V>>>>,
    ttl: Duration,
    task_name: &'static str,
}

/// Runs its closure when dropped unless disarmed; releases a reservation if
/// the computation panics or its thread cannot start.
pub(super) struct OnDrop<F: FnOnce()>(pub(super) Option<F>);

impl<F: FnOnce()> Drop for OnDrop<F> {
    fn drop(&mut self) {
        if let Some(callback) = self.0.take() {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(callback));
        }
    }
}

impl<K, V> KeyedCache<K, V>
where
    K: Eq + Hash + Clone + Send + 'static,
    V: Copy + Default + PartialEq + Send + 'static,
{
    pub(super) const fn new(ttl: Duration, task_name: &'static str) -> Self {
        Self {
            entries: LazyLock::new(|| Mutex::new(HashMap::new())),
            ttl,
            task_name,
        }
    }

    /// The last known value; starts a background refresh when it is stale.
    pub(super) fn get(&'static self, key: K, compute: impl FnOnce() -> V + Send + 'static) -> V {
        let now = Instant::now();
        let (generation, last_value) = {
            let Ok(mut entries) = self.entries.lock() else {
                return V::default();
            };
            let entry = entries.entry(key.clone()).or_insert_with(|| Entry {
                value: V::default(),
                updated_at: None,
                calculating: None,
                generation: next_generation(),
            });
            let fresh = entry
                .updated_at
                .is_some_and(|updated_at| now.duration_since(updated_at) < self.ttl);
            if fresh || entry.calculating.is_some() {
                return entry.value;
            }
            entry.calculating = Some(entry.generation);
            (entry.generation, entry.value)
        };

        let guard_key = key.clone();
        let guard = OnDrop(Some(move || {
            self.finish(&guard_key, generation, None);
        }));
        task_runtime::spawn_detached(TaskClass::Io, self.task_name, move || {
            let mut guard = guard;
            let value = compute();
            guard.0.take();
            self.finish(&key, generation, Some(value));
        });
        last_value
    }

    /// Records a computed value (or releases a failed reservation) only for
    /// the probe that started it. Invalidation leaves its reservation intact.
    fn finish(&self, key: &K, generation: u64, value: Option<V>) {
        let repaint = {
            let Ok(mut entries) = self.entries.lock() else {
                return;
            };
            let Some(entry) = entries.get_mut(key) else {
                return;
            };
            if entry.calculating != Some(generation) {
                return;
            }
            entry.calculating = None;
            if entry.generation == generation {
                let changed =
                    entry.updated_at.is_none() || value.is_some_and(|next| next != entry.value);
                entry.updated_at = Some(Instant::now());
                if let Some(value) = value {
                    entry.value = value;
                }
                changed
            } else {
                // Invalidated in flight. Let the next frame start one fresh probe.
                true
            }
        };
        if repaint {
            super::utils::request_gui_repaint();
        }
    }

    /// Marks one entry stale, keeping its value until the refresh lands.
    pub(super) fn invalidate(&self, key: &K) {
        if let Ok(mut entries) = self.entries.lock()
            && let Some(entry) = entries.get_mut(key)
        {
            entry.updated_at = None;
            entry.generation = next_generation();
        }
        super::utils::request_gui_repaint();
    }

    /// Forgets every entry (after Clean All, nothing cached is still true).
    pub(super) fn clear(&self) {
        if let Ok(mut entries) = self.entries.lock() {
            entries.clear();
        }
    }

    #[cfg(test)]
    pub(super) fn forget(&self, key: &K) {
        self.entries.lock().unwrap().remove(key);
    }

    #[cfg(test)]
    pub(super) fn is_calculating(&self, key: &K) -> bool {
        self.entries
            .lock()
            .unwrap()
            .get(key)
            .is_some_and(|entry| entry.calculating.is_some())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn invalidations_coalesce_until_the_in_flight_probe_finishes() {
        static CACHE: KeyedCache<u8, u64> = KeyedCache::new(Duration::from_secs(30), "cache-test");
        let _lock = super::super::utils::CACHE_TEST_LOCK.lock().unwrap();
        let (release, gate) = mpsc::channel();
        let wait_until_idle = || {
            let deadline = Instant::now() + Duration::from_secs(3);
            while CACHE.is_calculating(&1) {
                assert!(Instant::now() < deadline);
                std::thread::yield_now();
            }
        };

        CACHE.get(1, move || {
            gate.recv_timeout(Duration::from_secs(3)).unwrap();
            7
        });
        let initial = CACHE.entries.lock().unwrap()[&1].calculating.unwrap();
        for _ in 0..24 {
            CACHE.invalidate(&1);
            assert_eq!(CACHE.get(1, || 8), 0);
            assert_eq!(CACHE.entries.lock().unwrap()[&1].calculating, Some(initial));
        }
        release.send(()).unwrap();
        wait_until_idle();
        assert_eq!(CACHE.get(1, || 9), 0);
        wait_until_idle();
        assert_eq!(CACHE.get(1, || 10), 9);
    }

    #[test]
    fn old_completion_cannot_release_a_new_entry_after_clear() {
        let cache = KeyedCache::new(Duration::ZERO, "cache-test");
        let reserve = |generation| {
            cache.entries.lock().unwrap().insert(
                1,
                Entry {
                    value: 0,
                    updated_at: None,
                    calculating: Some(generation),
                    generation,
                },
            );
        };
        let old = next_generation();
        reserve(old);
        cache.clear();
        let new = next_generation();
        reserve(new);
        cache.finish(&1, old, Some(7));
        let entries = cache.entries.lock().unwrap();
        assert_eq!(entries[&1].calculating, Some(new));
        assert_eq!(entries[&1].value, 0);
    }
}
