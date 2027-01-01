//! Setup-gated Gemini Live WebSocket sessions.
//!
//! A [`ConnectedLiveSocket`] owns a transport connection that is not yet safe
//! for normal Live traffic. It can become a [`ReadyLiveSession`] only after the
//! server structurally acknowledges the setup payload. Feature-specific loops
//! remain responsible for reconnect, replay, completion, and shutdown policy.

use std::collections::VecDeque;
use std::error::Error;
use std::fmt;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};
use serde_json::Value;
use tungstenite::Message;

use super::server_frame::{LiveServerFrame, parse_server_frame};
use super::setup_failure::live_report_is_transient;
#[cfg(not(feature = "recorder-worker"))]
use super::transport::connect_websocket_cancellable;
#[cfg(all(test, not(feature = "recorder-worker")))]
use super::transport::connect_websocket_to;
use super::transport::{LiveSocket, connect_websocket, is_transient_socket_read_error};
use crate::user_failure::ProviderError;

/// Timeouts used while promoting a connected transport into a ready session.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct OpenOptions {
    /// Maximum time to wait for the server's top-level `setupComplete` field.
    pub setup_timeout: Duration,
    /// Read timeout while setup is pending, which bounds cancellation latency.
    pub setup_read_timeout: Duration,
    /// Read timeout installed only after setup has been acknowledged.
    pub active_read_timeout: Duration,
}

impl Default for OpenOptions {
    fn default() -> Self {
        Self {
            setup_timeout: Duration::from_secs(15),
            setup_read_timeout: Duration::from_millis(200),
            active_read_timeout: Duration::from_millis(50),
        }
    }
}

impl OpenOptions {
    fn validate(self) -> Result<Self> {
        ensure!(
            !self.setup_timeout.is_zero(),
            "setup timeout must be non-zero"
        );
        ensure!(
            !self.setup_read_timeout.is_zero(),
            "setup read timeout must be non-zero"
        );
        ensure!(
            !self.active_read_timeout.is_zero(),
            "active read timeout must be non-zero"
        );
        Ok(self)
    }
}

/// Owned details from a peer WebSocket close frame.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LiveCloseInfo {
    pub code: u16,
    pub reason: String,
}

impl LiveCloseInfo {
    /// The close as Gemini reported it; the reason carries the real cause
    /// (quota, rejected key, unsupported model).
    pub fn report(&self) -> ProviderError {
        let message = if self.reason.trim().is_empty() {
            "the connection closed without a reason".to_string()
        } else {
            self.reason.clone()
        };
        ProviderError {
            provider: Some("google"),
            close_code: Some(self.code),
            message,
            ..ProviderError::default()
        }
    }
}

/// A peer close, with or without a close frame, as an error that keeps its
/// cause. A close without a frame is a dropped connection.
pub fn peer_close_error(close: Option<&LiveCloseInfo>) -> anyhow::Error {
    close.map_or_else(
        || {
            anyhow::Error::new(std::io::Error::new(
                std::io::ErrorKind::ConnectionAborted,
                "Gemini Live connection closed without a close frame",
            ))
        },
        |close| anyhow::Error::new(close.report()),
    )
}

/// A Gemini Live server error received during setup, with whether a fresh
/// session can clear it. Attached as context to the [`ProviderError`] it came
/// from.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LiveServerError {
    pub message: String,
    pub retryable: bool,
}

impl fmt::Display for LiveServerError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl Error for LiveServerError {}

/// A server error received before setup activation completed.
#[derive(Debug)]
pub struct LiveSetupServerError {
    pub server: LiveServerError,
}

impl fmt::Display for LiveSetupServerError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "Gemini Live setup error: {}", self.server)
    }
}

impl Error for LiveSetupServerError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        Some(&self.server)
    }
}

