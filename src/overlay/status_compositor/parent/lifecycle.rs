use super::super::CHILD_FLAG;
use super::super::protocol::HostCommand;
use crate::overlay::renderer_supervisor::{RendererRole, RendererSupervisor};
use crate::process_job::Output;

pub(super) struct StatusRenderer;

pub(super) static SUPERVISOR: RendererSupervisor<StatusRenderer> = RendererSupervisor::new();

impl RendererRole for StatusRenderer {
    type Command = HostCommand;
    const NAME: &'static str = "status-compositor";
    const LOG_PREFIX: &'static str = "[StatusCompositor]";
    const CHILD_FLAG: &'static str = CHILD_FLAG;
    const TERMINATION_CODE: u32 = 0x5354_4701;
    const INITIALLY_DESIRED: bool = true;

    fn shutdown_command() -> HostCommand {
        HostCommand::Shutdown
    }

    fn request_restart() {
        super::request_restart();
    }

    fn read_events(stdout: Output, generation: u64) {
        super::read_events(stdout, generation);
    }

    fn initial_commands() -> Vec<HostCommand> {
        vec![HostCommand::Snapshot {
            scene: super::SNAPSHOT.lock().unwrap().clone(),
        }]
    }
}

pub(in crate::overlay::status_compositor) fn shutdown_for_exit() {
    SUPERVISOR.shutdown_for_exit();
}
