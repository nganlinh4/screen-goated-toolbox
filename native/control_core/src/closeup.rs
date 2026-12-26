//! Locates an unnamed target near an approximate position using Gemini
//! Decision 2 (`score` over 21 ordered levels on X and Y, plus `noul`
//! visibility) on an enlarged crop.

use std::time::{Duration, Instant};

use anyhow::Result;

use crate::eyes_shared::settle::attended;
use crate::host::HostEyes;
use crate::judge::{Batch, Evidence, Judge};
use crate::trace;
use crate::types::{Area, Screen};

const ANSWER_WITHIN: Duration = Duration::from_secs(5);
/// 21 ordered buckets (0%, 5%, ..., 100%) on each crop axis.
pub const GRID_STEPS: usize = 20;
pub const VISIBLE_FROM: f64 = 0.45;
pub const CONFIDENCE_FROM: f64 = 0.70;
/// In pixels, some three steps of the grid: a place farther off than this is
/// not the same thing measured less exactly.
const SAME_PLACE: (i32, i32) = (96, 54);

/// Outcome of inspecting an enlarged crop around an approximate point.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Closeup {
    At((i32, i32)),
    /// It is in the crop, but the judge cannot tell where exactly.
    Seen,
    NotThere,
}

impl Closeup {
    /// Where to act when a more exact, but more credulous eye found the thing
    /// at `place`: only on what is really there, and there where it is.
    pub fn confirm(self, place: (i32, i32)) -> Option<(i32, i32)> {
        match self {
            Self::NotThere => None,
            Self::At((x, y))
                if (x - place.0).abs() > SAME_PLACE.0 || (y - place.1).abs() > SAME_PLACE.1 =>
            {
                Some((x, y))
            }
            Self::At(_) | Self::Seen => Some(place),
        }
    }
}

/// Look closely around `place`. `check` ends the search when it fails.
pub fn find<E: From<anyhow::Error>>(
    judge: &Judge,
    eyes: &dyn HostEyes,
    name: &str,
    window: &str,
    screen: Screen,
    place: (i32, i32),
    check: impl Fn() -> Result<(), E>,
) -> Result<Closeup, E> {
    let (area, picture) = eyes.close_up(screen, place)?;
    let note = format!(
        "target={name:?} window={window:?} crop=({},{} {}x{})",
        area.left, area.top, area.width, area.height
    );
    trace::capture_frame("closeup_crop", &picture, Some(&note));
    let judge = judge.clone();
    let (name, window) = (name.to_string(), window.to_string());
    let answer = attended(Instant::now() + ANSWER_WITHIN, check, move || {
        ask(&judge, &name, &window, &picture, area)
    })?;
    Ok(answer.unwrap_or_else(|| Err(anyhow::anyhow!("the close look took too long")))?)
}

/// Evaluate an already-captured crop JPEG with Decision 2.
pub fn ask(judge: &Judge, name: &str, window: &str, picture: &[u8], area: Area) -> Result<Closeup> {
    let x_levels: Vec<String> = (0..=GRID_STEPS)
        .map(|i| format!("Horizontal center at {}% from left edge", i * 5))
        .collect();
    let y_levels: Vec<String> = (0..=GRID_STEPS)
        .map(|i| format!("Vertical center at {}% from top edge", i * 5))
        .collect();
    let evidence = Evidence::default()
        .sharp_picture(picture)
        .text(&format!(
            "Enlarged crop of window {window:?}. Locate the exact center of {name:?} (it may be an icon without text)."
        ));
    let batch = Batch::default()
        .noul("visible", "Is the requested target visible in this crop?")
        .score(
            "x",
            "Horizontal position of the target center from left (0%) to right (100%).",
            &x_levels,
        )
        .score(
            "y",
            "Vertical position of the target center from top (0%) to bottom (100%).",
            &y_levels,
        );
    let answers = judge.decide(evidence, batch, ANSWER_WITHIN)?;
    let visible = answers.noul("visible")?;
    let (x_score, x_conf) = answers.score("x")?;
    let (y_score, y_conf) = answers.score("y")?;
    let res = resolve(visible, (x_score, x_conf), (y_score, y_conf), area);
    trace::capture_json(
        "closeup_result",
        serde_json::json!({
            "name": name,
            "visible": visible,
            "x_score": x_score,
            "x_conf": x_conf,
            "y_score": y_score,
            "y_conf": y_conf,
            "result": format!("{res:?}"),
        }),
    );
    Ok(res)
}

/// Convert Decision 2 visibility and 21-level X/Y scores into screen pixels.
pub fn resolve(
    visible: f64,
    (x_score, x_conf): (f64, f64),
    (y_score, y_conf): (f64, f64),
    area: Area,
) -> Closeup {
    if visible < VISIBLE_FROM {
        return Closeup::NotThere;
    }
    if x_conf < CONFIDENCE_FROM || y_conf < CONFIDENCE_FROM {
        return Closeup::Seen;
    }
    let along = |score: f64, start: i32, size: i32| {
        let share = (score / GRID_STEPS as f64).clamp(0.0, 1.0);
        start + (share * f64::from(size)).round() as i32
    };
    Closeup::At((
        along(x_score, area.left, area.width),
        along(y_score, area.top, area.height),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: Area = Area {
        left: 100,
        top: 50,
        width: 640,
        height: 360,
    };

    #[test]
    fn a_place_in_the_piece_becomes_a_place_on_the_screen() {
        assert_eq!(
            resolve(0.95, (5.0, 0.94), (10.0, 0.92), AREA),
            Closeup::At((260, 230))
        );
        assert_eq!(
            resolve(0.20, (5.0, 0.94), (10.0, 0.92), AREA),
            Closeup::NotThere
        );
        assert_eq!(
            resolve(0.95, (5.0, 0.50), (10.0, 0.92), AREA),
            Closeup::Seen
        );
    }

    #[test]
    fn a_found_place_counts_only_when_the_thing_is_seen() {
        let found = (300, 200);
        assert_eq!(Closeup::NotThere.confirm(found), None);
        assert_eq!(Closeup::Seen.confirm(found), Some(found));
        assert_eq!(Closeup::At((330, 220)).confirm(found), Some(found));
        assert_eq!(Closeup::At((600, 220)).confirm(found), Some((600, 220)));
    }
}
