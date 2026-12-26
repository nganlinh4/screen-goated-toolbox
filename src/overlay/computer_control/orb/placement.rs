//! Where the orb rests: the place the user chose, always on a monitor, whatever
//! monitors there are now; and out of the way of what the assistant works on.
//!
//! The page covers every monitor and takes places as shares of that whole box.
//! The box also has corners that no monitor shows, so every place goes through
//! [`Desk::settle`] first.

use std::sync::Mutex;

use serde_json::{Value, json};
use windows::Win32::Foundation::POINT;

use super::{get_dpi_scale, post_orb_script, valid_orb_hwnd, virtual_screen};
use crate::overlay::computer_control::eyes::{Area, screen_all};
use crate::overlay::display_placement::work_area_at_point;
use crate::win_raii::lock_unpoisoned;

type Share = (f64, f64);
type Pixels = (f64, f64);

/// Where the orb rests on the main monitor until the user drags it.
const AT_FIRST: Share = (0.9, 0.86);
/// The orb's radius as a share of the page's short edge: `0.16*mag` in orb.html.
const RADIUS: f64 = 0.16 * 0.18;
/// In radii: the body with its motion, and the glow around it.
const BODY: f64 = 1.4;
const FOOTPRINT: f64 = 2.4;
/// Pixels kept free between the orb's glow and the assistant's mouse.
const CLEARANCE: f64 = 90.0;
/// Closer than this is the same place.
const SAME_PLACE: f64 = 0.01;

struct Orb {
    /// What the user chose; kept as it is, also while its monitor is away.
    home: Option<Share>,
    current: Share,
}

static ORB: Mutex<Orb> = Mutex::new(Orb {
    home: None,
    current: AT_FIRST,
});

struct Monitor {
    area: Area,
    work: Area,
}

/// The monitors, the main one first, and the box around them.
struct Desk {
    bounds: Area,
    monitors: Vec<Monitor>,
}

impl Desk {
    fn now() -> Self {
        let (left, top, width, height) = virtual_screen();
        let mut monitors: Vec<Monitor> = screen_all()
            .into_iter()
            .map(|screen| {
                let (x, y) = screen.area.center();
                let work = work_area_at_point(POINT { x, y });
                Monitor {
                    area: screen.area,
                    work: Area {
                        left: work.x,
                        top: work.y,
                        width: work.width,
                        height: work.height,
                    },
                }
            })
            .collect();
        // The main monitor is the one that holds the origin of the desktop.
        monitors.sort_by_key(|monitor| !monitor.area.contains((0, 0)));
        Self {
            bounds: Area {
                left,
                top,
                width,
                height,
            },
            monitors,
        }
    }

    fn pixels(&self, (x, y): Share) -> Pixels {
        in_area(self.bounds, (x, y))
    }

    fn share(&self, (x, y): Pixels) -> Share {
        (
            (x - f64::from(self.bounds.left)) / f64::from(self.bounds.width.max(1)),
            (y - f64::from(self.bounds.top)) / f64::from(self.bounds.height.max(1)),
        )
    }

    fn radius(&self) -> f64 {
        f64::from(self.bounds.width.min(self.bounds.height)) * RADIUS
    }

    /// The nearest place where a monitor shows the whole orb.
    fn settle(&self, share: Share) -> Share {
        let at = self.pixels(share);
        let room = self.radius() * BODY;
        let on_monitors = self.monitors.iter().map(|monitor| {
            let (left, top) = in_area(monitor.work, (0.0, 0.0));
            let (right, bottom) = in_area(monitor.work, (1.0, 1.0));
            (
                within(at.0, left, right, room),
                within(at.1, top, bottom, room),
            )
        });
        let distance = |place: &Pixels| (place.0 - at.0).hypot(place.1 - at.1);
        on_monitors
            .min_by(|a, b| distance(a).total_cmp(&distance(b)))
            .map_or(share, |place| self.share(place))
    }

    /// Where the orb belongs now: the user's place, or the usual one.
    fn home(&self, chosen: Option<Share>) -> Share {
        let usual = || match self.monitors.first() {
            Some(main) => self.share(in_area(main.area, AT_FIRST)),
            None => AT_FIRST,
        };
        self.settle(chosen.unwrap_or_else(usual))
    }

