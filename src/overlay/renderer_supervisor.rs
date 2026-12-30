//! One lifecycle for every out-of-process WebView2 compositor renderer
//! (result scenes, status overlay, realtime overlay).
//!
//! ```text
//!   spawn ──► Starting ──ready──► Ready ──failure/restart──► retire (background)
//!               │                   │                              │
//!               │ startup budget    │ heartbeat + role health      └─ frees its
//!               │ only              │ checks                          profile slot
//!               └───────────────────┴──► the successor spawns at once
//!                                        into another free profile slot
//! ```
//!
//! Liveness is judged by phase. A starting renderer applies nothing yet, so
//! only its startup heartbeat budget applies; role health checks (such as
//! scene acknowledgement deadlines) start once it reports ready. A replaced
//! renderer never blocks its successor: a browser profile can host only one
//! browser tree, so each launch takes a free profile slot whose permit is
//! released only after the previous tree has fully exited.

use crate::overlay::compositor_policy::{
    BROWSER_ARGUMENTS_ENV, gpu_failure_state, has_software_rendering_argument, now_ms,
    renderer_browser_arguments, restart_delay_ms,
};
use crate::overlay::compositor_process;
use crate::overlay::compositor_renderer::{RendererFailureKind, StartupFailure};
use crate::process_job::{Input, Output, OwnedProcess};
use anyhow::{Result, anyhow};
use std::io::BufWriter;
use std::marker::PhantomData;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Mutex, Once};
use std::time::Duration;

pub(crate) mod frames;
mod io;
mod profile_pool;
use frames::write_to;
use io::{
    Phase, forward_stderr, liveness_failure, spawn_renderer_child, terminate_pid, wait_for,
    write_shutdown_bounded,
};
use profile_pool::ProfilePool;
#[cfg(test)]
mod tests;

/// Environment variable naming the renderer's assigned profile slot.
pub(crate) const PROFILE_SLOT_ENV: &str = "SGT_RENDERER_PROFILE_SLOT";
/// One live renderer plus up to two predecessors still exiting.
pub(crate) const PROFILE_SLOTS: usize = 3;
const HEARTBEAT_TIMEOUT_MS: u64 = 5_000;
const STARTUP_TIMEOUT_MS: u64 = 15_000;
const STABLE_GENERATION_MS: u64 = 30_000;
const WATCHDOG_INTERVAL: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ProcessState {
    Running,
    Spawned,
    Unavailable,
}

/// What differs between compositor renderers. Everything else about their
/// lifecycle lives in [`RendererSupervisor`].
pub(crate) trait RendererRole: 'static {
    type Command: serde::Serialize + Send + 'static;
    /// Crash-report role and thread-name prefix, for example `result-compositor`.
    const NAME: &'static str;
    /// Session-log prefix, for example `[ResultCompositor]`.
    const LOG_PREFIX: &'static str;
    const CHILD_FLAG: &'static str;
    /// Exit code of a renderer the supervisor terminates.
    const TERMINATION_CODE: u32;
    const INITIALLY_DESIRED: bool;

    fn shutdown_command() -> Self::Command;
    /// Ask the role's delivery thread to call [`RendererSupervisor::restart_now`].
    fn request_restart();
    /// Read child events until the pipe closes, reporting lifecycle events
    /// back to the supervisor.
    fn read_events(stdout: Output, generation: u64);
    fn available() -> bool {
        true
    }
    /// Commands every new renderer receives before any queued delivery.
    fn initial_commands() -> Vec<Self::Command> {
        Vec::new()
    }
    fn on_generation_lost() {}
    fn on_ready(_now_ms: u64) {}
    fn on_watchdog_paused(_now_ms: u64) {}
    fn on_watchdog_tick(_now_ms: u64, _live_generation: u64) {}
    /// Role-specific failure of a ready renderer, if any.
    fn ready_health(_now_ms: u64) -> Option<&'static str> {
        None
    }
}

struct RendererProcess {
    child: OwnedProcess,
    stdin: BufWriter<Input>,
    generation: u64,
}

