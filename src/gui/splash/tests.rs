use super::canvas::{H, MAX_W, MIN_W, shared};
use super::goat;
use super::palette::{DAY, NIGHT, Palette};
use super::scene::{Stage, SyzygyScene};
use super::veil::{build_veil_map, veil_progress};
use eframe::egui::Color32;

const W: usize = 480;
const STAGE: Stage = Stage {
    w: W,
    window_half: (125.0, 90.0),
    prompt: "CLICK ANYWHERE TO CONTINUE",
};

fn moods() -> impl Iterator<Item = &'static Palette> {
    NIGHT.iter().chain(DAY.iter())
}

fn settled(pal: &'static Palette) -> SyzygyScene {
    let mut scene = SyzygyScene::new(pal, STAGE, true);
    scene.render(3.0, None);
    scene
}

fn same(a: &[Color32], b: &[Color32]) -> usize {
    a.iter().zip(b).filter(|(x, y)| x == y).count()
}

#[test]
fn the_scene_has_no_frame() {
    for pal in moods() {
        let scene = settled(pal);
        let px = scene.pixels();
        // It is whole around the wordmark and gone where the canvas ends.
        assert!(
            px[120 * W + W / 2 - 90..120 * W + W / 2 + 90]
                .iter()
                .all(|p| p.a() == 255)
        );
        let border = (0..W)
            .flat_map(|x| [x, (H - 1) * W + x])
            .chain((0..H).flat_map(|y| [y * W, y * W + W - 1]));
        let solid = border.filter(|&i| px[i].a() > 128).count();
        assert!(
            solid < 12,
            "{}: {solid} solid cells on the border",
            pal.name
        );
    }
}

#[test]
fn the_scene_opens_from_the_wordmark() {
    let covered = |t: f32| {
        let mut scene = SyzygyScene::new(&NIGHT[0], STAGE, false);
        scene.render(t, None);
        scene.pixels().iter().filter(|p| p.a() > 128).count()
    };
    assert_eq!(covered(0.0), 0);
    let (glimpse, opening, open) = (covered(0.28), covered(0.50), covered(1.5));
    assert!(glimpse > 0 && glimpse < W * H / 20, "{glimpse}");
    assert!(opening > glimpse * 3 && open > opening, "{opening} {open}");
}

#[test]
fn the_app_window_is_hidden_when_it_is_put_beneath_and_revealed_by_the_end() {
    let cases = [
        (STAGE, true),
        (
            Stage {
                w: W,
                window_half: (187.5, 130.0),
                prompt: STAGE.prompt,
            },
            false,
        ),
        (
            Stage {
                w: 428,
                window_half: (213.3, 116.7),
                prompt: STAGE.prompt,
            },
            false,
        ),
    ];
    for (stage, check_corner) in cases {
        let (cx, cy) = (stage.w as f32 * 0.5, H as f32 * 0.5);
        let x0 = (cx - stage.window_half.0).floor().max(0.0) as usize;
        let x1 = ((cx + stage.window_half.0).ceil() as usize).min(stage.w - 1);
        let y0 = (cy - stage.window_half.1).floor().max(0.0) as usize;
        let y1 = ((cy + stage.window_half.1).ceil() as usize).min(H - 1);
        for pal in moods() {
            let mut scene = SyzygyScene::new(pal, stage, true);
            scene.render(3.0, None);
            let border = (0..stage.w)
                .flat_map(|x| [x, (H - 1) * stage.w + x])
                .chain((0..H).flat_map(|y| [y * stage.w, y * stage.w + stage.w - 1]));
            let solid = border.filter(|&i| scene.pixels()[i].a() > 128).count();
            assert!(
                solid < 12,
                "{} w={}: {solid} solid cells on settled border",
                pal.name,
                stage.w
            );

            scene.ensure_veil_map();
            scene.render(3.0, Some(scene.close_span()));
            for y in y0..=y1 {
                for x in x0..=x1 {
                    assert_eq!(
                        scene.pixels()[y * stage.w + x].a(),
                        255,
                        "{} w={} {x},{y}",
                        pal.name,
                        stage.w
                    );
                }
            }
            if check_corner {
                // It closes like cloud, not like a box around the window.
                let corner = scene.pixels()[(H / 2 - 120) * stage.w + 4];
                assert!(corner.a() < 128, "{}", pal.name);
            }
            scene.render(3.0, Some(0.95));
            let left = scene.pixels().iter().filter(|p| p.a() > 64).count();
            assert!(left < 40, "{}: {left} cells left", pal.name);
        }
    }
}

