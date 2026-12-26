//! Execution of continuous pointer trajectories, relative mouse motion,
//! mouse buttons held across steps, and sustained keyboard holds.

use super::{Patience, Run, Trouble, input};
use crate::overlay::computer_control::eyes::front;
use crate::overlay::computer_control::hands::input::{Button, HeldButton};
use crate::overlay::computer_control::orb;
use sgt_control_core::steps::{Step, Target};
use windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY;

/// While this lives, the assistant's own window lets every click through.
pub(in crate::overlay::computer_control::hands) struct AtWork;

impl AtWork {
    pub(in crate::overlay::computer_control::hands) fn begin() -> Self {
        orb::set_hands_at_work(true);
        Self
    }
}

impl Drop for AtWork {
    fn drop(&mut self) {
        orb::set_hands_at_work(false);
    }
}

/// While a window with more rights is in front, Windows drops all our input.
pub(in crate::overlay::computer_control::hands) fn within_reach() -> Result<(), Trouble> {
    match front().filter(|window| window.is_out_of_reach()) {
        Some(window) => Err(Trouble::Problem(
            "elevated_window",
            format!(
                "{:?} is in front and has administrator rights, so Windows blocks your mouse and \
             keyboard. The user has to act there, or bring another window to the front",
                window.title
            ),
        )),
        None => Ok(()),
    }
}

impl Run<'_> {
    pub(super) fn move_path(
        &mut self,
        points: &[(f64, f64)],
        hold_button: Option<Button>,
        duration_ms: u32,
    ) -> Result<Option<String>, Trouble> {
        let pixels: Vec<(i32, i32)> = points
            .iter()
            .map(|&(x, y)| self.screen.to_pixels(x, y))
            .collect();
        if let Some(&first) = pixels.first() {
            crate::overlay::computer_control::orb::avoid_point(first.0, first.1);
        }
        let landed = input::move_path(&pixels, hold_button, duration_ms, self.reins())?;
        self.last_pointer.set(Some(landed));
        self.rest(Patience::STEP)?;
        Ok(None)
    }

    pub(super) fn move_relative(
        &mut self,
        dx: i32,
        dy: i32,
        hold_button: Option<Button>,
        duration_ms: u32,
    ) -> Result<Option<String>, Trouble> {
        let landed = input::move_relative(dx, dy, hold_button, duration_ms, self.reins())?;
        self.last_pointer.set(Some(landed));
        self.rest(Patience::STEP)?;
        Ok(None)
    }

    pub(super) fn mouse_down(
        &mut self,
        target: &Target,
        button: Button,
    ) -> Result<Option<String>, Trouble> {
        if target.is_given() {
            let resolved = self.locate_resolved(target)?;
            self.record_resolved(self.target_info(&resolved));
            self.go_to(&resolved.spot)?;
        }
        if !self.held_buttons.iter().any(|held| held.is(button)) {
            let held = HeldButton::press(button, &self.worker.reins)?;
            self.held_buttons.push(held);
        }
        Ok(None)
    }

    pub(super) fn mouse_up(
        &mut self,
        target: &Target,
        button: Button,
    ) -> Result<Option<String>, Trouble> {
        if target.is_given() {
            let resolved = self.locate_resolved(target)?;
            self.record_resolved(self.target_info(&resolved));
            self.go_to(&resolved.spot)?;
        }
        match self.held_buttons.iter().position(|held| held.is(button)) {
            Some(at) => self.held_buttons.remove(at).let_go()?,
            // Something else may have left it down.
            None => input::lift(button)?,
        }
        self.rest(Patience::STEP)?;
        Ok(None)
    }

    pub(super) fn hold_key(
        &mut self,
        step: &Step,
        chord: &[VIRTUAL_KEY],
        duration_ms: u32,
    ) -> Result<Option<String>, Trouble> {
        if step.target.id.is_some() || step.target.name.is_some() {
            let spot = self.locate(&step.target)?;
            self.go_to(&spot)?;
            input::click(Button::Left, 1, self.reins())?;
        }
        self.keys_keep_other_windows(&[chord.to_vec()])?;
        input::hold_chord(chord, duration_ms, self.reins())?;
        self.rest_after_keys()?;
        Ok(None)
    }
}
