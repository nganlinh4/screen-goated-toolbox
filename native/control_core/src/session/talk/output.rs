//! Server frame handling, 24 kHz PCM playback, and zero-tool stall checks
//! (passing prior assistant claim and `act` summary for Bug 1 detection).

use anyhow::Result;

use super::super::lifecycle;
use super::super::stall::PriorTurn;
use super::super::wire;
use super::continuity::PendingGoal;
use super::{Talk, WORDS_STAY_MS};
use crate::host::{Cancel, HostLiveSocket, LiveServerFrame, LiveTransportError};
use crate::types::Stopped;
use crate::{diary, trace, trace_event};

const LIVE_OUTPUT_RATE: u32 = 24_000;

impl Talk {
    pub(crate) fn refresh_orb(&self) {
        if self.host.hands.is_busy() {
            return;
        }
        let orb = self.host.orb_audio.as_ref();
        if orb.is_speaking() || !self.said.is_empty() {
            lifecycle::responding(orb);
        } else if self.is_busy() || self.waiting_for_reply() {
            lifecycle::thinking(orb);
        } else {
            lifecycle::resting(orb, self.ear_on);
        }
    }

    pub(crate) fn take_frame(
        &mut self,
        live: &mut dyn HostLiveSocket,
        mut frame: LiveServerFrame,
        cancel: &Cancel,
    ) -> Result<()> {
        if let Some(error) = frame.server_error() {
            return Err(anyhow::Error::new(LiveTransportError::from_provider_error(
                error,
            )));
        }
        if let Some(resumption) = &frame.session_resumption
            && resumption.resumable
        {
            self.resume.clone_from(&resumption.handle);
        }
        if frame.go_away.is_some() && !self.leaving {
            trace_event!("event=reconnect reason=server_go_away");
            diary::note("go away", String::new);
            self.leaving = true;
        }
        let absorb_stale_transcript =
            self.has_stale_turn_to_drain() && !self.new_mic_speech_since_stale;
        if !absorb_stale_transcript
            && let Some(words) = frame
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
        for id in frame.tool_cancellation_ids.take().into_iter().flatten() {
            self.activity.detach(&id);
        }
        if self.has_stale_turn_to_drain() || frame.interrupted {
            return self.drain_stale_or_interrupted_frame(live, frame);
        }
        if !self.ignoring
            && self.can_dismiss
            && frame
                .tool_calls
                .iter()
                .any(|call| call.name == "end_session")
        {
            trace_event!("event=end_session source=user_turn");
            self.retire(Stopped::Withdrawn);
            self.watch.end();
            self.hush();
            cancel.set();
            return Ok(());
        }
        let collecting = (self.project.is_gathering() && !self.activity.follow_up)
            || frame
                .tool_calls
                .iter()
                .any(|call| call.name == "act" && call.args["mode"] == "gather");
        let muted = self.ignoring || collecting;
        for chunk in &frame.audio_chunks {
            self.replying = true;
            self.live_turn_in_flight = true;
            self.owes_reply = None;
            if !muted && self.voice_on {
                let pcm = decode_pcm16_le(chunk);
                if !pcm.is_empty() {
                    self.host.orb_audio.play_pcm(&pcm, LIVE_OUTPUT_RATE);
                }
            }
        }
        if let Some(words) = frame
            .output_transcript
            .as_deref()
            .filter(|text| !text.is_empty() && !muted)
        {
            if self.said.is_empty() {
                trace_event!(
                    "event=reply_started busy={} voice={}",
                    self.works(),
                    self.voice_on
                );
                diary::note("speaks", || words.to_string());
            }
            self.replying = true;
            self.live_turn_in_flight = true;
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
            self.host.stage.show_say(self.said.trim_start());
        }
        let had_tool_calls = !frame.tool_calls.is_empty();
        for call in frame.tool_calls {
            self.can_dismiss = false;
            self.replying = true;
            self.live_turn_in_flight = true;
            self.owes_reply = None;
            self.take_call(live, call)?;
        }
        if frame.generation_complete || frame.turn_complete {
            self.host.orb_audio.finish_speech();
        }
        if frame.turn_complete {
            let spoken = self.said.trim().to_string();
            trace_event!(
                "event=reply_end chars={} busy={} ignored={}",
                spoken.chars().count(),
                self.is_busy(),
                self.ignoring
            );
            diary::note("over", || spoken.clone());
            self.replying = false;
            self.live_turn_in_flight = had_tool_calls && self.owes_reply.is_some();
            if !self.live_turn_in_flight {
                self.owes_reply = None;
            }
            self.end_words();
            let mut started_stall_check = false;
            if !self.is_busy() {
                self.activity.clear_follow_up_if_idle(false);
                self.job = None;
                self.host.stage.set_job(None);
                let prior = PriorTurn {
                    last_assistant_reply: self.requests.last_assistant_reply().map(str::to_string),
                    last_act_summary: self.requests.last_act_summary().map(str::to_string),
                };
                if !spoken.is_empty() && !self.ignoring {
                    let (win, url) = self.current_context_meta();
                    self.memory.record_event(
                        self.host.runtime.now_hhmmss(),
                        "assistant",
                        &spoken,
                        &win,
                        url.as_deref(),
                    );
                    self.requests.note_assistant_reply(&spoken);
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
                    let has_prior =
                        prior.last_assistant_reply.is_some() || prior.last_act_summary.is_some();
                    self.meanings.ask_stalled(
                        asked,
                        spoken.clone(),
                        self.watch.is_watching(),
                        has_prior.then_some(prior),
                    );
                    started_stall_check = true;
                }
            }
            self.finish_pending_goal_on_turn_complete(&spoken, started_stall_check);
        }
        Ok(())
    }

