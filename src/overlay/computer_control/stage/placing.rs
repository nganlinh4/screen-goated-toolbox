//! Finds the place on the screen that an item is about.

use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::items::Item;
use crate::overlay::computer_control::eyes::{
    Area, Eyes, Finding, Screen, Spot, is_same_name, likeness, plain,
};
use crate::overlay::computer_control::judge::Judge;
use crate::overlay::computer_control::steps::Target;
use crate::overlay::computer_control::{grounder, session};

/// A named target may appear a moment after it was named.
const APPEARS_WITHIN: Duration = Duration::from_millis(1200);
/// Shorter UIA wait when the local visual grounder is ready to box visual elements.
const APPEARS_WITHIN_WITH_GROUNDER: Duration = Duration::from_millis(300);
const LOOK_AGAIN: Duration = Duration::from_millis(100);
/// A place without a size, in thousandths of the screen's short edge.
const POINT_SIZE: i32 = 40;
/// How far beside a thing its rough center may lie, in thousandths.
const BESIDE: i32 = 30;
/// Two boxes that share less than this are not about the same thing.
const SAME_BOX_FROM: f64 = 0.4;
/// Share of the screen in percent up to which a control is marked as a whole.
const LARGEST_THING: (i32, i32) = (75, 70);
/// Default auto-fade duration (seconds) for transient pointer/highlight marks
/// when the model omits `seconds`, preventing stale overlays across later turns.
const TRANSIENT_MARK_STAY_SECONDS: u32 = 25;

pub(super) struct Placer<'a> {
    pub eyes: &'a Eyes,
    pub screen: Screen,
    /// All searches of one request share this time.
    pub until: Instant,
}

/// An item that has its place.
pub(super) struct Placed {
    /// Its description for the page, with places in desktop pixels.
    pub look: Value,
    /// What it is about, to follow it.
    pub area: Option<Area>,
    /// What that is called, to find it again.
    pub name: Option<String>,
}

impl Placed {
    fn free(look: Value) -> Self {
        Self {
            look,
            area: None,
            name: None,
        }
    }
}

/// Where the model saw what an item is about.
#[derive(Clone, Copy)]
struct Given {
    /// Its middle.
    point: (i32, i32),
    /// All of it, when the model gave its edges.
    whole: Option<Area>,
}

/// Something on the screen that an item can be tied to.
struct Thing {
    area: Area,
    name: Option<String>,
}

impl Placer<'_> {
    /// The place of `item`, or why it has none.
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
        // Something written has a place of its own when only a point is given.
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

    /// The control that the target names, by its number or by its name.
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

    /// What is at a place that the model saw. A control there gives the exact
    /// edges, unless the model saw something larger or smaller.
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

    /// The control at a point the model saw, so that a mark fits it exactly.
    /// Something large is a page or a panel and says nothing about the point.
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

    /// Whether a control called `name` can be what the model saw. Part of a name
    /// is found almost anywhere: a button inside a thing often has a word of it.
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
            _ => self.is_at(area, given.point),
        }
    }

    /// Whether `point`, where the model saw the middle of a thing, lies in `area`
    /// or right beside it.
    fn is_at(&self, area: Area, point: (i32, i32)) -> bool {
        let across = self.screen.area.width * BESIDE / 1000;
        let down = self.screen.area.height * BESIDE / 1000;
        Area {
            left: area.left - across,
            top: area.top - down,
            width: area.width + 2 * across,
            height: area.height + 2 * down,
        }
        .contains(point)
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
            // With a place to fall back on, one look is enough.
            if hint.is_some() || Instant::now() >= until {
                break;
            }
            std::thread::sleep(LOOK_AGAIN);
        }
        // The edges that the model saw itself need no second opinion.
        if given.is_some_and(|given| given.whole.is_some()) || Instant::now() >= self.until {
            return None;
        }
        let area = grounder::locate_box(self.screen, name)?;
        let is_it = match hint {
            Some(point) => self.is_at(area, point),
            None => self.is_really_there(name),
        };
        is_it.then_some(area)
    }

    /// Nothing is drawn around a thing that nobody else sees.
    fn is_really_there(&self, name: &str) -> bool {
        let time_left = self.until.saturating_duration_since(Instant::now());
        if time_left.is_zero() {
            return false;
        }
        session::api_key()
            .and_then(|key| Judge::new(key).is_on_screen(self.screen, name, time_left))
            .inspect_err(|error| crate::log_info!("[Control] no look at a place: {error:#}"))
            .unwrap_or(false)
    }
}

/// Whether nothing but a control can be meant, so that without the control the
/// item has no place.
fn is_only_named(target: &Target) -> bool {
    target.point.is_none() && (target.id.is_some() || target.name.is_some())
}

