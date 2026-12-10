//! Maps a physical screen point onto the web document under it, so an OS-level
//! pointer click on a browser surface can be checked against the same
//! page-side consequential-control rule as a CDP click.

use anyhow::{Result, anyhow};
use windows::Win32::Foundation::POINT;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance};
use windows::Win32::UI::Accessibility::{CUIAutomation, IUIAutomation, UIA_DocumentControlTypeId};

/// Physical-pixel `(left, top, right, bottom)` of the OUTERMOST web document
/// that contains `(x, y)`, or `None` when the point is outside every document
/// (browser toolbars, tab strip, native dialogs). Nested frames also expose
/// Document nodes, so the walk keeps the last one before the window root.
pub(in crate::overlay::computer_control) fn document_rect_at(
    x: i32,
    y: i32,
) -> Result<Option<(i32, i32, i32, i32)>> {
    super::with_timeout(
        "document_rect_at",
        3,
        Err(anyhow!("browser document hit-test timed out")),
        move || unsafe {
            let _com = crate::com_scope::ComScope::enter(COINIT_MULTITHREADED);
            let uia: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)?;
            let walker = uia.RawViewWalker()?;
            let mut element = uia.ElementFromPoint(POINT { x, y })?;
            let mut outermost = None;
            for _ in 0..96 {
                if element
                    .CurrentControlType()
                    .is_ok_and(|role| role == UIA_DocumentControlTypeId)
                {
                    let rect = element.CurrentBoundingRectangle()?;
                    outermost = Some((rect.left, rect.top, rect.right, rect.bottom));
                }
                match walker.GetParentElement(&element) {
                    Ok(parent) => element = parent,
                    Err(_) => break,
                }
            }
            Ok(outermost)
        },
    )
}

/// Convert a physical screen point to top-level CSS viewport pixels when the
/// document rectangle and the page's own viewport agree on the scale.
pub(in crate::overlay::computer_control) fn screen_to_css(
    point: (i32, i32),
    document: (i32, i32, i32, i32),
    device_pixel_ratio: f64,
    viewport_css: (f64, f64),
) -> Option<(f64, f64)> {
    let (left, top, right, bottom) = document;
    if device_pixel_ratio <= 0.0 || right <= left || bottom <= top {
        return None;
    }
    let width_css = f64::from(right - left) / device_pixel_ratio;
    let height_css = f64::from(bottom - top) / device_pixel_ratio;
    // The UIA document and the page viewport must describe the same box; a
    // docked panel, a nested document or a stale tree fails this check.
    if (width_css - viewport_css.0).abs() > 2.0 || (height_css - viewport_css.1).abs() > 2.0 {
        return None;
    }
    let (x, y) = point;
    if x < left || x >= right || y < top || y >= bottom {
        return None;
    }
    Some((
        f64::from(x - left) / device_pixel_ratio,
        f64::from(y - top) / device_pixel_ratio,
    ))
}

#[cfg(test)]
mod tests {
    use super::screen_to_css;

    #[test]
    fn maps_only_when_the_document_matches_the_page_viewport() {
        let document = (100, 200, 100 + 1500, 200 + 900);
        assert_eq!(
            screen_to_css((250, 350), document, 1.5, (1000.0, 600.0)),
            Some((100.0, 100.0))
        );
        assert_eq!(
            screen_to_css((250, 350), document, 1.0, (1000.0, 600.0)),
            None
        );
        assert_eq!(
            screen_to_css((99, 350), document, 1.5, (1000.0, 600.0)),
            None
        );
        assert_eq!(screen_to_css((250, 350), document, 0.0, (0.0, 0.0)), None);
    }
}
