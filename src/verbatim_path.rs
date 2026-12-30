//! Conversion between Windows verbatim (`\\?\`) and ordinary path spellings.

use std::path::Path;

/// CreateProcessW needs room for a separator and NUL. A verbatim working
/// directory can also stall child initialization before its entry point.
/// Prefer the ordinary spelling, then a verified short name on supporting volumes.
pub(crate) fn working_directory(path: &Path) -> std::io::Result<Option<std::path::PathBuf>> {
    use std::ffi::OsString;
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use std::path::{Component, PathBuf, Prefix};
    use windows::Win32::Storage::FileSystem::GetShortPathNameW;
    use windows::core::PCWSTR;

    const LIMIT: usize = 258;
    let Some(Component::Prefix(prefix)) = path.components().next() else {
        return Ok(None);
    };
    if !path.is_absolute()
        || (!prefix.kind().is_verbatim()
            && (path.as_os_str().len() <= LIMIT || path.as_os_str().encode_wide().count() <= LIMIT))
    {
        return Ok(None);
    }
    let canonical = path.canonicalize()?;
    let equivalent = |candidate: &Path| {
        let units = ordinary_namespace(candidate, candidate.as_os_str().encode_wide().collect())?;
        if units.len() > LIMIT {
            return None;
        }
        let ordinary = PathBuf::from(OsString::from_wide(&units));
        let Component::Prefix(prefix) = ordinary.components().next()? else {
            return None;
        };
        (matches!(prefix.kind(), Prefix::Disk(_) | Prefix::UNC(..))
            && ordinary.canonicalize().ok()? == canonical)
            .then_some(ordinary)
    };
    if let Some(ordinary) = equivalent(path) {
        return Ok(Some(ordinary));
    }
    let long: Vec<_> = canonical.as_os_str().encode_wide().chain([0]).collect();
    // A verbatim UNC prefix costs six extra units before conversion.
    let mut buffer = [0u16; LIMIT + 6 + 1];
    let len = unsafe { GetShortPathNameW(PCWSTR(long.as_ptr()), Some(&mut buffer)) } as usize;
    if (1..buffer.len()).contains(&len)
        && let Some(short) = equivalent(Path::new(&OsString::from_wide(&buffer[..len])))
    {
        return Ok(Some(short));
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::InvalidInput,
        "Windows cannot use this working directory and no equivalent short path is available",
    ))
}

