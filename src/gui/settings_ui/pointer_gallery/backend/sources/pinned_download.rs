//! Downloads that publish bytes only after they match a catalog pin.

use super::super::catalog::PinnedBytes;
use super::MAX_CURSOR_SOURCE_BYTES;
use std::fs;
use std::io::Seek as _;
use std::path::{Path, PathBuf};

const USER_AGENT: &str = "screen-goated-toolbox-pointer-gallery";

/// Streams `reader` into `output` and reports whether it held exactly the
/// pinned bytes. Growth past the pin stops the copy at once, so a hostile
/// source cannot fill the disk first.
fn matches_pin(
    reader: impl std::io::Read,
    output: &mut dyn std::io::Write,
    pin: PinnedBytes,
) -> Result<bool, String> {
    if pin.size > MAX_CURSOR_SOURCE_BYTES {
        return Err("Cursor source is larger than its pinned size".to_string());
    }
    crate::component_registry::stream_matches(
        reader,
        output,
        pin.size,
        pin.sha256,
        &|| false,
        &|_| {},
    )
    .map_err(|error| format!("Cursor source does not match its pinned size: {error}"))
}

/// Keep the verified file open against replacement throughout extraction.
fn open_pinned_archive(path: &Path, pin: PinnedBytes) -> Result<Option<fs::File>, String> {
    let mut file = crate::component_registry::open_regular(path)
        .map_err(|error| format!("Failed to open {:?}: {error}", path))?;
    if !matches_pin(&mut file, &mut std::io::sink(), pin)? {
        return Ok(None);
    }
    file.rewind().map_err(|error| error.to_string())?;
    Ok(Some(file))
}

/// Prefer either verified file left by a cancelled extraction. Allow one
/// bounded fallback when an older or edited source occupies the original name.
pub(super) fn ensure_pinned_archive(
    url: &str,
    path: &Path,
    pin: PinnedBytes,
) -> Result<(PathBuf, fs::File), String> {
    let mut empty = None;
    for candidate in super::archive_locations(path) {
        match fs::symlink_metadata(&candidate) {
            Ok(meta) => {
                if !meta.is_file() || crate::component_registry::is_reparse_point(&meta) {
                    return Err(format!("Invalid cursor archive path {candidate:?}"));
                }
                if meta.len() == pin.size
                    && let Some(archive) = open_pinned_archive(&candidate, pin)?
                {
                    return Ok((candidate, archive));
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                empty.get_or_insert(candidate);
            }
            Err(error) => return Err(format!("Failed to inspect {candidate:?}: {error}")),
        }
    }
    let destination = empty.ok_or_else(|| {
        format!("Both cursor archives have changed. Move them before retrying {path:?}")
    })?;
    download_pinned(url, &destination, pin)?;
    let file = open_pinned_archive(&destination, pin)?
        .ok_or_else(|| "The downloaded cursor archive changed before extraction".to_string())?;
    Ok((destination, file))
}

/// Streams `url` into a private temporary file and renames it into place only
/// after its size and SHA-256 equal the pin.
pub(super) fn download_pinned(
    url: &str,
    destination: &Path,
    pin: PinnedBytes,
) -> Result<(), String> {
    let response = crate::api::client::UREQ_DOWNLOAD_AGENT
        .get(url)
        .header("User-Agent", USER_AGENT)
        .call()
        .map_err(|error| format!("Failed to download {url}: {error}"))?;
    let declared_bytes = response
        .headers()
        .get("content-length")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<u64>().ok());
    if declared_bytes.is_some_and(|bytes| bytes != pin.size) {
        return Err(format!(
            "Cursor source from {url} does not match its pinned size"
        ));
    }

    super::staging::write_file(destination, |output| {
        if !matches_pin(response.into_body().into_reader(), output, pin)
            .map_err(|error| format!("{url}: {error}"))?
        {
            return Err("Cursor source size or SHA-256 does not match its pin".to_string());
        }
        Ok(())
    })
}

#[cfg(test)]
#[path = "pinned_download_tests.rs"]
mod tests;
