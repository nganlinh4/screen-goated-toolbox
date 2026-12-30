use serde::Deserialize;
use std::sync::atomic::Ordering;

use crate::APP;
use crate::api::audio::wav::{MAX_WAV_HEADER, append_wav};
use crate::api::client::{UREQ_RESPONSE_AGENT, record_usage_simple};
use crate::model_config::get_model_by_id;
use crate::overlay::screen_record::ipc::subtitles::media::SubtitleContent;
use crate::overlay::screen_record::ipc::subtitles::types::SubtitleGenerationMethod;

use super::groq_diagnostics::{GroqTranscriptDiagnostics, quality_retry_model};
use super::{
    SubtitleBackend, SubtitleBackendProgress, SubtitleBackendRequest, ends_sentence,
    join_word_tokens, normalize_groq_language_hint, normalize_subtitle_text,
};
use crate::overlay::screen_record::ipc::subtitles::audio::{
    MIN_SUBTITLE_DURATION_SEC, SubtitlePcm, build_silence_aware_split_frames,
};
use crate::overlay::screen_record::ipc::subtitles::types::CompactSubtitleSegment;

const GROQ_AUDIO_TRANSCRIPT_URL: &str = "https://api.groq.com/openai/v1/audio/transcriptions";
const SENTENCE_BREAK_SILENCE_SEC: f64 = 0.45;
const MAX_GROQ_SPLIT_PARTS: usize = 128;
// Target audio duration per chunk to keep each request comfortably below the
// shared `UREQ_AGENT` 120 s timeout (upload + Whisper processing + response).
const GROQ_TARGET_CHUNK_SEC: f64 = 90.0;
// How far each side of an even-split boundary to scan for a quieter cut point so
// chunks end on natural silence rather than mid-word.
const GROQ_SILENCE_SEARCH_RADIUS_SEC: f64 = 5.0;

pub struct GroqSubtitleBackend {
    api_key: String,
    model_name: String,
}

impl GroqSubtitleBackend {
    pub fn new(method: SubtitleGenerationMethod) -> Result<Self, String> {
        let model_id = super::subtitle_model_id(method);
        let (api_key, model_name) = {
            let app = APP.lock().map_err(|_| "APP lock poisoned".to_string())?;
            if !app.config.use_groq {
                return Err("PROVIDER_DISABLED:groq".to_string());
            }
            let model = get_model_by_id(model_id)
                .ok_or_else(|| format!("Model config not found: {model_id}"))?;
            (app.config.api_key.clone(), model.full_name)
        };
        if api_key.trim().is_empty() {
            return Err("NO_API_KEY:groq".to_string());
        }

        Ok(Self {
            api_key,
            model_name,
        })
    }
}

impl SubtitleBackend for GroqSubtitleBackend {
    fn transcribe_clip(
        &mut self,
        request: SubtitleBackendRequest,
        on_progress: &mut dyn FnMut(SubtitleBackendProgress) -> Result<(), String>,
    ) -> Result<Vec<CompactSubtitleSegment>, String> {
        let SubtitleContent::Audio(pcm) = request.media.content else {
            return Err("Audio is required to create these subtitles".to_string());
        };
        transcribe_with_groq_auto_split(
            &self.api_key,
            &self.model_name,
            &pcm,
            request.language_hint.as_deref(),
            &request.groq_vocabulary,
            &request.cancel_token,
            on_progress,
        )
    }
}

#[derive(Deserialize)]
struct GroqVerboseResponse {
    segments: Option<Vec<GroqSegment>>,
    words: Option<Vec<GroqWord>>,
}

#[derive(Deserialize)]
struct GroqSegment {
    start: f64,
    end: f64,
    text: String,
    avg_logprob: Option<f64>,
    no_speech_prob: Option<f64>,
    compression_ratio: Option<f64>,
}

#[derive(Deserialize)]
struct GroqWord {
    start: f64,
    end: f64,
    word: String,
}

enum GroqRequestError {
    TooLarge(String),
    Other(String),
}

