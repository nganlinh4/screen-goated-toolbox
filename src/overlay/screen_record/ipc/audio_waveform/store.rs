//! Bounded waveform cache decoding and collision-safe publication.
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::Path;

use anyhow::{Context, Result, bail};
use byteorder::{LittleEndian, WriteBytesExt};
use crate::overlay::screen_record::media_cache;
use super::{QuantizedWaveformBin, SourceWaveformEnvelope};
use crate::overlay::screen_record::waveform_cache::{
    self, WAVEFORM_CACHE_MAGIC, WAVEFORM_CACHE_VERSION, MAX_BYTES as MAX_CACHE_BYTES, HEADER_BYTES,
};

/// How the disk cache answered. A corrupt entry (a regular file that fails
/// validation, e.g. truncated by a killed worker) is replaced by the fresh
/// analysis; any other existing entry is never overwritten.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CacheRead {
    Hit,
    Missing,
    Corrupt,
}

pub(super) fn load_or_analyze(
    path: Option<&Path>,
    analyze: impl FnOnce() -> Result<SourceWaveformEnvelope, String>,
) -> Result<(SourceWaveformEnvelope, CacheRead), String> {
    let mut read = CacheRead::Missing;
    if let Some(path) = path {
        match load(path) {
            Ok(Some(envelope)) => return Ok((envelope, CacheRead::Hit)),
            Ok(None) => {}
            Err(_) if fs::symlink_metadata(path).is_ok_and(|meta| meta.is_file()) => {
                read = CacheRead::Corrupt;
            }
            Err(_) => {}
        }
    }
    analyze().map(|envelope| (envelope, read))
}

pub(super) fn load(path: &Path) -> Result<Option<SourceWaveformEnvelope>> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let mut bins = Vec::new();
    let Some(duration) = waveform_cache::decode(&file, |min, max| {
        bins.push(QuantizedWaveformBin { min, max });
    })? else {
        return Ok(None);
    };
    Ok(Some(SourceWaveformEnvelope {
        source_duration_sec: duration,
        bins,
    }))
}

pub(super) fn save(
    path: &Path,
    envelope: &SourceWaveformEnvelope,
    replace_corrupt: bool,
) -> Result<()> {
    let parent = path.parent().context("waveform cache has no parent")?;
    fs::create_dir_all(parent)?;
    let count = u32::try_from(envelope.bins.len())?;
    if u64::from(count) * 4 + HEADER_BYTES > MAX_CACHE_BYTES {
        bail!("waveform cache exceeds size limit");
    }
    let _admission =
        waveform_cache::admit(parent, u64::from(count) * 4 + HEADER_BYTES)?;
    let mut file = media_cache::scratch(path)?;
    {
        let mut writer = BufWriter::new(&mut file);
        writer.write_all(WAVEFORM_CACHE_MAGIC)?;
        writer.write_u32::<LittleEndian>(WAVEFORM_CACHE_VERSION)?;
        writer.write_f64::<LittleEndian>(envelope.source_duration_sec)?;
        writer.write_u32::<LittleEndian>(count)?;
        for bin in &envelope.bins {
            writer.write_i16::<LittleEndian>(bin.min)?;
            writer.write_i16::<LittleEndian>(bin.max)?;
        }
        writer.flush()?;
    }
    file.sync_all()?;
    if replace_corrupt && path.try_exists()? {
        waveform_cache::remove_truncated(path)?;
    }
    media_cache::publish(&file, path)
}

#[cfg(test)]
#[path = "store_tests.rs"]
mod tests;
