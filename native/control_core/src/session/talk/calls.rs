//! Voice front-end tool dispatch (`act`, `keep_scrolling`, `watch`,
//! `recall_history`, `end_session`) and Action Core execution bridge.

use std::time::Instant;

use anyhow::Result;

use super::super::project::{Move, Round, Task, Told, keep_end};
use super::super::{ear_rate, wire};
use super::{Event, PROJECT, PendingReflex, REFLEX, ReflexInput, Talk};
use crate::host::{HostLiveSocket, LiveFunctionCall};
use crate::key::Direction;
use crate::steps::{Action, Plan, Step, Target};
use crate::types::{Job, Report, Stopped, Work};
use crate::{diary, trace, trace_event};

const MOST_TOLD_CHARS: usize = 2_000;
const MOST_HISTORY_CHARS: usize = 1_200;
const RECENT_EVENTS: usize = 6;
/// Without a label the beginning of the goal names the work.
const MOST_LABEL_CHARS: usize = 40;

impl Talk {
    pub(crate) fn take_call(
        &mut self,
        live: &mut dyn HostLiveSocket,
        call: LiveFunctionCall,
    ) -> Result<()> {
        trace_event!(
            "event=tool tool={} busy={}",
            trace::tool_name(&call.name),
            self.works()
        );
        trace::capture_json(
            "tool_call",
            serde_json::json!({ "id": call.id, "name": call.name, "args": call.args }),
        );
        diary::note("call", || format!("{} {}", call.name, call.args));
        self.turn_acted = true;
        self.meanings.forget_stalled();
        self.resume_stalled_goal_for_call();
        if self.ignoring {
            trace_event!("event=tool_skipped reason=ignored_speech");
            let problem = "That was not said to you. Do nothing and stay silent.";
            return self.send(live, &wire::answered(&call.id, &call.name, Some(problem)));
        }
        match call.name.as_str() {
            "act" => self.start_act(live, call),
            "keep_scrolling" => self.start_keep_scrolling(live, call),
            "watch" => {
                let screen = self
                    .shown
                    .lock()
                    .ok()
                    .and_then(|slot| slot.as_ref().map(|s| s.screen));
                let order = self.watch.order(&call.args, screen);
                trace_event!("event=watch accepted={}", order.is_ok());
                if self.host.orb_audio.is_speaking() || !self.said.is_empty() {
                    self.hush();
                    self.said.clear();
                }
                let message = match order {
                    Ok(answer) => wire::answer(&call.id, &call.name, &answer),
                    Err(problem) => wire::answered(&call.id, &call.name, Some(&problem)),
                };
                self.send(live, &message)
            }
            "recall_history" => {
                let recalled = self.memory.recall(&call.args);
                trace_event!("event=recall_history ok={}", recalled.is_ok());
                let message = match recalled {
                    Ok(entries) => wire::answer(&call.id, &call.name, &entries),
                    Err(problem) => wire::answered(&call.id, &call.name, Some(&problem)),
                };
                self.send(live, &message)
            }
            "end_session" => self.send(
                live,
                &wire::answered(
                    &call.id,
                    &call.name,
                    Some("Dismissal requires a direct user request."),
                ),
            ),
            other => {
                trace_event!(
                    "event=tool_rejected tool={} reason=unknown_tool",
                    trace::tool_name(other)
                );
                let problem = format!("unknown tool {other:?}; call act with the user's goal");
                self.send(live, &wire::answered(&call.id, &call.name, Some(&problem)))
            }
        }
    }

    /// A goal starts a task, joins the running one, or waits for its end. The
    /// user's words are never dropped.
    fn start_act(&mut self, live: &mut dyn HostLiveSocket, call: LiveFunctionCall) -> Result<()> {
        let goal = call.args["goal"].as_str().unwrap_or_default().trim();
        let goal = goal.to_string();
        let is_gathering = call.args["mode"] == "gather";
        if goal.is_empty() && (!is_gathering || self.is_busy()) {
            return self.send(
                live,
                &wire::answered(&call.id, &call.name, Some("goal is missing")),
            );
        }
        if let Some(told) = self.project.ended() {
            self.tell_of_project(live, told)?;
        }
        if self.project.is_gathering() || self.pending_reflex.is_some() {
            trace_event!("event=handoff reason=queued");
            let goal_id = self.take_live_goal_id();
            self.waiting.push_back((goal_id, goal));
            return self.send(live, &wire::answer(&call.id, &call.name, &wire::queued()));
        }
        if self.project.is_busy() {
            return self.extend_act(live, call, &goal);
        }
        self.end_scrolling(live)?;
        if is_gathering {
            return self.start_gathering(live, call);
        }
        self.hush();
        self.said.clear();
        self.name_job(call.args["job"].as_str().or(Some(&goal)));
        self.activity.track(&call.id, "act");
        let goal_id = self.take_live_goal_id();
        self.start_core_with_goal(call.id, goal, goal_id);
        Ok(())
    }