/// One structurally classified read from an active Gemini Live session.
#[derive(Clone, Debug, PartialEq)]
pub enum LivePoll {
    /// A decoded Gemini Live protocol frame.
    Frame(Box<LiveServerFrame>),
    /// No protocol frame arrived before the active read timeout.
    Idle,
    /// A text or binary payload was not valid Gemini Live JSON.
    Unparsed {
        payload: String,
        wire_format: LiveWireFormat,
    },
    /// The peer sent a WebSocket close frame (or closed without one).
    PeerClosed(Option<LiveCloseInfo>),
    /// The server sent a top-level Gemini Live error payload; decide whether
    /// to reconnect with [`live_report_is_transient`].
    ServerError(ProviderError),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LiveWireFormat {
    Text,
    Binary,
}

/// A TLS WebSocket transport that has not completed Gemini Live setup.
pub struct ConnectedLiveSocket {
    socket: LiveSocket,
}

impl ConnectedLiveSocket {
    /// Connect to the canonical Gemini Live endpoint.
    pub fn connect(api_key: &str) -> Result<Self> {
        Ok(Self::from_socket(connect_websocket(api_key)?))
    }

    /// Connect to the canonical endpoint, abandoning the bounded connection
    /// setup as soon as `cancelled` turns true. Host-only: the recorder worker never connects this way.
    #[cfg(not(feature = "recorder-worker"))]
    pub fn connect_cancellable(api_key: &str, cancelled: &impl Fn() -> bool) -> Result<Self> {
        Ok(Self::from_socket(connect_websocket_cancellable(
            api_key, cancelled,
        )?))
    }

    /// Connect to an alternate Gemini Live endpoint, for the test-only
    /// protocol probes and endpoint-version checks.
    #[cfg(all(test, not(feature = "recorder-worker")))]
    pub fn connect_to(base_url: &str, api_key: &str) -> Result<Self> {
        Ok(Self::from_socket(connect_websocket_to(base_url, api_key)?))
    }

    /// Wrap an already-connected transport, such as a transport-only warm pool
    /// entry. No setup readiness is inferred from the raw socket.
    pub fn from_socket(socket: LiveSocket) -> Self {
        Self { socket }
    }

    pub(crate) fn shutdown_handle(&self) -> Result<std::net::TcpStream> {
        Ok(self.socket.get_ref().get_ref().try_clone()?)
    }

    /// Send setup and wait for its structural acknowledgment using default
    /// timeouts and no cancellation source (test-only probes).
    #[cfg(all(test, not(feature = "recorder-worker")))]
    pub fn activate(self, setup: Value) -> Result<ReadyLiveSession> {
        self.activate_with(setup, OpenOptions::default(), || false)
    }

