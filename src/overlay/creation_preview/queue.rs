//! Keep each accepted preview until its window drains the reply or closes.
//! A single lock covers generation changes, admission and queue removal.

use std::collections::{HashMap, VecDeque};
use std::sync::{Condvar, LazyLock, Mutex, MutexGuard};

use serde_json::Value;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use super::read_image_preview;
use crate::overlay::creation_commands::event_script;
use crate::win_types::SendHwnd;

const PREVIEW_WORKERS: usize = 2;
const MAX_PENDING_PREVIEWS: usize = 64;
const MAX_REPLY_ID_BYTES: usize = 256;
// At most three UTF-8 bytes per UTF-16 code unit of an extended Windows path.
const MAX_PATH_BYTES: usize = 3 * 32_768;
const MAX_PENDING_REPLY_BYTES: usize = 8 * 1024 * 1024;

struct PreviewRequest {
    hwnd: SendHwnd,
    generation: u64,
    reply_message: u32,
    id: String,
    path: String,
    max_edge: Option<u32>,
}

struct PendingReply {
    script: String,
    fallback_id: Option<String>,
}

fn unavailable(id: &str) -> String {
    event_script(id, Err("preview_unavailable"), 0)
}

impl PendingReply {
    fn new(id: String, result: Option<Value>) -> Self {
        if let Some(value) = result {
            let data_bytes = value
                .get("dataUrl")
                .and_then(Value::as_str)
                .map_or(0, str::len);
            Self {
                script: event_script(&id, Ok(value), data_bytes + 192),
                fallback_id: Some(id),
            }
        } else {
            Self {
                script: unavailable(&id),
                fallback_id: None,
            }
        }
    }

    fn bytes(&self) -> usize {
        self.script.capacity() + self.fallback_id.as_ref().map_or(0, String::capacity)
    }
}

#[derive(Default)]
struct ReplyBucket {
    scripts: Vec<PendingReply>,
    bytes: usize,
}

impl ReplyBucket {
    fn push(&mut self, reply: PendingReply, limit: usize) {
        self.bytes += reply.bytes();
        self.scripts.push(reply);
        // Replace the oldest images first. Admission bounds the number of
        // escaped error replies even if the window never drains its queue.
        for reply in &mut self.scripts {
            if self.bytes <= limit {
                break;
            }
            if let Some(id) = reply.fallback_id.take() {
                self.bytes -= reply.script.capacity() + id.capacity();
                reply.script = unavailable(&id);
                self.bytes += reply.bytes();
            }
        }
        debug_assert!(self.bytes <= limit);
    }
}

#[derive(Default)]
struct Target {
    generation: u64,
    outstanding: usize,
    replies: ReplyBucket,
}

#[derive(Default)]
struct PreviewState {
    next_generation: u64,
    targets: HashMap<isize, Target>,
    queue: VecDeque<PreviewRequest>,
    workers: usize,
    waiting: usize,
}

impl PreviewState {
    fn register(&mut self, key: isize) {
        self.unregister(key);
        self.next_generation = self.next_generation.wrapping_add(1).max(1);
        self.targets.insert(
            key,
            Target {
                generation: self.next_generation,
                ..Default::default()
            },
        );
    }

    fn unregister(&mut self, key: isize) {
        self.targets.remove(&key);
        self.queue.retain(|request| request.hwnd.as_isize() != key);
        if self.targets.is_empty() {
            WORK.notify_all();
        }
    }

    fn is_current(&self, key: isize, generation: u64) -> bool {
        self.targets
            .get(&key)
            .is_some_and(|target| target.generation == generation)
    }

    fn notification_failed(&mut self, key: isize, generation: u64) {
        if self.is_current(key, generation) {
            self.unregister(key);
        }
    }

