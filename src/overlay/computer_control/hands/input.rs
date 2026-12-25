//! Mouse and keyboard input. Windows reports how many events it accepted, and
//! anything short of all of them is an error, never a silent success.

mod motion;

use std::time::Duration;

use anyhow::{Result, bail};
use windows::Win32::Foundation::POINT;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;

use super::Trouble;
use super::keys::is_extended_key;
use super::reins::{Reins, escape};
use crate::overlay::shell_policy::virtual_screen_rect;

pub(super) use motion::{HeldButton, hold_chord, lift, move_path, move_relative};

const GLIDE_STEP: Duration = Duration::from_millis(8);
const PRESS: Duration = Duration::from_millis(28);
const BETWEEN_CLICKS: Duration = Duration::from_millis(70);
const BETWEEN_CHORDS: Duration = Duration::from_millis(35);
/// Input tests lost character order at 4 ms intervals and preserved it at 8 ms.
const BETWEEN_CHARACTERS: Duration = Duration::from_millis(12);
/// A selected shape or cell opens for writing at the first letter, and loses
/// what comes meanwhile.
const AFTER_THE_FIRST: Duration = Duration::from_millis(120);
/// Longer texts are pasted, which no program gets wrong and takes no time.
const LONGEST_TYPED: usize = 40;
const NOTCH: i32 = 120;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::overlay::computer_control) enum Button {
    Left,
    Right,
    Middle,
}

impl Button {
    fn flags(self) -> (MOUSE_EVENT_FLAGS, MOUSE_EVENT_FLAGS) {
        match self {
            Self::Left => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
            Self::Right => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
            Self::Middle => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::overlay::computer_control) enum Direction {
    Up,
    Down,
    Left,
    Right,
}

impl Direction {
    pub(in crate::overlay::computer_control) fn word(self) -> &'static str {
        match self {
            Self::Up => "up",
            Self::Down => "down",
            Self::Left => "left",
            Self::Right => "right",
        }
    }
}

fn send(inputs: &[INPUT]) -> Result<()> {
    #[cfg(test)]
    super::fence::check(inputs)?;
    if moves_escape(inputs, false) {
        escape::pressed_by_us();
    }
    let accepted = unsafe { SendInput(inputs, size_of::<INPUT>() as i32) };
    if moves_escape(inputs, true) {
        escape::released_by_us();
    }
    if accepted as usize != inputs.len() {
        bail!("Windows blocked the input; an administrator window may be in front");
    }
    Ok(())
}

/// Whether Escape goes down, or `up`, with these.
fn moves_escape(inputs: &[INPUT], up: bool) -> bool {
    inputs.iter().any(|input| {
        input.r#type == INPUT_KEYBOARD && {
            let event = unsafe { input.Anonymous.ki };
            event.wVk == VK_ESCAPE && event.dwFlags.contains(KEYEVENTF_KEYUP) == up
        }
    })
}

fn mouse(flags: MOUSE_EVENT_FLAGS, x: i32, y: i32, data: i32) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx: x,
                dy: y,
                mouseData: data as u32,
                dwFlags: flags,
                ..Default::default()
            },
        },
    }
}

fn key(code: VIRTUAL_KEY, up: bool) -> INPUT {
    let mut flags = KEYBD_EVENT_FLAGS(0);
    if up {
        flags |= KEYEVENTF_KEYUP;
    }
    if is_extended_key(code) {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    keyboard(KEYBDINPUT {
        wVk: code,
        wScan: unsafe { MapVirtualKeyW(u32::from(code.0), MAPVK_VK_TO_VSC) } as u16,
        dwFlags: flags,
        ..Default::default()
    })
}

fn unicode(unit: u16, up: bool) -> INPUT {
    let release = if up {
        KEYEVENTF_KEYUP
    } else {
        KEYBD_EVENT_FLAGS(0)
    };
    keyboard(KEYBDINPUT {
        wScan: unit,
        dwFlags: KEYEVENTF_UNICODE | release,
        ..Default::default()
    })
}

fn keyboard(event: KEYBDINPUT) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: event },
    }
}

fn pointer() -> (i32, i32) {
    let mut point = POINT::default();
    let _ = unsafe { GetCursorPos(&mut point) };
    (point.x, point.y)
}

fn place_pointer(point: (i32, i32)) -> Result<()> {
    let (left, top, width, height) = virtual_screen_rect();
    let along = |value: i32, start: i32, size: i32| {
        let size = f64::from((size - 1).max(1));
        (f64::from(value - start) * 65535.0 / size).round() as i32
    };
    send(&[mouse(
        MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
        along(point.0, left, width),
        along(point.1, top, height),
        0,
    )])
}

/// Move the pointer along a short eased path, so the user can follow it.
pub(super) fn glide_to(target: (i32, i32), reins: &Reins) -> Result<(), Trouble> {
    let from = pointer();
    let distance = f64::from(target.0 - from.0).hypot(f64::from(target.1 - from.1));
    let steps = glide_steps(distance);
    for step in 1..=steps {
        let along = f64::from(step) / f64::from(steps);
        let eased = 1.0 - (1.0 - along).powi(3);
        let between = |a: i32, b: i32| a + (f64::from(b - a) * eased).round() as i32;
        let point = (between(from.0, target.0), between(from.1, target.1));
        reins.guide(|| place_pointer(point).map(|()| point))?;
        reins.pause(GLIDE_STEP)?;
    }
    Ok(())
}

