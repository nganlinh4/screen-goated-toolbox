//! The user's own folders, and files in them that are called only by name.

use std::path::PathBuf;

/// The folders people keep things in, as Windows calls them.
pub(in crate::overlay::computer_control) fn folders() -> Vec<(&'static str, PathBuf)> {
    [
        ("Desktop", dirs::desktop_dir()),
        ("Documents", dirs::document_dir()),
        ("Downloads", dirs::download_dir()),
        ("Pictures", dirs::picture_dir()),
        ("Videos", dirs::video_dir()),
        ("Music", dirs::audio_dir()),
    ]
    .into_iter()
    .filter_map(|(name, folder)| Some((name, folder?)))
    .collect()
}

/// Match a direct child by its full name or stem.
pub(super) fn called(name: &str) -> Option<PathBuf> {
    called_in(folders().into_iter().map(|(_, folder)| folder), name)
}

fn called_in(folders: impl Iterator<Item = PathBuf>, name: &str) -> Option<PathBuf> {
    if name.trim().is_empty() || name.contains(['/', '\\', ':']) || name.contains("..") {
        return None;
    }
    let wanted = name.trim().to_lowercase();
    let is_called = |text: Option<&std::ffi::OsStr>| {
        text.is_some_and(|text| text.to_string_lossy().to_lowercase() == wanted)
    };
    let mut by_stem = None;
    for folder in folders {
        for path in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = path.path();
            if is_called(path.file_name()) {
                return Some(path);
            }
            if by_stem.is_none() && is_called(path.file_stem()) {
                by_stem = Some(path);
            }
        }
    }
    by_stem
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_found_by_its_name_with_or_without_the_ending() {
        let root =
            crate::paths::test_scratch_dir().join(format!("sgt-files-{}", std::process::id()));
        let (one, two) = (root.join("one"), root.join("two"));
        for (folder, file) in [
            (&one, "Trip.mp4.txt"),
            (&one, "notes.md"),
            (&two, "trip.mp4"),
        ] {
            std::fs::create_dir_all(folder).unwrap();
            std::fs::write(folder.join(file), "").unwrap();
        }
        let find = |name| called_in([one.clone(), two.clone()].into_iter(), name);
        // The whole name counts more than one without its ending.
        assert_eq!(find("Trip.MP4"), Some(two.join("trip.mp4")));
        assert_eq!(find("notes"), Some(one.join("notes.md")));
        assert_eq!(find("holiday"), None);
        for name in ["", "..", "..\\trip", "C:trip", "two/trip.mp4"] {
            assert_eq!(find(name), None, "{name:?}");
        }
        std::fs::remove_dir_all(root).unwrap();
    }
}
