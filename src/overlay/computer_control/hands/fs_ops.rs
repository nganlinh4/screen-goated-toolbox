//! Direct local file operations (list, read, write, edit, info, mkdir, move).

mod edit;
mod moving;
mod paths;

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde_json::{Value, json};
use windows::Win32::UI::Shell::PathMatchSpecW;
use windows::core::HSTRING;

use super::reins::Reins;
use super::{Trouble, answer};
use crate::overlay::computer_control::trace;
pub(super) use paths::resolve_path;

const MAX_LIST_ENTRIES: usize = 200;
const DEFAULT_READ_LINES: usize = 250;
const MAX_READ_LINES: usize = 1000;
const MAX_READ_BYTES: usize = 12 * 1024;
const MAX_WRITE_BYTES: usize = 512 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::overlay::computer_control) enum FileAction {
    List {
        path: PathBuf,
        filter: Option<String>,
    },
    Read {
        path: PathBuf,
        start_line: usize,
        max_lines: usize,
    },
    Write {
        path: PathBuf,
        content: String,
        append: bool,
    },
    Edit {
        path: PathBuf,
        old_text: String,
        new_text: String,
        replace_all: bool,
    },
    Info {
        path: PathBuf,
    },
    Mkdir {
        path: PathBuf,
    },
    Move {
        path: PathBuf,
        destination: PathBuf,
    },
    Delete {
        path: PathBuf,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::overlay::computer_control) struct Request {
    pub action: FileAction,
}

pub(in crate::overlay::computer_control) fn parse(args: &Value) -> Result<Request, String> {
    let action_name = args["action"]
        .as_str()
        .ok_or_else(|| "action is missing".to_string())?;
    let path = args["path"]
        .as_str()
        .ok_or_else(|| "path is missing".to_string())
        .and_then(resolve_path)?;
    let action = match action_name {
        "list" => FileAction::List {
            path,
            filter: args
                .get("filter")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string),
        },
        "read" => FileAction::Read {
            path,
            start_line: args
                .get("start_line")
                .and_then(Value::as_u64)
                .unwrap_or(1)
                .max(1) as usize,
            max_lines: args
                .get("max_lines")
                .and_then(Value::as_u64)
                .unwrap_or(DEFAULT_READ_LINES as u64)
                .clamp(1, MAX_READ_LINES as u64) as usize,
        },
        "write" => {
            let content = args
                .get("content")
                .and_then(Value::as_str)
                .ok_or_else(|| "write requires content".to_string())?;
            if content.len() > MAX_WRITE_BYTES {
                return Err(format!("content exceeds {MAX_WRITE_BYTES} bytes"));
            }
            FileAction::Write {
                path,
                content: content.to_string(),
                append: args.get("append").and_then(Value::as_bool).unwrap_or(false),
            }
        }
        "edit" => {
            let old_text = args
                .get("old_text")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "edit requires non-empty old_text".to_string())?;
            let new_text = args
                .get("new_text")
                .and_then(Value::as_str)
                .ok_or_else(|| "edit requires new_text".to_string())?;
            FileAction::Edit {
                path,
                old_text: old_text.to_string(),
                new_text: new_text.to_string(),
                replace_all: args
                    .get("replace_all")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
            }
        }
        "info" => FileAction::Info { path },
        "mkdir" => FileAction::Mkdir { path },
        "move" => {
            let destination = args
                .get("destination")
                .and_then(Value::as_str)
                .ok_or_else(|| "move requires destination".to_string())
                .and_then(resolve_path)?;
            FileAction::Move { path, destination }
        }
        "delete" => FileAction::Delete { path },
        other => return Err(format!("{other:?} is not a files action")),
    };
    Ok(Request { action })
}

