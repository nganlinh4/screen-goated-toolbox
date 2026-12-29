//! Session-bound automatic insertion. Provider polling never waits for editor I/O.

mod admission;
mod capture;
mod diagnostics;
mod editor;
mod handoff;
mod policy;
#[cfg(test)]
mod policy_tests;
mod routing;
mod target;
mod user_input;

use std::collections::VecDeque;
use std::sync::{
    Arc, Condvar, LazyLock, Mutex,
    atomic::{AtomicBool, AtomicU64, Ordering},
};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::COINIT_MULTITHREADED;
use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

use capture::{PasteStop, report_failure, report_unavailable};
use policy::{Event, Policy};
use target::Target;
static NEXT_SESSION_ID: AtomicU64 = AtomicU64::new(0);
static SESSION_GATE: LazyLock<admission::Gate> = LazyLock::new(admission::Gate::default);
static INPUT_LEASE: Mutex<()> = Mutex::new(());
const MAX_EVENTS: usize = 128;
const MAX_TEXT_BYTES: usize = 128 * 1024;

#[derive(Default)]
struct Mailbox {
    received: u64,
    queue: VecDeque<Event>,
    accepting: bool,
    done: bool,
    overflow: bool,
    draining: bool,
    expired: bool,
    capture_pending: bool,
}

#[derive(Default)]
struct Shared {
    generation: u64,
    state: Mutex<Mailbox>,
    changed: Condvar,
    abort: Arc<AtomicBool>,
    failure_reported: AtomicBool,
}

/// One owner per preset audio session; disabled auto-paste allocates no worker.
pub(crate) struct StreamingAutoPaste {
    shared: Option<Arc<Shared>>,
}

impl StreamingAutoPaste {
    #[cfg(test)]
    pub(crate) fn new(enabled: bool, abort: Arc<AtomicBool>) -> Self {
        if !enabled {
            return Self { shared: None };
        }
        let target = unsafe { GetForegroundWindow() };
        Self::for_recording(enabled, abort, Some(target))
    }

    pub(crate) fn for_recording(
        enabled: bool,
        abort: Arc<AtomicBool>,
        target: Option<HWND>,
    ) -> Self {
        if !enabled || abort.load(Ordering::SeqCst) {
            return Self { shared: None };
        }
        let Some(foreground) = target.and_then(capture::WindowIdentity::capture) else {
            report_unavailable(&abort, PasteStop::NoTextField);
            return Self { shared: None };
        };
        let generation = NEXT_SESSION_ID.fetch_add(1, Ordering::SeqCst) + 1;
        let Some(ticket) = SESSION_GATE.reserve(generation, &abort) else {
            crate::log_info!("[AutoPaste] suspended reason=worker_capacity_or_cancelled");
            report_unavailable(&abort, PasteStop::Interrupted);
            return Self { shared: None };
        };
        let shared = Arc::new(Shared {
            generation,
            abort: abort.clone(),
            ..Default::default()
        });
        {
            let mut state = shared.state.lock().unwrap();
            state.accepting = true;
            state.capture_pending = true;
        }
        let worker_shared = shared.clone();
        let capture_deadline = Instant::now() + Duration::from_secs(2);
        let monitor_shared = shared.clone();
        if std::thread::Builder::new()
            .name("preset-capture-watchdog".into())
            .spawn(move || capture::monitor(monitor_shared, capture_deadline))
            .is_err()
        {
            report_failure(&shared, PasteStop::Interrupted);
            return Self { shared: None };
        }
        if std::thread::Builder::new()
            .name("preset-auto-paste".into())
            .spawn(move || {
                let _ticket = ticket;
                let _completion = Completion(worker_shared.clone());
                if let Ok(_com) = crate::com_scope::ComScope::enter_strict(COINIT_MULTITHREADED) {
                    run_worker(
                        &worker_shared,
                        generation,
                        abort,
                        foreground,
                        &_ticket,
                        capture_deadline,
                    );
                } else {
                    report_failure(&worker_shared, PasteStop::Interrupted);
                }
            })
            .is_err()
        {
            {
                let mut state = shared.state.lock().unwrap();
                state.done = true;
                state.accepting = false;
                shared.changed.notify_all();
            }
            report_failure(&shared, PasteStop::Interrupted);
            return Self { shared: None };
        }
        Self {
            shared: Some(shared),
        }
    }

