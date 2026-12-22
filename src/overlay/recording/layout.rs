//! Size of the recording overlay, the same on every display.

use crate::overlay::display_placement::WorkArea;

/// The page is laid out at this CSS size and scaled as a whole. Android and
/// `parity-fixtures/preset-system/audio-runtime.json` use the same size.
pub(crate) const WIDTH: f64 = 280.0;
pub(crate) const HEIGHT: f64 = 70.0;

/// Physical size on a display with this work area and scaling. The shape never
/// changes: a display too small for the overlay gets a smaller one.
pub(super) fn physical_size(area: WorkArea, scale: f64) -> (i32, i32) {
    let scale = scale
        .min(f64::from(area.width) / WIDTH)
        .min(f64::from(area.height) / HEIGHT);
    (
        (WIDTH * scale).round() as i32,
        (HEIGHT * scale).round() as i32,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(width: i32, height: i32) -> WorkArea {
        WorkArea {
            x: 0,
            y: 0,
            width,
            height,
        }
    }

    #[test]
    fn every_display_shows_the_same_logical_size() {
        for (width, height, scale) in [
            (1366, 768, 1.0),
            (1920, 1080, 1.0),
            (1920, 1080, 1.25),
            (1920, 1080, 1.5),
            (2560, 1080, 1.0),
            (2256, 1504, 1.5),
            (2880, 1800, 2.0),
            (3440, 1440, 1.0),
            (5120, 1440, 1.25),
            (3840, 2160, 1.0),
            (3840, 2160, 1.75),
            (7680, 4320, 3.0),
            (1080, 1920, 1.0),
            (1600, 2560, 2.25),
        ] {
            let (physical_width, physical_height) = physical_size(area(width, height), scale);
            let label = format!("{width}x{height} at {scale}");
            assert!(
                (f64::from(physical_width) / scale - WIDTH).abs() < 1.0,
                "{label}"
            );
            assert!(
                (f64::from(physical_height) / scale - HEIGHT).abs() < 1.0,
                "{label}"
            );
        }
    }

    #[test]
    fn a_display_too_small_for_the_overlay_keeps_its_shape() {
        assert_eq!(physical_size(area(140, 600), 1.0), (140, 35));
        assert_eq!(physical_size(area(800, 480), 4.0), (800, 200));
    }

    #[test]
    fn the_size_matches_the_shared_contract() {
        let fixture: serde_json::Value = serde_json::from_str(include_str!(
            "../../../parity-fixtures/preset-system/audio-runtime.json"
        ))
        .unwrap();
        let size = &fixture["recording_shell_contract"]["css_size"];
        assert_eq!(size["width"], WIDTH as u64);
        assert_eq!(size["height"], HEIGHT as u64);
    }
}
