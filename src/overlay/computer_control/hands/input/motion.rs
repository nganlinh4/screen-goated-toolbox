//! Continuous human-native input primitives: Catmull-Rom pointer trajectories,
//! relative pointer deltas for pointer-locked surfaces, sustained key holds,
//! and RAII button/key release guards that never leave hardware inputs stuck.

use std::time::{Duration, Instant};

use anyhow::Result as Done;
use windows::Win32::UI::Input::KeyboardAndMouse::{INPUT, MOUSEEVENTF_MOVE, VIRTUAL_KEY};

use super::{
    Button, Reins, Trouble, button_flags, glide_to, key, mouse, place_pointer, pointer, send,
};
use crate::overlay::computer_control::hands::reins::Pressing;

const MOTION_TICK: Duration = Duration::from_millis(8);
/// A key held down on a keyboard types once, waits, and then repeats.
const REPEATS_AFTER: Duration = Duration::from_millis(250);
const REPEATS_EVERY: Duration = Duration::from_millis(33);

/// A mouse button that is down, and goes up with this at the latest.
pub(in crate::overlay::computer_control::hands) struct HeldButton<'a> {
    button: Button,
    is_down: bool,
    _pressing: Pressing<'a>,
}

impl<'a> HeldButton<'a> {
    pub(in crate::overlay::computer_control::hands) fn press(
        button: Button,
        reins: &'a Reins,
    ) -> Result<Self, Trouble> {
        reins.check()?;
        send(&[mouse(button_flags(button).0, 0, 0, 0)])?;
        Ok(Self {
            button,
            is_down: true,
            _pressing: reins.pressing(),
        })
    }

    pub(in crate::overlay::computer_control::hands) fn is(&self, button: Button) -> bool {
        self.button == button
    }

    pub(in crate::overlay::computer_control::hands) fn let_go(mut self) -> Done<()> {
        self.is_down = false;
        lift(self.button)
    }
}

impl Drop for HeldButton<'_> {
    fn drop(&mut self) {
        if self.is_down {
            let _ = lift(self.button);
        }
    }
}

/// A button must never stay down, so releasing is retried.
pub(in crate::overlay::computer_control::hands) fn lift(button: Button) -> Done<()> {
    let up = [mouse(button_flags(button).1, 0, 0, 0)];
    send(&up).or_else(|_| send(&up)).or_else(|_| send(&up))
}

/// Releases the keys of a sustained hold in reverse order, also when it was
/// interrupted or only some of them went down.
struct HeldChord<'a> {
    keys: &'a [VIRTUAL_KEY],
    _pressing: Pressing<'a>,
}

impl Drop for HeldChord<'_> {
    fn drop(&mut self) {
        let ups: Vec<INPUT> = self
            .keys
            .iter()
            .rev()
            .map(|code| key(*code, true))
            .collect();
        let _ = send(&ups).or_else(|_| send(&ups));
    }
}

/// Smoothly sweep the pointer through `waypoints` using Catmull-Rom spline
/// interpolation over `duration_ms`. Optionally holds `hold_button` down across
/// the full curve and always releases it on completion or cancellation.
pub(in crate::overlay::computer_control::hands) fn move_path(
    waypoints: &[(i32, i32)],
    hold_button: Option<Button>,
    duration_ms: u32,
    reins: &Reins,
) -> Result<(i32, i32), Trouble> {
    if waypoints.is_empty() {
        return Ok(pointer());
    }
    reins.check()?;
    glide_to(waypoints[0], reins)?;
    if waypoints.len() == 1 {
        return Ok(waypoints[0]);
    }
    let _held = hold_button
        .map(|button| HeldButton::press(button, reins))
        .transpose()?;
    if hold_button.is_some() {
        reins.pause(Duration::from_millis(30))?;
    }
    let total_ticks = ((u64::from(duration_ms) / 8).clamp(4, 625)) as usize;
    let samples = catmull_rom_samples(waypoints, total_ticks);
    let mut last = waypoints[0];
    for pt in samples {
        last = reins.guide(|| place_pointer(pt).map(|()| pt))?;
        reins.pause(MOTION_TICK)?;
    }
    if hold_button.is_some() {
        reins.pause(Duration::from_millis(25))?;
    }
    Ok(last)
}

/// Stream smooth relative mouse deltas (`MOUSEEVENTF_MOVE` without absolute
/// flags) for pointer-locked 3D viewports or continuous directional steering.
pub(in crate::overlay::computer_control::hands) fn move_relative(
    dx: i32,
    dy: i32,
    hold_button: Option<Button>,
    duration_ms: u32,
    reins: &Reins,
) -> Result<(i32, i32), Trouble> {
    reins.check()?;
    let _held = hold_button
        .map(|button| HeldButton::press(button, reins))
        .transpose()?;
    let ticks = ((u64::from(duration_ms) / 8).clamp(2, 375)) as i32;
    let mut sent_x = 0_i32;
    let mut sent_y = 0_i32;
    for step in 1..=ticks {
        let target_x = (i64::from(dx) * i64::from(step) / i64::from(ticks)) as i32;
        let target_y = (i64::from(dy) * i64::from(step) / i64::from(ticks)) as i32;
        let step_dx = target_x - sent_x;
        let step_dy = target_y - sent_y;
        if step_dx != 0 || step_dy != 0 {
            let step = [mouse(MOUSEEVENTF_MOVE, step_dx, step_dy, 0)];
            reins.guide(|| send(&step).map(|()| pointer()))?;
            sent_x = target_x;
            sent_y = target_y;
        }
        reins.pause(MOTION_TICK)?;
    }
    Ok(pointer())
}