/// Encodes a path for direct Win32 file APIs without a trailing NUL. Unlike
/// std::fs these APIs do not automatically handle long local and UNC paths.
/// The final name may not exist yet, so never canonicalize the destination.
pub(crate) fn wide_for_file_api(path: &Path) -> std::io::Result<Vec<u16>> {
    use std::os::windows::ffi::{OsStrExt as _, OsStringExt as _};
    use std::path::{Component, Prefix};
    let units: Vec<_> = path.as_os_str().encode_wide().collect();
    let invalid = || std::io::Error::from(std::io::ErrorKind::InvalidInput);
    if units.contains(&0) {
        return Err(invalid());
    }
    if units.len() < 248 || !path.is_absolute() {
        return Ok(units);
    }
    let Some(Component::Prefix(prefix)) = path.components().next() else {
        return Err(invalid());
    };
    let (start, skip) = match prefix.kind() {
        Prefix::Disk(_) => (r"\\?\", 0),
        Prefix::UNC(..) => (r"\\?\UNC\", 2),
        _ => return Ok(units),
    };
    let extended: Vec<_> = start
        .encode_utf16()
        .chain(units[skip..].iter().map(|&unit| {
            if unit == b'/' as u16 {
                b'\\' as u16
            } else {
                unit
            }
        }))
        .collect();
    let name = std::ffi::OsString::from_wide(&extended);
    if ordinary_namespace(Path::new(&name), extended.clone()).is_none() {
        return Err(invalid());
    }
    Ok(extended)
}

/// Return the ordinary-namespace spelling of `path`, or `None` when removing
/// the verbatim prefix would let Win32 normalization change which file it
/// names (empty, `.`/`..`, trailing dot or space components, or `/`).
/// Non-verbatim paths are returned unchanged.
pub(crate) fn ordinary_namespace(path: &Path, units: Vec<u16>) -> Option<Vec<u16>> {
    use std::path::{Component, Prefix};
    let Some(Component::Prefix(prefix)) = path.components().next() else {
        return None;
    };
    let (skip, unc) = match prefix.kind() {
        Prefix::VerbatimDisk(_) => (4, false),
        Prefix::VerbatimUNC(_, _) => (8, true),
        _ => return Some(units),
    };
    let tail = units.get(skip..)?;
    let checked = tail.strip_suffix(&[92]).unwrap_or(tail);
    if checked.contains(&47)
        || checked.split(|unit| *unit == 92).any(|part| {
            part.is_empty()
                || part == [46]
                || part == [46, 46]
                || matches!(part.last(), Some(46 | 32))
        })
    {
        return None;
    }
    Some(if unc {
        [vec![92, 92], tail.to_vec()].concat()
    } else {
        tail.to_vec()
    })
}

/// Spell a path the way users and follow-up commands expect (`C:\dir`,
/// `\\server\share`), keeping the verbatim form whenever the ordinary one
/// would be ambiguous or too long for legacy tools.
#[cfg(test)]
pub(crate) fn display_path(path: &Path) -> std::path::PathBuf {
    use std::os::windows::ffi::{OsStrExt as _, OsStringExt as _};
    /// Longest path, in UTF-16 units, that legacy Win32 consumers accept.
    const LEGACY_MAX_PATH_UNITS: usize = 259;
    let units: Vec<u16> = path.as_os_str().encode_wide().collect();
    match ordinary_namespace(path, units) {
        Some(ordinary) if ordinary.len() <= LEGACY_MAX_PATH_UNITS => {
            std::ffi::OsString::from_wide(&ordinary).into()
        }
        _ => path.to_path_buf(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_api_paths_preserve_local_and_unc_names_without_resolving_them() {
        for (base, prefix) in [
            (r"C:\", r"\\?\C:\"),
            (r"\\host\share\", r"\\?\UNC\host\share\"),
        ] {
            let tail = "segment/".repeat(40) + "file";
            let input = Path::new(base).join(&tail);
            let wide = wide_for_file_api(&input).unwrap();
            let expected = prefix.to_owned() + &tail.replace('/', "\\");
            assert_eq!(String::from_utf16(&wide).unwrap(), expected);
            assert_eq!(wide_for_file_api(Path::new(&expected)).unwrap(), wide);
            assert!(wide_for_file_api(&input.join("ambiguous.")).is_err());
        }
        assert!(wide_for_file_api(Path::new("a\0b")).is_err());
    }

    #[test]
    fn display_path_strips_only_unambiguous_verbatim_prefixes() {
        for (verbatim, ordinary) in [
            (r"\\?\C:\Users\me\Downloads", r"C:\Users\me\Downloads"),
            (r"\\?\C:\", r"C:\"),
            (r"\\?\UNC\server\share\dir", r"\\server\share\dir"),
            (r"C:\already\ordinary", r"C:\already\ordinary"),
        ] {
            assert_eq!(display_path(Path::new(verbatim)), Path::new(ordinary));
        }
        for kept in [
            r"\\?\C:\dir.\file",
            r"\\?\C:\dir \file",
            r"\\?\C:\dir\..\file",
            r"\\?\Volume{00000000-0000-0000-0000-000000000000}\dir",
        ] {
            assert_eq!(display_path(Path::new(kept)), Path::new(kept));
        }
        let long = format!(r"\\?\C:\{}", "a".repeat(260));
        assert_eq!(display_path(Path::new(&long)), Path::new(&long));
    }
}
