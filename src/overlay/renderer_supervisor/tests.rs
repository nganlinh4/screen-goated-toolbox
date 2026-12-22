use super::*;

fn never_healthy(_: u64) -> Option<&'static str> {
    Some("role check failed")
}

fn healthy(_: u64) -> Option<&'static str> {
    None
}

#[test]
fn a_starting_renderer_is_never_judged_by_ready_health() {
    // A renderer that has not reported ready applies nothing, so role checks
    // such as acknowledgement deadlines cannot fail it.
    assert_eq!(
        liveness_failure(Phase::Starting, 10_000, 0, never_healthy),
        None
    );
}

#[test]
fn a_starting_renderer_gets_the_startup_heartbeat_budget() {
    assert_eq!(
        liveness_failure(Phase::Starting, STARTUP_TIMEOUT_MS, 0, healthy),
        None
    );
    assert_eq!(
        liveness_failure(Phase::Starting, STARTUP_TIMEOUT_MS + 1, 0, healthy),
        Some("startup heartbeat timed out")
    );
}

#[test]
fn a_ready_renderer_is_judged_by_heartbeat_then_role_health() {
    assert_eq!(
        liveness_failure(Phase::Ready, HEARTBEAT_TIMEOUT_MS + 1, 0, healthy),
        Some("heartbeat timed out")
    );
    assert_eq!(
        liveness_failure(Phase::Ready, HEARTBEAT_TIMEOUT_MS, 0, never_healthy),
        Some("role check failed")
    );
    assert_eq!(
        liveness_failure(Phase::Ready, HEARTBEAT_TIMEOUT_MS, 0, healthy),
        None
    );
}

#[test]
fn heartbeat_age_saturates_when_the_heartbeat_is_newer_than_the_tick() {
    assert_eq!(liveness_failure(Phase::Ready, 1, 2, healthy), None);
}

struct TestRole;

impl RendererRole for TestRole {
    type Command = ();
    const NAME: &'static str = "test-renderer";
    const LOG_PREFIX: &'static str = "[TestRenderer]";
    const CHILD_FLAG: &'static str = "--test-renderer";
    const TERMINATION_CODE: u32 = 0;
    const INITIALLY_DESIRED: bool = false;

    fn shutdown_command() -> Self::Command {}
    fn request_restart() {}
    fn read_events(_: Output, _: u64) {}
}

#[test]
fn a_replacement_takes_another_profile_while_its_predecessor_exits() {
    static SUPERVISOR: RendererSupervisor<TestRole> = RendererSupervisor::new();
    let (live, live_permit) = SUPERVISOR.profile_pool.acquire(false).unwrap();
    let (replacement, _replacement_permit) = SUPERVISOR.profile_pool.acquire(false).unwrap();
    assert_ne!(live, replacement);
    let _third = SUPERVISOR.profile_pool.acquire(false).unwrap();
    assert!(SUPERVISOR.profile_pool.acquire(false).is_err());

    // A fully exited tree releases its slot for the next launch.
    drop(live_permit);
    assert_eq!(SUPERVISOR.profile_pool.acquire(false).unwrap().0, live);
}

#[test]
fn incompatible_startup_failures_rotate_slots_then_suspend_until_reopened() {
    use crate::overlay::compositor_renderer::{HRESULT_INVALID_STATE, StartupFailure};

    static SUPERVISOR: RendererSupervisor<TestRole> = RendererSupervisor::new();
    let mut seen_slots = Vec::new();
    for generation in 1..=(PROFILE_SLOTS as u64) {
        let (slot, permit) = SUPERVISOR.profile_pool.acquire(false).unwrap();
        seen_slots.push(slot);
        SUPERVISOR
            .profile_pool
            .bind_generation(generation, slot, false);
        drop(permit);
        let failure = StartupFailure {
            stage: "create_composition_webview".into(),
            hresult: Some(HRESULT_INVALID_STATE),
            slot,
            software_rendering: false,
            runtime_version: None,
            message: "ERROR_INVALID_STATE".into(),
        };
        let suspended = SUPERVISOR
            .profile_pool
            .record_startup_failure(generation, &failure);
        assert_eq!(suspended, generation as usize == PROFILE_SLOTS);
    }
    assert_eq!(seen_slots, vec![0, 1, 2]);
    assert!(SUPERVISOR.profile_pool.is_suspended());
    assert!(SUPERVISOR.profile_pool.acquire(false).is_err());

    SUPERVISOR.reopen_recovery();
    assert!(!SUPERVISOR.profile_pool.is_suspended());
    assert!(SUPERVISOR.profile_pool.acquire(false).is_ok());
}

#[test]
fn stale_generation_heartbeat_cannot_refresh_live_generation() {
    static SUPERVISOR: RendererSupervisor<TestRole> = RendererSupervisor::new();
    SUPERVISOR.live_generation.store(5, Ordering::SeqCst);
    SUPERVISOR.ready_generation.store(5, Ordering::SeqCst);
    SUPERVISOR.last_heartbeat_ms.store(123, Ordering::SeqCst);
    SUPERVISOR.renderer_heartbeat(4);
    assert_eq!(SUPERVISOR.last_heartbeat_ms.load(Ordering::SeqCst), 123);
    SUPERVISOR.renderer_heartbeat(5);
    assert_ne!(SUPERVISOR.last_heartbeat_ms.load(Ordering::SeqCst), 123);
}
