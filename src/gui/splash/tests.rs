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
    for pal in moods() {
        let mut scene = settled(pal);
        scene.ensure_veil_map();
        scene.render(3.0, Some(super::scene::CLOSE_SPAN));
        let (cx, cy) = (W / 2, H / 2);
        for y in cy - 90..cy + 90 {
            for x in cx - 125..cx + 125 {
                assert_eq!(scene.pixels()[y * W + x].a(), 255, "{} {x},{y}", pal.name);
            }
        }
        // It closes like cloud, not like a box around the window.
        let corner = scene.pixels()[(cy - 120) * W + 4];
        assert!(corner.a() < 128, "{}", pal.name);
        scene.render(3.0, Some(0.95));
        let left = scene.pixels().iter().filter(|p| p.a() > 64).count();
        assert!(left < 40, "{}: {left} cells left", pal.name);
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
fn switching_moods_wipes_from_the_old_picture_to_the_new_one() {
    let mut scene = settled(&NIGHT[0]);
    let before = scene.pixels().to_vec();
    scene.switch_mood(&DAY[0], 3.0);
    scene.render(3.0, None);
    assert!(same(scene.pixels(), &before) > W * H * 9 / 10);
    scene.render(3.2, None);
    let halfway = same(scene.pixels(), &before);
    assert!(halfway > W * H / 10 && halfway < W * H * 9 / 10);

    scene.render(4.0, None);
    let mut fresh = SyzygyScene::new(&DAY[0], STAGE, true);
    fresh.render(4.0, None);
    assert_eq!(same(scene.pixels(), fresh.pixels()), W * H);
}
