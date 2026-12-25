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

use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Map, Value, json};

use super::eyes::Screen;
use super::{diary, trace};
use crate::api::client::UREQ_AGENT;

const MODEL: &str = "gemini-decision-2";
const ENDPOINT: &str = "https://generativelanguage.googleapis.com/v1beta/decisions";
/// Right on all 34 statements about real programs it was measured with, together
/// with the question in [`Judge::is_true_of_screen`].
const TRUE_FROM: f64 = 0.8;
/// Options are read in the order of their keys; this one comes last.
const NONE: &str = "z";

/// The place of the chosen option and how sure that is, `None` for none.
pub(super) type Choice = Option<(usize, f64)>;

#[derive(Clone)]
pub(super) struct Judge {
    key: String,
}

/// What a judgement is based on, in reading order.
#[derive(Default)]
pub(super) struct Evidence(Vec<Value>);

impl Evidence {
    pub(super) fn text(mut self, text: &str) -> Self {
        self.0.push(json!({ "type": "text", "text": text }));
        self
    }

    pub(super) fn picture(self, jpeg: &[u8]) -> Self {
        self.media("image", "image/jpeg", jpeg)
    }

    /// Compact resolution (~408 tokens, ~350 ms) for fast whole-screen routing.
    pub(super) fn low_picture(self, jpeg: &[u8]) -> Self {
        let mut evidence = self.picture(jpeg);
        if let Some(picture) = evidence.0.last_mut() {
            picture["resolution"] = "low".into();
        }
        evidence
    }

    /// For small print; it takes the judge half a second longer.
    pub(super) fn sharp_picture(self, jpeg: &[u8]) -> Self {
        let mut evidence = self.picture(jpeg);
        if let Some(picture) = evidence.0.last_mut() {
            picture["resolution"] = "high".into();
        }
        evidence
    }

    /// Mono sound with 16 bits a sample.
    pub(super) fn sound(self, samples: &[i16], rate: u32) -> Self {
        let wav = crate::api::audio::encode_wav(samples, rate, 1);
        self.media("audio", "audio/wav", &wav)
    }

    fn media(mut self, kind: &str, mime: &str, data: &[u8]) -> Self {
        let data = STANDARD.encode(data);
        self.0
            .push(json!({ "type": kind, "mime_type": mime, "data": data }));
        self
    }
}

/// A mixed set of `noul`, `choice`, and `score` questions evaluated together in
/// one forward pass over shared evidence.
#[derive(Default)]
pub(super) struct Batch(Map<String, Value>);

impl Batch {
    pub(super) fn noul(mut self, key: &str, instructions: &str) -> Self {
        self.0.insert(
            key.to_string(),
            json!({ "type": "noul", "instructions": instructions }),
        );
        self
    }

    pub(super) fn choice(
        mut self,
        key: &str,
        instructions: &str,
        options: &[impl AsRef<str>],
        none: &str,
    ) -> Self {
        let mut criteria: Map<String, Value> = options
            .iter()
            .enumerate()
            .map(|(at, option)| (id(at), option.as_ref().into()))
            .collect();
        criteria.insert(NONE.to_string(), none.into());
        self.0.insert(
            key.to_string(),
            json!({ "type": "choice", "instructions": instructions, "criteria": criteria }),
        );
        self
    }

    pub(super) fn score(mut self, key: &str, instructions: &str, levels: &[String]) -> Self {
        self.0.insert(
            key.to_string(),
            json!({ "type": "score", "instructions": instructions, "criteria": levels }),
        );
        self
    }
}

/// Decoded answers from a [`Batch`] decision call.
pub(super) struct Answers(Value);

impl Answers {
    #[cfg(test)]
    pub(super) fn from_value(value: Value) -> Self {
        Self(value)
    }

    pub(super) fn noul(&self, key: &str) -> Result<f64> {
        probability(&self.0[key]["noul"])
    }

    pub(super) fn choice(&self, key: &str, options: usize) -> Result<Choice> {
        chosen(&self.0[key], options)
    }

    /// Probability-weighted expected level and spread-aware confidence.
    pub(super) fn score(&self, key: &str) -> Result<(f64, f64)> {
        let answer = &self.0[key];
        let value = answer["score"]
            .as_f64()
            .filter(|v| v.is_finite())
            .context("the judge gave no score")?;
        let sure = probability(&answer["confidence"])?;
        Ok((value, sure))
    }
}

impl Judge {
    pub(super) fn new(key: String) -> Self {
        Self { key }
    }

    /// Evaluate a mixed batch of typed questions in one single forward pass.
    pub(super) fn decide(
        &self,
        evidence: Evidence,
        batch: Batch,
        within: Duration,
    ) -> Result<Answers> {
        Ok(Answers(self.send(evidence, batch.0, within)?))
    }

    /// How likely the answer to each question is yes, from 0 to 1. All of
    /// them are answered in the time of one.
    pub(super) fn ask<const N: usize>(
        &self,
        evidence: Evidence,
        questions: [&str; N],
        within: Duration,
    ) -> Result<[f64; N]> {
        let answers = self.send(evidence, yes_or_no(&questions), within)?;
        let mut likely = [0.0; N];
        for (at, slot) in likely.iter_mut().enumerate() {
            *slot = probability(&answers[id(at)]["noul"])?;
        }
        Ok(likely)
    }

