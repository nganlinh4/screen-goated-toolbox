//! The turns of the conversation, across reconnects.

mod calls;
mod continuity;
#[cfg(test)]
mod goal_round4_tests;
#[cfg(test)]
mod goal_tests;
mod listening;
mod output;
#[cfg(test)]
mod tests;

use std::collections::VecDeque;
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::Result;
use serde_json::Value;

use super::ear_rate;
use super::lifecycle;
use super::lookout::Lookout;
use super::meaning::Meanings;
use super::memory::Memory;
use super::project::Project;
use super::requests::Requests;
use super::stall::Stall;
use super::watch::Watch;
use super::{Note, SessionInputs, Shown, wire};
use crate::ear::{Ear, Hearing};
use crate::host::{Cancel, Host, HostLiveSocket, LivePoll, LiveTransportError};
use crate::judge::Judge;
use crate::trace_event;
use crate::types::{Report, Stopped, View};
use continuity::{Activity, PendingGoal};
use listening::Utterance;

/// Words beside the orb stay readable this long after the last one.
pub(crate) const WORDS_STAY_MS: u32 = 4_500;
const HEARD_STAYS_MS: u32 = 2_500;
/// A connection that lasted this long was fine, so another one will be.
const WORKED_FROM: Duration = Duration::from_secs(20);
const REPLY_COMES_WITHIN: Duration = Duration::from_secs(8);
const POLL_TIMEOUT: Duration = Duration::from_millis(8);
/// Steps of a long job.
const PROJECT: &str = "project";
/// Direct Decision 2 reflex action executed before handing verified evidence to Live.
const REFLEX: &str = "reflex";

pub(crate) enum ReflexInput {
    Voice(Vec<i16>),
    Typed(String),
}

pub(crate) struct PendingReflex {
    pub summary: String,
    pub input: ReflexInput,
}

/// Something that happened beside the conversation.
struct Event {
    text: String,
    /// The user wants something done about it. Results only have to be told.
    asks: bool,
}

pub(crate) enum Ending {
    Stopped,
    Reconnect,
}

pub(crate) struct Talk {
    host: Host,
    watch: Watch,
    project: Project,
    /// Goals that came while something ran that they cannot join.
    waiting: VecDeque<(Option<u64>, String)>,
    /// Latest submitted UI goal and its turn-ownership phase.
    pending_goal: Option<PendingGoal>,
    /// Goal id attached to the currently running Project or Reflex task.
    running_goal_id: Option<u64>,
    /// True once the currently running task's UI goal was already notified as superseded.
    running_goal_superseded: bool,
    shown: Arc<Mutex<Option<Shown>>>,
    last_view: Option<View>,
    pending_reflex: Option<PendingReflex>,
    lookout: Lookout,
    ear: Ear,
    hearing: Hearing,
    meanings: Meanings,
    memory: Memory,
    utterance: Utterance,
    /// The latest moment we were surely talked to.
    talked_to_us: Option<Instant>,
    /// Someone talked who did not mean us.
    others_talked: Option<Instant>,
    /// The present reply answers something that was not meant for us.
    ignoring: bool,
    /// Only a fresh user input may dismiss the session. Events are not requests.
    can_dismiss: bool,
    /// Decision 2 directly recognized an end-session request.
    dismiss_requested: bool,
    /// Whether any tool or reflex ran during the current user turn.
    turn_acted: bool,
    /// Whether the one-shot anti-laziness nudge already fired for this turn.
    nudge_used: bool,
    /// What the model knows about downloads of this app.
    told_setup: Option<String>,
    /// The event this turn answers, when it is not something the user said.
    turn_event: Option<String>,
    /// The latest moments, sent ahead when they turn out to lead to a voice.
    lead_in: VecDeque<i16>,
    mic_queue: VecDeque<i16>,
    uploading: bool,
    /// Samples since the voice went quiet.
    lingered: usize,
    events: VecDeque<Event>,
    activity: Activity,
    resume: Option<String>,
    requests: Requests,
    /// Finished work, reported together when the hands come to rest.
    reports: Vec<Report>,
    /// What the user sees the hands work on.
    job: Option<String>,
    said: String,
    last_said: String,
    heard: String,
    /// The model is producing a reply.
    replying: bool,
    /// In-flight server turns (interrupted or superseded) still awaiting `turn_complete`.
    stale_replies_awaiting_complete: usize,
    /// Outgoing UI turns stopped locally by mic takeover, still awaiting `turn_complete`.
    pub(super) stopped_ui_turns_awaiting_complete: usize,
    /// A Live turn has been submitted or started and still awaits `turn_complete`.
    live_turn_in_flight: bool,
    /// Real microphone speech was accepted after a stale turn began draining.
    new_mic_speech_since_stale: bool,
    /// When something was sent that the model has not reacted to yet.
    owes_reply: Option<Instant>,
    connected: Instant,
    /// When the service last heard that we are still here.
    sign_of_life: Instant,
    leaving: bool,
    voice_on: bool,
    ear_on: bool,
    max_command_chars: usize,
}

