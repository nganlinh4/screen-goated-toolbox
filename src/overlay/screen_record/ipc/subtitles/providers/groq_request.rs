//! One transcription request to Groq: what is sent, and what its answers mean.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use serde::Deserialize;

use super::normalize_groq_language_hint;
use crate::api::client::{UREQ_RESPONSE_AGENT, record_usage_simple};
use crate::api::groq::{retry_after_seconds, wait_for_groq_retry};
use crate::overlay::screen_record::ipc::subtitles::media::compact_upload;

const GROQ_AUDIO_TRANSCRIPT_URL: &str = "https://api.groq.com/openai/v1/audio/transcriptions";
/// A free key is refused for some seconds once it has used up its requests of
/// the minute. A used-up day takes longer than this and ends the job.
const LONGEST_LIMIT_WAIT_SEC: u64 = 120;

#[derive(Default, Deserialize)]
pub(super) struct GroqVerboseResponse {
    pub segments: Option<Vec<GroqSegment>>,
    pub words: Option<Vec<GroqWord>>,
}

#[derive(Deserialize)]
pub(super) struct GroqSegment {
    pub start: f64,
    pub end: f64,
    pub text: String,
    pub avg_logprob: Option<f64>,
    pub no_speech_prob: Option<f64>,
    pub compression_ratio: Option<f64>,
}

#[derive(Deserialize)]
pub(super) struct GroqWord {
    pub start: f64,
    pub end: f64,
    pub word: String,
}

impl GroqVerboseResponse {
    /// Puts `again`, the transcript of just the stretch `span`, in its place.
    pub(super) fn replace_span(&mut self, span: (f64, f64), again: Self) {
        splice(&mut self.segments, again.segments, span, |segment| {
            [&mut segment.start, &mut segment.end]
        });
        splice(&mut self.words, again.words, span, |word| {
            [&mut word.start, &mut word.end]
        });
    }
}

fn splice<T>(
    items: &mut Option<Vec<T>>,
    again: Option<Vec<T>>,
    (from, to): (f64, f64),
    times: fn(&mut T) -> [&mut f64; 2],
) {
    let items = items.get_or_insert_default();
    let middle = |item: &mut T| times(item).map(|time| *time).iter().sum::<f64>() / 2.0;
    let mut first_where = |wanted: &dyn Fn(f64) -> bool| {
        let position = items.iter_mut().position(|item| wanted(middle(item)));
        position.unwrap_or(items.len())
    };
    let replaced = first_where(&|time| time >= from)..first_where(&|time| time > to);
    let again = again.into_iter().flatten().map(|mut item| {
        for time in times(&mut item) {
            *time += from;
        }
        item
    });
    items.splice(replaced, again);
}

#[derive(Debug)]
pub(super) enum GroqRequestError {
    /// Shorter audio can succeed.
    TooLarge(String),
    Other(String),
}

impl GroqRequestError {
    pub(super) fn message(&self) -> &str {
        match self {
            Self::TooLarge(message) | Self::Other(message) => message,
        }
    }
}

pub(super) struct GroqRequest<'a> {
    pub api_key: &'a str,
    pub language_hint: Option<&'a str>,
    pub vocabulary: &'a [String],
    pub cancel_token: &'a Arc<AtomicBool>,
}

