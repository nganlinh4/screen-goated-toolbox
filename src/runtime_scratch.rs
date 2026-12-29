//! Short-lived media intermediates. Only the desktop owner recovers leftovers
//! after a crash. Library audio, recordings and arbitrary temp files are kept.

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use anyhow::Result;
use sha2::{Digest, Sha256};

use crate::component_registry::{
    ensure_storage_directory, is_reparse_point, process_may_be_running, recovery,
};
use parking_lot::Mutex;
use std::sync::OnceLock;
use std::time::Instant;

const GRACE: Duration = Duration::from_secs(7 * 24 * 60 * 60);
const PICTURE_GRACE: Duration = Duration::from_secs(24 * 60 * 60);
const PICTURES: &str = "control-pictures";
const MAX_REMOVALS: usize = 128;

/// Only pictures with no user-selected destination enter the scratch area.
/// The name includes a digest so replacing a picture cancels its expiry.
pub(crate) fn save_temporary_picture(bytes: &[u8]) -> Result<PathBuf> {
    let path = save_picture(&crate::paths::app_temp_dir(), bytes)?;
    queue_if_due();
    Ok(path)
}

fn save_picture(root: &Path, bytes: &[u8]) -> Result<PathBuf> {
    use std::os::windows::fs::OpenOptionsExt as _;
    use windows::Win32::Storage::FileSystem::{DELETE, FILE_GENERIC_WRITE};
    let dir = root.join(PICTURES);
    let _guards = ensure_storage_directory(&dir)?;
    let mut nonce = [0; 8];
    getrandom::fill(&mut nonce).map_err(|e| anyhow::anyhow!("picture name: {e}"))?;
    let path = dir.join(format!(
        "picture-{:016x}-{:x}.png",
        u64::from_ne_bytes(nonce),
        Sha256::digest(bytes)
    ));
    let mut file = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .access_mode(FILE_GENERIC_WRITE.0 | DELETE.0)
        .share_mode(0)
        .open(&path)?;
    if let Err(error) = file.write_all(bytes) {
        let _ = crate::overlay::storage_files::mark_for_deletion(&file);
        return Err(error.into());
    }
    Ok(path)
}

fn picture_digest(name: &str) -> Option<&str> {
    let (nonce, hash) = name
        .strip_prefix("picture-")?
        .strip_suffix(".png")?
        .split_once('-')?;
    (nonce.len() == 16
        && hash.len() == 64
        && nonce
            .bytes()
            .chain(hash.bytes())
            .all(|byte| byte.is_ascii_hexdigit()))
    .then_some(hash)
}

fn sweep_pictures(root: &Path, now: SystemTime) -> usize {
    let Some(cutoff) = now.checked_sub(PICTURE_GRACE) else {
        return 0;
    };
    let dir = root.join(PICTURES);
    let Ok(Some(_guards)) = crate::overlay::storage_files::guard_ancestors(&dir) else {
        return 0;
    };
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    let mut count = 0;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(hash) = name.to_str().and_then(picture_digest) else {
            continue;
        };
        let Ok(info) = entry.metadata() else { continue };
        if info.is_file()
            && !is_reparse_point(&info)
            && info.modified().is_ok_and(|time| time < cutoff)
            && recovery::delete_stale_scratch(&entry.path(), cutoff, Some((info.len(), hash)))
                .unwrap_or(false)
        {
            count += 1;
            if count >= MAX_REMOVALS {
                break;
            }
        }
    }
    count
}

// The primary process enables cleanup once. Subsequent activity can collect
// stale files without an idle timer or a scan per picture.
static NEXT_SWEEP: OnceLock<Mutex<Instant>> = OnceLock::new();
const RECHECK: Duration = Duration::from_secs(30 * 60);
const RETRY: Duration = Duration::from_secs(60);

pub(crate) fn schedule_cleanup() {
    NEXT_SWEEP.get_or_init(|| Mutex::new(Instant::now()));
    queue_if_due();
}

fn reserve(next: &Mutex<Instant>, now: Instant) -> bool {
    let mut due = next.lock();
    if now < *due {
        return false;
    }
    *due = now + RECHECK;
    true
}

