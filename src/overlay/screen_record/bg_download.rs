// --- SCREEN RECORD BACKGROUND DOWNLOAD ---
// Downloadable background image support with per-item progress tracking.

#[cfg(feature = "recorder-worker")]
use base64::Engine;
#[cfg(feature = "recorder-worker")]
use sha2::{Digest as _, Sha256};
use std::collections::HashMap;
#[cfg(feature = "recorder-worker")]
use std::collections::HashSet;
#[cfg(not(feature = "recorder-worker"))]
use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::thread;

mod fetch;
mod integrity;
mod resolver;
mod security;
mod storage;

use fetch::download_background;
pub(crate) use security::validate_background_id;
use security::validate_download_request;
#[cfg(feature = "recorder-worker")]
use security::{MAX_BACKGROUND_BYTES, validate_image_bytes};
use storage::{backgrounds_dir, delete_existing_files, is_valid_image_file};

pub static BG_DOWNLOAD_STATUS: LazyLock<Mutex<HashMap<String, BgDownloadStatus>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

#[derive(Clone, serde::Serialize)]
pub enum BgDownloadStatus {
    Idle,
    Downloading { progress: f32 },
    Done,
    Error(String),
}

#[derive(Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadableBackground {
    pub id: String,
    pub download_url: String,
    /// SHA-256 (lowercase hex) of the exact downloaded bytes.
    pub sha256: String,
    /// Byte length of the exact downloaded bytes.
    pub bytes: u64,
}

#[derive(Clone, Copy, PartialEq)]
#[cfg(not(feature = "recorder-worker"))]
pub struct DownloadableBackgroundSummary {
    pub downloaded_count: usize,
    pub total_count: usize,
    pub downloading_count: usize,
    pub downloaded_bytes: u64,
}

#[cfg(feature = "recorder-worker")]
const DOWNLOADABLE_BACKGROUNDS_MANIFEST: &str =
    include_str!("../../../screen-record/src/config/downloadable-backgrounds.json");

pub fn downloadable_backgrounds() -> &'static [DownloadableBackground] {
    static CACHE: OnceLock<Vec<DownloadableBackground>> = OnceLock::new();
    CACHE
        .get_or_init(|| {
            #[cfg(not(feature = "recorder-worker"))]
            let raw = crate::compressed_assets::text(
                crate::compressed_assets::TextAsset::DownloadableBackgroundsManifest,
            );
            #[cfg(feature = "recorder-worker")]
            let raw = DOWNLOADABLE_BACKGROUNDS_MANIFEST;
            serde_json::from_str::<Vec<DownloadableBackground>>(raw)
                .unwrap_or_else(|err| {
                    eprintln!(
                        "[screen_record::bg_download] Failed to parse downloadable background manifest: {}",
                        err
                    );
                    Vec::new()
                })
        })
        .as_slice()
}

pub(crate) fn validate_catalog_background_id(id: &str) -> Result<(), String> {
    validate_background_id(id)?;
    if downloadable_backgrounds()
        .iter()
        .any(|entry| entry.id == id)
    {
        Ok(())
    } else {
        Err("Unknown downloadable background".to_string())
    }
}

#[cfg(not(feature = "recorder-worker"))]
pub fn downloadable_background_summary() -> DownloadableBackgroundSummary {
    let mut downloaded_count = 0usize;
    let mut downloading_count = 0usize;
    let mut downloaded_bytes = 0u64;
    let backgrounds = downloadable_backgrounds();

    for bg in backgrounds {
        if let Some(path) = downloaded_background_file(&bg.id) {
            downloaded_count += 1;
            if let Ok(meta) = std::fs::metadata(path) {
                downloaded_bytes += meta.len();
            }
        }
        if matches!(
            get_download_status(&bg.id),
            BgDownloadStatus::Downloading { .. }
        ) {
            downloading_count += 1;
        }
    }

    DownloadableBackgroundSummary {
        downloaded_count,
        total_count: backgrounds.len(),
        downloading_count,
        downloaded_bytes,
    }
}

#[cfg(not(feature = "recorder-worker"))]
fn downloaded_background_file(id: &str) -> Option<PathBuf> {
    let dir = backgrounds_dir();
    for ext in &["png", "jpg", "jpeg", "webp"] {
        let path = dir.join(format!("{id}.{ext}"));
        if path.exists() {
            return Some(path);
        }
    }
    None
}

#[cfg(not(feature = "recorder-worker"))]
pub fn start_download_all_missing() -> usize {
    let mut started = 0usize;
    for bg in downloadable_backgrounds() {
        if download_info(&bg.id).is_none()
            && start_download(bg.id.clone(), bg.download_url.clone()).is_ok()
        {
            started += 1;
        }
    }
    started
}

