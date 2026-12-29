//! Media for export tests: a scratch directory, a synthetic H.264 clip, and
//! an MP4 decoded back to BGRA. The decode converts through Media
//! Foundation's video processor with no D3D device attached, not the export's
//! D3D11 decode path, so a test reads the export's output with a reader the
//! export does not share.

use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use windows::Win32::Graphics::Direct3D11::ID3D11Multithread;
use windows::Win32::Media::MediaFoundation::*;
use windows::core::{Interface, PCWSTR};

use crate::overlay::screen_record::d3d_interop::create_d3d11_device;
use crate::overlay::screen_record::mf_audio::source_read::read_stream_sample;
use crate::overlay::screen_record::mf_decode::{DxgiDeviceManager, mf_startup};
use crate::overlay::screen_record::mf_encode::{
    EncoderConfig, MfEncoder, VideoCodec, VideoInputSurfaceFormat,
};

/// A temporary directory removed on drop.
pub(in crate::overlay::screen_record) struct TestDir(pub PathBuf);

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub(in crate::overlay::screen_record) fn test_dir(label: &str) -> TestDir {
    let mut random = [0u8; 8];
    getrandom::fill(&mut random).unwrap();
    let path = crate::paths::test_scratch_dir().join(format!(
        "sgt-{label}-{}-{}",
        std::process::id(),
        u64::from_ne_bytes(random)
    ));
    std::fs::create_dir_all(&path).unwrap();
    TestDir(path)
}

/// Encodes `frames` copies of one BGRA frame as an H.264 MP4.
pub(in crate::overlay::screen_record) fn write_clip(
    path: &Path,
    (width, height): (u32, u32),
    fps: u32,
    frames: u32,
    bgra: &[u8],
) {
    mf_startup().unwrap();
    let (device, _) = create_d3d11_device().unwrap();
    let multithread: ID3D11Multithread = device.cast().unwrap();
    unsafe {
        let _ = multithread.SetMultithreadProtected(true);
    }
    let manager = DxgiDeviceManager::new(&device).unwrap();
    let (encoder, _) = MfEncoder::new(
        &path.to_string_lossy(),
        EncoderConfig {
            codec: VideoCodec::H264,
            input_surface_format: VideoInputSurfaceFormat::Argb32,
            width,
            height,
            fps_num: fps,
            fps_den: 1,
            bitrate_kbps: 4_000,
        },
        &manager,
        None,
    )
    .unwrap();
    let frame_100ns = encoder.frame_duration_100ns();
    for frame in 0..frames {
        encoder
            .write_frame_cpu(bgra, i64::from(frame) * frame_100ns, frame_100ns)
            .unwrap();
    }
    encoder.finalize().unwrap();
}

/// Every frame of a video as top-down BGRA rows.
pub(in crate::overlay::screen_record) struct DecodedVideo {
    pub width: u32,
    pub height: u32,
    pub frames: Vec<Vec<u8>>,
}

impl DecodedVideo {
    /// Mean blue, green and red over `columns` x `rows` of one frame.
    pub fn mean_bgr(
        &self,
        frame: usize,
        columns: std::ops::Range<u32>,
        rows: std::ops::Range<u32>,
    ) -> [f32; 3] {
        let pixels = &self.frames[frame];
        let mut sum = [0.0f32; 3];
        let mut count = 0.0;
        for y in rows {
            for x in columns.clone() {
                let at = ((y * self.width + x) * 4) as usize;
                for (total, &value) in sum.iter_mut().zip(&pixels[at..at + 3]) {
                    *total += f32::from(value);
                }
                count += 1.0;
            }
        }
        sum.map(|total| total / count)
    }
}

/// Frame size and signed row pitch of the reader's current RGB32 output.
fn rgb32_layout(reader: &IMFSourceReader, stream: u32) -> (u32, u32, i32) {
    let media_type = unsafe { reader.GetCurrentMediaType(stream) }.unwrap();
    let size = unsafe { media_type.GetUINT64(&MF_MT_FRAME_SIZE) }.unwrap();
    let (width, height) = ((size >> 32) as u32, size as u32);
    // A negative pitch is a bottom-up image; without one, RGB32 is top-down.
    let pitch = unsafe { media_type.GetUINT32(&MF_MT_DEFAULT_STRIDE) }
        .map_or(width as i32 * 4, |stride| stride as i32);
    (width, height, pitch)
}

/// Decodes every frame of `path` to BGRA.
pub(in crate::overlay::screen_record) fn decode_bgra(path: &Path) -> DecodedVideo {
    mf_startup().unwrap();
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let mut attributes = None;
    unsafe { MFCreateAttributes(&mut attributes, 1) }.unwrap();
    let attributes = attributes.unwrap();
    // The advanced processor honours the stream's full nominal range; the
    // basic one reads it as studio range and stretches mid-grey 128 to 130.
    let advanced = &MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING;
    unsafe { attributes.SetUINT32(advanced, 1) }.unwrap();
    let reader =
        unsafe { MFCreateSourceReaderFromURL(PCWSTR(wide.as_ptr()), &attributes) }.unwrap();
    let stream = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
    unsafe {
        reader
            .SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)
            .unwrap();
        reader.SetStreamSelection(stream, true).unwrap();
        let rgb32 = MFCreateMediaType().unwrap();
        rgb32
            .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
            .unwrap();
        rgb32.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32).unwrap();
        reader.SetCurrentMediaType(stream, None, &rgb32).unwrap();
    }

    let (mut width, mut height, mut pitch) = rgb32_layout(&reader, stream);
    let mut frames = Vec::new();
    while let Some((sample, _)) = read_stream_sample(&reader, stream, || {
        (width, height, pitch) = rgb32_layout(&reader, stream);
        Ok(())
    })
    .unwrap()
    {
        let buffer = unsafe { sample.ConvertToContiguousBuffer() }.unwrap();
        let mut data: *mut u8 = std::ptr::null_mut();
        let mut length = 0u32;
        unsafe { buffer.Lock(&mut data, None, Some(&mut length)) }.unwrap();
        let bytes = unsafe { std::slice::from_raw_parts(data, length as usize) };
        let row_bytes = width as usize * 4;
        let mut frame = Vec::with_capacity(row_bytes * height as usize);
        for row in 0..height as usize {
            let source_row = if pitch < 0 {
                height as usize - 1 - row
            } else {
                row
            };
            let at = source_row * pitch.unsigned_abs() as usize;
            frame.extend_from_slice(&bytes[at..at + row_bytes]);
        }
        unsafe { buffer.Unlock() }.unwrap();
        frames.push(frame);
    }
    DecodedVideo {
        width,
        height,
        frames,
    }
}