    /// Promote this transport into an active session.
    ///
    /// The setup polling timeout is installed before the payload is written so
    /// deadline and cancellation checks cannot be hidden behind the transport's
    /// longer connection-time read timeout. A top-level error wins even if the
    /// same frame also contains `setupComplete`.
    pub fn activate_with(
        self,
        setup: Value,
        options: OpenOptions,
        mut cancelled: impl FnMut() -> bool,
    ) -> Result<ReadyLiveSession> {
        let options = options.validate()?;
        let mut socket = self.socket;
        let mut pending_polls = VecDeque::new();
        let deadline = Instant::now()
            .checked_add(options.setup_timeout)
            .context("setup deadline overflow")?;

        // This must happen before setup is sent. Otherwise the first read can
        // block for the transport's 30-second connection timeout.
        set_read_timeout(
            &mut socket,
            options.setup_read_timeout.min(options.setup_timeout),
        )
        .context("set Gemini Live setup read timeout")?;

        ensure!(!cancelled(), "Gemini Live setup cancelled");
        socket
            .write(Message::Text(setup.to_string().into()))
            .context("send Gemini Live setup")?;
        socket.flush().context("flush Gemini Live setup")?;

        loop {
            ensure!(!cancelled(), "Gemini Live setup cancelled");
            let now = Instant::now();
            ensure!(now < deadline, "Gemini Live setup timed out");

            // Tighten the final poll so the configured deadline, rather than a
            // longer read timeout, remains the upper bound.
            set_read_timeout(
                &mut socket,
                options.setup_read_timeout.min(deadline.duration_since(now)),
            )
            .context("update Gemini Live setup read timeout")?;

            let read_result = socket.read();
            ensure!(!cancelled(), "Gemini Live setup cancelled");
            ensure!(Instant::now() < deadline, "Gemini Live setup timed out");

            let signal = match read_result {
                Ok(Message::Text(text)) => {
                    classify_setup_message(text.as_str(), LiveWireFormat::Text)
                }
                Ok(Message::Binary(bytes)) => {
                    let text = String::from_utf8_lossy(&bytes);
                    classify_setup_message(&text, LiveWireFormat::Binary)
                }
                Ok(Message::Close(frame)) => {
                    return Err(peer_close_error(frame.as_ref().map(close_info).as_ref()));
                }
                Ok(_) => continue,
                Err(error) if is_transient_socket_read_error(&error) => {
                    // Some Windows WouldBlock/overlapped-I/O errors can return
                    // immediately even with a read timeout installed.
                    std::thread::sleep(Duration::from_millis(2));
                    continue;
                }
                Err(error) => return Err(error).context("read Gemini Live setup response"),
            };

            match signal {
                SetupSignal::Pending(poll) => pending_polls.extend(poll),
                SetupSignal::Complete(poll) => {
                    pending_polls.extend(poll);
                    break;
                }
                SetupSignal::ServerError(report) => {
                    let server = LiveServerError {
                        message: report.message.clone(),
                        retryable: live_report_is_transient(&report),
                    };
                    return Err(anyhow::Error::new(report).context(LiveSetupServerError { server }));
                }
            }
        }

        set_read_timeout(&mut socket, options.active_read_timeout)
            .context("set Gemini Live active read timeout")?;
        Ok(ReadyLiveSession {
            socket,
            closed: false,
            pending_polls,
        })
    }
}

/// A Gemini Live transport whose setup has been acknowledged by the server.
pub struct ReadyLiveSession {
    socket: LiveSocket,
    closed: bool,
    pending_polls: VecDeque<LivePoll>,
}

impl ReadyLiveSession {
    pub(crate) fn shutdown_handle(&self) -> Result<std::net::TcpStream> {
        Ok(self.socket.get_ref().get_ref().try_clone()?)
    }

    /// Send and flush one JSON protocol payload.
    pub fn send_json(&mut self, payload: &Value) -> Result<()> {
        ensure!(!self.closed, "Gemini Live session is closed");
        self.socket
            .write(Message::Text(payload.to_string().into()))
            .context("send Gemini Live payload")?;
        self.socket.flush().context("flush Gemini Live payload")?;
        Ok(())
    }

    /// Send one PCM16 realtime-input frame after setup acknowledgement.
    pub fn send_audio_pcm(&mut self, samples: &[i16], sample_rate: u32) -> Result<()> {
        self.send_json(&super::client_message::realtime_audio_pcm(
            samples,
            sample_rate,
        ))
    }

    /// Send already-encoded little-endian PCM bytes after setup acknowledgement.
    pub fn send_audio_bytes(&mut self, bytes: &[u8], sample_rate: u32) -> Result<()> {
        self.send_json(&super::client_message::realtime_audio_bytes(
            bytes,
            sample_rate,
        ))
    }

    /// End the current realtime audio input stream.
    pub fn end_audio_stream(&mut self) -> Result<()> {
        self.send_json(&super::client_message::audio_stream_end())
    }

    /// Read and structurally classify one server message.
    pub fn poll(&mut self) -> Result<LivePoll> {
        self.poll_with_observer(|_| {})
    }

    /// Inspect fixture-session wire frames without changing production parsing.
    #[cfg(all(test, not(feature = "recorder-worker")))]
    pub fn poll_observed(&mut self, observe: impl FnMut(&str)) -> Result<LivePoll> {
        self.poll_with_observer(observe)
    }

