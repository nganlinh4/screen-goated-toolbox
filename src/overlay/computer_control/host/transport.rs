//! Windows `HostTransport` adapter backed by `UREQ_AGENT`, `stream_gemini_generate`,
//! and `ConnectedLiveSocket` / `ReadyLiveSession`.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use anyhow::{Context, Result, ensure};
use serde_json::Value;
use sgt_control_core::host::{
    Cancel, HostLiveSocket, HostTransport, HttpResponse, LiveFunctionCall, LiveGoAway,
    LivePoll as CoreLivePoll, LiveServerFrame as CoreLiveServerFrame, LiveSessionResumption,
    LiveTextPart, LiveTransportError, StreamOutcome,
};

use crate::api::client::{RequestTimeouts, UREQ_AGENT};
use crate::api::gemini_generate::{GeminiGenerateRequest, stream_gemini_generate};
use crate::api::gemini_live::ready_session::{
    ConnectedLiveSocket, LivePoll as WinLivePoll, LiveSetupServerError, OpenOptions,
    ReadyLiveSession,
};
use crate::api::gemini_live::server_frame::LiveServerFrame as WinLiveServerFrame;
use crate::api::gemini_live::setup::MediaResolution;
use crate::api::gemini_live::setup_failure::live_failure_is_transient;
use crate::user_failure::{ProviderError as WinProviderError, typed_cause};

const CANCEL_POLL_INTERVAL: Duration = Duration::from_millis(25);
const ACTIVE_READ_TIMEOUT: Duration = Duration::from_millis(8);

pub(in crate::overlay::computer_control) struct WindowsHostTransport;

struct CancelBridge {
    flag: Arc<AtomicBool>,
    done: Arc<AtomicBool>,
}

impl CancelBridge {
    fn new(cancel: &Cancel) -> Self {
        let flag = Arc::new(AtomicBool::new(cancel.is_set()));
        let done = Arc::new(AtomicBool::new(false));
        let watch_cancel = cancel.clone();
        let watch_flag = Arc::clone(&flag);
        let watch_done = Arc::clone(&done);
        std::thread::spawn(move || {
            while !watch_done.load(Ordering::Relaxed) {
                if watch_cancel.is_set() {
                    watch_flag.store(true, Ordering::SeqCst);
                    break;
                }
                std::thread::sleep(CANCEL_POLL_INTERVAL);
            }
        });
        Self { flag, done }
    }

    fn as_option(&self) -> Option<Arc<AtomicBool>> {
        Some(Arc::clone(&self.flag))
    }
}

impl Drop for CancelBridge {
    fn drop(&mut self) {
        self.done.store(true, Ordering::Relaxed);
    }
}

impl HostTransport for WindowsHostTransport {
    fn http_post_json(
        &self,
        url: &str,
        headers: &[(String, String)],
        body: &str,
        timeout: Duration,
        cancel: &Cancel,
    ) -> Result<HttpResponse> {
        ensure!(!cancel.is_set(), "request cancelled");
        let mut request = UREQ_AGENT
            .post(url)
            .config()
            .timeout_global(Some(timeout))
            .http_status_as_error(false)
            .build();
        for (name, value) in headers {
            request = request.header(name, value);
        }
        let mut response = request.send(body)?;
        let status = response.status().as_u16();
        let body = response.body_mut().read_to_string()?;
        ensure!(!cancel.is_set(), "request cancelled");
        Ok(HttpResponse { status, body })
    }

    fn gemini_generate_stream(
        &self,
        api_model: &str,
        api_key: &str,
        request_json: &Value,
        timeout: Duration,
        cancel: &Cancel,
        on_chunk: &mut dyn FnMut(&str),
    ) -> Result<String> {
        self.gemini_generate_stream_with_outcome(
            api_model,
            api_key,
            request_json,
            timeout,
            cancel,
            on_chunk,
        )
        .result
    }

