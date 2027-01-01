//! Runs the music engine for as long as the DJ window is open.
//!
//! ```text
//!  page ── orders ──► engine thread ── commands ──► worker
//!  page ◄── news ──── window thread ◄── events ──── worker
//! ```
//!
//! The page asks for every block of music itself, so a page that stops listening also
//! stops the work.

use std::collections::VecDeque;
use std::ffi::OsStr;
use std::io::{BufReader, Read as _};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use base64::Engine as _;
use serde::Deserialize;
use serde_json::{Value, json};
use sgt_live_music_protocol::{self as protocol, BLOCK_MS, Command, Event};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use crate::component_registry::ai_worker::launch::{Launch, Waiting};
use crate::component_registry::install_notice::notify_install_failed;
use crate::component_registry::live_music::WORKER;
use crate::component_registry::local_asr::{Runtime, processor_is_able};
use crate::process_job::{Input, OwnedProcess};
use crate::win_types::SendHwnd;

/// A healthy worker is ready after 4 to 6 seconds. The first start on a graphics card
/// can take much longer.
const START_LIMIT: Duration = Duration::from_secs(150);
/// A graphics card that needs more of the time than this gets no second chance.
const MOST_OF_THE_TIME: f32 = 0.9;

/// What the page asks for. Everything but `get` goes to the worker as it is.
#[derive(Deserialize)]
#[serde(untagged)]
enum Order {
    Worker(Command),
    Page(PageOrder),
}

#[derive(Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
enum PageOrder {
    /// Have the engine ready.
    Get,
    /// The music keeps running out.
    Hurry,
}

enum Note {
    Order(Order),
    /// What the worker with this number said.
    Worker(u32, std::io::Result<Event>),
    WindowClosed,
}

/// News for the page, until the window thread hands them over.
struct Outbox {
    hwnd: SendHwnd,
    message: u32,
    waiting: Mutex<VecDeque<Value>>,
}

impl Outbox {
    fn tell(&self, news: Value) {
        self.waiting
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push_back(news);
        // SAFETY: Posting to a window that is gone only fails.
        unsafe {
            let _ = PostMessageW(Some(self.hwnd.0), self.message, WPARAM(0), LPARAM(0));
        }
    }

    fn take(&self) -> Vec<Value> {
        self.waiting
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .drain(..)
            .collect()
    }
}

/// The window's end. Dropping it stops downloads and the worker.
pub(super) struct Music {
    outbox: Arc<Outbox>,
    notes: Sender<Note>,
    cancelled: Arc<AtomicBool>,
}

impl Music {
    /// `message` is posted to the window whenever there is news.
    pub(super) fn open(hwnd: SendHwnd, message: u32) -> Result<Self> {
        let outbox = Arc::new(Outbox {
            hwnd,
            message,
            waiting: Mutex::default(),
        });
        let (notes, todo) = mpsc::channel();
        let cancelled = Arc::new(AtomicBool::new(false));
        let mut host = Host {
            outbox: Arc::clone(&outbox),
            notes: notes.clone(),
            cancelled: Arc::clone(&cancelled),
            runtime: Runtime::for_this_pc(),
            running: None,
            started: 0,
        };
        crate::bg_thread::spawn_named("sgt-dj-music".into(), move || {
            // An installed engine gets ready while the listener still looks around.
            if WORKER.is_installed() {
                host.start();
            }
            host.serve(&todo);
        })
        .context("start the music thread")?;
        Ok(Self {
            outbox,
            notes,
            cancelled,
        })
    }

    pub(super) fn news(&self) -> Vec<Value> {
        self.outbox.take()
    }

    /// Takes a message of the page. False when it is not about music.
    pub(super) fn obey(&self, message: &str) -> bool {
        let Ok(order) = serde_json::from_str(message) else {
            return false;
        };
        self.notes.send(Note::Order(order)).is_ok()
    }
}

impl Drop for Music {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Release);
        let _ = self.notes.send(Note::WindowClosed);
    }
}

struct Running {
    number: u32,
    _child: OwnedProcess,
    commands: Input,
    progress: Progress,
}

enum Progress {
    /// It must say that it is ready before this moment.
    Starting(Instant),
    /// How long one block takes it, in milliseconds.
    Ready(f32),
}

struct Host {
    outbox: Arc<Outbox>,
    notes: Sender<Note>,
    cancelled: Arc<AtomicBool>,
    runtime: Runtime,
    running: Option<Running>,
    started: u32,
}

impl Host {
    fn serve(&mut self, todo: &Receiver<Note>) {
        while let Some(note) = self.next(todo) {
            match note {
                Note::Order(Order::Page(PageOrder::Get)) => {
                    match self.running.as_ref().map(|running| &running.progress) {
                        None => self.start(),
                        Some(Progress::Starting(_)) => self.tell_starting(),
                        Some(Progress::Ready(block_ms)) => self.tell_ready(*block_ms),
                    }
                }
                Note::Order(Order::Page(PageOrder::Hurry)) => {
                    // Something else, such as a game, may keep the graphics card busy.
                    if self.change_to_processor() {
                        self.start();
                    }
                }
                Note::Order(Order::Worker(command)) => {
                    if let Some(running) = &mut self.running
                        && let Err(error) = protocol::write_command(&mut running.commands, &command)
                    {
                        self.recover(&error.into());
                    }
                }
                Note::Worker(number, event) if self.is_running(number) => match event {
                    Ok(event) => self.hear(event),
                    Err(error) => self.recover(&error.into()),
                },
                Note::Worker(..) => {}
                Note::WindowClosed => return,
            }
        }
    }

