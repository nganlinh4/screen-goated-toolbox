//! Who is talking, to whom, and what it means.
//!
//! When idle, user speech streams directly to BLOCKING Gemini Live with zero
//! Decision 2 pre-buffering delay (matching OpenDive). While work is running or
//! after ambient room speech, audio is buffered briefly so Decision 2 decides
//! whether to stop/redirect work or ignore unrelated speech.

use std::time::{Duration, Instant};

use anyhow::Result;

use super::{ReflexInput, Talk};
use crate::api::gemini_live::ready_session::ReadyLiveSession;
use crate::overlay::computer_control::diary;
use crate::overlay::computer_control::eyes::View;
use crate::overlay::computer_control::hands::reins::Stopped;
use crate::overlay::computer_control::session::ear::{self, Hearing};
use crate::overlay::computer_control::session::meaning::Meaning;
use crate::overlay::computer_control::session::reflex::DirectAction;
use crate::overlay::computer_control::{lifecycle, stage, trace};

/// Sent ahead of a voice, so its first sound is not cut off.
const LEAD_IN_MS: usize = 450;
/// The sound goes on this long after a voice went quiet.
const LINGER_MS: usize = 900;
/// A pause this long is worth a judgement.
const PAUSE_MS: f64 = 220.0;
/// Shorter sounds are clicks and knocks.
const SHORTEST_WORD_MS: f64 = 120.0;
/// Someone who never pauses is judged after this much (longer when idle so
/// normal 3-7 s spoken requests finish before 3-way Decision 2 routing).
const IDLE_LONG_TALK_MS: usize = 7_500;
const BUSY_LONG_TALK_MS: usize = 3_000;
const MOST_SOUND_MS: usize = 12_000;
/// After others talked, the next voice is judged before it changes anything.
const OTHERS_TALK_FOR: Duration = Duration::from_secs(5);
const CONVERSATION_LASTS: Duration = Duration::from_secs(40);
const SIGN_OF_LIFE_EVERY: Duration = Duration::from_secs(45);
/// Someone who stopped in the middle of a sentence gets this long to go on.
const SEARCHING_FOR_WORDS: Duration = Duration::from_millis(2200);
/// Loudness at which the orb moves most: our voice as sent, theirs as heard.
const LOUD_VOICE: f64 = 8_000.0;
const LOUD_ROOM: f64 = 2_500.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Asked {
    #[default]
    No,
    InPause,
    WhileTalking,
}

/// What someone is saying, until it is known what it means.
#[derive(Default)]
pub(super) struct Utterance {
    pub open: bool,
    /// Kept from Live until Decision 2 classifies meaning and direct action.
    pub aside: bool,
    /// Assistant was idle and not speaking when this utterance began.
    was_idle: bool,
    /// Work was already running before this utterance opened; only pre-existing
    /// work may be retired by a `Stop` classification on this utterance.
    had_work: bool,
    asked: Asked,
    asked_at: Option<Instant>,
    /// The sentence broke off, so we wait briefly for the rest.
    breaks_off: bool,
    /// An earlier part of it was for us, so the rest is too.
    pub(super) for_us: bool,
    /// Longer than `MOST_SOUND_MS`, so the opening audio was drained before judgement.
    truncated: bool,
    sound: Vec<i16>,
    /// The screen it was said at, for the model.
    pub view: Option<View>,
}

impl Utterance {
    /// The rest of the sentence did not come.
    fn has_waited_enough(&self) -> bool {
        self.open
            && self.breaks_off
            && self.asked != Asked::No
            && self
                .asked_at
                .is_some_and(|when| when.elapsed() >= SEARCHING_FOR_WORDS)
    }

    /// Only work that was already running before this utterance opened may be
    /// retired by a `Stop` classification on this utterance.
    fn should_retire_on_stop(&self, meaning: Meaning, busy_now: bool) -> bool {
        meaning == Meaning::Stop && self.had_work && busy_now
    }

    /// Never silently drop an active idle conversation or a truncated long
    /// utterance as `NotForUs`.
    fn may_ignore_not_for_us(&self, was_judged: bool, in_conversation: bool) -> bool {
        was_judged && !self.for_us && !self.truncated && !(self.was_idle && in_conversation)
    }
}

/// While work is running, brief reactions stay local so they do not interrupt
/// progress. When idle or only speaking, reactions reach Live.
const fn drop_deferred_reaction(has_active_work: bool) -> bool {
    has_active_work
}

const fn samples(ms: usize) -> usize {
    ear::RATE as usize * ms / 1000
}

