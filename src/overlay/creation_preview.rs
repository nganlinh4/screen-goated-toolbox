use std::io::Cursor;
use std::path::Path;

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};

use crate::overlay::creation_source::{MAX_SOURCE_DIMENSION, MAX_SOURCE_PIXELS};
use crate::overlay::utils::media::data_url;

mod queue;
pub(crate) use queue::{
    register_async_target, request_async_preview, take_async_replies, unregister_async_target,
};

const DEFAULT_MAX_EDGE: u32 = 1_600;
const MIN_MAX_EDGE: u32 = 64;
const MAX_MAX_EDGE: u32 = 2_048;
const MAX_SOURCE_BYTES: u64 = 100 * 1024 * 1024;
const MAX_PREVIEW_ENCODED_BYTES: usize = 2 * 1024 * 1024;
const JPEG_QUALITY: u8 = 82;
const PROJECT_THUMBNAIL_EDGE: u32 = 128;
const PROJECT_THUMBNAIL_BYTES: usize = 12 * 1024;

pub fn read_image_preview(path: &str, max_edge: Option<u32>) -> Result<Value> {
    let preview = encode_image_preview(Path::new(path), max_edge)?;
    let mut result = json!({
        "sourceSizeBytes": preview.source_size_bytes,
        "previewSizeBytes": preview.encoded.len(),
        "width": preview.width,
        "height": preview.height,
        "previewWidth": preview.preview_width,
        "previewHeight": preview.preview_height
    });
    result["dataUrl"] = data_url(preview.mime, &preview.encoded).into();
    Ok(result)
}

pub(crate) fn project_thumbnail_data_url(path: &str) -> Result<String> {
    let (image, _) = load_preview_source(Path::new(path))?;
    for edge in [PROJECT_THUMBNAIL_EDGE, 96, 80, 64] {
        let rgb = if image.width().max(image.height()) <= edge {
            image.to_rgb8()
        } else {
            image.thumbnail(edge, edge).into_rgb8()
        };
        for quality in [72, 60, 48] {
            let encoded = crate::image_decode::encode_jpeg_rgb(
                rgb.as_raw(),
                rgb.width(),
                rgb.height(),
                quality,
            )
            .context("Could not encode the project thumbnail.")?;
            if encoded.len() <= PROJECT_THUMBNAIL_BYTES {
                return Ok(data_url("image/jpeg", &encoded));
            }
        }
    }
    bail!("Project thumbnail exceeds its storage limit.")
}

struct EncodedImagePreview {
    mime: &'static str,
    encoded: Vec<u8>,
    source_size_bytes: u64,
    width: u32,
    height: u32,
    preview_width: u32,
    preview_height: u32,
}

fn encode_image_preview(source: &Path, max_edge: Option<u32>) -> Result<EncodedImagePreview> {
    let (image, source_size_bytes) = load_preview_source(source)?;
    let (width, height) = (image.width(), image.height());
    let longest = image.width().max(image.height());
    let mut edge = max_edge
        .unwrap_or(DEFAULT_MAX_EDGE)
        .clamp(MIN_MAX_EDGE, MAX_MAX_EDGE)
        .min(longest);
    let (preview_width, preview_height, mime, encoded) = loop {
        let scaled;
        let preview = if edge == longest {
            &image
        } else {
            scaled = image.thumbnail(edge, edge);
            &scaled
        };
        let (mime, encoded) = encode_preview(preview)?;
        if encoded.len() <= MAX_PREVIEW_ENCODED_BYTES || edge <= MIN_MAX_EDGE {
            break (preview.width(), preview.height(), mime, encoded);
        }
        // In noisy PNGs the size tracks pixel count. Leave space for
        // compression variation and always make progress on a retry.
        let scale = (MAX_PREVIEW_ENCODED_BYTES as f64 / encoded.len() as f64).sqrt();
        edge = ((f64::from(edge) * (scale * 0.98).clamp(0.50, 0.95)) as u32).max(MIN_MAX_EDGE);
    };

    Ok(EncodedImagePreview {
        mime,
        encoded,
        source_size_bytes,
        width,
        height,
        preview_width,
        preview_height,
    })
}

