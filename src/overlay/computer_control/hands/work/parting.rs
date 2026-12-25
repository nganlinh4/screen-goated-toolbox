//! Bind closing to the original window even if focus changes.

use windows::Win32::UI::Input::KeyboardAndMouse::{
    VIRTUAL_KEY, VK_CONTROL, VK_F4, VK_LCONTROL, VK_LMENU, VK_MENU, VK_RCONTROL, VK_RMENU, VK_W,
};

use super::{Run, Trouble};
use crate::overlay::computer_control::eyes::{Area, Spot, Window, front, open_windows, scale_at};

/// The button that closes a window, in pixels of a screen without enlargement.
const CORNER: (f64, f64) = (56.0, 48.0);

/// The windows there were when the request began.
#[derive(Default)]
pub(super) struct AtStart {
    front: Option<Window>,
    open: Vec<Window>,
}

impl AtStart {
    pub(super) fn now() -> Self {
        Self {
            front: front(),
            open: open_windows(),
        }
    }

    /// The window in front, when it only came up because the one that was meant
    /// is gone.
    fn uncovered(&self) -> Option<(&Window, Window)> {
        let meant = self.front.as_ref().filter(|window| window.is_gone())?;
        let now = front().filter(|now| self.open.iter().any(|window| window.is_same(now)))?;
        Some((meant, now))
    }
}

impl Run<'_> {
    pub(super) fn click_keeps_other_windows(&self, spot: &Spot) -> Result<(), Trouble> {
        let point = spot.place();
        self.keeps_other_windows(|window| is_in_corner(window.area, point, scale_at(point)))
    }

    pub(super) fn keys_keep_other_windows(
        &self,
        chords: &[Vec<VIRTUAL_KEY>],
    ) -> Result<(), Trouble> {
        self.keeps_other_windows(|_| chords.iter().any(|chord| closes(chord)))
    }

    fn keeps_other_windows(&self, closes: impl Fn(&Window) -> bool) -> Result<(), Trouble> {
        match self.at_start.uncovered() {
            Some((meant, now)) if closes(&now) => Err(Trouble::Problem(
                "window_changed",
                format!(
                    "{:?} is closed already, and this would close {:?}. Nothing was closed. Do it \
                 again only if that is what you want",
                    meant.title, now.title
                ),
            )),
            _ => Ok(()),
        }
    }
}

fn is_in_corner(window: Area, (x, y): (i32, i32), scale: f64) -> bool {
    let from_right = f64::from(window.left + window.width - x);
    let from_top = f64::from(y - window.top);
    window.contains((x, y)) && from_right <= CORNER.0 * scale && from_top <= CORNER.1 * scale
}

fn closes(chord: &[VIRTUAL_KEY]) -> bool {
    let holds = |keys: &[VIRTUAL_KEY]| chord.iter().any(|key| keys.contains(key));
    let control = holds(&[VK_CONTROL, VK_LCONTROL, VK_RCONTROL]);
    let alt = holds(&[VK_MENU, VK_LMENU, VK_RMENU]);
    (alt || control) && holds(&[VK_F4]) || control && holds(&[VK_W])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::overlay::computer_control::hands::keys::parse_key_sequence;

    #[test]
    fn the_closing_button_is_in_the_corner() {
        let window = Area {
            left: 100,
            top: 50,
            width: 800,
            height: 600,
        };
        assert!(is_in_corner(window, (880, 62), 1.0));
        assert!(!is_in_corner(window, (880, 200), 1.0));
        assert!(!is_in_corner(window, (500, 62), 1.0));
        assert!(!is_in_corner(window, (820, 62), 1.0));
        assert!(is_in_corner(window, (820, 62), 1.5));
    }

    #[test]
    fn some_keys_close_a_window() {
        for (keys, expected) in [
            ("alt+f4", true),
            ("ctrl+w", true),
            ("ctrl+f4", true),
            ("w", false),
            ("f4", false),
            ("enter", false),
        ] {
            let chords = parse_key_sequence(keys).unwrap();
            assert_eq!(chords.iter().any(|chord| closes(chord)), expected, "{keys}");
        }
    }
}
