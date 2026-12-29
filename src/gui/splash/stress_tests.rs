//! Stress tests covering rapid theme switching, mid-wipe dismissal, extreme layouts,
//! clock anomalies, drag clamping, and release frame-budget verification.

use super::canvas::{H, MAX_W, MIN_W};
use super::drag::{DragTracker, dragged_window};
use super::palette::{DAY, NIGHT};
use super::placement::{Area, Placement};
use super::scene::{Stage, SyzygyScene};
use super::show::{Act, Cue, Show};
use eframe::egui::Color32;
use std::time::Instant;

const PROMPT: &str = "CLICK ANYWHERE TO CONTINUE";

fn stage(w: usize, window_half: (f32, f32)) -> Stage {
    Stage {
        w,
        window_half,
        prompt: PROMPT,
    }
}

fn same(a: &[Color32], b: &[Color32]) -> usize {
    a.iter().zip(b).filter(|(x, y)| x == y).count()
}

fn assert_window_opaque(pixels: &[Color32], st: Stage, label: &str) {
    let (cx, cy) = (st.w as f32 * 0.5, H as f32 * 0.5);
    let x0 = (cx - st.window_half.0).floor().max(0.0) as usize;
    let x1 = ((cx + st.window_half.0).ceil() as usize).min(st.w - 1);
    let y0 = (cy - st.window_half.1).floor().max(0.0) as usize;
    let y1 = ((cy + st.window_half.1).ceil() as usize).min(H - 1);
    for y in y0..=y1 {
        for x in x0..=x1 {
            assert_eq!(pixels[y * st.w + x].a(), 255, "{label}: gap at ({x},{y})");
        }
    }
}

#[test]
fn rapid_theme_switch_storm_stays_bounded_and_unfrozen() {
    let st = stage(640, (125.0, 90.0));
    let mut scene = SyzygyScene::new(&NIGHT[0], st, true);
    let mut t = 3.0_f32;
    scene.advance(t, None);
    scene.render(t, None);

    let mut last_pal = &NIGHT[0];
    for step in 0..40 {
        let pal = if step % 2 == 0 {
            &DAY[(step / 2) % DAY.len()]
        } else {
            &NIGHT[(step / 2) % NIGHT.len()]
        };
        t += 0.025 + (step % 2) as f32 * 0.015;
        scene.switch_mood(pal, t);
        scene.advance(t, None);
        scene.render(t, None);
        last_pal = pal;
        let (layers, veils, spare, spawns) = scene.cache_stats();
        assert!(layers <= 10, "layers={layers}");
        assert!(veils <= 10, "veils={veils}");
        assert!(spare <= 3, "spare={spare}");
        assert!(spawns <= 1, "spawns={spawns}");
    }

    // Verify the final wipe keeps its live old scene animating, then settles exactly.
    let mut live_prev = SyzygyScene::new(&DAY[4], st, true);
    live_prev.advance(t, None);
    live_prev.render(t, None);
    let frozen_prev = live_prev.pixels().to_vec();
    let t_mid = t + 0.25;
    live_prev.advance(t_mid, None);
    live_prev.render(t_mid, None);
    scene.advance(t_mid, None);
    scene.render(t_mid, None);
    let live_match = same(scene.pixels(), live_prev.pixels());
    let frozen_match = same(scene.pixels(), &frozen_prev);
    assert!(
        live_match > frozen_match,
        "final wipe froze: live={live_match} frozen={frozen_match}"
    );

    let t_done = t + 1.0;
    scene.advance(t_done, None);
    scene.render(t_done, None);
    assert!(!scene.is_switching());
    let mut fresh = SyzygyScene::new(last_pal, st, true);
    fresh.advance(t_done, None);
    fresh.render(t_done, None);
    let mismatches: Vec<_> = scene
        .pixels()
        .iter()
        .zip(fresh.pixels())
        .enumerate()
        .filter(|(_, (a, b))| a != b)
        .map(|(i, (a, b))| (i % st.w, i / st.w, *a, *b))
        .collect();
    // Active water-glint sparks exist only on `scene`, not on `fresh` (which skipped to t_done).
    assert!(
        mismatches.len() <= 32
            && mismatches.iter().all(|&(x, y, _, _)| {
                y >= super::canvas::HY && (x as i32 - st.w as i32 / 2).abs() <= 36
            }),
        "unexpected non-glint mismatches ({}): {:?}",
        mismatches.len(),
        &mismatches[..mismatches.len().min(5)]
    );
}

