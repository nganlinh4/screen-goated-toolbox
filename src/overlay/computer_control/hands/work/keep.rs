//! Keystroke visibility checks delegating movement detection to `sgt_control_core::key`.

use sgt_control_core::key::{KeyChord, KeyCode, only_moves};

/// Whether something new must be seen after these keys. Copying, saving and
/// moving the cursor show little or nothing.
pub(super) fn shows_itself(chords: &[KeyChord]) -> bool {
    chords
        .iter()
        .any(|chord| !has_control(chord) && !only_moves(chord))
}

fn has_control(chord: &[KeyCode]) -> bool {
    chord
        .iter()
        .any(|key| matches!(key, KeyCode::Ctrl | KeyCode::LeftCtrl | KeyCode::RightCtrl))
}

#[cfg(test)]
mod tests {
    use super::*;
    use sgt_control_core::key::parse_key_sequence;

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
                shows_itself(&parse_key_sequence(keys).unwrap()),
                shows,
                "{keys}"
            );
        }
    }
}