    pub(crate) fn hush(&mut self) {
        self.host.orb_audio.stop_playback();
    }

    fn drain_stale_or_interrupted_frame(
        &mut self,
        live: &mut dyn HostLiveSocket,
        frame: LiveServerFrame,
    ) -> Result<()> {
        let already_stale = self.has_stale_turn_to_drain();
        if frame.interrupted {
            trace_event!(
                "event=interrupted{}",
                if already_stale { " scope=stale" } else { "" }
            );
            diary::note("cut", String::new);
            self.hush();
            self.end_words();
            if !already_stale {
                self.replying = false;
                self.owes_reply = None;
                self.live_turn_in_flight = false;
                self.new_mic_speech_since_stale = false;
                self.settle_pending_goal_on_interrupt();
                self.stale_replies_awaiting_complete = 1;
            }
        }
        if !frame.tool_calls.is_empty() {
            let stale_calls: Vec<(String, String)> = frame
                .tool_calls
                .into_iter()
                .map(|call| (call.id, call.name))
                .collect();
            trace_event!(
                "event=tool_cancelled scope={} count={}",
                if already_stale {
                    "stale"
                } else {
                    "interrupted"
                },
                stale_calls.len()
            );
            live.send_text(&wire::stopped_calls(&stale_calls).to_string())?;
        }
        if frame.generation_complete || frame.turn_complete {
            self.host.orb_audio.finish_speech();
        }
        if frame.turn_complete {
            if self.stale_replies_awaiting_complete > 0 {
                self.stale_replies_awaiting_complete -= 1;
            } else {
                self.stopped_ui_turns_awaiting_complete =
                    self.stopped_ui_turns_awaiting_complete.saturating_sub(1);
            }
            self.end_words();
            if !self.has_stale_turn_to_drain() {
                let had_new_mic_speech = std::mem::take(&mut self.new_mic_speech_since_stale);
                if !had_new_mic_speech
                    && !matches!(
                        self.pending_goal,
                        Some(PendingGoal::Active(_) | PendingGoal::Nudged(_))
                    )
                {
                    self.replying = false;
                    self.live_turn_in_flight = false;
                    self.owes_reply = None;
                }
            }
        }
        Ok(())
    }

    fn end_words(&mut self) {
        if !self.said.is_empty() {
            trace::text("model", self.said.trim());
            self.last_said = std::mem::take(&mut self.said).trim().to_string();
            self.host.stage.hush_text(WORDS_STAY_MS);
        }
    }
}

pub(super) fn decode_pcm16_le(bytes: &[u8]) -> Vec<i16> {
    bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&pair| i16::from_le_bytes(pair))
        .collect()
}
