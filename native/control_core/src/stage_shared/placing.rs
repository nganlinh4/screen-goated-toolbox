//! Finds the place on the screen that an item is about.

use serde_json::Value;

use super::items::Item;
use crate::steps::Target;
use crate::types::{Area, Screen};

/// A place without a size, in thousandths of the screen's short edge.
pub const POINT_SIZE: i32 = 40;
/// How far beside a thing its rough center may lie, in thousandths.
pub const BESIDE: i32 = 30;
/// Two boxes that share less than this are not about the same thing.
pub const SAME_BOX_FROM: f64 = 0.4;
/// Share of the screen in percent up to which a control is marked as a whole.
pub const LARGEST_THING: (i32, i32) = (75, 70);
/// Default auto-fade duration (seconds) for transient pointer/highlight marks
/// when the model omits `seconds`, preventing stale overlays across later turns.
pub const TRANSIENT_MARK_STAY_SECONDS: u32 = 25;

/// An item that has its place.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Placed {
    /// Its description for the page, with places in desktop pixels.
    pub look: Value,
    /// What it is about, to follow it.
    pub area: Option<Area>,
    /// What that is called, to find it again.
    pub name: Option<String>,
}

impl Placed {
    pub fn free(look: Value) -> Self {
        Self {
            look,
            area: None,
            name: None,
        }
    }
}

/// Where the model saw what an item is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Given {
    /// Its middle.
    pub point: (i32, i32),
    /// All of it, when the model gave its edges.
    pub whole: Option<Area>,
}

/// Something on the screen that an item can be tied to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Thing {
    pub area: Area,
    pub name: Option<String>,
}

/// Whether nothing but a control can be meant, so that without the control the
/// item has no place.
pub fn is_only_named(target: &Target) -> bool {
    target.point.is_none() && (target.id.is_some() || target.name.is_some())
}

/// Whether `point`, where the model saw the middle of a thing, lies in `area`
/// or right beside it.
pub fn is_at(screen: Screen, area: Area, point: (i32, i32)) -> bool {
    let across = screen.area.width * BESIDE / 1000;
    let down = screen.area.height * BESIDE / 1000;
    Area {
        left: area.left - across,
        top: area.top - down,
        width: area.width + 2 * across,
        height: area.height + 2 * down,
    }
    .contains(point)
}

/// What is at a place that the model saw. A control there gives the exact
/// edges, unless the model saw something larger or smaller.
pub fn pointed_at_area(screen: Screen, given: Given, there: Option<Thing>) -> Thing {
    match (given.whole, there) {
        (Some(whole), Some(thing)) if shared(thing.area, whole) >= SAME_BOX_FROM => thing,
        (Some(whole), there) => Thing {
            area: whole,
            name: there.and_then(|thing| thing.name),
        },
        (None, Some(thing)) => thing,
        (None, None) => {
            let short = screen.area.width.min(screen.area.height);
            let side = (short * POINT_SIZE / 1000).max(2);
            Thing {
                area: square_around(given.point, (side, side)),
                name: None,
            }
        }
    }
}

/// Two marks of one kind on one spot that were meant for different things: at
/// least one of them is wrong, so only the first is drawn.
pub fn without_doubles(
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
pub fn shared(one: Area, other: Area) -> f64 {
    one.iou(other)
}

pub fn square_around((x, y): (i32, i32), (width, height): (i32, i32)) -> Area {
    Area {
        left: x - width / 2,
        top: y - height / 2,
        width,
        height,
    }
}

/// Bounding box spanning all points in `strokes`.
pub fn around(strokes: &[Vec<(i32, i32)>]) -> Option<Area> {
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

/// Compute reported `0..=1000` model bounds or point for any placed overlay item.
pub fn reported(
    item: &Item,
    placed: &Placed,
    screen: Screen,
) -> (Option<[i32; 4]>, Option<[i32; 2]>) {
    let to_model = |area: Area| {
        let (left, top) = screen.to_model((area.left, area.top));
        let (right, bottom) = screen.to_model((area.right(), area.bottom()));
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

    #[test]
    fn stroke_bounds_and_reported_line_coords_compute_cleanly() {
        let box_area = around(&[vec![(10, 20), (50, 10)], vec![(30, 80)]]).unwrap();
        assert_eq!(
            box_area,
            Area {
                left: 10,
                top: 10,
                width: 40,
                height: 70
            }
        );
        let screen = Screen {
            area: Area {
                left: 0,
                top: 0,
                width: 1000,
                height: 1000,
            },
            number: 1,
            count: 1,
        };
        let line = Item {
            kind: "line",
            from: Some((300.0, 400.0)),
            target: Target {
                point: Some((100.0, 200.0)),
                ..Target::default()
            },
            ..Item::default()
        };
        assert_eq!(
            reported(&line, &Placed::free(Value::Null), screen),
            (Some([100, 200, 300, 400]), None)
        );
    }
}