#[cfg(not(feature = "recorder-worker"))]
pub fn delete_all_downloaded() -> Result<usize, String> {
    let mut deleted = 0usize;
    for bg in downloadable_backgrounds() {
        if download_info(&bg.id).is_some() {
            delete_downloaded(&bg.id)?;
            deleted += 1;
        }
    }
    Ok(deleted)
}

pub fn get_download_status(id: &str) -> BgDownloadStatus {
    BG_DOWNLOAD_STATUS
        .lock()
        .unwrap()
        .get(id)
        .cloned()
        .unwrap_or(BgDownloadStatus::Idle)
}

fn set_download_status(id: &str, status: BgDownloadStatus) {
    BG_DOWNLOAD_STATUS
        .lock()
        .unwrap()
        .insert(id.to_string(), status);
}

pub fn download_info(id: &str) -> Option<(String, u64)> {
    validate_catalog_background_id(id).ok()?;
    let dir = backgrounds_dir();
    for ext in &["png", "jpg", "jpeg", "webp"] {
        let path = dir.join(format!("{id}.{ext}"));
        if path.exists() {
            if !is_valid_image_file(&path, ext) {
                continue;
            }
            let version = std::fs::metadata(&path)
                .ok()
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as u64)
                .unwrap_or(0);
            return Some((ext.to_string(), version));
        }
    }
    None
}

/// Delete a downloaded background file.
pub fn delete_downloaded(id: &str) -> Result<(), String> {
    validate_catalog_background_id(id)?;
    delete_existing_files(id)?;
    BG_DOWNLOAD_STATUS.lock().unwrap().remove(id);
    Ok(())
}

/// Read a downloaded background as a base64 data URL.
#[cfg(feature = "recorder-worker")]
pub fn read_as_data_url(id: &str) -> Result<String, String> {
    validate_catalog_background_id(id)?;
    let dir = backgrounds_dir();
    for ext in &["png", "jpg", "jpeg", "webp"] {
        let path = dir.join(format!("{id}.{ext}"));
        if is_valid_image_file(&path, ext) {
            let data = std::fs::read(&path).map_err(|e| e.to_string())?;
            let mime = match *ext {
                "jpg" | "jpeg" => "image/jpeg",
                "webp" => "image/webp",
                _ => "image/png",
            };
            let b64 = base64::engine::general_purpose::STANDARD.encode(&data);
            return Ok(format!("data:{mime};base64,{b64}"));
        }
    }
    Err(format!("Background '{id}' not found"))
}

/// Persist an uploaded custom background data URL to local app data and return
/// a lightweight protocol URL the frontend can store in project state.
#[cfg(feature = "recorder-worker")]
pub fn save_uploaded_data_url(data_url: &str) -> Result<String, String> {
    let max_encoded_len = (MAX_BACKGROUND_BYTES as usize / 3 + 1) * 4;
    if data_url.len() > max_encoded_len + 128 {
        return Err("Uploaded background exceeds the 64 MiB limit".to_string());
    }
    let rest = data_url
        .strip_prefix("data:")
        .ok_or_else(|| "Uploaded background must be a data URL".to_string())?;
    let (meta, data) = rest
        .split_once(',')
        .ok_or_else(|| "Invalid uploaded background data URL".to_string())?;
    let normalized_meta = meta.to_ascii_lowercase();
    let (mime, ext) = match normalized_meta.as_str() {
        "image/jpeg;base64" => ("image/jpeg", "jpg"),
        "image/jpg;base64" => ("image/jpg", "jpg"),
        "image/webp;base64" => ("image/webp", "webp"),
        "image/png;base64" => ("image/png", "png"),
        _ => return Err("Uploaded background must be a base64 PNG, JPEG, or WebP".to_string()),
    };
    let raw = base64::engine::general_purpose::STANDARD
        .decode(data)
        .map_err(|e| format!("Failed to decode uploaded background base64: {e}"))?;
    validate_image_bytes(&raw)?;

    let dir = backgrounds_dir();
    if !dir.exists() {
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("Failed to create backgrounds dir: {e}"))?;
    }

    let mut hasher = Sha256::new();
    hasher.update(mime.as_bytes());
    hasher.update(&raw);
    let file_name = format!("upload-{}.{ext}", crate::crypto::hex_lower(hasher.finalize()));
    let file_path = dir.join(&file_name);

    // A partial write is removed, so a retry never meets a damaged file
    // under this content-derived name.
    match fetch::create_owned(&file_path, &raw) {
        Ok(written) => {
            written.keep();
        }
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            let metadata = std::fs::symlink_metadata(&file_path)
                .map_err(|e| format!("Failed to inspect existing uploaded background: {e}"))?;
            if !metadata.file_type().is_file()
                || metadata.file_type().is_symlink()
                || metadata.len() != raw.len() as u64
            {
                return Err(
                    "Existing uploaded background does not match its content id".to_string()
                );
            }
            let matches_content = std::fs::read(&file_path)
                .map(|existing| existing == raw)
                .unwrap_or(false);
            if !matches_content {
                return Err(
                    "Existing uploaded background does not match its content id".to_string()
                );
            }
        }
        Err(error) => return Err(format!("Failed to write uploaded background: {error}")),
    }

    let version = std::fs::metadata(&file_path)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);

    Ok(format!("/bg-downloaded/{file_name}?v={version}"))
}

