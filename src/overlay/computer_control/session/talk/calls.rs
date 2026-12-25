//! Voice front-end tool dispatch (`act`, `keep_scrolling`, `watch`,
//! `recall_history`, `end_session`) and Action Core execution bridge.

use std::time::Instant;

use anyhow::Result;

use super::super::ear;
use super::super::project::{Move, Task, Told, keep_end};
use super::super::wire;
use super::{Event, PROJECT, PendingReflex, REFLEX, ReflexInput, Talk};
use crate::api::gemini_live::ready_session::ReadyLiveSession;
use crate::api::gemini_live::server_frame::LiveFunctionCall;
use crate::overlay::computer_control::hands::input::Direction;
use crate::overlay::computer_control::hands::reins::Stopped;
use crate::overlay::computer_control::hands::{Job, Report, Work};
use crate::overlay::computer_control::steps::{Action, Plan, Step, Target};
use crate::overlay::computer_control::{diary, lifecycle, stage, trace};
use crate::win_raii::lock_unpoisoned;

const MOST_TOLD_CHARS: usize = 2_000;
const MOST_HISTORY_CHARS: usize = 1_200;
const RECENT_EVENTS: usize = 6;
/// Without a label the beginning of the goal names the work.
const MOST_LABEL_CHARS: usize = 40;

