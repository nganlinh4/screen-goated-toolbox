//! Ends an answer that never stops.
//!
//! The app keeps reading a stream while text still arrives, so a model caught in a
//! loop would hold its whole shard until the provider's output limit.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Far beyond any useful answer; slower complete answers have stayed below 50 s.
const LONGEST_ANSWER: Duration = Duration::from_secs(90);
const TAIL_CHARS: usize = 60;

pub(super) struct AnswerCap {
    limit: Duration,
    expired: Arc<AtomicBool>,
    pub(super) text: String,
}

impl AnswerCap {
    pub(super) fn start() -> Self {
        Self::with_limit(LONGEST_ANSWER)
    }

    fn with_limit(limit: Duration) -> Self {
        let expired = Arc::new(AtomicBool::new(false));
        let answer = Arc::downgrade(&expired);
        crate::bg_thread::spawn(move || {
            std::thread::sleep(limit);
            if let Some(expired) = answer.upgrade() {
                expired.store(true, Ordering::Relaxed);
            }
        });
        Self {
            limit,
            expired,
            text: String::new(),
        }
    }

    pub(super) fn cancel_token(&self) -> Option<Arc<AtomicBool>> {
        Some(self.expired.clone())
    }

    /// Names a runaway answer instead of reporting the cancellation that ended it.
    pub(super) fn describe(&self, error: &anyhow::Error) -> String {
        if !self.expired.load(Ordering::Relaxed) {
            return error.to_string();
        }
        let length = self.text.chars().count();
        let tail = self
            .text
            .chars()
            .skip(length.saturating_sub(TAIL_CHARS))
            .collect::<String>();
        format!(
            "answer did not end within {} s ({length} characters, ending {tail:?})",
            self.limit.as_secs()
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_expired_answer_is_reported_as_runaway() {
        let mut cap = AnswerCap::with_limit(Duration::from_millis(20));
        cap.text.push_str("loop loop loop");
        let error = anyhow::anyhow!("Cancelled");
        assert_eq!(cap.describe(&error), "Cancelled");
        let token = cap.cancel_token().unwrap();
        while !token.load(Ordering::Relaxed) {
            std::thread::yield_now();
        }
        let message = cap.describe(&error);
        assert!(message.contains("14 characters"), "{message}");
        assert!(message.contains("loop loop"), "{message}");
    }
}
