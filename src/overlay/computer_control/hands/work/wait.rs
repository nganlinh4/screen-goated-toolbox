//! Wake-on-change observation (`wait_for` with chronological motion frames)
//! and smooth continuous scrolling (`keep_scrolling`).

use std::time::{Duration, Instant};

use super::aim::Rescue;
use super::{
    CHANGED_NOTHING, END_OF_PAGE, LONGEST_READING, LOOK_AGAIN, PLACE_WAS_USED, Run,
    SMOOTH_CHECK_EVERY, SMOOTH_SCROLL_TICK, Trouble, input,
};
use crate::overlay::computer_control::eyes::{
    Finding, changed, front, screen_glance, screen_picture,
};
use crate::overlay::computer_control::hands::input::Direction;
use sgt_control_core::steps::Target;

const WAIT_POLL: Duration = Duration::from_millis(120);
const MOTION_SAMPLE_GAP: Duration = Duration::from_millis(350);
const SETTLE_AFTER_CHANGE: Duration = Duration::from_millis(600);
const MAX_MOTION_FRAMES: usize = 3;
/// By then a thing with a name would have been found under it.
const NAMELESS_FROM: Duration = Duration::from_millis(1500);
const SEEN_WITHIN: Duration = Duration::from_secs(4);
const LOOK_AFTER_CHANGE: Duration = Duration::from_millis(1200);
/// A change too small for a glance is still found then.
const LOOK_WHEN_STILL: Duration = Duration::from_secs(8);

