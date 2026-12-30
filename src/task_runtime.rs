//! Bounded process-wide execution for short-lived background work.
//!
//! Window message loops, COM apartments, audio capture, and long-lived protocol
//! sessions keep dedicated threads. Everything else should use this module so a
//! burst of UI actions cannot create an unbounded number of operating-system
//! threads.

use anyhow::{Result, anyhow};
use parking_lot::{Condvar, Mutex};
use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock};
use std::thread;
use std::time::{Duration, Instant};

const INTERACTIVE_QUEUE: usize = 32;
const IO_QUEUE: usize = 128;
const CPU_QUEUE: usize = 32;
const MAINTENANCE_QUEUE: usize = 16;

static NEXT_TASK_ID: AtomicU64 = AtomicU64::new(1);
static GLOBAL_STATS: Stats = Stats::new();
static INTERACTIVE: LazyLock<Executor> = LazyLock::new(|| Executor::new(TaskClass::Interactive));
static IO: LazyLock<Executor> = LazyLock::new(|| Executor::new(TaskClass::Io));
static CPU: LazyLock<Executor> = LazyLock::new(|| Executor::new(TaskClass::Cpu));
static MAINTENANCE: LazyLock<Executor> = LazyLock::new(|| Executor::new(TaskClass::Maintenance));

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum TaskClass {
    Interactive,
    Io,
    Cpu,
    Maintenance,
}

impl TaskClass {
    fn executor(self) -> &'static Executor {
        match self {
            Self::Interactive => &INTERACTIVE,
            Self::Io => &IO,
            Self::Cpu => &CPU,
            Self::Maintenance => &MAINTENANCE,
        }
    }

    const fn label(self) -> &'static str {
        match self {
            Self::Interactive => "interactive",
            Self::Io => "io",
            Self::Cpu => "cpu",
            Self::Maintenance => "maintenance",
        }
    }
}

#[derive(Clone, Default)]
pub(crate) struct CancellationToken(Arc<AtomicBool>);

impl CancellationToken {
    pub(crate) fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }

    pub(crate) fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

pub(crate) struct TaskContext {
    id: u64,
    cancellation: Option<CancellationToken>,
    deadline: Option<Instant>,
}

impl TaskContext {
    pub(crate) fn id(&self) -> u64 {
        self.id
    }

    pub(crate) fn should_stop(&self) -> bool {
        self.cancellation
            .as_ref()
            .is_some_and(CancellationToken::is_cancelled)
            || self
                .deadline
                .is_some_and(|deadline| Instant::now() >= deadline)
    }
}

#[derive(Clone)]
pub(crate) struct TaskTicket {
    id: u64,
    cancellation: CancellationToken,
}

impl TaskTicket {
    pub(crate) fn id(&self) -> u64 {
        self.id
    }