impl Talk {
    /// Judge new sound and stream speech with brief buffers around it.
    pub(super) fn listen(&mut self, live: &mut ReadyLiveSession, heard: &[i16]) -> Result<()> {
        let ours = self.mouth.loudness();
        lifecycle::sound_level(if let Some(ours) = ours {
            (ours / LOUD_VOICE).min(1.0) as f32
        } else if self.ear_on && !heard.is_empty() {
            (ear::loudness(heard) / LOUD_ROOM).min(1.0) as f32
        } else {
            0.0
        });
        if !self.ear_on {
            return Ok(());
        }
        for piece in heard.chunks(samples(20)) {
            let before = self.hearing;
            let (hearing, theirs) = self.ear.hear(piece, ours);
            self.hearing = hearing;
            if before != hearing {
                diary::note("ear", || format!("{hearing:?}"));
            }
            self.follow(piece, before);
            if !self.utterance.aside {
                self.pass_on_sound(live, piece, theirs)?;
            }
            self.remember_lead_in(piece, theirs);
            if self.utterance.open
                && self.hearing == Hearing::Quiet
                && self.utterance.asked == Asked::No
            {
                // Too short for a word.
                self.settle(live, Meaning::NotForUs, None)?;
            }
        }
        if let Some(judged) = self.meanings.next() {
            trace::event!(
                "event=voice_judged meaning={:?} incomplete={} direct={} waited_ms={}",
                judged.meaning,
                judged.breaks_off,
                judged.direct.as_ref().map_or("none", DirectAction::kind),
                self.utterance
                    .asked_at
                    .map_or(0, |t| t.elapsed().as_millis())
            );
            self.utterance.breaks_off = judged.breaks_off;
            if self.utterance.breaks_off {
                self.hold_still(true);
            } else {
                self.settle(live, judged.meaning, judged.direct)?;
            }
        }
        if self.utterance.has_waited_enough() {
            self.settle(live, Meaning::Request, None)?;
        }
        Ok(())
    }

    fn hold_still(&self, still: bool) {
        self.mouth.pause(still);
        self.hands
            .reins()
            .hold(still || self.meanings.pending_text());
    }

    fn follow(&mut self, piece: &[i16], before: Hearing) {
        let (voice, pause) = self.ear.voice_and_pause();
        let talking = self.hearing != Hearing::Quiet && pause == 0.0;
        if talking && !self.utterance.open {
            self.begin();
        }
        if !self.utterance.open {
            return;
        }
        let aside = self.utterance.aside;
        if self.hearing == Hearing::Speech && before != Hearing::Speech {
            match aside {
                true if self.others_talk() => {}
                true => self.mouth.pause(true),
                false => {
                    trace::input("voice");
                    self.activity.interrupted = None;
                    self.activity.clear_follow_up_if_idle(self.is_busy());
                    self.heard.clear();
                    self.begin_turn();
                    self.owes_reply = Some(Instant::now());
                    self.hush();
                }
            }
        }
        if !aside {
            if self.hearing == Hearing::Speech {
                self.owes_reply = Some(Instant::now());
            }
            return;
        }
        if talking && self.utterance.asked == Asked::InPause {
            self.meanings.forget();
            self.utterance.asked = Asked::No;
            self.utterance.breaks_off = false;
        }
        let sound = &mut self.utterance.sound;
        sound.extend(piece);
        let excess = sound.len().saturating_sub(samples(MOST_SOUND_MS));
        if excess > 0 {
            self.utterance.truncated = true;
            sound.drain(..excess);
        }
        if self.utterance.asked != Asked::No {
            return;
        }
        let long_talk = if self.utterance.was_idle {
            IDLE_LONG_TALK_MS
        } else {
            BUSY_LONG_TALK_MS
        };
        if pause >= PAUSE_MS && voice >= SHORTEST_WORD_MS {
            self.ask(Asked::InPause);
        } else if self.utterance.sound.len() >= samples(long_talk) {
            self.ask(Asked::WhileTalking);
        }
    }

    fn begin(&mut self) {
        let had_work = self.is_busy();
        let aside = had_work || self.activity.pending() || self.others_talk();
        let was_idle = !aside && !self.mouth.is_speaking();
        self.meanings.forget_stalled();
        trace::event!("event=voice_start deferred={aside} idle={was_idle}");
        let known = if self.uploading {
            PAUSE_MS as usize
        } else {
            LEAD_IN_MS
        };
        let from = self.lead_in.len().saturating_sub(samples(known));
        self.utterance = Utterance {
            open: true,
            aside,
            was_idle,
            had_work,
            sound: if aside {
                self.lead_in.range(from..).copied().collect()
            } else {
                Vec::new()
            },
            ..Utterance::default()
        };
        self.ignoring = false;
        self.look();
        if self.is_busy() && !self.others_talk() {
            self.hands.reins().hold(true);
        }
    }

