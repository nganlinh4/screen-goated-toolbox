//! Reading ends in time with what it has. A host that waits too long for a capture
//! closes the whole overlay, including every line that was already read.

use std::time::{Duration, Instant};

/// The host allows 120 seconds after geometry and 20 seconds without an event, so a
/// step still running when this ends has its full 20 seconds left.
const READING_TIME: Duration = Duration::from_secs(95);

pub(super) struct Budget {
    deadline: Instant,
}

impl Budget {
    pub fn starting(now: Instant) -> Self {
        Self {
            deadline: now + READING_TIME,
        }
    }

    pub fn end(&self) -> Instant {
        self.deadline
    }

    /// Splits the remaining time between readers by their work. Without this the last
    /// reader, and with it a whole script, would get nothing on a slow processor.
    pub fn split(&self, waiting: Vec<u64>) -> Shares {
        Shares {
            deadline: self.deadline,
            waiting: waiting.into(),
        }
    }
}

pub(super) struct Shares {
    deadline: Instant,
    waiting: std::collections::VecDeque<u64>,
}

impl Shares {
    /// When the next reader has to stop. Time an earlier one left over is shared again.
    pub fn next(&mut self, now: Instant) -> Instant {
        let total = self.waiting.iter().sum::<u64>();
        let work = self.waiting.pop_front().unwrap_or(0);
        let left = self.deadline.saturating_duration_since(now);
        now + left.mul_f64(work as f64 / total.max(1) as f64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_reader_gets_time_for_its_part_of_the_work() {
        let start = Instant::now();
        let mut shares = Budget::starting(start).split(vec![300, 100]);
        let first = shares.next(start);
        assert_eq!(first - start, READING_TIME.mul_f64(0.75));
        assert_eq!(shares.next(first) - start, READING_TIME);
    }

    #[test]
    fn time_left_over_goes_to_the_readers_still_waiting() {
        let start = Instant::now();
        let mut shares = Budget::starting(start).split(vec![300, 50, 50]);
        shares.next(start);
        let early = start + READING_TIME / 5;
        assert_eq!(shares.next(early) - early, READING_TIME.mul_f64(0.4));
    }

    #[test]
    fn nothing_starts_after_the_deadline() {
        let start = Instant::now();
        let late = start + READING_TIME * 2;
        assert_eq!(Budget::starting(start).split(vec![1, 1]).next(late), late);
    }
}
