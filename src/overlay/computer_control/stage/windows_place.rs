//! Windows overlay placement resolving targets via UIA, OCR, grounder, and Decision 2,
//! reusing geometry/dedup math from `sgt_control_core::stage_shared::placing`.

use std::time::{Duration, Instant};

use serde_json::json;
use sgt_control_core::stage_shared::{
    Given, Item, LARGEST_THING, POINT_SIZE, Placed, SAME_BOX_FROM, TRANSIENT_MARK_STAY_SECONDS,
    Thing, around, is_at, is_only_named, shared, square_around,
};
use sgt_control_core::steps::Target;

use crate::overlay::computer_control::eyes::{
    Area, Eyes, Finding, Screen, Spot, is_same_name, likeness, plain, screen_picture,
};
use crate::overlay::computer_control::{grounder, host, session};

const APPEARS_WITHIN: Duration = Duration::from_millis(1200);
const APPEARS_WITHIN_WITH_GROUNDER: Duration = Duration::from_millis(300);
const LOOK_AGAIN: Duration = Duration::from_millis(100);

pub(super) struct Placer<'a> {
    pub eyes: &'a Eyes,
    pub screen: Screen,
    pub until: Instant,
}

impl Placer<'_> {
    pub(super) fn place(&self, item: &Item) -> Result<Placed, String> {
        let mut look = item.look.clone();
        if look.get("stay").is_none()
            && matches!(
                item.kind,
                "ring" | "box" | "arrow" | "underline" | "highlight" | "cross" | "dot" | "line"
            )
        {
            look["stay"] = TRANSIENT_MARK_STAY_SECONDS.into();
        }
        if let Some((area, name)) = &item.exact {
            return Ok(Placed {
                look,
                area: Some(*area),
                name: Some(name.clone()).filter(|name| !name.is_empty()),
            });
        }
        let screen = self.screen;
        let short = screen.area.width.min(screen.area.height);
        let along = |share: f64, whole: i32| (share / 1000.0 * f64::from(whole)) as i32;
        let size = item.size.map(|(width, height)| {
            (
                along(width, screen.area.width).max(2),
                along(height, screen.area.height).max(2),
            )
        });
        let point = item.target.point.map(|(x, y)| screen.to_pixels(x, y));
        let given = point.map(|point| Given {
            point,
            whole: size.map(|size| square_around(point, size)),
        });
        let own = self.named(&item.target, given);
        if own.is_none() && is_only_named(&item.target) {
            let wanted = item.target.label();
            return Err(if Instant::now() < self.until {
                format!("nothing called {wanted} on screen now")
            } else {
                format!("there was no time left to look for {wanted}")
            });
        }
        if item.kind == "sketch" {
            let (width, height) = size.unwrap_or((short * 6 / 10, short * 45 / 100));
            look["width_px"] = width.max(short / 5).into();
            look["height_px"] = height.max(short / 5).into();
        }
        let writes = ["note", "choices", "timer", "sketch"].contains(&item.kind);
        if writes && own.is_none() && item.target.name.is_none() {
            if let Some((x, y)) = point {
                look["at_px"] = json!([x, y]);
            }
            return Ok(Placed::free(look));
        }
        if let Some((x, y)) = item.from {
            let (x, y) = screen.to_pixels(x, y);
            look["from_px"] = json!([x, y]);
        }
        if !item.strokes.is_empty() {
            let pixels = |&(x, y): &(f64, f64)| screen.to_pixels(x, y);
            let strokes: Vec<Vec<(i32, i32)>> = item
                .strokes
                .iter()
                .map(|points| points.iter().map(pixels).collect())
                .collect();
            look["strokes_px"] = json!(strokes);
            return Ok(Placed {
                look,
                area: around(&strokes),
                name: None,
            });
        }
        let about = own.or_else(|| given.map(|given| self.pointed_at(given)));
        let (area, name) = about.map_or((None, None), |thing| (Some(thing.area), thing.name));
        Ok(Placed { look, area, name })
    }

    fn named(&self, target: &Target, given: Option<Given>) -> Option<Thing> {
        let by_id = target
            .id
            .and_then(session::shown_control)
            .filter(|control| self.agrees(control.area, &control.name, target, given))
            .filter(|control| {
                target
                    .name
                    .as_ref()
                    .is_none_or(|asked| likeness(&plain(asked), &plain(&control.name)) > 0.0)
            })
            .map(|control| Thing {
                area: control.area,
                name: Some(control.name),
            });
        by_id.or_else(|| {
            let name = target.name.as_ref()?;
            Some(Thing {
                area: self.find(target, name, given)?,
                name: Some(name.clone()),
            })
        })
    }

    fn pointed_at(&self, given: Given) -> Thing {
        let there = self.thing_at(given.point);
        match (given.whole, there) {
            (Some(whole), Some(thing)) if shared(thing.area, whole) >= SAME_BOX_FROM => thing,
            (Some(whole), there) => Thing {
                area: whole,
                name: there.and_then(|thing| thing.name),
            },
            (None, Some(thing)) => thing,
            (None, None) => {
                let short = self.screen.area.width.min(self.screen.area.height);
                let side = short * POINT_SIZE / 1000;
                Thing {
                    area: square_around(given.point, (side, side)),
                    name: None,
                }
            }
        }
    }

    fn thing_at(&self, point: (i32, i32)) -> Option<Thing> {
        let screen = self.screen.area;
        let control = self.eyes.at(point)?;
        let area = control.area.clipped_to(screen);
        let fits = area.contains(point)
            && area.width <= screen.width * LARGEST_THING.0 / 100
            && area.height <= screen.height * LARGEST_THING.1 / 100;
        (fits && !area.is_empty()).then_some(Thing {
            area,
            name: Some(control.name),
        })
    }

    fn agrees(&self, area: Area, name: &str, target: &Target, given: Option<Given>) -> bool {
        let Some(given) = given else {
            return true;
        };
        let is_same = target
            .name
            .as_ref()
            .is_some_and(|asked| is_same_name(asked, name));
        match given.whole {
            Some(whole) if !is_same => shared(area, whole) >= SAME_BOX_FROM,
            _ => is_at(self.screen, area, given.point),
        }
    }

    fn find(&self, target: &Target, name: &str, given: Option<Given>) -> Option<Area> {
        let patience = if grounder::is_ready() {
            APPEARS_WITHIN_WITH_GROUNDER
        } else {
            APPEARS_WITHIN
        };
        let hint = given.map(|given| given.point);
        let until = self.until.min(Instant::now() + patience);
        while Instant::now() < self.until {
            let found = match self.eyes.find(self.screen, name, hint) {
                Finding::Found(spot) => Some(spot),
                _ => None,
            };
            let agrees = |spot: &Spot| self.agrees(spot.area, &spot.name, target, given);
            let spot = found
                .filter(agrees)
                .or_else(|| self.eyes.reads_exactly(name, hint).filter(agrees));
            if let Some(spot) = spot {
                return Some(spot.area);
            }
            if hint.is_some() || Instant::now() >= until {
                break;
            }
            std::thread::sleep(LOOK_AGAIN);
        }
        if given.is_some_and(|given| given.whole.is_some()) || Instant::now() >= self.until {
            return None;
        }
        let area = grounder::locate_box(self.screen, name)?;
        let is_it = match hint {
            Some(point) => is_at(self.screen, area, point),
            None => self.is_really_there(name),
        };
        is_it.then_some(area)
    }

    fn is_really_there(&self, name: &str) -> bool {
        let time_left = self.until.saturating_duration_since(Instant::now());
        if time_left.is_zero() {
            return false;
        }
        let Some((_, judge)) = host::runtime::transport_and_judge() else {
            return false;
        };
        let Ok(jpeg) = screen_picture(self.screen) else {
            return false;
        };
        judge
            .is_true_of_screen(&jpeg, &format!("{name} is on the screen"), time_left)
            .inspect_err(|error| crate::log_info!("[Control] no look at a place: {error:#}"))
            .unwrap_or(false)
    }
}