impl GroqRequestError {
    fn message(&self) -> &str {
        match self {
            Self::TooLarge(message) | Self::Other(message) => message,
        }
    }
}

fn transcribe_with_groq_auto_split(
    api_key: &str,
    model_name: &str,
    pcm: &SubtitlePcm,
    language_hint: Option<&str>,
    vocabulary: &[String],
    cancel_token: &std::sync::Arc<std::sync::atomic::AtomicBool>,
    on_progress: &mut dyn FnMut(SubtitleBackendProgress) -> Result<(), String>,
) -> Result<Vec<CompactSubtitleSegment>, String> {
    if pcm.samples.is_empty() {
        return Ok(Vec::new());
    }

    let duration_sec = pcm.samples.len() as f64 / pcm.sample_rate as f64;
    let mut split_parts =
        ((duration_sec / GROQ_TARGET_CHUNK_SEC).ceil() as usize).clamp(1, MAX_GROQ_SPLIT_PARTS);
    loop {
        if cancel_token.load(Ordering::SeqCst) {
            return Err("Groq subtitle generation cancelled".to_string());
        }
        crate::log_info!(
            "[SubtitleGen][Groq] transcribe attempt split_parts={} bytes={} duration_sec={:.2}",
            split_parts,
            std::mem::size_of_val(pcm.samples.as_slice()),
            duration_sec
        );

        match transcribe_groq_split_attempt(
            GroqSplitAttempt {
                api_key,
                model_name,
                pcm,
                language_hint,
                vocabulary,
                cancel_token,
            },
            split_parts,
            on_progress,
        ) {
            Ok(segments) => return Ok(segments),
            Err(GroqRequestError::TooLarge(message)) => {
                if split_parts >= MAX_GROQ_SPLIT_PARTS {
                    return Err(format!(
                        "Groq subtitle request still failed after splitting into {split_parts} parts: {message}"
                    ));
                }
                split_parts += 1;
                crate::log_info!(
                    "[SubtitleGen][Groq] retry needed; splitting into {} parts ({})",
                    split_parts,
                    message
                );
            }
            Err(GroqRequestError::Other(message)) => return Err(message),
        }
    }
}

struct GroqSplitAttempt<'a> {
    api_key: &'a str,
    model_name: &'a str,
    pcm: &'a SubtitlePcm,
    language_hint: Option<&'a str>,
    vocabulary: &'a [String],
    cancel_token: &'a std::sync::Arc<std::sync::atomic::AtomicBool>,
}