    pub(crate) fn interim(&self, text: &str) {
        self.enqueue(Event::Interim(text.to_owned()));
    }
    pub(crate) fn final_text(&self, text: &str) {
        self.enqueue(Event::Final(text.to_owned()));
    }

    pub(crate) fn begin_drain(&self) {
        if let Some(shared) = &self.shared {
            let mut state = shared.state.lock().unwrap();
            state.draining = true;
            state
                .queue
                .retain(|event| !matches!(event, Event::Interim(_)));
        }
    }

    fn enqueue(&self, event: Event) {
        let Some(shared) = &self.shared else {
            return;
        };
        let mut state = shared.state.lock().unwrap();
        if !state.accepting || state.done {
            return;
        }
        if state.draining && matches!(event, Event::Interim(_)) {
            return;
        }
        state.received += 1;
        diagnostics::received(shared.generation, state.received, &event);
        crate::log_paste_trace!(
            "[AutoPaste] session={} received={} kind={} chars={} queued={}",
            shared.generation,
            state.received,
            event.kind(),
            event.chars(),
            state.queue.len()
        );
        enqueue(&mut state, event);
        let overflow = state.overflow;
        drop(state);
        shared.changed.notify_one();
        if overflow {
            report_failure(shared, PasteStop::TooMuchText);
        }
    }

    pub(crate) fn finish(&self) {
        self.close();
        if let Some(shared) = &self.shared {
            let state = shared.state.lock().unwrap();
            let (mut state, _) = shared
                .changed
                .wait_timeout_while(state, Duration::from_secs(2), |s| !s.done)
                .unwrap();
            if !state.done {
                state.expired = true;
                state.queue.clear();
                drop(state);
                shared.changed.notify_all();
                crate::log_info!("[AutoPaste] suspended reason=finish_deadline");
                report_failure(shared, PasteStop::Interrupted);
            }
        }
    }

    fn close(&self) {
        if let Some(shared) = &self.shared {
            let mut state = shared.state.lock().unwrap();
            if state.accepting {
                state.accepting = false;
                state.queue.push_back(Event::Finish);
                shared.changed.notify_one();
            }
        }
    }
}

fn capture_allowed(now: Instant, deadline: Instant, aborted: bool) -> bool {
    !aborted && now < deadline
}

impl Drop for StreamingAutoPaste {
    fn drop(&mut self) {
        self.close();
    }
}

struct Completion(Arc<Shared>);
impl Drop for Completion {
    fn drop(&mut self) {
        let mut state = self.0.state.lock().unwrap_or_else(|e| e.into_inner());
        state.done = true;
        state.accepting = false;
        state.queue.clear();
        self.0.changed.notify_all();
    }
}

