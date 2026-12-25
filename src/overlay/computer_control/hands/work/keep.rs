//! Keystroke visibility checks.

use windows::Win32::UI::Input::KeyboardAndMouse::{
    VIRTUAL_KEY, VK_CONTROL, VK_LCONTROL, VK_RCONTROL,
};

use crate::overlay::computer_control::hands::keys::only_moves;

/// Whether something new must be seen after these keys. Copying, saving and
/// moving the cursor show little or nothing.
pub(super) fn shows_itself(chords: &[Vec<VIRTUAL_KEY>]) -> bool {
    chords
        .iter()
        .any(|chord| !has_control(chord) && !only_moves(chord))
}

fn has_control(chord: &[VIRTUAL_KEY]) -> bool {
    let controls = [VK_CONTROL, VK_LCONTROL, VK_RCONTROL];
    chord.iter().any(|key| controls.contains(key))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::overlay::computer_control::hands::keys::parse_key_sequence;

    #[test]
    fn copying_saving_and_moving_show_nothing_new() {
        for (keys, shows) in [
            ("enter", true),
            ("alt+f", true),
            ("ctrl+c", false),
            ("ctrl+s", false),
            ("shift+down", false),
        ] {
            assert_eq!(
                shows_itself(&[parse_key_sequence(keys).unwrap()].concat()),
                shows,
                "{keys}"
            );
        }
    }
}
