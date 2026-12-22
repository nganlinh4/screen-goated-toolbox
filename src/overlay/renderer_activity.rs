//! Sleep and liveness of a composition-hosted renderer.
//!
//! A renderer with nothing on screen stops rendering but stays alive, so a
//! warm overlay costs no frames. Its page timers may be throttled while it
//! sleeps, so the host probes liveness from its own message loop instead.
//!
//! Sleep starts only after the renderer has been idle for a moment. A browser
//! that is hidden and shown again within milliseconds can take over half a
//! second to draw its next frame, and one overlay often replaces another that
//! quickly, such as a result replacing its processing glow.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};
use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Controller;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};

const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(1);
const IDLE_BEFORE_SLEEP: Duration = Duration::from_millis(1500);

thread_local! {
    static SLEEP_TIMERS: RefCell<HashMap<usize, Weak<Sleeper>>> = RefCell::new(HashMap::new());
}

type SetVisible = Box<dyn Fn(bool) -> windows::core::Result<()>>;

struct Sleeper {
    set_visible: SetVisible,
    awake: Cell<bool>,
    timer: Cell<usize>,
}

impl Sleeper {
    fn wake(&self) -> windows::core::Result<()> {
        self.cancel_sleep();
        self.set_visible(true)
    }

    fn sleep_when_idle(self: &Rc<Self>, idle: Duration) -> windows::core::Result<()> {
        if !self.awake.get() || self.timer.get() != 0 {
            return Ok(());
        }
        let timer =
            unsafe { SetTimer(None, 0, idle.as_millis() as u32, Some(sleep_timer_elapsed)) };
        if timer == 0 {
            return self.set_visible(false);
        }
        self.timer.set(timer);
        SLEEP_TIMERS.with(|timers| timers.borrow_mut().insert(timer, Rc::downgrade(self)));
        Ok(())
    }

    fn cancel_sleep(&self) {
        let timer = self.timer.replace(0);
        if timer != 0 {
            let _ = unsafe { KillTimer(None, timer) };
            let _ = SLEEP_TIMERS.try_with(|timers| timers.borrow_mut().remove(&timer));
        }
    }

    fn set_visible(&self, visible: bool) -> windows::core::Result<()> {
        if self.awake.get() != visible {
            (self.set_visible)(visible)?;
            self.awake.set(visible);
        }
        Ok(())
    }
}

impl Drop for Sleeper {
    fn drop(&mut self) {
        self.cancel_sleep();
    }
}

unsafe extern "system" fn sleep_timer_elapsed(_: HWND, _: u32, timer: usize, _: u32) {
    // A cancelled timer may already have queued its message. It finds no entry.
    let sleeper = SLEEP_TIMERS.with(|timers| timers.borrow().get(&timer).and_then(Weak::upgrade));
    if let Some(sleeper) = sleeper {
        sleeper.cancel_sleep();
        if let Err(error) = sleeper.set_visible(false) {
            eprintln!("renderer could not sleep: {error}");
        }
    }
}

pub(crate) struct RendererActivity {
    sleeper: Rc<Sleeper>,
    heartbeat_at: Cell<Instant>,
}

impl RendererActivity {
    /// Takes over the visibility of `controller`, starting asleep.
    pub(crate) fn asleep(controller: ICoreWebView2Controller) -> windows::core::Result<Self> {
        Self::with_visibility(Box::new(move |visible| unsafe {
            controller.SetIsVisible(visible)
        }))
    }

    fn with_visibility(set_visible: SetVisible) -> windows::core::Result<Self> {
        set_visible(false)?;
        Ok(Self {
            sleeper: Rc::new(Sleeper {
                set_visible,
                awake: Cell::new(false),
                timer: Cell::new(0),
            }),
            heartbeat_at: Cell::new(Instant::now()),
        })
    }

    /// Wakes the renderer now, or lets it sleep once it has stayed idle.
    pub(crate) fn set_awake(&self, awake: bool) -> windows::core::Result<()> {
        if awake {
            self.sleeper.wake()
        } else {
            self.sleeper.sleep_when_idle(IDLE_BEFORE_SLEEP)
        }
    }

    /// Whether the page should be probed now. Call from a native timer.
    pub(crate) fn heartbeat_due(&self) -> bool {
        let due = self.heartbeat_at.get().elapsed() >= HEARTBEAT_INTERVAL;
        if due {
            self.heartbeat_at.set(Instant::now());
        }
        due
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::WindowsAndMessaging::{DispatchMessageW, MSG, PM_REMOVE, PeekMessageW};

    fn recorded() -> (RendererActivity, Rc<RefCell<Vec<bool>>>) {
        let calls = Rc::new(RefCell::new(Vec::new()));
        let log = calls.clone();
        let activity = RendererActivity::with_visibility(Box::new(move |visible| {
            log.borrow_mut().push(visible);
            Ok(())
        }))
        .unwrap();
        (activity, calls)
    }

    fn pump(duration: Duration) {
        let start = Instant::now();
        while start.elapsed() < duration {
            let mut message = MSG::default();
            while unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
                unsafe { DispatchMessageW(&message) };
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn content_that_replaces_content_never_hides_the_browser() {
        let (activity, calls) = recorded();
        activity.set_awake(true).unwrap();
        for _ in 0..3 {
            activity
                .sleeper
                .sleep_when_idle(Duration::from_millis(60))
                .unwrap();
            activity.set_awake(true).unwrap();
        }
        pump(Duration::from_millis(150));
        assert_eq!(*calls.borrow(), [false, true]);
    }

    #[test]
    fn an_idle_renderer_sleeps_once_and_wakes_again() {
        let (activity, calls) = recorded();
        activity.set_awake(true).unwrap();
        for _ in 0..3 {
            activity
                .sleeper
                .sleep_when_idle(Duration::from_millis(20))
                .unwrap();
        }
        assert_eq!(*calls.borrow(), [false, true], "still awake at first");
        pump(Duration::from_millis(150));
        assert_eq!(*calls.borrow(), [false, true, false]);
        activity.set_awake(true).unwrap();
        assert_eq!(*calls.borrow(), [false, true, false, true]);
    }

    #[test]
    fn a_dropped_renderer_leaves_no_timer_behind() {
        let (activity, calls) = recorded();
        activity.set_awake(true).unwrap();
        activity
            .sleeper
            .sleep_when_idle(Duration::from_millis(20))
            .unwrap();
        drop(activity);
        assert!(SLEEP_TIMERS.with(|timers| timers.borrow().is_empty()));
        pump(Duration::from_millis(80));
        assert_eq!(*calls.borrow(), [false, true]);
    }
}
