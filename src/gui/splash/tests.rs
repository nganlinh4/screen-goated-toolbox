use super::*;

#[test]
fn a_dismissal_during_the_intro_is_kept_until_the_title_stands() {
    let mut requested = false;
    assert!(!dismissal_due(false, 0.10, &mut requested));
    assert!(!dismissal_due(true, 0.20, &mut requested));
    assert!(!dismissal_due(
        false,
        CLICK_READY_TIME - 0.01,
        &mut requested
    ));
    assert!(dismissal_due(false, CLICK_READY_TIME, &mut requested));
}

#[test]
fn dismiss_keys_work_and_do_not_reach_the_interface_beneath() {
    let press = |key| {
        let ctx = egui::Context::default();
        let input = egui::RawInput {
            events: vec![egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            ..Default::default()
        };
        let mut seen = (false, false);
        let mut output = ctx.run_ui(input, |ui| {
            let dismissed = dismiss_key_pressed(ui.ctx());
            seen = (dismissed, ui.input(|i| i.key_pressed(key)));
        });
        output.textures_delta.clear();
        seen
    };
    for key in DISMISS_KEYS {
        assert_eq!(press(key), (true, false), "{key:?}");
    }
    assert_eq!(press(egui::Key::A), (false, true));
}

#[test]
fn the_interface_takes_input_only_once_it_can_be_seen() {
    const { assert!(EXIT_INPUT_RELEASE < EXIT_DURATION) };
    let w = canvas::BASE_W;
    for pal in palette::NIGHT.iter().chain(palette::DAY.iter()) {
        let mut scene = SyzygyScene::new(pal, w, true);
        scene.render(2.0, Some(EXIT_INPUT_RELEASE));
        let clear = scene.pixels().iter().filter(|p| p.a() < 128).count();
        assert!(clear > w * H * 9 / 10, "{}: only {clear} clear", pal.name);
    }
}

#[test]
fn switching_moods_wipes_from_the_old_picture_to_the_new_one() {
    let w = canvas::BASE_W;
    let (night, day) = (&palette::NIGHT[0], &palette::DAY[0]);
    let mut scene = SyzygyScene::new(night, w, true);
    scene.render(3.0, None);
    let before = scene.pixels().to_vec();
    scene.switch_mood(day, 3.0);
    let same = |a: &[Color32], b: &[Color32]| a.iter().zip(b).filter(|(x, y)| x == y).count();

    scene.render(3.0, None);
    assert!(same(scene.pixels(), &before) > w * H * 9 / 10);
    scene.render(3.2, None);
    assert!(scene.pixels().iter().all(|p| p.a() == 255));
    let halfway = same(scene.pixels(), &before);
    assert!(halfway > w * H / 10 && halfway < w * H * 9 / 10);

    scene.render(4.0, None);
    let mut fresh = SyzygyScene::new(day, w, true);
    fresh.render(4.0, None);
    assert_eq!(same(scene.pixels(), fresh.pixels()), w * H);
}

#[test]
fn an_untouched_focused_splash_leaves_only_after_the_unattended_delay() {
    let mut last = None;
    let deadline = 5.0 + UNATTENDED_EXIT_DELAY;
    assert!(!unattended_exit_due(false, 5.0, &mut last));
    assert!(!unattended_exit_due(
        false,
        5.0 + f64::from(SETTLE_DURATION),
        &mut last
    ));
    assert!(!unattended_exit_due(false, deadline - 0.1, &mut last));
    assert!(unattended_exit_due(false, deadline, &mut last));
    assert!(!unattended_exit_due(true, deadline + 1.0, &mut last));
    assert!(!unattended_exit_due(
        false,
        deadline + 1.0 + UNATTENDED_EXIT_DELAY - 0.1,
        &mut last
    ));
    const { assert!(UNATTENDED_EXIT_DELAY > AUTO_EXIT_DELAY) };
}

#[test]
fn splash_clock_holds_until_ready_and_clamps_startup_hitches() {
    let mut last = None;
    assert_eq!(advance_clock(false, 1.0, &mut last), 0.0);
    assert_eq!(advance_clock(false, 2.5, &mut last), 0.0);
    assert_eq!(advance_clock(true, 2.6, &mut last), 0.0);
    assert!((f64::from(advance_clock(true, 3.2, &mut last)) - MAX_FRAME_DT).abs() < 1e-6);
}

#[test]
fn background_exit_waits_for_the_full_grace_period() {
    let mut since = None;
    let deadline = 100.0 + AUTO_EXIT_DELAY;
    assert!(!background_exit_due(false, 100.0, &mut since));
    assert!(!background_exit_due(false, deadline - 0.1, &mut since));
    assert!(background_exit_due(false, deadline, &mut since));
}

#[test]
fn refocusing_restarts_the_grace_period() {
    let mut since = None;
    assert!(!background_exit_due(false, 100.0, &mut since));
    assert!(!background_exit_due(true, 105.0, &mut since));
    assert_eq!(since, None);
    let deadline = 106.0 + AUTO_EXIT_DELAY;
    assert!(!background_exit_due(false, 106.0, &mut since));
    assert!(!background_exit_due(false, deadline - 0.1, &mut since));
    assert!(background_exit_due(false, deadline, &mut since));
}

#[test]
fn all_ten_palettes_stay_opaque_until_exit_and_clear_completely() {
    let w = canvas::BASE_W;
    for pal in palette::NIGHT.iter().chain(palette::DAY.iter()) {
        let mut scene = SyzygyScene::new(pal, w, false);
        scene.render(0.0, None);
        assert!(
            scene.pixels().iter().all(|p| p.a() == 255),
            "{}: frame 0 must be fully opaque",
            pal.name
        );
        for step in 1..=20 {
            let t = step as f32 * 0.08;
            scene.advance(t, None);
            scene.render(t, None);
        }
        assert!(
            scene.pixels().iter().all(|p| p.a() == 255),
            "{}: settled frame must be fully opaque",
            pal.name
        );
        scene.advance(2.0, Some(0.35));
        scene.render(2.0, Some(0.35));
        let cleared = scene.pixels().iter().filter(|p| p.a() < 255).count();
        assert!(
            cleared > w * H / 10 && cleared < w * H * 9 / 10,
            "{}: mid-exit should partially part the veil (cleared={cleared})",
            pal.name
        );
        for step in 5..=14 {
            let e = step as f32 * 0.08;
            scene.advance(1.65 + e, Some(e));
            scene.render(1.65 + e, Some(e));
        }
        assert!(
            scene.pixels().iter().all(|p| *p == Color32::TRANSPARENT),
            "{}: final exit frame must be completely clear",
            pal.name
        );
    }
}

#[test]
fn default_window_maps_to_exact_four_by_four_cells() {
    let layout = canvas_layout(Vec2::new(1000.0, 720.0));
    assert_eq!(layout.width, 250);
    assert_eq!(layout.scale, 4.0);
    assert_eq!(
        layout.dest,
        Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 720.0))
    );
}