    /// Where to go from `current` so that the orb does not cover `point`;
    /// `None` when it does not anyway.
    fn aside(&self, current: Share, (x, y): (i32, i32)) -> Option<Share> {
        let point = (f64::from(x), f64::from(y));
        let at = self.pixels(current);
        if (point.0 - at.0).hypot(point.1 - at.1) >= self.radius() * FOOTPRINT + CLEARANCE {
            return None;
        }
        let monitor = self
            .monitors
            .iter()
            .find(|monitor| monitor.area.contains((x, y)))?;
        // The corner of that monitor that lies opposite the point.
        let middle = in_area(monitor.area, (0.5, 0.5));
        let corner = (
            if point.0 < middle.0 { 0.9 } else { 0.1 },
            if point.1 < middle.1 { 0.86 } else { 0.14 },
        );
        Some(self.settle(self.share(in_area(monitor.area, corner))))
    }

    /// The parts of the page that the monitors show and no taskbar covers.
    fn rooms(&self, scale: f64) -> Value {
        let room = |monitor: &Monitor| {
            let work = monitor.work;
            json!({
                "x": f64::from(work.left - self.bounds.left) / scale,
                "y": f64::from(work.top - self.bounds.top) / scale,
                "w": f64::from(work.width) / scale,
                "h": f64::from(work.height) / scale,
            })
        };
        self.monitors.iter().map(room).collect()
    }
}

fn in_area(area: Area, (x, y): Share) -> Pixels {
    (
        f64::from(area.left) + x * f64::from(area.width),
        f64::from(area.top) + y * f64::from(area.height),
    )
}

/// `value` at least `room` away from both ends; the middle where that is too
/// much to ask.
fn within(value: f64, start: f64, end: f64, room: f64) -> f64 {
    if end - start <= 2.0 * room {
        return (start + end) / 2.0;
    }
    value.clamp(start + room, end - room)
}

fn is_same(a: Share, b: Share) -> bool {
    (a.0 - b.0).abs() < SAME_PLACE && (a.1 - b.1).abs() < SAME_PLACE
}

/// A session begins: the orb comes up at the place the user chose.
pub(super) fn begin() {
    let home = saved();
    *lock_unpoisoned(&ORB) = Orb {
        home,
        current: Desk::now().home(home),
    };
}

/// JS that puts the orb where it belongs, on the monitors there are now.
pub(super) fn script() -> String {
    let desk = Desk::now();
    let (x, y) = {
        let mut orb = lock_unpoisoned(&ORB);
        orb.current = desk.settle(orb.current);
        orb.current
    };
    let rooms = desk.rooms(get_dpi_scale(valid_orb_hwnd().unwrap_or_default()));
    format!(
        "window.cc&&window.cc.configurePlacement({{cxFrac:{x:.5},cyFrac:{y:.5},rooms:{rooms}}});"
    )
}

/// Monitors came, went or moved: back to the user's place, as far as it exists.
pub(super) fn monitors_changed() -> String {
    {
        let mut orb = lock_unpoisoned(&ORB);
        orb.current = Desk::now().home(orb.home);
    }
    script()
}

/// If the orb sits on or near the point the assistant is about to act on, glide
/// it to the opposite corner of that monitor (physical screen px).
pub(in crate::overlay::computer_control) fn avoid_point(x: i32, y: i32) {
    if valid_orb_hwnd().is_none() {
        return;
    }
    let current = lock_unpoisoned(&ORB).current;
    if let Some(aside) = Desk::now().aside(current, (x, y)) {
        glide_to(aside);
    }
}

/// Glide the orb back to the user's resting spot (called when the agent stops acting).
pub(in crate::overlay::computer_control) fn restore_home() {
    let home = lock_unpoisoned(&ORB).home;
    glide_to(Desk::now().home(home));
}

/// The user dragged the orb; that is where it rests from now on.
pub(super) fn moved_by_user(x: f64, y: f64) {
    let dropped = (x, y);
    let settled = Desk::now().settle(dropped);
    {
        let mut orb = lock_unpoisoned(&ORB);
        orb.home = Some(settled);
        orb.current = dropped;
    }
    save(settled);
    glide_to(settled);
}

