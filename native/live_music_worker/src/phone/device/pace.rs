//! Tells the system how long a block may take, so that it sets the clock of the cores by
//! the music and not by how busy they look (`APerformanceHint`, from Android 13 on).

use super::{sit, thread_id};
use libloading::Library;
use sgt_live_music_protocol::STEPS_PER_BLOCK;
use std::{
    ffi::{c_int, c_void},
    sync::mpsc::Receiver,
    time::{Duration, Instant},
};

/// Time for a block of 160 milliseconds. What is left over evens out slow moments.
const WANTED: Duration = Duration::from_millis(110);

/// Threads that work together, on their cores and at the right clock.
pub(super) struct Pace {
    cores: Vec<usize>,
    /// The helpers tell their numbers here when they start.
    helpers: Receiver<i32>,
    helper_count: usize,
    hint: Option<Hint>,
    settled: bool,
    worked: Duration,
    steps: usize,
}

impl Pace {
    pub(super) fn new(cores: &[usize], helpers: Receiver<i32>, helper_count: usize) -> Self {
        Self {
            cores: cores.iter().copied().take(1).collect(),
            helpers,
            helper_count,
            hint: None,
            settled: false,
            worked: Duration::ZERO,
            steps: 0,
        }
    }

    /// The calling thread leads the work from now on.
    pub(super) fn settle(&mut self) {
        sit(&self.cores);
        if !self.settled {
            let mut threads: Vec<i32> = self.helpers.iter().take(self.helper_count).collect();
            threads.insert(0, thread_id());
            self.hint = Hint::new(&threads);
            self.settled = true;
        }
    }

    /// Does one step of a block.
    pub(super) fn step<T>(&mut self, work: impl FnOnce() -> T) -> T {
        let started = Instant::now();
        let done = work();
        self.worked += started.elapsed();
        self.steps += 1;
        if self.steps == STEPS_PER_BLOCK {
            if let Some(hint) = &self.hint {
                hint.report(self.worked);
            }
            (self.worked, self.steps) = (Duration::ZERO, 0);
        }
        done
    }
}

type Report = unsafe extern "C" fn(*mut c_void, i64) -> c_int;

struct Hint {
    session: *mut c_void,
    report: Report,
}

// SAFETY: the system allows calls for a session from any thread, and only one holds it.
unsafe impl Send for Hint {}

impl Hint {
    /// Nothing, if this phone cannot do it.
    fn new(threads: &[i32]) -> Option<Self> {
        type Manager = unsafe extern "C" fn() -> *mut c_void;
        type Create = unsafe extern "C" fn(*mut c_void, *const i32, usize, i64) -> *mut c_void;
        // SAFETY: names and types are those of the system's header files. The library is a
        // part of every app and stays loaded.
        unsafe {
            let library = Library::new("libandroid.so").ok()?;
            let manager: Manager = *library.get("APerformanceHint_getManager").ok()?;
            let create: Create = *library.get("APerformanceHint_createSession").ok()?;
            let report: Report = *library
                .get("APerformanceHint_reportActualWorkDuration")
                .ok()?;
            std::mem::forget(library);
            let manager = manager();
            if manager.is_null() {
                return None;
            }
            let wanted = WANTED.as_nanos() as i64;
            let session = create(manager, threads.as_ptr(), threads.len(), wanted);
            (!session.is_null()).then_some(Self { session, report })
        }
    }

    fn report(&self, worked: Duration) {
        let worked = worked.as_nanos().max(1) as i64;
        // SAFETY: the session is never closed.
        unsafe { (self.report)(self.session, worked) };
    }
}
