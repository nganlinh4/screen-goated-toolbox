use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use crate::APP;
use crate::api::audio::encode_wav;

use super::clip_queue::for_each_clip;
use super::clip_voice::{INPUT_SAMPLE_RATE, speak_clip};
use super::output_vad::{OutputRegion, speech_active_seconds};
use super::resegment::resegment;
use super::text_distribute::redistribute_text_by_weight;
use super::{ClipResult, GeminiTranslateNarrationRequest, JobSnapshot, ResultEvent, SegmentResult};
use crate::overlay::screen_record::ipc::media_server;
use crate::overlay::screen_record::ipc::subtitles::audio::compact_to_source_time;
use crate::overlay::screen_record::ipc::subtitles::media::prepare_clip_audio;
use crate::overlay::screen_record::ipc::subtitles::types::SubtitleClipRequest;

const OUTPUT_SAMPLE_RATE: f64 = 24_000.0;
/// Absolute i16 amplitude below which an output sample is treated as silence when
/// locating the end of the real speech. Kept low so quiet word-tails are never
/// mistaken for the trailing-silence pad and trimmed.
const SILENCE_LEVEL: u16 = 50;
/// Fallback only: approximate Gemini input-transcription latency, used to anchor
/// the narration when the source onset can't be detected from the audio.
const NARRATION_ANCHOR_LEAD_SEC: f64 = 0.5;

/// Detect the source narrator's onset (compact seconds) directly from the input
/// audio. This anchors the narration on the *source* speech and is
/// latency-independent — unlike anchoring on Gemini's output/transcript timing,
/// which carries Gemini's variable translation/transcription latency. A quiet
/// title or lead-in stays below the threshold; the first sustained real speech
/// clears it.
pub(super) fn detect_source_speech_onset(samples: &[i16]) -> Option<f64> {
    const FRAME: usize = 320; // 20 ms @ 16 kHz
    const RMS_THRESHOLD: f32 = 0.02; // ≈ -34 dB; above a quiet lead-in
    const SUSTAIN_FRAMES: usize = 8; // 160 ms of sustained speech
    let mut run = 0usize;
    for (index, frame) in samples.chunks(FRAME).enumerate() {
        let sum: f32 = frame
            .iter()
            .map(|sample| {
                let value = *sample as f32 / i16::MAX as f32;
                value * value
            })
            .sum();
        let rms = (sum / frame.len().max(1) as f32).sqrt();
        if rms >= RMS_THRESHOLD {
            run += 1;
            if run >= SUSTAIN_FRAMES {
                let onset_frame = (index + 1).saturating_sub(SUSTAIN_FRAMES);
                return Some(onset_frame as f64 * FRAME as f64 / INPUT_SAMPLE_RATE);
            }
        } else {
            run = 0;
        }
    }
    None
}

pub(super) fn run_job_inner(
    job_id: &str,
    request: &GeminiTranslateNarrationRequest,
    snapshot: &Arc<Mutex<JobSnapshot>>,
    cancelled: &Arc<AtomicBool>,
) -> Result<(), String> {
    let api_key = APP
        .lock()
        .map_err(|_| "App config lock poisoned".to_string())?
        .config
        .gemini_api_key
        .clone();
    if api_key.trim().is_empty() {
        return Err(crate::api::gemini_live::setup_failure::NO_API_KEY.to_string());
    }
    crate::log_info!(
        "[GeminiTranslateNarration][job={}] start clips={} source={} target={} target_segment_sec={}",
        job_id,
        request.clips.len(),
        request.source_type,
        request.target_language,
        request.target_segment_sec
    );
    if let Ok(mut locked) = snapshot.lock() {
        locked.state = "running".to_string();
        locked.message = "Generating Gemini Translate narration".to_string();
    }
    let total = request.clips.len();
    for_each_clip(total, cancelled, |clip_index, stopped| {
        let clip = &request.clips[clip_index];
        let samples = prepare_clip_audio(&request.source_type, clip)?.samples;
        if let Ok(mut locked) = snapshot.lock() {
            locked.active_clip_id = Some(clip.clip_id.clone());
        }
        process_clip(
            job_id, request, clip, clip_index, &api_key, samples, snapshot, stopped,
        )?;
        if let Ok(mut locked) = snapshot.lock()
            && !stopped()
        {
            locked.completed_clips += 1;
            locked.progress = locked.completed_clips as f64 / total as f64;
        }
        Ok(())
    })
}