    pub(super) fn start_core_with_goal(
        &mut self,
        call: String,
        goal: String,
        goal_id: Option<u64>,
    ) {
        trace_event!("event=handoff reason=action_core");
        self.running_goal_id = goal_id;
        self.running_goal_superseded = false;
        let task = Task {
            call,
            goal,
            context: self.core_context(),
            begun: self.activity.interrupted.take(),
        };
        self.host.hands.begin_task();
        self.project.start(task, None);
        self.set_orb_thinking();
    }

    fn extend_act(
        &mut self,
        live: &mut dyn HostLiveSocket,
        call: LiveFunctionCall,
        goal: &str,
    ) -> Result<()> {
        trace_event!("event=handoff reason=joined_running_task");
        if self.running_goal_id.is_none()
            && let Some(new_id) = self.take_live_goal_id()
        {
            self.running_goal_id = Some(new_id);
            self.running_goal_superseded = false;
        }
        self.hush();
        self.said.clear();
        self.name_job(call.args["job"].as_str());
        let before = self
            .project
            .extend(call.id.clone(), goal, self.core_context());
        self.activity.track(&call.id, "act");
        if let Some(before) = before
            && self.activity.finish(&before)
        {
            live.send_text(&wire::answer(&before, "act", &wire::joined()).to_string())?;
        }
        self.set_orb_thinking();
        Ok(())
    }

    fn start_gathering(
        &mut self,
        live: &mut dyn HostLiveSocket,
        call: LiveFunctionCall,
    ) -> Result<()> {
        let has_bad_count = call
            .args
            .get("count")
            .is_some_and(|count| count.as_u64().is_none_or(|c| c == 0));
        if self.requests.told().is_empty() || has_bad_count {
            let problem = "Gather requires a current user request. Omit count unless a positive exact size is required.";
            return self.send(live, &wire::answered(&call.id, &call.name, Some(problem)));
        }
        trace_event!("event=handoff reason=gather");
        self.host.stage.clear_marks();
        self.hush();
        self.said.clear();
        self.activity.track(&call.id, "act");
        self.name_job(call.args["job"].as_str());
        let begun = self.activity.interrupted.take();
        if begun.is_some() {
            trace_event!("event=progress_retained");
        }
        let task = Task {
            call: call.id,
            goal: self.requests.told(),
            context: String::new(),
            begun,
        };
        self.running_goal_id = self.take_live_goal_id();
        self.running_goal_superseded = false;
        self.host.hands.begin_task();
        self.project.start(task, Some(&call.args));
        self.set_orb_thinking();
        Ok(())
    }

    fn end_scrolling(&mut self, live: &mut dyn HostLiveSocket) -> Result<()> {
        if !self.host.hands.is_busy() {
            return Ok(());
        }
        let pending = self.activity.drain_attached();
        self.host.hands.retire(Stopped::UserSpoke);
        self.reports.clear();
        self.activity.follow_up = false;
        if !pending.is_empty() {
            live.send_text(&wire::stopped_calls(&pending).to_string())?;
        }
        Ok(())
    }