fn run_worker(
    shared: &Shared,
    generation: u64,
    abort: Arc<AtomicBool>,
    foreground: capture::WindowIdentity,
    ticket: &admission::Ticket<'_>,
    capture_deadline: Instant,
) {
    let mut target = {
        let _lease = INPUT_LEASE.lock().unwrap();
        if !capture_allowed(
            Instant::now(),
            capture_deadline,
            abort.load(Ordering::SeqCst),
        ) {
            report_failure(shared, PasteStop::Interrupted);
            return;
        }
        if !foreground.is_current_foreground() {
            report_failure(shared, PasteStop::FocusMoved);
            return;
        }
        let allowed =
            || capture::may_capture(shared, &abort, Some(capture_deadline), Some(foreground));
        match Target::capture_guarded(foreground.hwnd(), &allowed) {
            Ok(target) => target,
            Err(error) => {
                crate::log_info!("[AutoPaste] suspended reason=no_safe_target detail={error:#}");
                report_failure(shared, PasteStop::NoTextField);
                return;
            }
        }
    };
    if !foreground.is_current_foreground() {
        report_failure(shared, PasteStop::FocusMoved);
        return;
    }
    if !capture_allowed(
        Instant::now(),
        capture_deadline,
        abort.load(Ordering::SeqCst),
    ) {
        report_failure(shared, PasteStop::Interrupted);
        return;
    }
    let mut policy = Policy::new(target.replaceable());
    {
        let mut state = shared.state.lock().unwrap();
        if state.overflow || state.expired {
            return;
        }
        state.capture_pending = false;
        shared.changed.notify_all();
    }
    if !ticket.wait(&abort, || shared.state.lock().unwrap().expired) {
        return;
    }
    crate::log_info!(
        "[AutoPaste] session={generation} ready backend={} replaceable={}",
        target.backend(),
        target.replaceable()
    );
    let mut last_interim = Instant::now() - Duration::from_secs(1);
    let mut handoff = false;
    let mut routing = routing::Routing::default();
    let mut settled_target = (0usize, Instant::now());
    let mut dispatched = 0u64;
    loop {
        if handoff {
            std::thread::sleep(Duration::from_millis(10));
        }
        let mut state = shared.state.lock().unwrap();
        if state.queue.is_empty() && !state.overflow && !abort.load(Ordering::SeqCst) {
            state = shared
                .changed
                .wait_timeout(state, Duration::from_millis(50))
                .unwrap()
                .0;
        }
        let cancelled = abort.load(Ordering::SeqCst) || state.overflow;
        if state.expired {
            break;
        }
        // Retain queued speech through a shortcut, without suspending ownership.
        // Ctrl+Backspace is not a character deletion; deliver after release.
        if !cancelled && editor::shortcut_held() {
            drop(state);
            std::thread::sleep(Duration::from_millis(10));
            continue;
        }
        let event = if cancelled {
            Some(Event::Finish)
        } else {
            state.queue.pop_front()
        };
        drop(state);
        let _lease = INPUT_LEASE.lock().unwrap();
        #[cfg(test)]
        if editor::require_test_target(unsafe { GetForegroundWindow() }).is_err() {
            crate::log_info!("[AutoPaste] UI test stopped: foreground left the test process");
            break;
        }
        if !handoff && let Err(error) = target.check() {
            policy.suspend();
            handoff = true;
            routing.detach();
            settled_target = (0, Instant::now());
            crate::log_info!("[AutoPaste] handoff=waiting detail={error:#}");
        }
        if handoff {
            if cancelled || matches!(event, Some(Event::Finish)) {
                break;
            }
            let foreground = unsafe { GetForegroundWindow() };
            if foreground.0 as usize != settled_target.0 {
                settled_target = (foreground.0 as usize, Instant::now());
            }
            if settled_target.1.elapsed() < Duration::from_millis(250) {
                defer_event(shared, event);
                continue;
            }
            let identity = capture::WindowIdentity::capture(foreground);
            let allowed = || capture::may_capture(shared, &abort, None, identity);
            match Target::capture_guarded(foreground, &allowed) {
                Ok(next) => {
                    if !handoff::ready(&next, shared, &abort) {
                        defer_event(shared, event);
                        settled_target = (0, Instant::now());
                        crate::log_info!(
                            "[AutoPaste] session={generation} handoff=candidate_changed queued_speech_retained=true"
                        );
                        continue;
                    }
                    target = next;
                    policy = Policy::new(target.replaceable());
                    handoff = false;
                    crate::log_info!(
                        "[AutoPaste] session={generation} handoff=resumed backend={}",
                        target.backend()
                    );
                }
                _ => {
                    defer_event(shared, event);
                    settled_target.1 = Instant::now();
                    continue;
                }
            }
        }
        let Some(event) = event else {
            continue;
        };
        if matches!(event, Event::Interim(_)) && shared.state.lock().unwrap().draining {
            continue;
        }
        if matches!(event, Event::Interim(_)) && last_interim.elapsed() < Duration::from_millis(100)
        {
            // Keep the newest hypothesis, but never reorder it across a final.
            let mut state = shared.state.lock().unwrap();
            if !matches!(
                state.queue.front(),
                Some(Event::Interim(_) | Event::Final(_) | Event::Finish)
            ) {
                state.queue.push_front(event);
            }
            drop(state);
            drop(_lease);
            std::thread::sleep(Duration::from_millis(10));
            continue;
        }
        if abort.load(Ordering::SeqCst) && !matches!(event, Event::Finish) {
            continue;
        }
        let allowed = || {
            let state = shared.state.lock().unwrap();
            permits(&state, &event, abort.load(Ordering::SeqCst))
        };
        dispatched += 1;
        if target.take_user_touch() {
            // Keep everything typed so far; revise only text typed after it.
            routing.detach();
            policy = Policy::new(true);
            crate::log_info!(
                "[AutoPaste] session={generation} dispatch={dispatched} user_input=detected revisions_restart_at_caret=true"
            );
        }
        let (routed_event, cut) = routing.project(&event);
        if cut != 0 {
            crate::log_paste_trace!(
                "[AutoPaste] session={generation} dispatch={dispatched} handoff=routed source_chars={} destination_chars={}",
                event.chars(),
                routed_event.chars()
            );
        }
        let replacement = policy.plan(&routed_event);
        if let Some(replacement) = &replacement {
            diagnostics::dispatched(
                generation,
                dispatched,
                event.kind(),
                &replacement.old,
                &replacement.new,
            );
        }
        crate::log_paste_trace!(
            "[AutoPaste] session={generation} dispatch={dispatched} kind={} backend={} old_chars={} new_chars={} mutation={}",
            event.kind(),
            target.backend(),
            replacement.as_ref().map_or(0, |r| r.old.chars().count()),
            replacement.as_ref().map_or(0, |r| r.new.chars().count()),
            replacement.is_some()
        );
        if let Some(replacement) = replacement
            && let Err(error) = target.replace(&replacement.old, &replacement.new, &allowed)
        {
            if !allowed() && !capture::mutation_is_uncertain(&error, false) {
                // Withdrawn before any edit (stop began draining); the
                // destination is intact and its final is still coming.
                crate::log_paste_trace!(
                    "[AutoPaste] session={generation} dispatch={dispatched} withdrawn kind={}",
                    event.kind()
                );
                continue;
            }
            policy.suspend();
            handoff = true;
            settled_target = (0, Instant::now());
            if !capture::mutation_is_uncertain(&error, matches!(event, Event::Finish)) {
                routing.detach();
                defer_event(shared, Some(event));
                crate::log_info!(
                    "[AutoPaste] session={generation} dispatch={dispatched} handoff=retry_unwritten detail={error:#}"
                );
                continue;
            }
            report_failure(shared, PasteStop::Interrupted);
            crate::log_info!(
                "[AutoPaste] session={generation} dispatch={dispatched} suspended reason=unverified_mutation detail={error:#}"
            );
            // Consume the attempted source span for routing, without claiming
            // delivery. Never replay an uncertain effect, but keep future speech.
            routing.accept(&event, cut, true);
            routing.detach();
            if matches!(event, Event::Finish) {
                break;
            }
            continue;
        }
        policy.accept(&routed_event);
        routing.accept(&event, cut, target.replaceable());
        crate::log_paste_trace!(
            "[AutoPaste] session={generation} dispatch={dispatched} accepted backend={}",
            target.backend()
        );
        if matches!(event, Event::Finish) {
            crate::log_info!(
                "[AutoPaste] session={generation} finished dispatched={dispatched} backend={}",
                target.backend()
            );
            break;
        }
        if matches!(event, Event::Interim(_)) {
            last_interim = Instant::now();
        }
    }
}

