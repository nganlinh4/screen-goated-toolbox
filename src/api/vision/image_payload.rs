use crate::api::providers::Provider;
use anyhow::{Result, bail};
use base64::{Engine as _, engine::general_purpose};
use image::{ImageBuffer, Rgba};
use std::sync::Arc;

const MAX_DIMENSION: u32 = 2048;
/// Inline request bodies are base64 encoded, so the raw original must leave
/// generous room below the provider's inline request ceiling.
const ZERO_COPY_MAX_BYTES: usize = 8_000_000;
pub(super) const GROQ_SAFE_REQUEST_BYTES: usize = 3_800_000;
const GROQ_JSON_RESERVE_BYTES: usize = 16_384;
const GROQ_MAX_IMAGE_BYTES: usize = 2_500_000;
const GROQ_MIN_IMAGE_BYTES: usize = 262_144;
const GROQ_JPEG_QUALITIES: [u8; 5] = [90, 82, 74, 66, 58];
const GROQ_RESIZE_DIMENSIONS: [u32; 6] = [2048, 1792, 1536, 1280, 1024, 768];
pub(super) struct PreparedImage {
    pub(super) b64_image: String,
    pub(super) image_data: Arc<[u8]>,
    pub(super) mime_type: String,
    pub(super) original_bytes: Option<Arc<[u8]>>,
    pub(super) width: u32,
    pub(super) height: u32,
}

pub(super) fn prepare_image_payload(
    provider: &str,
    model: &str,
    image: ImageBuffer<Rgba<u8>, Vec<u8>>,
    original_bytes: Option<Arc<[u8]>>,
    prompt_bytes: usize,
) -> Result<PreparedImage> {
    let request_profile = crate::model_config::vision_request_profile(provider, model);
    let provider = Provider::from_wire(provider);
    if provider == Some(Provider::Google)
        && request_profile
            .minimum_dimension
            .is_none_or(|minimum| image.width().min(image.height()) >= minimum)
        && let Some(bytes) = &original_bytes
        && let Some(mime_type) = zero_copy_mime_type(bytes, image.width(), image.height())
    {
        return Ok(prepared(
            bytes.clone(),
            mime_type.to_string(),
            None,
            image.width(),
            image.height(),
        ));
    }

    let (width, height) = compatible_dimensions(
        image.width(),
        image.height(),
        request_profile.minimum_dimension,
    )?;
    let needs_resize = (width, height) != image.dimensions();
    let resized = if needs_resize {
        resize(image, width, height)
    } else {
        image
    };
    let png: Arc<[u8]> = match &original_bytes {
        // These pixels are already encoded, as in every screen capture.
        Some(bytes) if !needs_resize && crate::image_decode::is_plain_png(bytes) => bytes.clone(),
        _ => crate::image_decode::encode_png(&resized)?.into(),
    };
    if provider != Some(Provider::Groq) {
        return Ok(prepared(
            png,
            "image/png".to_string(),
            original_bytes,
            resized.width(),
            resized.height(),
        ));
    }

    let budget = groq_image_byte_budget(prompt_bytes)?;
    if png.len() <= budget {
        println!(
            "DEBUG: Groq vision PNG fits budget: {} <= {budget} bytes",
            png.len()
        );
        return Ok(prepared(
            png,
            "image/png".to_string(),
            original_bytes,
            resized.width(),
            resized.height(),
        ));
    }

    for max_dimension in GROQ_RESIZE_DIMENSIONS {
        let candidate = resize_to_max(&resized, max_dimension);
        if request_profile
            .minimum_dimension
            .is_some_and(|minimum| candidate.width().min(candidate.height()) < minimum)
        {
            continue;
        }
        for quality in GROQ_JPEG_QUALITIES {
            let jpeg = encode_jpeg(&candidate, quality)?;
            if jpeg.len() <= budget {
                println!(
                    "DEBUG: Groq vision image compressed: {}x{}, JPEG q{quality}, {} bytes (budget {budget})",
                    candidate.width(),
                    candidate.height(),
                    jpeg.len()
                );
                return Ok(prepared(
                    jpeg.into(),
                    "image/jpeg".to_string(),
                    original_bytes,
                    candidate.width(),
                    candidate.height(),
                ));
            }
        }
    }

    bail!("Groq vision image cannot fit the safe request-size budget")
}

fn prepared(
    bytes: Arc<[u8]>,
    mime_type: String,
    original_bytes: Option<Arc<[u8]>>,
    width: u32,
    height: u32,
) -> PreparedImage {
    PreparedImage {
        b64_image: general_purpose::STANDARD.encode(&bytes),
        image_data: bytes,
        mime_type,
        original_bytes,
        width,
        height,
    }
}

