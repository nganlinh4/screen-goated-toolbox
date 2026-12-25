//! Waiting for the screen to come to rest instead of sleeping a fixed time.

use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use super::capture::{GLANCE, Screen, UNSEEN};
use crate::overlay::computer_control::hands::reins::{Reins, Stopped};
use crate::overlay::computer_control::trace;

const LOOK_EVERY: Duration = Duration::from_millis(30);
/// A tapped key is down for about 60 ms, and has to be noticed.
const CHECK_EVERY: Duration = Duration::from_millis(30);
/// A gray level step below this is noise from scaling, not a change.
const PIXEL_STEP: u8 = 10;
/// Fewer changed cells than this are a blinking caret or a clock.
const CHANGED_CELLS: usize = 6;
/// Cells on each side of a place that belong to it, about 60 pixels.
const NEIGHBOURHOOD: i32 = 3;

/// How long to wait for rest.
#[derive(Clone, Copy)]
pub(in crate::overlay::computer_control) struct Patience {
    /// Unchanged for this long counts as at rest.
    pub quiet: Duration,
    /// Give up waiting after this long: something on screen keeps moving.
    pub at_most: Duration,
}

impl Patience {
    /// Between two steps of one request.
    pub(in crate::overlay::computer_control) const STEP: Self = Self {
        quiet: Duration::from_millis(70),
        at_most: Duration::from_millis(400),
    };
    /// Before the model gets the next picture.
    pub(in crate::overlay::computer_control) const PICTURE: Self = Self {
        quiet: Duration::from_millis(150),
        at_most: Duration::from_millis(900),
    };
    /// After something was opened.
    pub(in crate::overlay::computer_control) const OPENED: Self = Self {
        quiet: Duration::from_millis(350),
        at_most: Duration::from_millis(3500),
    };
}

fn differ(before: u8, after: u8) -> bool {
    before != UNSEEN && after != UNSEEN && before.abs_diff(after) > PIXEL_STEP
}

pub(in crate::overlay::computer_control) fn changed(before: &[u8], after: &[u8]) -> bool {
    before.len() != after.len()
        || before
            .iter()
            .zip(after)
            .filter(|(a, b)| differ(**a, **b))
            .count()
            >= CHANGED_CELLS
}

/// Whether the picture changed around a model coordinate, so that a place read
/// from the old picture may no longer be what it was.
pub(in crate::overlay::computer_control) fn changed_around(
    before: &[u8],
    after: &[u8],
    (x, y): (i32, i32),
) -> bool {
    let (columns, rows) = GLANCE;
    if before.len() != after.len() || before.len() != (columns * rows) as usize {
        return true;
    }
    let (column, row) = (x * columns / 1001, y * rows / 1001);
    let near = |center: i32, size: i32| {
        (center - NEIGHBOURHOOD).max(0)..=(center + NEIGHBOURHOOD).min(size - 1)
    };
    let mut changed = 0;
    let mut seen = 0;
    for row in near(row, rows) {
        for column in near(column, columns) {
            let cell = (row * columns + column) as usize;
            seen += 1;
            changed += usize::from(differ(before[cell], after[cell]));
        }
    }
    changed * 4 > seen
}

/// Fraction of visible cells across the whole screen that changed.
pub(in crate::overlay::computer_control) fn changed_share(before: &[u8], after: &[u8]) -> f64 {
    if before.len() != after.len() || before.is_empty() {
        return 1.0;
    }
    let mut seen = 0usize;
    let mut diff = 0usize;
    for (&a, &b) in before.iter().zip(after) {
        if a != UNSEEN && b != UNSEEN {
            seen += 1;
            diff += usize::from(a.abs_diff(b) > PIXEL_STEP);
        }
    }
    if seen == 0 {
        0.0
    } else {
        diff as f64 / seen as f64
    }
}

/// Return once `screen` stops changing, or when `patience` runs out.
pub(in crate::overlay::computer_control) fn wait_for_rest(
    screen: Screen,
    patience: Patience,
    reins: &Reins,
) -> Result<(), Stopped> {
    let started = Instant::now();
    let Ok(mut last) = screen.glance() else {
        return reins.pause(patience.quiet);
    };
    let mut still_since = Instant::now();
    while started.elapsed() < patience.at_most {
        reins.pause(LOOK_EVERY)?;
        let Ok(now) = screen.glance() else { break };
        if changed(&last, &now) {
            still_since = Instant::now();
            last = now;
        } else if still_since.elapsed() >= patience.quiet {
            break;
        }
    }
    Ok(())
}

/// Do slow `work` beside this thread. `check` is asked all the while and ends
/// the wait when it fails; nothing comes back when `until` is over first.
pub(in crate::overlay::computer_control) fn attended<T: Send + 'static, E>(
    until: Instant,
    check: impl Fn() -> Result<(), E>,
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<Option<T>, E> {
    let (sender, results) = channel();
    trace::spawn(move || {
        let _ = sender.send(work());
    });
    loop {
        let left = until.saturating_duration_since(Instant::now());
        let result = results.recv_timeout(left.min(CHECK_EVERY));
        check()?;
        match result {
            Ok(result) => return Ok(Some(result)),
            Err(RecvTimeoutError::Timeout) if !left.is_zero() => {}
            Err(_) => return Ok(None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slow_work_ends_with_its_result_a_stop_or_its_time() {
        let soon = || Instant::now() + Duration::from_secs(20);
        let never = || std::thread::sleep(Duration::from_secs(30));
        let go_on = || Ok::<(), &str>(());
        assert_eq!(attended(soon(), go_on, || 7), Ok(Some(7)));
        assert_eq!(attended(soon(), || Err("stop"), never), Err("stop"));
        assert_eq!(attended(Instant::now(), go_on, never), Ok(None));
        let broken = || -> i32 { std::panic::resume_unwind(Box::new(())) };
        assert_eq!(attended(soon(), go_on, broken), Ok(None));
    }

    #[test]
    fn a_blinking_caret_is_not_a_change_but_a_menu_is() {
        let before = vec![200_u8; 128 * 72];
        let mut caret = before.clone();
        caret[500..503].fill(20);
        assert!(!changed(&before, &caret));
        let mut menu = before.clone();
        menu[500..540].fill(20);
        assert!(changed(&before, &menu));
    }

    #[test]
    fn a_place_is_stale_only_when_its_own_surroundings_changed() {
        let before = vec![200_u8; 128 * 72];
        let mut dialog = before.clone();
        for row in 30..42 {
            dialog[row * 128 + 50..row * 128 + 78].fill(20);
        }
        assert!(changed_around(&before, &dialog, (500, 500)));
        assert!(!changed_around(&before, &dialog, (40, 40)));
        assert!(!changed_around(&before, &dialog, (1000, 1000)));
        assert!(changed_around(&before, &[], (40, 40)));
        assert!(changed_share(&before, &dialog) < 0.10);
        let full_change = vec![20_u8; 128 * 72];
        assert!(changed_share(&before, &full_change) > 0.99);
    }

    #[test]
    fn our_own_drawings_are_not_a_change_of_the_app() {
        let before = vec![200_u8; 128 * 72];
        let mut drawn = before.clone();
        drawn[500..600].fill(UNSEEN);
        assert!(!changed(&before, &drawn));
        assert!(!changed(&drawn, &before));
    }

    #[test]
    fn scaling_noise_is_not_a_change() {
        let before = vec![100_u8; 128 * 72];
        let after = vec![106_u8; 128 * 72];
        assert!(!changed(&before, &after));
    }
}
