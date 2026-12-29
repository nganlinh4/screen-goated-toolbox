//! One self-contained, atomically replaced gzip. A previous contract is for
//! offline verification only. Only the app-selected URL may be requested.
use super::*;
use crate::component_registry::recovery::delete_regular;
use crate::overlay::storage_files::{guard_ancestors, open_entry};
use anyhow::Context;
use std::io;

const SLOT: &str = "index-v1.cache";
pub(super) const MAX_MANIFEST: usize = 16 * 1024;

pub(super) fn load(
    root: &Path,
    manifest: &str,
    fetch: impl FnOnce(&Delivery) -> Result<Vec<u8>, String>,
) -> Result<Vec<ChunkEntry>, String> {
    let selected = parse_delivery(manifest)?;
    if let Ok(entries) = read_slot(root, Some(&selected)) {
        return Ok(entries);
    }
    let legacy = root.join(&selected.asset);
    let try_selected = |bytes: Vec<u8>| {
        let entries = verify_and_parse(&selected, &bytes)?;
        // Cache writes are optional. Low disk space must not discard an
        // already verified answer or trigger another network request.
        if publish(root, manifest, bytes).is_ok() {
            retire_legacy(root, &selected);
        }
        Ok(entries)
    };
    if let Ok(bytes) = read_limited(&legacy, selected.size_bytes)
        && let Ok(entries) = try_selected(bytes)
    {
        return Ok(entries);
    }
    fetch(&selected)
        .and_then(try_selected)
        .or_else(|download_error| {
            read_slot(root, None)
                .or_else(|_| last_good(root))
                .map_err(|cache_error| {
                    format!(
                        "Failed to fetch help data: {download_error}; cached copy: {cache_error}"
                    )
                })
        })
}

fn open_file(path: &Path) -> io::Result<fs::File> {
    let _parents = guard_ancestors(path.parent().ok_or(io::ErrorKind::InvalidInput)?)?
        .ok_or(io::ErrorKind::NotFound)?;
    let entry = open_entry(path, false)?;
    if !entry.metadata()?.is_file() {
        return Err(io::ErrorKind::InvalidData.into());
    }
    fs::File::open(path)
}

fn read_limited(path: &Path, limit: u64) -> io::Result<Vec<u8>> {
    let file = open_file(path)?;
    let size = file.metadata()?.len();
    if size == 0 || size > limit {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut bytes = Vec::with_capacity(size as usize + 1);
    file.take(size + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 != size {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(bytes)
}

fn read_slot(root: &Path, expected: Option<&Delivery>) -> anyhow::Result<Vec<ChunkEntry>> {
    let mut file = open_file(&root.join(SLOT))?;
    let mut size = [0; 4];
    file.read_exact(&mut size)?;
    let len = u32::from_be_bytes(size) as usize;
    anyhow::ensure!((1..=MAX_MANIFEST).contains(&len));
    let mut header = vec![0; len];
    file.read_exact(&mut header)?;
    let contract = parse_delivery(std::str::from_utf8(&header)?).map_err(anyhow::Error::msg)?;
    anyhow::ensure!(expected.is_none_or(|selected| *selected == contract));
    anyhow::ensure!(file.metadata()?.len() == 4 + len as u64 + contract.size_bytes);
    let mut bytes = Vec::with_capacity(contract.size_bytes as usize + 1);
    file.take(contract.size_bytes + 1).read_to_end(&mut bytes)?;
    verify_and_parse(&contract, &bytes).map_err(anyhow::Error::msg)
}

fn publish(root: &Path, manifest: &str, mut bytes: Vec<u8>) -> anyhow::Result<()> {
    anyhow::ensure!((1..=MAX_MANIFEST).contains(&manifest.len()));
    let _parent = guard_ancestors(root.parent().context("Missing help cache parent")?)?
        .context("Help cache parent unavailable")?;
    match fs::create_dir(root) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
        Err(error) => return Err(error.into()),
    }
    let _dir = open_entry(root, false)?;
    // Prefix the download buffer in place instead of copying another archive.
    let prefix = 4 + manifest.len();
    let size = bytes.len();
    bytes.resize(prefix + size, 0);
    bytes.copy_within(..size, prefix);
    bytes[..4].copy_from_slice(&(manifest.len() as u32).to_be_bytes());
    bytes[4..prefix].copy_from_slice(manifest.as_bytes());
    atomic_write(&root.join(SLOT), &bytes).map_err(anyhow::Error::msg)
}

fn retire_legacy(root: &Path, selected: &Delivery) {
    let _ = delete_regular(
        &root.join(&selected.asset),
        Some((selected.size_bytes, &selected.sha256)),
    );
    let marker = root.join("last-good.sha256");
    if read_limited(&marker, 64).is_ok_and(|bytes| bytes == selected.expanded_sha256.as_bytes())
        && matches!(
            delete_regular(
                &root.join("last-good.json"),
                Some((selected.expanded_size_bytes, &selected.expanded_sha256))
            ),
            Ok(true)
        )
    {
        let _ = delete_regular(
            &marker,
            Some((64, &digest(selected.expanded_sha256.as_bytes()))),
        );
    }
}

fn last_good(root: &Path) -> anyhow::Result<Vec<ChunkEntry>> {
    let expected = read_limited(&root.join("last-good.sha256"), 64)?;
    let expected = std::str::from_utf8(&expected)?;
    anyhow::ensure!(valid_sha(expected), "Invalid cached help identity");
    let bytes = read_limited(&root.join("last-good.json"), SOURCE_EXPANDED_BYTES)?;
    anyhow::ensure!(digest(&bytes) == expected, "Invalid cached help data");
    if bytes.starts_with(b"{\"schemaVersion\":2,") {
        parse_source_index(&bytes, None)
    } else {
        parse_index(&bytes, None)
    }
    .map_err(anyhow::Error::msg)
}

#[cfg(test)]
mod tests;
