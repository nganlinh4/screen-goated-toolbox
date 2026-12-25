//! Pure target-agreement, staleness and step-note helpers for `aim.rs`.

use super::super::PLACE_WAS_USED;
use crate::overlay::computer_control::eyes::{
    ControlSummary, Screen, Spot, changed_around, changed_share, is_same_name, likeness, plain,
    strip_tab_status,
};
use crate::overlay::computer_control::steps::Target;

/// Maximum model-space drift (0..1000) allowed between an indexed `#id`
/// control center and an explicit `(x, y)` point outside its padded box.
const MAX_ID_DRIFT: f64 = 30.0;
/// Share of the full monitor that must change inside an unchanged foreground
/// window with an unchanged title before rejecting a coordinate as stale
/// (large embedded video players easily animate 40-65% of the screen).
const SAME_PAGE_STALE_SHARE: f64 = 0.78;

/// The kind of a target without a name of its own that was seen at its place,
/// and not only taken to be there because the model said so.
pub(super) const SEEN: &str = "seen";

/// Verify that an indexed `#id` agrees with any accompanying `target.name` or
/// `target.point` so a misread or stale ID can never hijack an explicit label
/// or coordinate.
pub(super) fn by_id_agrees(target: &Target, ctrl: &ControlSummary, screen: Screen) -> bool {
    if let Some(asked) = &target.name
        && likeness(&plain(asked), &plain(&ctrl.name)) == 0.0
    {
        return false;
    }
    if let Some((px, py)) = target.point {
        let pixel = screen.to_pixels(px, py);
        let drift = (f64::from(ctrl.x) - px).hypot(f64::from(ctrl.y) - py);
        if !ctrl.area.with_margin().contains(pixel) && drift > MAX_ID_DRIFT {
            return false;
        }
    }
    true
}

/// Whether name and place say which one of several equal controls is meant,
/// even though no number came with them.
pub(super) fn is_one_of_several(target: &Target, known: &ControlSummary, screen: Screen) -> bool {
    let (Some(name), Some((x, y))) = (&target.name, target.point) else {
        return false;
    };
    known.has_namesake
        && is_same_name(name, &known.name)
        && known.area.with_margin().contains(screen.to_pixels(x, y))
}

/// Check whether a cached target place is stale:
/// - foreground window handle changed, OR
/// - foreground window title changed (tab/page navigation) AND target area changed, OR
/// - same window & title, yet nearly the whole screen (>= 78%) replaced itself.
///
/// Playing media or animations inside the same window and title are never rejected.
pub(super) fn is_stale_against(
    prev_hwnd: Option<isize>,
    cur_hwnd: Option<isize>,
    prev_title: Option<&str>,
    cur_title: Option<&str>,
    before: &[u8],
    after: &[u8],
    place: (i32, i32),
) -> bool {
    if prev_hwnd.is_some_and(|prev| cur_hwnd != Some(prev)) {
        return true;
    }
    if !changed_around(before, after, place) {
        return false;
    }
    let title_changed = match (prev_title, cur_title) {
        (Some(a), Some(b)) => strip_tab_status(a) != strip_tab_status(b),
        _ => false,
    };
    title_changed || changed_share(before, after) >= SAME_PAGE_STALE_SHARE
}