fn glide_to(place: Share) {
    {
        let mut orb = lock_unpoisoned(&ORB);
        if is_same(orb.current, place) {
            return;
        }
        orb.current = place;
    }
    let (x, y) = place;
    post_orb_script(format!("window.cc&&window.cc.moveTo({x:.4},{y:.4});"));
}

// --- the remembered place, as a share of the desktop it was chosen on ---

fn path() -> std::path::PathBuf {
    crate::paths::app_sgt_dir().join("cc_orb_pos.json")
}

fn save((x, y): Share) {
    if let Err(error) = std::fs::write(path(), format!("{{\"cx\":{x:.5},\"cy\":{y:.5}}}")) {
        crate::log_info!("[CCOrb] the orb's place could not be saved: {error}");
    }
}

fn saved() -> Option<Share> {
    let text = std::fs::read_to_string(path()).ok()?;
    let value: Value = serde_json::from_str(&text).ok()?;
    let share = |name: &str| value.get(name)?.as_f64().filter(|share| share.is_finite());
    Some((share("cx")?, share("cy")?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn monitor(left: i32, top: i32, width: i32, height: i32) -> Monitor {
        Monitor {
            area: Area {
                left,
                top,
                width,
                height,
            },
            work: Area {
                left,
                top,
                width,
                height: height - 48,
            },
        }
    }

    fn desk(monitors: Vec<Monitor>) -> Desk {
        let edge = |of: fn(&Monitor) -> i32| monitors.iter().map(of);
        let left = edge(|it| it.area.left).min().unwrap();
        let top = edge(|it| it.area.top).min().unwrap();
        let right = edge(|it| it.area.left + it.area.width).max().unwrap();
        let bottom = edge(|it| it.area.top + it.area.height).max().unwrap();
        Desk {
            bounds: Area {
                left,
                top,
                width: right - left,
                height: bottom - top,
            },
            monitors,
        }
    }

    fn is_shown(desk: &Desk, share: Share) -> bool {
        let (x, y) = desk.pixels(share);
        let room = desk.radius() as i32;
        desk.monitors.iter().any(|monitor| {
            let corner = |dx: i32, dy: i32| (x as i32 + dx * room, y as i32 + dy * room);
            monitor.work.contains(corner(-1, -1)) && monitor.work.contains(corner(1, 1))
        })
    }

    /// A tall monitor beside shorter ones leaves corners that nothing shows.
    fn uneven() -> Desk {
        desk(vec![
            monitor(0, 0, 2560, 1440),
            monitor(2560, 0, 1920, 1080),
            monitor(-1080, -400, 1080, 1920),
        ])
    }

    #[test]
    fn the_usual_place_is_the_same_as_ever_on_one_monitor() {
        let one = desk(vec![monitor(0, 0, 1920, 1080)]);
        assert!(is_same(one.home(None), AT_FIRST));
        assert!(is_shown(&one, one.home(None)));
    }

    #[test]
    fn every_place_ends_up_on_a_monitor() {
        let desk = uneven();
        assert!(is_shown(&desk, desk.home(None)));
        for x in 0..=20 {
            for y in 0..=20 {
                let share = (f64::from(x) / 20.0, f64::from(y) / 20.0);
                assert!(is_shown(&desk, desk.settle(share)), "{share:?}");
            }
        }
    }

    #[test]
    fn a_visible_place_is_left_alone_and_survives_a_missing_monitor() {
        let both = uneven();
        let chosen = both.share((3400.0, 500.0));
        assert!(is_same(both.home(Some(chosen)), chosen));
        let alone = desk(vec![monitor(0, 0, 2560, 1440)]);
        assert!(is_shown(&alone, alone.home(Some(chosen))));
    }

    #[test]
    fn the_orb_makes_way_on_the_monitor_it_is_on() {
        let desk = uneven();
        let (x, y) = (2700, 120);
        let current = desk.share((2710.0, 130.0));
        let aside = desk.aside(current, (x, y)).unwrap();
        let at = desk.pixels(aside);
        assert!(desk.monitors[1].work.contains((at.0 as i32, at.1 as i32)));
        assert!(is_shown(&desk, aside));
        assert!(desk.aside(aside, (x, y)).is_none());
    }

    #[test]
    fn a_monitor_too_small_for_the_orb_shows_its_middle() {
        assert_eq!(within(500.0, 0.0, 10.0, 40.0), 5.0);
    }
}
