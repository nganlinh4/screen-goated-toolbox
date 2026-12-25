//! Correlate the conversation, background decisions and queued work without
//! persisting screen contents, model arguments or the test diary.
mod capture;

use std::cell::Cell;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

#[derive(Clone, Copy)]
pub(super) struct Context {
    session: usize,
    text: bool,
    turn: usize,
    since: Instant,
    batch: usize,
}

thread_local! {
    static CURRENT: Cell<Option<Context>> = const { Cell::new(None) };
}

macro_rules! event {
    ($($arg:tt)*) => {
        $crate::overlay::computer_control::trace::record(format_args!($($arg)*))
    };
}
pub(super) use event;

pub(super) fn record(fields: std::fmt::Arguments<'_>) {
    if let Some(ctx) = CURRENT.get() {
        let elapsed_ms = ctx.since.elapsed().as_millis() as u64;
        let text = fields.to_string();
        let line = format!(
            "[Control] session={}-{} turn={} elapsed_ms={elapsed_ms} batch={} {text}",
            std::process::id(),
            ctx.session,
            ctx.turn,
            ctx.batch
        );
        // The existing asynchronous, bounded log. Avoid console I/O on the audio loop.
        crate::debug_log::log_debug(&line);
        if ctx.text && !text.starts_with("event=text ") && !text.starts_with("event=orb_state ") {
            capture::record_json(
                ctx.turn,
                elapsed_ms,
                ctx.batch,
                "trace",
                serde_json::Value::String(text),
            );
        }
    }
}

pub(super) fn session(run: impl FnOnce() -> anyhow::Result<()>) -> anyhow::Result<()> {
    if !cfg!(any(debug_assertions, test)) && !crate::debug_log::diagnostics::verbose_enabled() {
        return run();
    }
    static NEXT: AtomicUsize = AtomicUsize::new(1);
    let session_id = NEXT.fetch_add(1, Ordering::Relaxed);
    let started = Instant::now();
    let text = text_enabled();
    let capture_guard = capture::begin_session(text, session_id);
    let previous = CURRENT.replace(Some(Context {
        session: session_id,
        text,
        turn: 0,
        since: started,
        batch: 0,
    }));
    if let Some((ref dir, _)) = capture_guard {
        event!("event=start text={text} capture_dir={:?}", dir.display());
    } else {
        event!("event=start text={text}");
    }
    let result = run();
    event!(
        "event=end ok={} duration_ms={}",
        result.is_ok(),
        started.elapsed().as_millis()
    );
    drop(capture_guard);
    CURRENT.set(previous);
    result
}

/// Advance once per utterance, not once per streaming transcript fragment.
pub(super) fn input(source: &'static str) {
    if let Some(mut ctx) = CURRENT.get() {
        ctx.turn += 1;
        ctx.since = Instant::now();
        CURRENT.set(Some(ctx));
        event!("event=input source={source}");
    }
}

/// The turn this thread works for, to hand on to a thread that outlives it.
pub(super) fn here() -> Option<Context> {
    CURRENT.get()
}

/// The same for a thread that ends before this one goes on.
pub(super) fn carried<T>(work: impl FnOnce() -> T) -> impl FnOnce() -> T {
    let context = here();
    move || {
        CURRENT.set(context);
        work()
    }
}

/// Snapshot the originating turn before a newer request can interrupt it.
pub(super) fn spawn<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) {
    std::thread::spawn(carried(work));
}

pub(super) fn batch(tool: &str) -> Option<Context> {
    static NEXT: AtomicUsize = AtomicUsize::new(1);
    let mut ctx = CURRENT.get()?;
    ctx.batch = NEXT.fetch_add(1, Ordering::Relaxed);
    let previous = CURRENT.replace(Some(ctx));
    event!("event=queued tool={}", tool_name(tool));
    CURRENT.set(previous);
    Some(ctx)
}

pub(super) fn enter(context: Option<Context>) {
    CURRENT.set(context);
}