/// Hold a key chord down for `duration_ms`. Its last key repeats, as it does on
/// a keyboard, because one press alone moves or deletes only once.
pub(in crate::overlay::computer_control::hands) fn hold_chord(
    chord: &[VIRTUAL_KEY],
    duration_ms: u32,
    reins: &Reins,
) -> Result<(), Trouble> {
    let Some(last) = chord.last() else {
        return Ok(());
    };
    reins.check()?;
    let downs: Vec<INPUT> = chord.iter().map(|code| key(*code, false)).collect();
    let _held = HeldChord {
        keys: chord,
        _pressing: reins.pressing(),
    };
    let started = Instant::now();
    send(&downs)?;
    let whole = Duration::from_millis(u64::from(duration_ms));
    for at in repeats_within(whole) {
        reins.pause(at.saturating_sub(started.elapsed()))?;
        send(&[key(*last, false)])?;
    }
    Ok(reins.pause(whole.saturating_sub(started.elapsed()))?)
}

fn repeats_within(whole: Duration) -> impl Iterator<Item = Duration> {
    std::iter::successors(Some(REPEATS_AFTER), |at| Some(*at + REPEATS_EVERY))
        .take_while(move |at| *at < whole)
}

/// Sample `total_samples` points along a centripetal-like Catmull-Rom spline
/// passing through `waypoints`, preserving exact start and end coordinates.
pub(super) fn catmull_rom_samples(
    waypoints: &[(i32, i32)],
    total_samples: usize,
) -> Vec<(i32, i32)> {
    let n = waypoints.len();
    if n <= 1 || total_samples == 0 {
        return waypoints.to_vec();
    }
    let segments = n - 1;
    let total = total_samples.max(segments);
    let at = |idx: isize| -> (f64, f64) {
        let clamped = idx.clamp(0, (n - 1) as isize) as usize;
        (
            f64::from(waypoints[clamped].0),
            f64::from(waypoints[clamped].1),
        )
    };
    let mut out = Vec::with_capacity(total);
    for i in 1..=total {
        let u = (i as f64 / total as f64) * segments as f64;
        let seg = (u.floor() as usize).min(segments - 1);
        let t = (u - seg as f64).clamp(0.0, 1.0);
        let p0 = at(seg as isize - 1);
        let p1 = at(seg as isize);
        let p2 = at(seg as isize + 1);
        let p3 = at(seg as isize + 2);
        let t2 = t * t;
        let t3 = t2 * t;
        let eval = |v0: f64, v1: f64, v2: f64, v3: f64| {
            0.5 * ((2.0 * v1)
                + (-v0 + v2) * t
                + (2.0 * v0 - 5.0 * v1 + 4.0 * v2 - v3) * t2
                + (-v0 + 3.0 * v1 - 3.0 * v2 + v3) * t3)
        };
        out.push((
            eval(p0.0, p1.0, p2.0, p3.0).round() as i32,
            eval(p0.1, p1.1, p2.1, p3.1).round() as i32,
        ));
    }
    if let Some(last) = out.last_mut() {
        *last = *waypoints.last().unwrap();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::overlay::computer_control::hands::reins::Stopped;
    use windows::Win32::UI::Input::KeyboardAndMouse::VK_SPACE;

    #[test]
    fn catmull_rom_hits_endpoints_and_stays_smooth() {
        let pts = [(0, 0), (100, 50), (200, 0)];
        let sampled = catmull_rom_samples(&pts, 20);
        assert_eq!(sampled.len(), 20);
        assert_eq!(*sampled.last().unwrap(), (200, 0));
        let mid = sampled[9];
        assert!((mid.0 - 100).abs() <= 8, "{mid:?}");
        assert!((mid.1 - 50).abs() <= 8, "{mid:?}");
    }

    #[test]
    fn a_held_key_repeats_only_when_it_is_held_long_enough() {
        let repeats = |millis| repeats_within(Duration::from_millis(millis)).count();
        assert_eq!(repeats(200), 0);
        assert_eq!(repeats(260), 1);
        assert!((20..=25).contains(&repeats(1000)));
    }

    #[test]
    fn stopped_reins_refuses_motion_and_hold_immediately() {
        let reins = Reins::default();
        reins.stop(Stopped::EscapePressed);
        assert!(matches!(
            move_path(&[(10, 10), (20, 20)], Some(Button::Left), 200, &reins),
            Err(Trouble::Stopped(_))
        ));
        assert!(matches!(
            move_relative(50, -30, None, 100, &reins),
            Err(Trouble::Stopped(_))
        ));
        assert!(matches!(
            hold_chord(&[VK_SPACE], 300, &reins),
            Err(Trouble::Stopped(_))
        ));
    }
}