pub(crate) struct RendererSupervisor<R: RendererRole> {
    profile_pool: ProfilePool,
    process: Mutex<Option<RendererProcess>>,
    desired: AtomicBool,
    starting: AtomicBool,
    transitioning: AtomicBool,
    generation: AtomicU64,
    live_generation: AtomicU64,
    live_pid: AtomicU32,
    ready_generation: AtomicU64,
    spawned_at_ms: AtomicU64,
    last_heartbeat_ms: AtomicU64,
    ready_since_ms: AtomicU64,
    restart_failures: AtomicU32,
    restart_not_before_ms: AtomicU64,
    gpu_failures: AtomicU32,
    last_gpu_failure_ms: AtomicU64,
    software_rendering_required: AtomicBool,
    watchdog: Once,
    role: PhantomData<fn() -> R>,
}

impl<R: RendererRole> RendererSupervisor<R> {
    pub(crate) const fn new() -> Self {
        Self {
            profile_pool: ProfilePool::new(),
            process: Mutex::new(None),
            desired: AtomicBool::new(R::INITIALLY_DESIRED),
            starting: AtomicBool::new(false),
            transitioning: AtomicBool::new(false),
            generation: AtomicU64::new(0),
            live_generation: AtomicU64::new(0),
            live_pid: AtomicU32::new(0),
            ready_generation: AtomicU64::new(0),
            spawned_at_ms: AtomicU64::new(0),
            last_heartbeat_ms: AtomicU64::new(0),
            ready_since_ms: AtomicU64::new(0),
            restart_failures: AtomicU32::new(0),
            restart_not_before_ms: AtomicU64::new(0),
            gpu_failures: AtomicU32::new(0),
            last_gpu_failure_ms: AtomicU64::new(0),
            software_rendering_required: AtomicBool::new(false),
            watchdog: Once::new(),
            role: PhantomData,
        }
    }

    pub(crate) fn current_generation(&self) -> u64 {
        self.live_generation.load(Ordering::SeqCst)
    }

    pub(crate) fn is_current_generation(&self, generation: u64) -> bool {
        generation != 0 && self.current_generation() == generation
    }

    pub(crate) fn is_running(&self) -> bool {
        self.current_generation() != 0 && self.process.lock().unwrap().is_some()
    }

    pub(crate) fn process_id(&self) -> Option<u32> {
        self.process
            .lock()
            .unwrap()
            .as_ref()
            .map(|renderer| renderer.child.id())
    }

    fn is_ready(&self) -> bool {
        let live = self.current_generation();
        live != 0 && self.ready_generation.load(Ordering::SeqCst) == live
    }

    pub(crate) fn request_process(&'static self) {
        if R::available() {
            self.desired.store(true, Ordering::SeqCst);
            self.start_watchdog();
        }
    }

    pub(crate) fn wait_until_ready(&self, timeout: Duration) -> bool {
        wait_for(timeout, || self.is_ready())
    }

    /// Run `trigger` and wait until a newer generation than the current one
    /// is ready.
    pub(crate) fn replace_and_wait(&self, timeout: Duration, trigger: impl FnOnce()) -> bool {
        self.reopen_recovery();
        let previous = self.generation.load(Ordering::SeqCst);
        trigger();
        wait_for(timeout, || {
            self.current_generation() > previous && self.is_ready()
        })
    }

    pub(crate) fn ensure_process(&'static self) -> ProcessState {
        if !self.desired.load(Ordering::SeqCst)
            || crate::initialization::console_exit_started()
            || !R::available()
            || self.profile_pool.is_suspended()
        {
            return ProcessState::Unavailable;
        }
        let has_process = self.process.lock().unwrap().is_some();
        if has_process && self.current_generation() != 0 {
            return ProcessState::Running;
        }
        if has_process {
            R::request_restart();
            return ProcessState::Unavailable;
        }
        if now_ms() < self.restart_not_before_ms.load(Ordering::SeqCst)
            || self.starting.swap(true, Ordering::SeqCst)
        {
            return ProcessState::Unavailable;
        }
        let state = match self.spawn_process() {
            Ok(()) => ProcessState::Spawned,
            Err(error) => {
                self.schedule_restart_backoff();
                crate::log_info!("{} failed to start renderer: {error:#}", R::LOG_PREFIX);
                ProcessState::Unavailable
            }
        };
        self.starting.store(false, Ordering::SeqCst);
        state
    }

