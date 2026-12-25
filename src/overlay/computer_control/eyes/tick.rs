//! Tick boxes, which can say whether they are ticked.
//!
//! Some programs call the whole frame around a group its tick box. A click in
//! the middle of that does nothing, and with a film playing behind it nobody
//! notices.

use windows::Win32::Foundation::POINT;
use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromPoint};
use windows::Win32::UI::Accessibility::{
    IUIAutomationElement, IUIAutomationTogglePattern, ToggleState_Off, ToggleState_On,
    UIA_TogglePatternId,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};

use super::capture::Area;

pub(in crate::overlay::computer_control) struct Tick(IUIAutomationTogglePattern);

impl Tick {
    pub(super) fn new(element: &IUIAutomationElement) -> Option<Self> {
        unsafe { element.GetCurrentPatternAs(UIA_TogglePatternId) }
            .ok()
            .map(Self)
    }

    pub(in crate::overlay::computer_control) fn is_on(&self) -> Option<bool> {
        match unsafe { self.0.CurrentToggleState() }.ok()? {
            state if state == ToggleState_On => Some(true),
            state if state == ToggleState_Off => Some(false),
            _ => None,
        }
    }

    /// Without the mouse.
    pub(in crate::overlay::computer_control) fn flip(&self) {
        if let Err(error) = unsafe { self.0.Toggle() } {
            crate::log_info!("[Control] the tick box cannot be switched: {error:?}");
        }
    }
}

/// Where the box itself is: in the corner when the area is a whole group.
pub(super) fn place_of_box(area: Area, scale: f64) -> (i32, i32) {
    let pixels = |size: f64| (size * scale).round() as i32;
    if area.height <= pixels(TALLEST_LINE) {
        return area.center();
    }
    (
        area.left + pixels(IN_CORNER.0),
        area.top + pixels(IN_CORNER.1),
    )
}

/// How much the screen at this point is enlarged.
pub(in crate::overlay::computer_control) fn scale_at((x, y): (i32, i32)) -> f64 {
    let (mut dots, mut dots_down) = (0, 0);
    unsafe {
        let monitor = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dots, &mut dots_down);
    }
    f64::from(dots.max(96)) / 96.0
}

/// In pixels of a screen without enlargement.
const TALLEST_LINE: f64 = 64.0;
const IN_CORNER: (f64, f64) = (14.0, 9.0);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_box_of_a_group_is_in_its_corner() {
        let line = Area {
            left: 100,
            top: 200,
            width: 180,
            height: 20,
        };
        assert_eq!(place_of_box(line, 1.0), line.center());
        let group = Area {
            height: 170,
            ..line
        };
        assert_eq!(place_of_box(group, 1.0), (114, 209));
        assert_eq!(place_of_box(group, 2.0), (128, 218));
        let tall_line = Area {
            height: 100,
            ..line
        };
        assert_eq!(place_of_box(tall_line, 2.0), tall_line.center());
    }
}