#[test]
fn maximized_ultrawide_widens_canvas_without_vertical_crop() {
    let vp = Vec2::new(2560.0, 1032.0);
    let layout = canvas_layout(vp);
    assert_eq!(layout.width, 447);
    assert!((layout.dest.height() - vp.y).abs() < 4.0);
    assert!(layout.chip.min.x >= 0.0 && layout.chip.min.y >= 0.0);

    let mut scene = SyzygyScene::new(&palette::NIGHT[0], canvas::BASE_W, false);
    for step in 1..=10 {
        let t = 0.6 + step as f32 * 0.08;
        scene.advance(t, None);
        if step == 4 {
            scene.resize(layout.width);
        }
    }
    assert!(scene.render(1.4, None));
    assert_eq!(scene.pixels().len(), layout.width * H);
    assert!(scene.pixels().iter().all(|p| p.a() == 255));
    for step in 1..=14 {
        let e = step as f32 * 0.08;
        scene.advance(1.4 + e, Some(e));
        scene.render(1.4 + e, Some(e));
    }
    assert!(scene.pixels().iter().all(|p| *p == Color32::TRANSPARENT));

    let mut day_scene = SyzygyScene::new(&palette::DAY[0], layout.width, false);
    day_scene.advance(1.3, None);
    day_scene.render(1.3, None);
    assert!(day_scene.pixels().iter().all(|p| p.a() == 255));
}