fn queue_if_due() {
    let Some(next) = NEXT_SWEEP.get() else { return };
    if !reserve(next, Instant::now()) {
        return;
    }
    let queued = crate::task_runtime::spawn(
        crate::task_runtime::TaskClass::Maintenance,
        "media-scratch",
        move |_| {
            let removed = sweep(&crate::paths::app_temp_dir(), SystemTime::now());
            if removed >= MAX_REMOVALS {
                *next.lock() = Instant::now() + RETRY;
            }
            if removed > 0 {
                crate::log_info!("[Storage] Removed {removed} abandoned media intermediates");
            }
        },
    );
    if queued.is_err() {
        *next.lock() = Instant::now() + RETRY;
    }
}

fn decimal(value: &str) -> bool {
    !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit()) && value.parse::<u64>().is_ok()
}

fn abandoned(pid: &str) -> bool {
    decimal(pid)
        && pid
            .parse::<u32>()
            .is_ok_and(|n| n != 0 && !process_may_be_running(n))
}

fn temporary_wav(name: &str) -> bool {
    let Some(stem) = name
        .strip_prefix("tts_playground_")
        .and_then(|s| s.strip_suffix(".wav"))
    else {
        return false;
    };
    let Some((clip, rest)) = stem.split_once('-') else {
        return decimal(stem);
    };
    let Some((pid, nonce)) = rest.split_once('-') else {
        return false;
    };
    decimal(clip)
        && nonce.len() == 16
        && nonce.bytes().all(|b| b.is_ascii_hexdigit())
        && abandoned(pid)
}

fn export_mix(name: &str) -> bool {
    let Some((time, suffix)) = name
        .strip_prefix("SGT_Export_")
        .and_then(|s| s.split_once("_audio_"))
    else {
        return false;
    };
    decimal(time)
        && (matches!(suffix, "mix.wav" | "mix.f32")
            || suffix
                .strip_prefix("retime_")
                .and_then(|s| s.strip_suffix(".wav"))
                .is_some_and(decimal))
}

fn subtitle_job(name: &str) -> bool {
    name.strip_prefix("subtitle-")
        .and_then(|s| s.split_once('-'))
        .is_some_and(|(time, pid)| decimal(time) && abandoned(pid))
}

fn ordinary_dir(dir: &Path) -> bool {
    fs::symlink_metadata(dir).is_ok_and(|m| m.is_dir() && !is_reparse_point(&m))
}

fn sweep(root: &Path, now: SystemTime) -> usize {
    let Some(cutoff) = now.checked_sub(GRACE) else {
        return 0;
    };
    if !ordinary_dir(root) {
        return 0;
    }
    let mut count = sweep_pictures(root, now);
    if count >= MAX_REMOVALS {
        return count;
    }
    for (dir, matches, subtitle) in [
        (root.to_path_buf(), temporary_wav as fn(&str) -> bool, false),
        (root.join("export-audio"), export_mix, false),
        (root.join("subtitle-media"), subtitle_job, true),
    ] {
        if !ordinary_dir(&dir) {
            continue;
        }
        let Ok(entries) = fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            if !entry.file_name().to_str().is_some_and(matches) {
                continue;
            }
            let path = entry.path();
            let target = if subtitle {
                if !ordinary_dir(&path) {
                    continue;
                }
                path.join("subtitle-source.mp4")
            } else {
                path.clone()
            };
            let Ok(info) = fs::symlink_metadata(&target) else {
                continue;
            };
            if info.is_file()
                && !is_reparse_point(&info)
                && info.modified().is_ok_and(|time| time < cutoff)
                && recovery::delete_stale_scratch(&target, cutoff, None).unwrap_or(false)
            {
                if subtitle {
                    let _ = recovery::delete_empty_directory(&path);
                }
                count += 1;
                if count >= MAX_REMOVALS {
                    return count;
                }
            }
        }
    }
    count
}

#[cfg(test)]
#[path = "runtime_scratch_tests.rs"]
mod tests;