fn encode_preview(preview: &image::DynamicImage) -> Result<(&'static str, Vec<u8>)> {
    if preview.color().has_alpha() {
        let mut encoded = Cursor::new(Vec::new());
        preview
            .write_to(&mut encoded, image::ImageFormat::Png)
            .context("Could not encode the image preview.")?;
        Ok(("image/png", encoded.into_inner()))
    } else {
        let converted;
        let rgb = if let Some(rgb) = preview.as_rgb8() {
            rgb
        } else {
            converted = preview.to_rgb8();
            &converted
        };
        let encoded = crate::image_decode::encode_jpeg_rgb(
            rgb.as_raw(),
            rgb.width(),
            rgb.height(),
            JPEG_QUALITY,
        )
        .context("Could not encode the image preview.")?;
        Ok(("image/jpeg", encoded))
    }
}

fn load_preview_source(source: &Path) -> Result<(image::DynamicImage, u64)> {
    use std::io::Read as _;

    let file = std::fs::File::open(source)
        .with_context(|| format!("Could not open image: {}", source.display()))?;
    let metadata = file.metadata().context("Could not inspect the image.")?;
    let size = metadata.len();
    if !metadata.is_file() || size == 0 || size > MAX_SOURCE_BYTES {
        bail!("Image size is outside the supported range.");
    }
    // Validate and decode the same bytes, even if the path is replaced.
    let mut bytes = Vec::with_capacity(size as usize + 1);
    file.take(size + 1)
        .read_to_end(&mut bytes)
        .context("Could not read the image.")?;
    if bytes.len() as u64 != size {
        bail!("Image changed while it was being read.");
    }
    let (width, height) = crate::image_decode::dimensions_from_memory(&bytes)
        .context("Could not read the image dimensions.")?;
    validate_dimensions(width, height)?;
    let image =
        crate::image_decode::load_from_memory(&bytes).context("Could not decode the image.")?;
    validate_dimensions(image.width(), image.height())?;
    Ok((image, size))
}

