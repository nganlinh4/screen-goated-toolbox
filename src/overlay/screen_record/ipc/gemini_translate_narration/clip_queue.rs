//! Works through the clips of one job, several at a time.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::overlay::screen_record::failure_cause::JobFailure;
use crate::user_failure::FailureKind;

/// Every clip needs its own live session and takes as long as it plays. A free
/// Gemini key allows six sessions, and Live Translate may need some of them.
const CLIPS_AT_ONCE: usize = 3;

struct Queue {
    waiting: VecDeque<usize>,
    running: usize,
    started: usize,
    failure: Option<String>,
}

struct Attempt {
    clip: usize,
    number: usize,
    began_alone: bool,
}

impl Queue {
    fn start(&mut self) -> Option<Attempt> {
        let clip = self.waiting.pop_front()?;
        let began_alone = self.running == 0;
        self.running += 1;
        self.started += 1;
        Some(Attempt {
            clip,
            number: self.started,
            began_alone,
        })
    }

    /// Whether no other clip could have held a session during `attempt`.
    fn ran_alone(&self, attempt: &Attempt) -> bool {
        attempt.began_alone && self.started == attempt.number
    }
}

/// Runs `work` for every clip index. The second argument of `work` says whether
/// it should give up: after a cancellation, or once another clip has failed. The
/// first failure ends the job and is returned.
pub(super) fn for_each_clip(
    clips: usize,
    cancelled: &AtomicBool,
    work: impl Fn(usize, &(dyn Fn() -> bool + Sync)) -> Result<(), String> + Sync,
) -> Result<(), String> {
    let queue = Mutex::new(Queue {
        waiting: (0..clips).collect(),
        running: 0,
        started: 0,
        failure: None,
    });
    let failed = AtomicBool::new(false);
    let stopped = || cancelled.load(Ordering::SeqCst) || failed.load(Ordering::SeqCst);
    let locked = || {
        queue
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    };
    let worker = || {
        while !stopped() {
            let Some(attempt) = locked().start() else {
                return;
            };
            let result = work(attempt.clip, &stopped);
            let mut queue = locked();
            queue.running -= 1;
            let Err(error) = result else {
                continue;
            };
            if out_of_sessions(&error) && !queue.ran_alone(&attempt) {
                // Whoever still runs takes this clip over when it is done.
                queue.waiting.push_front(attempt.clip);
                if queue.running > 0 {
                    return;
                }
            } else {
                queue.failure.get_or_insert(error);
                failed.store(true, Ordering::SeqCst);
            }
        }
    };
    std::thread::scope(|scope| {
        for _ in 0..clips.min(CLIPS_AT_ONCE) {
            scope.spawn(worker);
        }
    });
    queue
        .into_inner()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .failure
        .map_or(Ok(()), Err)
}

fn out_of_sessions(error: &str) -> bool {
    let kind = JobFailure::of_text(error, None).kind();
    kind == Some(FailureKind::QuotaExhausted.code())
        || kind == Some(FailureKind::RateLimited.code())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;
    use std::time::Duration;

    const QUOTA: &str = "Gemini closed (code 1011): You exceeded your current quota.";

    #[test]
    fn every_clip_runs_once_and_three_at_a_time() {
        let (running, most) = (AtomicUsize::new(0), AtomicUsize::new(0));
        let done = Mutex::new(Vec::new());
        let result = for_each_clip(7, &AtomicBool::new(false), |clip, _| {
            most.fetch_max(running.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(20));
            running.fetch_sub(1, Ordering::SeqCst);
            done.lock().unwrap().push(clip);
            Ok(())
        });
        assert_eq!(result, Ok(()));
        let mut done = done.into_inner().unwrap();
        done.sort();
        assert_eq!(done, (0..7).collect::<Vec<_>>());
        assert_eq!(most.into_inner(), CLIPS_AT_ONCE);
    }

    #[test]
    fn a_key_with_one_session_still_finishes_every_clip() {
        let (session, done) = (AtomicBool::new(false), AtomicUsize::new(0));
        let result = for_each_clip(4, &AtomicBool::new(false), |_, _| {
            if session.swap(true, Ordering::SeqCst) {
                return Err(QUOTA.to_string());
            }
            std::thread::sleep(Duration::from_millis(5));
            done.fetch_add(1, Ordering::SeqCst);
            session.store(false, Ordering::SeqCst);
            Ok(())
        });
        assert_eq!(result, Ok(()));
        assert_eq!(done.into_inner(), 4);
    }

    #[test]
    fn a_spent_quota_ends_the_job() {
        let result = for_each_clip(3, &AtomicBool::new(false), |_, _| Err(QUOTA.to_string()));
        assert_eq!(result, Err(QUOTA.to_string()));
    }

    #[test]
    fn a_failure_or_a_cancellation_stops_the_other_clips() {
        let started = AtomicUsize::new(0);
        let wait = |stopped: &(dyn Fn() -> bool + Sync)| {
            while !stopped() {
                std::thread::sleep(Duration::from_millis(1));
            }
        };
        let result = for_each_clip(5, &AtomicBool::new(false), |clip, stopped| {
            started.fetch_add(1, Ordering::SeqCst);
            if clip == 1 {
                return Err("broken".to_string());
            }
            wait(stopped);
            Ok(())
        });
        assert_eq!(result, Err("broken".to_string()));
        assert!(started.into_inner() <= CLIPS_AT_ONCE);

        let cancelled = AtomicBool::new(false);
        let result = for_each_clip(5, &cancelled, |_, stopped| {
            cancelled.store(true, Ordering::SeqCst);
            wait(stopped);
            Ok(())
        });
        assert_eq!(result, Ok(()));
    }
}
