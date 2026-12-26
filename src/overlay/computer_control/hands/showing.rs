//! Waiting until something that was started shows, instead of a fixed time.

use std::time::{Duration, Instant};

use super::reins::{Reins, Stopped};
use crate::overlay::computer_control::eyes::{
    Window, changed, front, screen_glance, screen_in_use,
};

const LOOK_EVERY: Duration = Duration::from_millis(60);

/// What was to be seen just before it was started.
pub(super) struct Before {
    front: Option<Window>,
    glance: Option<Vec<u8>>,
}

impl Before {
    pub(super) fn now() -> Self {
        Self {
            front: front(),
            glance: glance(),
        }
    }

    /// Returns whether another window or title came to the front, or the
    /// picture changed, within `longest`.
    pub(super) fn wait_for_more(&self, longest: Duration, reins: &Reins) -> Result<bool, Stopped> {
        let started = Instant::now();
        while !self.is_over() {
            if started.elapsed() >= longest {
                return Ok(false);
            }
            reins.pause(LOOK_EVERY)?;
        }
        Ok(true)
    }

    fn is_over(&self) -> bool {
        let is_other_window = match (&self.front, front()) {
            (Some(before), Some(now)) => !now.is_same(before) || now.title != before.title,
            (before, now) => before.is_some() != now.is_some(),
        };
        is_other_window
            || match (&self.glance, glance()) {
                (Some(before), Some(now)) => changed(before, &now),
                _ => false,
            }
    }
}

fn glance() -> Option<Vec<u8>> {
    screen_glance(screen_in_use().ok()?).ok()
}
