// Disk cache for pre-rendered animated cursor frames.
//
// Computed once from SVG freeze-frame capture, saved to
// the active recorder state root's cursor-anim-cache/ directory.
// Subsequent loads skip all SVG rendering and read straight from disk.
//
// File format per slot: simple length-prefixed frames with a header.
// Export frames are PNG (decoded to RGBA for the persistent ANIMATED_CURSORS store).
// Preview frames are frozen SVG text (returned as raw bytes for JS to reconstruct).

use std::fs;
use std::path::PathBuf;
use super::config::AnimatedCursorSlotData;
use super::staging;
use crate::overlay::screen_record::cursor_cache::{
    self, FORMAT_VERSION, MAGIC, MAX_CACHE_FILE_BYTES, MAX_FRAME_BYTES, MAX_FRAMES,
};
const TILE: u32 = 512;

fn cache_dir() -> Option<PathBuf> {
    super::super::runtime_paths::optional_local_data_dir()
        .map(|base| base.join("cursor-anim-cache"))
}

fn cache_path(slot_id: u32, svg_hash: &str) -> Option<PathBuf> {
    if slot_id >= super::super::embedded_assets::CURSOR_ATLAS_SLOT_COUNT
        || !cursor_cache::valid_hash(svg_hash)
    {
        return None;
    }
    cache_dir().map(|dir| dir.join(format!("slot_{slot_id}_{svg_hash}.bin")))
}

/// Try to load cached animation data for a slot.
/// On success, populates the persistent ANIMATED_CURSORS store with export
/// frames and returns the preview PNG bytes for JS to reconstruct canvases.
pub fn load_cache(slot_id: u32, svg_hash: &str) -> Option<CacheLoadResult> {
    let path = cache_path(slot_id, svg_hash)?;
    let _guards = crate::overlay::storage_files::guard_ancestors(path.parent()?).ok()??;
    let metadata = fs::symlink_metadata(&path).ok()?;
    if !metadata.is_file() || metadata.len() > MAX_CACHE_FILE_BYTES {
        return None;
    }
    let data = fs::read(&path).ok()?;
    let result = parse_cache_file(&data, slot_id)?;

    // Populate the persistent export store immediately.
    staging::set_animated_cursor_slot(AnimatedCursorSlotData {
        slot_id,
        loop_duration: result.loop_duration,
        frames: result.export_rgba_frames,
    })
    .ok()?;

    Some(CacheLoadResult {
        loop_duration: result.loop_duration,
        natural_width: result.natural_width,
        natural_height: result.natural_height,
        preview_pngs: result.preview_pngs,
    })
}

pub struct CacheLoadResult {
    pub loop_duration: f64,
    pub natural_width: u32,
    pub natural_height: u32,
    /// Frozen SVG preview frames, or PNG frames from an earlier cache.
    pub preview_pngs: Vec<Vec<u8>>,
}

struct ParsedCache {
    loop_duration: f64,
    natural_width: u32,
    natural_height: u32,
    export_rgba_frames: Vec<Vec<u8>>,
    preview_pngs: Vec<Vec<u8>>,
}

fn parse_cache_file(data: &[u8], expected_slot: u32) -> Option<ParsedCache> {
    let mut export = Vec::new();
    let mut previews = Vec::new();
    let (loop_duration, natural_width, natural_height) = cursor_cache::inspect(
        &mut std::io::Cursor::new(data), data.len() as u64, expected_slot,
        |is_export, range| if is_export { export.push(range) } else { previews.push(range) }
    ).ok()??;
    let expected_rgba = (TILE * TILE * 4) as usize;
    let mut export_rgba_frames = Vec::with_capacity(export.len());
    for range in export {
        let png_data = &data[range];
        let img = image::load_from_memory(png_data).ok()?;
        let rgba = if img.width() == TILE && img.height() == TILE {
            img.into_rgba8().into_raw()
        } else {
            image::imageops::resize(
                &img.into_rgba8(),
                TILE,
                TILE,
                image::imageops::FilterType::Triangle,
            )
            .into_raw()
        };
        if rgba.len() != expected_rgba {
            return None;
        }
        export_rgba_frames.push(rgba);
    }

    let preview_pngs = previews.into_iter().map(|range| data[range].to_vec()).collect();

    Some(ParsedCache {
        loop_duration,
        natural_width,
        natural_height,
        export_rgba_frames,
        preview_pngs,
    })
}

