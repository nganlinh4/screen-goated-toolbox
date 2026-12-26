//! High-resolution cropped region inspection for `look`.

use std::fmt::Write as _;

use anyhow::Result;

use super::Shown;
use crate::overlay::computer_control::eyes::{
    Eyes, Screen, Snapshot, View, front, screen_crop_picture,
};
use crate::overlay::computer_control::stage;

const MAX_REGION_CONTROLS: usize = 30;
const MAX_REGION_OCR_LABELS: usize = 35;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::overlay::computer_control) struct Region {
    pub left: f64,
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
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
    let (crop, jpeg) =
        screen_crop_picture(screen, region.left, region.top, region.right, region.bottom)?;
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
    let front_win = front();
    Ok(View {
        screen,
        front_id: front_win.as_ref().map_or(0, |w| w.handle_raw() as u64),
        front_title: front_win.map_or_else(String::new, |w| w.title),
        jpeg,
        notes,
        glance: Vec::new(),
        snapshot: Snapshot::default(),
    })
}
