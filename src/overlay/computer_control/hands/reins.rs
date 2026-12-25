//! What can stop the hands at any instant, without asking a model: the Escape
//! key, the user moving the mouse, the user starting to speak, and the end of
//! the session. Every wait in this folder goes through [`Reins::pause`].

pub(super) mod escape;

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::POINT;
use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;

use crate::win_raii::lock_unpoisoned;

const CHECK_EVERY: Duration = Duration::from_millis(8);
/// While the hands move the mouse. A resting hand shakes it by a few pixels.
const TAKEOVER_PIXELS: i32 = 14;
/// While they do not. The desk may be bumped, and the user may point at
/// something without meaning to take over.
const DELIBERATE_PIXELS: i32 = 80;
/// A voice that goes on this long is a conversation, not a cough.
const LONGEST_HOLD: Duration = Duration::from_secs(12);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::overlay::computer_control) enum Stopped {
    EscapePressed,
    MouseMoved,
    PressedStop,
    UserSpoke,
    /// The model or the session withdrew the request.
    Withdrawn,
}

impl Stopped {
    /// What the model is told.
    pub(in crate::overlay::computer_control) fn reason(self) -> &'static str {
        match self {
            Self::EscapePressed => "the user pressed Escape to stop you",
            Self::MouseMoved => "the user took the mouse",
            Self::PressedStop => "the user pressed stop",
            Self::UserSpoke => "the user started speaking",
            Self::Withdrawn => "the request was withdrawn",
        }
    }
}

/// Where the pointer is without the user.
#[derive(Clone, Copy)]
struct Pointer {
    left_at: (i32, i32),
    /// The hands moved it in the request they work on.
    is_guided: bool,
}

impl Pointer {
    fn was_taken(self, now: (i32, i32)) -> bool {
        let far = match self.is_guided {
            true => TAKEOVER_PIXELS,
            false => DELIBERATE_PIXELS,
        };
        let (x, y) = self.left_at;
        (x - now.0).abs() > far || (y - now.1).abs() > far
    }
}

pub(in crate::overlay::computer_control) struct Reins {
    stopped: Mutex<Option<Stopped>>,
    held: AtomicBool,
    /// How many keys and buttons the hands hold down.
    pressed: AtomicUsize,
    /// Presses of Escape that were answered already.
    escapes: AtomicU64,
    /// `None` until the first request of a task.
    pointer: Mutex<Option<Pointer>>,
}

impl Default for Reins {
    fn default() -> Self {
        Self {
            stopped: Mutex::default(),
            held: AtomicBool::default(),
            pressed: AtomicUsize::default(),
            escapes: AtomicU64::new(escape::presses()),
            pointer: Mutex::default(),
        }
    }
}

/// While this lives a key or a button is held down.
pub(super) struct Pressing<'a>(&'a Reins);