fn transcribe_groq_split_attempt(
    request: GroqSplitAttempt<'_>,
    split_parts: usize,
    on_progress: &mut dyn FnMut(SubtitleBackendProgress) -> Result<(), String>,
) -> Result<Vec<CompactSubtitleSegment>, GroqRequestError> {
    let GroqSplitAttempt {
        api_key,
        model_name,
        pcm,
        language_hint,
        vocabulary,
        cancel_token,
    } = request;
    let chunk_ranges = build_silence_aware_split_frames(
        &pcm.samples,
        1,
        pcm.sample_rate,
        split_parts,
        GROQ_SILENCE_SEARCH_RADIUS_SEC,
    );
    let total_parts = chunk_ranges.len();
    let retry_model = quality_retry_model(model_name);
    let mut all_segments = Vec::new();
    for (part_index, (start_frame, end_frame)) in chunk_ranges.into_iter().enumerate() {
        if cancel_token.load(Ordering::SeqCst) {
            return Err(GroqRequestError::Other(
                "Groq subtitle generation cancelled".to_string(),
            ));
        }

        let samples = &pcm.samples[start_frame..end_frame];
        if samples.is_empty() {
            continue;
        }
        let offset_sec = start_frame as f64 / pcm.sample_rate as f64;
        crate::log_info!(
            "[SubtitleGen][Groq] part-start {}/{} offset={:.2}s duration={:.2}s samples={}",
            part_index + 1,
            total_parts,
            offset_sec,
            samples.len() as f64 / pcm.sample_rate as f64,
            samples.len()
        );
        let mut response = transcribe_with_groq_verbose(
            api_key,
            model_name,
            samples,
            pcm.sample_rate,
            language_hint,
            vocabulary,
        )?;
        let diagnostics = transcript_diagnostics(&response);
        diagnostics.log(model_name, part_index + 1, total_parts);

        // Retry a suspicious chunk once on the catalog's quality model. Keep the
        // original successful transcript if the diagnostic retry itself fails.
        if let Some(retry_model) = retry_model.as_deref()
            && diagnostics.should_retry()
        {
            if cancel_token.load(Ordering::SeqCst) {
                return Err(GroqRequestError::Other(
                    "Groq subtitle generation cancelled".to_string(),
                ));
            }
            crate::log_info!(
                "[SubtitleGen][Groq] part-retry {}/{} reason=quality model={}",
                part_index + 1,
                total_parts,
                retry_model
            );
            match transcribe_with_groq_verbose(
                api_key,
                retry_model,
                samples,
                pcm.sample_rate,
                language_hint,
                vocabulary,
            ) {
                Ok(accurate) => {
                    transcript_diagnostics(&accurate).log(retry_model, part_index + 1, total_parts);
                    response = accurate;
                }
                Err(error) => crate::log_info!(
                    "[SubtitleGen][Groq] diagnostic retry failed; keeping original: {}",
                    error.message()
                ),
            }
        }
        let mut segments = build_sentence_blocks(&response);
        for segment in &mut segments {
            segment.start_time += offset_sec;
            segment.end_time += offset_sec;
        }
        crate::log_info!(
            "[SubtitleGen][Groq] part-complete {}/{} added_segments={}",
            part_index + 1,
            total_parts,
            segments.len()
        );
        all_segments.extend(segments);

        // Stream the accumulated transcript to the timeline as soon as each
        // part finishes, instead of waiting for the whole job.
        on_progress(SubtitleBackendProgress {
            completed_steps: part_index + 1,
            total_steps: total_parts,
            segments: all_segments.clone(),
        })
        .map_err(GroqRequestError::Other)?;
    }
    Ok(all_segments)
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
    body.extend_from_slice(format!("--{}\r\n", boundary).as_bytes());
    body.extend_from_slice(
        b"Content-Disposition: form-data; name=\"file\"; filename=\"subtitle-source.wav\"\r\n",
    );
    body.extend_from_slice(b"Content-Type: audio/wav\r\n\r\n");
    let footer = format!("\r\n--{boundary}--\r\n");
    body.try_reserve_exact(std::mem::size_of_val(samples) + MAX_WAV_HEADER + footer.len())
        .map_err(|_| "Could not allocate subtitle request".to_string())?;
    append_wav(&mut body, samples, sample_rate, 1)?;
    body.extend_from_slice(footer.as_bytes());
    Ok(body)
}

