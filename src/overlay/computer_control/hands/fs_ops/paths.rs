//! What a path given by the model stands for.

use std::path::{Path, PathBuf};

use super::super::files;

/// An absolute path is taken as it is. Anything else begins in one of the
/// user's own folders, or in the home folder.
pub(in crate::overlay::computer_control::hands) fn resolve_path(
    raw: &str,
) -> Result<PathBuf, String> {
    let named = expanded(raw.trim().trim_matches('"'), |name| {
        std::env::var(name).ok()
    })?;
    if named.is_empty() {
        return Err("path is empty".into());
    }
    let home = || dirs::home_dir().ok_or_else(|| "home directory is unavailable".to_string());
    if named == "~" {
        return home();
    }
    if let Some(rest) = named.strip_prefix("~/").or(named.strip_prefix("~\\")) {
        return Ok(home()?.join(rest));
    }
    let path = Path::new(&named);
    if path.is_absolute() {
        return Ok(path.to_path_buf());
    }
    let (head, tail) = named
        .split_once(['/', '\\'])
        .unwrap_or((named.as_str(), ""));
    let known = files::folders()
        .into_iter()
        .find(|(name, _)| head.eq_ignore_ascii_case(name));
    Ok(match known {
        Some((_, folder)) if tail.is_empty() => folder,
        Some((_, folder)) => folder.join(tail),
        None => home()?.join(&named),
    })
}

/// Fill in `%NAME%` and `$env:NAME`. A percent sign may also be part of a name,
/// but a path that begins with a variable nobody knows leads nowhere.
fn expanded(raw: &str, value: impl Fn(&str) -> Option<String>) -> Result<String, String> {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(start) = rest.find(['%', '$']) {
        let (before, from) = rest.split_at(start);
        out.push_str(before);
        let variable = variable_at(from);
        match variable.and_then(|(name, length)| Some((value(name)?, length))) {
            Some((value, length)) => {
                out.push_str(&value);
                rest = &from[length..];
            }
            None if start == 0 && out.is_empty() && variable.is_some() => {
                return Err(format!(
                    "{raw:?} begins with an environment variable that is not set"
                ));
            }
            None => {
                out.push_str(&from[..1]);
                rest = &from[1..];
            }
        }
    }
    out.push_str(rest);
    Ok(out)
}

/// The name of the variable that `text` begins with, and how much it takes up.
fn variable_at(text: &str) -> Option<(&str, usize)> {
    if let Some(after) = text.strip_prefix('%') {
        let (name, _) = after.split_once('%')?;
        return (!name.is_empty()).then_some((name, name.len() + 2));
    }
    const SHELL: &str = "$env:";
    let is_shell = text
        .get(..SHELL.len())
        .is_some_and(|start| start.eq_ignore_ascii_case(SHELL));
    let after = is_shell.then(|| &text[SHELL.len()..])?;
    let is_other = |character: char| !character.is_alphanumeric() && character != '_';
    let name = &after[..after.find(is_other).unwrap_or(after.len())];
    (!name.is_empty()).then_some((name, SHELL.len() + name.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn filled(raw: &str) -> Result<String, String> {
        expanded(raw, |name| {
            name.eq_ignore_ascii_case("base")
                .then(|| "C:\\Base".to_string())
        })
    }

    #[test]
    fn variables_are_filled_in() {
        assert_eq!(filled("%BASE%\\a.txt").unwrap(), "C:\\Base\\a.txt");
        assert_eq!(filled("$env:Base\\a.txt").unwrap(), "C:\\Base\\a.txt");
        assert_eq!(filled("D:\\x\\%base%").unwrap(), "D:\\x\\C:\\Base");
    }

    #[test]
    fn other_names_stay_as_they_are() {
        for name in ["100% sure.txt", "5% of 9%.txt", "a$b.txt", "cost $env.txt"] {
            assert_eq!(filled(name).unwrap(), name);
        }
    }

    #[test]
    fn an_unknown_variable_is_no_folder() {
        assert!(filled("%NOWHERE%\\a.txt").is_err());
        assert!(filled("$env:NOWHERE\\a.txt").is_err());
    }

    #[test]
    fn relative_paths_begin_with_the_user() {
        let home = dirs::home_dir().unwrap();
        assert_eq!(resolve_path("~").unwrap(), home);
        assert_eq!(resolve_path("~/a/b").unwrap(), home.join("a/b"));
        assert_eq!(resolve_path("notes.txt").unwrap(), home.join("notes.txt"));
        assert_eq!(resolve_path("C:\\a.txt").unwrap(), Path::new("C:\\a.txt"));
        if let Some(desktop) = dirs::desktop_dir() {
            assert_eq!(resolve_path("desktop").unwrap(), desktop);
            assert_eq!(resolve_path("Desktop\\a").unwrap(), desktop.join("a"));
        }
        assert!(resolve_path(" \"\" ").is_err());
    }
}
