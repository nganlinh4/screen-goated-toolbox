//! Logical mouse buttons versus the physical buttons Win32 input APIs name.
//!
//! Window messages (`WM_LBUTTONDOWN`, ...) name the logical button, already
//! swapped when the user made the right button primary. `GetAsyncKeyState`
//! reports, and `SendInput` button flags inject, the physical button, so both
//! must first map the logical button through the `SM_SWAPBUTTON` setting.

use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VIRTUAL_KEY, VK_LBUTTON, VK_RBUTTON,
};
use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_SWAPBUTTON};

/// The physical virtual key that carries `logical` when the primary and
/// secondary buttons are `swapped`. Non-mouse and middle/X keys pass through.
pub(crate) fn physical_button_vk(logical: VIRTUAL_KEY, swapped: bool) -> VIRTUAL_KEY {
    match logical {
        VK_LBUTTON if swapped => VK_RBUTTON,
        VK_RBUTTON if swapped => VK_LBUTTON,
        other => other,
    }
}

/// The physical virtual key that carries `logical` under the current system
/// button setting.
pub(crate) fn physical_button(logical: VIRTUAL_KEY) -> VIRTUAL_KEY {
    let swapped = unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0;
    physical_button_vk(logical, swapped)
}

/// Whether the logical mouse button `logical` (for example the button a
/// window message reported) is held right now.
pub(crate) fn is_logical_button_down(logical: VIRTUAL_KEY) -> bool {
    let state = unsafe { GetAsyncKeyState(i32::from(physical_button(logical).0)) };
    state < 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::Input::KeyboardAndMouse::{VK_MBUTTON, VK_SHIFT, VK_XBUTTON1};

    #[test]
    fn unswapped_buttons_map_to_themselves() {
        for vk in [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON, VK_XBUTTON1] {
            assert_eq!(physical_button_vk(vk, false), vk);
        }
    }

    #[test]
    fn swapped_primary_and_secondary_trade_physical_keys() {
        assert_eq!(physical_button_vk(VK_LBUTTON, true), VK_RBUTTON);
        assert_eq!(physical_button_vk(VK_RBUTTON, true), VK_LBUTTON);
    }

    #[test]
    fn swap_leaves_middle_extra_and_keyboard_keys_alone() {
        for vk in [VK_MBUTTON, VK_XBUTTON1, VK_SHIFT] {
            assert_eq!(physical_button_vk(vk, true), vk);
        }
    }
}