    fn ask(&mut self, asked: Asked) {
        self.utterance.asked = asked;
        self.utterance.asked_at = Some(Instant::now());
        if self.utterance.aside {
            self.look();
        }
        let mut situation = match &self.job {
            Some(job) if self.is_busy() => format!("The assistant is busy: {job}.\n"),
            _ if self.is_busy() => "The assistant is busy.\n".to_string(),
            _ if self.mouth.is_speaking() => "The assistant is talking to the user.\n".to_string(),
            _ if self.in_conversation() => {
                "The assistant is waiting for the user, who talked with it a moment ago.\n"
                    .to_string()
            }
            _ => "The assistant is waiting for the user.\n".to_string(),
        };
        let said = if self.said.is_empty() {
            &self.last_said
        } else {
            &self.said
        };
        if !said.is_empty() {
            situation += &format!("It last said: {:?}\n", said.trim());
        }
        let allow_direct = self.utterance.aside
            && asked == Asked::InPause
            && !self.is_busy()
            && !self.activity.pending();
        let view = if allow_direct {
            self.utterance
                .view
                .clone()
                .or_else(|| self.last_view.clone())
        } else {
            None
        };
        if let Some(ref view) = view
            && let Some(url) = &view.snapshot.url
        {
            situation += &format!("Current URL: {url}\n");
        }
        self.meanings
            .ask(self.utterance.sound.clone(), situation, view);
    }

    fn settle(
        &mut self,
        live: &mut ReadyLiveSession,
        meaning: Meaning,
        direct: Option<DirectAction>,
    ) -> Result<()> {
        if !self.utterance.open {
            return Ok(());
        }
        let was_judged = self.utterance.asked != Asked::No;
        let may_ignore = self
            .utterance
            .may_ignore_not_for_us(was_judged, self.in_conversation());
        let meaning = match meaning {
            Meaning::NotForUs if was_judged && !may_ignore => Meaning::Request,
            meaning => meaning,
        };
        trace::event!(
            "event=voice_end meaning={meaning:?} judged={was_judged} deferred={} buffered_ms={}",
            self.utterance.aside,
            self.utterance.sound.len() * 1000 / ear::RATE as usize
        );
        if was_judged {
            self.talked_to_us = (meaning != Meaning::NotForUs).then(Instant::now);
        }
        if self.utterance.aside {
            return self.settle_aside(live, meaning, was_judged, direct);
        }
        let retires = self
            .utterance
            .should_retire_on_stop(meaning, self.is_busy());
        self.utterance.open = false;
        if retires {
            self.retire_live(live, Stopped::UserSpoke)?;
        }
        self.hold_still(false);
        Ok(())
    }

    fn settle_aside(
        &mut self,
        live: &mut ReadyLiveSession,
        meaning: Meaning,
        was_judged: bool,
        direct: Option<DirectAction>,
    ) -> Result<()> {
        let drop_reaction = drop_deferred_reaction(self.is_busy() || self.activity.pending());
        if meaning == Meaning::NotForUs || (meaning == Meaning::Reaction && drop_reaction) {
            if meaning == Meaning::NotForUs && was_judged {
                self.others_talked = Some(Instant::now());
            }
            self.utterance = Utterance::default();
            self.hold_still(false);
            if std::mem::take(&mut self.uploading) {
                live.end_audio_stream()?;
            }
            return Ok(());
        }
        self.others_talked = None;
        if let Some(action) = direct
            && meaning == Meaning::Request
            && !self.is_busy()
            && !self.activity.pending()
        {
            return self.dispatch_reflex(action);
        }
        trace::input(if self.utterance.was_idle {
            "voice"
        } else {
            "voice_deferred"
        });
        self.activity.interrupted = None;
        self.steer(live, meaning)?;
        self.heard.clear();
        self.begin_turn();
        self.owes_reply = Some(Instant::now());
        self.hush();
        lifecycle::thinking();
        if let Some(view) = self.utterance.view.take() {
            self.last_view = Some(view.clone());
            self.send_view(live, view)?;
        }
        live.send_audio_pcm(&self.utterance.sound, ear::RATE)?;
        let still_talking = self.ear.voice_and_pause().1 < PAUSE_MS;
        if still_talking {
            self.uploading = true;
            self.lingered = 0;
            self.lead_in.clear();
            self.utterance.aside = false;
            self.utterance.for_us = true;
            self.utterance.asked = Asked::No;
            self.utterance.open = true;
        } else {
            live.end_audio_stream()?;
            self.uploading = false;
            self.lead_in.clear();
            self.utterance = Utterance::default();
        }
        self.hold_still(false);
        Ok(())
    }

