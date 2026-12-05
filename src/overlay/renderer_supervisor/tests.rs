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
    let (live, live_permit) = SUPERVISOR.acquire_profile_slot().unwrap();
    let (replacement, _replacement_permit) = SUPERVISOR.acquire_profile_slot().unwrap();
    assert_ne!(live, replacement);
    let _third = SUPERVISOR.acquire_profile_slot().unwrap();
    assert!(SUPERVISOR.acquire_profile_slot().is_err());

    // A fully exited tree releases its slot for the next launch.
    drop(live_permit);
    assert_eq!(SUPERVISOR.acquire_profile_slot().unwrap().0, live);
}
