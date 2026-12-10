//! Bounded reconnect for the preset Gemini Live dictation stream. Pacing and
//! the attempt budget come from [`ReconnectBudget`], which spans sessions that
//! open and then fail again.

use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};

use super::AudioMode;
use super::seam::{Reopen, StreamClock, StreamSession};
use crate::api::audio::live_reconnect::{ReconnectBudget, open_failure_is_retryable};
use crate::api::audio::retention::retain_pending;
use crate::api::gemini_live::ready_session::peer_close_error;
use crate::api::gemini_live::transcription_recovery::TranscriptionRecovery;

pub(super) struct ReconnectContext<'a, 'r, S> {
    pub session: &'a mut S,
    pub reopen: &'a mut Reopen<'r, S>,
    pub budget: &'a mut ReconnectBudget,
    /// What ended the current session, reported if the budget is spent;
    /// `None` for a planned rotation.
    pub cause: Option<anyhow::Error>,
    pub audio_buffer: &'a Arc<Mutex<Vec<i16>>>,
    pub silence_buffer: &'a mut Vec<i16>,
    pub audio_mode: &'a mut AudioMode,
    pub mode_start: &'a mut Instant,
    pub consecutive_empty_reads: &'a mut u32,
    pub recovery: &'a mut TranscriptionRecovery,
    pub dedicated_vad: &'a mut crate::api::gemini_transcribe::HybridVad,
    /// Consumed by the first attempt; a failed resume falls back to a fresh session.
    pub resumption_handle: &'a mut Option<String>,
    pub stop_signal: &'a Arc<AtomicBool>,
    pub abort_signal: &'a Arc<AtomicBool>,
    pub clock: &'a dyn StreamClock,
}

pub(super) enum ReconnectOutcome {
    Reconnected,
    Cancelled,
    /// The stream cannot continue; the error is reported to the user.
    Failed(anyhow::Error),
}

/// Puts samples that failed to send back ahead of everything still pending,
/// so a reconnect replays them first and in capture order.
pub(super) fn requeue_unsent(pending: &mut Vec<i16>, unsent: &[i16]) {
    if unsent.is_empty() {
        return;
    }
    let newer = std::mem::take(pending);
    retain_pending(pending, unsent);
    retain_pending(pending, &newer);
}

pub(super) fn try_reconnect<S: StreamSession>(
    context: ReconnectContext<'_, '_, S>,
) -> ReconnectOutcome {
    let ReconnectContext {
        session,
        reopen,
        budget,
        cause,
        audio_buffer,
        silence_buffer,
        audio_mode,
        mode_start,
        consecutive_empty_reads,
        recovery,
        dedicated_vad,
        resumption_handle,
        stop_signal,
        abort_signal,
        clock,
    } = context;
    let cancelled = || stop_signal.load(Ordering::Relaxed) || abort_signal.load(Ordering::Relaxed);
    // Older unsent audio must remain ahead of samples captured during reconnect.
    let mut reconnect_buffer = std::mem::take(silence_buffer);
    session.close();

    let mut last_error = cause;
    loop {
        if cancelled() {
            retain_pending(silence_buffer, &reconnect_buffer);
            return ReconnectOutcome::Cancelled;
        }
        let Some(wait) = budget.next_open(clock.now()) else {
            retain_pending(silence_buffer, &reconnect_buffer);
            // Sessions kept ending; report the last real cause.
            return ReconnectOutcome::Failed(last_error.unwrap_or_else(|| peer_close_error(None)));
        };
        if !wait.is_zero() {
            println!("[GeminiLiveStream] Reconnecting in {wait:?}...");
        }
        let deadline = clock.now() + wait;
        while clock.now() < deadline && !cancelled() {
            clock.sleep(
                Duration::from_millis(20).min(deadline.saturating_duration_since(clock.now())),
            );
        }
        if cancelled() {
            retain_pending(silence_buffer, &reconnect_buffer);
            return ReconnectOutcome::Cancelled;
        }
        {
            let mut buf = audio_buffer.lock().unwrap();
            retain_pending(&mut reconnect_buffer, &std::mem::take(&mut *buf));
        }
        let handle = resumption_handle.take();
        let resumed = handle.is_some();
        let opened = reopen(handle.as_deref(), &cancelled);
        let error = match opened {
            Ok(new_session) => {
                {
                    let mut buf = audio_buffer.lock().unwrap();
                    retain_pending(&mut reconnect_buffer, &std::mem::take(&mut *buf));
                }
                silence_buffer.clear();
                retain_pending(silence_buffer, &reconnect_buffer);
                *audio_mode = AudioMode::CatchUp;
                *mode_start = clock.now();
                *session = new_session;
                *consecutive_empty_reads = 0;
                recovery.reset();
                dedicated_vad.reset_connection();
                budget.opened(clock.now());
                return ReconnectOutcome::Reconnected;
            }
            Err(error) => error,
        };
        if cancelled() {
            retain_pending(silence_buffer, &reconnect_buffer);
            return ReconnectOutcome::Cancelled;
        }
        if !open_failure_is_retryable(&error, resumed) {
            retain_pending(silence_buffer, &reconnect_buffer);
            return ReconnectOutcome::Failed(error);
        }
        println!("[GeminiLiveStream] Reconnection failed: {error}");
        last_error = Some(error);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unsent_samples_replay_before_newer_pending_audio() {
        let mut pending = vec![3, 4];
        requeue_unsent(&mut pending, &[1, 2]);
        assert_eq!(pending, [1, 2, 3, 4]);
        requeue_unsent(&mut pending, &[]);
        assert_eq!(pending, [1, 2, 3, 4]);
    }
}
