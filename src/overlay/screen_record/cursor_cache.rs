//! Validate the same stored cursor frame layout for playback and reclamation.
//! An eviction pass checks lengths and signatures without decoding RGBA images.
use super::media_cache::{self, Policy};
use anyhow::Result;
use std::io::{Read, Seek, SeekFrom};
use std::ops::Range;
use std::path::Path;

pub(super) const MAGIC: &[u8; 8] = b"SGT_ANIM";
pub(super) const FORMAT_VERSION: u32 = 2;
pub(super) const MAX_FRAMES: usize = 240;
pub(super) const MAX_CACHE_FILE_BYTES: u64 = 256 * 1024 * 1024;
pub(super) const MAX_FRAME_BYTES: usize = 16 * 1024 * 1024;
const PNG: &[u8; 8] = b"\x89PNG\r\n\x1a\n";

pub(super) fn valid_hash(hash: &str) -> bool {
    (1..=16).contains(&hash.len())
        && hash
            .bytes()
            .all(|value| value.is_ascii_lowercase() || value.is_ascii_digit())
}

fn slot(name: &str) -> Option<u32> {
    let (id, hash) = name
        .strip_prefix("slot_")?
        .strip_suffix(".bin")?
        .split_once('_')?;
    let value = id.parse::<u32>().ok()?;
    (id == value.to_string() && valid_hash(hash)).then_some(value)
}

fn slot_from_path(path: &Path) -> Option<u32> {
    slot(path.file_name()?.to_str()?)
}

pub(super) fn inspect(
    reader: &mut (impl Read + Seek),
    bytes: u64,
    expected_slot: u32,
    mut visit: impl FnMut(bool, Range<usize>),
) -> Result<Option<(f64, u32, u32)>> {
    if !(40..=MAX_CACHE_FILE_BYTES).contains(&bytes) {
        return Ok(None);
    }
    let mut header = [0; 40];
    reader.read_exact(&mut header)?;
    let word = |start: usize| u32::from_le_bytes(header[start..start + 4].try_into().unwrap());
    let duration = f64::from_le_bytes(header[16..24].try_into()?);
    let width = word(24);
    let height = word(28);
    let count = word(32);
    if &header[..8] != MAGIC
        || word(8) != FORMAT_VERSION
        || word(12) != expected_slot
        || !duration.is_finite()
        || duration <= 0.0
        || !(1..=16_384).contains(&width)
        || !(1..=16_384).contains(&height)
        || count != word(36)
        || !(1..=MAX_FRAMES).contains(&(count as usize))
    {
        return Ok(None);
    }
    let mut pos = header.len();
    for i in 0..2 * count {
        let mut length = [0; 4];
        reader.read_exact(&mut length)?;
        let length = u32::from_le_bytes(length) as usize;
        pos += 4;
        if !(8..=MAX_FRAME_BYTES).contains(&length) || pos + length > bytes as usize {
            return Ok(None);
        }
        let mut prefix = [0; 8];
        reader.read_exact(&mut prefix)?;
        // Export frames are PNGs. Preview frames are frozen SVGs or legacy PNGs.
        if &prefix != PNG && (i < count || !prefix.contains(&b'<')) {
            return Ok(None);
        }
        visit(i < count, pos..pos + length);
        pos += length;
        reader.seek(SeekFrom::Start(pos as u64))?;
    }
    Ok((pos == bytes as usize).then_some((duration, width, height)))
}

const POLICY: Policy = Policy {
    lock: "cursor-admission.lock",
    max_files: 64,
    max_bytes: 256 * 1024 * 1024,
    key: |name| slot(name).is_some(),
    verify: |mut file, path| {
        let Some(slot) = slot_from_path(path) else {
            return Ok(false);
        };
        let len = file.metadata()?.len();
        Ok(inspect(&mut file, len, slot, |_, _| {})?.is_some())
    },
};

#[cfg(feature = "recorder-worker")]
pub(super) fn publish(path: &Path, slot_id: u32, data: &[u8]) -> Result<()> {
    use anyhow::{Context, ensure};
    use std::io::{Cursor, Write};
    ensure!(
        slot_from_path(path) == Some(slot_id)
            && inspect(
                &mut Cursor::new(data),
                data.len() as u64,
                slot_id,
                |_, _| {}
            )?
            .is_some(),
        "invalid cursor cache entry"
    );
    let dir = path.parent().context("cursor cache has no directory")?;
    std::fs::create_dir_all(dir)?;
    let lease = media_cache::reserve(dir, POLICY.lock)?;
    let mut file = media_cache::scratch(path)?;
    file.write_all(data)?;
    file.sync_all()?;
    media_cache::publish(&file, path)?;
    // Only a successful new version makes the old slot eligible for retirement.
    if let Err(error) = media_cache::prune_after_publish(dir, &POLICY, path, &lease, |other| {
        slot_from_path(other) == Some(slot_id)
    }) {
        crate::overlay::storage_files::mark_for_deletion(&file)?;
        return Err(error);
    }
    Ok(())
}

#[cfg(not(feature = "recorder-worker"))]
pub(crate) fn candidate(name: &str, bytes: u64) -> bool {
    (POLICY.key)(name) && (40..=MAX_CACHE_FILE_BYTES).contains(&bytes)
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
    use std::fs;

    fn encoded() -> Vec<u8> {
        let mut data = MAGIC.to_vec();
        data.extend(FORMAT_VERSION.to_le_bytes());
        data.extend(1_u32.to_le_bytes());
        data.extend(1_f64.to_le_bytes());
        for n in [44_u32, 43, 1, 1, 8] {
            data.extend(n.to_le_bytes());
        }
        data.extend(PNG);
        data.extend(11_u32.to_le_bytes());
        data.extend(b"<svg></svg>");
        data
    }

    #[test]
    fn ignores_bad_frame_lengths_wrong_slots_and_similar_names() {
        let temp = crate::paths::TestTempDir::new("cursor-clear");
        let data = encoded();
        fs::write(temp.join("slot_1_a.bin"), &data).unwrap();
        fs::write(temp.join("slot_1_b.bin"), &data[..data.len() - 1]).unwrap();
        fs::write(temp.join("slot_2_c.bin"), &data).unwrap();
        fs::write(temp.join("slot_1_d.extra.bin"), &data).unwrap();
        let (_, cleanup) = media_cache::trim(&temp, &POLICY, None).unwrap();
        assert!(cleanup.skipped);
        assert_eq!(cleanup.removed_bytes, data.len() as u64);
        assert!(!temp.join("slot_1_a.bin").exists());
        assert_eq!(fs::read_dir(&temp).unwrap().count(), 3);
    }

    #[cfg(feature = "recorder-worker")]
    #[test]
    fn replacement_only_prunes_verified_siblings_after_publication() {
        let temp = crate::paths::TestTempDir::new("cursor-replace");
        let old = temp.join("slot_1_a.bin");
        let new = temp.join("slot_1_b.bin");
        let unrelated = temp.join("slot_1_x.bin");
        fs::write(&unrelated, b"user").unwrap();
        publish(&old, 1, &encoded()).unwrap();
        assert!(publish(&unrelated, 1, &encoded()).is_err());
        assert!(old.exists());
        publish(&new, 1, &encoded()).unwrap();
        assert!(!old.exists());
        assert_eq!(fs::read(new).unwrap(), encoded());
        assert_eq!(fs::read(unrelated).unwrap(), b"user");
    }
}
