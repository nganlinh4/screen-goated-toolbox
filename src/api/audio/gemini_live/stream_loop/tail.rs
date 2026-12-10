//! The bounded wait for final transcriptions after recording stops.

use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::HWND;

use super::seam::{StreamClock, StreamSession};
use crate::api::gemini_live::ready_session::LivePoll;
use crate::overlay::result::update_window_text;

/// Wait for final transcriptions after recording stops.
pub(in super::super) struct FinalTranscriptionsContext<'a> {
    pub(in super::super) session: &'a mut dyn StreamSession,
    pub(in super::super) accumulated_text: &'a Arc<Mutex<String>>,
    pub(in super::super) transcribe_text: &'a mut crate::api::gemini_transcribe::TranscriptState,
    pub(in super::super) auto_paste: &'a crate::overlay::utils::StreamingAutoPaste,
    pub(in super::super) uses_interim_transcripts: bool,
    pub(in super::super) streaming_hwnd: Option<HWND>,
    pub(in super::super) abort_signal: &'a AtomicBool,
    pub(in super::super) clock: &'a dyn StreamClock,
}

const TAIL_INITIAL_MS: u64 = 1_200;
const TAIL_EXTENSION_MS: u64 = 700;
const TAIL_MAX_MS: u64 = 5_000;

pub(in super::super) fn wait_for_final_transcriptions(context: FinalTranscriptionsContext<'_>) {
    let FinalTranscriptionsContext {
        session,
        accumulated_text,
        transcribe_text,
        auto_paste,
        uses_interim_transcripts,
        streaming_hwnd,
        abort_signal,
        clock,
    } = context;
    let mut conclude_end = clock.now() + Duration::from_millis(TAIL_INITIAL_MS);
    let max_stop_time = clock.now() + Duration::from_millis(TAIL_MAX_MS);
    let extension = Duration::from_millis(TAIL_EXTENSION_MS);

    println!("[GeminiLiveStream] Waiting for tail...");

    while clock.now() < conclude_end && clock.now() < max_stop_time {
        if abort_signal.load(Ordering::Relaxed) {
            break;
        }
        match session.poll() {
            Ok(LivePoll::Frame(frame)) => {
                if uses_interim_transcripts {
                    if transcribe_text.apply_update(
                        frame.interim_input_transcript.as_deref(),
                        frame.input_transcript.as_deref(),
                    ) {
                        super::publish_transcript(transcribe_text, accumulated_text, auto_paste);
                        if let Some(h) = streaming_hwnd {
                            update_window_text(h, &transcribe_text.display());
                        }
                        conclude_end = extend_tail_deadline(
                            conclude_end,
                            clock.now(),
                            extension,
                            max_stop_time,
                        );
                    }
                } else if let Some(t) = frame.input_transcript
                    && !t.is_empty()
                {
                    if let Ok(mut txt) = accumulated_text.lock() {
                        txt.push_str(&t);
                        if let Some(h) = streaming_hwnd {
                            update_window_text(h, &txt);
                        }
                    }
                    if !abort_signal.load(Ordering::Relaxed) {
                        auto_paste.final_text(&t);
                    }
                    conclude_end =
                        extend_tail_deadline(conclude_end, clock.now(), extension, max_stop_time);
                }
            }
            Ok(LivePoll::Idle) => {
                clock.sleep(Duration::from_millis(20));
            }
            Ok(LivePoll::Unparsed { .. }) => {}
            Ok(LivePoll::PeerClosed(_) | LivePoll::ServerError(_)) | Err(_) => break,
        }
    }
}

fn extend_tail_deadline(
    current: Instant,
    now: Instant,
    extension: Duration,
    limit: Instant,
) -> Instant {
    current.max(now + extension).min(limit)
}

#[cfg(test)]
mod tests {
    use super::extend_tail_deadline;
    use std::time::{Duration, Instant};

    #[test]
    fn active_tail_response_extends_without_shortening_initial_grace() {
        let start = Instant::now();
        let initial = start + Duration::from_millis(1_200);
        let extension = Duration::from_millis(700);
        let limit = start + Duration::from_secs(5);
        assert_eq!(
            extend_tail_deadline(
                initial,
                start + Duration::from_millis(100),
                extension,
                limit
            ),
            initial
        );
        assert_eq!(
            extend_tail_deadline(initial, start + Duration::from_secs(1), extension, limit),
            start + Duration::from_millis(1_700)
        );
        assert_eq!(
            extend_tail_deadline(
                initial,
                start + Duration::from_millis(4_900),
                extension,
                limit
            ),
            limit
        );
        let fixture: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../parity-fixtures/gemini-live-session/dictation-reconnect.json"
        ))
        .unwrap();
        assert_eq!(
            fixture["tailWait"]["initialMs"].as_u64(),
            Some(super::TAIL_INITIAL_MS)
        );
        assert_eq!(
            fixture["tailWait"]["extensionMs"].as_u64(),
            Some(super::TAIL_EXTENSION_MS)
        );
        assert_eq!(
            fixture["tailWait"]["maxMs"].as_u64(),
            Some(super::TAIL_MAX_MS)
        );
    }
}
