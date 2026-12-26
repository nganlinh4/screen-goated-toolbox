//! Portable key and pointer vocabulary shared by step parsing and host executors.

use anyhow::{Result, anyhow};
use serde::{Deserialize, Serialize};

/// Logical mouse button.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Button {
    Left,
    Right,
    Middle,
}

/// Cardinal scroll or motion direction.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    Up,
    Down,
    Left,
    Right,
}

impl Direction {
    pub fn word(self) -> &'static str {
        match self {
            Self::Up => "up",
            Self::Down => "down",
            Self::Left => "left",
            Self::Right => "right",
        }
    }
}

/// OS-independent keyboard key identifier.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyCode {
    Ctrl,
    Alt,
    Shift,
    LeftCtrl,
    RightCtrl,
    LeftAlt,
    RightAlt,
    LeftShift,
    RightShift,
    LeftMeta,
    RightMeta,
    Apps,
    Enter,
    Tab,
    Escape,
    Space,
    Backspace,
    Delete,
    Insert,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    PrintScreen,
    Pause,
    Minus,
    Equal,
    Comma,
    Period,
    Slash,
    Semicolon,
    Quote,
    Backquote,
    BracketLeft,
    BracketRight,
    Backslash,
    NavBack,
    NavHome,
    Recents,
    Notifications,
    QuickSettings,
    /// Function key `F1..=F24`.
    F(u8),
    /// Lowercase ASCII letter `'a'..='z'`.
    Letter(char),
    /// ASCII digit `'0'..='9'`.
    Digit(char),
}

/// Keys pressed simultaneously in one chord.
pub type KeyChord = Vec<KeyCode>;

/// Parse a sequence of key chords: `,` separates sequential chords, `+` joins
/// simultaneous keys inside one chord, and each token is a key name or single
/// unshifted character.
pub fn parse_key_sequence(combo: &str) -> Result<Vec<KeyChord>> {
    if combo.trim().is_empty() {
        return Err(anyhow!("empty key combination"));
    }
    combo
        .split(',')
        .enumerate()
        .map(|(group_index, group)| {
            if group.trim().is_empty() {
                return Err(anyhow!("empty key group at position {}", group_index + 1));
            }
            group
                .split('+')
                .map(str::trim)
                .map(|token| {
                    if token.is_empty() {
                        Err(anyhow!("empty key in group {}", group_index + 1))
                    } else {
                        token_to_key(token).ok_or_else(|| anyhow!("unknown key: {token}"))
                    }
                })
                .collect()
        })
        .collect()
}

/// Resolve one key token. Punctuation keys are named by their physical US
/// position (`minus`, `bracketleft`, ...) because `,` and `+` are grammar.
pub fn token_to_key(token: &str) -> Option<KeyCode> {
    let lower = token.to_ascii_lowercase();
    let key = match lower.as_str() {
        "ctrl" | "control" => KeyCode::Ctrl,
        "alt" => KeyCode::Alt,
        "shift" => KeyCode::Shift,
        "lctrl" | "leftctrl" => KeyCode::LeftCtrl,
        "rctrl" | "rightctrl" => KeyCode::RightCtrl,
        "lalt" | "leftalt" => KeyCode::LeftAlt,
        "ralt" | "rightalt" | "altgr" => KeyCode::RightAlt,
        "lshift" | "leftshift" => KeyCode::LeftShift,
        "rshift" | "rightshift" => KeyCode::RightShift,
        "win" | "super" | "meta" | "cmd" | "lwin" => KeyCode::LeftMeta,
        "rwin" => KeyCode::RightMeta,
        "apps" | "menu" | "contextmenu" => KeyCode::Apps,
        "enter" | "return" => KeyCode::Enter,
        "tab" => KeyCode::Tab,
        "esc" | "escape" => KeyCode::Escape,
        "space" | "spacebar" => KeyCode::Space,
        "backspace" | "back" => KeyCode::Backspace,
        "delete" | "del" => KeyCode::Delete,
        "insert" | "ins" => KeyCode::Insert,
        "up" => KeyCode::Up,
        "down" => KeyCode::Down,
        "left" => KeyCode::Left,
        "right" => KeyCode::Right,
        "home" => KeyCode::Home,
        "end" => KeyCode::End,
        "pageup" | "pgup" => KeyCode::PageUp,
        "pagedown" | "pgdn" => KeyCode::PageDown,
        "printscreen" | "prtsc" => KeyCode::PrintScreen,
        "pause" => KeyCode::Pause,
        "minus" => KeyCode::Minus,
        "equal" | "equals" => KeyCode::Equal,
        "comma" => KeyCode::Comma,
        "period" | "dot" => KeyCode::Period,
        "slash" => KeyCode::Slash,
        "semicolon" => KeyCode::Semicolon,
        "quote" | "apostrophe" => KeyCode::Quote,
        "backquote" | "grave" | "backtick" => KeyCode::Backquote,
        "bracketleft" => KeyCode::BracketLeft,
        "bracketright" => KeyCode::BracketRight,
        "backslash" => KeyCode::Backslash,
        "nav_back" | "browser_back" | "android_back" => KeyCode::NavBack,
        "nav_home" | "home_screen" => KeyCode::NavHome,
        "recents" => KeyCode::Recents,
        "notifications" => KeyCode::Notifications,
        "quick_settings" => KeyCode::QuickSettings,
        _ => return function_key(&lower).or_else(|| single_character(&lower)),
    };
    Some(key)
}