fn permits(state: &Mailbox, event: &Event, aborted: bool) -> bool {
    !state.expired
        && (!state.overflow || matches!(event, Event::Finish))
        && !(state.draining && matches!(event, Event::Interim(_)))
        && (matches!(event, Event::Finish) || !aborted)
}

fn enqueue(state: &mut Mailbox, event: Event) {
    if matches!(event, Event::Interim(_)) && matches!(state.queue.back(), Some(Event::Interim(_))) {
        state.queue.pop_back();
    }
    state.queue.push_back(event);
    enforce_capacity(state);
}

fn defer_event(shared: &Shared, event: Option<Event>) {
    let Some(event) = event else { return };
    // A notification can start the overlay renderer. Release the mailbox
    // before reporting, so the producer and shutdown can still make progress.
    let failure = requeue(&mut shared.state.lock().unwrap(), event);
    if let Some(reason) = failure {
        report_failure(shared, reason);
    }
}

fn requeue(state: &mut Mailbox, event: Event) -> Option<PasteStop> {
    if matches!(event, Event::Interim(_))
        && (state.draining
            || matches!(
                state.queue.front(),
                Some(Event::Interim(_) | Event::Final(_))
            ))
    {
        return None;
    }
    state.queue.push_front(event);
    enforce_capacity(state);
    state.overflow.then_some(PasteStop::TooMuchText)
}

fn enforce_capacity(state: &mut Mailbox) {
    let bytes: usize = state
        .queue
        .iter()
        .map(|e| match e {
            Event::Interim(s) | Event::Final(s) => s.len(),
            Event::Finish => 0,
        })
        .sum();
    if state.queue.len() > MAX_EVENTS || bytes > MAX_TEXT_BYTES {
        state.queue.clear();
        state.overflow = true;
        state.accepting = false;
    }
}

#[cfg(test)]
mod tests;
