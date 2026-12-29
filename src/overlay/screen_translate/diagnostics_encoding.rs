use super::super::contract::DetectedTextRegion;
use super::super::geometry::PixelRegion;
use anyhow::{Context, Result};
use std::path::Path;

pub(super) fn save_detector_preview(
    path: &Path,
    source_jpeg: &[u8],
    candidates: &[DetectedTextRegion],
) -> Result<()> {
    let mut image = crate::image_decode::load_from_memory(source_jpeg)
        .context("decode detector evidence source")?
        .to_rgba8();
    let (width, height) = image.dimensions();
    for candidate in candidates {
        draw_box(
            &mut image,
            candidate.bounds.rescale(width, height)?.pixels(),
        );
    }
    save_jpeg(path, &image)
}

fn draw_box(image: &mut image::RgbaImage, region: PixelRegion) {
    if region.width == 0 || region.height == 0 || image.width() == 0 || image.height() == 0 {
        return;
    }
    let left = region.x.min(image.width() - 1);
    let top = region.y.min(image.height() - 1);
    let right = region
        .x
        .saturating_add(region.width.saturating_sub(1))
        .min(image.width() - 1);
    let bottom = region
        .y
        .saturating_add(region.height.saturating_sub(1))
        .min(image.height() - 1);
    for inset in 0..3_u32 {
        let x1 = left.saturating_add(inset).min(right);
        let x2 = right.saturating_sub(inset).max(left);
        let y1 = top.saturating_add(inset).min(bottom);
        let y2 = bottom.saturating_sub(inset).max(top);
        for x in x1..=x2 {
            image.put_pixel(x, y1, image::Rgba([255, 40, 80, 255]));
            image.put_pixel(x, y2, image::Rgba([255, 40, 80, 255]));
        }
        for y in y1..=y2 {
            image.put_pixel(x1, y, image::Rgba([255, 40, 80, 255]));
            image.put_pixel(x2, y, image::Rgba([255, 40, 80, 255]));
        }
    }
}

pub(super) fn spawn_write(path: std::path::PathBuf, bytes: Vec<u8>) {
    crate::bg_thread::spawn_named(
        "sgt-screen-translate-evidence-source".to_string(),
        move || {
            if let Err(error) = std::fs::write(path, bytes) {
                crate::log_info!("[Screen Translate] source evidence failed: {error}");
            }
        },
    )
    .ok();
}

pub(super) fn save_jpeg(path: &std::path::Path, image: &image::RgbaImage) -> Result<()> {
    let bytes =
        crate::image_decode::encode_jpeg_rgba(image.as_raw(), image.width(), image.height(), 88)?;
    std::fs::write(path, bytes)?;
    Ok(())
}

/// Keep viewer encoding off the capture-to-OCR critical path. The immutable
/// worker input remains available for lossless diagnostic overlays.
pub(super) fn spawn_source(
    directory: &Path,
    encoded: Vec<u8>,
) -> std::io::Result<std::thread::JoinHandle<()>> {
    let directory = directory.to_path_buf();
    crate::bg_thread::spawn_named("sgt-screen-translate-evidence-source".into(), move || {
        let result = (|| -> Result<()> {
            if encoded.starts_with(b"\x89PNG") {
                std::fs::write(directory.join("source.png"), &encoded)?;
            }
            std::fs::write(directory.join("source.jpg"), source_jpeg(&encoded)?)?;
            Ok(())
        })();
        if let Err(error) = result {
            crate::log_info!("[Screen Translate] source evidence failed: {error:#}");
        }
    })
}

fn source_jpeg(encoded: &[u8]) -> Result<Vec<u8>> {
    if !encoded.starts_with(b"\x89PNG") {
        return Ok(encoded.to_vec());
    }
    let rgb = crate::image_decode::load_from_memory(encoded)?.to_rgb8();
    crate::image_decode::encode_jpeg_rgb(rgb.as_raw(), rgb.width(), rgb.height(), 95)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ExtendedColorType, ImageEncoder as _};

    #[test]
    fn viewer_encoding_accepts_lossless_input_and_preserves_existing_jpeg() {
        let mut png = Vec::new();
        image::codecs::png::PngEncoder::new(&mut png)
            .write_image(
                &[30, 90, 150, 255].repeat(16),
                4,
                4,
                ExtendedColorType::Rgba8,
            )
            .unwrap();
        let jpeg = source_jpeg(&png).unwrap();
        assert_eq!(
            crate::image_decode::load_from_memory(&jpeg)
                .unwrap()
                .to_rgb8()
                .dimensions(),
            (4, 4)
        );
        assert_eq!(source_jpeg(&jpeg).unwrap(), jpeg);
        assert!(source_jpeg(b"\x89PNGinvalid").is_err());
    }
}