    /// Replace the current renderer. The old tree exits in the background
    /// while its successor starts in another profile slot.
    pub(crate) fn restart_now(&'static self) -> ProcessState {
        if !R::available() || self.starting.swap(true, Ordering::SeqCst) {
            return ProcessState::Unavailable;
        }
        self.transitioning.store(true, Ordering::SeqCst);
        let old = self.take_process_for_teardown();
        if let Some(renderer) = old {
            let _ = self.live_generation.compare_exchange(
                renderer.generation,
                0,
                Ordering::SeqCst,
                Ordering::SeqCst,
            );
            self.clear_live_state();
            R::on_generation_lost();
            write_shutdown_bounded(renderer.stdin, R::shutdown_command());
            crate::log_info!(
                "{} retiring generation={} in background",
                R::LOG_PREFIX,
                renderer.generation
            );
            compositor_process::retire_renderer_in_background(renderer.child);
        }
        self.starting.store(false, Ordering::SeqCst);
        let state = self.ensure_process();
        self.transitioning.store(false, Ordering::SeqCst);
        state
    }

    /// Explicit caller-driven restart (for example user action or verification)
    /// reopens any suspended profile-failure circuit breaker first.
    pub(crate) fn reopen_recovery(&self) {
        self.profile_pool.reopen();
        self.restart_failures.store(0, Ordering::SeqCst);
        self.restart_not_before_ms.store(0, Ordering::SeqCst);
    }

    pub(crate) fn write_command(&self, command: &R::Command) -> Result<()> {
        let mut process = self.process.lock().unwrap();
        let renderer = process
            .as_mut()
            .ok_or_else(|| anyhow!("{} renderer is unavailable", R::NAME))?;
        write_to(&mut renderer.stdin, command)
    }

    pub(crate) fn renderer_ready(&self, generation: u64) {
        if !self.is_current_generation(generation) {
            return;
        }
        let now = now_ms();
        // Deadlines restart before readiness is visible to the watchdog.
        R::on_ready(now);
        self.last_heartbeat_ms.store(now, Ordering::SeqCst);
        self.ready_since_ms.store(now, Ordering::SeqCst);
        self.ready_generation.store(generation, Ordering::SeqCst);
        let startup_ms = now.saturating_sub(self.spawned_at_ms.load(Ordering::SeqCst));
        crate::log_info!(
            "{} renderer ready generation={generation} startup_ms={startup_ms}",
            R::LOG_PREFIX
        );
    }

    pub(crate) fn renderer_heartbeat(&self, generation: u64) {
        if !self.is_current_generation(generation) {
            return;
        }
        let now = now_ms();
        self.last_heartbeat_ms.store(now, Ordering::SeqCst);
        if now.saturating_sub(self.ready_since_ms.load(Ordering::SeqCst)) < STABLE_GENERATION_MS {
            return;
        }
        self.profile_pool.mark_stable(generation);
        self.restart_failures.store(0, Ordering::SeqCst);
        self.restart_not_before_ms.store(0, Ordering::SeqCst);
        if now.saturating_sub(self.last_gpu_failure_ms.load(Ordering::SeqCst))
            >= STABLE_GENERATION_MS
        {
            self.gpu_failures.store(0, Ordering::SeqCst);
        }
    }

    pub(crate) fn renderer_startup_failure(&self, generation: u64, failure: StartupFailure) {
        if crate::initialization::console_exit_started() || !self.is_current_generation(generation)
        {
            return;
        }
        let suspended = self
            .profile_pool
            .record_startup_failure(generation, &failure);
        crate::log_info!(
            "{} startup failure generation={generation} stage={} slot={} hresult={:?} software_rendering={} runtime={:?} busy={} incompatible={} error={}",
            R::LOG_PREFIX,
            failure.stage,
            failure.slot,
            failure.hresult.map(|code| format!("0x{code:08X}")),
            failure.software_rendering,
            failure.runtime_version,
            failure.is_resource_busy(),
            failure.is_profile_incompatible(),
            failure.message
        );
        if suspended {
            crate::log_info!(
                "{} suspending automatic renderer retries after repeated startup failures",
                R::LOG_PREFIX
            );
        }
        self.fail_generation(generation, "startup initialization failed", false);
    }

    pub(crate) fn browser_version_available(&self, generation: u64) {
        if !self.is_current_generation(generation) {
            return;
        }
        crate::log_info!(
            "{} WebView2 Evergreen update available generation={generation}; profile pool reopened for next boundary",
            R::LOG_PREFIX
        );
        self.profile_pool.reopen();
    }

