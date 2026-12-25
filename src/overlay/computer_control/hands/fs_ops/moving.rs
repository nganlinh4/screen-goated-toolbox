//! Moving files and folders without replacing or losing any.

use std::ffi::c_void;
use std::fs;
use std::path::Path;

use serde_json::{Value, json};
use windows::Win32::Foundation::{
    ERROR_ALREADY_EXISTS, ERROR_FILE_EXISTS, ERROR_NOT_SAME_DEVICE, HANDLE,
};
use windows::Win32::Storage::FileSystem::{
    COPY_FILE_FAIL_IF_EXISTS, COPYPROGRESSROUTINE_PROGRESS, CopyFileExW,
    LPPROGRESS_ROUTINE_CALLBACK_REASON, MOVE_FILE_FLAGS, MoveFileExW, PROGRESS_CANCEL,
    PROGRESS_CONTINUE,
};
use windows::core::{HRESULT, HSTRING};

use super::super::Trouble;
use super::super::reins::Reins;

/// Windows takes longer paths only when they are marked as such.
const LONGEST_PLAIN_PATH: usize = 240;

pub(super) fn move_path(path: &Path, destination: &Path, reins: &Reins) -> Result<Value, Trouble> {
    if let Err(error) = fs::symlink_metadata(path) {
        return Err(cannot_move(path, destination, error));
    }
    if let Some(parent) = destination.parent() {
        fs::create_dir_all(parent).map_err(|error| cannot_move(path, destination, error))?;
    }
    match rename(path, destination) {
        Err(error) if error.code() == HRESULT::from_win32(ERROR_NOT_SAME_DEVICE.0) => {
            across_drives(path, destination, reins)?;
        }
        moved => moved.map_err(|error| cannot_move(path, destination, error))?,
    }
    Ok(json!({
        "status": "done",
        "from": path.display().to_string(),
        "to": destination.display().to_string(),
    }))
}

/// Copy under another name first. The original goes only once the whole copy
/// is in its place.
fn across_drives(path: &Path, destination: &Path, reins: &Reins) -> Result<(), Trouble> {
    if fs::symlink_metadata(destination).is_ok() {
        return Err(is_taken(destination));
    }
    let name = destination.file_name().unwrap_or_default();
    let unfinished = destination.with_file_name(format!(
        "{}.{}.unfinished",
        name.to_string_lossy(),
        std::process::id()
    ));
    let copied = copy(path, &unfinished, reins).and_then(|()| {
        rename(&unfinished, destination).map_err(|error| cannot_move(path, destination, error))
    });
    if let Err(trouble) = copied {
        let _ = remove(&unfinished);
        return Err(trouble);
    }
    remove(path).map_err(|error| {
        problem(format!(
            "{} was copied to {}, but the original could not be removed completely: {error}",
            path.display(),
            destination.display()
        ))
    })
}

fn copy(from: &Path, to: &Path, reins: &Reins) -> Result<(), Trouble> {
    reins.check()?;
    let failed = |error: std::io::Error| cannot_move(from, to, error);
    let kind = fs::symlink_metadata(from).map_err(failed)?.file_type();
    if kind.is_symlink() {
        return Err(problem(format!(
            "nothing was moved: {} is a link, which does not work on another drive",
            from.display()
        )));
    }
    if !kind.is_dir() {
        return copy_file(from, to, reins);
    }
    fs::create_dir(to).map_err(failed)?;
    for entry in fs::read_dir(from).map_err(failed)? {
        let entry = entry.map_err(failed)?;
        copy(&entry.path(), &to.join(entry.file_name()), reins)?;
    }
    Ok(())
}

/// Windows copies the dates and everything else that belongs to the file, too.
fn copy_file(from: &Path, to: &Path, reins: &Reins) -> Result<(), Trouble> {
    let copied = unsafe {
        CopyFileExW(
            &for_windows(from),
            &for_windows(to),
            Some(may_go_on),
            Some((&raw const *reins).cast::<c_void>()),
            None,
            COPY_FILE_FAIL_IF_EXISTS,
        )
    };
    copied.map_err(|error| match reins.stop_reason() {
        Some(why) => why.into(),
        None => cannot_move(from, to, error),
    })
}

unsafe extern "system" fn may_go_on(
    _: i64,
    _: i64,
    _: i64,
    _: i64,
    _: u32,
    _: LPPROGRESS_ROUTINE_CALLBACK_REASON,
    _: HANDLE,
    _: HANDLE,
    reins: *const c_void,
) -> COPYPROGRESSROUTINE_PROGRESS {
    // The reins outlive the copying they are passed to.
    let reins = unsafe { &*reins.cast::<Reins>() };
    match reins.stop_reason() {
        Some(_) => PROGRESS_CANCEL,
        None => PROGRESS_CONTINUE,
    }
}

