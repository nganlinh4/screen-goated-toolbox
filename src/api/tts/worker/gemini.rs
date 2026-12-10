use std::sync::{Arc, atomic::Ordering};
use std::time::{Duration, Instant};

use super::super::manager::TtsManager;
use super::super::types::{AudioEvent, GEMINI_PROVIDER, TtsFailure, TtsRequestProfile};
use super::super::utils::{get_language_instruction_for_code, get_language_instruction_for_text};
use super::super::websocket::{build_tts_setup, build_tts_text, connect_tts_websocket};
use super::open_weights::fail_request;
use super::{acquire_warm_socket, start_warm_up};

use crate::APP;
use crate::api::gemini_live::ready_session::{
    ConnectedLiveSocket, LiveCloseInfo, LivePoll, OpenOptions, peer_close_error,
};
use crate::api::gemini_live::setup_failure::{NO_API_KEY, live_failure_is_transient};

#[cfg(feature = "recorder-worker")]
mod narration_wav;
#[cfg(feature = "recorder-worker")]
pub use narration_wav::synthesize_gemini_live_to_wav_cancel;

/// Reports a failed request as Gemini's; the player shows the cause.
fn fail(tx: &std::sync::mpsc::Sender<AudioEvent>, error: anyhow::Error) {
    fail_request(tx, TtsFailure::new(GEMINI_PROVIDER, error));
}

/// How long Gemini may take to start answering once the text is sent.
const FIRST_RESPONSE_TIMEOUT: Duration = Duration::from_secs(20);
/// How long a started response may go without another message.
const RESPONSE_IDLE_TIMEOUT: Duration = Duration::from_secs(15);

/// Bounds the wait for Gemini's answer: a connection that falls silent fails
/// the request instead of holding the speech queue, while a long response that
/// keeps streaming is never cut off. Shared cases:
/// parity-fixtures/tts-runtime/gemini-response-watch.json.
struct ResponseWatch {
    last_message: Instant,
    answered: bool,
}

impl ResponseWatch {
    fn new(now: Instant) -> Self {
        Self {
            last_message: now,
            answered: false,
        }
    }

    fn message_received(&mut self, now: Instant) {
        self.last_message = now;
        self.answered = true;
    }

    /// The timeout once the current wait has run out.
    fn timed_out(&self, now: Instant) -> Option<anyhow::Error> {
        let (limit, waiting_for) = if self.answered {
            (RESPONSE_IDLE_TIMEOUT, "the rest of the audio")
        } else {
            (FIRST_RESPONSE_TIMEOUT, "a response")
        };
        (now.saturating_duration_since(self.last_message) >= limit).then(|| {
            anyhow::Error::new(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                format!(
                    "Gemini TTS timed out after {}s waiting for {waiting_for}",
                    limit.as_secs()
                ),
            ))
        })
    }
}