#[test]
fn mid_wipe_dismissal_keeps_window_opaque_on_normal_and_oversized_stages() {
    let cases = [
        (stage(480, (125.0, 90.0)), true),
        (stage(480, (125.0, 90.0)), false),
        (stage(428, (213.3, 116.7)), true),
        (stage(428, (213.3, 116.7)), false),
    ];
    for (st, start_dark) in cases {
        for delay in [0.014_f64, 0.175, 0.35, 0.595] {
            let mut show = Show::new(st, start_dark, 11);
            let mut cue = Cue {
                now: 1.0,
                is_dark: start_dark,
                focused: true,
                pointer: None,
                clicked: false,
                dismissed: false,
                active: true,
                interface_painted: false,
                window_revealed: false,
            };
            while cue.now < 3.0 {
                cue.now += 0.02;
                let _ = show.frame(&cue);
            }
            cue.is_dark = !start_dark;
            let until = cue.now + delay;
            while cue.now < until {
                cue.now += 0.014;
                let _ = show.frame(&cue);
            }
            cue.dismissed = true;
            let mut steps = 0;
            loop {
                cue.now += 0.016;
                let act = show.frame(&cue);
                steps += 1;
                assert!(steps < 300, "stuck waiting for exit");
                match act {
                    Act::AwaitingInterface => cue.interface_painted = true,
                    Act::Parting {
                        window_hidden: true,
                        ..
                    } => {
                        if !cue.window_revealed {
                            let label = format!(
                                "w={} start_dark={start_dark} delay={delay} steps={steps} now={:.3}",
                                st.w, cue.now
                            );
                            assert_window_opaque(show.pixels(), st, &label);
                            cue.window_revealed = true;
                        }
                    }
                    Act::Over => break,
                    _ => {}
                }
            }
        }
    }
}

#[test]
fn early_intro_theme_switches_before_ignition_complete_cleanly() {
    let st = stage(480, (125.0, 90.0));
    let mut show = Show::new(st, true, 5);
    let mut cue = Cue {
        now: 0.0,
        is_dark: true,
        focused: true,
        pointer: None,
        clicked: false,
        dismissed: false,
        active: true,
        interface_painted: false,
        window_revealed: false,
    };
    let mut switched_1 = false;
    let mut switched_2 = false;
    let mut dismissed = false;
    for _ in 0..400 {
        cue.now += 0.015;
        if !switched_1 && cue.now >= 0.12 {
            cue.is_dark = false;
            switched_1 = true;
        }
        if !switched_2 && cue.now >= 0.28 {
            cue.is_dark = true;
            switched_2 = true;
        }
        if !dismissed && cue.now >= 2.0 {
            cue.dismissed = true;
            dismissed = true;
        }
        match show.frame(&cue) {
            Act::AwaitingInterface => cue.interface_painted = true,
            Act::Parting {
                window_hidden: true,
                ..
            } => cue.window_revealed = true,
            Act::Over => return,
            Act::Playing | Act::Parting { .. } => {}
        }
    }
    panic!("show did not reach Act::Over");
}