impl Drop for Pressing<'_> {
    fn drop(&mut self) {
        self.0.pressed.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Reins {
    /// A new task starts: what the user did before is not about it. The mouse
    /// is the user's own until the first request.
    pub(in crate::overlay::computer_control) fn begin_task(&self) {
        self.escapes.store(escape::presses(), Ordering::SeqCst);
        *lock_unpoisoned(&self.pointer) = None;
        *lock_unpoisoned(&self.stopped) = None;
    }

    /// The next request of a task begins. The stop of the one before was
    /// reported with it; what the user did since then still counts.
    pub(super) fn next_request(&self) {
        let mut left = lock_unpoisoned(&self.pointer);
        if left.is_none() {
            *left = pointer().map(|left_at| Pointer {
                left_at,
                is_guided: false,
            });
        }
        *lock_unpoisoned(&self.stopped) = None;
    }

    /// The hands are done with a request, and with the mouse.
    pub(super) fn end_request(&self) {
        if let Some(pointer) = lock_unpoisoned(&self.pointer).as_mut() {
            pointer.is_guided = false;
        }
    }

    /// Whether the user took over, also between two requests. Never waits.
    pub(in crate::overlay::computer_control) fn taken_over(&self) -> Option<Stopped> {
        self.stop_reason().filter(|why| {
            matches!(
                why,
                Stopped::EscapePressed | Stopped::MouseMoved | Stopped::PressedStop
            )
        })
    }

    /// Stop now. The first reason is the one reported.
    pub(in crate::overlay::computer_control) fn stop(&self, why: Stopped) {
        lock_unpoisoned(&self.stopped).get_or_insert(why);
    }

    /// Freeze between two movements until released, for a possible command.
    pub(in crate::overlay::computer_control) fn hold(&self, held: bool) {
        self.held.store(held, Ordering::SeqCst);
    }

    /// A movement that holds something down is finished first. Freezing in it
    /// would leave the key or button down, and letting go would drop what is
    /// being dragged.
    fn is_frozen(&self) -> bool {
        self.held.load(Ordering::SeqCst) && self.pressed.load(Ordering::SeqCst) == 0
    }

    pub(super) fn pressing(&self) -> Pressing<'_> {
        self.pressed.fetch_add(1, Ordering::SeqCst);
        Pressing(self)
    }

    pub(super) fn is_stopped(&self) -> bool {
        lock_unpoisoned(&self.stopped).is_some()
    }

    /// Move the pointer with `go`, which returns where it is then. Nobody
    /// compares it with the old place meanwhile.
    pub(super) fn guide<E>(
        &self,
        go: impl FnOnce() -> Result<(i32, i32), E>,
    ) -> Result<(i32, i32), E> {
        let mut pointer = lock_unpoisoned(&self.pointer);
        let left_at = go()?;
        *pointer = Some(Pointer {
            left_at,
            is_guided: true,
        });
        Ok(left_at)
    }

    pub(in crate::overlay::computer_control) fn check(&self) -> Result<(), Stopped> {
        self.pause(Duration::ZERO)
    }

    /// Why the hands have to stop, without waiting while they are held. What the
    /// user did is answered once, and kept as the reason until the next request.
    pub(super) fn stop_reason(&self) -> Option<Stopped> {
        if let Some(why) = *lock_unpoisoned(&self.stopped) {
            return Some(why);
        }
        let presses = escape::presses();
        let why = if self.escapes.swap(presses, Ordering::SeqCst) != presses
            || escape::is_held_by_the_user()
        {
            Stopped::EscapePressed
        } else {
            let mut left = lock_unpoisoned(&self.pointer);
            left.take_if(|left| pointer().is_some_and(|now| left.was_taken(now)))?;
            Stopped::MouseMoved
        };
        Some(*lock_unpoisoned(&self.stopped).get_or_insert(why))
    }

    /// Wait for `time`, stopping at once when asked to. Time spent held does
    /// not count.
    pub(in crate::overlay::computer_control) fn pause(
        &self,
        time: Duration,
    ) -> Result<(), Stopped> {
        let mut until = Instant::now() + time;
        let mut held_since: Option<Instant> = None;
        loop {
            if let Some(why) = self.stop_reason() {
                return Err(why);
            }
            let now = Instant::now();
            let is_frozen = self.is_frozen();
            if is_frozen {
                if now.duration_since(*held_since.get_or_insert(now)) > LONGEST_HOLD {
                    self.stop(Stopped::UserSpoke);
                }
            } else {
                if let Some(since) = held_since.take() {
                    until += now.duration_since(since);
                }
                if now >= until {
                    return Ok(());
                }
            }
            let left = until.saturating_duration_since(now);
            std::thread::sleep(if is_frozen {
                CHECK_EVERY
            } else {
                left.min(CHECK_EVERY)
            });
        }
    }
}

