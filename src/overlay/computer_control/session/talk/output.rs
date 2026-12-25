//! Model frames, speech playback and anti-laziness stall detection.

use anyhow::Result;

use super::{Talk, WORDS_STAY_MS};
use crate::api::gemini_live::ready_session::ReadyLiveSession;
use crate::api::gemini_live::server_frame::LiveServerFrame;
use crate::overlay::computer_control::hands::reins::Stopped;
use crate::overlay::computer_control::{diary, lifecycle, stage, trace};

impl Talk {
    pub(super) fn refresh_orb(&self) {
        if self.hands.is_busy() {
            return;
        }
        if self.mouth.is_speaking() || !self.said.is_empty() {
            lifecycle::responding();
        } else if self.is_busy() || self.typed.is_some() || self.waiting_for_reply() {
            lifecycle::thinking();
        } else {
            lifecycle::resting(self.ear_on);
        }
    }

    pub(super) fn take_frame(
        &mut self,
        live: &mut ReadyLiveSession,
        frame: LiveServerFrame,
        stop: &std::sync::atomic::AtomicBool,
    ) -> Result<()> {
        if let Some(resumption) = &frame.session_resumption
            && resumption.resumable
        {
            self.resume.clone_from(&resumption.handle);
        }
        if frame.go_away.is_some() && !self.leaving {
            trace::event!("event=reconnect reason=server_go_away");
            diary::note("go away", String::new);
            self.leaving = true;
        }
        if let Some(words) = frame
            .input_transcript
            .as_deref()
            .filter(|text| !text.is_empty())
        {
            self.hear_words(words);
        }
        if let Some(usage) = &frame.usage_metadata {
            diary::note("usage", || usage.to_string());
            trace::capture_json("usage", serde_json::json!({ "summary": usage.to_string() }));
        }
        if frame.interrupted {
            trace::event!("event=interrupted");
            diary::note("cut", String::new);
            self.hush();
            self.replying = false;
            self.owes_reply = None;
            self.end_words();
        }
        for id in frame.tool_cancellation_ids.into_iter().flatten() {
            self.activity.detach(&id);
        }
        if !self.ignoring
            && self.can_dismiss
            && frame
                .tool_calls
                .iter()
                .any(|call| call.name == "end_session")
        {
            trace::event!("event=end_session source=user_turn");
            self.retire(Stopped::Withdrawn);
            self.watch.end();
            self.hush();
            stop.store(true, std::sync::atomic::Ordering::SeqCst);
            return Ok(());
        }
        let collecting = (self.project.is_gathering() && !self.activity.follow_up)
            || frame
                .tool_calls
                .iter()
                .any(|call| call.name == "act" && call.args["mode"] == "gather");
        let muted = self.ignoring || collecting;
        for voice in &frame.audio_chunks {
            self.replying = true;
            self.owes_reply = None;
            if !muted && self.voice_on {
                self.mouth.speak(voice);
            }
        }
        if let Some(words) = frame
            .output_transcript
            .as_deref()
            .filter(|text| !text.is_empty() && !muted)
        {
            if self.said.is_empty() {
                trace::event!(
                    "event=reply_started busy={} voice={}",
                    self.works(),
                    self.voice_on
                );
                diary::note("speaks", || words.to_string());
            }
            self.replying = true;
            self.owes_reply = None;
            self.heard.clear();
            if self.said.ends_with(['.', '!', '?'])
                && words
                    .chars()
                    .next()
                    .is_some_and(|c| !c.is_whitespace() && c.is_alphanumeric())
            {
                self.said.push(' ');
            }
            self.said.push_str(words);
            stage::say(self.said.trim_start());
        }
        for call in frame.tool_calls {
            self.can_dismiss = false;
            self.replying = true;
            self.owes_reply = None;
            self.take_call(live, call)?;
        }
        if frame.generation_complete || frame.turn_complete {
            self.mouth.finish();
        }
        if frame.turn_complete {
            let spoken = self.said.trim().to_string();
            trace::event!(
                "event=reply_end chars={} busy={} ignored={}",
                spoken.chars().count(),
                self.is_busy(),
                self.ignoring
            );
            diary::note("over", || spoken.clone());
            self.replying = false;
            self.end_words();
            if !self.is_busy() {
                self.activity.clear_follow_up_if_idle(false);
                self.job = None;
                stage::job(None);
                if !spoken.is_empty() && !self.ignoring {
                    let (win, url) = self.current_context_meta();
                    self.memory
                        .record_event("assistant", &spoken, &win, url.as_deref());
                }
                let asked = self
                    .turn_event
                    .as_deref()
                    .or_else(|| self.requests.latest())
                    .map(str::to_string);
                if !self.turn_acted
                    && !self.nudge_used
                    && !self.ignoring
                    && !spoken.is_empty()
                    && let Some(asked) = asked
                {
                    self.meanings
                        .ask_stalled(asked, spoken, self.watch.is_watching());
                }
            }
        }
        Ok(())
    }

    pub(super) fn hush(&mut self) {
        self.mouth.hush();
    }

    fn end_words(&mut self) {
        if !self.said.is_empty() {
            trace::text("model", self.said.trim());
            self.last_said = std::mem::take(&mut self.said).trim().to_string();
            stage::hush(WORDS_STAY_MS);
        }
    }
}
