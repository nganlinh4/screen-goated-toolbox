//! A second model that only judges: is this true, or which of these is it?
//! It reads text, pictures and sound in any language, answers in 0.3 s for
//! text and 0.5 to 1 s for the others, and cannot be talked into anything,
//! because all it returns is probabilities.
//!
//! ```text
//!  reflex   "what action & exact target?"     audio+img  direct brain dispatch
//!  meaning  "is this for us? stop?"           sound      when someone talks
//!  aim      "which control is meant?"         text       when a name is missing
//!  closeup  "exact center of unnamed icon?"   picture    on an enlarged crop
//!  watch    "has it happened yet?"            picture    when the screen changes
//!  wait     "is it on the screen by now?"     picture    when it has no name
//!  direct   "which things, what with them?"   text       first round of a task
//!  vet      "is it what the user wants?"      text       before steps and programs
//!  review   "is that really done?"            picture    for multi-round jobs
//! ```

use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, ensure};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Map, Value, json};

use crate::host::{Cancel, HostEyes, HostTransport};
use crate::types::Screen;
use crate::{diary, trace};

pub const DEFAULT_MODEL: &str = "gemini-decision-2";
pub const DEFAULT_ENDPOINT: &str = "https://generativelanguage.googleapis.com/v1beta/decisions";
/// Right on all 34 statements about real programs it was measured with, together
/// with the question in [`Judge::is_true_of_screen`].
pub const TRUE_FROM: f64 = 0.8;
/// Options are read in the order of their keys; this one comes last.
pub const NONE_KEY: &str = "z";

/// The place of the chosen option and how sure that is, `None` for none.
pub type Choice = Option<(usize, f64)>;

/// Encode PCM16 signed little-endian samples into a standard RIFF/WAVE byte buffer.
pub fn encode_wav(samples: &[i16], sample_rate: u32, channels: u16) -> Vec<u8> {
    let channels = channels.max(1);
    let block_align = channels.saturating_mul(2);
    let byte_rate = sample_rate.saturating_mul(u32::from(block_align));
    let data_bytes = (samples.len().saturating_mul(2)).min(u32::MAX as usize) as u32;
    let mut wav = Vec::with_capacity(44 + data_bytes as usize);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36u32.saturating_add(data_bytes)).to_le_bytes());
    wav.extend_from_slice(b"WAVE");
    wav.extend_from_slice(b"fmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&channels.to_le_bytes());
    wav.extend_from_slice(&sample_rate.to_le_bytes());
    wav.extend_from_slice(&byte_rate.to_le_bytes());
    wav.extend_from_slice(&block_align.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_bytes.to_le_bytes());
    for sample in samples.iter().take((data_bytes / 2) as usize) {
        wav.extend_from_slice(&sample.to_le_bytes());
    }
    wav
}

/// What a judgement is based on, in reading order.
#[derive(Clone, Debug, Default)]
pub struct Evidence(Vec<Value>);

impl Evidence {
    pub fn text(mut self, text: &str) -> Self {
        self.0.push(json!({ "type": "text", "text": text }));
        self
    }

    pub fn picture(self, jpeg: &[u8]) -> Self {
        self.media("image", "image/jpeg", jpeg)
    }

    /// Compact resolution (~408 tokens, ~350 ms) for fast whole-screen routing.
    pub fn low_picture(self, jpeg: &[u8]) -> Self {
        let mut evidence = self.picture(jpeg);
        if let Some(picture) = evidence.0.last_mut() {
            picture["resolution"] = "low".into();
        }
        evidence
    }

    /// For small print; it takes the judge half a second longer.
    pub fn sharp_picture(self, jpeg: &[u8]) -> Self {
        let mut evidence = self.picture(jpeg);
        if let Some(picture) = evidence.0.last_mut() {
            picture["resolution"] = "high".into();
        }
        evidence
    }

    /// Mono sound with 16 bits a sample.
    pub fn sound(self, samples: &[i16], rate: u32) -> Self {
        let wav = encode_wav(samples, rate, 1);
        self.media("audio", "audio/wav", &wav)
    }

    pub fn parts(&self) -> &[Value] {
        &self.0
    }

    fn media(mut self, kind: &str, mime: &str, data: &[u8]) -> Self {
        let encoded = STANDARD.encode(data);
        self.0
            .push(json!({ "type": kind, "mime_type": mime, "data": encoded }));
        self
    }
}