impl GroqRequest<'_> {
    pub(super) fn send(
        &self,
        model_name: &str,
        samples: &[i16],
        sample_rate: u32,
    ) -> Result<GroqVerboseResponse, GroqRequestError> {
        let boundary = format!("----SGTSubtitle{}", chrono::Utc::now().timestamp_millis());
        let body = transcript_body(
            &boundary,
            model_name,
            samples,
            sample_rate,
            self.language_hint,
            self.vocabulary,
        )
        .map_err(GroqRequestError::Other)?;
        let mut wait_left = LONGEST_LIMIT_WAIT_SEC;
        loop {
            let response = UREQ_RESPONSE_AGENT
                .post(GROQ_AUDIO_TRANSCRIPT_URL)
                .header("Authorization", &format!("Bearer {}", self.api_key))
                .header(
                    "Content-Type",
                    &format!("multipart/form-data; boundary={boundary}"),
                )
                .send(&body)
                .map_err(map_groq_request_error)?;
            record_usage_simple(response.headers(), model_name);
            let status = response.status().as_u16();
            if response.status().is_success() {
                return response
                    .into_body()
                    .read_json()
                    .map_err(|e| GroqRequestError::Other(format!("Read Groq subtitles: {e}")));
            }
            let limit_wait = limit_wait(status, retry_after_seconds(response.headers()), wait_left);
            let body = response.into_body().read_to_string().unwrap_or_default();
            let message = format!("Groq subtitle request failed: HTTP {status}: {body}");
            let Some(seconds) = limit_wait else {
                return Err(if status == 413 {
                    GroqRequestError::TooLarge(message)
                } else {
                    GroqRequestError::Other(message)
                });
            };
            crate::log_info!("[SubtitleGen][Groq] request limit reached; waiting {seconds}s");
            if !wait_for_groq_retry(seconds, &Some(self.cancel_token.clone())) {
                return Err(GroqRequestError::Other(message));
            }
            wait_left -= seconds;
        }
    }
}

fn limit_wait(status: u16, retry_after: Option<u64>, wait_left: u64) -> Option<u64> {
    let seconds = retry_after.filter(|_| status == 429)?.max(1);
    (seconds <= wait_left).then_some(seconds)
}

fn transcript_body(
    boundary: &str,
    model_name: &str,
    samples: &[i16],
    sample_rate: u32,
    language_hint: Option<&str>,
    vocabulary: &[String],
) -> Result<Vec<u8>, String> {
    let mut body = Vec::new();
    add_multipart_field(&mut body, boundary, "model", model_name.as_bytes());
    add_multipart_field(&mut body, boundary, "response_format", b"verbose_json");
    add_multipart_field(&mut body, boundary, "timestamp_granularities[]", b"segment");
    add_multipart_field(&mut body, boundary, "timestamp_granularities[]", b"word");
    if let Some(language) = normalize_groq_language_hint(language_hint) {
        add_multipart_field(&mut body, boundary, "language", language.as_bytes());
    }
    if let Some(prompt) = build_groq_vocabulary_prompt(vocabulary) {
        add_multipart_field(&mut body, boundary, "prompt", prompt.as_bytes());
    }
    let audio = compact_upload(samples, sample_rate)?;
    let header = format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{}\"\r\n\
         Content-Type: {}\r\n\r\n",
        audio.file_name, audio.media_type
    );
    let footer = format!("\r\n--{boundary}--\r\n");
    body.try_reserve_exact(header.len() + audio.bytes.len() + footer.len())
        .map_err(|_| "Could not allocate subtitle request".to_string())?;
    body.extend_from_slice(header.as_bytes());
    body.extend_from_slice(&audio.bytes);
    body.extend_from_slice(footer.as_bytes());
    Ok(body)
}

fn map_groq_request_error(error: ureq::Error) -> GroqRequestError {
    let message = error.to_string();
    let lowered = message.to_ascii_lowercase();
    if message.contains("413") || lowered.contains("request entity too large") {
        GroqRequestError::TooLarge(format!("Groq subtitle request failed: {message}"))
    } else if lowered.contains("os error 10053")
        || lowered.contains("os error 10054")
        || lowered.contains("connectionaborted")
        || lowered.contains("connection abort")
        || lowered.contains("connection reset")
        || lowered.contains("timed out")
        || lowered.contains("timeout")
    {
        // Treat connection drops and timeouts as a "split smaller and retry"
        // signal: Groq's response just took longer than the shared HTTP
        // client's global timeout, so smaller chunks fit the budget.
        GroqRequestError::TooLarge(format!(
            "Groq subtitle request aborted (likely timed out): {message}"
        ))
    } else {
        GroqRequestError::Other(format!("Groq subtitle request failed: {message}"))
    }
}