    pub(crate) fn cancel(&self) {
        self.cancellation.cancel();
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct RuntimeSnapshot {
    pub(crate) queued: usize,
    pub(crate) active: usize,
    pub(crate) completed: u64,
    pub(crate) rejected: u64,
    pub(crate) workers: usize,
}

pub(crate) fn spawn(
    class: TaskClass,
    name: &'static str,
    work: impl FnOnce(TaskContext) + Send + 'static,
) -> Result<TaskTicket> {
    spawn_with_deadline(class, name, None, Box::new(work))
}

pub(crate) fn spawn_detached(
    class: TaskClass,
    name: &'static str,
    work: impl FnOnce() + Send + 'static,
) {
    // No caller receives a ticket, so detached jobs need no cancellation allocation.
    let _ = submit(class, name, None, None, Box::new(move |_| work()));
}

pub(crate) fn spawn_with_timeout(
    class: TaskClass,
    name: &'static str,
    timeout: Duration,
    work: impl FnOnce(TaskContext) + Send + 'static,
) -> Result<TaskTicket> {
    spawn_with_deadline(class, name, Some(Instant::now() + timeout), Box::new(work))
}

type TaskWork = Box<dyn FnOnce(TaskContext) + Send + 'static>;

fn spawn_with_deadline(
    class: TaskClass,
    name: &'static str,
    deadline: Option<Instant>,
    work: TaskWork,
) -> Result<TaskTicket> {
    let cancellation = CancellationToken::default();
    let id = submit(class, name, Some(cancellation.clone()), deadline, work)?;
    Ok(TaskTicket { id, cancellation })
}

// Keep queue admission and overload diagnostics shared across all job types.
#[inline(never)]
fn submit(
    class: TaskClass,
    name: &'static str,
    cancellation: Option<CancellationToken>,
    deadline: Option<Instant>,
    work: TaskWork,
) -> Result<u64> {
    let id = NEXT_TASK_ID.fetch_add(1, Ordering::Relaxed);
    let task = Task {
        id,
        name,
        cancellation,
        deadline,
        work,
    };
    if let Err(error) = class.executor().submit(task) {
        let current = snapshot();
        crate::log_info!(
            "[TaskRuntime] submit_failed class={} name={name} id={id} queued={} active={} workers={} completed={} rejected={} error={error:#}",
            class.label(),
            current.queued,
            current.active,
            current.workers,
            current.completed,
            current.rejected
        );
        return Err(error);
    }
    Ok(id)
}

pub(crate) fn snapshot() -> RuntimeSnapshot {
    GLOBAL_STATS.snapshot()
}

struct Task {
    id: u64,
    name: &'static str,
    cancellation: Option<CancellationToken>,
    deadline: Option<Instant>,
    work: TaskWork,
}

struct Executor {
    class: TaskClass,
    max_workers: usize,
    capacity: usize,
    pool: Arc<Pool>,
}

struct Pool {
    queue: Mutex<Queue>,
    ready: Condvar,
    idle_timeout: Duration,
}

#[derive(Default)]
struct Queue {
    tasks: VecDeque<Task>,
    active: usize,
    workers: usize,
    next_worker: usize,
    closed: bool,
}

struct Stats {
    queued: AtomicUsize,
    active: AtomicUsize,
    completed: AtomicU64,
    rejected: AtomicU64,
    workers: AtomicUsize,
}

impl Stats {
    const fn new() -> Self {
        Self {
            queued: AtomicUsize::new(0),
            active: AtomicUsize::new(0),
            completed: AtomicU64::new(0),
            rejected: AtomicU64::new(0),
            workers: AtomicUsize::new(0),
        }
    }

    fn snapshot(&self) -> RuntimeSnapshot {
        RuntimeSnapshot {
            queued: self.queued.load(Ordering::Acquire),
            active: self.active.load(Ordering::Acquire),
            completed: self.completed.load(Ordering::Relaxed),
            rejected: self.rejected.load(Ordering::Relaxed),
            workers: self.workers.load(Ordering::Relaxed),
        }
    }
}

impl Executor {
    fn new(class: TaskClass) -> Self {
        let (max_workers, capacity) = pool_shape(class);
        Self::with_limits(class, max_workers, capacity, Duration::from_secs(30))
    }

    fn with_limits(
        class: TaskClass,
        max_workers: usize,
        capacity: usize,
        idle_timeout: Duration,
    ) -> Self {
        Self {
            class,
            max_workers,
            capacity,
            pool: Arc::new(Pool {
                queue: Mutex::new(Queue::default()),
                ready: Condvar::new(),
                idle_timeout,
            }),
        }
    }

    fn submit(&self, task: Task) -> Result<()> {
        let mut queue = self.pool.queue.lock();
        if queue.tasks.len() >= self.capacity {
            GLOBAL_STATS.rejected.fetch_add(1, Ordering::Relaxed);
            return Err(anyhow!(
                "{} task queue is full; rejected {} ({})",
                self.class.label(),
                task.name,
                task.id
            ));
        }

        // Admission, demand and the last idle check use the same lock. A
        // worker cannot retire between counting it and enqueueing its work.
        let demand = queue.active + queue.tasks.len() + 1;
        let mut start_error = None;
        if queue.workers < demand.min(self.max_workers) {
            let warm = queue.workers == 0;
            let pool = Arc::clone(&self.pool);
            let name = format!("sgt-{}-{}", self.class.label(), queue.next_worker + 1);
            match crate::bg_thread::spawn_named(name, move || worker_loop(pool, warm)) {
                Ok(_) => {
                    queue.next_worker += 1;
                    queue.workers += 1;
                    GLOBAL_STATS.workers.fetch_add(1, Ordering::Relaxed);
                }
                Err(error) if warm => {
                    GLOBAL_STATS.rejected.fetch_add(1, Ordering::Relaxed);
                    return Err(error.into());
                }
                Err(error) => start_error = Some(error),
            }
        }
        queue.tasks.push_back(task);
        GLOBAL_STATS.queued.fetch_add(1, Ordering::Relaxed);
        drop(queue);
        self.pool.ready.notify_one();
        if let Some(error) = start_error {
            crate::log_info!(
                "[TaskRuntime] worker_start_failed class={} error={error:#}",
                self.class.label()
            );
        }
        Ok(())
    }
}

impl Drop for Executor {
    fn drop(&mut self) {
        self.pool.queue.lock().closed = true;
        self.pool.ready.notify_all();
    }
}

fn pool_shape(class: TaskClass) -> (usize, usize) {
    let parallelism = thread::available_parallelism().map_or(4, usize::from);
    match class {
        TaskClass::Interactive => (2, INTERACTIVE_QUEUE),
        TaskClass::Io => (parallelism.clamp(2, 6), IO_QUEUE),
        TaskClass::Cpu => (parallelism.saturating_sub(1).clamp(1, 6), CPU_QUEUE),
        TaskClass::Maintenance => (1, MAINTENANCE_QUEUE),
    }
}

fn worker_loop(pool: Arc<Pool>, warm: bool) {
    let mut queue = pool.queue.lock();
    loop {
        let Some(task) = queue.tasks.pop_front() else {
            // Keep one worker asleep indefinitely for the next isolated task.
            // Independent waits let every spare retire in the same quiet period.
            if queue.closed {
                break;
            }
            if warm {
                pool.ready.wait(&mut queue);
            } else if pool
                .ready
                .wait_for(&mut queue, pool.idle_timeout)
                .timed_out()
                && queue.tasks.is_empty()
            {
                break;
            }
            continue;
        };
        queue.active += 1;
        GLOBAL_STATS.queued.fetch_sub(1, Ordering::Relaxed);
        GLOBAL_STATS.active.fetch_add(1, Ordering::Relaxed);
        drop(queue);
        run_task(task);
        queue = pool.queue.lock();
        queue.active -= 1;
        GLOBAL_STATS.active.fetch_sub(1, Ordering::Relaxed);
        GLOBAL_STATS.completed.fetch_add(1, Ordering::Relaxed);
    }
    queue.workers -= 1;
    GLOBAL_STATS.workers.fetch_sub(1, Ordering::Relaxed);
}

fn run_task(task: Task) {
    let context = TaskContext {
        id: task.id,
        cancellation: task.cancellation,
        deadline: task.deadline,
    };
    if !context.should_stop() && catch_unwind(AssertUnwindSafe(|| (task.work)(context))).is_err() {
        crate::log_info!(
            "[TaskRuntime] task_panicked name={} id={}",
            task.name,
            task.id
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    const WAIT: Duration = Duration::from_secs(5);

    fn job(work: impl FnOnce() + Send + 'static) -> Task {
        Task {
            id: 1,
            name: "pool-test",
            cancellation: Some(CancellationToken::default()),
            deadline: None,
            work: Box::new(move |_| work()),
        }
    }

    fn wait_for_idle(pool: &Pool, expected: usize) {
        let start = Instant::now();
        loop {
            let queue = pool.queue.lock();
            if queue.active == 0 && queue.tasks.is_empty() && queue.workers == expected {
                return;
            }
            assert!(
                start.elapsed() < WAIT,
                "remaining workers: {}",
                queue.workers
            );
            drop(queue);
            thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn bursts_release_extra_workers_and_can_grow_again() {
        let executor = Executor::with_limits(TaskClass::Io, 4, 8, Duration::from_millis(15));
        for _ in 0..3 {
            let (started, active) = mpsc::channel();
            let mut releases = Vec::new();
            for _ in 0..4 {
                let (send, receive) = mpsc::channel::<()>();
                releases.push(send);
                let started = started.clone();
                executor
                    .submit(job(move || {
                        started.send(()).unwrap();
                        let _ = receive.recv_timeout(WAIT);
                    }))
                    .unwrap();
            }
            for _ in 0..4 {
                active.recv_timeout(WAIT).unwrap();
            }
            assert_eq!(executor.pool.queue.lock().active, 4);
            drop(releases);
            wait_for_idle(&executor.pool, 1);
        }
        let pool = Arc::clone(&executor.pool);
        drop(executor);
        wait_for_idle(&pool, 0);
    }

    #[test]
    fn a_busy_pool_rejects_overflow_but_drains_accepted_jobs_in_order() {
        let executor =
            Executor::with_limits(TaskClass::Maintenance, 1, 3, Duration::from_millis(5));
        let (ready, started) = mpsc::channel();
        let (release, gate) = mpsc::channel();
        executor
            .submit(job(move || {
                ready.send(()).unwrap();
                let _ = gate.recv_timeout(WAIT);
            }))
            .unwrap();
        started.recv_timeout(WAIT).unwrap();
        let (send, received) = mpsc::channel();
        for i in 0..3 {
            let next = send.clone();
            let task = job(move || next.send(i).unwrap());
            if i == 1 {
                task.cancellation.as_ref().unwrap().cancel();
            }
            executor.submit(task).unwrap();
        }
        assert!(executor.submit(job(|| {})).is_err());
        let pool = Arc::clone(&executor.pool);
        drop(executor);
        release.send(()).unwrap();
        wait_for_idle(&pool, 0);
        assert_eq!(received.try_iter().collect::<Vec<_>>(), [0, 2]);
    }

    #[test]
    fn detached_tasks_run_without_a_cancellation_handle() {
        let (send, receive) = mpsc::channel();
        spawn_detached(TaskClass::Interactive, "detached-test", move || {
            send.send(()).unwrap();
        });
        receive.recv_timeout(WAIT).unwrap();
    }

    #[test]
    fn ticket_cancellation_reaches_the_running_task() {
        let (ready, started) = mpsc::channel();
        let (release, wait) = mpsc::channel();
        let (send, done) = mpsc::channel();
        let ticket = spawn(TaskClass::Interactive, "cancellable-test", move |ctx| {
            ready.send((ctx.id(), ctx.should_stop())).unwrap();
            wait.recv_timeout(WAIT).unwrap();
            send.send(ctx.should_stop()).unwrap();
        })
        .unwrap();
        assert_eq!(started.recv_timeout(WAIT).unwrap(), (ticket.id(), false));
        ticket.cancel();
        release.send(()).unwrap();
        assert!(done.recv_timeout(WAIT).unwrap());
    }

    #[test]
    fn cancellation_is_monotonic() {
        let cancellation = CancellationToken::default();
        assert!(!cancellation.is_cancelled());
        cancellation.cancel();
        assert!(cancellation.is_cancelled());
    }

    #[test]
    fn expired_deadline_skips_work() {
        let ran = Arc::new(AtomicBool::new(false));
        let ran_in_task = Arc::clone(&ran);
        let executor = Executor::new(TaskClass::Maintenance);
        let mut task = job(move || ran_in_task.store(true, Ordering::Release));
        task.deadline = Some(Instant::now());
        executor.submit(task).unwrap();
        wait_for_idle(&executor.pool, 1);
        assert!(!ran.load(Ordering::Acquire));
    }

    #[test]
    fn pool_shapes_are_bounded() {
        for class in [
            TaskClass::Interactive,
            TaskClass::Io,
            TaskClass::Cpu,
            TaskClass::Maintenance,
        ] {
            let (workers, capacity) = pool_shape(class);
            assert!((1..=6).contains(&workers));
            assert!((16..=128).contains(&capacity));
        }
    }
}
