//! Where the scene goes on the monitor: how large a cell is and which cell lies where.

use super::canvas::{H, MAX_W, MIN_W};
use super::dusk::shaded;
use eframe::egui::Color32;

/// Widest scene drawn just to fill a wide monitor.
const WIDE_W: usize = 640;
/// Cells the scene may fall short of the app window, top and bottom together.
const SHORTFALL: usize = 4;

/// A rectangle in physical pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Area {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Area {
    fn meet(self, other: Self) -> Option<Self> {
        let (x, y) = (self.x.max(other.x), self.y.max(other.y));
        let w = (self.x + self.w).min(other.x + other.w) - x;
        let h = (self.y + self.h).min(other.y + other.h) - y;
        (w > 0 && h > 0).then_some(Self { x, y, w, h })
    }
}

/// The scene's canvas laid over a grid of cells that covers the whole monitor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Placement {
    pub monitor: Area,
    /// Edge length of a cell in physical pixels.
    pub cell: i32,
    /// Size of the monitor in cells, rounded up.
    pub grid: (usize, usize),
    /// Grid cell of the canvas's top left corner; negative where it overhangs.
    pub origin: (i32, i32),
    pub canvas_w: usize,
    /// Half the size of the app window in cells.
    pub window_half: (f32, f32),
}

impl Placement {
    /// Centres the scene on the app window with the largest whole-pixel cells that show
    /// all of it, or larger ones where only those let it hide the window.
    pub(super) fn new(monitor: Area, window: Area) -> Self {
        let window = monitor.meet(window).unwrap_or(monitor);
        let cells = |px: i32, cell: i32| (px.max(1) as usize).div_ceil(cell as usize);
        let mut cell = (monitor.h / H as i32).min(monitor.w / MIN_W as i32).max(1);
        while cells(window.h, cell) > H + SHORTFALL || cells(window.w, cell) > MAX_W {
            cell += 1;
        }
        let canvas_w = cells(monitor.w, cell)
            .min(WIDE_W)
            .max(cells(window.w, cell))
            .next_multiple_of(2)
            .clamp(MIN_W, MAX_W);
        let centre = |start: i32, size: i32, from: i32| {
            ((start - from) as f32 + size as f32 * 0.5) / cell as f32
        };
        let cx = centre(window.x, window.w, monitor.x).round() as i32;
        let cy = centre(window.y, window.h, monitor.y).round() as i32;
        Self {
            monitor,
            cell,
            grid: (cells(monitor.w, cell), cells(monitor.h, cell)),
            origin: (cx - canvas_w as i32 / 2, cy - H as i32 / 2),
            canvas_w,
            window_half: (
                window.w as f32 * 0.5 / cell as f32,
                window.h as f32 * 0.5 / cell as f32,
            ),
        }
    }

    /// Canvas cell under a point on the screen.
    pub(super) fn canvas_cell(&self, x: i32, y: i32) -> (i32, i32) {
        (
            (x - self.monitor.x).div_euclid(self.cell) - self.origin.0,
            (y - self.monitor.y).div_euclid(self.cell) - self.origin.1,
        )
    }

    /// Clamps `window` so it stays within this placement's monitor bounds.
    pub(super) fn clamp_window(&self, window: Area) -> Area {
        let clamp_axis = |pos: i32, size: i32, origin: i32, span: i32| {
            let edge = origin + span - size;
            if size <= span {
                pos.clamp(origin, edge)
            } else {
                pos.clamp(edge, origin)
            }
        };
        Area {
            x: clamp_axis(window.x, window.w, self.monitor.x, self.monitor.w),
            y: clamp_axis(window.y, window.h, self.monitor.y, self.monitor.h),
            ..window
        }
    }

    /// Shifts `origin` to centre on `window` without reallocating the canvas.
    pub(super) fn recenter_on(&mut self, window: Area) {
        let centre = |start: i32, size: i32, from: i32| {
            ((start - from) as f32 + size as f32 * 0.5) / self.cell as f32
        };
        let cx = centre(window.x, window.w, self.monitor.x).round() as i32;
        let cy = centre(window.y, window.h, self.monitor.y).round() as i32;
        self.origin = (cx - self.canvas_w as i32 / 2, cy - H as i32 / 2);
    }

