//! Reconnect pacing shared by the continuous Gemini Live transcription streams
//! (realtime transcription and preset dictation).
//!
//! A session that opens and then fails before it proves healthy belongs to the
//! same failure streak as an open that fails outright, so the shared backoff
//! and attempt limit span the whole streak instead of restarting at every
//! successful open. The streak ends only when a session delivers results or
//! stays connected for [`HEALTHY_SESSION`].

use std::time::{Duration, Instant};

use crate::api::gemini_live::lifecycle::LiveBackoffPolicy;
use crate::api::gemini_live::setup_failure::{
    LIVE_TRANSCRIPTION_RECONNECT_ATTEMPTS, live_failure_is_transient,
};

/// How long a session must stay connected to end a failure streak when it
/// has not delivered results (for example while the user is silent).
pub(crate) const HEALTHY_SESSION: Duration = Duration::from_secs(30);

pub(crate) struct ReconnectBudget {
    /// Opens made since the last session that proved healthy.
    opens_in_streak: u32,
    /// When the current session opened; `None` while reconnecting.
    connected_at: Option<Instant>,
}

impl ReconnectBudget {
    /// For a stream whose first session opened at `now`.
    pub(crate) fn new(now: Instant) -> Self {
        Self {
            opens_in_streak: 0,
            connected_at: Some(now),
        }
    }

    /// The current session delivered results, so the failure streak is over.
    pub(crate) fn session_delivered(&mut self) {
        self.opens_in_streak = 0;
    }

    /// The wait before the next open, or `None` once the streak has spent
    /// every attempt. The first open of a streak is immediate; later ones
    /// follow the shared backoff schedule.
    pub(crate) fn next_open(&mut self, now: Instant) -> Option<Duration> {
        if self
            .connected_at
            .take()
            .is_some_and(|at| now.saturating_duration_since(at) >= HEALTHY_SESSION)
        {
            self.opens_in_streak = 0;
        }
        if self.opens_in_streak >= LIVE_TRANSCRIPTION_RECONNECT_ATTEMPTS {
            return None;
        }
        let wait = self
            .opens_in_streak
            .checked_sub(1)
            .map_or(Duration::ZERO, |previous| {
                Duration::from_millis(LiveBackoffPolicy::default().delay_ms(previous))
            });
        self.opens_in_streak += 1;
        Some(wait)
    }

    /// A replacement session opened at `now`.
    pub(crate) fn opened(&mut self, now: Instant) {
        self.connected_at = Some(now);
    }
}

/// Whether another open can clear a failed one. A rejected resumption handle
/// is not fatal: the next attempt opens a fresh session without it.
pub(crate) fn open_failure_is_retryable(error: &anyhow::Error, resumed: bool) -> bool {
    resumed || live_failure_is_transient(error)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn delay(attempt: u32) -> Duration {
        Duration::from_millis(LiveBackoffPolicy::default().delay_ms(attempt))
    }

    #[test]
    fn sessions_that_open_then_fail_share_one_backoff_and_attempt_budget() {
        let start = Instant::now();
        let mut budget = ReconnectBudget::new(start);
        let mut now = start;
        let mut waits = Vec::new();
        while let Some(wait) = budget.next_open(now) {
            waits.push(wait);
            now += wait + Duration::from_secs(1);
            budget.opened(now);
            now += Duration::from_secs(1);
        }
        let mut expected = vec![Duration::ZERO];
        expected.extend((0..LIVE_TRANSCRIPTION_RECONNECT_ATTEMPTS - 1).map(delay));
        assert_eq!(waits, expected);
    }

    #[test]
    fn failed_opens_count_against_the_same_streak() {
        let now = Instant::now();
        let mut budget = ReconnectBudget::new(now);
        for attempt in 0..LIVE_TRANSCRIPTION_RECONNECT_ATTEMPTS {
            let wait = budget.next_open(now).expect("attempt within budget");
            assert_eq!(wait, attempt.checked_sub(1).map_or(Duration::ZERO, delay));
        }
        assert_eq!(budget.next_open(now), None);
    }

    #[test]
    fn delivered_results_or_a_long_session_end_the_streak() {
        let start = Instant::now();
        let mut budget = ReconnectBudget::new(start);
        budget.next_open(start);
        budget.opened(start);
        assert_eq!(budget.next_open(start), Some(delay(0)));
        budget.opened(start);
        budget.session_delivered();
        assert_eq!(budget.next_open(start), Some(Duration::ZERO));

        budget.opened(start);
        assert_eq!(budget.next_open(start), Some(delay(0)));
        budget.opened(start);
        let later = start + HEALTHY_SESSION;
        assert_eq!(budget.next_open(later), Some(Duration::ZERO));
    }

    /// Android replays the same cases in `GeminiLiveReconnectBudgetTest`.
    #[test]
    fn shared_fixture_budget_cases() {
        let fixture: serde_json::Value = serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/parity-fixtures/gemini-live-session/transcription-send-recovery.json"
        )))
        .unwrap();
        assert_eq!(
            fixture["healthySessionMs"].as_u64(),
            u64::try_from(HEALTHY_SESSION.as_millis()).ok()
        );
        for case in fixture["reconnectBudget"].as_array().unwrap() {
            let name = case["name"].as_str().unwrap();
            let start = Instant::now();
            let at = |step: &serde_json::Value| {
                start + Duration::from_millis(step["atMs"].as_u64().unwrap())
            };
            let mut budget = ReconnectBudget::new(start);
            for (index, step) in case["steps"].as_array().unwrap().iter().enumerate() {
                match step["op"].as_str().unwrap() {
                    "nextOpen" => assert_eq!(
                        budget.next_open(at(step)),
                        step["waitMs"].as_u64().map(Duration::from_millis),
                        "{name} step {index}"
                    ),
                    "opened" => budget.opened(at(step)),
                    "delivered" => budget.session_delivered(),
                    op => panic!("{name}: unknown op {op}"),
                }
            }
        }
    }

    #[test]
    fn only_transient_failures_or_a_rejected_resumption_retry() {
        let transient = anyhow::anyhow!("read Gemini Live setup response: connection reset");
        assert!(open_failure_is_retryable(&transient, false));
        let revoked = anyhow::Error::new(
            crate::api::gemini_live::ready_session::LiveCloseInfo {
                code: 1007,
                reason: "API key not valid".into(),
            }
            .report(),
        );
        assert!(!open_failure_is_retryable(&revoked, false));
        let quota = anyhow::Error::new(
            crate::api::gemini_live::ready_session::LiveCloseInfo {
                code: 1011,
                reason: "You exceeded your current quota".into(),
            }
            .report(),
        );
        assert!(!open_failure_is_retryable(&quota, false));
        let rejected = anyhow::Error::new(
            crate::api::gemini_live::ready_session::LiveSetupServerError {
                server: crate::api::gemini_live::ready_session::LiveServerError {
                    message: "invalid session handle".into(),
                    retryable: false,
                },
            },
        );
        assert!(!open_failure_is_retryable(&rejected, false));
        assert!(open_failure_is_retryable(&rejected, true));
    }
}