/// Fails when there is something at `to` already.
fn rename(from: &Path, to: &Path) -> windows::core::Result<()> {
    unsafe {
        MoveFileExW(
            &for_windows(from),
            &for_windows(to),
            MOVE_FILE_FLAGS::default(),
        )
    }
}

fn remove(path: &Path) -> std::io::Result<()> {
    if fs::symlink_metadata(path)?.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    }
}

fn for_windows(path: &Path) -> HSTRING {
    let is_marked = path.as_os_str().as_encoded_bytes().starts_with(b"\\\\");
    if path.as_os_str().len() < LONGEST_PLAIN_PATH || is_marked {
        return HSTRING::from(path);
    }
    let whole = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let mut marked = std::ffi::OsString::from("\\\\?\\");
    marked.push(whole);
    HSTRING::from(marked.as_os_str())
}

fn problem(what: String) -> Trouble {
    Trouble::Problem("move_failed", what)
}

fn cannot_move(path: &Path, destination: &Path, error: impl Into<std::io::Error>) -> Trouble {
    let error = error.into();
    let taken =
        [ERROR_ALREADY_EXISTS, ERROR_FILE_EXISTS].map(|code| Some(HRESULT::from_win32(code.0).0));
    if taken.contains(&error.raw_os_error()) {
        return is_taken(destination);
    }
    problem(format!(
        "cannot move {} to {}: {error}",
        path.display(),
        destination.display()
    ))
}

fn is_taken(destination: &Path) -> Trouble {
    problem(format!(
        "nothing was moved: {} exists already. Give a full path that is free",
        destination.display()
    ))
}

#[cfg(test)]
mod tests {
    use super::super::super::reins::Stopped;
    use super::*;
    use std::path::PathBuf;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let folder = format!("sgt-cc-moving-{}-{name}", std::process::id());
            let folder = std::env::temp_dir().join(folder);
            fs::create_dir_all(&folder).unwrap();
            Self(folder)
        }

        fn write(&self, name: &str, text: &str) -> PathBuf {
            let path = self.0.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, text).unwrap();
            path
        }

        fn names(&self) -> Vec<String> {
            let entries = fs::read_dir(&self.0).unwrap().flatten();
            let mut names: Vec<_> = entries
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            names
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn what(trouble: Trouble) -> String {
        match trouble {
            Trouble::Problem(_, what) => what,
            Trouble::Stopped(why) => format!("{why:?}"),
        }
    }

    #[test]
    fn nothing_is_replaced() {
        let folder = Folder::new("taken");
        let (one, two) = (folder.write("one", "1"), folder.write("two", "2"));
        let reins = Reins::default();
        let refused = what(move_path(&one, &two, &reins).unwrap_err());
        assert!(refused.contains("exists already"), "{refused}");
        let refused = what(across_drives(&one, &two, &reins).unwrap_err());
        assert!(refused.contains("exists already"), "{refused}");
        assert_eq!(fs::read_to_string(&one).unwrap(), "1");
        assert_eq!(fs::read_to_string(&two).unwrap(), "2");
        assert_eq!(folder.names(), ["one", "two"]);
        // Only the case of the letters is new, so nothing is in the way.
        move_path(&one, &folder.0.join("ONE"), &reins).unwrap();
        assert_eq!(folder.names(), ["ONE", "two"]);
    }

    #[test]
    fn a_folder_arrives_whole_on_another_drive() {
        let folder = Folder::new("whole");
        folder.write("from/a", "a");
        folder.write("from/deep/b", "b");
        let (from, to) = (folder.0.join("from"), folder.0.join("to"));
        across_drives(&from, &to, &Reins::default()).unwrap();
        assert_eq!(fs::read_to_string(to.join("deep/b")).unwrap(), "b");
        assert_eq!(folder.names(), ["to"]);
    }

    #[test]
    fn a_stopped_move_leaves_the_original_and_nothing_else() {
        let folder = Folder::new("stopped");
        let from = folder.write("from", "a");
        let reins = Reins::default();
        reins.stop(Stopped::EscapePressed);
        let to = folder.0.join("to");
        assert!(matches!(
            across_drives(&from, &to, &reins),
            Err(Trouble::Stopped(Stopped::EscapePressed))
        ));
        assert!(matches!(
            copy_file(&from, &to, &reins),
            Err(Trouble::Stopped(_))
        ));
        assert_eq!(folder.names(), ["from"]);
    }
}
