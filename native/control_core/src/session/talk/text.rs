//! Silent sessions share the planner, dispatch and result lifecycle with voice.
//! There is no Live connection, idle screen polling or audio loop.

use super::super::project::Move;
use super::{Note, POLL_TIMEOUT, PROJECT, Talk};
use crate::host::Cancel;
use crate::types::Stopped;
use std::sync::mpsc::{Receiver, RecvTimeoutError};

impl Talk {
    pub(super) fn valid_command(&self, goal_id: Option<u64>, text: &str) -> Option<String> {
        let text = text.trim();
        if text.is_empty() {
            if let Some(id) = goal_id {
                self.host
                    .runtime
                    .notify_task_finished(Some(id), "stopped", "empty");
            }
            return None;
        }
        if text.chars().count() > self.max_command_chars {
            self.host.runtime.notify_user(
                "warning",
                &format!(
                    "Command is longer than {} characters.",
                    self.max_command_chars
                ),
            );
            if let Some(id) = goal_id {
                self.host
                    .runtime
                    .notify_task_finished(Some(id), "problem", "command too long");
            }
            return None;
        }
        crate::trace::input("typed");
        crate::trace::text("typed", text);
        Some(text.to_string())
    }

    pub(crate) fn run_text(&mut self, notes: &Receiver<Note>, cancel: &Cancel) {
        crate::trace_event!("event=session_ready mode=text_only");
        while !cancel.is_set() {
            self.refresh_orb();
            match notes.recv_timeout(POLL_TIMEOUT) {
                Ok(note) => {
                    self.text_note(note);
                    continue;
                }
                Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => {}
            }
            self.check_takeover();
            while let Some(report) = self.host.hands.next_report() {
                if report.tool == PROJECT {
                    self.record_report(&report);
                    self.project.reported(report);
                }
            }
            if cancel.is_set() {
                break;
            }
            match self.project.next() {
                Some(Move::Act(round)) => self.dispatch_round(*round),
                Some(Move::Tell(told)) => {
                    self.record_result(&told, true);
                    self.host.stage.set_job(None);
                    self.job = None;
                }
                None => {}
            }
        }
    }

    pub(super) fn text_note(&mut self, note: Note) {
        match note {
            Note::Typed { goal_id, text } => {
                let Some(goal) = self.valid_command(goal_id, &text) else {
                    return;
                };
                if self.is_busy() || self.running_goal_id.is_some() {
                    self.retire(Stopped::Withdrawn);
                }
                self.host.stage.clear_marks();
                self.name_job(Some(&goal));
                self.requests.add(&goal);
                self.start_core_with_goal(String::new(), goal, goal_id);
            }
            Note::StopActing => self.retire(Stopped::PressedStop),
            Note::Takeover(why) => self.retire(why),
            Note::Event(text) => {
                let (win, url) = self.current_context_meta();
                self.memory.record_event(
                    self.host.runtime.now_hhmmss(),
                    "event",
                    &text,
                    &win,
                    url.as_deref(),
                );
            }
            Note::MicPcm(_) | Note::SetSwitches { .. } | Note::SwitchEar | Note::SwitchVoice => {}
        }
    }
}
