//! Fetches, verifies, normalizes, and publishes one catalog background.
//!
//! Every intermediate file is held in an [`OwnedFile`] until it is published,
//! so a cancellation or failure at any step leaves nothing behind.

use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use std::io::Write as _;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use super::super::owned_file::OwnedFile;
use super::resolver::{detect_download_ext, resolve_image_url};
use super::security::{get_background_response, validate_download_url, validate_image_bytes};
use super::storage::{backgrounds_dir, publish_prepared_background};
use super::{BgDownloadStatus, downloadable_backgrounds, integrity, set_download_status};

static DOWNLOAD_NONCE: AtomicU64 = AtomicU64::new(0);

/// Longest edge kept for a published background; larger images are re-encoded.
const MAX_DIM: u32 = 2560;

pub(super) fn download_background(
    id: &str,
    url: &str,
    cancelled: &AtomicBool,
) -> Result<(), String> {
    ensure_download_not_cancelled(cancelled)?;
    let entry = downloadable_backgrounds()
        .iter()
        .find(|entry| entry.id == id)
        .ok_or_else(|| "Unknown downloadable background".to_string())?;
    let pin = integrity::PinnedAsset {
        sha256: &entry.sha256,
        bytes: entry.bytes,
    };
    integrity::validate_pin(&pin)?;
    let dir = backgrounds_dir();
    std::fs::create_dir_all(&dir)
        .map_err(|error| format!("Failed to create backgrounds directory: {error}"))?;

    let image_url =
        resolve_image_url(url).map_err(|error| format!("URL resolve failed: {error}"))?;
    validate_download_url(&image_url)?;

    let ua = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
              (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36";
    let response = get_background_response(&image_url, ua)?;
    let content_type = response
        .headers()
        .get("Content-Type")
        .and_then(|value| value.to_str().ok())
        .unwrap_or("image/png")
        .to_string();
    let content_disposition = response
        .headers()
        .get("Content-Disposition")
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .to_string();
    let ext = detect_download_ext(&content_type, &content_disposition, &image_url)?;

    let nonce = DOWNLOAD_NONCE.fetch_add(1, Ordering::Relaxed);
    let temp_path = dir.join(format!(
        ".download-{}-{}-{nonce}.part",
        id,
        std::process::id()
    ));
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp_path)
        .map_err(|error| format!("Temporary file create error: {error}"))?;
    let temp = OwnedFile::new(temp_path);
    let transfer = (|| -> Result<(), String> {
        let mut reader = response.into_body().into_reader();
        integrity::copy_pinned(
            &mut reader,
            &mut file,
            &pin,
            || ensure_download_not_cancelled(cancelled),
            |copied| {
                let progress = (copied as f32 / pin.bytes as f32).min(1.0) * 100.0;
                set_download_status(id, BgDownloadStatus::Downloading { progress });
            },
        )?;
        file.sync_all()
            .map_err(|error| format!("Sync downloaded background failed: {error}"))
    })();
    drop(file);
    transfer?;
    prepare_and_publish(id, temp, ext, cancelled)
}

/// Normalizes a verified download and publishes it unless cancelled first.
fn prepare_and_publish(
    id: &str,
    downloaded: OwnedFile,
    ext: &str,
    cancelled: &AtomicBool,
) -> Result<(), String> {
    ensure_download_not_cancelled(cancelled)?;
    let (prepared, prepared_ext) = normalize_downloaded_image_for_export(downloaded, ext)
        .map_err(|error| format!("Normalize error: {error}"))?;
    ensure_download_not_cancelled(cancelled)?;
    publish_prepared_background(id, prepared.path(), &prepared_ext)?;
    // Publishing renamed the file into place; nothing is left to remove.
    prepared.keep();
    Ok(())
}

/// Returns the file to publish: the download itself when it is small enough,
/// otherwise a JPEG re-encode that replaces it.
fn normalize_downloaded_image_for_export(
    downloaded: OwnedFile,
    ext: &str,
) -> Result<(OwnedFile, String), String> {
    let t0 = std::time::Instant::now();
    let bytes = std::fs::read(downloaded.path())
        .map_err(|e| format!("Read downloaded image failed: {e}"))?;
    let (w, h) = validate_image_bytes(&bytes)?;
    let decoded = image::load_from_memory(&bytes)
        .map_err(|e| format!("Decode downloaded image failed: {e}"))?;
    if w <= MAX_DIM && h <= MAX_DIM {
        return Ok((downloaded, ext.to_string()));
    }

    let ratio = (MAX_DIM as f32 / w as f32).min(MAX_DIM as f32 / h as f32);
    let out_w = ((w as f32) * ratio).round().max(1.0) as u32;
    let out_h = ((h as f32) * ratio).round().max(1.0) as u32;
    // Triangle is much faster than Lanczos and visually sufficient for abstract backgrounds.
    let resized = decoded.resize(out_w, out_h, FilterType::Triangle).to_rgb8();

    // Re-encode as JPEG for much faster subsequent decode and smaller disk footprint.
    let mut out = Vec::new();
    JpegEncoder::new_with_quality(&mut out, 92)
        .encode_image(&image::DynamicImage::ImageRgb8(resized))
        .map_err(|e| format!("JPEG encode normalized background failed: {e}"))?;

    let normalized = create_owned(&downloaded.path().with_extension("normalized.part"), &out)
        .map_err(|e| format!("Write normalized background failed: {e}"))?;
    println!(
        "[BgDownload] Normalized {} from {}x{} to {}x{} in {:.2}ms",
        downloaded.path().display(),
        w,
        h,
        out_w,
        out_h,
        t0.elapsed().as_secs_f64() * 1000.0
    );
    // The original download is superseded and removed here.
    drop(downloaded);
    Ok((normalized, "jpg".to_string()))
}

/// Creates `path` with `bytes`, never replacing a file. A file this call
/// created is owned from that moment, so a failed write removes it.
pub(super) fn create_owned(path: &Path, bytes: &[u8]) -> std::io::Result<OwnedFile> {
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?;
    let owned = OwnedFile::new(path);
    let written = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    written.map(|()| owned)
}

fn ensure_download_not_cancelled(cancelled: &AtomicBool) -> Result<(), String> {
    if cancelled.load(Ordering::Acquire) {
        return Err("Background download was cancelled".to_string());
    }
    Ok(())
}

#[cfg(test)]
#[path = "fetch_tests.rs"]
mod tests;
