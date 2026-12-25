//! What an icon without a name is, from the hint that comes up under the
//! pointer. Programs that draw their own buttons name them only there.

use std::time::{Duration, Instant};

use super::{Run, Trouble};
use crate::overlay::computer_control::diary;
use crate::overlay::computer_control::eyes::Spot;

/// Most programs show it after half a second, some after a whole one.
const COMES_WITHIN: Duration = Duration::from_millis(1400);
const LOOK_AGAIN: Duration = Duration::from_millis(120);
/// How far from the pointer it comes up, in thousandths of the screen.
const AROUND: f64 = 130.0;

impl Run<'_> {
    /// Rest the pointer on a place and read what comes up beside it.
    pub(super) fn tooltip_at(&self, spot: &Spot) -> Result<Option<String>, Trouble> {
        let place = self.screen.to_model(spot.area.center());
        let place = (f64::from(place.0), f64::from(place.1));
        let read = || -> Vec<Spot> {
            let mut labels = self.eyes.written();
            labels.retain(|label| self.distance(label, place) <= AROUND);
            labels
        };
        let before = read();
        self.go_to(spot)?;
        let started = Instant::now();
        while started.elapsed() < COMES_WITHIN {
            self.reins().pause(LOOK_AGAIN)?;
            let new: Vec<String> = read()
                .into_iter()
                .filter(|label| !before.iter().any(|old| is_same(old, label)))
                .map(|label| label.name)
                .collect();
            if !new.is_empty() {
                let hint = new.join(" ");
                diary::note("  hint", || format!("{hint:?} for {:?}", spot.name));
                return Ok(Some(hint));
            }
        }
        Ok(None)
    }
}

/// The same word is read a little differently each time.
fn is_same(old: &Spot, new: &Spot) -> bool {
    old.area.contains(new.area.center()) || new.area.contains(old.area.center())
}
