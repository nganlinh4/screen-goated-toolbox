//! Waveform format, bounded admission and explicit cleanup. The host and worker
//! take the same lease. A filename alone is never evidence of cache ownership.
use super::media_cache::{self, Policy};
use anyhow::{Result, ensure};
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;

pub(crate) const WAVEFORM_CACHE_MAGIC: &[u8; 5] = b"SGWF1";
// Version 2 places decoded chunks at their timestamps.
pub(crate) const WAVEFORM_CACHE_VERSION: u32 = 2;
pub(crate) const SOURCE_BINS_PER_SECOND: u32 = 240;
pub(crate) const HEADER_BYTES: u64 = 21;
const MAX_FILES: usize = 512;
pub(crate) const MAX_BYTES: u64 = 64 * 1024 * 1024;
const LOCK: &str = "waveform-admission.lock";

/// The same bounded decoder verifies a cache hit and an eviction candidate.
pub(crate) fn decode(file: &File, mut bin: impl FnMut(i16, i16)) -> Result<Option<f64>> {
    let size = file.metadata()?.len();
    ensure!(
        (HEADER_BYTES..=MAX_BYTES).contains(&size),
        "invalid waveform cache size"
    );
    let mut reader = BufReader::new(file);
    let mut header = [0; HEADER_BYTES as usize];
    reader.read_exact(&mut header)?;
    if &header[..5] != WAVEFORM_CACHE_MAGIC || header[5..9] != WAVEFORM_CACHE_VERSION.to_le_bytes()
    {
        return Ok(None);
    }
    let duration = f64::from_le_bytes(header[9..17].try_into()?);
    let count = u32::from_le_bytes(header[17..21].try_into()?);
    ensure!(
        duration.is_finite() && duration >= 0.0 && HEADER_BYTES + u64::from(count) * 4 == size,
        "invalid waveform cache header"
    );
    let expected = duration * f64::from(SOURCE_BINS_PER_SECOND);
    ensure!(
        (expected - f64::from(count)).abs() <= 1.01,
        "inconsistent waveform cache duration"
    );
    for _ in 0..count {
        let mut bytes = [0; 4];
        reader.read_exact(&mut bytes)?;
        let min = i16::from_le_bytes([bytes[0], bytes[1]]);
        let max = i16::from_le_bytes([bytes[2], bytes[3]]);
        ensure!(min <= max, "invalid waveform cache bin");
        bin(min, max);
    }
    Ok(Some(duration))
}

fn key_name(name: &str) -> bool {
    name.strip_suffix(".bin").is_some_and(|key| {
        key.len() == 64
            && key
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    })
}

const POLICY: Policy = Policy {
    lock: LOCK,
    max_files: MAX_FILES,
    max_bytes: MAX_BYTES,
    key: key_name,
    verify: |file, _| Ok(decode(file, |_, _| {})?.is_some()),
};

#[cfg(any(test, feature = "recorder-worker"))]
pub(crate) fn admit(root: &Path, incoming_bytes: u64) -> Result<media_cache::Lease> {
    ensure!(
        incoming_bytes <= MAX_BYTES,
        "waveform cache capacity reached"
    );
    media_cache::trim(root, &POLICY, Some(incoming_bytes)).map(|(lease, _)| lease)
}

#[cfg(feature = "recorder-worker")]
pub(crate) fn remove_truncated(path: &Path) -> Result<()> {
    use std::io::{Seek, SeekFrom};
    ensure!(
        path.file_name()
            .and_then(|s| s.to_str())
            .is_some_and(key_name),
        "unrecognized waveform key"
    );
    let mut file = media_cache::open_exclusive(path)?;
    let mut header = [0; 9];
    file.read_exact(&mut header)?;
    ensure!(
        &header[..5] == WAVEFORM_CACHE_MAGIC && header[5..] == WAVEFORM_CACHE_VERSION.to_le_bytes(),
        "unrecognized waveform file"
    );
    file.seek(SeekFrom::Start(0))?;
    let Err(error) = decode(&file, |_, _| {}) else {
        anyhow::bail!("waveform file changed");
    };
    ensure!(
        error.downcast_ref::<std::io::Error>().is_none(),
        "waveform read failed"
    );
    crate::overlay::storage_files::mark_for_deletion(&file)?;
    Ok(())
}

#[cfg(not(feature = "recorder-worker"))]
pub(crate) fn candidate(name: &str, bytes: u64) -> bool {
    (POLICY.key)(name)
        && (HEADER_BYTES..=MAX_BYTES).contains(&bytes)
        && (bytes - HEADER_BYTES).is_multiple_of(4)
}

#[cfg(not(feature = "recorder-worker"))]
pub(crate) fn clear(root: &Path) -> Result<media_cache::Cleanup> {
    if !root.try_exists()? {
        return Ok(media_cache::Cleanup::default());
    }
    media_cache::trim(root, &POLICY, None).map(|(_, cleanup)| cleanup)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::TestTempDir;
    use std::fs;
    use std::time::SystemTime;

    fn valid() -> Vec<u8> {
        let mut data = WAVEFORM_CACHE_MAGIC.to_vec();
        data.extend(WAVEFORM_CACHE_VERSION.to_le_bytes());
        data.extend(0_f64.to_le_bytes());
        data.extend(0_u32.to_le_bytes());
        data
    }

    #[test]
    fn capacity_preserves_unowned_entries_and_serializes_admission() {
        let root = TestTempDir::new("waveform-capacity");
        let sentinel = root.join("unowned.bin");
        fs::write(&sentinel, b"keep").unwrap();
        let lease = admit(&root, 1).unwrap();
        assert!(admit(&root, 1).is_err());
        drop(lease);
        for index in 1..MAX_FILES {
            fs::write(root.join(format!("{index:04}.bin")), b"data").unwrap();
        }
        assert!(admit(&root, 1).is_err());
        assert_eq!(fs::read(&sentinel).unwrap(), b"keep");
        assert_eq!(fs::read_dir(&root).unwrap().count(), MAX_FILES);
    }

    #[test]
    fn rotates_only_eligible_files_oldest_first_and_survives_in_use_entries() {
        let root = TestTempDir::new("waveform-rotate");
        let path = |index: u32| root.join(format!("{index:064x}.bin"));
        for i in 0..4 {
            fs::write(path(i), valid()).unwrap();
            File::options()
                .write(true)
                .open(path(i))
                .unwrap()
                .set_modified(
                    SystemTime::now() - std::time::Duration::from_secs(100 - u64::from(i)),
                )
                .unwrap();
        }
        fs::write(path(0), b"wrong format").unwrap();
        let busy = File::open(path(1)).unwrap();
        assert!(admit(&root, MAX_BYTES + 1).is_err());
        drop(admit(&root, MAX_BYTES - 2 * HEADER_BYTES - 12).unwrap());
        assert!(path(0).exists() && path(1).exists() && !path(2).exists() && path(3).exists());
        drop(busy);
        let (_, cleanup) = media_cache::trim(&root, &POLICY, None).unwrap();
        assert!(cleanup.skipped);
        assert_eq!(cleanup.removed_bytes, 2 * HEADER_BYTES);
        assert_eq!(fs::read(path(0)).unwrap(), b"wrong format");
    }
}