impl Talk {
    pub(crate) fn new(
        host: Host,
        gemini_key: String,
        inputs: &SessionInputs,
        shown: Arc<Mutex<Option<Shown>>>,
    ) -> Self {
        let decision_model = host.runtime.catalog().decision_model.clone();
        let judge = Judge::new(gemini_key, Arc::clone(&host.transport)).with_model(decision_model);
        let watch = Watch::new(
            judge.clone(),
            Arc::clone(&host.eyes),
            Arc::clone(&host.stage),
            Arc::clone(&host.runtime),
        );
        let project = Project::new(host.clone(), judge.clone());
        let lookout = Lookout::new(Arc::clone(&host.eyes));
        let meanings = Meanings::new(judge, Arc::clone(&host.eyes), Arc::clone(&host.runtime));
        host.stage
            .set_switches(inputs.voice_enabled, inputs.mic_enabled);
        host.orb_audio.set_mic_enabled(inputs.mic_enabled);
        Self {
            host,
            watch,
            project,
            waiting: VecDeque::new(),
            pending_goal: None,
            running_goal_id: None,
            running_goal_superseded: false,
            shown,
            last_view: None,
            pending_reflex: None,
            lookout,
            ear: Ear::new(),
            hearing: Hearing::Quiet,
            meanings,
            memory: Memory::default(),
            utterance: Utterance::default(),
            talked_to_us: None,
            others_talked: None,
            ignoring: false,
            can_dismiss: false,
            dismiss_requested: false,
            turn_acted: false,
            nudge_used: false,
            told_setup: None,
            turn_event: None,
            lead_in: VecDeque::new(),
            mic_queue: VecDeque::new(),
            uploading: false,
            lingered: 0,
            events: VecDeque::new(),
            activity: Activity::default(),
            resume: None,
            requests: Requests::default(),
            reports: Vec::new(),
            job: None,
            said: String::new(),
            last_said: String::new(),
            heard: String::new(),
            replying: false,
            stale_replies_awaiting_complete: 0,
            stopped_ui_turns_awaiting_complete: 0,
            live_turn_in_flight: false,
            new_mic_speech_since_stale: false,
            owes_reply: None,
            connected: Instant::now(),
            sign_of_life: Instant::now(),
            leaving: false,
            voice_on: inputs.voice_enabled,
            ear_on: inputs.mic_enabled,
            max_command_chars: inputs.max_command_chars,
        }
    }

    pub(crate) fn resume_handle(&self) -> Option<&str> {
        self.resume.as_deref()
    }

    pub(crate) fn forget_handle(&mut self) -> bool {
        self.resume.take().is_some()
    }

    pub(crate) fn go_on(
        &mut self,
        live: &mut dyn HostLiveSocket,
        notes: &Receiver<Note>,
        cancel: &Cancel,
    ) -> Result<Ending> {
        trace_event!("event=connected resuming={}", self.resume.is_some());
        if self.resume.is_none() {
            self.activity.detach_all();
            self.told_setup = None;
        }
        self.replying = false;
        self.stale_replies_awaiting_complete = 0;
        self.stopped_ui_turns_awaiting_complete = 0;
        self.live_turn_in_flight = false;
        self.new_mic_speech_since_stale = false;
        self.owes_reply = None;
        self.connected = Instant::now();
        self.sign_of_life = Instant::now();
        self.leaving = false;
        self.uploading = false;
        self.look();
        loop {
            if cancel.is_set() || self.dismiss_requested {
                self.retire(Stopped::Withdrawn);
                self.watch.end();
                self.hush();
                cancel.set();
                return Ok(Ending::Stopped);
            }
            while let Ok(note) = notes.try_recv() {
                self.take_note(live, note)?;
            }
            let mut audio = self.host.orb_audio.take_mic_pcm();
            if !self.mic_queue.is_empty() {
                let mut combined: Vec<i16> = self.mic_queue.drain(..).collect();
                combined.append(&mut audio);
                audio = combined;
            }
            self.listen(live, &audio)?;
            self.stay_connected(live)?;
            self.check_typed(live)?;
            self.check_stalled(live)?;
            self.check_takeover();
            self.take_view();
            self.pass_on_reports(live)?;
            self.pass_on_project(live)?;
            self.tell_setup(live)?;
            self.take_news();
            self.pass_on_events(live)?;
            self.refresh_orb();
            match live.poll(POLL_TIMEOUT)? {
                LivePoll::Frame(frame) => self.take_frame(live, *frame, cancel)?,
                LivePoll::Timeout => {}
                LivePoll::Closed { code, reason } => {
                    let error = anyhow::Error::new(LiveTransportError::PeerClosed { code, reason });
                    if self.connected.elapsed() < WORKED_FROM {
                        return Err(error);
                    }
                    self.host
                        .runtime
                        .log(&format!("[Control] reconnecting after close: {error:#}"));
                    return Ok(Ending::Reconnect);
                }
            }
            if self.leaving && !self.waiting_for_reply() && self.at_rest() {
                return Ok(Ending::Reconnect);
            }
        }
    }