    pub(crate) fn renderer_failure(&self, generation: u64, kind: RendererFailureKind) {
        if !self.is_current_generation(generation) {
            return;
        }
        if kind != RendererFailureKind::GpuProcessExited {
            self.fail_generation(generation, kind.as_str(), true);
            return;
        }
        let now = now_ms();
        let previous_at = self.last_gpu_failure_ms.swap(now, Ordering::SeqCst);
        let previous_count = self.gpu_failures.load(Ordering::SeqCst);
        let (count, fallback) = gpu_failure_state(previous_at, previous_count, now);
        self.gpu_failures.store(count, Ordering::SeqCst);
        crate::log_info!(
            "{} GPU process failure generation={generation} count={count}",
            R::LOG_PREFIX
        );
        if fallback {
            if !self
                .software_rendering_required
                .swap(true, Ordering::SeqCst)
            {
                self.profile_pool.reopen();
                crate::log_info!("{} enabling software rendering fallback", R::LOG_PREFIX);
            }
            self.fail_generation(generation, "repeated GPU process failures", true);
        }
    }

    pub(crate) fn fail_live_renderer(&self, reason: &str, terminate: bool) {
        let generation = self.current_generation();
        if generation != 0 {
            self.fail_generation(generation, reason, terminate);
        } else {
            R::request_restart();
        }
    }

    pub(crate) fn fail_generation(&self, generation: u64, reason: &str, terminate: bool) {
        if crate::initialization::console_exit_started() || !self.is_current_generation(generation)
        {
            return;
        }
        let phase = self.phase(generation);
        let age_ms = now_ms().saturating_sub(self.spawned_at_ms.load(Ordering::SeqCst));
        if terminate {
            crate::crash_report::record_event(&format!(
                "[RendererTermination] role={} generation={generation} pid={} phase={} reason={reason}",
                R::NAME,
                self.live_pid.load(Ordering::SeqCst),
                phase.as_str()
            ));
            self.terminate_generation(generation);
        }
        if self
            .live_generation
            .compare_exchange(generation, 0, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return;
        }
        self.clear_live_state();
        R::on_generation_lost();
        if phase == Phase::Starting && self.profile_pool.record_early_failure(generation) {
            crate::log_info!(
                "{} suspending automatic renderer retries after repeated startup failures",
                R::LOG_PREFIX
            );
        }
        self.schedule_restart_backoff();
        crate::log_info!(
            "{} renderer failed generation={generation} phase={} age_ms={age_ms} reason={reason}",
            R::LOG_PREFIX,
            phase.as_str()
        );
        if !self.profile_pool.is_suspended() {
            R::request_restart();
        }
    }

    pub(crate) fn shutdown_for_exit(&self) {
        self.desired.store(false, Ordering::SeqCst);
        self.transitioning.store(true, Ordering::SeqCst);
        let renderer = self.take_process_for_teardown();
        self.live_generation.store(0, Ordering::SeqCst);
        self.clear_live_state();
        if let Some(mut renderer) = renderer {
            write_shutdown_bounded(renderer.stdin, R::shutdown_command());
            compositor_process::wait_for_exit_or_kill(&mut renderer.child);
        }
    }

    fn take_process_for_teardown(&self) -> Option<RendererProcess> {
        match self.process.try_lock() {
            Ok(mut guard) => guard.take(),
            Err(std::sync::TryLockError::Poisoned(error)) => error.into_inner().take(),
            Err(std::sync::TryLockError::WouldBlock) => {
                // Break any blocked synchronous pipe write by terminating the
                // unresponsive child process before waiting for the mutex.
                terminate_pid(self.live_pid.load(Ordering::SeqCst), R::TERMINATION_CODE);
                self.process
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .take()
            }
        }
    }

    pub(crate) fn start_watchdog(&'static self) {
        self.watchdog.call_once(|| {
            let started =
                crate::bg_thread::spawn_named(format!("{}-watchdog", R::NAME), move || {
                    self.watch()
                });
            if let Err(error) = started {
                crate::log_info!("{} watchdog unavailable: {error}", R::LOG_PREFIX);
            }
        });
    }