/// Save animation data to disk cache. Also populates the persistent export store.
pub fn save_cache(
    slot_id: u32,
    svg_hash: &str,
    loop_duration: f64,
    natural_width: u32,
    natural_height: u32,
    export_png_bytes: &[Vec<u8>],
    preview_png_bytes: &[Vec<u8>],
) -> Result<(), String> {
    let path = cache_path(slot_id, svg_hash).ok_or("invalid cursor animation cache key")?;
    if !loop_duration.is_finite()
        || loop_duration <= 0.0
        || natural_width == 0
        || natural_height == 0
        || natural_width > 16_384
        || natural_height > 16_384
        || export_png_bytes.is_empty()
        || export_png_bytes.len() > MAX_FRAMES
        || export_png_bytes.len() != preview_png_bytes.len()
        || export_png_bytes
            .iter()
            .chain(preview_png_bytes)
            .any(|frame| frame.is_empty() || frame.len() > MAX_FRAME_BYTES)
    {
        return Err("cursor animation cache data exceeds supported limits".to_string());
    }
    let encoded_bytes = export_png_bytes
        .iter()
        .chain(preview_png_bytes)
        .try_fold(40usize, |total, frame| {
            total.checked_add(4)?.checked_add(frame.len())
        })
        .ok_or("cursor animation cache byte length overflowed")?;
    if encoded_bytes as u64 > MAX_CACHE_FILE_BYTES {
        return Err("cursor animation cache exceeds the 256 MiB limit".to_string());
    }
    let mut buf: Vec<u8> = Vec::with_capacity(encoded_bytes);
    buf.extend_from_slice(MAGIC);
    buf.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
    buf.extend_from_slice(&slot_id.to_le_bytes());
    buf.extend_from_slice(&loop_duration.to_le_bytes());
    buf.extend_from_slice(&natural_width.to_le_bytes());
    buf.extend_from_slice(&natural_height.to_le_bytes());
    buf.extend_from_slice(&(export_png_bytes.len() as u32).to_le_bytes());
    buf.extend_from_slice(&(preview_png_bytes.len() as u32).to_le_bytes());

    for png in export_png_bytes {
        buf.extend_from_slice(&(png.len() as u32).to_le_bytes());
        buf.extend_from_slice(png);
    }
    for png in preview_png_bytes {
        buf.extend_from_slice(&(png.len() as u32).to_le_bytes());
        buf.extend_from_slice(png);
    }

    // Also decode export PNGs to RGBA and populate the persistent store.
    let expected_rgba = (TILE * TILE * 4) as usize;
    let mut rgba_frames = Vec::with_capacity(export_png_bytes.len());
    for (i, png) in export_png_bytes.iter().enumerate() {
        let img = image::load_from_memory(png)
            .map_err(|e| format!("PNG decode export frame {i}: {e}"))?;
        let rgba = if img.width() == TILE && img.height() == TILE {
            img.into_rgba8().into_raw()
        } else {
            image::imageops::resize(
                &img.into_rgba8(),
                TILE,
                TILE,
                image::imageops::FilterType::Triangle,
            )
            .into_raw()
        };
        if rgba.len() != expected_rgba {
            return Err(format!("export frame {i} RGBA size mismatch"));
        }
        rgba_frames.push(rgba);
    }

    staging::set_animated_cursor_slot(AnimatedCursorSlotData {
        slot_id,
        loop_duration,
        frames: rgba_frames,
    })?;

    if let Err(error) = cursor_cache::publish(&path, slot_id, &buf) {
        crate::log_info!("[Recorder] Cursor frame cache skipped: {error}");
    }
    Ok(())
}

#[cfg(test)]
mod security_tests {
    use super::cache_path;

    #[test]
    fn cache_keys_cannot_escape_the_owned_directory() {
        assert!(cache_path(0, "abc123").is_some());
        for hash in ["../outside", r"..\outside", "hash.bin", "UPPER"] {
            assert!(cache_path(0, hash).is_none());
        }
        assert!(cache_path(u32::MAX, "abc123").is_none());
    }
}
