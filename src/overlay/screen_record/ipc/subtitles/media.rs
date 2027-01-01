use std::borrow::Cow;
use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::api::audio::upload::Upload;
use crate::api::audio::wav::try_encode_wav;
use crate::overlay::screen_record::mf_decode;
use crate::overlay::screen_record::native_export::config::compute_default_video_bitrate_kbps;
use crate::overlay::screen_record::native_export::native_stitch::{
    StitchClip, StitchConfig, StitchObserver, stitch_clips_to_mp4,
};

use super::audio::{SubtitlePcm, build_trimmed_pcm};
use super::types::{SubtitleClipRequest, SubtitleGenerationMethod, SubtitleTrimSegment};

pub struct PreparedSubtitleMedia {
    pub content: SubtitleContent,
    pub duration_sec: f64,
}

// Preserve the decoded samples until the provider chooses the request boundaries.
pub enum SubtitleContent {
    Audio(SubtitlePcm),
    Video(Vec<u8>),
}

pub struct SubtitleFile {
    pub bytes: Vec<u8>,
    pub mime_type: &'static str,
    pub file_name: &'static str,
}

/// The sound in the fewest bytes that keep every sample.
pub fn compact_upload(samples: &[i16], sample_rate: u32) -> Result<Upload<'static>, &'static str> {
    match Upload::compressed(samples, sample_rate, 1) {
        Some(audio) => Ok(audio),
        None => {
            try_encode_wav(samples, sample_rate, 1).map(|wav| Upload::uncompressed(Cow::Owned(wav)))
        }
    }
}

impl SubtitleContent {
    pub fn info(&self) -> (&'static str, usize) {
        match self {
            Self::Audio(pcm) => ("pcm16", std::mem::size_of_val(pcm.samples.as_slice())),
            Self::Video(bytes) => ("video/mp4", bytes.len()),
        }
    }

    pub fn into_file(self) -> Result<SubtitleFile, String> {
        Ok(match self {
            Self::Audio(pcm) => {
                let audio = compact_upload(&pcm.samples, pcm.sample_rate)?;
                SubtitleFile {
                    bytes: audio.bytes.into_owned(),
                    mime_type: audio.media_type,
                    file_name: audio.file_name,
                }
            }
            Self::Video(bytes) => SubtitleFile {
                bytes,
                mime_type: "video/mp4",
                file_name: "subtitle-source.mp4",
            },
        })
    }
}

pub fn prepare_clip_media(
    method: SubtitleGenerationMethod,
    source_type: &str,
    clip: &SubtitleClipRequest,
) -> Result<PreparedSubtitleMedia, String> {
    let duration_sec = compact_duration_sec(&clip.trim_segments);
    if matches!(
        method,
        SubtitleGenerationMethod::Gemini3_1FlashLite
            | SubtitleGenerationMethod::Gemini3FlashPreview
    ) && source_type == "video"
    {
        let bytes = build_trimmed_video_mp4_bytes(&clip.source_path, &clip.trim_segments)?;
        return Ok(PreparedSubtitleMedia {
            content: SubtitleContent::Video(bytes),
            duration_sec,
        });
    }

    Ok(PreparedSubtitleMedia {
        content: SubtitleContent::Audio(prepare_clip_audio(source_type, clip)?),
        duration_sec,
    })
}

pub fn prepare_clip_audio(
    source_type: &str,
    clip: &SubtitleClipRequest,
) -> Result<SubtitlePcm, String> {
    let pcm = build_trimmed_pcm(
        &clip.source_path,
        &clip.trim_segments,
        clip.mic_audio_offset_sec.unwrap_or(0.0),
        source_type == "mic",
    )?;
    if pcm.sample_rate != 16_000 {
        return Err(format!("Expected 16 kHz audio, got {} Hz", pcm.sample_rate));
    }
    Ok(pcm)
}

fn compact_duration_sec(trim_segments: &[SubtitleTrimSegment]) -> f64 {
    trim_segments
        .iter()
        .map(|segment| (segment.end_time - segment.start_time).max(0.0))
        .sum::<f64>()
}

fn build_trimmed_video_mp4_bytes(
    source_path: &str,
    trim_segments: &[SubtitleTrimSegment],
) -> Result<Vec<u8>, String> {
    if trim_segments.is_empty() {
        return Err("Gemini subtitle video source had no trim segments".to_string());
    }

    let temp_root = crate::paths::app_temp_dir()
        .join("subtitle-media")
        .join(unique_suffix());
    fs::create_dir_all(&temp_root)
        .map_err(|err| format!("Create subtitle video temp dir: {err}"))?;

    let result = build_trimmed_video_mp4_bytes_inner(source_path, trim_segments, &temp_root);
    let _ = fs::remove_dir_all(&temp_root);
    result
}

fn build_trimmed_video_mp4_bytes_inner(
    source_path: &str,
    trim_segments: &[SubtitleTrimSegment],
    temp_root: &Path,
) -> Result<Vec<u8>, String> {
    let final_output = temp_root.join("subtitle-source.mp4");
    let metadata = mf_decode::probe_video_metadata(source_path)?;
    let framerate = if metadata.fps_num > 0 && metadata.fps_den > 0 {
        ((metadata.fps_num as f64 / metadata.fps_den as f64).round() as u32).max(1)
    } else {
        30
    };
    let bitrate_kbps =
        compute_default_video_bitrate_kbps(metadata.width, metadata.height, framerate);
    let source = Path::new(source_path);
    let clips: Vec<StitchClip<'_>> = trim_segments
        .iter()
        .filter_map(|segment| {
            let duration_sec = (segment.end_time - segment.start_time).max(0.0);
            (duration_sec > 0.0).then_some(StitchClip {
                path: source,
                trim_start_sec: segment.start_time.max(0.0),
                duration_sec,
            })
        })
        .collect();
    stitch_clips_to_mp4(
        &clips,
        &final_output,
        &StitchConfig {
            width: metadata.width,
            height: metadata.height,
            framerate,
            bitrate_kbps,
        },
        &StitchObserver::UNOBSERVED,
    )?;
    fs::read(&final_output).map_err(|err| format!("Read concatenated subtitle video bytes: {err}"))
}

fn unique_suffix() -> String {
    let timestamp_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis())
        .unwrap_or(0);
    format!("subtitle-{}-{}", timestamp_ms, std::process::id())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_is_encoded_at_the_actual_rate_and_video_is_moved_unchanged() {
        let samples = [0, 1, -1, i16::MIN, i16::MAX];
        let audio = SubtitleContent::Audio(SubtitlePcm {
            samples: samples.to_vec(),
            sample_rate: 24_000,
        });
        let file = audio.into_file().unwrap();
        assert_eq!(file.mime_type, "audio/wav");
        let mut wav = hound::WavReader::new(file.bytes.as_slice()).unwrap();
        assert_eq!(wav.spec().sample_rate, 24_000);
        assert_eq!(wav.spec().channels, 1);
        assert!(wav.samples::<i16>().map(Result::unwrap).eq(samples));
        let video = vec![1, 2, 3, 4];
        let address = video.as_ptr();
        let file = SubtitleContent::Video(video).into_file().unwrap();
        assert_eq!(file.mime_type, "video/mp4");
        assert_eq!(file.bytes.as_ptr(), address);
        assert_eq!(file.bytes, [1, 2, 3, 4]);
    }
}