    /// Waits for the next note, and for a starting worker not forever.
    fn next(&mut self, todo: &Receiver<Note>) -> Option<Note> {
        loop {
            let Some(Running {
                progress: Progress::Starting(limit),
                ..
            }) = &self.running
            else {
                return todo.recv().ok();
            };
            match todo.recv_timeout(limit.saturating_duration_since(Instant::now())) {
                Ok(note) => return Some(note),
                Err(RecvTimeoutError::Disconnected) => return None,
                Err(RecvTimeoutError::Timeout) => {
                    self.recover(&anyhow::anyhow!("the music engine did not get ready"));
                }
            }
        }
    }

    fn is_running(&self, number: u32) -> bool {
        self.running
            .as_ref()
            .is_some_and(|running| running.number == number)
    }

    fn hear(&mut self, event: Event) {
        match event {
            Event::Ready { block_ms } => {
                let busy = block_ms / BLOCK_MS as f32;
                let runtime = self.runtime.id();
                crate::log_info!(
                    "[PromptDJ] music engine ready: {block_ms:.0} ms a block with {runtime}"
                );
                if busy > MOST_OF_THE_TIME && self.change_to_processor() {
                    return self.start();
                }
                if let Some(running) = &mut self.running {
                    running.progress = Progress::Ready(block_ms);
                }
                self.tell_ready(block_ms);
            }
            Event::Music { take, sound } => {
                let sound = base64::engine::general_purpose::STANDARD.encode(sound);
                self.outbox
                    .tell(json!({ "type": "dj-music", "take": take, "sound": sound }));
            }
            Event::Failed { message } => self.recover(&anyhow::anyhow!(message)),
        }
    }

    /// Starts the engine again on the processor if a graphics card let it down, and
    /// otherwise leaves it to the listener to try again.
    fn recover(&mut self, error: &anyhow::Error) {
        self.running = None;
        if self.cancelled.load(Ordering::Acquire) {
            return;
        }
        crate::log_info!("[PromptDJ] music engine stopped: {error:#}");
        if self.change_to_processor() {
            self.start();
        } else {
            self.tell(json!({ "state": "failed" }));
        }
    }

    fn change_to_processor(&mut self) -> bool {
        let changes = self.runtime == Runtime::Graphics && processor_is_able();
        if changes {
            self.runtime = Runtime::Processor;
            crate::log_info!("[PromptDJ] the processor makes the music from now on");
        }
        changes
    }

    fn start(&mut self) {
        self.running = None;
        self.tell_starting();
        let launch = match self.download() {
            Ok(launch) => Arc::new(launch),
            Err(error) => {
                notify_install_failed(engine_name(), &error, &self.cancelled);
                return self.tell(json!({ "state": "failed" }));
            }
        };
        self.tell_starting();
        // Without internet the other runtime may have to do.
        self.runtime = launch.runtime();
        match self.launch(&launch) {
            Ok(running) => self.running = Some(running),
            Err(error) => self.recover(&error),
        }
    }

    fn download(&self) -> Result<Launch> {
        let _activity = crate::install_activity::register(Arc::clone(&self.cancelled))?;
        let shown = std::cell::Cell::new(None);
        let waiting = Waiting {
            name: engine_name(),
            failed: |part| format!("{part} install failed"),
            progress: &|done, total| {
                let percent = done.saturating_mul(100) / total.max(1);
                if shown.replace(Some(percent)) != Some(percent) {
                    self.tell(json!({ "state": "getting", "percent": percent }));
                }
            },
        };
        Launch::ensure(&WORKER, self.runtime, &self.cancelled, &waiting)
    }

    fn launch(&mut self, launch: &Arc<Launch>) -> Result<Running> {
        let arguments = [
            OsStr::new("--runtime"),
            launch.runtime_dir().as_os_str(),
            OsStr::new("--models"),
            launch.model_dir().as_os_str(),
        ];
        let mut child = launch.spawn(arguments, &self.cancelled)?;
        let (Some(commands), Some(events), Some(words)) =
            (child.take_stdin(), child.take_stdout(), child.take_stderr())
        else {
            bail!("the music engine has no pipes");
        };
        child.resume()?;
        self.started += 1;
        let (number, notes) = (self.started, self.notes.clone());
        crate::bg_thread::spawn_named("sgt-dj-events".into(), move || {
            let mut events = BufReader::new(events);
            loop {
                let event = protocol::read_event(&mut events);
                let ended = event.is_err();
                if notes.send(Note::Worker(number, event)).is_err() || ended {
                    return;
                }
            }
        })
        .context("listen to the music engine")?;
        crate::bg_thread::spawn_named("sgt-dj-words".into(), move || log_words(words))
            .context("read the music engine's log")?;
        crate::log_info!("[PromptDJ] music engine {} started", launch.version());
        Ok(Running {
            number,
            _child: child,
            commands,
            progress: Progress::Starting(Instant::now() + START_LIMIT),
        })
    }

    fn tell_starting(&self) {
        self.tell(json!({ "state": "starting" }));
    }

    fn tell_ready(&self, block_ms: f32) {
        self.tell(json!({ "state": "ready", "blockMs": block_ms }));
    }

    fn tell(&self, mut engine: Value) {
        engine["type"] = "dj-engine".into();
        self.outbox.tell(engine);
    }
}

/// Passes on the worker's few lines, which hold no text of the listener.
fn log_words(words: crate::process_job::Output) {
    use std::io::BufRead as _;
    // A broken worker must not fill the log.
    for line in BufReader::new(words.take(64 * 1024)).lines() {
        let Ok(line) = line else { return };
        crate::log_info!("[PromptDJ] {line}");
    }
}

pub(super) fn engine_name() -> &'static str {
    crate::gui::locale::LocaleText::get(&crate::user_failure::ui_language())
        .auxiliary
        .managed_tools
        .tool_prompt_dj_engine
}

#[cfg(test)]
#[path = "music_tests.rs"]
mod tests;
