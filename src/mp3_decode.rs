//! In-memory MP3 decoding via Windows Media Foundation.
//! Keeps the signed host free of software MP3 decoder crates while reusing the
//! OS codec already linked for media handling.

use std::sync::OnceLock;

use anyhow::{Context as _, Result, bail};
use windows::Win32::Media::MediaFoundation::{
    IMFByteStream, IMFMediaType, IMFSourceReader, MF_BYTESTREAM_CONTENT_TYPE,
    MF_BYTESTREAM_ORIGIN_NAME, MF_MT_AUDIO_BITS_PER_SAMPLE, MF_MT_AUDIO_NUM_CHANNELS,
    MF_MT_AUDIO_SAMPLES_PER_SECOND, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE,
    MF_SOURCE_READER_FIRST_AUDIO_STREAM, MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED,
    MF_SOURCE_READERF_ENDOFSTREAM, MF_VERSION, MFAudioFormat_Float, MFAudioFormat_PCM,
    MFCreateMFByteStreamOnStream, MFCreateMediaType, MFCreateSourceReaderFromByteStream,
    MFMediaType_Audio, MFSTARTUP_NOSOCKET, MFStartup,
};
use windows::Win32::System::Com::COINIT_MULTITHREADED;
use windows::Win32::UI::Shell::SHCreateMemStream;
use windows::core::{Interface as _, w};

use crate::com_scope::ComScope;

fn ensure_mf_started() -> Result<()> {
    static STARTED: OnceLock<Result<(), String>> = OnceLock::new();
    match STARTED.get_or_init(|| unsafe {
        MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET).map_err(|error| format!("MFStartup: {error}"))
    }) {
        Ok(()) => Ok(()),
        Err(error) => bail!("{error}"),
    }
}

fn create_mp3_reader(bytes: &[u8], float_output: bool) -> Result<IMFSourceReader> {
    if bytes.is_empty() {
        bail!("empty MP3 input");
    }
    ensure_mf_started()?;
    unsafe {
        let mem_stream =
            SHCreateMemStream(Some(bytes)).context("create memory stream for MP3 decode")?;
        let byte_stream: IMFByteStream =
            MFCreateMFByteStreamOnStream(&mem_stream).context("wrap MP3 memory stream")?;
        if let Ok(attrs) =
            byte_stream.cast::<windows::Win32::Media::MediaFoundation::IMFAttributes>()
        {
            let _ = attrs.SetString(&MF_BYTESTREAM_CONTENT_TYPE, w!("audio/mpeg"));
            let _ = attrs.SetString(&MF_BYTESTREAM_ORIGIN_NAME, w!("audio.mp3"));
        }
        let reader = MFCreateSourceReaderFromByteStream(&byte_stream, None)
            .context("open Media Foundation MP3 reader")?;
        let out_type: IMFMediaType = MFCreateMediaType().context("create MF media type")?;
        out_type.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
        if float_output {
            out_type.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_Float)?;
        } else {
            out_type.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)?;
            out_type.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
        }
        reader
            .SetCurrentMediaType(
                MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32,
                None,
                &out_type,
            )
            .context("configure MF MP3 output format")?;
        Ok(reader)
    }
}

fn reader_audio_format(reader: &IMFSourceReader) -> Result<(u32, usize)> {
    unsafe {
        let current = reader
            .GetCurrentMediaType(MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32)
            .context("query MF audio output type")?;
        let rate = current
            .GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND)
            .context("query MF sample rate")?;
        let channels = current
            .GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS)
            .context("query MF channel count")? as usize;
        if rate == 0 || channels == 0 {
            bail!("invalid MF audio format: {rate} Hz, {channels} ch");
        }
        Ok((rate, channels))
    }
}