    fn gemini_generate_stream_with_outcome(
        &self,
        api_model: &str,
        api_key: &str,
        request_json: &Value,
        timeout: Duration,
        cancel: &Cancel,
        on_chunk: &mut dyn FnMut(&str),
    ) -> StreamOutcome {
        if cancel.is_set() {
            return StreamOutcome {
                result: Err(anyhow::anyhow!("request cancelled")),
                saw_transient_retry: false,
            };
        }
        let parts = request_json
            .pointer("/contents/0/parts")
            .cloned()
            .unwrap_or_else(|| Value::Array(Vec::new()));
        let response_schema = request_json.pointer("/generationConfig/responseSchema");
        let thinking_level = request_json
            .pointer("/generationConfig/thinkingConfig/thinkingLevel")
            .and_then(Value::as_str);
        let media_resolution = request_json
            .pointer("/generationConfig/mediaResolution")
            .and_then(Value::as_str)
            .and_then(|res| match res {
                "MEDIA_RESOLUTION_LOW" => Some(MediaResolution::Low),
                _ => None,
            });
        let enable_google_search = request_json
            .get("tools")
            .and_then(Value::as_array)
            .is_some_and(|tools| tools.iter().any(|t| t.get("googleSearch").is_some()));

        let bridge = CancelBridge::new(cancel);
        let token = bridge.as_option();
        let mut saw_transient_retry = false;
        let mut retry_observer = |_delay: Duration| {
            saw_transient_retry = true;
        };
        let result = stream_gemini_generate(
            GeminiGenerateRequest {
                parts,
                model: api_model,
                api_key,
                streaming: true,
                ui_language: "en",
                cancel_token: &token,
                error_label: Some("control"),
                request_timeout: Some(RequestTimeouts::uniform(timeout)),
                response_schema,
                audio_transcription_config: None,
                media_resolution,
                enable_google_search,
                thinking_level,
                retry_observer: Some(&mut retry_observer),
            },
            &mut |chunk| on_chunk(chunk),
        );
        StreamOutcome {
            result,
            saw_transient_retry,
        }
    }

    fn open_live_socket(
        &self,
        url: &str,
        setup_json: &str,
        cancel: &Cancel,
    ) -> Result<Box<dyn HostLiveSocket>> {
        let key = extract_api_key(url)?;
        let setup: Value =
            serde_json::from_str(setup_json).context("parse Gemini Live setup JSON")?;
        let stopped = || cancel.is_set();
        let options = OpenOptions {
            active_read_timeout: ACTIVE_READ_TIMEOUT,
            ..OpenOptions::default()
        };
        let session = ConnectedLiveSocket::connect_cancellable(&key, &stopped)
            .and_then(|socket| socket.activate_with(setup, options, stopped))
            .map_err(classify_windows_live_error)?;
        Ok(Box::new(WindowsLiveSocket { session }))
    }
}

struct WindowsLiveSocket {
    session: ReadyLiveSession,
}

impl HostLiveSocket for WindowsLiveSocket {
    fn send_text(&mut self, json: &str) -> Result<()> {
        let payload: Value = serde_json::from_str(json).context("parse outgoing Live JSON")?;
        self.session.send_json(&payload)
    }

    fn poll(&mut self, _timeout: Duration) -> Result<CoreLivePoll> {
        convert_win_poll(self.session.poll()?)
    }

    fn close(&mut self) {
        let _ = self.session.close();
    }
}

fn convert_win_poll(poll: WinLivePoll) -> Result<CoreLivePoll> {
    match poll {
        WinLivePoll::Frame(frame) => {
            if let Some(err) = frame.server_error() {
                return Err(anyhow::Error::new(LiveTransportError::ServerError {
                    code: err.http_status,
                    status: err.status,
                    message: err.message,
                }));
            }
            Ok(CoreLivePoll::Frame(Box::new(convert_frame(*frame))))
        }
        WinLivePoll::Idle => Ok(CoreLivePoll::Timeout),
        WinLivePoll::Unparsed { .. } => Ok(CoreLivePoll::Timeout),
        WinLivePoll::PeerClosed(info) => Ok(CoreLivePoll::Closed {
            code: info.as_ref().map(|c| c.code),
            reason: info.map(|c| c.reason).unwrap_or_default(),
        }),
        WinLivePoll::ServerError(err) => Err(anyhow::Error::new(LiveTransportError::ServerError {
            code: err.http_status,
            status: err.status,
            message: err.message,
        })),
    }
}

