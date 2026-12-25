//! The turns of the conversation, across reconnects.

mod calls;
mod continuity;
mod listening;
mod output;

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use anyhow::Result;
use serde_json::Value;

use super::ear::{Ear, Hearing, Microphone};
use super::lookout::Lookout;
use super::meaning::Meanings;
use super::memory::Memory;
use super::mouth::Mouth;
use super::project::Project;
use super::requests::Requests;
use super::stall::Stall;
use super::watch::Watch;
use super::{Note, wire};
use crate::api::gemini_live::ready_session::{LivePoll, ReadyLiveSession, peer_close_error};
use crate::overlay::computer_control::diary;
use crate::overlay::computer_control::eyes::View;
use crate::overlay::computer_control::grounder::{self, Setup};
use crate::overlay::computer_control::hands::reins::Stopped;
use crate::overlay::computer_control::hands::{Hands, LastShown, Report, Shown};
use crate::overlay::computer_control::judge::Judge;
use crate::overlay::computer_control::{lifecycle, stage, trace};
use crate::win_raii::lock_unpoisoned;
use continuity::Activity;
use listening::Utterance;

/// Words beside the orb stay readable this long after the last one.
const WORDS_STAY_MS: u32 = 4_500;
const HEARD_STAYS_MS: u32 = 2_500;
/// A connection that lasted this long was fine, so another one will be.
const WORKED_FROM: Duration = Duration::from_secs(20);
const REPLY_COMES_WITHIN: Duration = Duration::from_secs(8);
/// Steps of a long job.
const PROJECT: &str = "project";
/// Direct Decision 2 reflex action executed before handing verified evidence to Live.
const REFLEX: &str = "reflex";

pub(super) enum ReflexInput {
    Voice(Vec<i16>),
    Typed(String),
}

pub(super) struct PendingReflex {
    pub summary: String,
    pub input: ReflexInput,
}

/// Something that happened beside the conversation.
struct Event {
    text: String,
    /// The user wants something done about it. Results only have to be told.
    asks: bool,
}

pub(super) enum Ending {
    Stopped,
    Reconnect,
}

pub(super) struct Talk {
    hands: Hands,
    watch: Watch,
    project: Project,
    /// Goals that came while something ran that they cannot join.
    waiting: VecDeque<String>,
    shown: LastShown,
    last_view: Option<View>,
    pending_reflex: Option<PendingReflex>,
    lookout: Lookout,
    mouth: Mouth,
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
    told_setup: Option<Setup>,
    /// The event this turn answers, when it is not something the user said.
    turn_event: Option<String>,
    /// The latest moments, sent ahead when they turn out to lead to a voice.
    lead_in: VecDeque<i16>,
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
    /// When something was sent that the model has not reacted to yet.
    owes_reply: Option<Instant>,
    connected: Instant,
    /// When the service last heard that we are still here.
    sign_of_life: Instant,
    leaving: bool,
    voice_on: bool,
    ear_on: bool,
}

impl Talk {
    pub(super) fn new(key: &str, shown: LastShown) -> Self {
        let judge = Judge::new(key.to_string());
        let talk = Self {
            hands: Hands::new(judge.clone(), Arc::clone(&shown)),
            watch: Watch::new(judge.clone()),
            project: Project::new(judge.clone()),
            waiting: VecDeque::new(),
            shown,
            last_view: None,
            pending_reflex: None,
            lookout: Lookout::new(),
            mouth: Mouth::new(),
            ear: Ear::new(),
            hearing: Hearing::Quiet,
            meanings: Meanings::new(judge),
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
            owes_reply: None,
            connected: Instant::now(),
            sign_of_life: Instant::now(),
            leaving: false,
            voice_on: true,
            ear_on: true,
        };
        stage::switches(talk.voice_on, talk.ear_on);
        talk
    }

    pub(super) fn resume_handle(&self) -> Option<&str> {
        self.resume.as_deref()
    }

