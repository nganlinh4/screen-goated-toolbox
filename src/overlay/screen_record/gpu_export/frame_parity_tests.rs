//! Renders through the real export compositor and compares pixels with what
//! the Canvas 2D preview draws. Canvas composites every layer on encoded sRGB
//! values, so semi-transparent overlays, the webcam, the frame shadow and
//! motion-blur averaging must blend on those values in export too. The frame
//! and webcam references are `parity-fixtures/render-frame-shadow/golden.json`
//! and `parity-fixtures/render-webcam-shadow/golden.json`, captured from
//! Chromium (the preview runs in WebView2) by
//! `parity-fixtures/render-canvas-golden.py`.

use super::{CompositorUniforms, GpuCompositor};
use crate::overlay::screen_record::native_export::config::{BakedWebcamFrame, OverlayQuad};
use std::sync::atomic::AtomicBool;

const FRAME_GOLDEN: &str =
    include_str!("../../../../parity-fixtures/render-frame-shadow/golden.json");
const WEBCAM_GOLDEN: &str =
    include_str!("../../../../parity-fixtures/render-webcam-shadow/golden.json");
/// Encoded levels. Skia approximates the Gaussian with box passes and
/// quantizes the coverage of curved edges by supersampling.
const SHADOW_TOLERANCE: f32 = 4.0;
/// Encoded grey levels for a single blend: 8-bit rounding only.
const BLEND_TOLERANCE: f32 = 1.5;