fn function_key(lower: &str) -> Option<KeyCode> {
    let number: u8 = lower.strip_prefix('f')?.parse().ok()?;
    (1..=24).contains(&number).then_some(KeyCode::F(number))
}

fn single_character(lower: &str) -> Option<KeyCode> {
    let mut chars = lower.chars();
    let (Some(c), None) = (chars.next(), chars.next()) else {
        return None;
    };
    if c.is_ascii_lowercase() {
        return Some(KeyCode::Letter(c));
    }
    if c.is_ascii_digit() {
        return Some(KeyCode::Digit(c));
    }
    (c == ' ').then_some(KeyCode::Space)
}

/// Keys belonging to the extended hardware scan-code set (useful for desktop backends).
pub fn is_extended_key(key: KeyCode) -> bool {
    matches!(
        key,
        KeyCode::Left
            | KeyCode::Up
            | KeyCode::Right
            | KeyCode::Down
            | KeyCode::Home
            | KeyCode::End
            | KeyCode::PageUp
            | KeyCode::PageDown
            | KeyCode::Insert
            | KeyCode::Delete
            | KeyCode::LeftMeta
            | KeyCode::RightMeta
            | KeyCode::RightCtrl
            | KeyCode::RightAlt
            | KeyCode::Apps
            | KeyCode::PrintScreen
    )
}

/// Chords handled by the operating system shell rather than the active app.
pub fn is_system_chord(chord: &[KeyCode]) -> bool {
    chord.contains(&KeyCode::LeftMeta)
        || chord.contains(&KeyCode::RightMeta)
        || (chord.contains(&KeyCode::Alt) && chord.contains(&KeyCode::Tab))
}

