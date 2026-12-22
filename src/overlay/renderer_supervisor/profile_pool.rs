//! Profile-slot occupancy and startup-failure memory for compositor renderers.
//!
//! Slots serve two distinct purposes:
//! 1. Concurrent occupancy: a replacing renderer launches into another free slot
//!    while the previous browser tree exits in the background.
//! 2. Failure memory: when a slot fails before readiness (especially with an
//!    incompatible WebView2 environment HRESULT like `0x8007139F`), the
//!    supervisor rotates past that slot and trips a bounded circuit breaker
//!    once every slot fails instead of hammering slot 0 indefinitely.

use super::PROFILE_SLOTS;
use crate::overlay::compositor_renderer::StartupFailure;
use crate::process_job::{LaunchSlot, Permit};
use anyhow::{Result, anyhow};
use std::sync::Mutex;

const MAX_CONSECUTIVE_STARTUP_FAILURES: u32 = 6;

struct PoolState {
    next_cursor: usize,
    /// `Some(software_rendering)` marks a slot excluded for that render mode
    /// after an incompatible-environment startup failure.
    excluded: [Option<bool>; PROFILE_SLOTS],
    consecutive_startup_failures: u32,
    suspended: bool,
    live_slot: Option<(u64, usize, bool)>,
    failure_recorded_for_gen: u64,
}

impl PoolState {
    const fn new() -> Self {
        Self {
            next_cursor: 0,
            excluded: [None; PROFILE_SLOTS],
            consecutive_startup_failures: 0,
            suspended: false,
            live_slot: None,
            failure_recorded_for_gen: 0,
        }
    }

    fn all_slots_excluded(&self, software_rendering: bool) -> bool {
        self.excluded
            .iter()
            .all(|entry| *entry == Some(software_rendering))
    }
}

pub(super) struct ProfilePool {
    slots: [LaunchSlot; PROFILE_SLOTS],
    state: Mutex<PoolState>,
}

impl ProfilePool {
    pub(super) const fn new() -> Self {
        Self {
            slots: [const { LaunchSlot::new() }; PROFILE_SLOTS],
            state: Mutex::new(PoolState::new()),
        }
    }

    pub(super) fn is_suspended(&self) -> bool {
        self.state
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .suspended
    }

    pub(super) fn acquire(&'static self, software_rendering: bool) -> Result<(usize, Permit)> {
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        if state.suspended {
            return Err(anyhow!(
                "renderer recovery suspended after repeated startup failures"
            ));
        }
        if state.all_slots_excluded(software_rendering) {
            state.suspended = true;
            return Err(anyhow!(
                "every renderer profile slot is incompatible with the current WebView2 environment"
            ));
        }
        let start = state.next_cursor % PROFILE_SLOTS;
        for offset in 0..PROFILE_SLOTS {
            let slot = (start + offset) % PROFILE_SLOTS;
            if state.excluded[slot] == Some(software_rendering) {
                continue;
            }
            if let Ok(permit) = self.slots[slot].acquire() {
                return Ok((slot, permit));
            }
        }
        Err(anyhow!(
            "every eligible renderer profile is still held by an exiting renderer"
        ))
    }

    pub(super) fn bind_generation(&self, generation: u64, slot: usize, software_rendering: bool) {
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        state.live_slot = Some((generation, slot, software_rendering));
    }

    /// Records a structured startup failure for `generation`. Returns `true` if
    /// the supervisor just entered the suspended circuit-breaker state.
    pub(super) fn record_startup_failure(&self, generation: u64, failure: &StartupFailure) -> bool {
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        if state.failure_recorded_for_gen == generation {
            return false;
        }
        state.failure_recorded_for_gen = generation;
        let (slot, software_rendering) = match state.live_slot {
            Some((bound, slot, sw)) if bound == generation => (slot, sw),
            _ => (failure.slot % PROFILE_SLOTS, failure.software_rendering),
        };
        state.next_cursor = (slot + 1) % PROFILE_SLOTS;
        if failure.is_profile_incompatible() {
            state.excluded[slot] = Some(software_rendering);
        }
        state.consecutive_startup_failures = state.consecutive_startup_failures.saturating_add(1);
        let was_suspended = state.suspended;
        if state.all_slots_excluded(software_rendering)
            || state.consecutive_startup_failures >= MAX_CONSECUTIVE_STARTUP_FAILURES
        {
            state.suspended = true;
        }
        !was_suspended && state.suspended
    }

    /// Records an unstructured failure during `Phase::Starting` (e.g. abrupt
    /// disconnect before emitting a structured startup failure). Returns `true`
    /// if the circuit breaker just tripped.
    pub(super) fn record_early_failure(&self, generation: u64) -> bool {
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        if state.failure_recorded_for_gen == generation {
            return false;
        }
        state.failure_recorded_for_gen = generation;
        if let Some((bound, slot, _)) = state.live_slot
            && bound == generation
        {
            state.next_cursor = (slot + 1) % PROFILE_SLOTS;
        }
        state.consecutive_startup_failures = state.consecutive_startup_failures.saturating_add(1);
        let was_suspended = state.suspended;
        if state.consecutive_startup_failures >= MAX_CONSECUTIVE_STARTUP_FAILURES {
            state.suspended = true;
        }
        !was_suspended && state.suspended
    }

    pub(super) fn mark_stable(&self, generation: u64) {
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        if state
            .live_slot
            .is_some_and(|(bound, _, _)| bound == generation)
        {
            state.excluded = [None; PROFILE_SLOTS];
            state.consecutive_startup_failures = 0;
            state.suspended = false;
        }
    }

    /// Reopens suspended recovery after a meaningful configuration, WebView2
    /// runtime version, or explicit user/caller restart transition.
    pub(super) fn reopen(&self) {
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        state.excluded = [None; PROFILE_SLOTS];
        state.consecutive_startup_failures = 0;
        state.suspended = false;
    }
}
