//! Cores that work on the same table.
//!
//! A step has hundreds of tables and each takes a fraction of a millisecond, so helpers
//! watch for the next one for a moment before they sleep. While nobody asks for music they
//! all sleep.

use std::{
    ptr,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicPtr, AtomicU32, AtomicUsize, Ordering},
    },
    thread::JoinHandle,
};

/// Looks for work this often before a helper sleeps. That is about a tenth of a millisecond.
const LOOKS: u32 = 20_000;

struct Job<'a> {
    work: &'a (dyn Fn(usize) + Sync),
    parts: usize,
    next: AtomicUsize,
    /// Helpers that have not finished yet.
    busy: AtomicUsize,
}

impl Job<'_> {
    fn help(&self) {
        loop {
            let part = self.next.fetch_add(1, Ordering::Relaxed);
            if part >= self.parts {
                return;
            }
            (self.work)(part);
        }
    }
}

#[derive(Default)]
struct Board {
    /// Goes up with every job. Helpers see by it that there is a new one.
    round: AtomicU32,
    job: AtomicPtr<Job<'static>>,
    closed: AtomicBool,
}

struct Helper {
    asleep: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

pub(super) struct Team {
    board: Arc<Board>,
    helpers: Vec<Helper>,
}

impl Team {
    /// The caller works too, so a team of one has no helpers. Each helper calls `arrive`
    /// with its number first.
    pub(super) fn new(
        helpers: usize,
        arrive: impl Fn(usize) + Clone + Send + 'static,
    ) -> std::io::Result<Self> {
        let board = Arc::<Board>::default();
        let hire = |number| {
            let asleep = Arc::<AtomicBool>::default();
            let (board, sleeping, arrive) =
                (Arc::clone(&board), Arc::clone(&asleep), arrive.clone());
            let thread = std::thread::Builder::new()
                .name(format!("helper {number}"))
                .spawn(move || {
                    arrive(number);
                    wait_for_jobs(&board, &sleeping);
                })?;
            Ok(Helper {
                asleep,
                thread: Some(thread),
            })
        };
        let helpers = (0..helpers).map(hire).collect::<std::io::Result<_>>()?;
        Ok(Self { board, helpers })
    }

    /// Calls `work` with every number below `parts`, and returns when all are done.
    fn share(&mut self, parts: usize, work: &(dyn Fn(usize) + Sync)) {
        let job = Job {
            work,
            parts,
            next: AtomicUsize::new(0),
            busy: AtomicUsize::new(self.helpers.len()),
        };
        if !self.helpers.is_empty() {
            self.board
                .job
                .store(ptr::from_ref(&job).cast_mut().cast(), Ordering::Relaxed);
            self.ring();
        }
        job.help();
        while job.busy.load(Ordering::Acquire) > 0 {
            std::hint::spin_loop();
        }
    }

    /// Cuts `out` into pieces of `size` and calls `work` with each piece and its number.
    pub(super) fn share_out(
        &mut self,
        out: &mut [f32],
        size: usize,
        work: impl Fn(usize, &mut [f32]) + Sync,
    ) {
        struct Start(*mut f32);
        // SAFETY: every helper writes to a piece of its own.
        unsafe impl Sync for Start {}
        let (start, length) = (Start(out.as_mut_ptr()), out.len());
        self.share(length.div_ceil(size), &|part| {
            let start: &Start = &start;
            let from = part * size;
            // SAFETY: each part comes once, the parts do not overlap and end with `out`, and
            // `share` returns only after the last one.
            let piece = unsafe {
                std::slice::from_raw_parts_mut(start.0.add(from), size.min(length - from))
            };
            work(part, piece);
        });
    }

    fn ring(&self) {
        self.board.round.fetch_add(1, Ordering::SeqCst);
        for helper in &self.helpers {
            if let (true, Some(thread)) = (helper.asleep.load(Ordering::SeqCst), &helper.thread) {
                thread.thread().unpark();
            }
        }
    }
}

impl Drop for Team {
    fn drop(&mut self) {
        self.board.closed.store(true, Ordering::Relaxed);
        self.ring();
        for helper in &mut self.helpers {
            if let Some(thread) = helper.thread.take() {
                let _ = thread.join();
            }
        }
    }
}

fn wait_for_jobs(board: &Board, asleep: &AtomicBool) {
    let mut seen = 0;
    loop {
        seen = next_round(board, asleep, seen);
        if board.closed.load(Ordering::Relaxed) {
            return;
        }
        // SAFETY: the job lies with the caller of `share`, who waits until `busy` is zero,
        // and this helper takes part in every round.
        let job = unsafe { &*board.job.load(Ordering::Relaxed) };
        job.help();
        job.busy.fetch_sub(1, Ordering::Release);
    }
}

fn next_round(board: &Board, asleep: &AtomicBool, seen: u32) -> u32 {
    for _ in 0..LOOKS {
        let round = board.round.load(Ordering::Acquire);
        if round != seen {
            return round;
        }
        std::hint::spin_loop();
    }
    asleep.store(true, Ordering::SeqCst);
    let round = loop {
        let round = board.round.load(Ordering::SeqCst);
        if round != seen {
            break round;
        }
        std::thread::park();
    };
    asleep.store(false, Ordering::SeqCst);
    round
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn every_piece_is_done_once_however_long_the_helpers_slept() {
        let mut team = Team::new(2, |_| ()).unwrap();
        let mut out = vec![0.0; 1_000];
        for round in 0..300 {
            if round % 100 == 99 {
                std::thread::sleep(Duration::from_millis(20));
            }
            team.share_out(&mut out, 64, |part, piece| {
                for (place, value) in piece.iter_mut().enumerate() {
                    *value += (part * 64 + place) as f32;
                }
            });
        }
        let wanted = |place| 300.0 * place as f32;
        assert!(
            out.iter()
                .enumerate()
                .all(|(place, value)| *value == wanted(place))
        );
    }

    #[test]
    fn one_alone_is_a_team_too() {
        let mut out = [0.0; 3];
        Team::new(0, |_| ())
            .unwrap()
            .share_out(&mut out, 2, |part, piece| piece.fill(part as f32));
        assert_eq!(out, [0.0, 0.0, 1.0]);
    }
}