fn srgb_to_linear(level: f32) -> f32 {
    let c = level / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// A flat background of the given encoded grey level, with the video frame at
/// `(left, top)` and `size` output pixels and no cursor.
fn scene(size: u32, grey: f32, left: f32, top: f32, frame: [f32; 2]) -> CompositorUniforms {
    let side = size as f32;
    let linear = srgb_to_linear(grey);
    let mut uniforms = CompositorUniforms::test_scene(size, size);
    uniforms.gradient_color1 = [linear, linear, linear, 1.0];
    uniforms.gradient_color2 = [linear, linear, linear, 1.0];
    uniforms.video_offset = [left / side, top / side];
    uniforms.video_size = frame;
    uniforms.video_scale = [frame[0] / side, frame[1] / side];
    uniforms
}

/// A flat background with the video frame outside the canvas.
fn backdrop(size: u32, grey: f32) -> CompositorUniforms {
    scene(size, grey, 10.0 * size as f32, 0.0, [1.0, 1.0])
}

/// A white video frame; nothing drawn yet.
fn compositor(size: u32) -> GpuCompositor {
    let cancel = AtomicBool::new(false);
    let compositor =
        GpuCompositor::new(size, size, 8, 8, 1, 1, &cancel).expect("export compositor");
    compositor.upload_frame(&[255; 8 * 8 * 4]);
    compositor
}

/// The rendered output's encoded green levels, row by row. Every scene here
/// is grey or, under the webcam shadow, within a level of it.
fn read_levels(compositor: &mut GpuCompositor) -> Vec<f32> {
    let cancel = AtomicBool::new(false);
    compositor.enqueue_output_readback().unwrap();
    let mut pixels = Vec::new();
    compositor.readback_output(&mut pixels, &cancel).unwrap();
    let (bgra_pixels, _) = pixels.as_chunks::<4>();
    bgra_pixels
        .iter()
        .map(|bgra| {
            assert!(
                bgra[0].abs_diff(bgra[1]) <= 1 && bgra[1].abs_diff(bgra[2]) <= 1,
                "grey"
            );
            f32::from(bgra[1])
        })
        .collect()
}

fn assert_level(got: f32, preview: f32, what: &str) {
    assert!(
        (got - preview).abs() <= BLEND_TOLERANCE,
        "{what}: export {got} vs preview {preview:.1}"
    );
}

fn number(value: &serde_json::Value) -> f32 {
    value.as_f64().expect("number") as f32
}

/// Compares the case's row, column and diagonal with the rendered levels and
/// records every line whose worst pixel is off by more than the tolerance.
fn compare_lines(case: &serde_json::Value, levels: &[f32], size: u32, failures: &mut Vec<String>) {
    let name = case["name"].as_str().expect("name");
    let size = u64::from(size);
    let field = |line: &str, key: &str| case[line][key].as_u64().expect(key);
    let index = |x: u64, y: u64| (y * size + x) as usize;
    let lines: [(&str, usize, usize); 3] = [
        ("row", index(field("row", "x0"), field("row", "y")), 1),
        (
            "column",
            index(field("column", "x"), field("column", "y0")),
            size as usize,
        ),
        (
            "diagonal",
            index(field("diagonal", "x0"), field("diagonal", "y0")),
            size as usize + 1,
        ),
    ];
    for (line, first, stride) in lines {
        let preview = case[line]["values"].as_array().expect("values");
        let (worst, at) = preview
            .iter()
            .enumerate()
            .map(|(i, want)| ((levels[first + i * stride] - number(want)).abs(), i))
            .fold(
                (0.0, 0),
                |best, next| if next.0 > best.0 { next } else { best },
            );
        println!("{name} {line}: worst {worst} at offset {at}");
        if worst > SHADOW_TOLERANCE {
            failures.push(format!(
                "{name} {line} offset {at}: export {} vs preview {}",
                levels[first + at * stride],
                preview[at]
            ));
        }
    }
}

#[test]
#[ignore = "renders on the GPU"]
fn frame_edge_and_shadow_match_the_canvas_preview() {
    let golden: serde_json::Value = serde_json::from_str(FRAME_GOLDEN).expect("golden parses");
    let frame = &golden["frame"];
    let size = frame["size"].as_u64().expect("size") as u32;
    let mut failures = Vec::new();
    for case in golden["cases"].as_array().expect("cases") {
        let shadow = number(&case["shadow"]);
        let mut uniforms = scene(
            size,
            number(&case["background"]),
            number(&frame["left"]),
            number(&frame["top"]),
            [number(&frame["width"]), number(&frame["height"])],
        );
        uniforms.border_radius = number(&case["radius"]);
        uniforms.shadow_blur = shadow;
        uniforms.shadow_offset = shadow * 0.5;
        uniforms.shadow_opacity = if shadow > 0.0 { 0.5 } else { 0.0 };
        uniforms.frame_scale = number(&case["scale"]);
        let mut compositor = compositor(size);
        compositor.render_to_output(&uniforms, true, None);
        compare_lines(case, &read_levels(&mut compositor), size, &mut failures);
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
#[ignore = "renders on the GPU"]
fn webcam_edge_and_shadow_match_the_canvas_preview() {
    let golden: serde_json::Value = serde_json::from_str(WEBCAM_GOLDEN).expect("golden parses");
    let webcam = &golden["webcam"];
    let size = webcam["size"].as_u64().expect("size") as u32;
    let mut failures = Vec::new();
    for case in golden["cases"].as_array().expect("cases") {
        let mut compositor = compositor(size);
        compositor.upload_webcam_frame(&[255; 4], 1, 1).unwrap();
        compositor.render_to_output(&backdrop(size, number(&case["background"])), true, None);
        let frame = BakedWebcamFrame {
            time: 0.0,
            visible: true,
            opacity: f64::from(number(&case["opacity"])),
            x: f64::from(number(&webcam["x"])),
            y: f64::from(number(&webcam["y"])),
            width: f64::from(number(&webcam["width"])),
            height: f64::from(number(&webcam["height"])),
            roundness_px: f64::from(number(&case["roundness"])),
            shadow_px: f64::from(number(&case["shadow"])),
            mirror: false,
            render_scale: f64::from(number(&case["scale"])),
        };
        compositor.render_post_overlays(Some(&frame), &[]);
        compare_lines(case, &read_levels(&mut compositor), size, &mut failures);
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
#[ignore = "renders on the GPU"]
fn overlay_pixels_composite_on_encoded_values() {
    const SIZE: u32 = 32;
    // Atlas texels as the Canvas bake stores them (straight alpha): the
    // default subtitle pill, black at 0.65, and white text antialiasing at 0.5.
    let atlas = [0, 0, 0, 166, 255, 255, 255, 128];
    let quad = |x: f32, u: f32| OverlayQuad {
        x,
        y: 0.0,
        w: 16.0,
        h: 32.0,
        u,
        v: 0.0,
        uw: 0.0,
        vh: 0.0,
        alpha: 1.0,
    };
    // The atlas texels sit at u = 0.25 and 0.75 of the 2x1 atlas. Canvas
    // source-over: src * alpha + dst * (1 - alpha), on encoded levels.
    for (background, x, u, preview) in [
        (255.0, 0.0, 0.25, 255.0 * (1.0 - 166.0 / 255.0)),
        (0.0, 16.0, 0.75, 128.0),
    ] {
        let mut compositor = compositor(SIZE);
        compositor.upload_atlas(&atlas, 2, 1).unwrap();
        compositor.render_to_output(&backdrop(SIZE, background), true, None);
        compositor.render_post_overlays(None, &[quad(x, u)]);
        let levels = read_levels(&mut compositor);
        assert_level(
            levels[(16 * SIZE) as usize + x as usize + 8],
            preview,
            "overlay",
        );
    }
}

#[test]
#[ignore = "renders on the GPU"]
fn webcam_at_half_opacity_composites_on_encoded_values() {
    const SIZE: u32 = 32;
    let mut compositor = compositor(SIZE);
    compositor.upload_webcam_frame(&[255; 4], 1, 1).unwrap();
    compositor.render_to_output(&backdrop(SIZE, 0.0), true, None);
    let webcam = BakedWebcamFrame {
        time: 0.0,
        visible: true,
        opacity: 0.5,
        x: 8.0,
        y: 8.0,
        width: 16.0,
        height: 16.0,
        roundness_px: 0.0,
        shadow_px: 0.0,
        mirror: false,
        render_scale: 1.0,
    };
    compositor.render_post_overlays(Some(&webcam), &[]);
    let levels = read_levels(&mut compositor);
    // Canvas: the webcam's rgba(0,0,0,0.14) fill, then white, both at
    // globalAlpha 0.5, over black.
    assert_level(levels[(16 * SIZE + 16) as usize], 127.5, "webcam");
}

#[test]
#[ignore = "renders on the GPU"]
fn motion_blur_sub_frames_average_on_encoded_values() {
    const SIZE: u32 = 32;
    let mut compositor = compositor(SIZE);
    // The preview draws sub-frame i at globalAlpha 1 / (i + 1).
    let passes = [(backdrop(SIZE, 255.0), 1.0), (backdrop(SIZE, 0.0), 0.5)];
    compositor.render_accumulate_batched(&passes, None);
    let levels = read_levels(&mut compositor);
    assert_level(levels[(16 * SIZE + 16) as usize], 127.5, "average");
}