    fn core_context(&self) -> String {
        let parts = [
            keep_end(&self.requests.told(), MOST_TOLD_CHARS),
            match self.requests.history() {
                done if done.is_empty() => done,
                done => format!("Finished lately: {}", keep_end(&done, MOST_HISTORY_CHARS)),
            },
            match self.memory.recent_digest(RECENT_EVENTS) {
                recent if recent.is_empty() => recent,
                recent => format!("Latest events, newest last:\n{recent}"),
            },
        ];
        parts
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn start_keep_scrolling(
        &mut self,
        live: &mut dyn HostLiveSocket,
        call: LiveFunctionCall,
    ) -> Result<()> {
        if self.project.is_busy() || self.pending_reflex.is_some() {
            trace_event!("event=tool_skipped reason=project_active");
            return self.send(
                live,
                &wire::answer(&call.id, &call.name, &wire::hands_are_taken()),
            );
        }
        let direction = match call.args["direction"].as_str().unwrap_or("down") {
            "up" => Direction::Up,
            "down" => Direction::Down,
            "left" => Direction::Left,
            "right" => Direction::Right,
            other => {
                let problem = format!("{other:?} is not a direction (use up, down, left, right)");
                return self.send(live, &wire::answered(&call.id, &call.name, Some(&problem)));
            }
        };
        let speed = call
            .args
            .get("amount")
            .and_then(serde_json::Value::as_f64)
            .map(|n| n as i64)
            .unwrap_or(3)
            .clamp(1, 10) as u32;
        let plan = Plan {
            app: None,
            steps: vec![Step {
                action: Action::KeepScrolling { direction, speed },
                target: Target::default(),
                is_optional: false,
            }],
        };
        self.end_scrolling(live)?;
        self.host.stage.clear_marks();
        self.name_job(call.args["job"].as_str().or(Some("Scrolling")));
        self.activity.track(&call.id, &call.name);
        self.host.hands.begin_task();
        let goal = call.args["job"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| {
                format!(
                    "keep scrolling {}",
                    call.args["direction"].as_str().unwrap_or("down")
                )
            });
        self.host.hands.submit(Job {
            call: call.id,
            tool: call.name,
            goal,
            work: Work::Steps(plan),
            rejected_targets: Vec::new(),
            pre_vet_answered: false,
            changes_state: false,
            resolved_doubted: false,
        });
        Ok(())
    }

    pub(super) fn record_report(&mut self, report: &Report) -> String {
        diary::note("did", || report.answer.to_string());
        if let Some(view) = &report.view {
            self.last_view = Some(view.clone());
        }
        let (win, url) = self.current_context_meta();
        let outcome = wire::outcome(&report.answer);
        self.memory.record_event(
            self.host.runtime.now_hhmmss(),
            "tool",
            &format!("{}: {outcome}", report.tool),
            &win,
            url.as_deref(),
        );
        outcome
    }

    pub(crate) fn pass_on_reports(&mut self, live: &mut dyn HostLiveSocket) -> Result<()> {
        if self.steering() {
            self.project.reports_wait();
            return Ok(());
        }
        while let Some(report) = self.host.hands.next_report() {
            let outcome = self.record_report(&report);
            if report.tool == REFLEX {
                if let Some(reflex) = self.pending_reflex.take() {
                    self.finish_reflex(live, reflex, report)?;
                }
                continue;
            }
            if report.tool == PROJECT {
                self.project.reported(report);
                continue;
            }
            let job = self.job.as_deref().unwrap_or_default();
            self.requests.worked(job, &outcome);
            self.requests.note_act_summary(&outcome);
            self.reports.push(report);
        }
        if self.host.hands.is_busy() || self.reports.is_empty() {
            return Ok(());
        }
        self.set_orb_thinking();
        let mut reports = std::mem::take(&mut self.reports);
        reports.retain(|report| self.activity.finish(&report.call));
        if reports.is_empty() {
            self.activity.clear_follow_up_if_idle(self.is_busy());
            return Ok(());
        }
        self.activity.clear_follow_up_if_idle(self.is_busy());
        if self.host.orb_audio.is_speaking() || !self.said.is_empty() {
            self.hush();
            self.said.clear();
        }
        self.send(live, &wire::done(reports, &self.requests.reminder()))
    }

    pub(super) fn finish_reflex(
        &mut self,
        live: &mut dyn HostLiveSocket,
        reflex: PendingReflex,
        report: Report,
    ) -> Result<()> {
        let outcome = wire::outcome(&report.answer);
        let status = report.answer["status"].as_str().unwrap_or("unknown");
        let goal_id = self.running_goal_id.take();
        let was_superseded = std::mem::take(&mut self.running_goal_superseded);
        if goal_id.is_some() || !was_superseded {
            self.host
                .runtime
                .notify_task_finished(goal_id, status, &outcome);
        }
        self.requests.worked(&reflex.summary, &outcome);
        self.requests.note_act_summary(&outcome);
        let note = format!(
            "[Already executed for the user: {}. Verified result: {} Do not repeat this action. \
             Answer the user concisely from this verified result, or call act only if additional \
             steps are still needed.]",
            reflex.summary, report.answer
        );
        match reflex.input {
            ReflexInput::Voice(audio) => {
                live.send_text(&wire::context(&note).to_string())?;
                self.owes_reply = Some(Instant::now());
                self.replying = true;
                self.live_turn_in_flight = true;
                self.set_orb_thinking();
                live.send_text(&wire::audio_pcm(&audio, ear_rate()).to_string())?;
                live.send_text(&wire::audio_stream_end().to_string())?;
            }
            ReflexInput::Typed(text) => {
                let combined = format!("{note}\nUser wrote: {text}");
                self.send_words(live, &wire::typed(&combined))?;
                self.set_orb_thinking();
            }
        }
        Ok(())
    }

    pub(crate) fn name_job(&mut self, job: Option<&str>) {
        if let Some(job) = job.map(str::trim).filter(|job| !job.is_empty()) {
            let label: String = job.chars().take(MOST_LABEL_CHARS).collect();
            self.host.stage.set_job(Some(&label));
            self.job = Some(label);
        }
    }

    pub(super) fn dispatch_round(&mut self, round: Round) {
        if let Some(view) = round.view {
            self.now_shown(&view);
        }
        if matches!(
            round.work,
            Work::Steps(_) | Work::Batch(_) | Work::OpenUrl(_) | Work::System(_)
        ) {
            self.host.stage.clear_marks();
        }
        self.name_job(Some(&round.job));
        trace_event!("event=core_dispatch tool={}", round.tool);
        self.host.hands.submit(Job {
            call: PROJECT.to_string(),
            tool: PROJECT.to_string(),
            goal: round.goal,
            work: round.work,
            rejected_targets: round.rejected_targets,
            pre_vet_answered: round.pre_vet_answered,
            changes_state: round.changes_state,
            resolved_doubted: round.resolved_doubted,
        });
    }

    pub(super) fn record_result(&mut self, told: &Told, show_result: bool) {
        trace_event!(
            "event=project_result status={}",
            trace::status(&told.answer)
        );
        diary::note("project", || told.answer.to_string());
        if told.answer["status"] == "done"
            && told.answer["gathered"] == true
            && let Some(result) = told.answer["result"].as_str()
        {
            self.host.stage.set_result(result);
            trace_event!("event=answer_queued chars={}", result.chars().count());
        }
        if let Some(view) = &told.view {
            self.last_view = Some(view.clone());
        }
        let status = told.answer["status"].as_str().unwrap_or("unknown");
        let outcome = told.answer["result"]
            .as_str()
            .filter(|value| show_result && status == "done" && !value.trim().is_empty())
            .map_or_else(|| wire::outcome(&told.answer), str::to_owned);
        let goal_id = self.running_goal_id.take();
        let was_superseded = std::mem::take(&mut self.running_goal_superseded);
        if goal_id.is_some() || !was_superseded {
            self.host
                .runtime
                .notify_task_finished(goal_id, status, &outcome);
        }
        self.requests
            .worked(self.job.as_deref().unwrap_or_default(), &outcome);
        self.requests.note_act_summary(&outcome);
    }

    pub(crate) fn pass_on_project(&mut self, live: &mut dyn HostLiveSocket) -> Result<()> {
        if self.steering() || (self.utterance.open && !self.utterance.for_us) {
            return Ok(());
        }
        match self.project.next() {
            Some(Move::Act(round)) => {
                self.dispatch_round(*round);
                Ok(())
            }
            Some(Move::Tell(told)) => self.tell_of_project(live, *told),
            None => {
                if !self.is_busy()
                    && let Some((goal_id, goal)) = self.waiting.pop_front()
                {
                    self.name_job(Some(&goal));
                    self.start_core_with_goal(String::new(), goal, goal_id);
                }
                Ok(())
            }
        }
    }

    pub(super) fn tell_of_project(
        &mut self,
        live: &mut dyn HostLiveSocket,
        told: Told,
    ) -> Result<()> {
        self.record_result(&told, false);
        if !self.activity.finish(&told.call) {
            self.activity.clear_follow_up_if_idle(self.is_busy());
            self.events.push_back(Event {
                text: format!("The work you started has ended: {}", told.answer),
                asks: false,
            });
            return Ok(());
        }
        self.activity.clear_follow_up_if_idle(self.is_busy());
        self.set_orb_thinking();
        let report = Report {
            call: told.call,
            tool: "act".to_string(),
            answer: told.answer,
            view: told.view,
            pictures: Vec::new(),
            resolved_targets: Vec::new(),
            from_url: None,
            to_url: None,
            new_tab: false,
        };
        if self.host.orb_audio.is_speaking() || !self.said.is_empty() {
            self.hush();
            self.said.clear();
        }
        self.send(live, &wire::done(vec![report], &self.requests.told()))
    }
}