/// A mixed set of `noul`, `choice`, and `score` questions evaluated together in
/// one forward pass over shared evidence.
#[derive(Clone, Debug, Default)]
pub struct Batch(Map<String, Value>);

impl Batch {
    pub fn noul(mut self, key: &str, instructions: &str) -> Self {
        self.0.insert(
            key.to_string(),
            json!({ "type": "noul", "instructions": instructions }),
        );
        self
    }

    pub fn choice(
        mut self,
        key: &str,
        instructions: &str,
        options: &[impl AsRef<str>],
        none: &str,
    ) -> Self {
        let mut criteria: Map<String, Value> = options
            .iter()
            .enumerate()
            .map(|(at, option)| (option_id(at), option.as_ref().into()))
            .collect();
        criteria.insert(NONE_KEY.to_string(), none.into());
        self.0.insert(
            key.to_string(),
            json!({ "type": "choice", "instructions": instructions, "criteria": criteria }),
        );
        self
    }

    pub fn score(mut self, key: &str, instructions: &str, levels: &[String]) -> Self {
        self.0.insert(
            key.to_string(),
            json!({ "type": "score", "instructions": instructions, "criteria": levels }),
        );
        self
    }

    pub fn questions(&self) -> &Map<String, Value> {
        &self.0
    }
}

/// Decoded answers from a [`Batch`] decision call.
#[derive(Clone, Debug)]
pub struct Answers(Value);

impl Answers {
    pub fn from_value(value: Value) -> Self {
        Self(value)
    }

    pub fn noul(&self, key: &str) -> Result<f64> {
        probability(&self.0[key]["noul"])
    }

    pub fn choice(&self, key: &str, options: usize) -> Result<Choice> {
        chosen(&self.0[key], options)
    }

    /// Probability-weighted expected level and spread-aware confidence.
    pub fn score(&self, key: &str) -> Result<(f64, f64)> {
        let answer = &self.0[key];
        let value = answer["score"]
            .as_f64()
            .filter(|v| v.is_finite())
            .context("the judge gave no score")?;
        let sure = probability(&answer["confidence"])?;
        Ok((value, sure))
    }
}

/// Portable Decision 2 client bound to a platform [`HostTransport`].
#[derive(Clone)]
pub struct Judge {
    key: String,
    model: String,
    endpoint: String,
    transport: Arc<dyn HostTransport>,
    cancel: Cancel,
}

impl Judge {
    pub fn new(key: String, transport: Arc<dyn HostTransport>) -> Self {
        Self {
            key,
            model: DEFAULT_MODEL.to_string(),
            endpoint: DEFAULT_ENDPOINT.to_string(),
            transport,
            cancel: Cancel::new(),
        }
    }

    pub fn with_model(mut self, model: impl Into<String>) -> Self {
        let model = model.into();
        if !model.trim().is_empty() {
            self.model = model;
        }
        self
    }

    pub fn with_endpoint(mut self, endpoint: impl Into<String>) -> Self {
        self.endpoint = endpoint.into();
        self
    }

    pub fn with_cancel(&self, cancel: Cancel) -> Self {
        let mut copy = self.clone();
        copy.cancel = cancel;
        copy
    }

    pub fn model(&self) -> &str {
        &self.model
    }

    /// Evaluate a mixed batch of typed questions in one single forward pass.
    pub fn decide(&self, evidence: Evidence, batch: Batch, within: Duration) -> Result<Answers> {
        Ok(Answers(self.send(evidence, batch.0, within)?))
    }

    /// How likely the answer to each question is yes, from 0 to 1. All of
    /// them are answered in the time of one.
    pub fn ask<const N: usize>(
        &self,
        evidence: Evidence,
        questions: [&str; N],
        within: Duration,
    ) -> Result<[f64; N]> {
        let answers = self.send(evidence, yes_or_no(&questions), within)?;
        let mut likely = [0.0; N];
        for (at, slot) in likely.iter_mut().enumerate() {
            *slot = probability(&answers[option_id(at)]["noul"])?;
        }
        Ok(likely)
    }

    /// Ask a dynamic slice of yes/no questions (up to provider batch limit).
    pub fn ask_all(
        &self,
        evidence: Evidence,
        questions: &[String],
        within: Duration,
    ) -> Result<Vec<f64>> {
        let answers = self.send(evidence, yes_or_no(questions), within)?;
        (0..questions.len())
            .map(|at| probability(&answers[option_id(at)]["noul"]))
            .collect()
    }