/// Record how long `work` took, such as copying the screen.
pub(super) fn timed<T>(what: &'static str, work: impl FnOnce() -> T) -> T {
    let started = Instant::now();
    let result = work();
    event!(
        "event=timed what={what} duration_ms={}",
        started.elapsed().as_millis()
    );
    result
}

pub(super) fn status(body: &serde_json::Value) -> &str {
    match body["status"].as_str() {
        Some(s @ ("done" | "stopped" | "problem" | "needs_user" | "skipped" | "unverified")) => s,
        _ => "unknown",
    }
}

// Never echo an arbitrary name supplied by a model into the log.
pub(super) fn tool_name(name: &str) -> &str {
    match name {
        "act" | "keep_scrolling" | "watch" | "recall_history" | "end_session" | "do" | "batch"
        | "look" | "read" | "run_command" | "files" | "window" | "clipboard" | "open_url"
        | "system" | "search" | "playback" | "show" | "reflex" | "project" => name,
        _ => "unknown",
    }
}

fn text_enabled() -> bool {
    allow_text(
        cfg!(debug_assertions),
        crate::paths::runtime_state_root().is_some(),
        std::env::var("SGT_CONTROL_TEXT_DIAGNOSTICS")
            .ok()
            .as_deref(),
    )
}

fn allow_text(debug: bool, isolated: bool, setting: Option<&str>) -> bool {
    debug && isolated && setting == Some("1")
}

/// Only conversation text, explicitly requested for one isolated debug run.
/// Debug quoting keeps control characters and embedded newlines on one line.
pub(super) fn text(source: &'static str, words: &str) {
    if !words.is_empty() && CURRENT.get().is_some_and(|ctx| ctx.text) {
        let (sample, truncated) = excerpt(words);
        event!("event=text source={source} truncated={truncated} value={sample:?}");
        capture_json(
            "text",
            serde_json::json!({ "source": source, "value": words }),
        );
    }
}

/// Whether isolated diagnostic capture is active on the current thread.
pub(super) fn is_capturing() -> bool {
    CURRENT.get().is_some_and(|ctx| ctx.text)
}

/// Record a structured event into the isolated debug capture `events.jsonl`.
pub(super) fn capture_json(kind: &str, payload: serde_json::Value) {
    if let Some(ctx) = CURRENT.get()
        && ctx.text
    {
        capture::record_json(
            ctx.turn,
            ctx.since.elapsed().as_millis() as u64,
            ctx.batch,
            kind,
            payload,
        );
    }
}

/// Save an exact sent JPEG (and optional paired screen notes) into the isolated
/// debug capture folder.
pub(super) fn capture_frame(source: &str, jpeg: &[u8], notes: Option<&str>) {
    if let Some(ctx) = CURRENT.get()
        && ctx.text
    {
        capture::record_frame(
            ctx.turn,
            ctx.since.elapsed().as_millis() as u64,
            ctx.batch,
            source,
            jpeg,
            notes,
        );
    }
}

fn excerpt(words: &str) -> (&str, bool) {
    match words.char_indices().nth(2048) {
        Some((end, _)) => (&words[..end], true),
        None => (words, false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_names_and_states_of_our_own_reach_the_log() {
        for name in ["act", "keep_scrolling", "recall_history", "do", "show"] {
            assert_eq!(tool_name(name), name);
        }
        assert_eq!(tool_name("made up"), "unknown");
        assert_eq!(status(&serde_json::json!({"status": "done"})), "done");
        assert_eq!(status(&serde_json::json!({"status": "made up"})), "unknown");
    }

    #[test]
    fn a_thread_that_takes_over_work_keeps_its_turn() {
        CURRENT.set(Some(Context {
            session: 7,
            text: false,
            turn: 3,
            since: Instant::now(),
            batch: 0,
        }));
        let handed_on = here();
        std::thread::spawn(move || {
            assert!(here().is_none());
            enter(handed_on);
            assert_eq!(here().map(|ctx| (ctx.session, ctx.turn)), Some((7, 3)));
        })
        .join()
        .unwrap();
        CURRENT.set(None);
    }
}