/// Two marks of one kind on one spot that were meant for different things: at
/// least one of them is wrong, so only the first is drawn.
pub(super) fn without_doubles(
    items: &[Item],
    places: Vec<Result<Placed, String>>,
) -> Vec<Result<Placed, String>> {
    let mut drawn: Vec<(&Item, Area)> = Vec::new();
    let mut checked = Vec::with_capacity(places.len());
    for (item, place) in items.iter().zip(places) {
        if item.exact.is_some() {
            checked.push(place);
            continue;
        }
        let area = place.as_ref().ok().and_then(|placed| placed.area);
        let double = area.and_then(|area| {
            drawn.iter().find(|(other, there)| {
                *there == area && other.kind == item.kind && other.target != item.target
            })
        });
        checked.push(match double {
            Some((other, _)) => Err(format!(
                "it came out on the same spot as {}; give the box_2d of the whole thing",
                other.id
            )),
            None => place,
        });
        if let (Some(area), Some(Ok(_))) = (area, checked.last()) {
            drawn.push((item, area));
        }
    }
    checked
}

/// The share of two areas that belongs to both.
fn shared(one: Area, other: Area) -> f64 {
    let size = |area: Area| f64::from(area.width.max(0)) * f64::from(area.height.max(0));
    let both = one.clipped_to(other);
    let both = if both.is_empty() { 0.0 } else { size(both) };
    both / (size(one) + size(other) - both).max(1.0)
}

fn square_around((x, y): (i32, i32), (width, height): (i32, i32)) -> Area {
    Area {
        left: x - width / 2,
        top: y - height / 2,
        width,
        height,
    }
}

fn around(strokes: &[Vec<(i32, i32)>]) -> Option<Area> {
    let points = || strokes.iter().flatten();
    let (left, right) = (
        points().map(|point| point.0).min()?,
        points().map(|point| point.0).max()?,
    );
    let (top, bottom) = (
        points().map(|point| point.1).min()?,
        points().map(|point| point.1).max()?,
    );
    Some(Area {
        left,
        top,
        width: (right - left).max(1),
        height: (bottom - top).max(1),
    })
}

/// Compute reported `0..1000` model bounds or point for any placed overlay item.
pub(super) fn reported(
    item: &Item,
    placed: &Placed,
    screen: Screen,
) -> (Option<[i32; 4]>, Option<[i32; 2]>) {
    let to_model = |area: Area| {
        let (left, top) = screen.to_model((area.left, area.top));
        let (right, bottom) = screen.to_model((area.left + area.width, area.top + area.height));
        Some([left, top, right, bottom])
    };
    if item.kind == "line"
        && let (Some((fx, fy)), Some((tx, ty))) = (item.from, item.target.point)
    {
        let bounds = [fx.min(tx), fy.min(ty), fx.max(tx), fy.max(ty)];
        return (Some(bounds.map(|edge| edge.round() as i32)), None);
    }
    if let Some(area) = placed.area {
        return (to_model(area), None);
    }
    let pixels = |value: &Value| value.as_i64().map(|pixels| pixels as i32);
    let at = &placed.look["at_px"];
    let (Some(x), Some(y)) = (pixels(&at[0]), pixels(&at[1])) else {
        return (None, None);
    };
    match (
        pixels(&placed.look["width_px"]),
        pixels(&placed.look["height_px"]),
    ) {
        (Some(width), Some(height)) => {
            let area = square_around((x, y), (width, height));
            (to_model(area.clipped_to(screen.area)), None)
        }
        _ => {
            let (x, y) = screen.to_model((x, y));
            (None, Some([x, y]))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_without_its_control_leaves_no_place() {
        let by_id = Target {
            id: Some(12),
            ..Target::default()
        };
        assert!(is_only_named(&by_id));
        let with_point = Target {
            point: Some((500.0, 500.0)),
            ..by_id
        };
        assert!(!is_only_named(&with_point));
        assert!(!is_only_named(&Target::default()));
    }

    #[test]
    fn different_things_on_one_spot_are_not_both_drawn() {
        let item = |id: &str, kind: &'static str, name: &str| Item {
            id: id.to_string(),
            kind,
            target: Target {
                name: Some(name.to_string()),
                ..Target::default()
            },
            ..Item::default()
        };
        let items = [
            item("a", "box", "the first"),
            item("b", "box", "the second"),
            item("c", "arrow", "the second"),
            item("d", "box", "the first"),
        ];
        let area = square_around((500, 500), (40, 40));
        let places = items
            .iter()
            .map(|_| {
                Ok(Placed {
                    area: Some(area),
                    ..Placed::free(Value::Null)
                })
            })
            .collect();
        let checked = without_doubles(&items, places);
        let are_drawn: Vec<bool> = checked.iter().map(Result::is_ok).collect();
        assert_eq!(are_drawn, [true, false, true, true]);
        assert!(matches!(&checked[1], Err(why) if why.contains("same spot as a")));
    }

    #[test]
    fn boxes_are_compared_by_what_they_share() {
        let whole = square_around((500, 500), (200, 100));
        assert!((shared(whole, whole) - 1.0).abs() < 1e-9);
        assert!(shared(whole, square_around((510, 505), (210, 100))) > SAME_BOX_FROM);
        assert!(shared(whole, square_around((420, 540), (30, 20))) < SAME_BOX_FROM);
        assert_eq!(shared(whole, square_around((900, 500), (200, 100))), 0.0);
    }
}