    /// Choose one option index from `options`, or `None` when none fits.
    pub fn choose(
        &self,
        evidence: Evidence,
        question: &str,
        options: &[String],
        none: &str,
        within: Duration,
    ) -> Result<Choice> {
        let mut criteria: Map<String, Value> = options
            .iter()
            .enumerate()
            .map(|(at, option)| (option_id(at), option.as_str().into()))
            .collect();
        criteria.insert(NONE_KEY.to_string(), none.into());
        let asked = Map::from_iter([(
            option_id(0),
            json!({ "type": "choice", "instructions": question, "criteria": criteria }),
        )]);
        chosen(
            &self.send(evidence, asked, within)?[option_id(0)],
            options.len(),
        )
    }

    /// Whether a statement holds for a screenshot JPEG.
    pub fn is_true_of_screen(
        &self,
        jpeg: &[u8],
        statement: &str,
        within: Duration,
    ) -> Result<bool> {
        let question = format!(
            "Is this true of the picture of the screen? {statement:?} Words beside the small round \
             orb, and notes about waiting for it, are the assistant's own and prove nothing."
        );
        let [likely] = self.ask(Evidence::default().picture(jpeg), [&question], within)?;
        diary::note("watched", || format!("{likely:.2} {statement}"));
        Ok(likely >= TRUE_FROM)
    }

    /// Capture the current screen via `eyes` and verify whether `name` is visible.
    pub fn is_on_screen(
        &self,
        eyes: &dyn HostEyes,
        screen: Screen,
        name: &str,
        within: Duration,
    ) -> Result<bool> {
        let statement = format!("{name} is on the screen");
        self.is_true_of_screen(&eyes.picture(screen, None)?, &statement, within)
    }

    fn send(
        &self,
        evidence: Evidence,
        questions: Map<String, Value>,
        within: Duration,
    ) -> Result<Value> {
        ensure!(!self.key.is_empty(), "NO_API_KEY:google");
        let started = Instant::now();
        let keys: Vec<String> = questions.keys().cloned().collect();
        let body = json!({
            "model": self.model,
            "input": evidence.0,
            "questions": questions,
        });
        let headers = vec![
            ("x-goog-api-key".to_string(), self.key.clone()),
            ("content-type".to_string(), "application/json".to_string()),
        ];
        let outcome: Result<Value> = (|| {
            let response = self.transport.http_post_json(
                &self.endpoint,
                &headers,
                &body.to_string(),
                within,
                &self.cancel,
            )?;
            if !response.is_success() {
                return Err(anyhow!(
                    "Gemini Decision HTTP {}: {}",
                    response.status,
                    response.body
                ));
            }
            let mut answer: Value = response.json()?;
            let tokens = answer["usage"]["total_input_tokens"].clone();
            diary::note("judge", || format!("{tokens} tokens"));
            trace::capture_json(
                "decision2",
                json!({
                    "duration_ms": started.elapsed().as_millis() as u64,
                    "questions": keys,
                    "input_tokens": tokens,
                    "ok": true,
                }),
            );
            Ok(answer["answers"].take())
        })();
        if let Err(ref error) = outcome {
            trace::capture_json(
                "decision2",
                json!({
                    "duration_ms": started.elapsed().as_millis() as u64,
                    "questions": keys,
                    "ok": false,
                    "error": error.to_string(),
                }),
            );
        }
        outcome
    }
}

fn yes_or_no(questions: &[impl AsRef<str>]) -> Map<String, Value> {
    questions
        .iter()
        .enumerate()
        .map(|(at, text)| {
            (
                option_id(at),
                json!({ "type": "noul", "instructions": text.as_ref() }),
            )
        })
        .collect()
}

fn option_id(at: usize) -> String {
    format!("n{at:03}")
}

fn probability(value: &Value) -> Result<f64> {
    value
        .as_f64()
        .filter(|value| (0.0..=1.0).contains(value))
        .context("the judge gave no probability")
}

fn chosen(answer: &Value, options: usize) -> Result<Choice> {
    let sure = probability(&answer["confidence"])?;
    let choice = answer["choice"]
        .as_str()
        .context("the judge chose nothing")?;
    if choice == NONE_KEY {
        return Ok(None);
    }
    let at = (0..options)
        .find(|&at| option_id(at) == choice)
        .context("the judge chose something else")?;
    Ok(Some((at, sure)))
}

#[cfg(test)]
#[path = "judge_tests.rs"]
mod tests;
