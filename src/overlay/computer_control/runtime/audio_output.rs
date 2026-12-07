//! The session's reply audio output: rebuilt after a device failure, retried
//! while missing, and reported to the user once per session when unavailable.

use super::*;
use crate::overlay::computer_control::failure_notice::{self, OnceNotice};

const MISSING_SINK_RETRY: Duration = Duration::from_secs(2);

pub(super) struct AudioOutput {
    sink: Option<AudioSink>,
    last_recovery: Instant,
    notice: OnceNotice,
}

impl AudioOutput {
    pub(super) fn start() -> Self {
        let mut output = Self {
            sink: AudioSink::new(),
            last_recovery: Instant::now(),
            notice: OnceNotice::default(),
        };
        if output.sink.is_none() {
            telemetry::typed_error(
                "ERR_AUDIO_OUTPUT_UNAVAILABLE",
                "speech",
                "no usable audio output device; replies will remain text-only",
                serde_json::json!({}),
            );
            output.report_missing();
        }
        output
    }

    pub(super) fn sink(&self) -> Option<&AudioSink> {
        self.sink.as_ref()
    }

    pub(super) fn is_playing(&self) -> bool {
        self.sink.as_ref().is_some_and(AudioSink::is_playing)
    }

    /// Rebuild a failed sink, or retry a missing one every two seconds.
    pub(super) fn maintain(&mut self) {
        let failed = self.sink.as_ref().is_some_and(AudioSink::needs_rebuild);
        let retry_missing =
            self.sink.is_none() && self.last_recovery.elapsed() >= MISSING_SINK_RETRY;
        if !failed && !retry_missing {
            return;
        }
        let dropped_samples = self
            .sink
            .as_ref()
            .map(AudioSink::queued_samples)
            .unwrap_or(0);
        self.sink = AudioSink::new();
        self.last_recovery = Instant::now();
        telemetry::event(
            "audio_output_rebuilt",
            "speech",
            Privacy::Safe,
            serde_json::json!({
                "ok": self.sink.is_some(),
                "dropped_output_samples": dropped_samples,
            }),
        );
        if self.sink.is_none() {
            self.report_missing();
        }
    }

    fn report_missing(&mut self) {
        self.notice.show(|| {
            overlay::push_log("(no audio output device - replies shown as text only)".to_string());
            failure_notice::audio_output_unavailable();
        });
    }
}
