//! `look` request parsing and high-resolution cropped region inspection.

use std::fmt::Write as _;

use anyhow::Result;
use serde_json::Value;

use super::Shown;
use crate::overlay::computer_control::eyes::{Eyes, Screen, Snapshot, View, front};
use crate::overlay::computer_control::stage;

const MIN_REGION_SPAN: f64 = 20.0;
const MAX_REGION_CONTROLS: usize = 30;
const MAX_REGION_OCR_LABELS: usize = 35;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::overlay::computer_control) struct Region {
    pub left: f64,
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(in crate::overlay::computer_control) struct Request {
    pub screen: Option<usize>,
    pub region: Option<Region>,
}

pub(in crate::overlay::computer_control) fn parse(args: &Value) -> Result<Request, String> {
    let screen = args
        .get("screen")
        .and_then(Value::as_u64)
        .map(|n| n as usize);
    let num = |k: &str| args.get(k).and_then(Value::as_f64);
    let bounds = [num("left"), num("top"), num("right"), num("bottom")];
    let present = bounds.iter().filter(|v| v.is_some()).count();
    let region = match present {
        0 => None,
        4 => {
            let [Some(l), Some(t), Some(r), Some(b)] = bounds else {
                unreachable!()
            };
            let clamp = |v: f64| v.clamp(0.0, 1000.0);
            let (left, top, right, bottom) = (clamp(l), clamp(t), clamp(r), clamp(b));
            if right - left < MIN_REGION_SPAN || bottom - top < MIN_REGION_SPAN {
                return Err(
                    "zoom region requires right > left + 20 and bottom > top + 20 (in 0..1000)"
                        .into(),
                );
            }
            Some(Region {
                left,
                top,
                right,
                bottom,
            })
        }
        _ => {
            return Err(
                "pass all four of left, top, right, bottom (0..1000) to zoom, or omit all four"
                    .into(),
            );
        }
    };
    Ok(Request { screen, region })
}

/// Capture a sharp zoomed sub-region without replacing the cached full-screen
/// snapshot used for `#id` and coordinate resolution. Runs fast Windows OCR on
/// the cropped pixels so text inside `<canvas>`, games, and images gets exact
/// full-screen `0..1000` centers and bounding boxes.
pub(super) fn zoom_view(
    eyes: &Eyes,
    screen: Screen,
    region: Region,
    shown: Option<&Shown>,
) -> Result<View> {
    let (crop, jpeg) = screen.crop_picture(region.left, region.top, region.right, region.bottom)?;
    let (ml, mt) = screen.to_model((crop.left, crop.top));
    let (mr, mb) = screen.to_model((crop.left + crop.width, crop.top + crop.height));
    let mut notes = format!(
        "Zoomed region of {}x{} px screen: left={ml} top={mt} right={mr} bottom={mb} ({}x{} px crop). \
         All do and show coordinates still use full-screen 0..1000 coordinates (x in {ml}..{mr}, y in {mt}..{mb}).\n",
        screen.area.width, screen.area.height, crop.width, crop.height
    );
    if let Some(overlays) = stage::active_summary() {
        let _ = writeln!(notes, "Overlays on screen: {overlays}");
    }
    if let Some(shown) = shown
        && shown.screen == screen
    {
        let inside: Vec<String> = shown
            .controls
            .iter()
            .filter(|c| crop.contains(c.area.center()))
            .take(MAX_REGION_CONTROLS)
            .map(|c| format!("#{} {} {:?} {},{}", c.id, c.kind, c.name, c.x, c.y))
            .collect();
        if !inside.is_empty() {
            let _ = writeln!(notes, "Controls inside crop: {}", inside.join("; "));
        }
    }
    let ocr_labels: Vec<String> = eyes
        .written_in_area(crop)
        .into_iter()
        .filter(|s| !s.name.trim().is_empty())
        .take(MAX_REGION_OCR_LABELS)
        .map(|s| {
            let (cx, cy) = screen.to_model(s.area.center());
            let (l, t) = screen.to_model((s.area.left, s.area.top));
            let (r, b) = screen.to_model((s.area.left + s.area.width, s.area.top + s.area.height));
            format!("{:?} {},{} [{l},{t}-{r},{b}]", s.name, cx, cy)
        })
        .collect();
    if !ocr_labels.is_empty() {
        let _ = writeln!(
            notes,
            "Visible text in crop (full-screen 0..1000 center [l,t-r,b]): {}",
            ocr_labels.join("; ")
        );
    }
    Ok(View {
        screen,
        front: front(),
        jpeg,
        notes,
        glance: Vec::new(),
        snapshot: Snapshot::default(),
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn parse_accepts_full_screen_and_valid_zoom_regions() {
        assert_eq!(parse(&json!({})).unwrap(), Request::default());
        assert_eq!(
            parse(&json!({"screen": 2})).unwrap(),
            Request {
                screen: Some(2),
                region: None,
            }
        );
        let zoom = parse(&json!({"left": 380, "top": 420, "right": 620, "bottom": 860})).unwrap();
        assert_eq!(
            zoom.region,
            Some(Region {
                left: 380.0,
                top: 420.0,
                right: 620.0,
                bottom: 860.0,
            })
        );
        assert!(parse(&json!({"left": 380, "top": 420})).is_err());
        assert!(parse(&json!({"left": 500, "top": 400, "right": 505, "bottom": 600})).is_err());
    }
}