#[test]
fn dismissal_starts_without_an_abrupt_silhouette_or_veil_jump() {
    let stages = [
        (STAGE, true),
        (
            Stage {
                w: 428,
                window_half: (213.3, 116.7),
                prompt: STAGE.prompt,
            },
            false,
        ),
    ];
    for (stage, is_default) in stages {
        let total = stage.w * H;
        for pal in moods() {
            let mut scene = SyzygyScene::new(pal, stage, true);
            scene.render(3.0, None);
            let before_alpha: Vec<u8> = scene.pixels().iter().map(|p| p.a()).collect();
            if is_default {
                assert_eq!(scene.close_span(), 0.0, "{}", pal.name);
            }
            scene.ensure_veil_map();
            scene.render(3.0, Some(0.0));
            let at_zero: Vec<u8> = scene.pixels().iter().map(|p| p.a()).collect();
            assert_eq!(
                at_zero, before_alpha,
                "{} w={}: alpha changed at exit_elapsed=0",
                pal.name, stage.w
            );

            if is_default {
                scene.render(3.0, Some(0.10));
                let at_pre_veil: Vec<u8> = scene.pixels().iter().map(|p| p.a()).collect();
                let solid_changed = before_alpha
                    .iter()
                    .zip(&at_pre_veil)
                    .filter(|(b, a)| (**b == 255) != (**a == 255))
                    .count();
                assert_eq!(
                    solid_changed, 0,
                    "{}: {solid_changed} solid cells changed before veil onset",
                    pal.name
                );
                let loose_changed = before_alpha
                    .iter()
                    .zip(&at_pre_veil)
                    .filter(|(b, a)| b != a)
                    .count();
                assert!(
                    loose_changed * 200 <= total,
                    "{}: {loose_changed}/{total} cells changed before veil onset",
                    pal.name
                );

                // Stepping across veil onset must not pop >5% of canvas in one 16ms frame.
                let mut prev = scene.pixels().to_vec();
                for step in 1..=12 {
                    let e = step as f32 * 0.016;
                    scene.render(3.0, Some(e));
                    let changed = scene
                        .pixels()
                        .iter()
                        .zip(&prev)
                        .filter(|(a, b)| a.a() != b.a())
                        .count();
                    assert!(
                        changed * 20 <= total,
                        "{} at e={e:.3}: {changed}/{total} alpha cells jumped",
                        pal.name
                    );
                    prev = scene.pixels().to_vec();
                }
            }
        }
    }
}

#[test]
fn the_veil_takes_the_goat_in_mid_leap() {
    for w in [MIN_W, W, 640, MAX_W] {
        for pal in moods() {
            let map = build_veil_map(w, pal, shared());
            // Share of the goat that the wind has not reached yet.
            let left = |exit_elapsed: f32| {
                let cleared = veil_progress(Some(exit_elapsed));
                let goat: Vec<_> = goat::leaping_cells(w, exit_elapsed).collect();
                let whole = goat
                    .iter()
                    .filter(|((x, y), _)| map[*y as usize * w + *x as usize] >= cleared)
                    .count();
                whole as f32 / goat.len() as f32
            };
            assert!(left(0.18) > 0.9, "{} at {w}: gone too early", pal.name);
            assert!(left(0.32) < 0.1, "{} at {w}: lingers", pal.name);
        }
    }
}

#[test]
fn switching_moods_wipes_from_the_live_old_picture_to_the_new_one() {
    let mut scene = settled(&NIGHT[0]);
    let mut old_live = settled(&NIGHT[0]);
    let frozen = scene.pixels().to_vec();
    scene.switch_mood(&DAY[0], 3.0);
    scene.render(3.0, None);
    assert!(same(scene.pixels(), &frozen) > W * H * 9 / 10);

    old_live.advance(3.25, None);
    old_live.render(3.25, None);
    scene.advance(3.25, None);
    scene.render(3.25, None);
    let live_match = same(scene.pixels(), old_live.pixels());
    let frozen_match = same(scene.pixels(), &frozen);
    assert!(live_match > W * H / 10 && live_match < W * H * 9 / 10);
    assert!(
        live_match > frozen_match,
        "old region froze: live_match={live_match} frozen_match={frozen_match}"
    );

    scene.render(4.0, None);
    assert!(!scene.is_switching());
    let mut fresh = SyzygyScene::new(&DAY[0], STAGE, true);
    fresh.render(4.0, None);
    assert_eq!(same(scene.pixels(), fresh.pixels()), W * H);
}
