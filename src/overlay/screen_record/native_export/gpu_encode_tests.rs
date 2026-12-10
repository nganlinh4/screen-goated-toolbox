//! A short export through the production GPU-encode path, the one a user
//! export takes once its JSON is parsed: `run_native_export_with_staged`
//! decodes the source on the GPU, composites into the export output, copies
//! that into the shared encode ring and encodes it with Media Foundation's
//! hardware H.264 encoder. The file is then read back by
//! `test_media::decode_bgra`, a decode path the export does not use, and
//! checked for frame count, size and colour.
//!
//! The source has four vertical bands: black, mid-grey, white and orange.
//! Exported at its own size with the video covering the canvas, every band
//! must come back as it went in. Mid-grey is the sRGB witness: one sRGB
//! conversion too many washes it out to about 188, one too few darkens it to
//! about 55. Orange catches a channel swap.
//!
//! The encode ring import trips wgpu-core's debug assertions, so run these
//! with them off (see `gpu_pipeline/output_copy_tests.rs`):
//!
//! ```text
//! cargo test --manifest-path native/recorder_worker/Cargo.toml --locked \
//!   --config "profile.test.package.wgpu-core.debug-assertions=false" \
//!   -- --ignored native_export::gpu_encode_tests
//! ```

use std::path::Path;

use super::super::gpu_export::simulate_no_format_casting;
use super::super::gpu_pipeline::test_media::{DecodedVideo, decode_bgra, test_dir, write_clip};
use super::config::ExportConfig;
use super::{EXPORT_FLAGS_TEST_LOCK, ExportActiveGuard, run_native_export_with_staged, staging};

const WIDTH: u32 = 320;
const HEIGHT: u32 = 240;
const FPS: u32 = 30;
const SOURCE_FRAMES: u32 = 30;
const EXPORT_FRAMES: u32 = 12;
const BAND_WIDTH: u32 = WIDTH / 4;
/// Each band's name and source BGR, left to right.
const BANDS: [(&str, [u8; 3]); 4] = [
    ("black", [0, 0, 0]),
    ("mid-grey", [128, 128, 128]),
    ("white", [255, 255, 255]),
    ("orange", [40, 120, 220]),
];
/// Mean channel error allowed per band after two H.264 passes on flat colour.
/// A wrong sRGB step moves mid-grey about 70 levels.
const BAND_TOLERANCE: f32 = 4.0;
/// Mean channel drift allowed between the exported band and the same reader's
/// view of the source: the export's own H.264 pass.
const EXPORT_DRIFT: f32 = 2.0;

fn band_frame() -> Vec<u8> {
    (0..WIDTH * HEIGHT)
        .flat_map(|pixel| {
            let [b, g, r] = BANDS[(pixel % WIDTH / BAND_WIDTH) as usize].1;
            [b, g, r, 255]
        })
        .collect()
}

/// The smallest export request for this clip, with no edits applied.
fn export_config(source: &Path, output_dir: &Path) -> ExportConfig {
    let duration = f64::from(EXPORT_FRAMES) / f64::from(FPS);
    serde_json::from_value(serde_json::json!({
        "width": WIDTH, "height": HEIGHT, "framerate": FPS,
        "sourceVideoPath": source, "outputDir": output_dir, "format": "mp4",
        "trimStart": 0, "duration": duration,
        "segment": {
            "crop": null,
            "trimSegments": [{ "startTime": 0, "endTime": duration }],
            "cursorVisibilitySegments": null
        },
        "backgroundConfig": {
            "scale": 100, "borderRadius": 0, "backgroundType": "solid",
            "shadow": 0, "cursorScale": 1
        }
    }))
    .unwrap()
}

struct BandExport {
    result: serde_json::Value,
    source: DecodedVideo,
    exported: DecodedVideo,
}

fn export_bands() -> BandExport {
    let _flags = EXPORT_FLAGS_TEST_LOCK
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let dir = test_dir("gpu-encode-e2e");
    let source = dir.0.join("source.mp4");
    write_clip(&source, (WIDTH, HEIGHT), FPS, SOURCE_FRAMES, &band_frame());
    let config = export_config(&source, &dir.0);
    config.validate().unwrap();
    let _export = ExportActiveGuard::activate().unwrap();
    let staged = staging::take_staged_for("gpu-encode-e2e", "clip");
    let result = run_native_export_with_staged(config, staged, 0.0, None).unwrap();
    let exported = decode_bgra(Path::new(result["path"].as_str().expect("output path")));
    BandExport {
        result,
        source: decode_bgra(&source),
        exported,
    }
}

fn assert_bands_survive(export: &BandExport) {
    let BandExport {
        result,
        source,
        exported,
    } = export;
    assert_eq!(result["status"], "success");
    assert_eq!(
        result["gpuEncode"], true,
        "frames must reach the encode ring"
    );
    assert_eq!(result["frames"], EXPORT_FRAMES);
    assert_eq!((exported.width, exported.height), (WIDTH, HEIGHT));
    assert_eq!(exported.frames.len(), EXPORT_FRAMES as usize);

    // Each band's middle half, clear of chroma bleed at its edges.
    let rows = HEIGHT / 4..HEIGHT * 3 / 4;
    for (band, (name, bgr)) in BANDS.iter().enumerate() {
        let left = band as u32 * BAND_WIDTH + BAND_WIDTH / 4;
        let columns = left..left + BAND_WIDTH / 2;
        let reference = source.mean_bgr(0, columns.clone(), rows.clone());
        for frame in 0..exported.frames.len() {
            let got = exported.mean_bgr(frame, columns.clone(), rows.clone());
            if frame == 0 {
                println!("{name}: source BGR {reference:.1?}, exported BGR {got:.1?}");
            }
            for channel in 0..3 {
                let (got, want) = (got[channel], f32::from(bgr[channel]));
                assert!(
                    (got - want).abs() <= BAND_TOLERANCE
                        && (got - reference[channel]).abs() <= EXPORT_DRIFT,
                    "{name} frame {frame} channel {channel}: exported {got:.1}, \
                     drawn {want}, source decodes to {:.1}",
                    reference[channel]
                );
            }
        }
    }
}

#[test]
#[ignore = "encodes on the GPU; needs wgpu-core without debug assertions (module docs)"]
fn a_gpu_encoded_export_keeps_frame_count_size_and_colour() {
    assert_bands_survive(&export_bands());
}

#[test]
#[ignore = "encodes on the GPU; needs wgpu-core without debug assertions (module docs)"]
fn a_typeless_output_exports_the_same_colours() {
    assert_bands_survive(&simulate_no_format_casting(export_bands));
}