/// 40 ms for a small move up to 180 ms across the desktop.
fn glide_steps(distance: f64) -> u32 {
    (5.0 + distance / 90.0).min(22.0) as u32
}

pub(super) fn click(button: Button, times: u32, reins: &Reins) -> Result<(), Trouble> {
    for index in 0..times {
        if index > 0 {
            reins.pause(BETWEEN_CLICKS)?;
        }
        let held = HeldButton::press(button, reins)?;
        std::thread::sleep(PRESS);
        held.let_go()?;
    }
    Ok(())
}

pub(super) fn drag_to(target: (i32, i32), reins: &Reins) -> Result<(), Trouble> {
    let held = HeldButton::press(Button::Left, reins)?;
    reins.pause(PRESS * 3)?;
    glide_to(target, reins)?;
    reins.pause(PRESS * 3)?;
    Ok(held.let_go()?)
}

pub(super) fn wheel(direction: Direction) -> Result<()> {
    smooth_wheel(direction, NOTCH)
}

/// High-resolution fractional wheel scroll (`delta` in 1..=120, where 120 is one notch).
pub(super) fn smooth_wheel(direction: Direction, delta: i32) -> Result<()> {
    let magnitude = delta.clamp(1, NOTCH);
    let (axis, amount) = match direction {
        Direction::Up => (MOUSEEVENTF_WHEEL, magnitude),
        Direction::Down => (MOUSEEVENTF_WHEEL, -magnitude),
        Direction::Right => (MOUSEEVENTF_HWHEEL, magnitude),
        Direction::Left => (MOUSEEVENTF_HWHEEL, -magnitude),
    };
    send(&[mouse(axis, 0, 0, amount)])
}

pub(super) fn press_chords(chords: &[Vec<VIRTUAL_KEY>], reins: &Reins) -> Result<(), Trouble> {
    for (index, chord) in chords.iter().enumerate() {
        if index > 0 {
            reins.pause(BETWEEN_CHORDS)?;
        }
        reins.check()?;
        let downs: Vec<INPUT> = chord.iter().map(|code| key(*code, false)).collect();
        let ups: Vec<INPUT> = chord.iter().rev().map(|code| key(*code, true)).collect();
        let pressed = send(&downs);
        std::thread::sleep(PRESS);
        send(&ups).or_else(|_| send(&ups))?;
        pressed?;
    }
    Ok(())
}

/// Lines and columns belong into a table or a note as they are, too.
pub(super) fn is_better_pasted(text: &str) -> bool {
    text.contains(['\n', '\t']) || text.chars().count() > LONGEST_TYPED
}

/// Type `text` as characters, independent of the keyboard layout. A new line
/// is Shift+Enter: in most chat boxes a bare Enter would send the message.
pub(super) fn type_text(text: &str, reins: &Reins) -> Result<(), Trouble> {
    for (index, character) in text.replace("\r\n", "\n").chars().enumerate() {
        reins.pause(if index == 1 {
            AFTER_THE_FIRST
        } else {
            BETWEEN_CHARACTERS
        })?;
        match character {
            '\n' | '\r' => press_chords(&[vec![VK_SHIFT, VK_RETURN]], reins)?,
            '\t' => press_chords(&[vec![VK_TAB]], reins)?,
            _ => {
                let mut units = [0_u16; 2];
                let events: Vec<INPUT> = character
                    .encode_utf16(&mut units)
                    .iter()
                    .flat_map(|unit| [unicode(*unit, false), unicode(*unit, true)])
                    .collect();
                send(&events)?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pointer_is_quick_but_visible() {
        assert_eq!(glide_steps(0.0), 5);
        assert!(glide_steps(5000.0) <= 22);
        let slowest = GLIDE_STEP * glide_steps(5000.0);
        assert!(slowest < Duration::from_millis(200));
    }

    #[test]
    fn long_texts_and_tables_are_pasted() {
        assert!(!is_better_pasted("report 2026"));
        assert!(is_better_pasted("a\tb\n1\t2"));
        assert!(is_better_pasted(&"long ".repeat(20)));
    }

    #[test]
    fn our_own_escape_is_recognized_in_what_is_sent() {
        let chord = [key(VK_CONTROL, false), key(VK_ESCAPE, false)];
        assert!(moves_escape(&chord, false) && !moves_escape(&chord, true));
        assert!(moves_escape(&[key(VK_ESCAPE, true)], true));
        assert!(!moves_escape(&[key(VK_RETURN, false)], false));
        assert!(!moves_escape(&[mouse(MOUSEEVENTF_MOVE, 1, 1, 0)], false));
    }

    #[test]
    fn a_stopped_request_types_nothing() {
        let reins = Reins::default();
        reins.stop(super::super::reins::Stopped::UserSpoke);
        assert!(matches!(
            type_text("never typed", &reins),
            Err(Trouble::Stopped(_))
        ));
        assert!(matches!(
            click(Button::Left, 1, &reins),
            Err(Trouble::Stopped(_))
        ));
    }
}
