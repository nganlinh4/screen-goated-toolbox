//! Speaks the translation of one clip: sends its sound in real time and
//! collects the voice that comes back.
//!
//! The pace matters. The model speaks along with what it hears, so the voice
//! stays in step with the source; a clip sent faster comes back shorter.

use std::time::{Duration, Instant};

use tungstenite::Message;

use crate::api::gemini_live::ready_session::close_info;
use crate::api::gemini_live::server_frame::{LiveServerFrame, parse_server_frame};
use crate::api::gemini_live::transport::{
    LiveSocket, connect_websocket, is_recoverable_socket_error, is_transient_socket_read_error,
    set_socket_nonblocking, set_socket_short_timeout,
};
use crate::api::realtime_audio::websocket::{
    closing_silence, pcm_bytes_to_i16, send_audio_chunk, send_audio_stream_end,
    send_live_translate_setup_message,
};
use crate::model_config::GEMINI_LIVE_TRANSLATE_API_MODEL;

use super::output_vad::{OutputRegion, OutputVad, samples_have_speech};

pub(super) const INPUT_SAMPLE_RATE: f64 = 16_000.0;
const INPUT_FRAME_SAMPLES: usize = 1_600;
const SETUP_TIMEOUT: Duration = Duration::from_secs(15);
const POLL: Duration = Duration::from_millis(20);
/// The model streams silence for as long as the session lives, so a connection
/// without any message is broken.
const DEAD_CONNECTION: Duration = Duration::from_secs(8);
/// 24 kHz samples that arrive without a word or a report once the model is done.
/// Counted in received sound, so a stalled connection does not look like the end.
const QUIET_END_SAMPLES: usize = 2 * 24_000;

#[derive(Default)]
pub(super) struct ClipVoice {
    /// The contiguous 24 kHz voice in arrival order, never padded.
    pub(super) samples: Vec<i16>,
    /// Transcripts in the pieces they arrived in, each with its own spacing.
    pub(super) source_text: Vec<String>,
    pub(super) target_text: Vec<String>,
    /// Seconds after the first sound was sent.
    pub(super) first_source_text: Option<f64>,
    pub(super) audio_chunks: usize,
    pub(super) turn_complete: bool,
    /// Length of `samples` when the model last spoke or reported work.
    last_sign: usize,
}

impl ClipVoice {
    fn absorb(&mut self, frame: LiveServerFrame) {
        let mut sign = frame.usage_metadata.is_some();
        self.turn_complete |= frame.response_complete();
        sign |= frame.input_transcript.is_some() || frame.output_transcript.is_some();
        self.source_text.extend(frame.input_transcript);
        self.target_text.extend(frame.output_transcript);
        for bytes in frame.audio_chunks {
            let samples = pcm_bytes_to_i16(&bytes);
            self.audio_chunks += usize::from(!samples.is_empty());
            sign |= samples_have_speech(&samples);
            self.samples.extend_from_slice(&samples);
        }
        if sign {
            self.last_sign = self.samples.len();
        }
    }

    fn input_ended(&mut self) {
        self.last_sign = self.samples.len();
        self.turn_complete = false;
    }

    fn finished(&self) -> bool {
        self.turn_complete || self.samples.len() - self.last_sign >= QUIET_END_SAMPLES
    }
}

/// Returns `None` once `stopped` says so. `on_region` receives every stretch of
/// voice between two natural pauses.
pub(super) fn speak_clip(
    samples: &[i16],
    api_key: &str,
    target_language: &str,
    stopped: &dyn Fn() -> bool,
    on_region: impl FnMut(OutputRegion),
) -> Result<Option<ClipVoice>, String> {
    let model = GEMINI_LIVE_TRANSLATE_API_MODEL;
    let mut socket = connect_websocket(api_key).map_err(described)?;
    send_live_translate_setup_message(&mut socket, model, target_language).map_err(described)?;
    set_socket_short_timeout(&mut socket).map_err(described)?;
    if !wait_for_setup(&mut socket, stopped)? {
        return Ok(None);
    }
    set_socket_nonblocking(&mut socket).map_err(described)?;

    let mut listener = Listener {
        socket,
        started: Instant::now(),
        last_message: Instant::now(),
        voice: ClipVoice::default(),
        vad: OutputVad::new(),
        on_region,
    };
    let mut sent = 0usize;
    for chunk in samples.chunks(INPUT_FRAME_SAMPLES) {
        send_audio_chunk(&mut listener.socket, chunk).map_err(described)?;
        sent += chunk.len();
        let due = Duration::from_secs_f64(sent as f64 / INPUT_SAMPLE_RATE);
        loop {
            if stopped() {
                return Ok(None);
            }
            listener.drain()?;
            let remaining = due.saturating_sub(listener.started.elapsed());
            if remaining.is_zero() {
                break;
            }
            std::thread::sleep(remaining.min(POLL));
        }
    }
    for chunk in closing_silence(model).chunks(INPUT_FRAME_SAMPLES) {
        send_audio_chunk(&mut listener.socket, chunk).map_err(described)?;
    }
    send_audio_stream_end(&mut listener.socket).map_err(described)?;
    listener.voice.input_ended();

    let limit = Duration::from_secs_f64(
        (samples.len() as f64 / INPUT_SAMPLE_RATE * 1.5 + 60.0).clamp(90.0, 900.0),
    );
    let input_ended = Instant::now();
    while !listener.voice.finished() && input_ended.elapsed() < limit {
        if stopped() {
            return Ok(None);
        }
        if listener.last_message.elapsed() > DEAD_CONNECTION {
            break;
        }
        listener.drain()?;
        std::thread::sleep(POLL);
    }
    Ok(Some(listener.finish()))
}