/// Tell the model which control was used whenever it omitted the name or
/// resolved to a differently named control.
pub(in crate::overlay::computer_control::hands::work) fn renamed(
    target: &Target,
    spot: &Spot,
) -> Option<String> {
    if target.is_it() {
        return None;
    }
    let Some(asked) = target.name.as_ref() else {
        let name = spot.name.trim();
        return (!name.is_empty()).then(|| format!("used {name:?}"));
    };
    match spot.kind {
        "" if spot.name == *asked => {
            return Some(format!(
                "nothing is called {asked:?}, {PLACE_WAS_USED}; see in the picture whether it was right"
            ));
        }
        SEEN if spot.name == *asked => {
            return Some(format!(
                "{asked:?} has no name there; it was found by its look"
            ));
        }
        _ => {}
    }
    (plain(asked) != plain(&spot.name)).then(|| format!("used {:?}", spot.name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::overlay::computer_control::eyes::Area;

    const SCREEN: Screen = Screen {
        area: Area {
            left: 0,
            top: 0,
            width: 1000,
            height: 1000,
        },
        number: 1,
        count: 1,
    };

    fn summary(
        id: u32,
        name: &str,
        left: i32,
        top: i32,
        width: i32,
        height: i32,
    ) -> ControlSummary {
        ControlSummary {
            id,
            name: name.to_string(),
            kind: "button",
            state: "",
            focused: false,
            actionable: true,
            area: Area {
                left,
                top,
                width,
                height,
            },
            x: left + width / 2,
            y: top + height / 2,
            mark: 0,
            has_namesake: false,
            owner: None,
        }
    }

    #[test]
    fn name_and_place_single_out_one_of_several() {
        let mut known = summary(3, "Drop", 100, 100, 20, 20);
        known.has_namesake = true;
        let at = |x: f64| Target {
            name: Some("drop".to_string()),
            point: Some((x, 110.0)),
            id: None,
        };
        assert!(is_one_of_several(&at(108.0), &known, SCREEN));
        assert!(!is_one_of_several(&at(300.0), &known, SCREEN));
        known.has_namesake = false;
        assert!(!is_one_of_several(&at(108.0), &known, SCREEN));
    }

    #[test]
    fn by_id_rejects_mismatched_name_or_far_point_and_accepts_consistent_targets() {
        let restore = summary(4, "Restore", 960, 10, 26, 20);
        let wide_bar = summary(1, "Address bar", 100, 40, 700, 30);

        // Conflicting name and far point -> rejected.
        let wrong_both = Target {
            id: Some(4),
            name: Some("Section Tab".to_string()),
            point: Some((473.0, 154.0)),
        };
        assert!(!by_id_agrees(&wrong_both, &restore, SCREEN));

        // Conflicting name even when point is adjacent -> rejected.
        let wrong_name_near = Target {
            id: Some(4),
            name: Some("Home".to_string()),
            point: Some((950.0, 20.0)),
        };
        assert!(!by_id_agrees(&wrong_name_near, &restore, SCREEN));

        // No name, but point far from control -> rejected.
        let far_point_only = Target {
            id: Some(4),
            name: None,
            point: Some((500.0, 500.0)),
        };
        assert!(!by_id_agrees(&far_point_only, &restore, SCREEN));

        // Pure ID without conflicting name or point -> accepted.
        let id_only = Target {
            id: Some(4),
            name: None,
            point: None,
        };
        assert!(by_id_agrees(&id_only, &restore, SCREEN));

        // Matching prefix name + point inside a wide control box -> accepted.
        let wide_hit = Target {
            id: Some(1),
            name: Some("Address".to_string()),
            point: Some((200.0, 55.0)),
        };
        assert!(by_id_agrees(&wide_hit, &wide_bar, SCREEN));
    }

    #[test]
    fn renamed_reports_actual_control_when_name_omitted_or_changed() {
        let spot = Spot {
            area: Area::around((100, 100)),
            name: "Menu".to_string(),
            kind: "button",
            is_written: false,
            password: false,
        };
        assert_eq!(
            renamed(
                &Target {
                    id: Some(2),
                    name: None,
                    point: None
                },
                &spot
            )
            .as_deref(),
            Some("used \"Menu\"")
        );
        assert_eq!(
            renamed(
                &Target {
                    id: None,
                    name: Some("Menu".to_string()),
                    point: None,
                },
                &spot
            ),
            None
        );
        assert_eq!(
            renamed(
                &Target {
                    id: None,
                    name: Some("Home".to_string()),
                    point: None,
                },
                &spot
            )
            .as_deref(),
            Some("used \"Menu\"")
        );
    }

    #[test]
    fn only_a_place_that_nothing_confirmed_is_doubtful() {
        use crate::overlay::computer_control::hands::is_doubtful;

        let target = Target {
            id: None,
            name: Some("gear".to_string()),
            point: Some((100.0, 100.0)),
        };
        let is_doubtful = |kind| {
            let spot = Spot {
                area: Area::around((100, 100)),
                name: "gear".to_string(),
                kind,
                is_written: false,
                password: false,
            };
            is_doubtful(&serde_json::json!({ "notes": [renamed(&target, &spot).unwrap()] }))
        };
        assert!(is_doubtful(""));
        assert!(!is_doubtful(SEEN));
    }

    #[test]
    fn playing_video_in_same_window_is_not_stale_but_window_or_tab_navigation_is() {
        let before = vec![200_u8; 128 * 72];
        let mut large_video_frame = before.clone();
        // 55% of monitor animating (e.g. theater-mode video) with unchanged window title.
        for row in 10..62 {
            large_video_frame[row * 128 + 10..row * 128 + 108].fill(30);
        }
        assert!(!is_stale_against(
            Some(100),
            Some(100),
            Some("Video - Browser"),
            Some("(1) Video - Browser"),
            &before,
            &large_video_frame,
            (500, 450)
        ));
        // Tab navigation inside same HWND changes the window title -> stale.
        assert!(is_stale_against(
            Some(100),
            Some(100),
            Some("Video - Browser"),
            Some("Settings - Browser"),
            &before,
            &large_video_frame,
            (500, 450)
        ));
        // Switching HWND -> stale even if pixels look similar.
        assert!(is_stale_against(
            Some(100),
            Some(200),
            Some("Video - Browser"),
            Some("Other"),
            &before,
            &before,
            (500, 450)
        ));
        // Full-screen replacement (>= 78%) -> stale even with same title.
        let navigated = vec![20_u8; 128 * 72];
        assert!(is_stale_against(
            Some(100),
            Some(100),
            Some("App"),
            Some("App"),
            &before,
            &navigated,
            (500, 450)
        ));
    }
}
