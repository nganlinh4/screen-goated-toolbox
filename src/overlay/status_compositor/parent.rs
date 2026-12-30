use super::mailbox::{CommandBuffer, PushResult};
use super::protocol::{ChildEvent, HostCommand, StatusSnapshot};
use crate::overlay::renderer_supervisor::ProcessState;
use crate::overlay::renderer_supervisor::frames;
use crate::process_job::Output;
use std::io::BufReader;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

mod lifecycle;
use lifecycle::SUPERVISOR;
pub(super) use lifecycle::shutdown_for_exit;

#[derive(Default)]
struct PendingDelivery {
    commands: CommandBuffer,
    restart: bool,
    warmup: bool,
    snapshot_required: bool,
}

struct DeliveryBatch {
    commands: Vec<HostCommand>,
    restart: bool,
    warmup: bool,
}

pub(super) static SNAPSHOT: LazyLock<Mutex<StatusSnapshot>> = LazyLock::new(|| {
    Mutex::new(StatusSnapshot {
        is_dark: crate::overlay::is_dark_mode(),
        selection: super::protocol::SelectionScene {
            capture_visible: true,
            ..Default::default()
        },
        ..Default::default()
    })
});
static PENDING: LazyLock<Mutex<PendingDelivery>> =
    LazyLock::new(|| Mutex::new(PendingDelivery::default()));
static SIGNAL: LazyLock<SyncSender<()>> = LazyLock::new(|| {
    let (sender, receiver) = sync_channel(1);
    crate::bg_thread::spawn_named("sgt-status-delivery".to_string(), move || {
        delivery_loop(receiver)
    })
    .expect("failed to start status compositor delivery thread");
    sender
});
static CAPTURE_APPLIED: AtomicU64 = AtomicU64::new(0);
static PROGRESS_REMOVAL_APPLIED: AtomicU64 = AtomicU64::new(0);

pub(super) fn warmup() {
    SUPERVISOR.request_process();
    PENDING.lock().unwrap().warmup = true;
    signal_delivery();
}

pub(super) fn send(command: HostCommand) {
    SUPERVISOR.start_watchdog();
    let mut pending = PENDING.lock().unwrap();
    if pending.commands.push(command) != PushResult::Queued {
        pending.snapshot_required = true;
    }
    drop(pending);
    signal_delivery();
}

/// Update an already-running renderer without turning a passive state change
/// into an overlay-host startup. A later start receives the same value through
/// the authoritative snapshot.
pub(super) fn send_if_running(command: HostCommand) {
    if !SUPERVISOR.is_running() {
        return;
    }
    send(command);
}

