//! Thread-local correlation context and allowlisted trace logging routed to [`HostRuntime`].

use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use anyhow::Result;
use serde_json::Value;

use crate::host::HostRuntime;

/// Correlation metadata carried across session threads and queued work.
#[derive(Clone)]
pub struct Context {
    session: usize,
    text: bool,
    turn: usize,
    since: Instant,
    batch: usize,
    runtime: Arc<dyn HostRuntime>,
}

impl Context {
    pub fn session_id(&self) -> usize {
        self.session
    }

    pub fn turn(&self) -> usize {
        self.turn
    }

    pub fn batch(&self) -> usize {
        self.batch
    }

    pub fn elapsed_ms(&self) -> u64 {
        self.since.elapsed().as_millis() as u64
    }
}

thread_local! {
    static CURRENT: RefCell<Option<Context>> = const { RefCell::new(None) };
}

/// Emit one structured trace event bound to the current thread's [`Context`].
#[macro_export]
macro_rules! trace_event {
    ($($arg:tt)*) => {
        $crate::trace::record(format_args!($($arg)*))
    };
}

pub fn record(fields: std::fmt::Arguments<'_>) {
    CURRENT.with(|cell| {
        if let Some(ctx) = cell.borrow().as_ref() {
            let elapsed_ms = ctx.since.elapsed().as_millis() as u64;
            let text = fields.to_string();
            let line = format!(
                "[Control] session={}-{} turn={} elapsed_ms={elapsed_ms} batch={} {text}",
                std::process::id(),
                ctx.session,
                ctx.turn,
                ctx.batch
            );
            ctx.runtime.log(&line);
            if ctx.text && !text.starts_with("event=text ") && !text.starts_with("event=orb_state ")
            {
                ctx.runtime.emit_capture_json(
                    ctx.turn,
                    elapsed_ms,
                    ctx.batch,
                    "trace",
                    &Value::String(text),
                );
            }
        }
    });
}

/// Run `body` inside a fresh tracing session bound to `runtime`.
pub fn session<T>(runtime: Arc<dyn HostRuntime>, body: impl FnOnce() -> Result<T>) -> Result<T> {
    if !cfg!(any(debug_assertions, test)) && !runtime.verbose_logging() {
        return body();
    }
    static NEXT: AtomicUsize = AtomicUsize::new(1);
    let session_id = NEXT.fetch_add(1, Ordering::Relaxed);
    let started = Instant::now();
    let text = runtime.text_diagnostics_enabled();
    let previous = CURRENT.with(|cell| {
        cell.replace(Some(Context {
            session: session_id,
            text,
            turn: 0,
            since: started,
            batch: 0,
            runtime,
        }))
    });
    record(format_args!("event=start text={text}"));
    let result = body();
    record(format_args!(
        "event=end ok={} duration_ms={}",
        result.is_ok(),
        started.elapsed().as_millis()
    ));
    CURRENT.with(|cell| cell.replace(previous));
    result
}

/// Advance the active turn counter once per utterance or typed command.
pub fn input(source: &'static str) {
    CURRENT.with(|cell| {
        if let Some(ctx) = cell.borrow_mut().as_mut() {
            ctx.turn += 1;
            ctx.since = Instant::now();
        }
    });
    record(format_args!("event=input source={source}"));
}

/// Snapshot the current thread's context to hand to a spawned worker.
pub fn here() -> Option<Context> {
    CURRENT.with(|cell| cell.borrow().clone())
}

/// Wrap `work` so it executes under the caller's current [`Context`].
pub fn carried<T>(work: impl FnOnce() -> T) -> impl FnOnce() -> T {
    let context = here();
    move || {
        enter(context);
        work()
    }
}

/// Spawn a thread that inherits the caller's current [`Context`].
pub fn spawn<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) {
    std::thread::spawn(carried(work));
}

/// Assign a new batch ID derived from the current session context.
pub fn batch(tool: &str) -> Option<Context> {
    static NEXT: AtomicUsize = AtomicUsize::new(1);
    let mut ctx = here()?;
    ctx.batch = NEXT.fetch_add(1, Ordering::Relaxed);
    let previous = CURRENT.with(|cell| cell.replace(Some(ctx.clone())));
    record(format_args!("event=queued tool={}", tool_name(tool)));
    CURRENT.with(|cell| cell.replace(previous));
    Some(ctx)
}

/// Install `context` as the active context for the current thread.
pub fn enter(context: Option<Context>) {
    CURRENT.with(|cell| {
        cell.replace(context);
    });
}

/// Measure and trace the wall-clock duration of `work`.
pub fn timed<T>(what: &'static str, work: impl FnOnce() -> T) -> T {
    let started = Instant::now();
    let result = work();
    record(format_args!(
        "event=timed what={what} duration_ms={}",
        started.elapsed().as_millis()
    ));
    result
}