fn validate_dimensions(width: u32, height: u32) -> Result<()> {
    if width == 0 || height == 0 {
        bail!("Image dimensions must be positive.");
    }
    if width > MAX_SOURCE_DIMENSION
        || height > MAX_SOURCE_DIMENSION
        || u64::from(width) * u64::from(height) > MAX_SOURCE_PIXELS
    {
        bail!("Image dimensions are outside the supported range.");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{
        PROJECT_THUMBNAIL_BYTES, project_thumbnail_data_url, read_image_preview,
        validate_dimensions,
    };
    use crate::paths::TestTempDir;
    use base64::{Engine as _, engine::general_purpose};
    use image::{ImageBuffer, Rgb, Rgba};

    #[test]
    fn every_admitted_source_size_has_a_preview() {
        // A 48 MP phone photo is admitted as a creation source.
        const { assert!(crate::overlay::creation_source::MAX_SOURCE_PIXELS >= 8_000 * 6_000) };
        const {
            assert!(
                crate::image_decode::MAX_PIXELS
                    >= crate::overlay::creation_source::MAX_SOURCE_PIXELS
            );
        };
        validate_dimensions(8_000, 6_000).unwrap();
        let side = (crate::overlay::creation_source::MAX_SOURCE_PIXELS as f64).sqrt() as u32;
        validate_dimensions(side, side).unwrap();
        assert!(validate_dimensions(side + 1, side + 1).is_err());
    }

    #[test]
    fn a_small_transparent_source_keeps_every_pixel_without_enlargement() {
        let dir = TestTempDir::new("preview-small");
        let path = dir.join("alpha.png");
        let source = ImageBuffer::from_fn(32, 16, |x, y| {
            Rgba([x as u8, y as u8, 254, (x * 8 + y / 2) as u8])
        });
        source.save(&path).unwrap();

        let result = read_image_preview(path.to_str().unwrap(), None).unwrap();
        assert_eq!(result["previewWidth"], 32);
        assert_eq!(result["previewHeight"], 16);
        let url = result["dataUrl"].as_str().unwrap();
        let encoded = url.strip_prefix("data:image/png;base64,").unwrap();
        let decoded = general_purpose::STANDARD.decode(encoded).unwrap();
        assert_eq!(result["previewSizeBytes"], decoded.len());
        let image = crate::image_decode::load_from_memory(&decoded).unwrap();
        assert_eq!(image.as_rgba8(), Some(&source));
    }

    #[test]
    fn small_opaque_previews_and_project_thumbnails_keep_the_source_dimensions() {
        let dir = TestTempDir::new("preview-opaque");
        let path = dir.join("input.png");
        ImageBuffer::from_pixel(16, 9, Rgb([42_u8, 80, 217]))
            .save(&path)
            .unwrap();
        let path = path.to_str().unwrap();
        let result = read_image_preview(path, Some(2_048)).unwrap();
        let thumbnail = project_thumbnail_data_url(path).unwrap();
        for url in [result["dataUrl"].as_str().unwrap(), &thumbnail] {
            let encoded = url.strip_prefix("data:image/jpeg;base64,").unwrap();
            let decoded = general_purpose::STANDARD.decode(encoded).unwrap();
            assert_eq!(
                crate::image_decode::dimensions_from_memory(&decoded).unwrap(),
                (16, 9)
            );
        }
    }

    #[test]
    fn preview_is_bounded_and_decodable() {
        let dir = TestTempDir::new("preview-image");
        let path = dir.join("source.png");
        let source = ImageBuffer::from_fn(2_048, 1_024, |x, y| {
            Rgb([(x % 255) as u8, (y % 255) as u8, ((x + y) % 255) as u8])
        });
        source.save(&path).unwrap();

        let value = read_image_preview(path.to_str().unwrap(), Some(128)).unwrap();
        assert_eq!(value["width"], 2_048);
        assert_eq!(value["height"], 1_024);
        assert_eq!(value["previewWidth"], 128);
        assert_eq!(value["previewHeight"], 64);

        let data_url = value["dataUrl"].as_str().unwrap();
        let encoded = data_url.split_once(',').unwrap().1;
        let decoded = general_purpose::STANDARD.decode(encoded).unwrap();
        let preview = crate::image_decode::load_from_memory(&decoded).unwrap();
        assert_eq!((preview.width(), preview.height()), (128, 64));
    }

    #[test]
    fn alpha_preview_is_adaptively_downscaled_to_encoded_budget() {
        let dir = TestTempDir::new("preview-image");
        let path = dir.join("source.png");
        let source = ImageBuffer::from_fn(1_024, 1_024, |x, y| {
            let value = x
                .wrapping_mul(1_664_525)
                .wrapping_add(y.wrapping_mul(1_013_904_223));
            Rgba([
                value as u8,
                (value >> 8) as u8,
                (value >> 16) as u8,
                ((value >> 24) as u8).max(1),
            ])
        });
        source.save(&path).unwrap();

        let value = read_image_preview(path.to_str().unwrap(), Some(1_600)).unwrap();
        assert!(value["previewSizeBytes"].as_u64().unwrap() <= 2 * 1024 * 1024);
        assert!(value["previewWidth"].as_u64().unwrap() < 1_024);
        assert!(value["previewHeight"].as_u64().unwrap() < 1_024);
    }

    #[test]
    fn durable_project_thumbnail_is_tightly_bounded() {
        let dir = TestTempDir::new("preview-image");
        let path = dir.join("source.png");
        ImageBuffer::from_fn(512, 512, |x, y| {
            let value = x.wrapping_mul(1_103_515_245).wrapping_add(y * 12_345);
            Rgba([value as u8, (value >> 8) as u8, (value >> 16) as u8, 255])
        })
        .save(&path)
        .unwrap();

        let data_url = project_thumbnail_data_url(path.to_str().unwrap()).unwrap();
        let encoded = data_url.split_once(',').unwrap().1;
        let decoded = general_purpose::STANDARD.decode(encoded).unwrap();
        assert!(decoded.len() <= PROJECT_THUMBNAIL_BYTES);
        let thumbnail = crate::image_decode::load_from_memory(&decoded).unwrap();
        assert!(thumbnail.width() <= 128 && thumbnail.height() <= 128);
    }
}
