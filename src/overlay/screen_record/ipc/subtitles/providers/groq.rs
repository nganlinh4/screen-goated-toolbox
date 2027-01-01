use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::APP;
use crate::model_config::get_model_by_id;
use crate::overlay::screen_record::ipc::subtitles::audio::{
    MIN_SUBTITLE_DURATION_SEC, SubtitlePcm, snap_split_frames_to_silence,
};
use crate::overlay::screen_record::ipc::subtitles::media::SubtitleContent;
use crate::overlay::screen_record::ipc::subtitles::types::{
    CompactSubtitleSegment, SubtitleGenerationMethod,
};

use super::groq_diagnostics::{doubtful_span, quality_retry_model};
use super::groq_request::{GroqRequest, GroqRequestError, GroqVerboseResponse, GroqWord};
use super::{
    SubtitleBackend, SubtitleBackendProgress, SubtitleBackendRequest, ends_sentence,
    join_word_tokens, normalize_subtitle_text,
};

const SENTENCE_BREAK_SILENCE_SEC: f64 = 0.45;
/// A free key allows ten requests a minute and a hundred a day, so a request
/// carries as much as transcribes as well as shorter audio does.
const LONGEST_PART_SEC: f64 = 400.0;
/// Audio this short is not split further when Groq refuses it.
const SHORTEST_PART_SEC: f64 = 25.0;
/// How far around an even split to look for a quiet place, so that parts end
/// between words.
const QUIET_SEARCH_RADIUS_SEC: f64 = 5.0;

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
        let groq = GroqRequest {
            api_key: &self.api_key,
            language_hint: request.language_hint.as_deref(),
            vocabulary: &request.groq_vocabulary,
            cancel_token: &request.cancel_token,
        };
        transcribe_in_parts(
            &pcm,
            &self.model_name,
            &request.cancel_token,
            |model, samples| groq.send(model, samples, pcm.sample_rate),
            on_progress,
        )
    }
}

/// Sends the recording part by part. What is transcribed stays, also when a
/// later part turns out too large and the rest goes out in shorter ones.
fn transcribe_in_parts(
    pcm: &SubtitlePcm,
    model_name: &str,
    cancelled: &Arc<AtomicBool>,
    mut send: impl FnMut(&str, &[i16]) -> Result<GroqVerboseResponse, GroqRequestError>,
    on_progress: &mut dyn FnMut(SubtitleBackendProgress) -> Result<(), String>,
) -> Result<Vec<CompactSubtitleSegment>, String> {
    let rate = f64::from(pcm.sample_rate);
    let mut longest_sec = LONGEST_PART_SEC;
    let mut rest = pcm.samples.as_slice();
    let mut completed_steps = 0;
    let mut segments = Vec::new();
    while !rest.is_empty() {
        // A quiet place found a little late must not cost another request.
        let rest_sec = rest.len() as f64 / rate - QUIET_SEARCH_RADIUS_SEC;
        let parts_left = ((rest_sec / longest_sec).ceil() as usize).max(1);
        let (part, after) = rest.split_at(part_end(rest, pcm.sample_rate, parts_left));
        let part_sec = part.len() as f64 / rate;
        crate::log_info!(
            "[SubtitleGen][Groq] part {} of {} duration={part_sec:.2}s",
            completed_steps + 1,
            completed_steps + parts_left
        );
        let result = transcribe_part(part, rate, model_name, &mut send);
        if cancelled.load(Ordering::SeqCst) {
            return Err("Groq subtitle generation cancelled".to_string());
        }
        match result {
            Ok(found) => {
                let offset_sec = (pcm.samples.len() - rest.len()) as f64 / rate;
                segments.extend(found.into_iter().map(|segment| CompactSubtitleSegment {
                    start_time: segment.start_time + offset_sec,
                    end_time: segment.end_time + offset_sec,
                    ..segment
                }));
                rest = after;
                completed_steps += 1;
                // The timeline shows each part as soon as it is there.
                on_progress(SubtitleBackendProgress {
                    completed_steps,
                    total_steps: completed_steps + parts_left - 1,
                    segments: segments.clone(),
                })?;
            }
            Err(GroqRequestError::TooLarge(message)) if longest_sec > SHORTEST_PART_SEC => {
                longest_sec = (part_sec / 2.0).max(SHORTEST_PART_SEC);
                crate::log_info!(
                    "[SubtitleGen][Groq] continuing with parts of {longest_sec:.0}s ({message})"
                );
            }
            Err(error) => return Err(error.message().to_string()),
        }
    }
    Ok(segments)
}

/// Where the first of `parts` even parts of `samples` ends.
fn part_end(samples: &[i16], sample_rate: u32, parts: usize) -> usize {
    if parts <= 1 {
        return samples.len();
    }
    let even = samples.len() / parts;
    snap_split_frames_to_silence(samples, 1, sample_rate, &[even], QUIET_SEARCH_RADIUS_SEC)[0]
}

/// Transcribes one part, and the stretch the model was unsure of once more with
/// the catalog's quality model. The first transcript stays if that fails.
fn transcribe_part(
    samples: &[i16],
    rate: f64,
    model_name: &str,
    send: &mut impl FnMut(&str, &[i16]) -> Result<GroqVerboseResponse, GroqRequestError>,
) -> Result<Vec<CompactSubtitleSegment>, GroqRequestError> {
    let mut response = send(model_name, samples)?;
    if let Some(span) = doubtful_span(response.segments.as_deref().unwrap_or_default())
        && let Some(quality_model) = quality_retry_model(model_name)
    {
        let frame = |time: f64| ((time * rate) as usize).min(samples.len());
        crate::log_info!(
            "[SubtitleGen][Groq] unsure from {:.2}s to {:.2}s; asking {quality_model}",
            span.0,
            span.1
        );
        match send(&quality_model, &samples[frame(span.0)..frame(span.1)]) {
            Ok(again) => response.replace_span(span, again),
            Err(error) => crate::log_info!(
                "[SubtitleGen][Groq] keeping the first transcript: {}",
                error.message()
            ),
        }
    }
    Ok(build_sentence_blocks(&response))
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
#[path = "groq_tests.rs"]
mod tests;