pub(super) fn execute(request: &Request, reins: &Reins) -> Value {
    let result = match &request.action {
        FileAction::List { path, filter } => list_dir(path, filter.as_deref()),
        FileAction::Read {
            path,
            start_line,
            max_lines,
        } => read_file(path, *start_line, *max_lines),
        FileAction::Write {
            path,
            content,
            append,
        } => write_file(path, content, *append),
        FileAction::Edit {
            path,
            old_text,
            new_text,
            replace_all,
        } => edit::edit_file(path, old_text, new_text, *replace_all),
        FileAction::Info { path } => info_path(path),
        FileAction::Mkdir { path } => mkdir_path(path),
        FileAction::Move { path, destination } => {
            match moving::move_path(path, destination, reins) {
                Err(why @ Trouble::Stopped(_)) => return answer(0, 1, &[], Some(&why)),
                Err(Trouble::Problem(_, problem)) => Err(problem),
                Ok(body) => Ok(body),
            }
        }
        FileAction::Delete { path } => delete_file(path),
    };
    match result {
        Ok(body) => {
            trace::event!("event=files_end status=done");
            body
        }
        Err(problem) => {
            trace::event!("event=files_end status=problem");
            json!({ "status": "problem", "problem": problem })
        }
    }
}

fn list_dir(path: &Path, filter: Option<&str>) -> Result<Value, String> {
    let read = fs::read_dir(path).map_err(|e| format!("cannot list {}: {e}", path.display()))?;
    let mut rows: Vec<(bool, String, u64, Option<u64>)> = Vec::new();
    for entry in read.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if filter.is_some_and(|filter| !is_called(&name, filter)) {
            continue;
        }
        let meta = entry.metadata().ok();
        let is_dir = meta.as_ref().is_some_and(fs::Metadata::is_dir);
        let size = meta.as_ref().map_or(0, fs::Metadata::len);
        let modified = meta.and_then(|m| modified_secs(&m));
        rows.push((is_dir, name, size, modified));
    }
    rows.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| a.1.to_lowercase().cmp(&b.1.to_lowercase()))
    });
    let total = rows.len();
    let truncated = total > MAX_LIST_ENTRIES;
    let entries: Vec<Value> = rows
        .into_iter()
        .take(MAX_LIST_ENTRIES)
        .map(|(is_dir, name, size, modified)| {
            json!({
                "name": name,
                "kind": if is_dir { "dir" } else { "file" },
                "size": size,
                "modified_unix": modified,
            })
        })
        .collect();
    Ok(json!({
        "status": "done",
        "path": path.display().to_string(),
        "total": total,
        "truncated": truncated,
        "entries": entries,
    }))
}

/// `*` and `?` stand for any characters; without them a part of the name does.
fn is_called(name: &str, filter: &str) -> bool {
    if filter.contains(['*', '?']) {
        let (name, filter) = (HSTRING::from(name), HSTRING::from(filter));
        return unsafe { PathMatchSpecW(&name, &filter) }.as_bool();
    }
    name.to_lowercase().contains(&filter.to_lowercase())
}

fn read_file(path: &Path, start_line: usize, max_lines: usize) -> Result<Value, String> {
    let bytes = fs::read(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let text = String::from_utf8(bytes)
        .map_err(|_| format!("{} is not valid UTF-8 text", path.display()))?;
    let all_lines: Vec<&str> = text.lines().collect();
    let total_lines = all_lines.len();
    let from = start_line.saturating_sub(1).min(total_lines);
    let mut out = String::new();
    let mut shown = 0;
    let mut truncated = false;
    for line in all_lines[from..].iter().take(max_lines) {
        if !out.is_empty() && out.len() + line.len() + 1 > MAX_READ_BYTES {
            truncated = true;
            break;
        }
        if !out.is_empty() {
            out.push('\n');
        }
        if line.len() > MAX_READ_BYTES {
            let cut: String = line.chars().take(MAX_READ_BYTES / 2).collect();
            out.push_str(&cut);
            truncated = true;
            shown += 1;
            break;
        }
        out.push_str(line);
        shown += 1;
    }
    if from + shown < total_lines {
        truncated = true;
    }
    Ok(json!({
        "status": "done",
        "path": path.display().to_string(),
        "total_lines": total_lines,
        "start_line": start_line,
        "shown_lines": shown,
        "truncated": truncated,
        "text": out,
    }))
}

fn write_file(path: &Path, content: &str, append: bool) -> Result<Value, String> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .map_err(|e| format!("cannot create parent folder {}: {e}", parent.display()))?;
    }
    if append {
        let mut file = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .map_err(|e| format!("cannot open {} for append: {e}", path.display()))?;
        file.write_all(content.as_bytes())
            .map_err(|e| format!("cannot append to {}: {e}", path.display()))?;
    } else {
        fs::write(path, content.as_bytes())
            .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    }
    Ok(json!({
        "status": "done",
        "path": path.display().to_string(),
        "bytes_written": content.len(),
        "appended": append,
    }))
}