#[test]
fn extreme_widths_and_monitors_full_lifecycle() {
    for w in [MIN_W, 480, 640, MAX_W] {
        let st = stage(w, (125.0, 90.0));
        let mut scene = SyzygyScene::new(&NIGHT[1], st, false);
        scene.advance(0.15, None);
        scene.render(0.15, None);
        scene.advance(1.8, None);
        scene.render(1.8, None);
        scene.switch_mood(&DAY[2], 1.85);
        scene.advance(2.0, None);
        scene.render(2.0, None);
        scene.advance(2.6, Some(0.25));
        scene.render(2.6, Some(0.25));
        scene.advance(3.4, Some(0.95));
        scene.render(3.4, Some(0.95));
    }

    let layouts = [
        (
            Area {
                x: 0,
                y: 0,
                w: 5120,
                h: 1440,
            },
            Area {
                x: 2060,
                y: 360,
                w: 1000,
                h: 720,
            },
        ),
        (
            Area {
                x: 0,
                y: 0,
                w: 1080,
                h: 1920,
            },
            Area {
                x: 40,
                y: 600,
                w: 1000,
                h: 720,
            },
        ),
        (
            Area {
                x: 0,
                y: 0,
                w: 3840,
                h: 2160,
            },
            Area {
                x: 920,
                y: 360,
                w: 2000,
                h: 1440,
            },
        ),
        (
            Area {
                x: 0,
                y: 0,
                w: 640,
                h: 480,
            },
            Area {
                x: 0,
                y: 0,
                w: 640,
                h: 440,
            },
        ),
        (
            Area {
                x: -1920,
                y: 200,
                w: 1920,
                h: 1080,
            },
            Area {
                x: -1460,
                y: 380,
                w: 1000,
                h: 720,
            },
        ),
    ];
    let dusk = Color32::from_rgba_premultiplied(8, 10, 18, 120);
    for (monitor, win) in layouts {
        let p = Placement::new(monitor, win);
        let canvas = vec![Color32::from_rgb(20, 30, 40); p.canvas_w * H];
        let mut grid = vec![Color32::TRANSPARENT; p.grid.0 * p.grid.1];
        p.compose(&canvas, dusk, &mut grid);
        assert!(grid.iter().all(|c| c.a() > 0));
    }
}

#[test]
fn clock_anomalies_zero_dt_stalls_and_long_runtime() {
    let st = stage(480, (125.0, 90.0));
    let mut show = Show::new(st, true, 3);
    let mut cue = Cue {
        now: 10.0,
        is_dark: true,
        focused: true,
        pointer: None,
        clicked: false,
        dismissed: false,
        active: true,
        interface_painted: false,
        window_revealed: false,
    };
    for now in [10.0, 10.0, 10.0005, 15.0005, 14.5, 15.02, 15.04] {
        cue.now = now;
        assert_eq!(show.frame(&cue), Act::Playing);
    }

    for pal in [&NIGHT[0], &DAY[0]] {
        let mut scene = SyzygyScene::new(pal, st, true);
        scene.advance(600.0, None);
        scene.render(600.0, None);
        assert!(scene.pixels().iter().any(|c| c.a() == 255));
    }
}

#[test]
fn drag_storm_clamping_and_compose_invariants() {
    let monitor = Area {
        x: 0,
        y: 0,
        w: 2560,
        h: 1080,
    };
    let start = Area {
        x: 780,
        y: 180,
        w: 1000,
        h: 720,
    };
    let mut placement = Placement::new(monitor, start);
    let canvas = vec![Color32::from_rgb(16, 24, 32); placement.canvas_w * H];
    let mut grid = vec![Color32::TRANSPARENT; placement.grid.0 * placement.grid.1];
    let dusk = Color32::from_rgba_premultiplied(5, 8, 12, 140);
    let mut tracker = DragTracker::default();
    tracker.begin((1280, 540), (4, 4));
    for i in 0..100 {
        let x = 1280 + ((i * 313) % 4000) - 2000;
        let y = 540 + ((i * 197) % 2400) - 1200;
        tracker.move_to((x, y));
        if let Some((p0, p1)) = tracker.anchor_and_current() {
            let target = dragged_window(start, p0, p1, &placement);
            assert!(target.x >= monitor.x && target.x + target.w <= monitor.x + monitor.w);
            assert!(target.y >= monitor.y && target.y + target.h <= monitor.y + monitor.h);
            placement.recenter_on(target);
            placement.compose(&canvas, dusk, &mut grid);
            assert!(grid.iter().all(|c| c.a() > 0));
        }
    }
    tracker.cancel();
    assert!(!tracker.is_pressed() && !tracker.is_active());
    let oversized = Area {
        x: -100,
        y: -100,
        w: 2800,
        h: 1300,
    };
    let clamped = placement.clamp_window(oversized);
    assert!(clamped.x <= 0 && clamped.x + clamped.w >= monitor.w);
    assert!(clamped.y <= 0 && clamped.y + clamped.h >= monitor.h);
}