    /// Execute a high-confidence Decision 2 direct 1-step action before handing
    /// verified results to Live.
    fn dispatch_reflex(&mut self, action: DirectAction) -> Result<()> {
        trace::input("voice_reflex");
        trace::event!("event=reflex action={}", action.kind());
        self.activity.interrupted = None;
        self.heard.clear();
        self.hush();
        self.turn_acted = true;
        self.nudge_used = false;
        self.can_dismiss = true;
        if action == DirectAction::EndSession {
            self.dismiss_requested = true;
            self.utterance = Utterance::default();
            self.hold_still(false);
            return Ok(());
        }
        let sound = std::mem::take(&mut self.utterance.sound);
        self.run_reflex(&action, ReflexInput::Voice(sound));
        self.utterance = Utterance::default();
        self.hold_still(false);
        Ok(())
    }

    pub(super) fn stay_connected(&mut self, live: &mut ReadyLiveSession) -> Result<()> {
        if self.uploading || self.sign_of_life.elapsed() < SIGN_OF_LIFE_EVERY {
            return Ok(());
        }
        self.sign_of_life = Instant::now();
        trace::event!(
            "event=keepalive mic={} speaking={} working={} reply_pending_ms={}",
            self.ear_on,
            self.mouth.is_speaking(),
            self.works(),
            self.owes_reply
                .map_or(0, |start| start.elapsed().as_millis())
        );
        live.send_audio_pcm(&vec![0; samples(20)], ear::RATE)
    }

    fn pass_on_sound(
        &mut self,
        live: &mut ReadyLiveSession,
        piece: &[i16],
        theirs: bool,
    ) -> Result<()> {
        if self.hearing != Hearing::Quiet {
            if !std::mem::replace(&mut self.uploading, true) {
                live.send_audio_pcm(self.lead_in.make_contiguous(), ear::RATE)?;
            }
            self.lingered = 0;
            return live.send_audio_pcm(piece, ear::RATE);
        }
        self.lingered += piece.len();
        if self.uploading {
            if theirs && self.lingered < samples(LINGER_MS) {
                return live.send_audio_pcm(piece, ear::RATE);
            }
            self.uploading = false;
            return live.end_audio_stream();
        }
        Ok(())
    }

    fn remember_lead_in(&mut self, piece: &[i16], theirs: bool) {
        if !theirs {
            self.lead_in.clear();
            return;
        }
        self.lead_in.extend(piece);
        let excess = self.lead_in.len().saturating_sub(samples(LEAD_IN_MS));
        self.lead_in.drain(..excess);
    }

    fn in_conversation(&self) -> bool {
        self.talked_to_us
            .is_some_and(|when| when.elapsed() < CONVERSATION_LASTS)
    }

    fn others_talk(&self) -> bool {
        self.others_talked
            .is_some_and(|when| when.elapsed() < OTHERS_TALK_FOR)
    }

    /// Drop what is being said: the user turned to the keyboard.
    pub(super) fn stop_listening(&mut self) {
        self.meanings.forget();
        self.utterance = Utterance::default();
        self.lead_in.clear();
        self.hold_still(false);
    }

    /// The model transcribed something the user said.
    pub(super) fn hear_words(&mut self, words: &str) {
        diary::note("heard", || words.to_string());
        let updating = self.heard.chars().any(char::is_alphanumeric);
        if !updating {
            trace::event!("event=transcript_started");
        }
        trace::text("voice_fragment", words);
        self.heard.push_str(words);
        if !self.heard.chars().any(char::is_alphanumeric) {
            return;
        }
        self.talked_to_us = Some(Instant::now());
        if updating {
            self.requests.revise_latest(&self.heard);
        } else {
            let request = self.heard.clone();
            self.new_request(&request);
        }
        stage::heard(self.heard.trim_start());
        stage::hush(super::HEARD_STAYS_MS);
        if !self.replying {
            self.owes_reply = Some(Instant::now());
        }
    }
}

#[cfg(test)]
mod tests;