pub(super) fn wait_for_capture(request_id: u64, timeout: Duration) -> bool {
    let deadline = std::time::Instant::now() + timeout;
    while std::time::Instant::now() < deadline {
        if CAPTURE_APPLIED.load(Ordering::SeqCst) >= request_id {
            return true;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    false
}

pub(super) fn wait_for_progress_removal(request_id: u64, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if PROGRESS_REMOVAL_APPLIED.load(Ordering::SeqCst) >= request_id {
            return true;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    false
}

pub(super) fn wait_until_ready(timeout: Duration) -> bool {
    warmup();
    SUPERVISOR.wait_until_ready(timeout)
}

pub(super) fn restart_and_wait(timeout: Duration) -> bool {
    SUPERVISOR.replace_and_wait(timeout, request_restart)
}

fn delivery_loop(receiver: Receiver<()>) {
    while receiver.recv().is_ok() {
        while receiver.try_recv().is_ok() {}
        let batch = take_pending();
        if batch.restart {
            let _ = SUPERVISOR.restart_now();
            continue;
        }
        let process = if batch.warmup || !batch.commands.is_empty() {
            SUPERVISOR.ensure_process()
        } else {
            ProcessState::Unavailable
        };
        match process {
            ProcessState::Spawned | ProcessState::Unavailable => continue,
            ProcessState::Running => {}
        }
        for command in batch.commands {
            if let Err(error) = SUPERVISOR.write_command(&command) {
                crate::log_info!("[StatusCompositor] command delivery failed: {error:#}");
                SUPERVISOR.fail_live_renderer("command delivery failed", true);
                break;
            }
        }
    }
}

fn take_pending() -> DeliveryBatch {
    let mut pending = PENDING.lock().unwrap();
    if pending.snapshot_required {
        let scene = SNAPSHOT.lock().unwrap().clone();
        pending
            .commands
            .replace_with_snapshot(HostCommand::Snapshot { scene });
        pending.snapshot_required = false;
    }
    DeliveryBatch {
        commands: pending.commands.drain(),
        restart: std::mem::take(&mut pending.restart),
        warmup: std::mem::take(&mut pending.warmup),
    }
}

fn queue_snapshot() {
    let mut pending = PENDING.lock().unwrap();
    let scene = SNAPSHOT.lock().unwrap().clone();
    pending
        .commands
        .replace_with_snapshot(HostCommand::Snapshot { scene });
    pending.snapshot_required = false;
    drop(pending);
    signal_delivery();
}

fn request_restart() {
    PENDING.lock().unwrap().restart = true;
    signal_delivery();
}

fn signal_delivery() {
    let _ = SIGNAL.try_send(());
}

fn read_events(stdout: Output, generation: u64) {
    let mut input = BufReader::new(stdout);
    let mut frame = frames::Frame::default();
    while let Some(line) = frame.line(&mut input) {
        let Ok(event) = serde_json::from_str::<ChildEvent>(line) else {
            crate::log_info!(
                "[StatusCompositor] invalid event generation={generation} bytes={}",
                line.len()
            );
            continue;
        };
        if !SUPERVISOR.is_current_generation(generation) {
            return;
        }
        match event {
            ChildEvent::ScenePainted { .. }
            | ChildEvent::Rehearsed
            | ChildEvent::RecordingRegions { .. } => {
                crate::log_info!(
                    "[StatusCompositor] unexpected local event generation={generation}"
                );
            }
            ChildEvent::Ready => SUPERVISOR.renderer_ready(generation),
            ChildEvent::Heartbeat => SUPERVISOR.renderer_heartbeat(generation),
            ChildEvent::RecordingReady { session_id } => {
                if let Ok(session_id) = session_id.parse::<usize>() {
                    crate::overlay::recording::compositor_ready(session_id);
                }
            }
            ChildEvent::RecordingPauseToggle { session_id } => {
                if let Ok(session_id) = session_id.parse::<usize>() {
                    crate::overlay::recording::compositor_toggle_pause(session_id);
                }
            }
            ChildEvent::RecordingCancel { session_id } => {
                if let Ok(session_id) = session_id.parse::<usize>() {
                    crate::overlay::recording::compositor_cancel_session(session_id);
                }
            }
            ChildEvent::RecordingMoved { rect } => {
                if let Some(recording) = SNAPSHOT.lock().unwrap().recording.as_mut() {
                    recording.rect = rect;
                }
            }
            ChildEvent::NotificationFinished { through_id, .. } => {
                SNAPSHOT
                    .lock()
                    .unwrap()
                    .notifications
                    .retain(|notification| notification.id > through_id);
            }
            ChildEvent::ProgressRemovalApplied { request_id } => {
                PROGRESS_REMOVAL_APPLIED.fetch_max(request_id, Ordering::SeqCst);
            }
            ChildEvent::SelectionCaptureApplied { request_id } => {
                CAPTURE_APPLIED.fetch_max(request_id, Ordering::SeqCst);
            }
            ChildEvent::ResyncRequested => {
                crate::log_info!(
                    "[StatusCompositor] renderer requested snapshot generation={generation}"
                );
                queue_snapshot();
            }
            ChildEvent::RendererFailure { kind } => SUPERVISOR.renderer_failure(generation, kind),
            ChildEvent::StartupFailure { failure } => {
                SUPERVISOR.renderer_startup_failure(generation, failure)
            }
            ChildEvent::BrowserVersionAvailable => SUPERVISOR.browser_version_available(generation),
            ChildEvent::RendererError { source, error } => {
                crate::log_info!("[StatusCompositor] renderer error source={source} error={error}")
            }
        }
    }
    SUPERVISOR.fail_generation(generation, "renderer disconnected", false);
}
