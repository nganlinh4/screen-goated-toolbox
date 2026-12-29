//! Opt-in isolated debug capture for Computer Control diagnostics.
//!
//! Active only in debug builds running under an isolated `SGT_RUNTIME_STATE_ROOT`
//! with `SGT_CONTROL_TEXT_DIAGNOSTICS=1` (e.g. `./run-dev.ps1 -ControlTextDiagnostics`).
//! Writes exact chronological `events.jsonl`, sent JPEGs (`frame_NNNN.jpg`),
//! and paired screen notes (`frame_NNNN.txt`) asynchronously without blocking
//! audio or UI execution, and prunes old session folders automatically.

use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, OnceLock};

use chrono::Local;
use serde_json::{Value, json};

const MAX_RETAINED_SESSIONS: usize = 3;
const MAX_FRAMES_PER_SESSION: usize = 600;

enum Item {
    Json {
        dir: PathBuf,
        line: String,
    },
    Frame {
        dir: PathBuf,
        frame_no: usize,
        jpeg: Vec<u8>,
        notes: Option<String>,
        meta: String,
    },
}

struct SessionState {
    dir: PathBuf,
    next_frame: usize,
}

static ACTIVE: OnceLock<Mutex<Option<Arc<Mutex<SessionState>>>>> = OnceLock::new();
static WRITER: OnceLock<Sender<Item>> = OnceLock::new();

fn active_slot() -> &'static Mutex<Option<Arc<Mutex<SessionState>>>> {
    ACTIVE.get_or_init(|| Mutex::new(None))
}

fn writer() -> &'static Sender<Item> {
    WRITER.get_or_init(|| {
        let (tx, rx) = channel::<Item>();
        std::thread::spawn(move || {
            while let Ok(item) = rx.recv() {
                match item {
                    Item::Json { dir, line } => append_event(&dir, &line),
                    Item::Frame {
                        dir,
                        frame_no,
                        jpeg,
                        notes,
                        meta,
                    } => {
                        let jpg_path = dir.join(format!("frame_{frame_no:04}.jpg"));
                        let _ = fs::write(&jpg_path, &jpeg);
                        if let Some(notes) = notes {
                            let txt_path = dir.join(format!("frame_{frame_no:04}.txt"));
                            let _ = fs::write(&txt_path, notes);
                        }
                        append_event(&dir, &meta);
                    }
                }
            }
        });
        tx
    })
}

fn append_event(dir: &Path, line: &str) {
    let path = dir.join("events.jsonl");
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(file, "{line}");
    }
}

pub(super) struct Guard {
    previous: Option<Arc<Mutex<SessionState>>>,
}

impl Drop for Guard {
    fn drop(&mut self) {
        if let Ok(mut slot) = active_slot().lock() {
            *slot = self.previous.take();
        }
    }
}

/// Start a bounded capture directory for one diagnostic session.
pub(super) fn begin_session(enabled: bool, session_id: usize) -> Option<(PathBuf, Guard)> {
    if !enabled || cfg!(test) {
        return None;
    }
    let root = crate::paths::app_sgt_dir()
        .join("logs")
        .join("control-captures");
    let _ = fs::create_dir_all(&root);
    prune_old_sessions(&root);
    let stamp = Local::now().format("%Y%m%d-%H%M%S");
    let dir = root.join(format!("{stamp}-{}-{session_id}", std::process::id()));
    fs::create_dir_all(&dir).ok()?;
    let state = Arc::new(Mutex::new(SessionState {
        dir: dir.clone(),
        next_frame: 0,
    }));
    let previous = active_slot()
        .lock()
        .ok()
        .and_then(|mut slot| slot.replace(state));
    Some((dir, Guard { previous }))
}

fn current() -> Option<Arc<Mutex<SessionState>>> {
    if !cfg!(debug_assertions) || cfg!(test) {
        return None;
    }
    active_slot().lock().ok().and_then(|slot| slot.clone())
}

pub(super) fn record_json(turn: usize, elapsed_ms: u64, batch: usize, kind: &str, payload: &Value) {
    let Some(state) = current() else {
        return;
    };
    let Ok(guard) = state.lock() else {
        return;
    };
    let line = json!({
        "ts": Local::now().format("%H:%M:%S%.3f").to_string(),
        "turn": turn,
        "elapsed_ms": elapsed_ms,
        "batch": batch,
        "kind": kind,
        "data": payload,
    })
    .to_string();
    let _ = writer().send(Item::Json {
        dir: guard.dir.clone(),
        line,
    });
}

pub(super) fn record_frame(
    turn: usize,
    elapsed_ms: u64,
    batch: usize,
    source: &str,
    jpeg: &[u8],
    notes: Option<&str>,
) {
    let Some(state) = current() else {
        return;
    };
    let Ok(mut guard) = state.lock() else {
        return;
    };
    if guard.next_frame > MAX_FRAMES_PER_SESSION {
        return;
    }
    guard.next_frame += 1;
    let frame_no = guard.next_frame;
    if frame_no > MAX_FRAMES_PER_SESSION {
        drop(guard);
        record_json(
            turn,
            elapsed_ms,
            batch,
            "frame_limit",
            &json!({ "saved": MAX_FRAMES_PER_SESSION }),
        );
        return;
    }
    let file = format!("frame_{frame_no:04}.jpg");
    let notes_file = notes.map(|_| format!("frame_{frame_no:04}.txt"));
    let meta = json!({
        "ts": Local::now().format("%H:%M:%S%.3f").to_string(),
        "turn": turn,
        "elapsed_ms": elapsed_ms,
        "batch": batch,
        "kind": "frame",
        "source": source,
        "file": file,
        "notes_file": notes_file,
        "bytes": jpeg.len(),
    })
    .to_string();
    let _ = writer().send(Item::Frame {
        dir: guard.dir.clone(),
        frame_no,
        jpeg: jpeg.to_vec(),
        notes: notes.map(str::to_string),
        meta,
    });
}

fn prune_old_sessions(root: &Path) {
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    let mut dirs: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    dirs.sort();
    while dirs.len() >= MAX_RETAINED_SESSIONS {
        if let Some(oldest) = dirs.first().cloned() {
            let _ = fs::remove_dir_all(&oldest);
            dirs.remove(0);
        } else {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prune_keeps_bounded_recent_capture_directories() {
        let dir = crate::paths::test_scratch_dir()
            .join(format!("sgt_capture_prune_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        for name in [
            "20261223-100001-1",
            "20261223-100002-2",
            "20261223-100003-3",
            "20261223-100004-4",
        ] {
            fs::create_dir_all(dir.join(name)).unwrap();
        }
        prune_old_sessions(&dir);
        let remaining: Vec<String> = fs::read_dir(&dir)
            .unwrap()
            .filter_map(Result::ok)
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(remaining.len(), MAX_RETAINED_SESSIONS - 1);
        assert!(remaining.contains(&"20261223-100003-3".to_string()));
        assert!(remaining.contains(&"20261223-100004-4".to_string()));
        let _ = fs::remove_dir_all(&dir);
    }
}