fn groq_image_byte_budget(prompt_bytes: usize) -> Result<usize> {
    let available_base64 = GROQ_SAFE_REQUEST_BYTES
        .checked_sub(GROQ_JSON_RESERVE_BYTES + prompt_bytes)
        .ok_or_else(|| anyhow::anyhow!("Prompt is too large for a Groq vision request"))?;
    let raw_budget = available_base64 / 4 * 3;
    if raw_budget < GROQ_MIN_IMAGE_BYTES {
        bail!("Prompt leaves too little room for a Groq vision image");
    }
    Ok(raw_budget.min(GROQ_MAX_IMAGE_BYTES))
}

fn compatible_dimensions(width: u32, height: u32, minimum: Option<u32>) -> Result<(u32, u32)> {
    anyhow::ensure!(width > 0 && height > 0, "HTTP 400: Empty image dimensions");
    let lower = f64::from(minimum.unwrap_or(1)) / f64::from(width.min(height));
    let upper = f64::from(MAX_DIMENSION) / f64::from(width.max(height));
    anyhow::ensure!(
        lower <= upper,
        "HTTP 400: Image aspect ratio cannot satisfy endpoint dimensions"
    );
    let scale = 1.0_f64.clamp(lower, upper);
    Ok((
        (f64::from(width) * scale).round() as u32,
        (f64::from(height) * scale).round() as u32,
    ))
}

fn resize_to_max(
    image: &ImageBuffer<Rgba<u8>, Vec<u8>>,
    max_dimension: u32,
) -> ImageBuffer<Rgba<u8>, Vec<u8>> {
    if image.width() <= max_dimension && image.height() <= max_dimension {
        return image.clone();
    }
    let scale = max_dimension as f64 / image.width().max(image.height()) as f64;
    let width = (image.width() as f64 * scale).round().max(1.0) as u32;
    let height = (image.height() as f64 * scale).round().max(1.0) as u32;
    resize(image.clone(), width, height)
}

/// `DynamicImage` uses the image crate's own copy of the resizer, which is built for speed.
fn resize(
    image: ImageBuffer<Rgba<u8>, Vec<u8>>,
    width: u32,
    height: u32,
) -> ImageBuffer<Rgba<u8>, Vec<u8>> {
    image::DynamicImage::ImageRgba8(image)
        .resize_exact(width, height, image::imageops::FilterType::Lanczos3)
        .into_rgba8()
}

fn encode_jpeg(image: &ImageBuffer<Rgba<u8>, Vec<u8>>, quality: u8) -> Result<Vec<u8>> {
    crate::image_decode::encode_jpeg_rgba(image.as_raw(), image.width(), image.height(), quality)
}

/// The original encoded bytes are forwarded unchanged only when they are a
/// format the endpoint accepts and stay inside the same dimension and size
/// envelope the re-encoding path guarantees. Anything else is re-encoded.
fn zero_copy_mime_type(bytes: &[u8], width: u32, height: u32) -> Option<&'static str> {
    if bytes.len() > ZERO_COPY_MAX_BYTES || width.max(height) > MAX_DIMENSION {
        return None;
    }
    sniff_mime_type(bytes)
}

