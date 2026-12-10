//! A webcam export still renders when no zero-copy ring can be created (WARP,
//! non-DX12 paths, shared NT handles refused): the webcam then decodes on the
//! CPU path, as the primary stream already did. (Forcing every ring off also
//! keeps this debug-build test clear of wgpu's strict barrier assertion on
//! imported shared textures, which release builds do not compile in.)

use std::sync::atomic::AtomicBool;

use super::test_media::{decode_bgra, test_dir, write_clip};
use super::types::PipelineConfig;
use super::webcam::FORCE_CPU_PIPELINE;
use super::{CompositorUniforms, GpuCompositor, run_zero_copy_export};
use crate::overlay::screen_record::mf_encode::VideoCodec;
use crate::overlay::screen_record::native_export::config::{BakedWebcamFrame, TrimSegment};

const OUT_W: u32 = 320;
const OUT_H: u32 = 240;
const FPS: u32 = 30;
const FRAMES: u32 = 30;

fn write_solid_clip(path: &std::path::Path, width: u32, height: u32, value: u8) {
    let pixels: Vec<u8> = (0..width * height)
        .flat_map(|_| [value, value, value, 255])
        .collect();
    write_clip(path, (width, height), FPS, FRAMES, &pixels);
}

fn webcam_frame(time: f64) -> BakedWebcamFrame {
    BakedWebcamFrame {
        time,
        visible: true,
        opacity: 1.0,
        x: 0.0,
        y: 0.0,
        width: 120.0,
        height: 90.0,
        roundness_px: 0.0,
        shadow_px: 0.0,
        mirror: false,
        render_scale: 1.0,
    }
}

#[test]
#[ignore = "requires Media Foundation H.264 and a GPU adapter"]
fn webcam_export_falls_back_to_cpu_decode_when_rings_are_unavailable() {
    let dir = test_dir("webcam-fallback");
    let screen = dir.0.join("screen.mp4");
    let webcam = dir.0.join("webcam.mp4");
    let output = dir.0.join("out.mp4");
    write_solid_clip(&screen, OUT_W, OUT_H, 0);
    write_solid_clip(&webcam, 160, 120, 255);

    let source_times: Vec<f64> = (0..FRAMES).map(|frame| frame as f64 / FPS as f64).collect();
    let config = PipelineConfig {
        source_video_path: screen.to_string_lossy().into_owned(),
        output_path: output.to_string_lossy().into_owned(),
        audio_path: None,
        audio_is_preprocessed: false,
        audio_volume_points: Vec::new(),
        webcam_video_path: Some(webcam.to_string_lossy().into_owned()),
        webcam_offset_sec: 0.0,
        webcam_frames: source_times
            .iter()
            .map(|&time| webcam_frame(time))
            .collect(),
        output_width: OUT_W,
        output_height: OUT_H,
        framerate: FPS,
        bitrate_kbps: 800,
        speed_points: Vec::new(),
        trim_start: 0.0,
        duration: FRAMES as f64 / FPS as f64,
        codec: VideoCodec::H264,
        trim_segments: vec![TrimSegment {
            start_time: 0.0,
            end_time: FRAMES as f64 / FPS as f64,
        }],
        motion_blur_samples: 1,
        blur_zoom_shutter: 0.0,
        blur_pan_shutter: 0.0,
        blur_cursor_shutter: 0.0,
        video_width: OUT_W,
        video_height: OUT_H,
        crop_x: 0,
        crop_y: 0,
        overlay_frames: Vec::new(),
        animated_cursor_slots: Vec::new(),
    };
    let cancel = AtomicBool::new(false);
    let mut compositor =
        GpuCompositor::new(OUT_W, OUT_H, OUT_W, OUT_H, OUT_W, OUT_H, &cancel).unwrap();
    let build_uniforms =
        |_: f64, _: f64, _: f64, _: f64| CompositorUniforms::test_scene(OUT_W, OUT_H);

    FORCE_CPU_PIPELINE.with(|flag| flag.set(true));
    let result = run_zero_copy_export(
        &config,
        &mut compositor,
        &build_uniforms,
        None,
        &cancel,
        &source_times,
    );
    FORCE_CPU_PIPELINE.with(|flag| flag.set(false));
    let result = result.expect("webcam export must not fail without the shared ring");
    assert_eq!(result.frames_encoded, FRAMES);
    assert!(
        !result.gpu_encode,
        "the forced fallback reads back on the CPU"
    );

    let video = decode_bgra(&output);
    let luma = |x: u32, y: u32| video.mean_bgr(15, x..x + 1, y..y + 1)[1];
    let inside = luma(60, 45);
    let outside = luma(250, 200);
    assert!(
        inside > 200.0 && inside > outside + 100.0,
        "webcam not drawn: inside={inside} outside={outside}"
    );
}