    pub(crate) fn works(&self) -> bool {
        self.host.hands.is_busy() || self.project.is_busy()
    }

    fn waiting_for_reply(&self) -> bool {
        self.owes_reply
            .is_some_and(|since| since.elapsed() < REPLY_COMES_WITHIN)
    }

    fn is_busy(&self) -> bool {
        self.works()
    }

    fn at_rest(&self) -> bool {
        !self.replying
            && !self.is_busy()
            && !self.meanings.pending_text()
            && !self.utterance.open
            && !self.host.orb_audio.is_speaking()
            && self.hearing == Hearing::Quiet
    }

    fn look(&mut self) {
        self.lookout.look();
    }

    fn new_request(&mut self, words: &str) {
        self.can_dismiss = true;
        self.meanings.forget_stalled();
        if !self.is_busy() {
            self.activity.follow_up = false;
        }
        self.requests.add(words);
        self.memory.next_turn();
        let (win, url) = self.current_context_meta();
        self.memory.record_event(
            self.host.runtime.now_hhmmss(),
            "user",
            words,
            &win,
            url.as_deref(),
        );
    }

    fn begin_turn(&mut self) {
        self.turn_acted = false;
        self.nudge_used = false;
        self.turn_event = None;
    }

    pub(crate) fn current_context_meta(&self) -> (String, Option<String>) {
        let win = self
            .last_view
            .as_ref()
            .and_then(|v| v.snapshot.windows.first().map(|w| w.title.clone()))
            .unwrap_or_default();
        let url = self.last_view.as_ref().and_then(|v| v.snapshot.url.clone());
        (win, url)
    }