fn info_path(path: &Path) -> Result<Value, String> {
    match fs::metadata(path) {
        Ok(meta) => Ok(json!({
            "status": "done",
            "exists": true,
            "path": path.display().to_string(),
            "kind": if meta.is_dir() { "dir" } else { "file" },
            "size": meta.len(),
            "readonly": meta.permissions().readonly(),
            "modified_unix": modified_secs(&meta),
        })),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(json!({
            "status": "done",
            "exists": false,
            "path": path.display().to_string(),
        })),
        Err(err) => Err(format!("cannot inspect {}: {err}", path.display())),
    }
}

fn mkdir_path(path: &Path) -> Result<Value, String> {
    fs::create_dir_all(path).map_err(|e| format!("cannot create {}: {e}", path.display()))?;
    Ok(json!({
        "status": "done",
        "path": path.display().to_string(),
    }))
}

fn delete_file(path: &Path) -> Result<Value, String> {
    let meta = fs::metadata(path).map_err(|e| format!("cannot inspect {}: {e}", path.display()))?;
    if meta.is_dir() {
        return Err(format!(
            "{} is a directory; delete only removes single files",
            path.display()
        ));
    }
    fs::remove_file(path).map_err(|e| format!("cannot delete {}: {e}", path.display()))?;
    Ok(json!({
        "status": "done",
        "deleted": path.display().to_string(),
    }))
}

fn modified_secs(meta: &fs::Metadata) -> Option<u64> {
    meta.modified()
        .ok()?
        .duration_since(UNIX_EPOCH)
        .ok()
        .map(|d| d.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(args: Value) -> Value {
        execute(&parse(&args).unwrap(), &Reins::default())
    }

    #[test]
    fn a_filter_is_a_part_of_the_name_or_a_pattern() {
        for (filter, expected) in [
            ("port", true),
            ("REPORT", true),
            ("*.pdf", true),
            ("re?ort*", true),
            ("*.txt", false),
            ("port*", false),
            (".txt", false),
        ] {
            assert_eq!(is_called("Report 1.PDF", filter), expected, "{filter}");
        }
    }

    #[test]
    fn files_round_trip_list_read_write_edit_info_and_move() {
        let root = std::env::temp_dir().join(format!(
            "sgt-cc-fs-ops-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let dir = root.join("sub");
        let file = dir.join("note.txt");
        let moved = dir.join("renamed.txt");

        let mk = run(json!({"action": "mkdir", "path": dir}));
        assert_eq!(mk["status"], "done");

        let wr = run(json!({"action": "write", "path": file, "content": "one\ntwo\ntwo\nthree"}));
        assert_eq!(wr["status"], "done");

        let ambig =
            run(json!({"action": "edit", "path": file, "old_text": "two", "new_text": "2"}));
        assert_eq!(ambig["status"], "problem");

        let ed = run(
            json!({"action": "edit", "path": file, "old_text": "two", "new_text": "2", "replace_all": true}),
        );
        assert_eq!(ed["replacements"], 2);

        let rd = run(json!({"action": "read", "path": file, "start_line": 2, "max_lines": 2}));
        assert_eq!(rd["text"], "2\n2");
        assert_eq!(rd["truncated"], true);

        let ls = run(json!({"action": "list", "path": dir, "filter": "note"}));
        assert_eq!(ls["total"], 1);

        let mv = run(json!({"action": "move", "path": file, "destination": moved}));
        assert_eq!(mv["status"], "done");

        let info = run(json!({"action": "info", "path": moved}));
        assert_eq!(info["exists"], true);
        assert_eq!(info["kind"], "file");

        let del_dir = run(json!({"action": "delete", "path": dir}));
        assert_eq!(del_dir["status"], "problem");

        let del = run(json!({"action": "delete", "path": moved}));
        assert_eq!(del["status"], "done");
        assert!(!moved.exists());

        let _ = fs::remove_dir_all(root);
    }
}
