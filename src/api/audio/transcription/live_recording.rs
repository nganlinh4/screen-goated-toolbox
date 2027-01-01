//! Sends a finished recording to a Live model and collects its reply.

use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use tungstenite::Message;

use super::live_end::{Listening, RecordingEnd};
use super::live_prompt::{self, ResponseState};
use super::live_read::{IDLE_WAIT, LiveRead, classify_live_read, wait_for_setup};
use crate::api::audio::utils::extract_pcm_from_wav;
use crate::api::gemini_live::client_message::activity_boundary;
use crate::api::gemini_live::server_frame::parse_server_frame;
use crate::api::gemini_live::transport::{
    LiveSocket, connect_websocket_cancellable, read_arrived, set_socket_nonblocking,
    set_socket_short_timeout,
};
use crate::api::realtime_audio::websocket::{
    closing_silence, send_audio_chunk, send_audio_stream_end, send_live_translate_setup_message,
    send_setup_message,
};

/// 100 ms of 16 kHz mono sound.
const CHUNK_SAMPLES: usize = 1_600;

pub(super) fn transcribe_with_gemini_live(
    api_key: &str,
    model: &str,
    target_language: Option<&str>,
    prompt: Option<&str>,
    wav_data: &[u8],
    cancelled: Option<&AtomicBool>,
) -> Result<String> {
    let profile = crate::model_config::live_endpoint_profile(model);
    let native_audio = profile.is_some_and(|profile| profile.protocol == Some("native-audio"));
    let listening = if prompt.is_some() {
        Listening::Prompted
    } else if native_audio {
        Listening::Turn
    } else {
        Listening::Continuous
    };
    let mut samples = extract_pcm_from_wav(wav_data)?;
    println!(
        "[GeminiLiveInput] {listening:?} with {model}, {} samples",
        samples.len()
    );

    let mut session = Session {
        socket: connect_websocket_cancellable(api_key, &|| {
            live_prompt::check_cancelled(cancelled).is_err()
        })?,
        reply: Reply::new(
            listening,
            prompt.is_some() || target_language.is_some(),
            samples.len(),
            prompt.map(|_| {
                ResponseState::new(profile.is_some_and(|profile| profile.require_interaction_idle))
            }),
        ),
        manual_activity: native_audio,
        cancelled,
    };
    session.set_up(model, target_language, prompt)?;
    samples.extend(closing_silence(model));
    session.send(&samples)?;
    println!("[GeminiLiveInput] Recording sent");
    session.collect()
}

struct Session<'a> {
    socket: LiveSocket,
    reply: Reply,
    manual_activity: bool,
    cancelled: Option<&'a AtomicBool>,
}

impl Session<'_> {
    fn set_up(
        &mut self,
        model: &str,
        target_language: Option<&str>,
        prompt: Option<&str>,
    ) -> Result<()> {
        live_prompt::check_cancelled(self.cancelled)?;
        match (prompt, target_language) {
            (Some(prompt), _) => {
                live_prompt::send_setup(&mut self.socket, model, prompt, self.manual_activity)?
            }
            (None, Some(language)) => {
                send_live_translate_setup_message(&mut self.socket, model, language)?
            }
            (None, None) => send_setup_message(&mut self.socket, model, self.manual_activity)?,
        }
        set_socket_short_timeout(&mut self.socket)?;
        let prompted = &self.reply.prompted;
        wait_for_setup(
            || self.socket.read(),
            |message| match prompted {
                Some(state) => state.observe_setup(message),
                None => Ok(crate::api::gemini_live::websocket::is_setup_complete(
                    message,
                )),
            },
            || live_prompt::check_cancelled(self.cancelled),
            Duration::from_secs(30),
        )
    }

    /// Sends as fast as the connection takes it. The recording is complete, so
    /// nothing here waits for a reply.
    fn send(&mut self, samples: &[i16]) -> Result<()> {
        if self.manual_activity {
            self.send_activity_boundary(true)?;
        }
        for chunk in samples.chunks(CHUNK_SAMPLES) {
            live_prompt::check_cancelled(self.cancelled)?;
            let sent = send_audio_chunk(&mut self.socket, chunk);
            // A refusal that is already here explains a failed send.
            while self.read_reply(true, "while sending audio")? {}
            sent?;
        }
        if self.manual_activity {
            self.send_activity_boundary(false)?;
        } else {
            send_audio_stream_end(&mut self.socket)?;
        }
        self.reply.input_sent();
        Ok(())
    }

    fn send_activity_boundary(&mut self, start: bool) -> Result<()> {
        self.socket
            .send(Message::Text(activity_boundary(start).to_string().into()))
            .context("mark the recording's boundary")
    }

    fn collect(mut self) -> Result<String> {
        set_socket_nonblocking(&mut self.socket)?;
        while !self.reply.ended() {
            live_prompt::check_cancelled(self.cancelled)?;
            if !self.read_reply(false, "before response completion")? {
                std::thread::sleep(IDLE_WAIT);
            }
        }
        let _ = self.socket.close(None);
        self.reply.into_text()
    }

    /// Returns whether a message was read.
    fn read_reply(&mut self, only_arrived: bool, phase: &str) -> Result<bool> {
        let read = if only_arrived {
            read_arrived(&mut self.socket)
        } else {
            self.socket.read()
        };
        match classify_live_read(read, phase)? {
            LiveRead::Text(message) => self.reply.observe(&message)?,
            LiveRead::Other => {}
            LiveRead::Idle => return Ok(false),
        }
        Ok(true)
    }
}

struct Reply {
    /// The wanted text is what the model says, not what it hears.
    wants_spoken_reply: bool,
    prompted: Option<ResponseState>,
    end: RecordingEnd,
    input_sent_at: Option<Instant>,
    prompt_answered: bool,
    text: String,
}

impl Reply {
    fn new(
        listening: Listening,
        wants_spoken_reply: bool,
        samples: usize,
        prompted: Option<ResponseState>,
    ) -> Self {
        Self {
            wants_spoken_reply,
            prompted,
            end: RecordingEnd::new(listening, samples),
            input_sent_at: None,
            prompt_answered: false,
            text: String::new(),
        }
    }

    fn input_sent(&mut self) {
        self.input_sent_at = Some(Instant::now());
        if let Some(state) = &mut self.prompted {
            state.finish_input();
        }
    }

    fn since_input(&self) -> Duration {
        self.input_sent_at
            .map_or(Duration::ZERO, |sent| sent.elapsed())
    }

    fn observe(&mut self, message: &str) -> Result<()> {
        if let Some(state) = &self.prompted {
            self.prompt_answered |= state.observe(message)?;
        }
        let Ok(frame) = parse_server_frame(message) else {
            return Ok(());
        };
        let now = self.since_input();
        self.end.observe(&frame, now);
        let transcript = if self.wants_spoken_reply {
            frame.output_transcript
        } else {
            frame.input_transcript
        };
        self.text
            .push_str(transcript.as_deref().unwrap_or_default());
        Ok(())
    }

    fn ended(&self) -> bool {
        self.prompt_answered || self.end.reached(self.since_input())
    }

    fn into_text(self) -> Result<String> {
        if self.prompted.is_some() {
            anyhow::ensure!(
                self.prompt_answered,
                "Live audio response ended before completion"
            );
            anyhow::ensure!(
                !self.text.trim().is_empty(),
                "Live audio response contained no output transcription"
            );
        }
        println!("[GeminiLiveInput] Done, {} bytes of text", self.text.len());
        Ok(self.text)
    }
}