#[expect(
    clippy::too_many_arguments,
    reason = "clip processing needs job, request, clip, auth, audio, and job state"
)]
fn process_clip(
    job_id: &str,
    request: &GeminiTranslateNarrationRequest,
    clip: &SubtitleClipRequest,
    clip_index: usize,
    api_key: &str,
    samples: Vec<i16>,
    snapshot: &Arc<Mutex<JobSnapshot>>,
    stopped: &dyn Fn() -> bool,
) -> Result<(), String> {
    // Latency-independent anchor: where the source narrator actually starts.
    let source_onset = detect_source_speech_onset(&samples);
    let mut emitted = Vec::<RegionMeta>::new();
    let mut last_audio_out_point = 0.0f64;
    let started = Instant::now();
    let Some(voice) = speak_clip(
        &samples,
        api_key,
        &request.target_language,
        stopped,
        |region| {
            emitted.push(emit_region(
                clip,
                &region,
                &mut last_audio_out_point,
                snapshot,
            ));
        },
    )?
    else {
        return Ok(());
    };
    let received_audio_samples = voice.samples.len();
    let mut full_output = voice.samples;
    if emitted.is_empty() && !full_output.is_empty() {
        let region = OutputRegion {
            index: 0,
            start_sample: 0,
            end_sample: full_output.len(),
            samples: full_output.clone(),
        };
        emitted.push(emit_region(
            clip,
            &region,
            &mut last_audio_out_point,
            snapshot,
        ));
    }
    // full_output is now the contiguous, complete Gemini output (no wall-clock
    // padding). The output VAD only marks natural pause boundaries; the resegment
    // pass below steers those into even cues near the target length (splitting long
    // pause-free reads, merging short ones) so the whole continuous voice is
    // covered gap-free with no too-long or too-short cue.
    if !emitted.is_empty() {
        emitted.sort_by(|a, b| {
            a.audio_in_point
                .partial_cmp(&b.audio_in_point)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let speech_end_sec = full_output
            .iter()
            .rposition(|&sample| sample.unsigned_abs() > SILENCE_LEVEL)
            .map(|idx| (idx + 1) as f64 / OUTPUT_SAMPLE_RATE + 0.4)
            .unwrap_or_else(|| full_output.len() as f64 / OUTPUT_SAMPLE_RATE);
        let keep_samples = (speech_end_sec * OUTPUT_SAMPLE_RATE).ceil() as usize;
        if keep_samples > 0 && keep_samples < full_output.len() {
            full_output.truncate(keep_samples);
        }
        // Contiguous phrase spans from the natural regions: each covers its speech
        // onset to the next region's onset (or the end of speech), so nothing is
        // dropped between regions.
        let region_count = emitted.len();
        let phrase_spans: Vec<(f64, f64)> = (0..region_count)
            .map(|index| {
                let start = emitted[index].audio_in_point;
                let end = if index + 1 < region_count {
                    emitted[index + 1].audio_in_point
                } else {
                    speech_end_sec
                };
                (start, end.max(start + 0.05))
            })
            .collect();
        // Steer toward the requested target length, then rebuild the takes from the
        // balanced spans (recomputing each cue's speech weight for redistribution).
        let target = request.target_segment_sec.clamp(2.0, 8.0);
        emitted = resegment(&phrase_spans, target)
            .iter()
            .enumerate()
            .map(|(index, &(start, end))| {
                let from = ((start * OUTPUT_SAMPLE_RATE) as usize).min(full_output.len());
                let to = ((end * OUTPUT_SAMPLE_RATE) as usize)
                    .min(full_output.len())
                    .max(from);
                let speech_seconds =
                    speech_active_seconds(&full_output[from..to], OUTPUT_SAMPLE_RATE);
                RegionMeta::new(clip, index, start, end, speech_seconds)
            })
            .collect();

        // Anchor the contiguous narration on the source timeline. A take's
        // sample-offset is NOT its source time (the audio is gap-free, the source
        // has pauses), so anchor on where the source narrator actually starts
        // (detected from the input audio — latency-independent) and tile every cue
        // across the source from there by its offset in the contiguous voice.
        // Falls back to Gemini's first-transcript arrival if the source onset
        // can't be detected. Voice and cues then line up with the source speech.
        let source_duration = clip.source_duration.max(0.0);
        let anchor_compact = source_onset
            .or_else(|| {
                voice
                    .first_source_text
                    .map(|elapsed| (elapsed - NARRATION_ANCHOR_LEAD_SEC).max(0.0))
            })
            .unwrap_or(0.0)
            .clamp(0.0, source_duration);
        let first_in = emitted[0].audio_in_point;
        for meta in emitted.iter_mut() {
            let compact_start =
                (anchor_compact + (meta.audio_in_point - first_in)).clamp(0.0, source_duration);
            meta.result.narration_start_time = Some(compact_to_source_time(
                compact_start,
                &clip.trim_segments,
                clip.source_duration,
            ));
        }
    }
    redistribute_segment_text(&mut emitted, &voice.source_text, &voice.target_text);
    if !full_output.is_empty() {
        crate::log_info!(
            "[GeminiTranslateNarration][job={}] clip={} output complete source_ms={} wall_ms={} received_audio_chunks={} received_audio_ms={} output_ms={} regions={} turn_complete={}",
            job_id,
            clip.clip_id,
            samples.len() as u64 * 1000 / 16_000,
            started.elapsed().as_millis(),
            voice.audio_chunks,
            received_audio_samples as u64 * 1000 / 24_000,
            full_output.len() as u64 * 1000 / 24_000,
            emitted.len(),
            voice.turn_complete
        );
        let wav = encode_wav(&full_output, 24_000, 1);
        let final_path =
            media_server::write_managed_narration_wav(job_id, clip_index * 10_000 + 9_999, &wav)?;
        let final_duration = full_output.len() as f64 / OUTPUT_SAMPLE_RATE;
        for meta in emitted {
            let audio_in_point = meta.audio_in_point;
            let audio_out_point = meta.audio_out_point;
            push_result(
                snapshot,
                ClipResult {
                    clip_id: clip.clip_id.clone(),
                    is_partial: false,
                    segments: vec![meta.into_final(
                        final_path.clone(),
                        final_duration,
                        audio_in_point,
                        audio_out_point,
                    )],
                },
            )?;
        }
    } else {
        let detail = format!(
            "Gemini Translate returned zero output audio after source_ms={} turn_complete={}",
            samples.len() as u64 * 1000 / 16_000,
            voice.turn_complete
        );
        crate::log_info!(
            "[GeminiTranslateNarration][job={}] clip={} zero-output {}",
            job_id,
            clip.clip_id,
            detail
        );
        return Err(detail);
    }
    Ok(())
}

#[derive(Clone)]
struct RegionMeta {
    result: SegmentResult,
    audio_in_point: f64,
    audio_out_point: f64,
    speech_seconds: f64,
}

impl RegionMeta {
    /// A take spanning `[audio_in_point, audio_out_point]` (output seconds) with a
    /// result skeleton; text, path, duration, and timeline placement are filled at
    /// finalization.
    fn new(
        clip: &SubtitleClipRequest,
        index: usize,
        audio_in_point: f64,
        audio_out_point: f64,
        speech_seconds: f64,
    ) -> Self {
        Self {
            result: SegmentResult {
                id: format!("{}-gemini-translate-{index}", clip.clip_id),
                clip_id: clip.clip_id.clone(),
                source_text: String::new(),
                target_text: String::new(),
                start_time: 0.0,
                end_time: 0.0,
                narration_start_time: None,
                path: String::new(),
                duration: 0.05,
                audio_in_point: None,
                audio_out_point: None,
                narration_group_take_id: None,
                narration_group_source_start_time: None,
                alignment_mode: Some("aligned".to_string()),
                alignment_confidence: Some(0.82),
                tts_profile_method: Some("gemini-live-translate".to_string()),
            },
            audio_in_point,
            audio_out_point,
            speech_seconds,
        }
    }

    fn into_final(
        self,
        path: String,
        duration: f64,
        audio_in_point: f64,
        audio_out_point: f64,
    ) -> SegmentResult {
        SegmentResult {
            path,
            duration,
            audio_in_point: Some(audio_in_point),
            audio_out_point: Some(audio_out_point),
            alignment_mode: Some("aligned".to_string()),
            alignment_confidence: Some(0.82),
            ..self.result
        }
    }
}

/// Record a take from a detected output-VAD region. This captures only the take's
/// position in the contiguous voice (`audio_in_point`/`audio_out_point`) and its
/// speech weight, plus a result skeleton. The committed audio path, subtitle text,
/// and source-timeline placement are all filled once in finalization — nothing is
/// pushed to the snapshot here, so streaming never commits a result that differs
/// from what concludes (no preview-vs-final drift).
fn emit_region(
    clip: &SubtitleClipRequest,
    region: &OutputRegion,
    last_audio_out_point: &mut f64,
    snapshot: &Arc<Mutex<JobSnapshot>>,
) -> RegionMeta {
    let output_start = region.start_sample as f64 / OUTPUT_SAMPLE_RATE;
    let output_end = region.end_sample as f64 / OUTPUT_SAMPLE_RATE;
    let speech_seconds = speech_active_seconds(&region.samples, OUTPUT_SAMPLE_RATE);
    let audio_in_point = output_start.max(*last_audio_out_point);
    let audio_out_point = output_end.max(audio_in_point + 0.05);
    *last_audio_out_point = audio_out_point;
    if let Ok(mut locked) = snapshot.lock() {
        // Counted over all clips, because several speak at once.
        locked.vad_segment_done += 1;
        locked.message = format!(
            "Generating Gemini Translate narration · output VAD {}",
            locked.vad_segment_done
        );
    }
    RegionMeta::new(
        clip,
        region.index,
        audio_in_point,
        audio_out_point,
        speech_seconds,
    )
}

/// Lock every subtitle cue onto its narration take and re-deal the transcript by
/// speech timing.
///
/// 1. Each cue's `[start_time, end_time]` is set to exactly span its narration
///    take (`narration_start_time` + the take's audio length), so the subtitle
///    sits on the audio segment — same count, same start/end as the voice.
/// 2. The complete `source_text`/`target_text` are re-dealt across the cues
///    proportional to each cue's **speech-active duration** (how much real voice
///    it carries), so the words line up with where they are spoken: a dense
///    cue's trailing words cascade forward and every take keeps at least one
///    word.
fn redistribute_segment_text(
    emitted: &mut [RegionMeta],
    source_text: &[String],
    target_text: &[String],
) {
    if emitted.is_empty() {
        return;
    }
    for meta in emitted.iter_mut() {
        let take_start = meta
            .result
            .narration_start_time
            .unwrap_or(meta.result.start_time);
        let take_duration = (meta.audio_out_point - meta.audio_in_point).max(0.05);
        meta.result.start_time = take_start;
        meta.result.end_time = take_start + take_duration;
    }
    let weights: Vec<f64> = emitted.iter().map(|meta| meta.speech_seconds).collect();
    let source_lines = redistribute_text_by_weight(&weights, source_text);
    let target_lines = redistribute_text_by_weight(&weights, target_text);
    for (index, meta) in emitted.iter_mut().enumerate() {
        meta.result.source_text = source_lines[index].clone();
        meta.result.target_text = target_lines[index].clone();
    }
}

fn push_result(snapshot: &Arc<Mutex<JobSnapshot>>, result: ClipResult) -> Result<(), String> {
    let mut locked = snapshot
        .lock()
        .map_err(|_| "Gemini Translate narration snapshot lock poisoned".to_string())?;
    locked.results_revision += 1;
    let revision = locked.results_revision;
    locked.results = vec![result.clone()];
    locked.result_events.push(ResultEvent { revision, result });
    Ok(())
}