    /// Returns whether there was a handle to forget.
    pub(super) fn forget_handle(&mut self) -> bool {
        self.resume.take().is_some()
    }

    pub(super) fn go_on(
        &mut self,
        live: &mut ReadyLiveSession,
        microphone: &Microphone,
        notes: &Receiver<Note>,
        stop: &AtomicBool,
    ) -> Result<Ending> {
        trace::event!("event=connected resuming={}", self.resume.is_some());
        if self.resume.is_none() {
            self.activity.detach_all();
            self.told_setup = None;
        }
        self.replying = false;
        self.owes_reply = None;
        self.connected = Instant::now();
        self.sign_of_life = Instant::now();
        self.leaving = false;
        self.uploading = false;
        self.look();
        loop {
            if stop.load(Ordering::SeqCst) || self.dismiss_requested {
                self.project.forget();
                self.hands.stop(Stopped::Withdrawn);
                self.watch.end();
                self.hush();
                stop.store(true, Ordering::SeqCst);
                return Ok(Ending::Stopped);
            }
            self.listen(live, &microphone.take())?;
            self.stay_connected(live)?;
            while let Ok(note) = notes.try_recv() {
                self.take_note(live, note)?;
            }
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
            match live.poll()? {
                LivePoll::Frame(frame) => self.take_frame(live, *frame, stop)?,
                LivePoll::Idle => {}
                LivePoll::Unparsed { payload, .. } => {
                    crate::log_info!("[Control] unreadable message, {} bytes", payload.len());
                }
                LivePoll::ServerError(error) => return Err(error.into()),
                LivePoll::PeerClosed(close) => {
                    let error = peer_close_error(close.as_ref());
                    if self.connected.elapsed() < WORKED_FROM {
                        return Err(error);
                    }
                    crate::log_info!("[Control] the service hung up, connecting again: {error:#}");
                    return Ok(Ending::Reconnect);
                }
            }
            self.mouth.maintain();
            // An answer that is on its way would be lost with this connection.
            if self.leaving && !self.waiting_for_reply() && self.at_rest() {
                return Ok(Ending::Reconnect);
            }
        }
    }

    /// Something is being done, with the hands or between their steps.
    fn works(&self) -> bool {
        self.hands.is_busy() || self.project.is_busy()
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
            && !self.mouth.is_speaking()
            && self.hearing == Hearing::Quiet
    }

