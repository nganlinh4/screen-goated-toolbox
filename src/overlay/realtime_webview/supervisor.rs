use super::CHILD_FLAG;
use super::protocol::{ChildEvent, HostCommand};
pub(super) use crate::overlay::compositor_policy::now_ms;
pub(super) use crate::overlay::renderer_supervisor::ProcessState;
use crate::overlay::renderer_supervisor::{RendererRole, RendererSupervisor};
use crate::process_job::Output;
use std::io::BufReader;
use std::sync::atomic::Ordering;
use std::time::Duration;

struct RealtimeRenderer;

static SUPERVISOR: RendererSupervisor<RealtimeRenderer> = RendererSupervisor::new();

impl RendererRole for RealtimeRenderer {
    type Command = HostCommand;
    const NAME: &'static str = "realtime-compositor";
    const LOG_PREFIX: &'static str = "[RealtimeCompositor]";
    const CHILD_FLAG: &'static str = CHILD_FLAG;
    const TERMINATION_CODE: u32 = 0x5354_4703;
    const INITIALLY_DESIRED: bool = false;

    fn shutdown_command() -> HostCommand {
        HostCommand::Shutdown
    }

    fn request_restart() {
        if super::parent::is_scene_active() {
            super::parent::request_restart();
        }
    }

    fn read_events(stdout: Output, generation: u64) {
        read_events(stdout, generation);
    }

    fn available() -> bool {
        !super::event_worker::is_disabled()
    }

    fn on_watchdog_paused(now_ms: u64) {
        super::event_worker::reset_stall_after_pause(now_ms);
    }

    fn on_watchdog_tick(now_ms: u64, live_generation: u64) {
        super::event_worker::check_stall(now_ms, live_generation);
    }
}

pub(super) fn current_generation() -> u64 {
    SUPERVISOR.current_generation()
}

pub(super) fn is_current_generation(generation: u64) -> bool {
    SUPERVISOR.is_current_generation(generation)
}

pub(super) fn request_process() {
    SUPERVISOR.request_process();
}

pub(crate) fn wait_until_ready(timeout: Duration) -> bool {
    super::parent::warmup();
    SUPERVISOR.wait_until_ready(timeout)
}

pub(crate) fn restart_and_wait(timeout: Duration) -> bool {
    SUPERVISOR.replace_and_wait(timeout, super::parent::request_restart)
}

pub(super) fn ensure_process() -> ProcessState {
    SUPERVISOR.ensure_process()
}

pub(super) fn restart_now() -> ProcessState {
    SUPERVISOR.restart_now()
}

pub(super) fn write_command(command: &HostCommand) -> anyhow::Result<()> {
    SUPERVISOR.write_command(command)
}

pub(super) fn fail_live_renderer(reason: &str, terminate: bool) {
    SUPERVISOR.fail_live_renderer(reason, terminate);
}

pub(super) fn fail_generation(generation: u64, reason: &str, terminate: bool) {
    SUPERVISOR.fail_generation(generation, reason, terminate);
}

pub(super) fn shutdown_for_exit() {
    SUPERVISOR.shutdown_for_exit();
}

fn read_events(stdout: Output, generation: u64) {
    let mut reader = BufReader::new(stdout);
    let mut frame = crate::overlay::renderer_supervisor::frames::Frame::default();
    loop {
        let line = match frame.read(&mut reader, super::event_worker::MAX_EVENT_BYTES) {
            Ok(Some(line)) => line,
            Ok(None) => break,
            Err(error) if error.kind() == std::io::ErrorKind::InvalidData => {
                if is_current_generation(generation) {
                    super::event_worker::fail(generation, "renderer event exceeded size limit");
                }
                return;
            }
            Err(_) => break,
        };
        let read = line.len();
        if !is_current_generation(generation) {
            return;
        }
        if super::event_worker::is_disabled() {
            fail_generation(generation, "event processing unavailable", true);
            return;
        }
        let event = match serde_json::from_slice::<ChildEvent>(line) {
            Ok(event) => event,
            Err(error) => {
                crate::log_info!(
                    "[RealtimeCompositor] invalid child event generation={generation} bytes={} error={error}",
                    line.len()
                );
                continue;
            }
        };
        if !is_current_generation(generation) {
            return;
        }
        match super::event_worker::route(event) {
            super::event_worker::Route::Ready => SUPERVISOR.renderer_ready(generation),
            super::event_worker::Route::Heartbeat => SUPERVISOR.renderer_heartbeat(generation),
            super::event_worker::Route::Failure(kind) => {
                SUPERVISOR.renderer_failure(generation, kind)
            }
            super::event_worker::Route::StartupFailure(failure) => {
                SUPERVISOR.renderer_startup_failure(generation, failure)
            }
            super::event_worker::Route::Ordered(other) => {
                let session_id = match &other {
                    ChildEvent::LayoutChanged { session_id, .. }
                    | ChildEvent::Input { session_id, .. }
                    | ChildEvent::Close { session_id } => *session_id,
                    _ => super::state::REALTIME_SESSION_ID.load(Ordering::SeqCst),
                };
                if !super::event_worker::enqueue(generation, session_id, other, read) {
                    super::event_worker::fail(generation, "event queue capacity exceeded");
                    return;
                }
            }
        }
    }
    fail_generation(generation, "renderer disconnected", false);
}