fn pointer() -> Option<(i32, i32)> {
    let mut now = POINT::default();
    unsafe { GetCursorPos(&mut now) }.ok()?;
    Some((now.x, now.y))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn a_stop_ends_a_long_wait_at_once() {
        let reins = Arc::new(Reins::default());
        let stopper = Arc::clone(&reins);
        let started = Instant::now();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(40));
            stopper.stop(Stopped::UserSpoke);
        });
        assert_eq!(
            reins.pause(Duration::from_secs(20)),
            Err(Stopped::UserSpoke)
        );
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn the_first_reason_wins_and_a_new_request_starts_clean() {
        let reins = Reins::default();
        reins.stop(Stopped::UserSpoke);
        reins.stop(Stopped::Withdrawn);
        assert_eq!(reins.check(), Err(Stopped::UserSpoke));
        reins.next_request();
        assert_eq!(reins.check(), Ok(()));
    }

    #[test]
    fn held_hands_wait_and_then_carry_on() {
        let reins = Arc::new(Reins::default());
        reins.hold(true);
        let releaser = Arc::clone(&reins);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(80));
            releaser.hold(false);
        });
        let started = Instant::now();
        assert_eq!(reins.pause(Duration::from_millis(10)), Ok(()));
        assert!(started.elapsed() >= Duration::from_millis(80));
    }

    #[test]
    fn a_voice_does_not_freeze_the_hands_while_something_is_down() {
        let reins = Reins::default();
        reins.hold(true);
        let pressing = reins.pressing();
        assert_eq!(reins.pause(Duration::from_millis(10)), Ok(()));
        reins.stop(Stopped::PressedStop);
        assert_eq!(reins.check(), Err(Stopped::PressedStop));
        drop(pressing);
        assert!(reins.is_frozen());
    }

    #[test]
    fn a_shaky_desk_is_not_a_takeover() {
        let left = |is_guided| Pointer {
            left_at: (100, 100),
            is_guided,
        };
        assert!(!left(true).was_taken((108, 95)));
        assert!(left(true).was_taken((100, 140)));
        assert!(!left(false).was_taken((100, 140)));
        assert!(left(false).was_taken((190, 100)));
    }

    /// As if the user had moved the mouse since the hands left it.
    fn moved_since(reins: &Reins) {
        let (x, y) = pointer().unwrap_or_default();
        reins.guide(|| Ok::<_, ()>((x + 500, y))).unwrap();
        reins.end_request();
    }

    #[test]
    fn a_takeover_between_requests_outlives_the_next_one() {
        let reins = Reins::default();
        reins.next_request();
        moved_since(&reins);
        reins.next_request();
        assert_eq!(reins.taken_over(), Some(Stopped::MouseMoved));
        assert_eq!(reins.check(), Err(Stopped::MouseMoved));
        reins.next_request();
        assert_eq!(reins.taken_over(), None);
    }

    #[test]
    fn the_mouse_is_the_users_until_the_first_request() {
        let reins = Reins::default();
        moved_since(&reins);
        reins.begin_task();
        assert!(lock_unpoisoned(&reins.pointer).is_none());
        assert_eq!(reins.taken_over(), None);
        // The first request starts from where the pointer is by then.
        reins.next_request();
        assert!(lock_unpoisoned(&reins.pointer).is_some());
        assert_eq!(reins.taken_over(), None);
    }

    #[test]
    fn escape_counts_once_and_not_for_the_next_task() {
        let reins = Reins::default();
        // One press that nobody has asked about yet.
        reins.escapes.fetch_sub(1, Ordering::SeqCst);
        reins.next_request();
        assert_eq!(reins.taken_over(), Some(Stopped::EscapePressed));
        reins.next_request();
        assert_eq!(reins.taken_over(), None);
        reins.escapes.fetch_sub(1, Ordering::SeqCst);
        reins.begin_task();
        assert_eq!(reins.taken_over(), None);
    }

    #[test]
    fn only_the_user_takes_over() {
        let reins = Reins::default();
        reins.stop(Stopped::Withdrawn);
        assert_eq!(reins.taken_over(), None);
        reins.next_request();
        reins.stop(Stopped::PressedStop);
        assert_eq!(reins.taken_over(), Some(Stopped::PressedStop));
    }
}