    // ---- in: voice, typing, buttons ----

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
        self.memory
            .record_event("user", words, &win, url.as_deref());
    }

    /// The user said something new: nothing was done about it yet.
    fn begin_turn(&mut self) {
        self.turn_acted = false;
        self.nudge_used = false;
        self.turn_event = None;
    }

    pub(super) fn current_context_meta(&self) -> (String, Option<String>) {
        let win = self
            .last_view
            .as_ref()
            .and_then(|v| v.snapshot.windows.first().cloned())
            .unwrap_or_default();
        let url = self.last_view.as_ref().and_then(|v| v.snapshot.url.clone());
        (win, url)
    }

    fn take_note(&mut self, live: &mut ReadyLiveSession, note: Note) -> Result<()> {
        match note {
            Note::Typed(text) => {
                trace::input("typed");
                trace::text("typed", &text);
                self.begin_typed(live, text)?;
            }
            Note::Event(text) => self.events.push_back(Event { text, asks: true }),
            Note::StopActing => {
                self.retire_live(live, Stopped::PressedStop)?;
                self.owes_reply = None;
                self.replying = false;
                self.watch.end();
                self.stop_listening();
                self.hush();
                stage::hush(0);
            }
            Note::SwitchVoice => {
                self.voice_on = !self.voice_on;
                trace::event!("event=speaker enabled={}", self.voice_on);
                self.hush();
                stage::switches(self.voice_on, self.ear_on);
            }
            Note::SwitchEar => {
                self.ear_on = !self.ear_on;
                trace::event!("event=microphone enabled={}", self.ear_on);
                self.hearing = Hearing::Quiet;
                self.stop_listening();
                if std::mem::take(&mut self.uploading) {
                    live.end_audio_stream()?;
                }
                stage::switches(self.voice_on, self.ear_on);
            }
        }
        Ok(())
    }

    /// The screen as it is at a request, for the host's own decisions.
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

    /// Send something the model answers.
    fn send(&mut self, live: &mut ReadyLiveSession, message: &Value) -> Result<()> {
        self.owes_reply = Some(Instant::now());
        live.send_json(message)
    }

    /// Send words that begin a reply.
    fn send_words(&mut self, live: &mut ReadyLiveSession, message: &Value) -> Result<()> {
        self.send(live, message)?;
        self.replying = true;
        Ok(())
    }

    fn now_shown(&self, view: &View) {
        *lock_unpoisoned(&self.shown) = Some(Shown::from(view));
    }

    /// Events wait for a quiet moment, because they start a new reply.
    fn pass_on_events(&mut self, live: &mut ReadyLiveSession) -> Result<()> {
        if self.events.is_empty() || self.waiting_for_reply() || !self.at_rest() {
            return Ok(());
        }
        self.can_dismiss = false;
        self.begin_turn();
        let events: Vec<Event> = self.events.drain(..).collect();
        // Telling a result needs no action, so its reply is never a stall.
        self.turn_acted = events.iter().all(|event| !event.asks);
        let what: Vec<String> = events.into_iter().map(|event| event.text).collect();
        let what = what.join(" ");
        let message = wire::typed(&format!("[{what}]"));
        self.turn_event = Some(what);
        self.ignoring = false;
        self.look();
        self.send_words(live, &message)
    }

    /// The model learns quietly what this app sets up, so that it can answer
    /// when asked.
    fn tell_setup(&mut self, live: &mut ReadyLiveSession) -> Result<()> {
        let now = grounder::setup_now();
        if now == self.told_setup || !self.at_rest() {
            return Ok(());
        }
        self.told_setup = now;
        if let Some(setup) = now {
            trace::event!("event=setup_told state={setup:?}");
            live.send_json(&wire::context(&format!("[{}]", setup.told())))?;
        }
        Ok(())
    }

    /// Something the user waited for happened.
    fn take_news(&mut self) {
        if self.steering() {
            return;
        }
        if let Some(text) = self.watch.next() {
            self.events.push_back(Event { text, asks: true });
        }
    }

    /// The hands notice themselves when the user takes over. Between two of
    /// their steps, while a model thinks, only this loop does.
    fn check_takeover(&mut self) {
        if !self.project.is_busy() || self.hands.is_busy() {
            return;
        }
        if let Some(why) = self.hands.reins().taken_over() {
            trace::event!("event=taken_over reason={why:?}");
            self.waiting.clear();
            self.project.stop(why);
        }
    }

    /// When the voice model left undone what the user wants, tell it once to call
    /// the tool now.
    fn check_stalled(&mut self, live: &mut ReadyLiveSession) -> Result<()> {
        let Some(stall) = self.meanings.take_stalled() else {
            return Ok(());
        };
        if stall == Stall::None
            || self.nudge_used
            || self.turn_acted
            || self.is_busy()
            || self.utterance.open
        {
            return Ok(());
        }
        self.nudge_used = true;
        let prompt = match stall {
            Stall::CallAct => {
                trace::event!("event=nudge reason=stalled_without_action");
                "[What the user wants is still not done, and you called no tool. Call act now with the complete goal and, if a result was wrong or missing, with what was wrong about it. Do not apologize again.]"
            }
            Stall::CallWatch => {
                trace::event!("event=nudge reason=promised_wait_without_watch");
                "[You said you would wait or watch, but no watch is running. Call watch right now with the visible condition instead of going idle.]"
            }
            Stall::None => return Ok(()),
        };
        self.send_words(live, &wire::typed(prompt))
    }
}