#[test]
fn release_frame_budget_stress_report() {
    fn bench(name: &str, count: usize, mut f: impl FnMut(usize)) -> (f64, f64, f64, f64) {
        let mut times = Vec::with_capacity(count);
        for i in 0..count {
            let t0 = Instant::now();
            f(i);
            times.push(t0.elapsed().as_secs_f64() * 1000.0);
        }
        times.sort_by(f64::total_cmp);
        let min = times[0];
        let p50 = times[times.len() / 2];
        let max = *times.last().unwrap();
        let avg = times.iter().sum::<f64>() / times.len() as f64;
        eprintln!(
            "[splash-bench] {name}: min={min:.3}ms p50={p50:.3}ms avg={avg:.3}ms max={max:.3}ms"
        );
        (min, p50, avg, max)
    }

    let st = stage(640, (125.0, 90.0));
    let mut scene = SyzygyScene::new(&NIGHT[0], st, true);
    for i in 0..10 {
        let t = 2.4 + i as f32 * 0.011;
        scene.advance(t, None);
        scene.render(t, None);
    }
    let (night_min, _, _, _) = bench("steady_night", 40, |i| {
        let t = 2.6 + i as f32 * 0.011;
        scene.advance(t, None);
        scene.render(t, None);
    });

    let _ = bench("cold_layers_only", 1, |_| {
        scene.switch_mood(&DAY[0], 3.1);
    });
    let _ = bench("cold_switch", 1, |_| {
        scene.switch_mood(&DAY[1], 3.12);
        scene.advance(3.12, None);
        scene.render(3.12, None);
    });

    for i in 0..10 {
        let t = 3.9 + i as f32 * 0.011;
        scene.advance(t, None);
        scene.render(t, None);
    }
    let (day_min, _, _, _) = bench("steady_day", 40, |i| {
        let t = 4.1 + i as f32 * 0.011;
        scene.advance(t, None);
        scene.render(t, None);
    });

    let _ = bench("warm_switch", 1, |_| {
        scene.switch_mood(&NIGHT[0], 4.6);
        scene.advance(4.6, None);
        scene.render(4.6, None);
    });

    let (dual_min, _, _, _) = bench("dual_scene_wipe", 30, |i| {
        let t = 4.62 + i as f32 * 0.016;
        scene.advance(t, None);
        scene.render(t, None);
    });

    let (exit_min, _, _, _) = bench("exit_veil", 30, |i| {
        let e = i as f32 * 0.02;
        let t = 6.0 + e;
        scene.advance(t, Some(e));
        scene.render(t, Some(e));
    });

    #[cfg(not(debug_assertions))]
    {
        assert!(night_min < 6.0, "night_min={night_min:.3}ms");
        assert!(day_min < 5.0, "day_min={day_min:.3}ms");
        assert!(dual_min < 8.0, "dual_min={dual_min:.3}ms");
        assert!(exit_min < 6.0, "exit_min={exit_min:.3}ms");
    }
    let _ = (night_min, day_min, dual_min, exit_min);
}
