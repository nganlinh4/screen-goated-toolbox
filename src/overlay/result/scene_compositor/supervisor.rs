use super::CHILD_FLAG;
use super::protocol::{ChildEvent, HostCommand};
pub(super) use crate::overlay::compositor_policy::now_ms;
use crate::overlay::compositor_policy::{BROWSER_ARGUMENTS_ENV, has_software_rendering_argument};
pub(super) use crate::overlay::renderer_supervisor::ProcessState;
use crate::overlay::renderer_supervisor::frames;
use crate::overlay::renderer_supervisor::{RendererRole, RendererSupervisor};
use crate::process_job::Output;
use std::io::BufReader;
use std::sync::atomic::Ordering;
use std::time::Duration;

struct ResultRenderer;

static SUPERVISOR: RendererSupervisor<ResultRenderer> = RendererSupervisor::new();

impl RendererRole for ResultRenderer {
    type Command = HostCommand;
    const NAME: &'static str = "result-compositor";
    const LOG_PREFIX: &'static str = "[ResultCompositor]";
    const CHILD_FLAG: &'static str = CHILD_FLAG;
    const TERMINATION_CODE: u32 = 0x5354_4702;
    const INITIALLY_DESIRED: bool = true;

    fn shutdown_command() -> HostCommand {
        HostCommand::Shutdown
    }

    fn request_restart() {
        super::delivery::request_restart();
    }

    fn read_events(stdout: Output, generation: u64) {
        read_events(stdout, generation);
    }

    fn initial_commands() -> Vec<HostCommand> {
        vec![
            HostCommand::Snapshot {
                cards: super::parent::scene_snapshot(),
            },
            super::localization::current_command(),
            HostCommand::Theme {
                theme: super::parent::current_theme(),
            },
            super::processing::snapshot(),
            super::capture_exclusion::snapshot(),
        ]
    }

    fn on_generation_lost() {
        super::parent::DRAGGING.store(false, Ordering::SeqCst);
        super::reconciliation::reset();
    }

    fn on_ready(now_ms: u64) {
        super::reconciliation::renderer_ready(now_ms);
    }

    fn ready_health(now_ms: u64) -> Option<&'static str> {
        (!super::reconciliation::check_convergence(now_ms))
            .then_some("reconciliation convergence timed out")
    }
}

/// The live renderer's top-level window. During a replacement the exiting
/// renderer's window can share the class, so the match is by process.
pub(super) fn capture_host() -> Option<windows::Win32::Foundation::HWND> {
    use windows::Win32::UI::WindowsAndMessaging::{FindWindowExW, GetWindowThreadProcessId};
    use windows::core::{PCWSTR, w};
    let pid = SUPERVISOR.process_id()?;
    let mut previous = None;
    unsafe {
        while let Ok(hwnd) = FindWindowExW(
            None,
            previous,
            w!("SGTResultSceneCompositor"),
            PCWSTR::null(),
        ) {
            let mut owner = 0;
            GetWindowThreadProcessId(hwnd, Some(&mut owner));
            if owner == pid {
                return Some(hwnd);
            }
            previous = Some(hwnd);
        }
    }
    None
}

pub(crate) fn wait_until_ready(timeout: Duration) -> bool {
    super::delivery::warmup();
    SUPERVISOR.wait_until_ready(timeout)
}

pub(crate) fn restart_and_wait(timeout: Duration) -> bool {
    SUPERVISOR.replace_and_wait(timeout, super::delivery::request_restart)
}

pub(in crate::overlay::result) fn wait_for_card_pixels(trace: &str, timeout: Duration) -> bool {
    let generation = SUPERVISOR.current_generation();
    let visible = super::super::latency::wait_for_pixels(trace, generation, timeout)
        && SUPERVISOR.is_current_generation(generation);
    crate::debug_log::log_debug(&format!(
        "[OverlaySmoke] phase=recovered_pixels generation={generation} visible={visible}"
    ));
    visible
}

pub(crate) fn recover_after_failure_and_wait(timeout: Duration) -> bool {
    SUPERVISOR.replace_and_wait(timeout, || {
        fail_live_renderer("forced recovery verification", true);
    })
}

pub(super) fn start_watchdog() {
    SUPERVISOR.start_watchdog();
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

pub(super) fn shutdown_for_exit() {
    SUPERVISOR.shutdown_for_exit();
}

pub(super) fn software_rendering_requested() -> bool {
    std::env::var_os(BROWSER_ARGUMENTS_ENV)
        .is_some_and(|arguments| has_software_rendering_argument(&arguments))
}

fn read_events(stdout: Output, generation: u64) {
    let mut input = BufReader::new(stdout);
    let mut frame = frames::Frame::default();
    while let Some(line) = frame.line(&mut input) {
        let event = match serde_json::from_str::<ChildEvent>(line) {
            Ok(event) => event,
            Err(error) => {
                crate::log_info!(
                    "[ResultCompositor] invalid child event generation={generation} bytes={} error={error}",
                    line.len()
                );
                continue;
            }
        };
        if !SUPERVISOR.is_current_generation(generation) {
            return;
        }
        match event {
            ChildEvent::Ready => SUPERVISOR.renderer_ready(generation),
            ChildEvent::Heartbeat => SUPERVISOR.renderer_heartbeat(generation),
            ChildEvent::ResyncRequested => {
                crate::log_info!(
                    "[ResultCompositor] renderer requested snapshot generation={generation}"
                );
                super::delivery::queue_snapshot();
            }
            ChildEvent::RendererFailure { kind } => SUPERVISOR.renderer_failure(generation, kind),
            ChildEvent::StartupFailure { failure } => {
                SUPERVISOR.renderer_startup_failure(generation, failure)
            }
            ChildEvent::BrowserVersionAvailable => SUPERVISOR.browser_version_available(generation),
            other => super::parent::handle_child_event(other, generation),
        }
    }
    SUPERVISOR.fail_generation(generation, "renderer disconnected", false);
}
