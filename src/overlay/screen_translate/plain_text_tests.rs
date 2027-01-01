//! The reader as an image step of a preset reaches it, from a picture to plain
//! text. Set `SGT_READER_IMAGE` to pictures separated by `;`, and
//! `SGT_READER_PROCESSOR` to leave a graphics card alone. Each text is written
//! next to its picture.

use std::sync::{Arc, atomic::AtomicBool};
use std::time::Instant;

use anyhow::{Context as _, Result};

use super::NoTextFound;
use crate::api::{TranslateImageRequest, translate_image_streaming};
use crate::component_registry::local_asr::Runtime;

fn read(image: image::RgbaImage, cancelled: bool) -> Result<String> {
    let mut shown = String::new();
    let request = TranslateImageRequest {
        groq_api_key: "",
        gemini_api_key: "",
        prompt: String::new(),
        model: "screen-text-reader".into(),
        provider: "local".into(),
        image,
        original_bytes: None,
        streaming_enabled: false,
        response_schema: None,
        cancel_token: Some(Arc::new(AtomicBool::new(cancelled))),
        request_timeout: None,
    };
    let text = translate_image_streaming(request, |chunk| shown.push_str(chunk))?;
    assert_eq!(shown, text);
    Ok(text)
}

fn blank() -> image::RgbaImage {
    image::RgbaImage::from_pixel(400, 200, image::Rgba([255; 4]))
}

#[test]
#[ignore = "downloads the reader and reads the pictures in SGT_READER_IMAGE"]
fn reads_pictures_as_plain_text() -> Result<()> {
    let paths = std::env::var_os("SGT_READER_IMAGE").context("SGT_READER_IMAGE")?;
    if std::env::var_os("SGT_READER_PROCESSOR").is_some() {
        Runtime::give_up_on_graphics();
    }
    let nothing = read(blank(), false).unwrap_err();
    assert!(nothing.is::<NoTextFound>(), "{nothing:#}");
    for path in std::env::split_paths(&paths) {
        let picture = crate::image_decode::load_from_memory(&std::fs::read(&path)?)?.into_rgba8();
        let started = Instant::now();
        let text = read(picture, false)?;
        eprintln!(
            "{}: {} characters by {} in {:.2} s",
            path.display(),
            text.chars().count(),
            Runtime::for_this_pc().id(),
            started.elapsed().as_secs_f64()
        );
        std::fs::write(path.with_extension("read.txt"), text)?;
    }
    super::super::shutdown_for_exit();
    Ok(())
}

#[test]
fn a_cancelled_read_ends_before_the_reader_starts() {
    let error = read(blank(), true).unwrap_err();
    assert!(
        error.to_string().contains("text reading failed"),
        "{error:#}"
    );
    assert!(format!("{error:#}").contains("cancelled"));
}
