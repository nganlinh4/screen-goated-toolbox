//! Decides when a Live model has finished with a recording that was sent whole.
//!
//! Live models work through such a recording at their own pace, from four times
//! as fast as speech to no faster than speech, and stay quiet through its
//! pauses. Silence or a fixed deadline therefore cannot mark the end.

use std::time::Duration;

use crate::api::gemini_live::server_frame::LiveServerFrame;

const SAMPLES_PER_SECOND: usize = 16_000;
/// Reports arrive at least every second while a continuous endpoint works.
const CONTINUOUS_IDLE: Duration = Duration::from_secs(2);

/// How an endpoint shows that it is done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Listening {
    /// Hears everything before it answers, so its answer marks the end.
    Turn,
    /// Writes and speaks while it listens, a few seconds behind the sound.
    Continuous,
    /// Follows the user's instructions; the reply says when it is complete.
    Prompted,
}

impl Listening {
    fn slowest_start(self) -> Duration {
        match self {
            Self::Turn | Self::Continuous => Duration::from_secs(15),
            Self::Prompted => Duration::from_secs(60),
        }
    }
}

/// Times are measured from the moment the last audio was sent.
pub(super) struct RecordingEnd {
    listening: Listening,
    limit: Duration,
    last_progress: Option<Duration>,
    answered: bool,
}

impl RecordingEnd {
    pub(super) fn new(listening: Listening, samples: usize) -> Self {
        let audio = Duration::from_millis((samples * 1_000 / SAMPLES_PER_SECOND) as u64);
        Self {
            listening,
            limit: listening.slowest_start() + audio * 3 / 2,
            last_progress: None,
            answered: false,
        }
    }

    pub(super) fn observe(&mut self, frame: &LiveServerFrame, now: Duration) {
        let progress = frame.input_transcript.is_some()
            || frame.output_transcript.is_some()
            || frame.usage_metadata.is_some();
        let answer = !frame.audio_chunks.is_empty()
            || !frame.text_parts.is_empty()
            || frame.output_transcript.is_some()
            || frame.response_complete();
        self.record(progress, answer, now);
    }

    fn record(&mut self, progress: bool, answer: bool, now: Duration) {
        if progress {
            self.last_progress = Some(now);
        }
        self.answered |= answer;
    }

    pub(super) fn reached(&self, now: Duration) -> bool {
        let finished = match self.listening {
            Listening::Turn => self.answered,
            Listening::Continuous => self
                .last_progress
                .is_some_and(|last| now.saturating_sub(last) >= CONTINUOUS_IDLE),
            Listening::Prompted => false,
        };
        finished || now >= self.limit
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_recording_end_cases() {
        let fixture: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../parity-fixtures/preset-system/live-recording-end.json"
        ))
        .unwrap();
        let listening = |name: &str| match name {
            "turn" => Listening::Turn,
            "continuous" => Listening::Continuous,
            other => panic!("unknown endpoint {other}"),
        };
        for (name, silence) in fixture["closingSilenceMs"].as_object().unwrap() {
            let model = match listening(name) {
                Listening::Continuous => crate::model_config::GEMINI_LIVE_TRANSLATE_API_MODEL,
                _ => crate::model_config::GEMINI_LIVE_API_MODEL_3_1,
            };
            assert_eq!(
                crate::api::realtime_audio::websocket::closing_silence(model).len() * 1_000
                    / SAMPLES_PER_SECOND,
                silence.as_u64().unwrap() as usize
            );
        }
        for case in fixture["cases"].as_array().unwrap() {
            let audio_ms = case["audioMs"].as_u64().unwrap() as usize;
            let mut end = RecordingEnd::new(
                listening(case["endpoint"].as_str().unwrap()),
                audio_ms * SAMPLES_PER_SECOND / 1_000,
            );
            let mut events = case["events"].as_array().unwrap().iter().peekable();
            let ended = (0..)
                .step_by(10)
                .find(|ms| {
                    while let Some(event) = events.next_if(|e| e[0].as_u64().unwrap() <= *ms) {
                        let at = Duration::from_millis(event[0].as_u64().unwrap());
                        end.record(event[1] == "progress", event[1] == "answer", at);
                    }
                    end.reached(Duration::from_millis(*ms))
                })
                .unwrap();
            assert_eq!(ended, case["expectedEndMs"].as_u64().unwrap(), "{case}");
        }
    }

    #[test]
    fn frames_are_read_as_progress_and_answers() {
        let frame = |text| crate::api::gemini_live::server_frame::parse_server_frame(text).unwrap();
        let second = Duration::from_secs(1);

        let mut end = RecordingEnd::new(Listening::Turn, 0);
        end.observe(
            &frame(r#"{"serverContent":{"inputTranscription":{"text":"words"}}}"#),
            second,
        );
        assert!(!end.reached(second * 5));
        end.observe(
            &frame(r#"{"serverContent":{"modelTurn":{"parts":[{"inlineData":{"data":"AAAA"}}]}}}"#),
            second * 5,
        );
        assert!(end.reached(second * 5));

        let mut end = RecordingEnd::new(Listening::Continuous, 0);
        end.observe(
            &frame(r#"{"usageMetadata":{"promptTokenCount":25}}"#),
            second,
        );
        assert!(!end.reached(second * 2));
        assert!(end.reached(second * 3));
    }
}
