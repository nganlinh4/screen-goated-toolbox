//! Serialize window open/close transitions and preserve proof of a verified
//! safe editor close so later host shutdown does not deadlock after the editor
//! has already saved and closed cleanly.

use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct CloseAttempt {
    pub(super) hwnd: isize,
    pub(super) id: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum WindowLifecycle {
    NeverOpened,
    Opening(u64),
    Open(u64),
    Closing {
        generation: u64,
        attempt: CloseAttempt,
    },
    ClosedAfterSave(u64),
    UnexpectedlyClosed(u64),
}

struct CloseShow {
    lifecycle: WindowLifecycle,
    next_generation: u64,
    closing: Option<CloseAttempt>,
    pending_show: bool,
    shutdown_owner: Option<u64>,
    committed_close: bool,
}

static STATE: Mutex<CloseShow> = Mutex::new(CloseShow {
    lifecycle: WindowLifecycle::NeverOpened,
    next_generation: 1,
    closing: None,
    pending_show: false,
    shutdown_owner: None,
    committed_close: false,
});
static NEXT_ATTEMPT: AtomicUsize = AtomicUsize::new(1);

impl CloseShow {
    fn allocate_generation(&mut self) -> u64 {
        let generation = self.next_generation;
        self.next_generation = self.next_generation.saturating_add(1).max(1);
        generation
    }

    fn active_or_new_generation(&mut self) -> u64 {
        match self.lifecycle {
            WindowLifecycle::Opening(generation)
            | WindowLifecycle::Open(generation)
            | WindowLifecycle::Closing { generation, .. } => generation,
            WindowLifecycle::NeverOpened
            | WindowLifecycle::ClosedAfterSave(_)
            | WindowLifecycle::UnexpectedlyClosed(_) => self.allocate_generation(),
        }
    }
}

/// Invalidates any prior `ClosedAfterSave` proof and returns the generation of
/// the editor window being opened.
pub(super) fn begin_opening() -> u64 {
    let mut state = STATE.lock().unwrap_or_else(|error| error.into_inner());
    match state.lifecycle {
        WindowLifecycle::Opening(generation) => generation,
        _ => {
            let generation = state.allocate_generation();
            state.lifecycle = WindowLifecycle::Opening(generation);
            state.committed_close = false;
            generation
        }
    }
}

pub(super) fn mark_open(generation: u64) {
    let mut state = STATE.lock().unwrap_or_else(|error| error.into_inner());
    if state.lifecycle == WindowLifecycle::Opening(generation) {
        state.lifecycle = WindowLifecycle::Open(generation);
    }
}

pub(super) fn mark_open_failed(generation: u64) {
    let mut state = STATE.lock().unwrap_or_else(|error| error.into_inner());
    if state.lifecycle == WindowLifecycle::Opening(generation) {
        state.lifecycle = WindowLifecycle::UnexpectedlyClosed(generation);
        state.closing = None;
        state.committed_close = false;
        state.shutdown_owner = None;
    }
}

pub(super) fn begin_close(hwnd: isize) -> Option<CloseAttempt> {
    let mut state = STATE.lock().unwrap_or_else(|error| error.into_inner());
    if state.closing.is_some() {
        return None;
    }
    let id = loop {
        let id = NEXT_ATTEMPT.fetch_add(1, Ordering::Relaxed);
        if id != 0 {
            break id;
        }
    };
    let generation = state.active_or_new_generation();
    let attempt = CloseAttempt { hwnd, id };
    state.closing = Some(attempt);
    state.committed_close = false;
    state.lifecycle = WindowLifecycle::Closing {
        generation,
        attempt,
    };
    Some(attempt)
}

/// Post while holding the state lock so an accepted close cannot overtake the post.
pub(super) fn show_or_defer(post: impl FnOnce()) {
    let mut state = STATE.lock().unwrap_or_else(|error| error.into_inner());
    if state.closing.is_some() {
        state.pending_show = true;
    } else {
        post();
    }
}

pub(super) fn defer_show_if_closing() -> bool {
    let mut state = STATE.lock().unwrap_or_else(|error| error.into_inner());
    if state.closing.is_none() {
        return false;
    }
    state.pending_show = true;
    true
}

pub(super) fn is_closing() -> bool {
    STATE
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .closing
        .is_some()
}

pub(super) fn mark_prepared(attempt: CloseAttempt, owner: u64) -> bool {
    let mut state = STATE.lock().unwrap_or_else(|error| error.into_inner());
    if state.closing != Some(attempt) {
        return false;
    }
    state.shutdown_owner = Some(owner);
    true
}

/// Records that `attempt` passed `shutdown::commit_prepared_owner` right before
/// `DestroyWindow` runs.
pub(super) fn mark_committed(attempt: CloseAttempt) -> bool {
    let mut state = STATE.lock().unwrap_or_else(|error| error.into_inner());
    if state.closing != Some(attempt) || state.shutdown_owner.is_none() {
        return false;
    }
    state.committed_close = true;
    true
}

pub(super) fn clear_committed(attempt: CloseAttempt) {
    let mut state = STATE.lock().unwrap_or_else(|error| error.into_inner());
    if state.closing == Some(attempt) {
        state.committed_close = false;
    }
}

/// Completes a failed or cancelled close attempt without recording
/// `ClosedAfterSave`. A stale window must not release a newer window's close.
pub(super) fn finish_close(attempt: CloseAttempt) -> Option<(bool, Option<u64>)> {
    let mut state = STATE.lock().unwrap_or_else(|error| error.into_inner());
    if state.closing != Some(attempt) {
        return None;
    }
    let generation = match state.lifecycle {
        WindowLifecycle::Closing { generation, .. } => generation,
        _ => state.active_or_new_generation(),
    };
    state.closing = None;
    state.committed_close = false;
    state.lifecycle = WindowLifecycle::Open(generation);
    Some((
        std::mem::take(&mut state.pending_show),
        state.shutdown_owner.take(),
    ))
}

pub(super) fn prepared_owner(attempt: CloseAttempt) -> Option<u64> {
    let state = STATE.lock().unwrap_or_else(|error| error.into_inner());
    (state.closing == Some(attempt))
        .then_some(state.shutdown_owner)
        .flatten()
}

/// Returns the generation that completed a verified save-and-close only when
/// no close is active and no deferred show has superseded it.
pub(super) fn closed_after_save_generation() -> Option<u64> {
    let state = STATE.lock().unwrap_or_else(|error| error.into_inner());
    match state.lifecycle {
        WindowLifecycle::ClosedAfterSave(generation)
            if state.closing.is_none() && !state.pending_show =>
        {
            Some(generation)
        }
        _ => None,
    }
}

/// Finalizes window teardown after `DestroyWindow` and the message loop exit.
/// Transitions atomically into `ClosedAfterSave`, `Opening` (for a deferred
/// show), or `UnexpectedlyClosed` before releasing the prepare owner.
pub(super) fn finish_window(attempt: Option<CloseAttempt>) {
    let (show, owner, keep_closed) = {
        let mut state = STATE.lock().unwrap_or_else(|error| error.into_inner());
        let pending_show = std::mem::take(&mut state.pending_show);
        match attempt {
            Some(attempt) if state.closing == Some(attempt) && state.committed_close => {
                let generation = match state.lifecycle {
                    WindowLifecycle::Closing { generation, .. } => generation,
                    _ => state.active_or_new_generation(),
                };
                let owner = state.shutdown_owner.take();
                state.closing = None;
                state.committed_close = false;
                if pending_show {
                    // Transition atomically to Opening before releasing the lock
                    // so a concurrent PrepareShutdown cannot observe ClosedAfterSave.
                    let next = state.allocate_generation();
                    state.lifecycle = WindowLifecycle::Opening(next);
                    (true, owner, false)
                } else {
                    state.lifecycle = WindowLifecycle::ClosedAfterSave(generation);
                    (false, owner, true)
                }
            }
            _ => {
                let generation = state.active_or_new_generation();
                let owner = state.shutdown_owner.take();
                state.closing = None;
                state.committed_close = false;
                if pending_show {
                    let next = state.allocate_generation();
                    state.lifecycle = WindowLifecycle::Opening(next);
                } else {
                    state.lifecycle = WindowLifecycle::UnexpectedlyClosed(generation);
                }
                (pending_show, owner, false)
            }
        }
    };
    if let Some(owner) = owner {
        if keep_closed {
            super::shutdown::release_closed_window_owner_keeping_closed(owner);
        } else {
            super::shutdown::release_closed_window_owner(owner);
        }
    }
    if show {
        super::show_screen_record();
    }
}

#[cfg(test)]
pub(super) fn reset_for_test() {
    let mut state = STATE.lock().unwrap_or_else(|error| error.into_inner());
    state.lifecycle = WindowLifecycle::NeverOpened;
    state.closing = None;
    state.pending_show = false;
    state.shutdown_owner = None;
    state.committed_close = false;
}

#[cfg(test)]
pub(super) fn set_closed_after_save_for_test() -> u64 {
    let mut state = STATE.lock().unwrap_or_else(|error| error.into_inner());
    let generation = state.allocate_generation();
    state.lifecycle = WindowLifecycle::ClosedAfterSave(generation);
    state.closing = None;
    state.pending_show = false;
    state.shutdown_owner = None;
    state.committed_close = false;
    generation
}

#[cfg(test)]
mod tests {
    use super::*;
    static TEST_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn show_after_close_waits_for_the_matching_window_to_finish() {
        let _guard = TEST_LOCK.lock().unwrap();
        reset_for_test();
        let first = begin_close(101).unwrap();
        let mut posted = false;
        show_or_defer(|| posted = true);
        assert!(!posted);
        assert_eq!(
            finish_close(CloseAttempt {
                hwnd: 202,
                id: first.id
            }),
            None
        );
        assert!(is_closing());
        assert!(mark_prepared(first, 42));
        assert_eq!(finish_close(first), Some((true, Some(42))));
        assert!(!is_closing());
        assert_eq!(closed_after_save_generation(), None);
        show_or_defer(|| posted = true);
        assert!(posted);
        let second = begin_close(202).unwrap();
        assert_eq!(finish_close(first), None);
        assert_eq!(finish_close(second), Some((false, None)));
    }

    #[test]
    fn reused_hwnd_cannot_accept_an_older_close_completion() {
        let _guard = TEST_LOCK.lock().unwrap();
        reset_for_test();
        let first = begin_close(313).unwrap();
        assert_eq!(finish_close(first), Some((false, None)));
        let second = begin_close(313).unwrap();
        assert_ne!(first.id, second.id);
        assert!(!mark_prepared(first, 12));
        assert_eq!(finish_close(first), None);
        assert_eq!(prepared_owner(first), None);
        show_or_defer(|| panic!("show must wait for the newer close"));
        assert!(mark_prepared(second, 13));
        assert_eq!(prepared_owner(first), None);
        assert_eq!(prepared_owner(second), Some(13));
        assert_eq!(finish_close(first), None);
        assert_eq!(finish_close(second), Some((true, Some(13))));
    }

    #[test]
    fn committed_window_close_records_closed_after_save_and_reopen_invalidates_it() {
        let _guard = TEST_LOCK.lock().unwrap();
        reset_for_test();
        let gen1 = begin_opening();
        mark_open(gen1);
        let attempt = begin_close(505).unwrap();
        assert!(mark_prepared(attempt, 99));
        assert!(mark_committed(attempt));
        finish_window(Some(attempt));
        assert_eq!(closed_after_save_generation(), Some(gen1));

        let gen2 = begin_opening();
        assert_ne!(gen2, gen1);
        assert_eq!(closed_after_save_generation(), None);
        mark_open_failed(gen2);
        assert_eq!(closed_after_save_generation(), None);
    }

    #[test]
    fn unexpected_window_exit_never_records_closed_after_save() {
        let _guard = TEST_LOCK.lock().unwrap();
        reset_for_test();
        let gen1 = begin_opening();
        mark_open(gen1);
        finish_window(None);
        assert_eq!(closed_after_save_generation(), None);
    }
}