#[cfg(feature = "recorder-worker")]
pub fn reconcile_uploaded_files(retained_urls: &[String]) -> Result<usize, String> {
    if retained_urls.len() > 4_096
        || retained_urls
            .iter()
            .any(|url| url.len() > 32 * 1024 || url.contains('\0'))
    {
        return Err("Retained background list exceeds the supported limit".to_string());
    }
    let retained = retained_urls
        .iter()
        .filter_map(|url| url.split("/bg-downloaded/").nth(1))
        .filter_map(|tail| tail.split(['?', '#']).next())
        .filter(|name| is_uploaded_file_name(name))
        .map(str::to_string)
        .collect::<HashSet<_>>();
    let dir = backgrounds_dir();
    let entries = match std::fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(error) => return Err(format!("Failed to inspect uploaded backgrounds: {error}")),
    };
    let mut removed = 0;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        if retained.contains(name) || !is_uploaded_file_name(name) {
            continue;
        }
        let path = entry.path();
        let Ok(metadata) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        let old_enough = metadata
            .modified()
            .ok()
            .and_then(|modified| modified.elapsed().ok())
            .is_some_and(|age| age >= std::time::Duration::from_secs(60));
        if metadata.file_type().is_file()
            && !metadata.file_type().is_symlink()
            && old_enough
            && std::fs::remove_file(path).is_ok()
        {
            removed += 1;
        }
    }
    Ok(removed)
}

#[cfg(feature = "recorder-worker")]
fn is_uploaded_file_name(name: &str) -> bool {
    let Some((stem, extension)) = name.rsplit_once('.') else {
        return false;
    };
    let Some(hash) = stem.strip_prefix("upload-") else {
        return false;
    };
    matches!(hash.len(), 16 | 64)
        && hash.bytes().all(|value| value.is_ascii_hexdigit())
        && matches!(extension, "jpg" | "png" | "webp")
}

#[cfg(all(test, feature = "recorder-worker"))]
mod uploaded_file_tests {
    use super::is_uploaded_file_name;

    #[test]
    fn cleanup_accepts_only_content_addressed_upload_names() {
        assert!(is_uploaded_file_name("upload-0123456789abcdef.png"));
        assert!(is_uploaded_file_name(
            "upload-0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef.webp"
        ));
        for unsafe_name in [
            "../upload-0123456789abcdef.png",
            "upload-0123456789abcde.png",
            "upload-0123456789abcdef.svg",
            "upload-0123456789abcdef.png.bak",
            "custom.png",
        ] {
            assert!(!is_uploaded_file_name(unsafe_name));
        }
    }
}

/// Start downloading an embedded-catalog background in a background thread.
pub fn start_download(id: String, url: String) -> Result<(), String> {
    validate_download_request(&id, &url)?;
    {
        let mut statuses = BG_DOWNLOAD_STATUS.lock().unwrap();
        if matches!(
            statuses.get(&id),
            Some(BgDownloadStatus::Downloading { .. })
        ) {
            return Ok(());
        }
        let cancelled = Arc::new(AtomicBool::new(false));
        let activity = crate::install_activity::register(cancelled.clone())
            .map_err(|error| error.to_string())?;
        statuses.insert(id.clone(), BgDownloadStatus::Downloading { progress: 0.0 });
        thread::spawn(move || {
            let _activity = activity;
            match download_background(&id, &url, &cancelled) {
                Ok(()) => set_download_status(&id, BgDownloadStatus::Done),
                Err(_) if cancelled.load(Ordering::Acquire) => {
                    BG_DOWNLOAD_STATUS.lock().unwrap().remove(&id);
                }
                Err(error) => {
                    crate::log_info!("[Backgrounds] download {id} failed: {error}");
                    set_download_status(&id, BgDownloadStatus::Error(failure_code(error)));
                }
            }
        });
    }
    Ok(())
}

/// The cause code the recorder frontend words (`offline`, `disk_full`,
/// `download_damaged`, ...); an unclassified failure keeps its message for
/// the frontend log and is shown without a cause.
fn failure_code(error: String) -> String {
    use crate::user_failure::{FailureKind, kind_of_text};
    match kind_of_text(&error.to_ascii_lowercase()) {
        kind @ (FailureKind::DiskFull
        | FailureKind::FileAccessDenied
        | FailureKind::DownloadDamaged
        | FailureKind::Offline) => kind.code().to_string(),
        FailureKind::Timeout | FailureKind::ProviderOutage => {
            FailureKind::Offline.code().to_string()
        }
        _ => error,
    }
}
