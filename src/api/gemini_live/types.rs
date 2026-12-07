//! Types for Gemini Live LLM API

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use std::time::{Duration, Instant};

/// Events sent from worker to caller
#[derive(Debug)]
pub enum LiveEvent {
    /// Text chunk received from the model
    TextChunk(String),
    /// Model is thinking (for models with thinking support)
    Thinking,
    /// Turn is complete
    TurnComplete,
    /// The request failed; the error keeps its typed cause for the classifier.
    Error(anyhow::Error),
}

/// Input content types for Gemini Live
#[derive(Clone, Debug)]
pub enum LiveInputContent {
    /// Text-only input
    Text(String),
    /// Text with image (base64 encoded)
    TextWithImage {
        text: String,
        image_data: Vec<u8>,
        mime_type: String,
    },
    /// Text with audio (PCM 16-bit mono 16kHz)
    TextWithAudio { text: String, audio_data: Vec<u8> },
    /// Audio-only input (for audio presets)
    AudioOnly(Vec<u8>),
}

/// A request to the Gemini Live LLM
#[derive(Clone)]
pub struct LiveRequest {
    /// Exact credential selected by the caller for this request.
    pub api_key: String,
    /// Gemini Live API model name
    pub model: String,
    /// The input content
    pub content: LiveInputContent,
    /// System instruction (prompt)
    pub instruction: String,
    /// Whether to enable thinking display
    pub show_thinking: bool,
    /// Per-request cancellation; does not interrupt unrelated pooled requests.
    pub cancel_token: Option<Arc<AtomicBool>>,
    /// Optional first-output boundary inherited from the caller.
    pub deadline: Option<Instant>,
    pub first_output_received: Arc<AtomicBool>,
}

impl LiveRequest {
    pub fn is_cancelled_or_expired(&self) -> bool {
        self.cancel_token
            .as_ref()
            .is_some_and(|token| token.load(Ordering::SeqCst))
            || self.deadline.is_some_and(|deadline| {
                !self.first_output_received.load(Ordering::SeqCst) && Instant::now() >= deadline
            })
    }

    pub fn remaining(&self) -> Option<Duration> {
        if self.first_output_received.load(Ordering::SeqCst) {
            return None;
        }
        self.deadline
            .map(|deadline| deadline.saturating_duration_since(Instant::now()))
    }
}

/// Queued request with generation tracking for interrupts
pub struct QueuedLiveRequest {
    pub req: LiveRequest,
    pub(crate) control: Arc<super::request::RequestControl>,
    pub response_tx: mpsc::Sender<LiveEvent>,
}

impl QueuedLiveRequest {
    pub(super) fn is_cancelled_or_expired(&self) -> bool {
        self.control.is_retired() || self.req.is_cancelled_or_expired()
    }

    pub(super) fn publish(&self, event: LiveEvent) -> bool {
        if matches!(&event, LiveEvent::TextChunk(text) if text.is_empty()) {
            return !self.is_cancelled_or_expired();
        }
        let published = self.control.admit(
            || !self.req.is_cancelled_or_expired(),
            || {
                if matches!(event, LiveEvent::TextChunk(_)) {
                    self.req.first_output_received.store(true, Ordering::SeqCst);
                }
                self.response_tx.send(event).is_ok()
            },
        );
        if !published {
            self.control.retire();
        }
        published
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_output_removes_expiry_but_preserves_cancellation() {
        let cancel = Arc::new(AtomicBool::new(false));
        let request = LiveRequest {
            api_key: String::new(),
            model: String::new(),
            content: LiveInputContent::Text(String::new()),
            instruction: String::new(),
            show_thinking: false,
            cancel_token: Some(cancel.clone()),
            deadline: Some(Instant::now()),
            first_output_received: Arc::new(AtomicBool::new(false)),
        };
        assert!(request.is_cancelled_or_expired());
        request.first_output_received.store(true, Ordering::SeqCst);
        assert!(!request.is_cancelled_or_expired());
        assert_eq!(request.remaining(), None);
        cancel.store(true, Ordering::SeqCst);
        assert!(request.is_cancelled_or_expired());
    }
}