    fn poll_with_observer(&mut self, mut observe: impl FnMut(&str)) -> Result<LivePoll> {
        if let Some(poll) = self.pending_polls.pop_front() {
            return Ok(poll);
        }
        if self.closed {
            return Ok(LivePoll::PeerClosed(None));
        }

        match self.socket.read() {
            Ok(Message::Text(text)) => {
                observe(text.as_str());
                Ok(classify_active_message(text.as_str(), LiveWireFormat::Text))
            }
            Ok(Message::Binary(bytes)) => {
                let text = String::from_utf8_lossy(&bytes);
                observe(&text);
                Ok(classify_active_message(&text, LiveWireFormat::Binary))
            }
            Ok(Message::Close(frame)) => {
                self.closed = true;
                Ok(LivePoll::PeerClosed(frame.as_ref().map(close_info)))
            }
            Ok(_) => Ok(LivePoll::Idle),
            Err(error) if is_transient_socket_read_error(&error) => Ok(LivePoll::Idle),
            Err(error) => Err(error).context("read Gemini Live session"),
        }
    }

    /// Best-effort protocol close. Repeated closes are harmless.
    pub fn close(&mut self) -> Result<()> {
        if self.closed {
            return Ok(());
        }
        self.closed = true;
        self.socket.close(None).context("close Gemini Live session")
    }
}

#[derive(Clone, Debug, PartialEq)]
enum SetupSignal {
    Pending(Option<LivePoll>),
    Complete(Option<LivePoll>),
    ServerError(ProviderError),
}

fn classify_setup_message(message: &str, wire_format: LiveWireFormat) -> SetupSignal {
    let Ok(frame) = parse_server_frame(message) else {
        return SetupSignal::Pending(Some(LivePoll::Unparsed {
            payload: message.to_string(),
            wire_format,
        }));
    };
    if let Some(report) = frame.server_error() {
        return SetupSignal::ServerError(report);
    }
    let setup_complete = frame.setup_complete;
    let post_setup_poll = (!setup_complete || frame.has_post_setup_observation())
        .then_some(LivePoll::Frame(Box::new(frame)));
    if setup_complete {
        return SetupSignal::Complete(post_setup_poll);
    }
    SetupSignal::Pending(post_setup_poll)
}

fn classify_active_message(message: &str, wire_format: LiveWireFormat) -> LivePoll {
    let Ok(frame) = parse_server_frame(message) else {
        return LivePoll::Unparsed {
            payload: message.to_string(),
            wire_format,
        };
    };
    if let Some(report) = frame.server_error() {
        return LivePoll::ServerError(report);
    }
    LivePoll::Frame(Box::new(frame))
}

fn set_read_timeout(socket: &mut LiveSocket, timeout: Duration) -> Result<()> {
    ensure!(!timeout.is_zero(), "socket read timeout must be non-zero");
    socket.get_mut().get_mut().set_read_timeout(Some(timeout))?;
    Ok(())
}

pub(crate) fn close_info(frame: &tungstenite::protocol::CloseFrame) -> LiveCloseInfo {
    LiveCloseInfo {
        code: frame.code.into(),
        reason: frame.reason.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setup_error_wins_over_setup_completion() {
        let signal = classify_setup_message(
            r#"{"setupComplete":{},"error":{"message":"rejected"}}"#,
            LiveWireFormat::Text,
        );
        let SetupSignal::ServerError(report) = signal else {
            panic!("expected a setup server error, got {signal:?}");
        };
        assert_eq!(report.message, "rejected");
        assert!(!live_report_is_transient(&report));
    }

    #[test]
    fn setup_completion_requires_structural_protocol_field() {
        assert_eq!(
            classify_setup_message(r#"{"setupComplete":{}}"#, LiveWireFormat::Text,),
            SetupSignal::Complete(None)
        );
        assert!(matches!(
            classify_setup_message(r#"{"errorText":"setupComplete"}"#, LiveWireFormat::Text,),
            SetupSignal::Pending(Some(LivePoll::Frame(_)))
        ));
    }

    #[test]
    fn setup_frame_content_is_preserved_for_the_ready_session() {
        let signal = classify_setup_message(
            r#"{"setupComplete":{},"serverContent":{"modelTurn":{"parts":[{"text":"ready"}]}}}"#,
            LiveWireFormat::Text,
        );
        let SetupSignal::Complete(Some(LivePoll::Frame(frame))) = signal else {
            panic!("expected combined setup frame to be retained");
        };
        assert_eq!(frame.text_parts[0].text, "ready");
    }

    #[test]
    fn active_error_is_not_reported_as_a_healthy_frame() {
        let poll = classify_active_message(
            r#"{"serverContent":{"turnComplete":true},"error":{"message":"failed"}}"#,
            LiveWireFormat::Text,
        );
        let LivePoll::ServerError(report) = poll else {
            panic!("expected a server error, got {poll:?}");
        };
        assert_eq!(report.message, "failed");
        assert!(!live_report_is_transient(&report));
    }

    #[test]
    fn active_server_errors_keep_their_status_and_quota_is_final() {
        let report = |frame: &str| match classify_active_message(frame, LiveWireFormat::Text) {
            LivePoll::ServerError(report) => report,
            other => panic!("expected a server error, got {other:?}"),
        };
        let unavailable =
            report(r#"{"error":{"code":503,"status":"UNAVAILABLE","message":"retry"}}"#);
        assert_eq!(unavailable.status.as_deref(), Some("UNAVAILABLE"));
        assert!(live_report_is_transient(&unavailable));
        let quota = report(
            r#"{"error":{"code":429,"status":"RESOURCE_EXHAUSTED","message":"You exceeded your current quota."}}"#,
        );
        assert!(!live_report_is_transient(&quota));
    }

    #[test]
    fn setup_server_error_keeps_the_report_and_the_setup_marker() {
        let report = ProviderError {
            provider: Some("google"),
            http_status: Some(429),
            status: Some("RESOURCE_EXHAUSTED".into()),
            message: "quota".into(),
            ..ProviderError::default()
        };
        let server = LiveServerError {
            message: report.message.clone(),
            retryable: live_report_is_transient(&report),
        };
        let error = anyhow::Error::new(report.clone()).context(LiveSetupServerError { server });
        assert!(
            !error
                .downcast_ref::<LiveSetupServerError>()
                .unwrap()
                .server
                .retryable
        );
        assert_eq!(
            crate::user_failure::typed_cause::<ProviderError>(&error),
            Some(&report)
        );
    }

    #[test]
    fn peer_close_keeps_its_code_and_reason() {
        let close = LiveCloseInfo {
            code: 1011,
            reason: "You exceeded your current quota.".into(),
        };
        let error = peer_close_error(Some(&close));
        assert_eq!(
            error.to_string(),
            "Gemini closed (code 1011): You exceeded your current quota."
        );
        assert_eq!(
            crate::user_failure::failure_kind(&error),
            crate::user_failure::FailureKind::QuotaExhausted
        );
    }

    #[test]
    fn active_frame_preserves_distinct_completion_signals() {
        let poll = classify_active_message(
            r#"{"serverContent":{"generationComplete":true,"turnComplete":false}}"#,
            LiveWireFormat::Text,
        );
        let LivePoll::Frame(frame) = poll else {
            panic!("expected structural frame");
        };
        assert!(frame.generation_complete);
        assert!(!frame.turn_complete);
    }

    #[test]
    fn open_options_reject_zero_timeouts() {
        let invalid = OpenOptions {
            setup_timeout: Duration::ZERO,
            ..OpenOptions::default()
        };
        assert!(invalid.validate().is_err());
    }

    #[test]
    fn malformed_payload_is_nonterminal_and_preserves_wire_format() {
        assert_eq!(
            classify_active_message("not-json", LiveWireFormat::Binary),
            LivePoll::Unparsed {
                payload: "not-json".to_string(),
                wire_format: LiveWireFormat::Binary,
            }
        );
    }
}
