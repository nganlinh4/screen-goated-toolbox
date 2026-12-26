//! Wire JSON types for Decision 2 batch-pass verification across Android JNI.

use anyhow::Result;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde::{Deserialize, Serialize};

use super::protocol::{encode_err_coded, encode_ok};
use crate::hands_shared::PassCheckOutcome;

const MAX_NOTE_SECTION_CHARS: usize = 600;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct WireBatchPassCheckRequest {
    #[serde(default)]
    pub goal: String,
    #[serde(default)]
    pub after_each: String,
    #[serde(default)]
    pub pass_label: String,
    pub pass_index: usize,
    #[serde(default)]
    pub after_jpeg_b64: String,
    #[serde(default)]
    pub after_notes: String,
    #[serde(default)]
    pub before_notes: String,
    #[serde(default)]
    pub changed: bool,
}

impl WireBatchPassCheckRequest {
    /// Decode the post-pass JPEG and format the structural observation summary.
    pub fn into_pass_parts(self) -> Result<(Vec<u8>, String, String, usize, String)> {
        let picture = if self.after_jpeg_b64.is_empty() {
            Vec::new()
        } else {
            STANDARD.decode(&self.after_jpeg_b64)?
        };
        let mut parts = Vec::new();
        if !self.goal.trim().is_empty() {
            parts.push(format!("Goal: {}", truncate_chars(self.goal.trim(), 240)));
        }
        parts.push(format!("Pass {}: {}", self.pass_index, self.pass_label));
        parts.push(format!("Screen changed: {}", self.changed));
        if !self.before_notes.trim().is_empty() {
            parts.push(format!(
                "Before: {}",
                truncate_chars(self.before_notes.trim(), MAX_NOTE_SECTION_CHARS)
            ));
        }
        if !self.after_notes.trim().is_empty() {
            parts.push(format!(
                "After: {}",
                truncate_chars(self.after_notes.trim(), MAX_NOTE_SECTION_CHARS)
            ));
        }
        Ok((
            picture,
            parts.join(" | "),
            self.after_each,
            self.pass_index,
            self.pass_label,
        ))
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum WireBatchPassCheckVerdict {
    Ok,
    Problem {
        reason: String,
    },
    Stopped {
        #[serde(default)]
        reason: String,
    },
    Unchecked {
        #[serde(default)]
        reason: String,
    },
}

impl From<PassCheckOutcome> for WireBatchPassCheckVerdict {
    fn from(outcome: PassCheckOutcome) -> Self {
        match outcome {
            PassCheckOutcome::Ok => Self::Ok,
            PassCheckOutcome::Problem(reason) => Self::Problem { reason },
            PassCheckOutcome::Stopped(why) => Self::Stopped {
                reason: why.reason().to_string(),
            },
            PassCheckOutcome::Unchecked(reason) => Self::Unchecked { reason },
        }
    }
}

pub fn encode_batch_pass_result(outcome: PassCheckOutcome) -> Vec<u8> {
    match serde_json::to_value(WireBatchPassCheckVerdict::from(outcome)) {
        Ok(val) => encode_ok(val),
        Err(e) => encode_err_coded(
            "unavailable",
            &format!("batch pass verdict serialization error: {e}"),
        ),
    }
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        text.to_string()
    } else {
        let mut out: String = text.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}