impl Run<'_> {
    /// The wheel works on whatever is under the pointer. Moving over a scroll
    /// pane does not click a control, so animating content there must not
    /// reject the scroll as a stale target. Says so when the pane that was asked
    /// for is not the one that gets scrolled.
    pub(super) fn aim_wheel(&self, target: &Target) -> Result<Option<String>, Trouble> {
        let listed = self.listed(target)?;
        if let Some(known) = &listed
            && let Ok(Some(spot)) = self.still_there(known)
        {
            input::glide_to(spot.area.center(), self.reins())?;
            return Ok(None);
        }
        if let Some(id) = target.id {
            return Err(super::aim::stale_id(id));
        }
        let place = target.point.filter(|_| !self.moved_on);
        let point = place.map(|(x, y)| self.screen.to_pixels(x, y));
        let name = target
            .name
            .as_deref()
            .or(listed.as_ref().map(|known| known.name.as_str()));
        if let Some(name) = name
            && let Finding::Found(spot) = self.eyes.find(self.screen, name, point)
            && !self.is_another(name, point, &spot, &mut Rescue::default())?
        {
            input::glide_to(spot.area.center(), self.reins())?;
            return Ok(None);
        }
        let is_named = target.name.is_some() || target.id.is_some();
        let missing = target.is_given().then(|| match is_named {
            true => format!("nothing on the screen is {}", target.label()),
            false => format!("{} is from an older picture", target.label()),
        });
        if let Some(point) = point {
            input::glide_to(point, self.reins())?;
            return Ok(missing
                .filter(|_| is_named)
                .map(|missing| format!("{missing}, {PLACE_WAS_USED}")));
        }
        if let Some(window) = front().filter(|window| !window.area.is_empty()) {
            input::glide_to(window.area.center(), self.reins())?;
        }
        Ok(missing.map(|missing| {
            format!("{missing}, so the middle of the window in front was scrolled instead")
        }))
    }

    pub(super) fn keep_scrolling(
        &self,
        direction: Direction,
        speed: u32,
    ) -> Result<Option<String>, Trouble> {
        let started = Instant::now();
        let delta = (speed.clamp(1, 10) as i32 * 5).clamp(6, 54);
        let mut last = screen_glance(self.screen)?;
        let mut last_check = Instant::now();
        let mut moved = Instant::now();
        let mut has_moved = false;
        while started.elapsed() < LONGEST_READING {
            input::smooth_wheel(direction, delta)?;
            self.reins().pause(SMOOTH_SCROLL_TICK)?;
            if last_check.elapsed() >= SMOOTH_CHECK_EVERY {
                last_check = Instant::now();
                let now = screen_glance(self.screen)?;
                if changed(&last, &now) {
                    moved = Instant::now();
                    has_moved = true;
                    last = now;
                } else if moved.elapsed() >= END_OF_PAGE {
                    return Ok(Some(match has_moved {
                        true => "reached the end".to_string(),
                        false => format!(
                            "scrolling {CHANGED_NOTHING}; it was at its end, or nothing scrolls there"
                        ),
                    }));
                }
            }
        }
        Ok(None)
    }

    /// Wait up to `seconds` for either a named target to appear or a visible
    /// screen transition to occur and settle, capturing up to 3 chronological
    /// motion frames along the way so Live sees trajectory and progress.
    pub(super) fn wait_for(
        &mut self,
        target: &Target,
        seconds: u32,
    ) -> Result<Option<String>, Trouble> {
        let limit = Duration::from_secs(u64::from(seconds));
        if let Some(name) = &target.name {
            return self.wait_for_target(name, limit, seconds);
        }
        self.wait_for_change(limit, seconds)
    }

    /// It is there when something on the screen is called that. For a thing
    /// without a name the judge looks at the picture, again after every change.
    fn wait_for_target(
        &mut self,
        name: &str,
        limit: Duration,
        seconds: u32,
    ) -> Result<Option<String>, Trouble> {
        let started = Instant::now();
        let mut rescue = Rescue::default();
        let mut looked: Option<(Vec<u8>, Instant)> = None;
        loop {
            let is_there = match self.eyes.find(self.screen, name, None) {
                Finding::Found(spot) | Finding::Several(spot, _) => {
                    !self.is_another(name, None, &spot, &mut rescue)?
                }
                Finding::Missing => false,
            };
            if is_there || self.is_seen_after(started.elapsed(), name, &mut looked)? {
                return Ok(Some(format!(
                    "{name:?} appeared after {}ms",
                    started.elapsed().as_millis()
                )));
            }
            if started.elapsed() >= limit {
                return Err(Trouble::Problem(
                    "target_timeout",
                    format!("{name:?} did not appear within {seconds} seconds"),
                ));
            }
            self.reins().pause(LOOK_AGAIN * 3)?;
        }
    }

    /// Whether the judge sees it, when it is time to look (again).
    fn is_seen_after(
        &self,
        waited: Duration,
        name: &str,
        looked: &mut Option<(Vec<u8>, Instant)>,
    ) -> Result<bool, Trouble> {
        if waited < NAMELESS_FROM {
            return Ok(false);
        }
        let glance = screen_glance(self.screen)?;
        if looked
            .as_ref()
            .is_some_and(|(before, when)| !is_due(when.elapsed(), changed(before, &glance)))
        {
            return Ok(false);
        }
        let picture = screen_picture(self.screen).ok();
        let name = name.to_string();
        let is_seen = self.judged(SEEN_WITHIN, move |judge| {
            let Some(jpeg) = picture else {
                return Ok(false);
            };
            judge.is_true_of_screen(&jpeg, &format!("{name} is on the screen"), SEEN_WITHIN)
        })?;
        *looked = Some((glance, Instant::now()));
        Ok(is_seen == Some(true))
    }

    fn wait_for_change(
        &mut self,
        limit: Duration,
        seconds: u32,
    ) -> Result<Option<String>, Trouble> {
        let started = Instant::now();
        let mut prev = screen_glance(self.screen)?;
        let mut first_change: Option<Instant> = None;
        let mut last_change: Option<Instant> = None;
        let mut last_sample: Option<Instant> = None;
        let mut captured = 0_usize;

        while started.elapsed() < limit {
            self.reins().pause(WAIT_POLL)?;
            let now = screen_glance(self.screen)?;
            if changed(&prev, &now) {
                prev = now;
                let moment = Instant::now();
                first_change.get_or_insert(moment);
                last_change = Some(moment);
                let due = last_sample.is_none_or(|at| at.elapsed() >= MOTION_SAMPLE_GAP);
                if due
                    && captured < MAX_MOTION_FRAMES
                    && let Ok(jpeg) = screen_picture(self.screen)
                {
                    self.push_motion_frame(jpeg);
                    captured += 1;
                    last_sample = Some(moment);
                }
            } else if let Some(last) = last_change
                && last.elapsed() >= SETTLE_AFTER_CHANGE
            {
                let after_ms = first_change
                    .map(|t| t.saturating_duration_since(started).as_millis())
                    .unwrap_or(0);
                return Ok(Some(format!(
                    "screen changed after {after_ms}ms and settled ({captured} motion frames captured)"
                )));
            }
        }
        if first_change.is_some() {
            Ok(Some(format!(
                "screen was still changing after {seconds}s ({captured} motion frames captured)"
            )))
        } else {
            Ok(Some(format!("screen stayed unchanged for {seconds}s")))
        }
    }
}

fn is_due(since_last: Duration, has_changed: bool) -> bool {
    since_last
        >= match has_changed {
            true => LOOK_AFTER_CHANGE,
            false => LOOK_WHEN_STILL,
        }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_still_screen_is_looked_at_less_often() {
        let ms = Duration::from_millis;
        assert!(is_due(ms(1_200), true));
        assert!(!is_due(ms(1_000), true));
        assert!(!is_due(ms(5_000), false));
        assert!(is_due(ms(8_000), false));
    }
}