    /// Whether a statement holds for a picture of the screen.
    pub(super) fn is_true_of_screen(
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

    /// Whether something called `name` is there. The local grounder names a
    /// place for everything, so its places need this first.
    pub(super) fn is_on_screen(
        &self,
        screen: Screen,
        name: &str,
        within: Duration,
    ) -> Result<bool> {
        let statement = format!("{name} is on the screen");
        self.is_true_of_screen(&screen.picture()?, &statement, within)
    }

    /// [`Self::ask`] for a list, up to 1000 questions long.
    pub(super) fn ask_all(
        &self,
        evidence: Evidence,
        questions: &[String],
        within: Duration,
    ) -> Result<Vec<f64>> {
        let answers = self.send(evidence, yes_or_no(questions), within)?;
        (0..questions.len())
            .map(|at| probability(&answers[id(at)]["noul"]))
            .collect()
    }

    /// The option that fits and how sure that is, `None` when none does.
    pub(super) fn choose(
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
            .map(|(at, option)| (id(at), option.as_str().into()))
            .collect();
        criteria.insert(NONE.to_string(), none.into());
        let asked = Map::from_iter([(
            id(0),
            json!({ "type": "choice", "instructions": question, "criteria": criteria }),
        )]);
        chosen(&self.send(evidence, asked, within)?[id(0)], options.len())
    }

    fn send(
        &self,
        evidence: Evidence,
        questions: Map<String, Value>,
        within: Duration,
    ) -> Result<Value> {
        ensure!(!self.key.is_empty(), "there is no key for the judge");
        let started = Instant::now();
        let keys: Vec<String> = questions.keys().cloned().collect();
        let body = json!({ "model": MODEL, "input": evidence.0, "questions": questions });
        let outcome: Result<Value> = (|| {
            let mut response = UREQ_AGENT
                .post(ENDPOINT)
                .config()
                .timeout_global(Some(within))
                .build()
                .header("x-goog-api-key", &self.key)
                .header("content-type", "application/json")
                .send(body.to_string())?;
            let mut answer: Value = response.body_mut().read_json()?;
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
            let question = json!({ "type": "noul", "instructions": text.as_ref() });
            (id(at), question)
        })
        .collect()
}

/// Sorts like the number, so that options keep their order.
fn id(at: usize) -> String {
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
    if choice == NONE {
        return Ok(None);
    }
    let at = (0..options)
        .find(|&at| id(at) == choice)
        .context("the judge chose something else")?;
    Ok(Some((at, sure)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn malformed_answers_are_errors() {
        assert_eq!(probability(&json!(0.25)).unwrap(), 0.25);
        assert!(probability(&json!(7)).is_err());
        assert!(probability(&Value::Null).is_err());
        assert!(chosen(&json!({ "choice": "n009", "confidence": 0.9 }), 3).is_err());
        assert!(chosen(&json!({ "error": "quota" }), 3).is_err());
    }

    #[test]
    fn a_choice_can_be_none_of_them() {
        let answer = |choice: &str| chosen(&json!({ "choice": choice, "confidence": 0.9 }), 3);
        assert_eq!(answer("n002").unwrap(), Some((2, 0.9)));
        assert_eq!(answer(NONE).unwrap(), None);
    }

    #[test]
    fn options_keep_their_order_and_none_comes_last() {
        let mut keys: Vec<String> = (0..200).map(id).collect();
        keys.push(NONE.to_string());
        assert!(keys.is_sorted());
    }

    #[test]
    fn evidence_keeps_its_order() {
        let evidence = Evidence::default()
            .text("before")
            .picture(&[1, 2, 3])
            .sound(&[0; 8], 16_000);
        let kinds: Vec<&str> = evidence
            .0
            .iter()
            .map(|part| part["type"].as_str().unwrap())
            .collect();
        assert_eq!(kinds, ["text", "image", "audio"]);
        assert_eq!(evidence.0[1]["data"], "AQID");
    }

    #[test]
    fn nothing_is_sent_without_a_key() {
        let judge = Judge::new(String::new());
        assert!(
            judge
                .ask(Evidence::default(), ["?"], Duration::from_secs(1))
                .is_err()
        );
    }

    #[test]
    fn batch_builds_and_decodes_noul_choice_and_score() {
        let levels = vec!["low".to_string(), "mid".to_string(), "high".to_string()];
        let batch = Batch::default()
            .noul("ok", "Is it ok?")
            .choice("pick", "Which?", &["a", "b"], "none")
            .score("pos", "Where?", &levels);
        assert_eq!(batch.0["ok"]["type"], "noul");
        assert_eq!(batch.0["pick"]["criteria"]["n001"], "b");
        assert_eq!(batch.0["pick"]["criteria"][NONE], "none");
        assert_eq!(batch.0["pos"]["criteria"][2], "high");

        let answers = Answers(json!({
            "ok": { "noul": 0.88 },
            "pick": { "choice": "n001", "confidence": 0.94 },
            "pos": { "score": 1.45, "confidence": 0.91 }
        }));
        assert_eq!(answers.noul("ok").unwrap(), 0.88);
        assert_eq!(answers.choice("pick", 2).unwrap(), Some((1, 0.94)));
        assert_eq!(answers.score("pos").unwrap(), (1.45, 0.91));
    }
}