impl Talk {
    pub(super) fn take_call(
        &mut self,
        live: &mut ReadyLiveSession,
        call: LiveFunctionCall,
    ) -> Result<()> {
        trace::event!(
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
        if self.ignoring {
            trace::event!("event=tool_skipped reason=ignored_speech");
            let problem = "That was not said to you. Do nothing and stay silent.";
            return self.send(live, &wire::answered(&call.id, &call.name, Some(problem)));
        }
        match call.name.as_str() {
            "act" => self.start_act(live, call),
            "keep_scrolling" => self.start_keep_scrolling(live, call),
            "watch" => {
                let screen = lock_unpoisoned(&self.shown)
                    .as_ref()
                    .map(|shown| shown.screen);
                let order = self.watch.order(&call.args, screen);
                trace::event!("event=watch accepted={}", order.is_ok());
                if self.mouth.is_speaking() || !self.said.is_empty() {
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
                trace::event!("event=recall_history ok={}", recalled.is_ok());
                let message = match recalled {
                    Ok(res) => {
                        wire::answer_with_frames(&call.id, &call.name, &res.summary, &res.frames)
                    }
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
                trace::event!(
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
    fn start_act(&mut self, live: &mut ReadyLiveSession, call: LiveFunctionCall) -> Result<()> {
        let goal = call.args["goal"].as_str().unwrap_or_default().trim();
        let goal = goal.to_string();
        let is_gathering = call.args["mode"] == "gather";
        if goal.is_empty() && (!is_gathering || self.is_busy()) {
            let problem = wire::answered(&call.id, &call.name, Some("goal is missing"));
            return self.send(live, &problem);
        }
        if let Some(told) = self.project.ended() {
            self.tell_of_project(live, told)?;
        }
        if self.project.is_gathering() || self.pending_reflex.is_some() {
            trace::event!("event=handoff reason=queued");
            self.waiting.push_back(goal);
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
        self.activity.track(&call.id, "act", true);
        self.start_core(call.id, goal);
        Ok(())
    }

    /// Without a waiting `call` the result is told as an event.
    fn start_core(&mut self, call: String, goal: String) {
        trace::event!("event=handoff reason=action_core");
        let task = Task {
            call,
            goal,
            context: self.core_context(),
            begun: self.activity.interrupted.take(),
        };
        self.hands.reins().begin_task();
        self.project.start(task, None);
        lifecycle::thinking();
    }

    fn extend_act(
        &mut self,
        live: &mut ReadyLiveSession,
        call: LiveFunctionCall,
        goal: &str,
    ) -> Result<()> {
        trace::event!("event=handoff reason=joined_running_task");
        self.hush();
        self.said.clear();
        self.name_job(call.args["job"].as_str());
        let before = self
            .project
            .extend(call.id.clone(), goal, self.core_context());
        self.activity.track(&call.id, "act", true);
        if let Some(before) = before
            && self.activity.finish(&before)
        {
            live.send_json(&wire::answer(&before, "act", &wire::joined()))?;
        }
        lifecycle::thinking();
        Ok(())
    }

    fn start_gathering(
        &mut self,
        live: &mut ReadyLiveSession,
        call: LiveFunctionCall,
    ) -> Result<()> {
        let has_bad_count = call
            .args
            .get("count")
            .is_some_and(|count| count.as_u64().is_none_or(|count| count == 0));
        if self.requests.told().is_empty() || has_bad_count {
            let problem = "Gather requires a current user request. Omit count unless a positive exact size is required.";
            return self.send(live, &wire::answered(&call.id, &call.name, Some(problem)));
        }
        trace::event!("event=handoff reason=gather");
        stage::clear_marks();
        self.hush();
        self.said.clear();
        self.activity.track(&call.id, "act", true);
        self.name_job(call.args["job"].as_str());
        let begun = self.activity.interrupted.take();
        if begun.is_some() {
            trace::event!("event=progress_retained");
        }
        let task = Task {
            call: call.id,
            goal: self.requests.told(),
            context: String::new(),
            begun,
        };
        self.hands.reins().begin_task();
        self.project.start(task, Some(&call.args));
        lifecycle::thinking();
        Ok(())
    }

    /// Continuous scrolling makes room for whatever comes next.
    fn end_scrolling(&mut self, live: &mut ReadyLiveSession) -> Result<()> {
        if !self.hands.is_busy() {
            return Ok(());
        }
        let pending = self.activity.drain_attached();
        self.hands.retire(Stopped::UserSpoke);
        self.reports.clear();
        self.activity.follow_up = false;
        if !pending.is_empty() {
            live.send_json(&wire::stopped_calls(&pending))?;
        }
        Ok(())
    }

    /// The latest words and actions, which a goal may refer to.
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
        live: &mut ReadyLiveSession,
        call: LiveFunctionCall,
    ) -> Result<()> {
        if self.project.is_busy() || self.pending_reflex.is_some() {
            trace::event!("event=tool_skipped reason=project_active");
            let answer = wire::answer(&call.id, &call.name, &wire::hands_are_taken());
            return self.send(live, &answer);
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
        stage::clear_marks();
        self.name_job(call.args["job"].as_str().or(Some("Scrolling")));
        self.activity.track(&call.id, &call.name, true);
        self.hands.reins().begin_task();
        self.hands.submit(Job {
            call: call.id,
            tool: call.name,
            work: Work::Steps(plan),
        });
        Ok(())
    }

    /// Tell the model how its work went, once all of it is over.
    pub(super) fn pass_on_reports(&mut self, live: &mut ReadyLiveSession) -> Result<()> {
        if self.steering() {
            self.project.reports_wait();
            return Ok(());
        }
        while let Some(report) = self.hands.next_report() {
            diary::note("did", || report.answer.to_string());
            if let Some(view) = &report.view {
                self.last_view = Some(view.clone());
                let win = view
                    .snapshot
                    .windows
                    .first()
                    .map(String::as_str)
                    .unwrap_or_default();
                self.memory.record_frame("tool_view", win, &view.jpeg);
            }
            let (win, url) = self.current_context_meta();
            self.memory.record_event(
                "tool",
                &format!("{}: {}", report.tool, wire::outcome(&report.answer)),
                &win,
                url.as_deref(),
            );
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
            self.requests.worked(job, &wire::outcome(&report.answer));
            self.reports.push(report);
        }
        if self.hands.is_busy() || self.reports.is_empty() {
            return Ok(());
        }
        lifecycle::thinking();
        let mut reports = std::mem::take(&mut self.reports);
        reports.retain(|report| self.activity.finish(&report.call));
        if reports.is_empty() {
            self.activity.clear_follow_up_if_idle(self.is_busy());
            return Ok(());
        }
        self.activity.clear_follow_up_if_idle(self.is_busy());
        if self.mouth.is_speaking() || !self.said.is_empty() {
            self.hush();
            self.said.clear();
        }
        self.send(live, &wire::done(reports, &self.requests.reminder()))
    }

    fn finish_reflex(
        &mut self,
        live: &mut ReadyLiveSession,
        reflex: PendingReflex,
        report: Report,
    ) -> Result<()> {
        self.requests
            .worked(&reflex.summary, &wire::outcome(&report.answer));
        let note = format!(
            "[Already executed for the user: {}. Verified result: {} Do not repeat this action. \
             Answer the user concisely from this verified result, or call act only if additional \
             steps are still needed.]",
            reflex.summary, report.answer
        );
        match reflex.input {
            ReflexInput::Voice(audio) => {
                if let Some(view) = report.view {
                    self.send_view(live, view)?;
                }
                live.send_json(&wire::context(&note))?;
                self.owes_reply = Some(Instant::now());
                self.replying = true;
                lifecycle::thinking();
                live.send_audio_pcm(&audio, ear::RATE)?;
                live.end_audio_stream()?;
            }
            ReflexInput::Typed(text) => {
                let combined = format!("{note}\nUser wrote: {text}");
                self.send(live, &wire::typed(&combined, report.view.as_ref()))?;
                self.replying = true;
                lifecycle::thinking();
            }
        }
        Ok(())
    }

    pub(super) fn name_job(&mut self, job: Option<&str>) {
        if let Some(job) = job.map(str::trim).filter(|job| !job.is_empty()) {
            let label: String = job.chars().take(MOST_LABEL_CHARS).collect();
            stage::job(Some(&label));
            self.job = Some(label);
        }
    }

    pub(super) fn pass_on_project(&mut self, live: &mut ReadyLiveSession) -> Result<()> {
        // Nothing begins while the user talks.
        if self.steering() || (self.utterance.open && !self.utterance.for_us) {
            return Ok(());
        }
        match self.project.next() {
            Some(Move::Act(round)) => {
                if let Some(view) = round.view {
                    self.now_shown(&view);
                }
                if matches!(
                    round.work,
                    Work::Steps(_)
                        | Work::Batch(_)
                        | Work::Window(_)
                        | Work::OpenUrl(_)
                        | Work::System(_)
                ) {
                    stage::clear_marks();
                }
                self.name_job(Some(&round.job));
                trace::event!("event=core_dispatch tool={}", round.tool);
                self.hands.submit(Job {
                    call: PROJECT.to_string(),
                    tool: PROJECT.to_string(),
                    work: round.work,
                });
                Ok(())
            }
            Some(Move::Tell(told)) => self.tell_of_project(live, *told),
            None => {
                if !self.is_busy()
                    && let Some(goal) = self.waiting.pop_front()
                {
                    self.name_job(Some(&goal));
                    self.start_core(String::new(), goal);
                }
                Ok(())
            }
        }
    }

    fn tell_of_project(&mut self, live: &mut ReadyLiveSession, told: Told) -> Result<()> {
        trace::event!(
            "event=project_result status={}",
            trace::status(&told.answer)
        );
        diary::note("project", || told.answer.to_string());
        if told.answer["status"] == "done"
            && told.answer["gathered"] == true
            && let Some(result) = told.answer["result"].as_str()
        {
            stage::result(result);
            trace::event!("event=answer_queued chars={}", result.chars().count());
        }
        if let Some(view) = &told.view {
            self.last_view = Some(view.clone());
        }
        self.requests.worked(
            self.job.as_deref().unwrap_or_default(),
            &wire::outcome(&told.answer),
        );
        if !self.activity.finish(&told.call) {
            self.activity.clear_follow_up_if_idle(self.is_busy());
            // The call that asked for it is gone, but the user still waits.
            self.events.push_back(Event {
                text: format!("The work you started has ended: {}", told.answer),
                asks: false,
            });
            return Ok(());
        }
        self.activity.clear_follow_up_if_idle(self.is_busy());
        lifecycle::thinking();
        let report = Report {
            call: told.call,
            tool: "act".to_string(),
            answer: told.answer,
            view: told.view,
            extra_frames: Vec::new(),
        };
        if self.mouth.is_speaking() || !self.said.is_empty() {
            self.hush();
            self.said.clear();
        }
        self.send(live, &wire::done(vec![report], &self.requests.told()))
    }
}
