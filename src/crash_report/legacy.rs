//! Old Windows and native dumps can contain private data. Only retire
//! recognized SGT files directly inside the previous app-owned dump folder.
use crate::overlay::storage_files::{guard_ancestors, mark_for_deletion, open_entry};
use std::fs::{self, OpenOptions};
use std::io::{self, Read};
use std::os::windows::fs::OpenOptionsExt;
use std::path::Path;
use windows::Win32::Storage::FileSystem::{
    DELETE, FILE_FLAG_OPEN_REPARSE_POINT, FILE_GENERIC_READ,
};
use windows::Win32::System::Diagnostics::Debug::{MINIDUMP_HEADER, MINIDUMP_VERSION};

fn legacy_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let Some(stem) = lower.strip_suffix(".dmp") else {
        return false;
    };
    let decimal = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    let pid = |text: &str| decimal(text) && text.parse::<u32>().is_ok_and(|id| id != 0);
    if let Some(suffix) = stem.strip_prefix("screen-goated-toolbox-native-") {
        return suffix
            .split_once('-')
            .is_some_and(|(time, id)| decimal(time) && time.parse::<u64>().is_ok() && pid(id));
    }
    stem.strip_prefix("screen-goated-toolbox.exe.")
        .is_some_and(pid)
}

fn remove_dump(path: &Path) -> io::Result<bool> {
    // Claim and validate the exact entry before deleting it. An in-progress
    // writer or another reader keeps the file for the next startup.
    let mut file = OpenOptions::new()
        .read(true)
        .access_mode(FILE_GENERIC_READ.0 | DELETE.0)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
        .share_mode(0)
        .open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file()
        || super::storage::is_reparse(&meta)
        || meta.len() < size_of::<MINIDUMP_HEADER>() as u64
    {
        return Ok(false);
    }
    let mut prefix = [0_u8; 6];
    file.read_exact(&mut prefix)?;
    if &prefix[..4] != b"MDMP"
        || u16::from_le_bytes([prefix[4], prefix[5]]) as u32 != MINIDUMP_VERSION
    {
        return Ok(false);
    }
    mark_for_deletion(&file)?;
    Ok(true)
}

pub(super) fn cleanup(app_dir: &Path) -> io::Result<bool> {
    let Some(_parents) = guard_ancestors(app_dir)? else {
        return Ok(false);
    };
    let directory = app_dir.join("crash-dumps");
    let handle = match open_entry(&directory, true) {
        Ok(handle) if handle.metadata()?.is_dir() => handle,
        Ok(_) => return Ok(false),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error),
    };
    let mut removed = false;
    let mut retained = false;
    let mut deferred = None;
    for entry in fs::read_dir(&directory)? {
        let entry = entry?;
        let info = entry.metadata()?;
        if !info.is_file()
            || super::storage::is_reparse(&info)
            || !entry.file_name().to_str().is_some_and(legacy_name)
        {
            retained = true;
            continue;
        }
        match remove_dump(&entry.path()) {
            Ok(true) => removed = true,
            Ok(false) => retained = true,
            Err(error) => {
                deferred.get_or_insert(error);
            }
        }
    }
    if let Some(error) = deferred {
        return Err(error);
    }
    if !retained {
        // This fails safely if another file appeared after enumeration.
        mark_for_deletion(&handle)?;
    }
    Ok(removed)
}

#[cfg(test)]
pub(crate) fn dump_header() -> [u8; size_of::<MINIDUMP_HEADER>()] {
    let mut header = [0; size_of::<MINIDUMP_HEADER>()];
    header[..4].copy_from_slice(b"MDMP");
    header[4..8].copy_from_slice(&MINIDUMP_VERSION.to_le_bytes());
    header
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::TestTempDir;

    #[test]
    fn legacy_cleanup_only_accepts_both_an_owned_name_and_a_dump_header() {
        let root = TestTempDir::new("legacy-report");
        let dumps = root.join("crash-dumps");
        fs::create_dir_all(dumps.join("saved")).unwrap();
        let clear = [
            "screen-goated-toolbox-native-1654000000000-123.dmp",
            "Screen-Goated-Toolbox.exe.456.DMP",
        ];
        let keep = [
            "other.exe.456.dmp",
            "screen-goated-toolbox-native-12-x.dmp",
            "screen-goated-toolbox.exe.0.dmp",
            "saved/screen-goated-toolbox.exe.789.dmp",
            "notes.txt",
        ];
        for name in clear.iter().chain(keep.iter()) {
            fs::write(dumps.join(name), dump_header()).unwrap();
        }
        let personal = dumps.join("screen-goated-toolbox.exe.30.dmp");
        fs::write(&personal, [0; 64]).unwrap();
        assert!(cleanup(&root).unwrap());
        assert!(!cleanup(&root).unwrap());
        for name in clear {
            assert!(!dumps.join(name).exists());
        }
        for name in keep {
            assert_eq!(fs::read(dumps.join(name)).unwrap(), dump_header());
        }
        assert_eq!(fs::read(personal).unwrap(), [0; 64]);
    }

    #[test]
    fn locked_dump_retries_without_blocking_an_unlocked_neighbor() {
        let root = TestTempDir::new("busy-legacy-report");
        let dir = root.join("crash-dumps");
        fs::create_dir(&dir).unwrap();
        let busy = dir.join("screen-goated-toolbox.exe.123.dmp");
        let other = dir.join("screen-goated-toolbox.exe.124.dmp");
        fs::write(&busy, dump_header()).unwrap();
        fs::write(&other, dump_header()).unwrap();
        let held = OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&busy)
            .unwrap();
        assert!(cleanup(&root).is_err());
        assert!(busy.exists() && !other.exists());
        drop(held);
        assert!(cleanup(&root).unwrap());
        assert!(!dir.exists());
    }
}