/// Decode in-memory MP3 bytes into interleaved stereo `f32` frames and sample rate.
#[cfg(not(feature = "recorder-worker"))]
pub(crate) fn decode_mp3_f32_stereo(bytes: &[u8]) -> Result<(Vec<[f32; 2]>, f32)> {
    let _com = ComScope::enter(COINIT_MULTITHREADED)?;
    let reader = create_mp3_reader(bytes, true)?;
    let (mut sample_rate, mut channels) = reader_audio_format(&reader)?;
    let mut frames = Vec::new();
    let stream_idx = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;

    loop {
        let mut flags = 0_u32;
        let mut sample = None;
        unsafe {
            reader.ReadSample(
                stream_idx,
                0,
                None,
                Some(&mut flags),
                None,
                Some(&mut sample),
            )?;
        }
        if (flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32) != 0 {
            (sample_rate, channels) = reader_audio_format(&reader)?;
        }
        if let Some(sample) = sample {
            unsafe {
                let buffer = sample.ConvertToContiguousBuffer()?;
                let mut ptr = std::ptr::null_mut();
                let mut current_len = 0_u32;
                buffer.Lock(&mut ptr, None, Some(&mut current_len))?;
                let slice = std::slice::from_raw_parts(ptr, current_len as usize);
                if channels == 1 {
                    for chunk in slice.as_chunks::<4>().0 {
                        let s = f32::from_le_bytes(*chunk);
                        frames.push([s, s]);
                    }
                } else {
                    let frame_bytes = channels * 4;
                    for frame in slice.chunks_exact(frame_bytes) {
                        let l = f32::from_le_bytes([frame[0], frame[1], frame[2], frame[3]]);
                        let r = f32::from_le_bytes([frame[4], frame[5], frame[6], frame[7]]);
                        frames.push([l, r]);
                    }
                }
                let _ = buffer.Unlock();
            }
        }
        if (flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32) != 0 {
            break;
        }
    }

    if frames.is_empty() {
        bail!("MP3 contained no decodable audio frames");
    }
    Ok((frames, sample_rate as f32))
}

/// Decode in-memory MP3 bytes into mono PCM16 samples and sample rate, polling
/// `is_interrupted` before each Media Foundation read.
pub(crate) fn decode_mp3_i16_mono(
    bytes: &[u8],
    strict: bool,
    is_interrupted: impl Fn() -> bool,
) -> Result<Option<(Vec<i16>, u32)>> {
    if is_interrupted() {
        return Ok(None);
    }
    let _com = ComScope::enter(COINIT_MULTITHREADED)?;
    let reader = create_mp3_reader(bytes, false)?;
    let (mut sample_rate, mut channels) = reader_audio_format(&reader)?;
    let mut all_samples = Vec::new();
    let stream_idx = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;

    loop {
        if is_interrupted() {
            return Ok(None);
        }
        let mut flags = 0_u32;
        let mut sample = None;
        let read_result = unsafe {
            reader.ReadSample(
                stream_idx,
                0,
                None,
                Some(&mut flags),
                None,
                Some(&mut sample),
            )
        };
        if let Err(error) = read_result {
            if strict {
                return Err(error).context("read MF MP3 sample");
            }
            break;
        }
        if (flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32) != 0 {
            (sample_rate, channels) = reader_audio_format(&reader)?;
        }
        if let Some(sample) = sample {
            unsafe {
                let buffer = sample.ConvertToContiguousBuffer()?;
                let mut ptr = std::ptr::null_mut();
                let mut current_len = 0_u32;
                buffer.Lock(&mut ptr, None, Some(&mut current_len))?;
                let slice = std::slice::from_raw_parts(ptr, current_len as usize);
                if channels == 1 {
                    for chunk in slice.as_chunks::<2>().0 {
                        all_samples.push(i16::from_le_bytes(*chunk));
                    }
                } else {
                    let frame_bytes = channels * 2;
                    for frame in slice.chunks_exact(frame_bytes) {
                        let l = i16::from_le_bytes([frame[0], frame[1]]) as i32;
                        let r = i16::from_le_bytes([frame[2], frame[3]]) as i32;
                        all_samples.push(((l + r) / 2) as i16);
                    }
                }
                let _ = buffer.Unlock();
            }
        }
        if (flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32) != 0 {
            break;
        }
    }

    if all_samples.is_empty() {
        bail!("TTS response contained no decodable audio");
    }
    Ok(Some((all_samples, sample_rate)))
}