    fn take_note(&mut self, live: &mut dyn HostLiveSocket, note: Note) -> Result<()> {
        match note {
            Note::MicPcm(samples) => {
                if self.ear_on {
                    let max_queued = ear_rate() as usize * 4;
                    self.mic_queue.extend(samples);
                    let excess = self.mic_queue.len().saturating_sub(max_queued);
                    self.mic_queue.drain(..excess);
                }
            }
            Note::Typed { goal_id, text } => {
                let text = text.trim();
                if text.is_empty() {
                    if let Some(id) = goal_id {
                        self.host
                            .runtime
                            .notify_task_finished(Some(id), "stopped", "empty");
                    }
                    return Ok(());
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
                        self.host.runtime.notify_task_finished(
                            Some(id),
                            "problem",
                            "command too long",
                        );
                    }
                    return Ok(());
                }
                crate::trace::input("typed");
                crate::trace::text("typed", text);
                self.begin_typed(live, goal_id, text.to_string())?;
            }
            Note::Event(text) => self.events.push_back(Event { text, asks: true }),
            Note::StopActing => self.apply_takeover(live, Stopped::PressedStop)?,
            Note::Takeover(reason) => self.apply_takeover(live, reason)?,
            Note::SwitchVoice => self.apply_switches(live, !self.voice_on, self.ear_on)?,
            Note::SwitchEar => self.apply_switches(live, self.voice_on, !self.ear_on)?,
            Note::SetSwitches { voice_on, ear_on } => {
                self.apply_switches(live, voice_on, ear_on)?
            }
        }
        Ok(())
    }

    fn apply_takeover(&mut self, live: &mut dyn HostLiveSocket, reason: Stopped) -> Result<()> {
        self.retire_live(live, reason)?;
        self.owes_reply = None;
        self.replying = false;
        self.live_turn_in_flight = false;
        self.stopped_ui_turns_awaiting_complete = 0;
        self.new_mic_speech_since_stale = false;
        self.watch.end();
        self.stop_listening();
        self.hush();
        self.host.stage.hush_text(0);
        Ok(())
    }

    fn apply_switches(
        &mut self,
        live: &mut dyn HostLiveSocket,
        voice_on: bool,
        ear_on: bool,
    ) -> Result<()> {
        if self.voice_on != voice_on {
            self.voice_on = voice_on;
            trace_event!("event=speaker enabled={voice_on}");
            if !voice_on {
                self.hush();
            }
        }
        if self.ear_on != ear_on {
            self.ear_on = ear_on;
            trace_event!("event=microphone enabled={ear_on}");
            self.host.orb_audio.set_mic_enabled(ear_on);
            self.hearing = Hearing::Quiet;
            self.mic_queue.clear();
            self.stop_listening();
            if std::mem::take(&mut self.uploading) {
                live.send_text(&wire::audio_stream_end().to_string())?;
            }
        }
        self.host.stage.set_switches(self.voice_on, self.ear_on);
        Ok(())
    }

    fn take_view(&mut self) {
        let Some(view) = self.lookout.seen().flatten() else {
            return;
        };
        if self.utterance.aside {
            self.utterance.view = Some(view.clone());
        }
        if !self.works() {
            self.now_shown(&view);
        }
        self.last_view = Some(view);
    }

    fn send(&mut self, live: &mut dyn HostLiveSocket, message: &Value) -> Result<()> {
        self.owes_reply = Some(Instant::now());
        self.live_turn_in_flight = true;
        live.send_text(&message.to_string())
    }

    fn send_words(&mut self, live: &mut dyn HostLiveSocket, message: &Value) -> Result<()> {
        self.send(live, message)?;
        self.replying = true;
        Ok(())
    }

    pub(crate) fn now_shown(&self, view: &View) {
        if let Ok(mut slot) = self.shown.lock() {
            *slot = Some(Shown::from(view));
        }
        self.host.hands.note_shown(Some(view));
    }

    fn pass_on_events(&mut self, live: &mut dyn HostLiveSocket) -> Result<()> {
        if self.events.is_empty()
            || self.waiting_for_reply()
            || self.pending_goal.is_some()
            || self.has_stale_turn_to_drain()
            || !self.at_rest()
        {
            return Ok(());
        }
        self.can_dismiss = false;
        self.begin_turn();
        let events: Vec<Event> = self.events.drain(..).collect();
        self.turn_acted = events.iter().all(|event| !event.asks);
        let what: String = events
            .into_iter()
            .map(|e| e.text)
            .collect::<Vec<_>>()
            .join(" ");
        let message = wire::typed(&format!("[{what}]"));
        self.turn_event = Some(what);
        self.ignoring = false;
        self.look();
        self.send_words(live, &message)
    }

    fn tell_setup(&mut self, live: &mut dyn HostLiveSocket) -> Result<()> {
        let now = self.host.runtime.setup_notice();
        if now == self.told_setup || !self.at_rest() {
            return Ok(());
        }
        self.told_setup = now.clone();
        if let Some(notice) = now {
            trace_event!("event=setup_told");
            live.send_text(&wire::context(&format!("[{notice}]")).to_string())?;
        }
        Ok(())
    }

    fn take_news(&mut self) {
        if self.steering() {
            return;
        }
        if let Some(text) = self.watch.next() {
            self.events.push_back(Event { text, asks: true });
        }
    }

    fn check_takeover(&mut self) {
        if !self.project.is_busy() || self.host.hands.is_busy() {
            return;
        }
        if let Some(why) = self.host.hands.taken_over() {
            trace_event!("event=taken_over reason={why:?}");
            let queued_ids: Vec<u64> = self.waiting.drain(..).filter_map(|(id, _)| id).collect();
            for id in queued_ids {
                self.host
                    .runtime
                    .notify_task_finished(Some(id), "stopped", why.reason());
            }
            self.project.stop(why);
        }
    }

    fn check_stalled(&mut self, live: &mut dyn HostLiveSocket) -> Result<()> {
        let Some(stall) = self.meanings.take_stalled() else {
            return Ok(());
        };
        if stall == Stall::None
            || self.nudge_used
            || self.turn_acted
            || self.is_busy()
            || self.utterance.open
        {
            self.settle_stalled_goal();
            return Ok(());
        }
        self.nudge_used = true;
        let prompt = match stall {
            Stall::CallAct => {
                trace_event!("event=nudge reason=stalled_without_action");
                "[What the user wants is still not done, and you called no tool. Call act now with the complete goal and, if a result was wrong, missing, or disputed, include what was wrong. Do not apologize or repeat the prior claim.]"
            }
            Stall::CallWatch => {
                trace_event!("event=nudge reason=promised_wait_without_watch");
                "[You said you would wait or watch, but no watch is running. Call watch right now with the visible condition instead of going idle.]"
            }
            Stall::None => return Ok(()),
        };
        self.promote_stalled_goal_to_nudged();
        self.send_words(live, &wire::typed(prompt))
    }

    fn set_orb_thinking(&self) {
        lifecycle::thinking(self.host.orb_audio.as_ref());
    }
}