fn sniff_mime_type(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        Some("image/jpeg")
    } else if bytes.starts_with(&[0x89, 0x50, 0x4e, 0x47]) {
        Some("image/png")
    } else if bytes.len() >= 12
        && bytes.starts_with(&[0x52, 0x49, 0x46, 0x46])
        && bytes[8..12] == [0x57, 0x45, 0x42, 0x50]
    {
        Some("image/webp")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groq_limits_match_mobile_parity_fixture() {
        let fixture: serde_json::Value = serde_json::from_str(include_str!(
            "../../../parity-fixtures/preset-system/vision-payload.json"
        ))
        .unwrap();
        let groq = &fixture["groq"];
        assert_eq!(groq["safe_request_bytes"], GROQ_SAFE_REQUEST_BYTES);
        assert_eq!(groq["json_reserve_bytes"], GROQ_JSON_RESERVE_BYTES);
        assert_eq!(groq["maximum_encoded_image_bytes"], GROQ_MAX_IMAGE_BYTES);
        assert_eq!(groq["minimum_encoded_image_bytes"], GROQ_MIN_IMAGE_BYTES);
        assert_eq!(
            groq["jpeg_qualities"],
            serde_json::json!(GROQ_JPEG_QUALITIES)
        );
        assert_eq!(
            groq["resize_dimensions"],
            serde_json::json!(GROQ_RESIZE_DIMENSIONS)
        );
    }

    #[test]
    fn groq_keeps_small_png_and_real_mime() {
        let image = ImageBuffer::from_pixel(64, 64, Rgba([20, 40, 60, 255]));
        let result =
            prepare_image_payload("groq", "future-vision-model", image, None, 100).unwrap();
        assert_eq!(result.mime_type, "image/png");
        assert!(result.image_data.len() <= groq_image_byte_budget(100).unwrap());
    }

    #[test]
    fn groq_compresses_noisy_image_below_prompt_aware_budget() {
        let mut state = 0x1234_5678_u32;
        let image = ImageBuffer::from_fn(1200, 1200, |_, _| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            Rgba([state as u8, (state >> 8) as u8, (state >> 16) as u8, 255])
        });
        let prompt_bytes = 32_000;
        let result =
            prepare_image_payload("groq", "future-vision-model", image, None, prompt_bytes)
                .unwrap();
        assert_eq!(result.mime_type, "image/jpeg");
        assert!(result.image_data.len() <= groq_image_byte_budget(prompt_bytes).unwrap());
    }

    fn google_payload(original: Vec<u8>, width: u32, height: u32) -> PreparedImage {
        let image = ImageBuffer::from_pixel(width, height, Rgba([20, 40, 60, 255]));
        prepare_image_payload(
            "google",
            "future-vision-model",
            image,
            Some(original.into()),
            100,
        )
        .unwrap()
    }

    #[test]
    fn google_zero_copy_forwards_supported_small_originals() {
        let mut jpeg = vec![0xff, 0xd8, 0xff, 0xe0];
        jpeg.extend_from_slice(&[0; 32]);
        let result = google_payload(jpeg.clone(), 64, 64);
        assert_eq!(result.mime_type, "image/jpeg");
        assert_eq!(*result.image_data, *jpeg);
        assert!(result.original_bytes.is_none());
    }

    #[test]
    fn google_reencodes_unsupported_or_oversized_originals() {
        let bmp = vec![b'B', b'M', 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        let result = google_payload(bmp.clone(), 64, 64);
        assert_eq!(result.mime_type, "image/png");
        assert_ne!(*result.image_data, *bmp);
        assert!(result.image_data.starts_with(&[0x89, 0x50, 0x4e, 0x47]));

        let mut huge_png = vec![0x89, 0x50, 0x4e, 0x47];
        huge_png.resize(ZERO_COPY_MAX_BYTES + 1, 0);
        let result = google_payload(huge_png, 64, 64);
        assert!(result.image_data.len() < ZERO_COPY_MAX_BYTES);

        let small_png = vec![0x89, 0x50, 0x4e, 0x47, 0, 0, 0, 0];
        let result = google_payload(small_png.clone(), MAX_DIMENSION + 1, 8);
        assert_ne!(*result.image_data, *small_png);
        assert!(result.width <= MAX_DIMENSION);
    }

    #[test]
    fn captures_are_sent_as_they_are_but_other_files_lose_their_metadata() {
        let image = ImageBuffer::from_pixel(64, 64, Rgba([20, 40, 60, 255]));
        let capture = crate::image_decode::encode_png(&image).unwrap();
        let mut noted = capture.clone();
        noted.splice(33..33, *b"\0\0\0\x03tEXta\0bcrc!");
        for provider in ["groq", "nvidia", "openrouter", "ollama"] {
            for (original, kept) in [(&capture, true), (&noted, false)] {
                let source: Arc<[u8]> = original.as_slice().into();
                let sent = prepare_image_payload(
                    provider,
                    "future-vision-model",
                    image.clone(),
                    Some(source.clone()),
                    100,
                )
                .unwrap();
                assert_eq!(Arc::ptr_eq(&sent.image_data, &source), kept, "{provider}");
                assert_eq!(*sent.image_data, *capture);
            }
        }
    }

    #[test]
    fn groq_rejects_prompt_that_leaves_no_image_budget() {
        let result = groq_image_byte_budget(GROQ_SAFE_REQUEST_BYTES);
        assert!(result.is_err());
    }

    #[test]
    fn dimension_contract_preserves_fast_endpoint_compatibility() {
        let fixture: serde_json::Value = serde_json::from_str(include_str!(
            "../../../parity-fixtures/preset-system/vision-payload.json"
        ))
        .unwrap();
        for case in fixture["dimension_cases"].as_array().unwrap() {
            let result = compatible_dimensions(
                case["width"].as_u64().unwrap() as u32,
                case["height"].as_u64().unwrap() as u32,
                case["minimum"].as_u64().map(|n| n as u32),
            );
            if case["output"].is_null() {
                assert!(result.is_err());
            } else {
                let size = result.unwrap();
                assert_eq!(serde_json::json!([size.0, size.1]), case["output"]);
            }
        }
    }
}
