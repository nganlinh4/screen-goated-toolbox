//! Draw the selection and retain its outline during handoff.
use super::state::*;
use crate::APP;
use crate::overlay::selection_surface::Frame;
use windows::Win32::Foundation::HWND;

/// Draw the current selection without retaining the capture outside its owner.
pub fn sync_layered_window_contents(hwnd: HWND) {
    let state = session();
    let dim = state
        .zoom_alpha_override
        .unwrap_or(u8::MAX)
        .min(state.current_alpha);
    let selection = selection_outline_visible(state.is_dragging, state.is_selection_committed)
        .then(|| state.normalized_rect());
    let frame = Frame {
        selection,
        dim,
        // Fade the whole surface, including the opaque outline.
        opacity: exit_surface_opacity(state.current_alpha, state.fade_out_start_alpha),
        decorate: super::region_editor::active().then_some(super::region_editor_paint::paint),
    };
    SURFACE.draw(hwnd, frame, |restore| {
        if let Ok(guard) = APP.lock()
            && let Some(source) = guard.screenshot_handle.as_ref()
        {
            restore(source);
        }
    });
}

fn selection_outline_visible(is_dragging: bool, is_committed: bool) -> bool {
    is_dragging || is_committed
}

fn exit_surface_opacity(current_alpha: u8, start_alpha: Option<u8>) -> u8 {
    let Some(start_alpha) = start_alpha else {
        return 255;
    };
    let progress = (f32::from(current_alpha) / f32::from(start_alpha.max(1))).clamp(0.0, 1.0);
    (255.0 * progress * progress * (3.0 - 2.0 * progress)).round() as u8
}

#[cfg(test)]
mod tests {
    use super::{exit_surface_opacity, selection_outline_visible};

    #[test]
    fn exit_fades_opaque_border_and_frozen_surface_to_zero() {
        assert_eq!(exit_surface_opacity(1, None), 255);
        for start in [1, 40, 80, 120] {
            assert_eq!(exit_surface_opacity(start, Some(start)), 255);
            assert_eq!(exit_surface_opacity(0, Some(start)), 0);
            let mut previous = 255;
            for current in (0..=start).rev() {
                let opacity = exit_surface_opacity(current, Some(start));
                assert!(opacity <= previous);
                previous = opacity;
            }
        }
        assert_eq!(exit_surface_opacity(60, Some(120)), 128);
        assert!(exit_surface_opacity(12, Some(120)) < 10);
    }

    #[test]
    fn committed_selection_keeps_its_outline_after_mouse_release() {
        assert!(selection_outline_visible(true, false));
        assert!(selection_outline_visible(false, true));
        assert!(!selection_outline_visible(false, false));
    }
}
