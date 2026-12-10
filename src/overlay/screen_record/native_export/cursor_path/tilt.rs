// Static cursor tilt. Which cursor types tilt is one list shared with the
// preview (cursorDynamics.ts shouldCursorTilt): cursor-tilt.json.

use std::sync::LazyLock;

use super::{Pos, get_tilt_rad};
use crate::overlay::screen_record::native_export::config::BackgroundConfig;

#[derive(serde::Deserialize)]
struct CursorTiltTypes {
    prefixes: Vec<String>,
    exact: Vec<String>,
}

static CURSOR_TILT_TYPES: LazyLock<CursorTiltTypes> = LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../screen-record/src/config/cursor-tilt.json"
    ))
    .expect("cursor tilt json must parse")
});

/// Whether this recorded cursor type gets the static tilt offset.
fn should_cursor_tilt(cursor_type: &str) -> bool {
    let t = cursor_type.to_lowercase();
    let types = &*CURSOR_TILT_TYPES;
    types
        .prefixes
        .iter()
        .any(|prefix| t.starts_with(prefix.as_str()))
        || types.exact.contains(&t)
}

/// Step 4 of cursor processing: the static tilt offset.
pub(super) fn apply_cursor_tilt_offset(
    positions: Vec<Pos>,
    bg: Option<&BackgroundConfig>,
) -> Vec<Pos> {
    let tilt_rad = get_tilt_rad(bg);
    if tilt_rad.abs() < 0.0001 {
        return positions;
    }
    positions
        .into_iter()
        .map(|mut p| {
            if should_cursor_tilt(&p.cursor_type) {
                p.cursor_rotation += tilt_rad;
            }
            p
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{Pos, apply_cursor_tilt_offset};
    use crate::overlay::screen_record::native_export::config::BackgroundConfig;

    const GOLDEN: &str =
        include_str!("../../../../../parity-fixtures/render-camera-cursor/golden.json");

    #[test]
    fn tilt_matches_the_preview_for_every_recorded_cursor_type() {
        let golden: serde_json::Value = serde_json::from_str(GOLDEN).expect("golden parses");
        let tolerance = golden["tolerance"].as_f64().unwrap();
        let case = &golden["cursorPrimitives"]["cursorTiltOffset"];
        let bg: BackgroundConfig = serde_json::from_value(serde_json::json!({
            "scale": 1.0, "borderRadius": 0.0, "backgroundType": "solid",
            "shadow": 0.0, "cursorScale": 1.0,
            "cursorTiltAngle": case["tiltAngleDeg"],
        }))
        .expect("background config parses");
        let samples = case["samples"].as_array().expect("samples");
        let positions = samples
            .iter()
            .map(|sample| Pos {
                x: 0.0,
                y: 0.0,
                timestamp: 0.0,
                is_clicked: false,
                cursor_type: sample["cursor_type"].as_str().unwrap().to_string(),
                cursor_rotation: sample["rotationIn"].as_f64().unwrap(),
            })
            .collect();
        let tilted = apply_cursor_tilt_offset(positions, Some(&bg));
        assert_eq!(tilted.len(), samples.len());
        for (position, sample) in tilted.iter().zip(samples) {
            let expected = sample["rotationOut"].as_f64().unwrap();
            assert!(
                (position.cursor_rotation - expected).abs() <= tolerance,
                "{}: export {} vs preview {expected}",
                position.cursor_type,
                position.cursor_rotation
            );
        }
    }
}