/// Allowlisted status label for trace emission.
pub fn status(body: &Value) -> &str {
    match body["status"].as_str() {
        Some(s @ ("done" | "stopped" | "problem" | "needs_user" | "skipped" | "unverified")) => s,
        _ => "unknown",
    }
}

/// Allowlisted tool label so arbitrary model strings never reach the log.
pub fn tool_name(name: &str) -> &str {
    match name {
        "act" | "keep_scrolling" | "watch" | "recall_history" | "end_session" | "do" | "batch"
        | "look" | "read" | "run_program" | "run_command" | "files" | "window" | "clipboard"
        | "native" | "open_url" | "system" | "search" | "playback" | "show" | "reflex"
        | "project" | "think" | "auto" => name,
        _ => "unknown",
    }
}

pub fn is_capturing() -> bool {
    CURRENT.with(|cell| cell.borrow().as_ref().is_some_and(|ctx| ctx.text))
}

/// Emit conversation text when isolated text diagnostics are enabled.
pub fn text(source: &'static str, words: &str) {
    if words.is_empty() {
        return;
    }
    let captured = CURRENT.with(|cell| {
        cell.borrow().as_ref().filter(|ctx| ctx.text).map(|ctx| {
            (
                Arc::clone(&ctx.runtime),
                ctx.turn,
                ctx.since.elapsed().as_millis() as u64,
                ctx.batch,
            )
        })
    });
    if let Some((runtime, turn, elapsed_ms, batch)) = captured {
        let (sample, truncated) = excerpt(words);
        record(format_args!(
            "event=text source={source} truncated={truncated} value={sample:?}"
        ));
        runtime.emit_capture_json(
            turn,
            elapsed_ms,
            batch,
            "text",
            &serde_json::json!({ "source": source, "value": words }),
        );
    }
}

/// Emit a structured event into the host's diagnostic capture sink.
pub fn capture_json(kind: &str, payload: Value) {
    CURRENT.with(|cell| {
        if let Some(ctx) = cell.borrow().as_ref()
            && ctx.text
        {
            ctx.runtime.emit_capture_json(
                ctx.turn,
                ctx.since.elapsed().as_millis() as u64,
                ctx.batch,
                kind,
                &payload,
            );
        }
    });
}

/// Emit a JPEG screenshot frame into the host's diagnostic capture sink.
pub fn capture_frame(source: &str, jpeg: &[u8], notes: Option<&str>) {
    CURRENT.with(|cell| {
        if let Some(ctx) = cell.borrow().as_ref()
            && ctx.text
        {
            ctx.runtime.emit_capture_frame(
                ctx.turn,
                ctx.since.elapsed().as_millis() as u64,
                ctx.batch,
                source,
                jpeg,
                notes,
            );
        }
    });
}

fn excerpt(words: &str) -> (&str, bool) {
    match words.char_indices().nth(2048) {
        Some((end, _)) => (&words[..end], true),
        None => (words, false),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;
    use crate::types::{HostCapabilities, ModelCatalog};

    struct TestRuntime {
        logs: Mutex<Vec<String>>,
        caps: HostCapabilities,
        catalog: ModelCatalog,
    }

    impl HostRuntime for TestRuntime {
        fn capabilities(&self) -> &HostCapabilities {
            &self.caps
        }
        fn catalog(&self) -> &ModelCatalog {
            &self.catalog
        }
        fn api_key(&self, _provider: &str) -> Option<String> {
            None
        }
        fn ui_language(&self) -> String {
            "en".to_string()
        }
        fn log(&self, line: &str) {
            self.logs.lock().unwrap().push(line.to_string());
        }
    }

    #[test]
    fn only_allowlisted_names_and_statuses_reach_the_log() {
        for name in ["act", "do", "read", "auto", "show", "run_command"] {
            assert_eq!(tool_name(name), name);
        }
        assert_eq!(tool_name("arbitrary"), "unknown");
        assert_eq!(status(&serde_json::json!({"status": "done"})), "done");
        assert_eq!(status(&serde_json::json!({"status": "other"})), "unknown");
    }

    #[test]
    fn a_thread_that_takes_over_work_keeps_its_turn() {
        let rt = Arc::new(TestRuntime {
            logs: Mutex::new(Vec::new()),
            caps: HostCapabilities::default(),
            catalog: ModelCatalog::default(),
        });
        session(rt.clone(), || {
            input("voice");
            let ctx = here().unwrap();
            let session_id = ctx.session_id();
            let turn = ctx.turn();
            std::thread::spawn(carried(move || {
                let inner = here().unwrap();
                assert_eq!((inner.session_id(), inner.turn()), (session_id, turn));
                trace_event!("event=worker_ok");
            }))
            .join()
            .unwrap();
            Ok(())
        })
        .unwrap();
        let logs = rt.logs.lock().unwrap();
        assert!(logs.iter().any(|l| l.contains("event=worker_ok")));
        assert!(logs.iter().any(|l| l.contains("event=input source=voice")));
    }
}