fn classify_windows_live_error(error: anyhow::Error) -> anyhow::Error {
    let transient = live_failure_is_transient(&error);
    if let Some(setup) = typed_cause::<LiveSetupServerError>(&error) {
        return anyhow::Error::new(LiveTransportError::SetupFailed {
            transient: setup.server.retryable,
            message: format!("{error:#}"),
        });
    }
    if let Some(report) = typed_cause::<WinProviderError>(&error) {
        if report.close_code.is_some() {
            return anyhow::Error::new(LiveTransportError::PeerClosed {
                code: report.close_code,
                reason: report.message.clone(),
            });
        }
        return anyhow::Error::new(LiveTransportError::ServerError {
            code: report.http_status,
            status: report.status.clone(),
            message: report.message.clone(),
        });
    }
    anyhow::Error::new(LiveTransportError::Transport {
        transient,
        message: format!("{error:#}"),
    })
}

fn extract_api_key(url_str: &str) -> Result<String> {
    let parsed = url::Url::parse(url_str).context("parse Live WebSocket URL")?;
    parsed
        .query_pairs()
        .find(|(k, _)| k == "key")
        .map(|(_, v)| v.into_owned())
        .filter(|k| !k.trim().is_empty())
        .context("Live WebSocket URL missing key query parameter")
}

fn convert_frame(frame: WinLiveServerFrame) -> CoreLiveServerFrame {
    CoreLiveServerFrame {
        setup_complete: frame.setup_complete,
        server_content_present: frame.server_content_present,
        text_parts: frame
            .text_parts
            .into_iter()
            .map(|p| LiveTextPart {
                text: p.text,
                thought: p.thought,
            })
            .collect(),
        audio_chunks: frame.audio_chunks,
        interim_input_transcript: frame.interim_input_transcript,
        input_transcript: frame.input_transcript,
        output_transcript: frame.output_transcript,
        turn_complete: frame.turn_complete,
        generation_complete: frame.generation_complete,
        interaction_status: frame.interaction_status,
        interrupted: frame.interrupted,
        error: frame.error,
        error_status: frame.error_status,
        error_code: frame.error_code,
        tool_calls: frame
            .tool_calls
            .into_iter()
            .map(|c| LiveFunctionCall {
                id: c.id,
                name: c.name,
                args: c.args,
            })
            .collect(),
        tool_call_present: frame.tool_call_present,
        tool_cancellation_ids: frame.tool_cancellation_ids,
        go_away: frame.go_away.map(|g| LiveGoAway {
            time_left: g.time_left,
        }),
        session_resumption: frame.session_resumption.map(|r| LiveSessionResumption {
            handle: r.handle,
            resumable: r.resumable,
        }),
        usage_metadata: frame.usage_metadata,
        recognized: frame.recognized,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extract_api_key_reads_query_parameter() {
        let key = extract_api_key("wss://example.test/ws?key=abc123&other=1").unwrap();
        assert_eq!(key, "abc123");
        assert!(extract_api_key("wss://example.test/ws").is_err());
    }

    #[test]
    fn server_error_poll_returns_typed_error_instead_of_frame() {
        let err = convert_win_poll(WinLivePoll::ServerError(WinProviderError {
            provider: Some("google"),
            http_status: Some(503),
            status: Some("UNAVAILABLE".into()),
            message: "retry later".into(),
            ..WinProviderError::default()
        }))
        .expect_err("ServerError must not become a LivePoll::Frame");
        assert_eq!(
            err.downcast_ref::<LiveTransportError>(),
            Some(&LiveTransportError::ServerError {
                code: Some(503),
                status: Some("UNAVAILABLE".into()),
                message: "retry later".into(),
            })
        );
    }

    #[test]
    fn classify_windows_live_error_preserves_head_transience_rules() {
        let bad_key = anyhow::Error::new(WinProviderError {
            provider: Some("google"),
            close_code: Some(1008),
            message: "API key expired. Please renew the API key.".into(),
            ..WinProviderError::default()
        });
        let classified = classify_windows_live_error(bad_key);
        assert!(!sgt_control_core::live_failure_is_transient(&classified));

        let reset = anyhow::anyhow!("read Gemini Live setup response: connection reset");
        let classified_reset = classify_windows_live_error(reset);
        assert!(sgt_control_core::live_failure_is_transient(
            &classified_reset
        ));
    }
}