    /// Lays the canvas over the shaded monitor. Its border cells reach a little further
    /// out, where the app window may be slightly larger than the canvas.
    pub(super) fn compose(&self, canvas: &[Color32], dusk: Color32, grid: &mut [Color32]) {
        let reach = SHORTFALL as i32;
        let (canvas_w, canvas_h) = (self.canvas_w as i32, H as i32);
        let grid_w = self.grid.0 as i32;
        let ox = self.origin.0;
        let c_left_dusk = (ox - reach).clamp(0, grid_w) as usize;
        let c_left_clamp = ox.clamp(0, grid_w) as usize;
        let c_interior = (ox + canvas_w).clamp(0, grid_w) as usize;
        let c_right_clamp = (ox + canvas_w + reach).clamp(0, grid_w) as usize;
        let src_x0 = (c_left_clamp as i32 - ox).max(0) as usize;
        let clear_dusk = dusk.a() == 0;
        for (row, line) in grid.chunks_exact_mut(self.grid.0).enumerate() {
            let y = row as i32 - self.origin.1;
            if !(-reach..canvas_h + reach).contains(&y) {
                line.fill(dusk);
                continue;
            }
            let start = y.clamp(0, canvas_h - 1) as usize * self.canvas_w;
            let source = &canvas[start..start + self.canvas_w];
            line[..c_left_dusk].fill(dusk);
            if c_left_dusk < c_left_clamp {
                line[c_left_dusk..c_left_clamp].fill(shaded(source[0], dusk));
            }
            if c_left_clamp < c_interior {
                let len = c_interior - c_left_clamp;
                let dst = &mut line[c_left_clamp..c_interior];
                let src = &source[src_x0..src_x0 + len];
                if clear_dusk {
                    dst.copy_from_slice(src);
                } else {
                    for i in 0..len {
                        let cell = src[i];
                        let a = cell.a();
                        if a == 255 {
                            dst[i] = cell;
                        } else if cell == Color32::TRANSPARENT {
                            dst[i] = dusk;
                        } else {
                            let through = 255 - u32::from(a);
                            let mul = |c: u8| {
                                let t = u32::from(c) * through + 128;
                                (t + (t >> 8)) >> 8
                            };
                            let r = (u32::from(cell.r()) + mul(dusk.r())).min(255) as u8;
                            let g = (u32::from(cell.g()) + mul(dusk.g())).min(255) as u8;
                            let b = (u32::from(cell.b()) + mul(dusk.b())).min(255) as u8;
                            let oa = (u32::from(a) + mul(dusk.a())).min(255) as u8;
                            dst[i] = Color32::from_rgba_premultiplied(r, g, b, oa);
                        }
                    }
                }
            }
            if c_interior < c_right_clamp {
                line[c_interior..c_right_clamp].fill(shaded(source[self.canvas_w - 1], dusk));
            }
            line[c_right_clamp..].fill(dusk);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(x: i32, y: i32, w: i32, h: i32) -> Area {
        Area { x, y, w, h }
    }

    /// Checks what must hold everywhere and returns the placement.
    fn place(monitor: Area, window: Area) -> Placement {
        let p = Placement::new(monitor, window);
        assert!((MIN_W..=MAX_W).contains(&p.canvas_w) && p.canvas_w.is_multiple_of(2));
        assert!(p.grid.0 as i32 * p.cell >= monitor.w && p.grid.1 as i32 * p.cell >= monitor.h);
        // Every corner of the window lies on the canvas or within its reach.
        let reach = SHORTFALL as i32;
        for (x, y) in [
            (window.x, window.y),
            (window.x + window.w - 1, window.y + window.h - 1),
        ] {
            let x = x.clamp(monitor.x, monitor.x + monitor.w - 1);
            let y = y.clamp(monitor.y, monitor.y + monitor.h - 1);
            let (cx, cy) = p.canvas_cell(x, y);
            assert!((-reach..p.canvas_w as i32 + reach).contains(&cx), "{p:?}");
            assert!((-reach..H as i32 + reach).contains(&cy), "{p:?}");
        }
        p
    }

    #[test]
    fn the_default_window_gets_a_scene_much_larger_than_itself() {
        let p = place(area(0, 0, 1920, 1080), area(460, 156, 1000, 720));
        assert_eq!((p.cell, p.canvas_w, p.grid), (4, 480, (480, 270)));
        assert_eq!(p.canvas_cell(960, 516), (240, H as i32 / 2));
        assert_eq!(p.window_half, (125.0, 90.0));
        let wide = place(area(0, 0, 2560, 1080), area(780, 156, 1000, 720));
        assert_eq!((wide.cell, wide.canvas_w), (4, 640));
        let sharp = place(area(0, 0, 3840, 2160), area(920, 300, 2000, 1440));
        assert_eq!((sharp.cell, sharp.canvas_w), (8, 480));
    }

    #[test]
    fn a_maximised_window_can_still_be_hidden() {
        // A maximised window overhangs its monitor by its invisible border.
        place(area(0, 0, 2560, 1080), area(-8, -8, 2576, 1048));
        place(area(0, 0, 2560, 1440), area(-8, -8, 2576, 1408));
        place(area(0, 0, 3840, 2160), area(-12, -12, 3864, 2112));
        place(area(0, 0, 5120, 1440), area(-8, -8, 5136, 1408));
        place(area(0, 0, 1080, 1920), area(-8, -8, 1096, 1888));
        place(area(0, 0, 1366, 768), area(-8, -8, 1382, 736));
    }

    #[test]
    fn the_scene_follows_the_window_to_any_corner_of_any_monitor() {
        let left = area(-1920, 200, 1920, 1080);
        let p = place(left, area(-1900, 240, 1000, 720));
        assert!(p.origin.0 < 0 && p.origin.1 < 0);
        assert_eq!(p.canvas_cell(-1400, 600), (240, H as i32 / 2));
        // Mostly off screen, or lost on another monitor.
        place(left, area(-60, 1200, 1000, 720));
        assert_eq!(
            Placement::new(left, area(4000, 4000, 1000, 720)).origin,
            Placement::new(left, left).origin
        );
        place(area(0, 0, 640, 480), area(0, 0, 640, 440));
    }

    #[test]
    fn the_canvas_covers_its_place_and_dusk_the_rest() {
        let p = Placement::new(area(0, 0, 1920, 1080), area(460, 156, 1000, 720));
        let (ink, dusk) = (
            Color32::from_rgb(9, 8, 7),
            Color32::from_rgba_premultiplied(0, 0, 0, 90),
        );
        let mut grid = vec![Color32::TRANSPARENT; p.grid.0 * p.grid.1];
        let mut canvas = vec![Color32::TRANSPARENT; p.canvas_w * H];
        p.compose(&canvas, dusk, &mut grid);
        assert!(grid.iter().all(|&c| c == dusk));
        canvas.fill(ink);
        p.compose(&canvas, dusk, &mut grid);
        let covered = grid.iter().filter(|&&c| c == ink).count();
        let rows = (0..p.grid.1 as i32)
            .filter(|row| {
                let y = row - p.origin.1;
                (-(SHORTFALL as i32)..(H + SHORTFALL) as i32).contains(&y)
            })
            .count();
        assert_eq!(covered, rows * p.grid.0);
    }

    #[test]
    fn clamp_window_keeps_normal_and_oversized_windows_anchored_to_monitor() {
        let p = Placement::new(area(0, 0, 1920, 1080), area(460, 156, 1000, 720));
        assert_eq!(
            p.clamp_window(area(300, 200, 1000, 720)),
            area(300, 200, 1000, 720)
        );
        assert_eq!(
            p.clamp_window(area(-50, -30, 1000, 720)),
            area(0, 0, 1000, 720)
        );
        assert_eq!(
            p.clamp_window(area(1500, 800, 1000, 720)),
            area(920, 360, 1000, 720)
        );

        let left = Placement::new(area(-1920, 200, 1920, 1080), area(-1500, 300, 1000, 720));
        assert_eq!(
            left.clamp_window(area(-2100, 100, 1000, 720)),
            area(-1920, 200, 1000, 720)
        );
        assert_eq!(
            left.clamp_window(area(-500, 900, 1000, 720)),
            area(-1000, 560, 1000, 720)
        );

        // Oversized window stays spanning the monitor without panicking.
        assert_eq!(
            p.clamp_window(area(-500, 40, 2200, 1200)),
            area(-280, 0, 2200, 1200)
        );
        assert_eq!(
            p.clamp_window(area(40, -500, 2200, 1200)),
            area(0, -120, 2200, 1200)
        );
    }

    #[test]
    fn recenter_on_moves_origin_so_window_center_maps_to_canvas_center() {
        let mut p = Placement::new(area(0, 0, 1920, 1080), area(460, 156, 1000, 720));
        let original = (p.cell, p.grid, p.canvas_w, p.window_half);
        let moved = area(100, 200, 1000, 720);
        p.recenter_on(moved);
        assert_eq!((p.cell, p.grid, p.canvas_w, p.window_half), original);
        assert_eq!(
            p.canvas_cell(moved.x + moved.w / 2, moved.y + moved.h / 2),
            (p.canvas_w as i32 / 2, H as i32 / 2)
        );
    }
}