fn build_groq_vocabulary_prompt(vocabulary: &[String]) -> Option<String> {
    let terms: Vec<String> = vocabulary
        .iter()
        .map(|entry| entry.trim())
        .filter(|entry| !entry.is_empty())
        .take(80)
        .map(ToOwned::to_owned)
        .collect();
    if terms.is_empty() {
        return None;
    }
    Some(format!(
        "Use these spellings and domain terms when heard: {}.",
        terms.join(", ")
    ))
}

fn add_multipart_field(body: &mut Vec<u8>, boundary: &str, name: &str, value: &[u8]) {
    body.extend_from_slice(format!("--{}\r\n", boundary).as_bytes());
    body.extend_from_slice(
        format!("Content-Disposition: form-data; name=\"{}\"\r\n\r\n", name).as_bytes(),
    );
    body.extend_from_slice(value);
    body.extend_from_slice(b"\r\n");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_for_the_minute_is_waited_for_and_one_for_the_day_is_not() {
        assert_eq!(limit_wait(429, Some(6), 120), Some(6));
        assert_eq!(limit_wait(429, Some(0), 120), Some(1));
        assert_eq!(limit_wait(429, Some(6), 5), None);
        assert_eq!(limit_wait(429, Some(864), 120), None);
        assert_eq!(limit_wait(429, None, 120), None);
        assert_eq!(limit_wait(503, Some(6), 120), None);
    }

    fn words(entries: &[(f64, f64, &str)]) -> GroqVerboseResponse {
        GroqVerboseResponse {
            segments: None,
            words: Some(
                entries
                    .iter()
                    .map(|&(start, end, word)| GroqWord {
                        start,
                        end,
                        word: word.to_string(),
                    })
                    .collect(),
            ),
        }
    }

    #[test]
    fn a_replaced_stretch_keeps_everything_around_it() {
        for (again, expected) in [
            (
                words(&[(0.0, 0.5, "new"), (0.5, 1.5, "words")]),
                vec![(0.0, "one"), (2.0, "new"), (2.5, "words"), (4.1, "four")],
            ),
            (
                GroqVerboseResponse::default(),
                vec![(0.0, "one"), (4.1, "four")],
            ),
        ] {
            let mut response = words(&[
                (0.0, 2.1, "one"),
                (2.1, 3.0, "two"),
                (3.0, 4.0, "three"),
                (4.1, 5.0, "four"),
            ]);
            response.replace_span((2.0, 4.0), again);
            let words = response.words.unwrap();
            let left: Vec<_> = words.iter().map(|w| (w.start, w.word.as_str())).collect();
            assert_eq!(left, expected);
        }
    }

    #[test]
    fn multipart_retry_keeps_the_exact_audio_range_and_closing_boundary() {
        let samples = [10, 20, -30, i16::MIN, i16::MAX, 60];
        for model in ["primary", "retry"] {
            let body =
                transcript_body("boundary", model, &samples[1..5], 16_000, None, &[]).unwrap();
            let file_header = b"Content-Type: audio/wav\r\n\r\n";
            let start = body
                .windows(file_header.len())
                .position(|part| part == file_header)
                .unwrap()
                + file_header.len();
            let wav = body[start..].strip_suffix(b"\r\n--boundary--\r\n").unwrap();
            let mut reader = hound::WavReader::new(wav).unwrap();
            assert_eq!(reader.spec().sample_rate, 16_000);
            assert_eq!(reader.spec().channels, 1);
            assert_eq!(reader.duration(), 4);
            assert!(
                reader
                    .samples::<i16>()
                    .map(Result::unwrap)
                    .eq(samples[1..5].iter().copied())
            );
            assert_eq!(wav.len(), 44 + 2 * 4);
        }
    }
}