fn transcribe_with_groq_verbose(
    api_key: &str,
    model_name: &str,
    samples: &[i16],
    sample_rate: u32,
    language_hint: Option<&str>,
    vocabulary: &[String],
) -> Result<GroqVerboseResponse, GroqRequestError> {
    let boundary = format!("----SGTSubtitle{}", chrono::Utc::now().timestamp_millis());
    let body = transcript_body(
        &boundary,
        model_name,
        samples,
        sample_rate,
        language_hint,
        vocabulary,
    )
    .map_err(GroqRequestError::Other)?;

    let response = UREQ_RESPONSE_AGENT
        .post(GROQ_AUDIO_TRANSCRIPT_URL)
        .header("Authorization", &format!("Bearer {}", api_key))
        .header(
            "Content-Type",
            &format!("multipart/form-data; boundary={boundary}"),
        )
        .send(&body)
        .map_err(map_groq_request_error)?;
    drop(body);

    record_usage_simple(response.headers(), model_name);
    if !response.status().is_success() {
        let status = response.status().as_u16();
        let body = response.into_body().read_to_string().unwrap_or_default();
        if status == 413 {
            return Err(GroqRequestError::TooLarge(format!(
                "Groq subtitle request failed: HTTP {status}: {body}"
            )));
        }
        return Err(GroqRequestError::Other(format!(
            "Groq subtitle request failed: HTTP {status}: {body}"
        )));
    }

    let json: serde_json::Value = response
        .into_body()
        .read_json()
        .map_err(|e| GroqRequestError::Other(format!("Parse Groq subtitle response: {e}")))?;
    serde_json::from_value(json)
        .map_err(|e| GroqRequestError::Other(format!("Decode Groq verbose response: {e}")))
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

fn transcript_diagnostics(response: &GroqVerboseResponse) -> GroqTranscriptDiagnostics {
    let segments = response.segments.as_deref().unwrap_or_default();
    GroqTranscriptDiagnostics::from_metrics(
        segments.len(),
        segments.iter().map(|segment| {
            (
                segment.avg_logprob,
                segment.no_speech_prob,
                segment.compression_ratio,
            )
        }),
    )
}

fn build_sentence_blocks(response: &GroqVerboseResponse) -> Vec<CompactSubtitleSegment> {
    if let Some(words) = response.words.as_ref().filter(|words| !words.is_empty()) {
        return build_sentence_blocks_from_words(words);
    }

    response
        .segments
        .as_deref()
        .unwrap_or_default()
        .iter()
        .filter_map(|segment| {
            let text = normalize_subtitle_text(&segment.text);
            if text.is_empty() {
                None
            } else {
                Some(CompactSubtitleSegment {
                    start_time: segment.start,
                    end_time: segment.end.max(segment.start + MIN_SUBTITLE_DURATION_SEC),
                    text,
                })
            }
        })
        .collect()
}

fn build_sentence_blocks_from_words(words: &[GroqWord]) -> Vec<CompactSubtitleSegment> {
    let mut blocks = Vec::new();
    let mut start = 0;
    for (index, word) in words.iter().enumerate() {
        // An earlier sentence ending already closed its block. Check only
        // the latest token and assemble each sentence once at its boundary.
        let boundary = words
            .get(index + 1)
            .is_none_or(|next| next.start - word.end >= SENTENCE_BREAK_SILENCE_SEC);
        if !boundary && !ends_sentence(&word.word) {
            continue;
        }
        let block = &words[start..=index];
        start = index + 1;
        let text = normalize_subtitle_text(&join_word_tokens(
            block.iter().map(|entry| entry.word.as_str()),
        ));
        if !text.is_empty() {
            let start_time = block[0].start;
            blocks.push(CompactSubtitleSegment {
                start_time,
                end_time: word.end.max(start_time + MIN_SUBTITLE_DURATION_SEC),
                text,
            });
        }
    }
    blocks
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn sentence_boundaries_keep_attached_punctuation_markers_gaps_and_timing() {
        let tokens = [
            (0.0, 0.2, " First"),
            (0.2, 0.3, " . <marker> "),
            (0.3, 0.5, " ( "),
            (0.5, 0.7, "next"),
            (0.7, 1.0, ")"),
            (1.5, 1.6, " tail\t  end "),
            (1.6, 1.7, "…"),
            (1.7, 2.0, " <marker> "),
            (2.7, 2.71, "last"),
        ];
        let words = tokens.map(|(start, end, word)| GroqWord {
            start,
            end,
            word: word.into(),
        });
        let blocks = build_sentence_blocks_from_words(&words);
        assert_eq!(blocks.len(), 4);
        for (block, (text, start, end)) in blocks.iter().zip([
            ("First.", 0.0, 0.3),
            ("(next)", 0.3, 1.0),
            ("tail end…", 1.5, 1.7),
            ("last", 2.7, 2.8),
        ]) {
            assert_eq!(block.text, text);
            assert_eq!(block.start_time, start);
            assert!((block.end_time - end).abs() < 1e-9);
        }
    }
}
