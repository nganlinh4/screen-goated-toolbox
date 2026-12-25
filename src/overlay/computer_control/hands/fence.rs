//! Keeps rehearsals, which use the real mouse, keyboard and screen, inside the
//! programs they are about: nothing else is touched, and no model gets to see it.
//!
//! `CONTROL_ONLY` lists the file names of those programs, separated by `;`.

use anyhow::{Result, bail};
use windows::Win32::Foundation::POINT;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_KEYBOARD, INPUT_MOUSE, KEYEVENTF_KEYUP, MOUSEEVENTF_LEFTDOWN,
    MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_WHEEL,
};
use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;

use super::Work;
use crate::overlay::computer_control::eyes::{Window, front, open_windows};

/// Draws the orb. Its window lies on top of all and lets everything through.
const OWN_LAYER: &str = "msedgewebview2.exe";

const BUTTONS: [u32; 3] = [
    MOUSEEVENTF_LEFTDOWN.0,
    MOUSEEVENTF_RIGHTDOWN.0,
    MOUSEEVENTF_WHEEL.0,
];

pub(super) fn check(inputs: &[INPUT]) -> Result<()> {
    let Ok(allowed) = std::env::var("CONTROL_ONLY") else {
        return Ok(());
    };
    let presses = |input: &INPUT| unsafe {
        input.r#type == INPUT_KEYBOARD && !input.Anonymous.ki.dwFlags.contains(KEYEVENTF_KEYUP)
    };
    let clicks = |input: &INPUT| unsafe {
        let flags = input.Anonymous.mi.dwFlags.0;
        input.r#type == INPUT_MOUSE && BUTTONS.iter().any(|button| flags & button != 0)
    };
    let window = if inputs.iter().any(presses) {
        front()
    } else if inputs.iter().any(clicks) {
        let mut point = POINT::default();
        unsafe { GetCursorPos(&mut point) }?;
        let mut hit = open_windows().into_iter();
        hit.find(|it| it.area.contains((point.x, point.y)) && file_name(it) != OWN_LAYER)
    } else {
        return Ok(());
    };
    check_program(&allowed, window.as_ref())
}

pub(in crate::overlay::computer_control) fn check_window(window: &Window) -> Result<()> {
    let Ok(allowed) = std::env::var("CONTROL_ONLY") else {
        return Ok(());
    };
    check_program(&allowed, Some(window))
}

/// Before a picture of the screen is taken for a model.
pub(in crate::overlay::computer_control) fn check_sight() -> Result<()> {
    front().map_or(Ok(()), |window| check_window(&window))
}

/// Titles say what the user is doing.
pub(in crate::overlay::computer_control) fn keep_known(windows: &mut Vec<Window>) {
    windows.retain(|window| check_window(window).is_ok());
}

/// Some tools reach the whole computer, or the browser of the user.
pub(super) fn check_work(work: &Work) -> Result<()> {
    let stays_inside = matches!(
        work,
        Work::Steps(_) | Work::Batch(_) | Work::Look(_) | Work::Read(_) | Work::Window(_)
    );
    if std::env::var_os("CONTROL_ONLY").is_some() && !stays_inside {
        bail!("this tool must not be used now");
    }
    match work {
        Work::Read(_) => check_sight(),
        _ => Ok(()),
    }
}

fn check_program(allowed: &str, window: Option<&Window>) -> Result<()> {
    let program = window.map(file_name).unwrap_or_default();
    if !allowed.split(';').any(|name| name.trim() == program) {
        crate::log_info!("[Control] FENCE: input for {program:?} was held back");
        bail!("this program must not be touched now");
    }
    Ok(())
}

fn file_name(window: &Window) -> String {
    let path = window.program().unwrap_or_default().to_lowercase();
    path.rsplit('\\').next().unwrap_or_default().to_string()
}