struct Listener<F> {
    socket: LiveSocket,
    started: Instant,
    last_message: Instant,
    voice: ClipVoice,
    vad: OutputVad,
    on_region: F,
}

impl<F: FnMut(OutputRegion)> Listener<F> {
    /// Takes in everything that has arrived.
    fn drain(&mut self) -> Result<(), String> {
        loop {
            let message = match self.socket.read() {
                Ok(message) => message,
                Err(error)
                    if is_transient_socket_read_error(&error)
                        || is_recoverable_socket_error(&error) =>
                {
                    return Ok(());
                }
                Err(error) => return Err(error.to_string()),
            };
            self.last_message = Instant::now();
            let Some(frame) = server_frame(message)? else {
                continue;
            };
            let heard = self.voice.samples.len();
            self.voice.absorb(frame);
            if self.voice.first_source_text.is_none() && !self.voice.source_text.is_empty() {
                self.voice.first_source_text = Some(self.started.elapsed().as_secs_f64());
            }
            for region in self.vad.push(&self.voice.samples[heard..]) {
                (self.on_region)(region);
            }
        }
    }

    fn finish(mut self) -> ClipVoice {
        if let Some(region) = self.vad.finish() {
            (self.on_region)(region);
        }
        self.voice
    }
}

/// Returns `false` once `stopped` says so.
fn wait_for_setup(socket: &mut LiveSocket, stopped: &dyn Fn() -> bool) -> Result<bool, String> {
    let started = Instant::now();
    while !stopped() {
        match socket.read() {
            Ok(message) => {
                if server_frame(message)?.is_some_and(|frame| frame.setup_complete) {
                    return Ok(true);
                }
            }
            Err(error) if is_transient_socket_read_error(&error) => {
                if started.elapsed() > SETUP_TIMEOUT {
                    return Err("Gemini Translate setup timeout".to_string());
                }
            }
            Err(error) => return Err(error.to_string()),
        }
    }
    Ok(false)
}

/// Returns what refused or ended the session as the error.
fn server_frame(message: Message) -> Result<Option<LiveServerFrame>, String> {
    let text = match message {
        Message::Text(text) => text.to_string(),
        Message::Binary(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
        Message::Close(Some(close)) => return Err(close_info(&close).report().to_string()),
        _ => return Ok(None),
    };
    let Ok(mut frame) = parse_server_frame(&text) else {
        return Ok(None);
    };
    frame.error.take().map_or(Ok(Some(frame)), Err)
}

fn described(error: anyhow::Error) -> String {
    format!("{error:#}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sound(level: i16, seconds: f64) -> LiveServerFrame {
        let samples = vec![level; (seconds * 24_000.0) as usize];
        LiveServerFrame {
            audio_chunks: vec![samples.iter().flat_map(|s| s.to_le_bytes()).collect()],
            ..LiveServerFrame::default()
        }
    }

    fn report() -> LiveServerFrame {
        LiveServerFrame {
            usage_metadata: Some(serde_json::json!({})),
            ..LiveServerFrame::default()
        }
    }

    #[test]
    fn a_clip_ends_after_two_quiet_seconds_without_a_report() {
        let mut voice = ClipVoice::default();
        voice.absorb(sound(0, 3.0));
        voice.input_ended();
        assert!(!voice.finished(), "silence before the end does not count");
        voice.absorb(sound(0, 1.9));
        voice.absorb(report());
        voice.absorb(sound(0, 1.9));
        assert!(!voice.finished(), "the model still reports work");
        voice.absorb(sound(3_000, 2.5));
        voice.absorb(sound(0, 1.9));
        assert!(!voice.finished(), "the voice still speaks");
        voice.absorb(sound(0, 0.1));
        assert!(voice.finished());
    }

    #[test]
    fn a_closed_session_keeps_its_reason() {
        let close = Message::Close(Some(tungstenite::protocol::CloseFrame {
            code: 1011.into(),
            reason: "You exceeded your current quota".into(),
        }));
        assert_eq!(
            server_frame(close).unwrap_err(),
            "Gemini closed (code 1011): You exceeded your current quota"
        );
    }

    #[test]
    fn a_completed_turn_ends_a_clip_only_after_its_sound_was_sent() {
        let complete = || LiveServerFrame {
            turn_complete: true,
            ..LiveServerFrame::default()
        };
        let mut voice = ClipVoice::default();
        voice.absorb(complete());
        voice.input_ended();
        assert!(!voice.finished());
        voice.absorb(complete());
        assert!(voice.finished());
    }

    /// Needs `GEMINI_API_KEY` and `SGT_PUBLIC_SPEECH_WAV`, 16 kHz mono;
    /// `SGT_LIVE_TEST_TARGET` names the language.
    #[test]
    #[ignore = "speaks with the live service in real time"]
    fn a_real_clip_is_spoken_to_its_end() {
        let wav = std::fs::read(std::env::var("SGT_PUBLIC_SPEECH_WAV").unwrap()).unwrap();
        let samples = super::super::super::wav_decode::decode_wav_mono_i16(&wav, "Test").unwrap();
        let started = Instant::now();
        let mut regions = 0;
        let voice = speak_clip(
            &samples,
            &std::env::var("GEMINI_API_KEY").unwrap(),
            &std::env::var("SGT_LIVE_TEST_TARGET").unwrap_or_else(|_| "Korean".to_string()),
            &|| false,
            |_| regions += 1,
        )
        .unwrap()
        .unwrap();
        println!(
            "source {:.1} s, took {:.1} s, voice {:.1} s in {regions} regions\n{}\n{}",
            samples.len() as f64 / INPUT_SAMPLE_RATE,
            started.elapsed().as_secs_f64(),
            voice.samples.len() as f64 / 24_000.0,
            voice.source_text.concat(),
            voice.target_text.concat()
        );
    }
}