    fn watch(&self) {
        let mut previous_tick = now_ms();
        loop {
            std::thread::sleep(WATCHDOG_INTERVAL);
            let now = now_ms();
            let paused = now.saturating_sub(previous_tick) > HEARTBEAT_TIMEOUT_MS;
            previous_tick = now;
            if paused {
                // A suspended machine says nothing about renderer health.
                R::on_watchdog_paused(now);
                self.last_heartbeat_ms.store(now, Ordering::SeqCst);
                continue;
            }
            if !self.desired.load(Ordering::SeqCst) || crate::initialization::console_exit_started()
            {
                continue;
            }
            R::on_watchdog_tick(now, self.current_generation());
            let live = self.current_generation();
            if live == 0 {
                if !self.transitioning.load(Ordering::SeqCst) && !self.profile_pool.is_suspended() {
                    R::request_restart();
                }
                continue;
            }
            let last_heartbeat = self.last_heartbeat_ms.load(Ordering::SeqCst);
            if let Some(reason) =
                liveness_failure(self.phase(live), now, last_heartbeat, R::ready_health)
            {
                self.fail_generation(live, reason, true);
            }
        }
    }

    fn phase(&self, generation: u64) -> Phase {
        if self.ready_generation.load(Ordering::SeqCst) == generation {
            Phase::Ready
        } else {
            Phase::Starting
        }
    }

    fn spawn_process(&'static self) -> Result<()> {
        let arguments = renderer_browser_arguments(
            std::env::var_os(BROWSER_ARGUMENTS_ENV),
            self.software_rendering_required.load(Ordering::SeqCst),
        );
        let software_rendering = has_software_rendering_argument(&arguments);
        let (slot, permit) = self.profile_pool.acquire(software_rendering)?;
        let initial_commands = R::initial_commands();
        let (child, stdin, stdout, stderr) =
            spawn_renderer_child(R::CHILD_FLAG, &arguments, slot, permit, &initial_commands)?;

        let generation = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        let pid = child.id();
        let mut process_guard = self
            .process
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if !self.desired.load(Ordering::SeqCst) || crate::initialization::console_exit_started() {
            drop(process_guard);
            write_shutdown_bounded(stdin, R::shutdown_command());
            compositor_process::retire_renderer_in_background(child);
            return Ok(());
        }
        if let Err(error) = compositor_process::observe_exit(&child, R::NAME, generation) {
            crate::crash_report::record_event(&format!(
                "[RendererExit] observer unavailable role={} generation={generation} pid={pid}: {error:#}",
                R::NAME
            ));
        }
        let now = now_ms();
        self.profile_pool
            .bind_generation(generation, slot, software_rendering);
        self.spawned_at_ms.store(now, Ordering::SeqCst);
        self.last_heartbeat_ms.store(now, Ordering::SeqCst);
        self.ready_generation.store(0, Ordering::SeqCst);
        self.ready_since_ms.store(0, Ordering::SeqCst);
        self.live_pid.store(pid, Ordering::SeqCst);
        self.live_generation.store(generation, Ordering::SeqCst);
        *process_guard = Some(RendererProcess {
            child,
            stdin,
            generation,
        });
        drop(process_guard);
        crate::bg_thread::spawn(move || R::read_events(stdout, generation));
        crate::bg_thread::spawn(move || {
            forward_stderr(&self.desired, R::LOG_PREFIX, stderr, generation)
        });
        crate::log_info!(
            "{} renderer spawned generation={generation} pid={pid} profile_slot={slot} software_rendering={software_rendering}",
            R::LOG_PREFIX
        );
        Ok(())
    }

    fn clear_live_state(&self) {
        self.live_pid.store(0, Ordering::SeqCst);
        self.ready_generation.store(0, Ordering::SeqCst);
        self.ready_since_ms.store(0, Ordering::SeqCst);
    }

    /// Terminate only the renderer host; its job owner retires the browser
    /// tree once the process is replaced.
    fn terminate_generation(&self, generation: u64) {
        let pid = self.live_pid.load(Ordering::SeqCst);
        if pid == 0 || !self.is_current_generation(generation) {
            return;
        }
        if self.is_current_generation(generation) && self.live_pid.load(Ordering::SeqCst) == pid {
            terminate_pid(pid, R::TERMINATION_CODE);
        }
    }

    fn schedule_restart_backoff(&self) {
        let failure = self.restart_failures.fetch_add(1, Ordering::SeqCst) + 1;
        self.restart_not_before_ms.fetch_max(
            now_ms().saturating_add(restart_delay_ms(failure)),
            Ordering::SeqCst,
        );
    }
}