/// Chords that only move the cursor or focus without invoking a command.
pub fn only_moves(chord: &[KeyCode]) -> bool {
    match chord {
        [KeyCode::Tab | KeyCode::PageUp | KeyCode::PageDown] => true,
        [
            KeyCode::Left
            | KeyCode::Right
            | KeyCode::Up
            | KeyCode::Down
            | KeyCode::Home
            | KeyCode::End,
        ] => true,
        [
            KeyCode::Ctrl,
            KeyCode::Left | KeyCode::Right | KeyCode::Home | KeyCode::End,
        ] => true,
        [KeyCode::Shift, key] => only_moves(&[*key]),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_letter_and_named_keys() {
        assert_eq!(token_to_key("c"), Some(KeyCode::Letter('c')));
        assert_eq!(token_to_key("C"), Some(KeyCode::Letter('c')));
        assert_eq!(token_to_key("Ctrl"), Some(KeyCode::Ctrl));
        assert_eq!(token_to_key("enter"), Some(KeyCode::Enter));
        assert_eq!(token_to_key("F5"), Some(KeyCode::F(5)));
        assert_eq!(token_to_key("9"), Some(KeyCode::Digit('9')));
        assert!(token_to_key("nope").is_none());
    }

    #[test]
    fn expresses_punctuation_insert_apps_and_high_function_keys() {
        for (token, expected) in [
            ("minus", KeyCode::Minus),
            ("equal", KeyCode::Equal),
            ("comma", KeyCode::Comma),
            ("period", KeyCode::Period),
            ("slash", KeyCode::Slash),
            ("bracketleft", KeyCode::BracketLeft),
            ("semicolon", KeyCode::Semicolon),
            ("insert", KeyCode::Insert),
            ("contextmenu", KeyCode::Apps),
            ("F13", KeyCode::F(13)),
            ("f24", KeyCode::F(24)),
        ] {
            assert_eq!(token_to_key(token), Some(expected), "{token}");
        }
        assert!(token_to_key("f25").is_none() && token_to_key("f0").is_none());
    }

    #[test]
    fn menu_names_the_context_menu_key_not_alt() {
        assert_eq!(token_to_key("menu"), Some(KeyCode::Apps));
        assert_eq!(token_to_key("alt"), Some(KeyCode::Alt));
        let sequence = parse_key_sequence("shift+menu").unwrap();
        assert_eq!(sequence, [vec![KeyCode::Shift, KeyCode::Apps]]);
    }

    #[test]
    fn unshifted_space_resolves_and_shifted_symbols_are_rejected() {
        assert_eq!(single_character(" "), Some(KeyCode::Space));
        assert_eq!(single_character("!"), None);
        assert_eq!(single_character("ab"), None);
    }

    #[test]
    fn right_modifiers_and_apps_keys_are_extended() {
        for key in [
            KeyCode::LeftMeta,
            KeyCode::RightMeta,
            KeyCode::RightCtrl,
            KeyCode::RightAlt,
            KeyCode::Apps,
            KeyCode::Insert,
        ] {
            assert!(is_extended_key(key));
        }
        for key in [
            KeyCode::LeftCtrl,
            KeyCode::LeftAlt,
            KeyCode::Shift,
            KeyCode::Enter,
        ] {
            assert!(!is_extended_key(key));
        }
    }

    #[test]
    fn parses_sequential_chords_and_rejects_empty_groups() {
        let sequence = parse_key_sequence("Ctrl+Shift+K, Tab").unwrap();
        assert_eq!(
            sequence,
            vec![
                vec![KeyCode::Ctrl, KeyCode::Shift, KeyCode::Letter('k')],
                vec![KeyCode::Tab],
            ]
        );
        assert_eq!(
            parse_key_sequence("ctrl+minus").unwrap(),
            vec![vec![KeyCode::Ctrl, KeyCode::Minus]]
        );
        let error = parse_key_sequence("A, ,B").unwrap_err();
        assert!(error.to_string().contains("empty key group"));
    }

    #[test]
    fn identifies_system_and_movement_chords() {
        assert!(is_system_chord(&[KeyCode::LeftMeta, KeyCode::Letter('r')]));
        assert!(is_system_chord(&[KeyCode::Alt, KeyCode::Tab]));
        assert!(!is_system_chord(&[KeyCode::Ctrl, KeyCode::Letter('s')]));
        assert!(only_moves(&[KeyCode::Shift, KeyCode::End]));
        assert!(only_moves(&[KeyCode::Ctrl, KeyCode::Right]));
        assert!(!only_moves(&[KeyCode::Ctrl, KeyCode::Letter('n')]));
    }

    #[test]
    fn parses_portable_system_navigation_keys_without_breaking_backspace_or_home() {
        assert_eq!(token_to_key("back"), Some(KeyCode::Backspace));
        assert_eq!(token_to_key("home"), Some(KeyCode::Home));
        assert_eq!(token_to_key("nav_back"), Some(KeyCode::NavBack));
        assert_eq!(token_to_key("nav_home"), Some(KeyCode::NavHome));
        assert_eq!(token_to_key("recents"), Some(KeyCode::Recents));
        assert_eq!(token_to_key("notifications"), Some(KeyCode::Notifications));
        assert_eq!(token_to_key("quick_settings"), Some(KeyCode::QuickSettings));
    }
}