pub(super) fn handle_gemini_tts(
    manager: &Arc<TtsManager>,
    request: super::super::types::QueuedRequest,
    tx: std::sync::mpsc::Sender<AudioEvent>,
) {
    // Get API key
    let api_key = {
        match APP.lock() {
            Ok(app) => app.config.gemini_api_key.clone(),
            Err(e) => {
                fail(
                    &tx,
                    anyhow::anyhow!("Failed to lock APP for API key: {e:?}"),
                );
                std::thread::sleep(Duration::from_secs(1));
                return;
            }
        }
    };

    if api_key.trim().is_empty() {
        fail(&tx, anyhow::anyhow!(NO_API_KEY));
        std::thread::sleep(Duration::from_secs(5));
        return;
    }

    // Try warm socket first (saves ~800ms)
    let (socket, used_warm_socket) = if let Some(warm) = acquire_warm_socket(&api_key) {
        (warm, true)
    } else {
        eprintln!("[TTS Worker] Connecting to Gemini WebSocket...");
        let socket_result = connect_tts_websocket(&api_key);
        match socket_result {
            Ok(s) => {
                eprintln!("[TTS Worker] WebSocket connected successfully");
                (s, false)
            }
            Err(e) => {
                fail(&tx, e.context("Gemini TTS connection failed"));
                std::thread::sleep(Duration::from_secs(3));
                return;
            }
        }
    };

    let (current_voice, current_speed, language_instruction) =
        if let Some(profile) = request.req.profile.as_ref() {
            (
                profile.gemini_voice.clone(),
                profile.gemini_speed.clone(),
                playground_language_instruction(&request.req.text, profile),
            )
        } else {
            app_voice_settings(
                &request.req.text,
                request.req.is_realtime,
                get_language_instruction_for_text,
            )
        };
    let current_model = if let Some(profile) = request.req.profile.as_ref() {
        crate::model_config::normalize_tts_gemini_model(&profile.gemini_model).to_string()
    } else {
        let app = APP.lock().unwrap();
        crate::model_config::normalize_tts_gemini_model(&app.config.tts_gemini_live_model)
            .to_string()
    };

    let setup = build_tts_setup(
        &current_model,
        &current_voice,
        &current_speed,
        language_instruction.as_deref(),
    );
    let cancelled = || request.is_cancelled(manager);
    let activate = |socket| {
        ConnectedLiveSocket::from_socket(socket).activate_with(
            setup.clone(),
            tts_open_options(Duration::from_secs(10)),
            cancelled,
        )
    };
    let first_activation = activate(socket);
    let session = if first_activation
        .as_ref()
        .is_err_and(live_failure_is_transient)
        && used_warm_socket
        && !cancelled()
    {
        eprintln!("[TTS Worker] Warm socket was stale; retrying a fresh connection");
        connect_tts_websocket(&api_key).and_then(activate)
    } else {
        first_activation
    };

    if manager.shutdown.load(Ordering::SeqCst) {
        return;
    }

    let mut session = match session {
        Ok(session) => session,
        // An interrupted setup is not a failure to report.
        Err(_) if cancelled() => {
            let _ = tx.send(AudioEvent::End);
            return;
        }
        Err(error) => {
            fail(&tx, error);
            return;
        }
    };
    if cancelled() {
        let _ = session.close();
        let _ = tx.send(AudioEvent::End);
        return;
    }

    // Send request text
    if let Err(e) = session.send_json(&build_tts_text(&request.req.text)) {
        fail(&tx, e.context("Gemini TTS failed to send text"));
        let _ = session.close();
        return;
    }

    // Read loop
    let mut watch = ResponseWatch::new(Instant::now());
    loop {
        if cancelled() {
            let _ = session.close();
            let _ = tx.send(AudioEvent::End);
            break;
        }
        if let Some(timeout) = watch.timed_out(Instant::now()) {
            fail_request(
                &tx,
                TtsFailure::new(GEMINI_PROVIDER, timeout)
                    .with_kind(crate::user_failure::FailureKind::Timeout),
            );
            break;
        }

        match session.poll() {
            Ok(LivePoll::Frame(frame)) => {
                watch.message_received(Instant::now());
                let response_complete = frame.response_complete();
                for audio_data in frame.audio_chunks {
                    if tx.send(AudioEvent::Data(audio_data)).is_err() {
                        let _ = session.close();
                        return;
                    }
                }
                if response_complete {
                    let _ = tx.send(AudioEvent::End);
                    break;
                }
            }
            Ok(LivePoll::PeerClosed(close)) => {
                fail(&tx, premature_close_error(close.as_ref()));
                break;
            }
            Ok(LivePoll::ServerError(report)) => {
                fail(&tx, server_error(report));
                break;
            }
            Ok(LivePoll::Unparsed { .. }) => watch.message_received(Instant::now()),
            Ok(LivePoll::Idle) => {
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(e) => {
                fail(&tx, e.context("Gemini TTS read error"));
                break;
            }
        }
    }

    let _ = session.close();

    // Do not create a transport the manager will immediately discard at shutdown.
    if !manager.shutdown.load(Ordering::SeqCst) {
        start_warm_up(api_key);
    }
}

fn tts_open_options(setup_timeout: Duration) -> OpenOptions {
    OpenOptions {
        setup_timeout,
        setup_read_timeout: Duration::from_millis(200),
        active_read_timeout: Duration::from_millis(50),
    }
}

/// A close before `turnComplete` truncates the clip, so it is a failure. The
/// close itself stays the typed cause (quota, rejected key, outage).
fn premature_close_error(close: Option<&LiveCloseInfo>) -> anyhow::Error {
    let detail = close.map_or_else(
        || "no close details".to_string(),
        |close| format!("code {}: {}", close.code, close.reason),
    );
    peer_close_error(close).context(format!(
        "Gemini TTS connection closed before turn completion ({detail})"
    ))
}

/// A Gemini error frame, kept typed under the familiar one-line summary.
fn server_error(report: crate::user_failure::ProviderError) -> anyhow::Error {
    let summary = format!("Gemini TTS error: {report}");
    report.into_error(summary)
}

/// Voice, speed and language instruction from the app settings. The
/// instruction may wait on remote language detection, so the settings are
/// copied first and the lock is released before it runs.
fn app_voice_settings(
    text: &str,
    is_realtime: bool,
    language_instruction: impl FnOnce(&str, &[crate::config::TtsLanguageCondition]) -> Option<String>,
) -> (String, String, Option<String>) {
    let (voice, speed, conditions) = {
        let app = APP.lock().unwrap();
        (
            app.config.tts_voice.clone(),
            app.config.tts_speed.clone(),
            app.config.tts_language_conditions.clone(),
        )
    };
    let instruction = language_instruction(text, &conditions);
    let speed = if is_realtime {
        "Normal".to_string()
    } else {
        speed
    };
    (voice, speed, instruction)
}

fn playground_language_instruction(text: &str, profile: &TtsRequestProfile) -> Option<String> {
    let language_instruction = profile
        .language_code_override
        .as_deref()
        .and_then(|code| {
            get_language_instruction_for_code(code, &profile.gemini_language_conditions)
        })
        .or_else(|| get_language_instruction_for_text(text, &profile.gemini_language_conditions));
    let custom_instruction = profile.gemini_instruction.trim();
    match (language_instruction, custom_instruction.is_empty()) {
        (Some(language_instruction), false) => {
            Some(format!("{language_instruction} {custom_instruction}"))
        }
        (Some(language_instruction), true) => Some(language_instruction),
        (None, false) => Some(custom_instruction.to_string()),
        (None, true) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn warm_retry_rejects_fatal_server_setup_errors() {
        use crate::api::gemini_live::ready_session::{LiveServerError, LiveSetupServerError};
        let setup = |retryable| {
            anyhow::Error::new(LiveSetupServerError {
                server: LiveServerError {
                    message: "rejected".to_string(),
                    retryable,
                },
            })
        };
        assert!(!live_failure_is_transient(&setup(false)));
        assert!(live_failure_is_transient(&setup(true)));
        assert!(live_failure_is_transient(&anyhow::anyhow!("stale socket")));
    }

    /// A silent response times out but a streaming one does not. Android
    /// replays the same cases in `GeminiTtsDeadlineTest`.
    #[test]
    fn response_watch_matches_the_shared_fixture() {
        // Source-relative: the recorder worker crate compiles this file too.
        let fixture: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../parity-fixtures/tts-runtime/gemini-response-watch.json"
        ))
        .unwrap();
        let ms = |value: &serde_json::Value| value.as_u64().unwrap();
        assert_eq!(
            Duration::from_millis(ms(&fixture["firstResponseTimeoutMs"])),
            FIRST_RESPONSE_TIMEOUT
        );
        assert_eq!(
            Duration::from_millis(ms(&fixture["idleTimeoutMs"])),
            RESPONSE_IDLE_TIMEOUT
        );
        let kind = fixture["failureKind"].as_str().unwrap();
        for case in fixture["cases"].as_array().unwrap() {
            let name = &case["name"];
            let sent = Instant::now();
            let at = |offset: u64| sent + Duration::from_millis(offset);
            let mut watch = ResponseWatch::new(sent);
            for event in case["events"].as_array().unwrap() {
                if let Some(time) = event["messageAtMs"].as_u64() {
                    watch.message_received(at(time));
                } else if let Some(every) = event["streamEveryMs"].as_u64() {
                    let step = usize::try_from(every).unwrap();
                    for time in (every..=ms(&event["untilMs"])).step_by(step) {
                        assert!(watch.timed_out(at(time)).is_none(), "{name} at {time}");
                        watch.message_received(at(time));
                    }
                } else {
                    let time = ms(&event["checkAtMs"]);
                    let timeout = watch.timed_out(at(time));
                    assert_eq!(
                        timeout.as_ref().map(ToString::to_string).as_deref(),
                        event["timeout"].as_str(),
                        "{name} at {time}"
                    );
                    if let Some(error) = timeout {
                        assert_eq!(crate::user_failure::failure_kind(&error).code(), kind);
                    }
                }
            }
        }
    }

    #[test]
    fn premature_close_keeps_the_typed_cause_and_its_detail() {
        let close = LiveCloseInfo {
            code: 1011,
            reason: "You exceeded your current quota.".to_string(),
        };
        let error = premature_close_error(Some(&close));
        assert_eq!(
            error.to_string(),
            "Gemini TTS connection closed before turn completion (code 1011: You exceeded your current quota.)"
        );
        assert_eq!(
            crate::user_failure::failure_kind(&error),
            crate::user_failure::FailureKind::QuotaExhausted
        );
    }

    #[test]
    fn app_settings_are_not_locked_while_the_language_is_detected() {
        let mut detected = false;
        let (_, speed, instruction) = app_voice_settings("xin chào", true, |text, _| {
            assert!(
                super::super::worker_edge::settings_tests::app_lock_is_free(),
                "the app settings lock is held during detection"
            );
            detected = text == "xin chào";
            Some("Speak Vietnamese.".to_string())
        });
        assert!(detected);
        assert_eq!(speed, "Normal");
        assert_eq!(instruction.as_deref(), Some("Speak Vietnamese."));
    }
}
