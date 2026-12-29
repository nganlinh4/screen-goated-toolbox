//! The latest text-only command stays visible independently of job titles,
//! speech captions, drawing clears and WebView reloads.

use serde_json::json;
use sgt_control_core::stage_shared::script_json;

use crate::overlay::computer_control::notice;

#[derive(Default, Debug, PartialEq, Eq)]
enum Phase {
    #[default]
    Ready,
    Running,
    Done,
    NeedsInput,
    Stopped,
    Failed,
    Unverified,
}

#[derive(Default)]
pub(super) struct Command {
    gui_only: bool,
    id: u64,
    phase: Phase,
    detail: String,
}

impl Command {
    pub(super) fn new(gui_only: bool) -> Self {
        Self {
            gui_only,
            ..Self::default()
        }
    }

    pub(super) fn begin(&mut self) -> u64 {
        self.id += 1;
        self.phase = Phase::Running;
        self.detail.clear();
        self.id
    }

    pub(super) fn finish(&mut self, id: u64, status: &str, summary: &str) -> bool {
        if id != self.id || self.phase != Phase::Running {
            return false;
        }
        self.phase = match status {
            "done" => Phase::Done,
            "needs_user" => Phase::NeedsInput,
            "stopped" => Phase::Stopped,
            "problem" | "failed" => Phase::Failed,
            _ => Phase::Unverified,
        };
        let summary = summary.trim();
        if summary != status {
            self.detail = summary.chars().take(240).collect();
        }
        true
    }

    pub(super) fn end(&mut self, failed: bool) -> bool {
        self.finish(self.id, if failed { "problem" } else { "stopped" }, "")
    }

    pub(super) fn script(command: Option<&Self>) -> String {
        let Some(command) = command else {
            return "Stage.command(null);".into();
        };
        let words = notice::words();
        let (state, label) = match command.phase {
            Phase::Ready => ("ready", words.text_ready),
            Phase::Running => ("running", words.command_running),
            Phase::Done => ("done", words.command_done),
            Phase::NeedsInput => ("needs-input", words.command_needs_user),
            Phase::Stopped => ("stopped", words.command_stopped),
            Phase::Failed => ("failed", words.command_problem),
            Phase::Unverified => ("unverified", words.command_unverified),
        };
        let value = json!({
            "id": command.id, "mode": if command.gui_only { words.gui_only } else { words.text_only_mode }, "state": state,
            "label": label, "detail": command.detail,
        });
        format!("Stage.command({});", script_json(&value))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_first_matching_terminal_report_can_replace_running() {
        let mut command = Command::default();
        assert!(!command.finish(0, "done", ""));
        assert_eq!(command.begin(), 1);
        assert_eq!(command.begin(), 2);
        assert!(!command.finish(1, "stopped", "superseded"));
        assert_eq!(command.phase, Phase::Running);
        assert!(command.finish(2, "done", "result"));
        assert!(!command.finish(2, "problem", ""));
        assert!(!command.end(true));
        assert_eq!(command.phase, Phase::Done);
        assert_eq!(command.detail, "result");
        assert_eq!(command.begin(), 3);
        assert!(command.detail.is_empty());
    }

    #[test]
    fn unknown_results_and_teardown_never_report_success() {
        let mut command = Command::default();
        for (status, phase) in [
            ("needs_user", Phase::NeedsInput),
            ("problem", Phase::Failed),
            ("stopped", Phase::Stopped),
            ("unverified", Phase::Unverified),
            ("unknown", Phase::Unverified),
        ] {
            let id = command.begin();
            assert!(command.finish(id, status, ""));
            assert_eq!(command.phase, phase);
        }
        command.begin();
        assert!(command.end(false));
        assert_eq!(command.phase, Phase::Stopped);
        command.begin();
        assert!(command.end(true));
        assert_eq!(command.phase, Phase::Failed);
    }
}