    fn enqueue(
        &mut self,
        hwnd: HWND,
        reply_message: u32,
        id: String,
        path: String,
        max_edge: Option<u32>,
        start: fn() -> std::io::Result<()>,
    ) -> Result<(), String> {
        if id.len() > MAX_REPLY_ID_BYTES {
            return Err("Preview request identifier is too long.".into());
        }
        if path.len() > MAX_PATH_BYTES {
            return Err("Preview image path is too long.".into());
        }
        let target = self
            .targets
            .get_mut(&(hwnd.0 as isize))
            .ok_or_else(|| "Preview target is no longer available.".to_string())?;
        if target.outstanding >= MAX_PENDING_PREVIEWS || self.queue.len() >= MAX_PENDING_PREVIEWS {
            return Err("Too many image previews are waiting.".into());
        }
        // Check demand and retirement under the queue lock. If one worker
        // is still available a failed attempt to add another can wait.
        if self.workers < PREVIEW_WORKERS && self.queue.len() >= self.waiting {
            match start() {
                Ok(()) => self.workers += 1,
                Err(_) if self.workers == 0 => return Err("Image preview is unavailable.".into()),
                Err(_) => {}
            }
        }
        target.outstanding += 1;
        self.queue.push_back(PreviewRequest {
            hwnd: SendHwnd(hwnd),
            generation: target.generation,
            reply_message,
            id,
            path,
            max_edge,
        });
        Ok(())
    }

    fn complete(&mut self, key: isize, generation: u64, reply: PendingReply) -> bool {
        let Some(target) = self
            .targets
            .get_mut(&key)
            .filter(|t| t.generation == generation)
        else {
            return false;
        };
        // One posted message drains the entire batch.
        let notify = target.replies.scripts.is_empty();
        target.replies.push(reply, MAX_PENDING_REPLY_BYTES);
        notify
    }

    fn take(&mut self, key: isize) -> Vec<PendingReply> {
        let Some(target) = self.targets.get_mut(&key) else {
            return Vec::new();
        };
        let replies = std::mem::take(&mut target.replies);
        target.outstanding -= replies.scripts.len();
        replies.scripts
    }
}

static STATE: LazyLock<Mutex<PreviewState>> = LazyLock::new(|| Mutex::new(PreviewState::default()));
static WORK: Condvar = Condvar::new();

fn state() -> MutexGuard<'static, PreviewState> {
    STATE.lock().unwrap_or_else(|error| error.into_inner())
}

pub(crate) fn register_async_target(hwnd: HWND) {
    state().register(hwnd.0 as isize);
}

pub(crate) fn unregister_async_target(hwnd: HWND) {
    state().unregister(hwnd.0 as isize);
}

pub(crate) fn request_async_preview(
    hwnd: HWND,
    reply_message: u32,
    id: String,
    path: String,
    max_edge: Option<u32>,
) -> Result<(), String> {
    if id.is_empty() {
        return Ok(());
    }
    state().enqueue(hwnd, reply_message, id, path, max_edge, || {
        crate::bg_thread::spawn_named("sgt-image-preview".into(), preview_worker).map(drop)
    })?;
    WORK.notify_one();
    Ok(())
}

pub(crate) fn take_async_replies(hwnd: HWND) -> Vec<String> {
    let replies = state().take(hwnd.0 as isize);
    replies.into_iter().map(|reply| reply.script).collect()
}

fn next_request() -> Option<PreviewRequest> {
    let mut state = state();
    loop {
        if let Some(request) = state.queue.pop_front() {
            return Some(request);
        }
        if state.targets.is_empty() {
            state.workers -= 1;
            return None;
        }
        state.waiting += 1;
        state = WORK.wait(state).unwrap_or_else(|error| error.into_inner());
        state.waiting -= 1;
    }
}

fn preview_worker() {
    // Keep the imaging apartment warm only while a preview window is open.
    let _com =
        crate::com_scope::ComScope::enter(windows::Win32::System::Com::COINIT_MULTITHREADED).ok();
    while let Some(request) = next_request() {
        let key = request.hwnd.as_isize();
        let generation = request.generation;
        // Removal and dequeue are synchronized. The window can still close
        // while we decode or construct a large reply.
        let result = read_image_preview(&request.path, request.max_edge).ok();
        if !state().is_current(key, generation) {
            continue;
        }
        let reply = PendingReply::new(request.id, result);
        if !state().complete(key, generation, reply) {
            continue;
        }
        if unsafe {
            PostMessageW(
                Some(request.hwnd.0),
                request.reply_message,
                WPARAM(0),
                LPARAM(0),
            )
        }
        .is_err()
        {
            state().notification_failed(key, generation);
        }
    }
}

#[cfg(test)]
mod tests;
