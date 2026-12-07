//! Edge synthesis ownership, limits and completion validation.
use std::fmt;
use std::time::{Duration, Instant};

use crate::user_failure::FailureKind;

pub(super) const SETUP_BUDGET: Duration = Duration::from_secs(10);
pub(super) const SESSION_BUDGET: Duration = Duration::from_secs(180);
pub(super) const MAX_AUDIO_BYTES: usize = 16 * 1024 * 1024;

/// How an Edge exchange ended without complete audio.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum EdgeError {
    Cancelled,
    SetupTimedOut,
    SessionTimedOut,
    SendFailed,
    ReadFailed,
    ClosedEarly,
    MalformedFrame,
    TooLarge,
    NoAudio,
}

impl EdgeError {
    /// What the outcome means for the user; Edge itself reports no causes.
    pub(super) fn kind(self) -> FailureKind {
        match self {
            Self::Cancelled => FailureKind::Other,
            Self::SetupTimedOut | Self::SessionTimedOut => FailureKind::Timeout,
            Self::SendFailed | Self::ReadFailed => FailureKind::Offline,
            Self::ClosedEarly => FailureKind::ProviderOutage,
            Self::MalformedFrame | Self::TooLarge | Self::NoAudio => FailureKind::BadResponse,
        }
    }
}

impl fmt::Display for EdgeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Cancelled => "cancelled",
            Self::SetupTimedOut => "Edge connection timed out",
            Self::SessionTimedOut => "Edge synthesis timed out",
            Self::SendFailed => "Edge connection failed while sending request",
            Self::ReadFailed => "Edge connection failed before completion",
            Self::ClosedEarly => "Edge connection closed before completion",
            Self::MalformedFrame => "Malformed Edge audio frame",
            Self::TooLarge => "Edge audio exceeds the size limit",
            Self::NoAudio => "Edge response contained no audio",
        })
    }
}

impl std::error::Error for EdgeError {}

pub(super) fn wait_for_io(
    started: Instant,
    budget: Duration,
    cancelled: &impl Fn() -> bool,
) -> Result<(), EdgeError> {
    if cancelled() {
        return Err(EdgeError::Cancelled);
    }
    if started.elapsed() >= budget {
        return Err(EdgeError::SetupTimedOut);
    }
    std::thread::sleep(Duration::from_millis(10));
    Ok(())
}

pub(super) fn send_message<S: std::io::Read + std::io::Write>(
    socket: &mut tungstenite::WebSocket<S>,
    message: tungstenite::Message,
    started: Instant,
    cancelled: &impl Fn() -> bool,
) -> Result<(), EdgeError> {
    if cancelled() {
        return Err(EdgeError::Cancelled);
    }
    if started.elapsed() >= SESSION_BUDGET {
        return Err(EdgeError::SessionTimedOut);
    }
    let sent = socket.send(message);
    if let Err(ref error) = sent
        && !crate::api::gemini_live::transport::is_transient_socket_read_error(error)
    {
        return Err(EdgeError::SendFailed);
    }
    if sent.is_err() {
        loop {
            wait_for_io(started, SESSION_BUDGET, cancelled)?;
            match socket.flush() {
                Ok(()) => break,
                Err(ref error)
                    if crate::api::gemini_live::transport::is_transient_socket_read_error(
                        error,
                    ) => {}
                Err(_) => return Err(EdgeError::SendFailed),
            }
        }
    }
    if cancelled() {
        return Err(EdgeError::Cancelled);
    }
    if started.elapsed() >= SESSION_BUDGET {
        return Err(EdgeError::SessionTimedOut);
    }
    Ok(())
}

pub(super) fn receive_audio(
    mut read: impl FnMut() -> tungstenite::Result<tungstenite::Message>,
    cancelled: impl Fn() -> bool,
    expired: impl Fn() -> bool,
) -> Result<Vec<u8>, EdgeError> {
    use tungstenite::Message;
    let mut audio = AudioBuffer::default();
    loop {
        if cancelled() {
            return Err(EdgeError::Cancelled);
        }
        if expired() {
            return Err(EdgeError::SessionTimedOut);
        }
        let next = read();
        if cancelled() {
            return Err(EdgeError::Cancelled);
        }
        if expired() {
            return Err(EdgeError::SessionTimedOut);
        }
        match next {
            Ok(Message::Binary(data)) => {
                if data.len() < 2 {
                    return Err(EdgeError::MalformedFrame);
                }
                let start = 2 + u16::from_be_bytes([data[0], data[1]]) as usize;
                if start > data.len() {
                    return Err(EdgeError::MalformedFrame);
                }
                if data[2..start]
                    .windows(11)
                    .any(|window| window == b"Path:audio\r")
                {
                    audio.push(&data[start..])?;
                }
            }
            Ok(Message::Text(text)) if is_turn_end(text.as_str()) => return audio.finish(),
            Ok(Message::Close(_)) => return Err(EdgeError::ClosedEarly),
            Err(ref error)
                if crate::api::gemini_live::transport::is_transient_socket_read_error(error) =>
            {
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(_) => return Err(EdgeError::ReadFailed),
            _ => {}
        }
    }
}

#[derive(Default)]
pub(super) struct AudioBuffer {
    bytes: Vec<u8>,
}

impl AudioBuffer {
    pub(super) fn push(&mut self, bytes: &[u8]) -> Result<(), EdgeError> {
        if bytes.len() > MAX_AUDIO_BYTES.saturating_sub(self.bytes.len()) {
            return Err(EdgeError::TooLarge);
        }
        self.bytes.extend_from_slice(bytes);
        Ok(())
    }
    pub(super) fn finish(self) -> Result<Vec<u8>, EdgeError> {
        if self.bytes.is_empty() {
            Err(EdgeError::NoAudio)
        } else {
            Ok(self.bytes)
        }
    }
}

pub(super) fn is_turn_end(text: &str) -> bool {
    text.split_once("\r\n\r\n").is_some_and(|(headers, _)| {
        headers
            .lines()
            .any(|line| line.trim_end_matches('\r') == "Path:turn.end")
    })
}

#[cfg(test)]
#[path = "edge_transport_tests.rs"]
mod tests;
