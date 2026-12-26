use super::*;
use crate::hands_shared::is_doubtful;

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

fn summary(id: usize, name: &str, left: i32, top: i32, width: i32, height: i32) -> ControlSummary {
    ControlSummary {
        id,
        name: name.to_string(),
        kind: "button".to_string(),
        area: Area {
            left,
            top,
            width,
            height,
        },
        x: left + width / 2,
        y: top + height / 2,
        actionable: true,
        ..ControlSummary::default()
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
    assert!(!by_id_agrees(
        &Target {
            id: Some(4),
            name: Some("Section Tab".to_string()),
            point: Some((473.0, 154.0)),
        },
        &restore,
        SCREEN
    ));
    // Conflicting name even when point is adjacent -> rejected.
    assert!(!by_id_agrees(
        &Target {
            id: Some(4),
            name: Some("Home".to_string()),
            point: Some((950.0, 20.0)),
        },
        &restore,
        SCREEN
    ));
    // No name, but point far from control -> rejected.
    assert!(!by_id_agrees(
        &Target {
            id: Some(4),
            name: None,
            point: Some((500.0, 500.0)),
        },
        &restore,
        SCREEN
    ));
    // Pure ID without conflicting name or point -> accepted.
    assert!(by_id_agrees(
        &Target {
            id: Some(4),
            name: None,
            point: None,
        },
        &restore,
        SCREEN
    ));
    // Matching prefix name + point inside a wide control box -> accepted.
    assert!(by_id_agrees(
        &Target {
            id: Some(1),
            name: Some("Address".to_string()),
            point: Some((200.0, 55.0)),
        },
        &wide_bar,
        SCREEN
    ));
}

#[test]
fn renamed_reports_actual_control_when_name_omitted_or_changed() {
    let spot = Spot {
        area: Area::around((100, 100)),
        name: "Menu".to_string(),
        kind: "button".to_string(),
        ..Spot::default()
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
    let target = Target {
        id: None,
        name: Some("gear".to_string()),
        point: Some((100.0, 100.0)),
    };
    let doubtful_for = |kind: &str| {
        let spot = Spot {
            area: Area::around((100, 100)),
            name: "gear".to_string(),
            kind: kind.to_string(),
            ..Spot::default()
        };
        is_doubtful(&serde_json::json!({ "notes": [renamed(&target, &spot).unwrap()] }))
    };
    assert!(doubtful_for(""));
    assert!(!doubtful_for(SEEN));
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

#[test]
fn rejected_target_matches_href_then_mark_then_identity_then_unnamed_place() {
    let area = Area {
        left: 100,
        top: 200,
        width: 80,
        height: 30,
    };
    let rejected = vec![RejectedTarget {
        from_url: Some("https://example.test/list".to_string()),
        resolved_name: "Open".to_string(),
        resolved_kind: "button".to_string(),
        owner: Some("Item A".to_string()),
        mark: Some("node-7".to_string()),
        area: Some(area),
        model_point: Some((140.0, 215.0)),
        dest_url: Some("https://example.test/wrong".to_string()),
        reason: "wrong destination".to_string(),
    }];
    // Different mark + same href -> rejected.
    assert!(is_rejected_target(
        Some("https://example.test/list"),
        &TargetCandidate {
            name: "Other label",
            kind: "link",
            owner: Some("Item B"),
            mark: Some("node-99"),
            href: Some("https://example.test/wrong"),
            ..TargetCandidate::default()
        },
        &rejected
    ));
    // Same mark -> rejected.
    assert!(is_rejected_target(
        Some("https://example.test/list"),
        &TargetCandidate {
            name: "Open",
            kind: "button",
            owner: Some("Item A"),
            mark: Some("node-7"),
            ..TargetCandidate::default()
        },
        &rejected
    ));
    // New mark + same (owner, kind, name) -> rejected.
    assert!(is_rejected_target(
        Some("https://example.test/list"),
        &TargetCandidate {
            name: "open",
            kind: "button",
            owner: Some("item a"),
            mark: Some("node-9"),
            ..TargetCandidate::default()
        },
        &rejected
    ));
    // Different URL scope -> not rejected.
    assert!(!is_rejected_target(
        Some("https://example.test/other"),
        &TargetCandidate {
            name: "Open",
            kind: "button",
            owner: Some("Item A"),
            mark: Some("node-7"),
            href: Some("https://example.test/wrong"),
            ..TargetCandidate::default()
        },
        &rejected
    ));
    // Same area with a different named control -> NOT falsely rejected.
    assert!(!is_rejected_target(
        Some("https://example.test/list"),
        &TargetCandidate {
            name: "Delete",
            kind: "button",
            owner: Some("Item B"),
            mark: Some("node-9"),
            area: Some(area),
            model_point: Some((140.0, 215.0)),
            ..TargetCandidate::default()
        },
        &rejected
    ));
    // Unnamed control at the same area -> rejected when neither side has href/mark/name.
    let unnamed_rejected = vec![RejectedTarget {
        from_url: Some("https://example.test/list".to_string()),
        area: Some(area),
        model_point: Some((140.0, 215.0)),
        reason: "wrong destination".to_string(),
        ..RejectedTarget::default()
    }];
    assert!(is_rejected_target(
        Some("https://example.test/list"),
        &TargetCandidate {
            area: Some(area),
            model_point: Some((142.0, 216.0)),
            ..TargetCandidate::default()
        },
        &unnamed_rejected
    ));
    assert!(!is_rejected_target(
        Some("https://example.test/list"),
        &TargetCandidate {
            area: Some(Area {
                left: 500,
                top: 500,
                width: 80,
                height: 30,
            }),
            model_point: Some((540.0, 515.0)),
            ..TargetCandidate::default()
        },
        &unnamed_rejected
    ));
}
