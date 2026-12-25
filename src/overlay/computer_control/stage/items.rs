//! What the model may put on the screen, checked before it is drawn.

use serde_json::{Value, json};

use crate::overlay::computer_control::eyes::Area;
use crate::overlay::computer_control::steps::{
    Target, only_a_place, positive_id, split_id_prefix, without_place,
};

const MOST_ITEMS: usize = 40;
const MOST_TEXT_CHARS: usize = 2_000;
const MOST_IDEA_CHARS: usize = 6_000;
const MOST_OPTIONS: usize = 6;
const LONGEST_TIMER_SECONDS: f64 = 24.0 * 3600.0;
const COLORS: [&str; 9] = [
    "red", "orange", "yellow", "green", "blue", "purple", "pink", "white", "black",
];

const KINDS: [&str; 14] = [
    "note",
    "ring",
    "box",
    "arrow",
    "underline",
    "highlight",
    "cross",
    "dot",
    "line",
    "pen",
    "spotlight",
    "sketch",
    "timer",
    "choices",
];

/// Kinds that can be drawn at any number of places at once.
const MARKS: [&str; 8] = [
    "ring",
    "box",
    "highlight",
    "underline",
    "arrow",
    "cross",
    "dot",
    "spotlight",
];

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Item {
    pub id: String,
    pub kind: &'static str,
    pub target: Target,
    /// Where an arrow or a line starts; 0 to 1000.
    pub from: Option<(f64, f64)>,
    /// Width and height of what it is about, around the point of the target; 0
    /// to 1000 of the screen.
    pub size: Option<(f64, f64)>,
    /// Hand-drawn strokes; 0 to 1000.
    pub strokes: Vec<Vec<(f64, f64)>>,
    /// What a sketch should show; the painter paints it.
    pub idea: Option<String>,
    /// What it is about, when that was found already: its place and its name.
    pub exact: Option<(Area, String)>,
    /// Everything that needs no place: goes to the page as it is.
    pub look: Value,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Request {
    pub items: Vec<Item>,
    /// Ids to remove first; "*" means everything.
    pub clear: Vec<String>,
}

pub(super) fn parse(args: &Value) -> Result<Request, String> {
    let clear: Vec<String> = match args.get("clear") {
        Some(Value::String(id)) if id == "all" => vec!["*".to_string()],
        Some(Value::String(ids)) => ids.split(',').map(|id| id.trim().to_string()).collect(),
        _ => Vec::new(),
    };
    let items = args.get("items").and_then(Value::as_array);
    let items = items.map(Vec::as_slice).unwrap_or_default();
    if items.is_empty() && clear.is_empty() {
        return Err("send items, or clear".to_string());
    }
    if items.len() > MOST_ITEMS {
        return Err(format!("too many items; send at most {MOST_ITEMS} at once"));
    }
    let items = items
        .iter()
        .enumerate()
        .map(|(index, item)| {
            parse_item(item, index).map_err(|error| format!("item {}: {error}", index + 1))
        })
        .collect::<Result<_, _>>()?;
    Ok(Request { items, clear })
}

/// The same mark for many things whose places are known.
pub(super) fn marks(things: Vec<(Area, String)>, look: &Value) -> Result<Request, String> {
    let mut one = look.clone();
    // Any place will do: each mark gets its own.
    (one["x"], one["y"]) = (0.into(), 0.into());
    let one = parse_item(&one, 0)?;
    if !MARKS.contains(&one.kind) {
        return Err(format!("{} is no mark; use {}", one.kind, MARKS.join(", ")));
    }
    let numbered = |(at, thing): (usize, (Area, String))| {
        let mut item = one.clone();
        item.id = format!("{}{}", one.kind, at + 1);
        item.look["id"] = item.id.as_str().into();
        item.exact = Some(thing);
        item
    };
    Ok(Request {
        items: things.into_iter().enumerate().map(numbered).collect(),
        clear: Vec::new(),
    })
}

fn parse_item(item: &Value, index: usize) -> Result<Item, String> {
    let words = |field: &str| {
        item.get(field)
            .and_then(Value::as_str)
            .filter(|text| !text.trim().is_empty())
    };
    let number = |field: &str| item.get(field).and_then(Value::as_f64);
    let pair = |x: &str, y: &str| Some((number(x)?, number(y)?));
    let raw_target = words("target");
    let (prefix_id, stripped_name) = raw_target.map(split_id_prefix).unwrap_or((None, None));
    let id = positive_id(item, "control_id").or(prefix_id);
    let trailing_point = stripped_name.as_deref().and_then(trailing_place);
    let clean_name = stripped_name
        .map(|s| without_place(&s))
        .filter(|s| !s.is_empty());
    let place_only = clean_name.as_deref().and_then(only_a_place);
    let wanted = words("kind").unwrap_or_default();
    let (center, size) = item.get("box_2d").and_then(bounds).unzip();
    // A line ends at a point, everything else is about a whole thing.
    let point = match wanted {
        "line" => pair("x", "y").or(center),
        _ => center.or_else(|| pair("x", "y")),
    };
    let target = Target {
        id,
        name: clean_name.filter(|_| place_only.is_none()),
        point: point.or(place_only).or(trailing_point).map(on_screen),
    };
    let placed = target.is_given();
    // The model makes up kinds now and then. Its words and its place still say
    // what it means, and asking again would cost a second.
    let kind = KINDS.into_iter().find(|kind| *kind == wanted);
    let kind = kind.unwrap_or(if placed { "ring" } else { "note" });
    let text = words("text").unwrap_or_default();
    if text.chars().count() > MOST_TEXT_CHARS {
        return Err(format!("text is longer than {MOST_TEXT_CHARS} characters"));
    }
    let mut look = json!({
        // Without an id, items of one kind replace each other in order.
        "id": words("id").map_or_else(|| format!("{kind}{}", index + 1), str::to_string),
        "kind": kind,
        "text": text,
    });
    if let Some(color) = words("color") {
        let hex = color.len() == 7
            && color.starts_with('#')
            && color[1..].chars().all(|digit| digit.is_ascii_hexdigit());
        let named = color.strip_prefix('#').unwrap_or(color);
        if hex {
            look["color"] = color.into();
        } else if COLORS.contains(&named) {
            look["color"] = named.into();
        } else {
            return Err(format!("{color:?} is not a color; use a name or #rrggbb"));
        }
    }
    if let Some(size) = words("size") {
        if !["small", "normal", "big", "huge"].contains(&size) {
            return Err(format!("{size:?} is not a size"));
        }
        look["size"] = size.into();
    }
    let parsed = Item {
        id: look["id"].as_str().unwrap_or_default().to_string(),
        kind,
        target,
        from: pair("from_x", "from_y").map(on_screen),
        size,
        strokes: strokes(words("points").unwrap_or_default())?,
        idea: words("idea")
            .filter(|_| kind == "sketch")
            .map(str::to_string),
        exact: None,
        look: Value::Null,
    };
    match kind {
        "note" if text.is_empty() => return Err("text is missing".to_string()),
        "choices" => {
            let options: Vec<&str> = item
                .get("options")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .take(MOST_OPTIONS)
                .collect();
            if options.is_empty() || text.is_empty() {
                return Err("choices need text and options".to_string());
            }
            look["options"] = json!(options);
        }
        "timer" => {
            let seconds = number("seconds").filter(|n| (1.0..=LONGEST_TIMER_SECONDS).contains(n));
            look["seconds"] = seconds.ok_or("seconds is missing")?.into();
        }
        "sketch" => {
            let idea = parsed.idea.as_ref().ok_or("idea is missing")?;
            if idea.chars().count() > MOST_IDEA_CHARS {
                return Err(format!("idea is longer than {MOST_IDEA_CHARS} characters"));
            }
        }
        "pen" if parsed.strokes.is_empty() => return Err("points are missing".to_string()),
        "note" | "pen" => {}
        "line" if parsed.from.is_none() => {
            return Err("give from_x and from_y, and x and y".to_string());
        }
        _ if !placed => return Err("give target, or x and y".to_string()),
        _ => {}
    }
    if kind != "timer"
        && let Some(stay) = number("seconds").filter(|n| *n > 0.0)
    {
        look["stay"] = stay.into();
    }
    Ok(Item { look, ..parsed })
}

/// Center and size of `[top, left, bottom, right]`, the order in which vision
/// models give the edges of a thing. An empty box says nothing.
fn bounds(edges: &Value) -> Option<((f64, f64), (f64, f64))> {
    let edges: Vec<f64> = edges
        .as_array()?
        .iter()
        .map(|edge| Some(edge.as_f64()?.clamp(0.0, 1000.0)))
        .collect::<Option<_>>()?;
    let [top, left, bottom, right] = edges[..] else {
        return None;
    };
    let size = (right - left, bottom - top);
    let center = ((left + right) / 2.0, (top + bottom) / 2.0);
    (size.0 > 0.0 && size.1 > 0.0).then_some((center, size))
}

fn on_screen((x, y): (f64, f64)) -> (f64, f64) {
    (x.clamp(0.0, 1000.0), y.clamp(0.0, 1000.0))
}

/// Extract a trailing `x,y` pair appended to a control label (e.g. `"Label 285,941"`).
fn trailing_place(raw: &str) -> Option<(f64, f64)> {
    let (_, last) = raw.trim().rsplit_once(' ')?;
    only_a_place(last)
}

/// "x,y x,y; x,y x,y" — strokes separated by semicolons.
fn strokes(text: &str) -> Result<Vec<Vec<(f64, f64)>>, String> {
    let point = |pair: &str| {
        let (x, y) = pair.split_once(',')?;
        let number = |text: &str| text.trim().parse::<f64>().ok().filter(|n| n.is_finite());
        Some(on_screen((number(x)?, number(y)?)))
    };
    text.split(';')
        .filter(|stroke| !stroke.trim().is_empty())
        .map(|stroke| {
            stroke
                .split_whitespace()
                .map(|pair| point(pair).ok_or_else(|| format!("{pair:?} is not x,y")))
                .collect::<Result<Vec<_>, _>>()
        })
        .filter(|stroke| stroke.as_ref().map_or(true, |points| points.len() > 1))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(item: Value) -> Result<Item, String> {
        parse(&json!({ "items": [item] })).map(|mut request| request.items.remove(0))
    }

    #[test]
    fn a_note_needs_words_and_nothing_else() {
        let note = one(json!({"id": "a", "kind": "note", "text": "Hi", "color": "red"})).unwrap();
        assert_eq!((note.id.as_str(), note.kind), ("a", "note"));
        assert_eq!(note.look["color"], "red");
        assert!(one(json!({"kind": "note", "text": " "})).is_err());
    }

    #[test]
    fn marks_need_something_to_mark() {
        assert!(one(json!({"kind": "ring", "target": "Save"})).is_ok());
        assert!(one(json!({"kind": "arrow", "x": 3, "y": 4})).is_ok());
        assert!(one(json!({"kind": "ring"})).unwrap_err().contains("target"));
        assert!(one(json!({"kind": "line", "x": 3, "y": 4})).is_err());
    }

    #[test]
    fn one_mark_is_drawn_for_each_thing_at_its_own_place() {
        let things = || {
            vec![
                (Area::default(), "a".to_string()),
                (Area::default(), "b".into()),
            ]
        };
        let request = marks(things(), &json!({ "kind": "box", "color": "red" })).unwrap();
        let ids: Vec<&str> = request.items.iter().map(|item| item.id.as_str()).collect();
        assert_eq!(ids, ["box1", "box2"]);
        assert_eq!(request.items[1].look["id"], "box2");
        assert_eq!(request.items[1].exact.as_ref().unwrap().1, "b");
        assert_eq!(marks(things(), &json!({})).unwrap().items[0].kind, "ring");
        assert!(marks(things(), &json!({ "kind": "timer", "seconds": 5 })).is_err());
        assert!(marks(things(), &json!({ "color": "url(x)" })).is_err());
    }

    #[test]
    fn a_made_up_kind_still_shows_what_was_meant() {
        let signal = one(json!({"kind": "signal", "x": 3, "y": 4, "text": "Here"})).unwrap();
        assert_eq!(
            (signal.kind, &signal.look["text"]),
            ("ring", &json!("Here"))
        );
        assert_eq!(
            one(json!({"kind": "banner", "text": "Hi"})).unwrap().kind,
            "note"
        );
    }

    #[test]
    fn strokes_are_read_and_kept_on_the_screen() {
        let pen = one(json!({"kind": "pen", "points": "1,2 3,4 5000,6; 7,8 9,10; 1,1"})).unwrap();
        assert_eq!(pen.strokes.len(), 2);
        assert_eq!(pen.strokes[0][2], (1000.0, 6.0));
        assert!(one(json!({"kind": "pen", "points": "1,2 zebra"})).is_err());
    }

    #[test]
    fn a_sketch_needs_an_idea() {
        let sketch = one(json!({"kind": "sketch", "idea": "a cat"})).unwrap();
        assert_eq!(sketch.idea.as_deref(), Some("a cat"));
        assert!(one(json!({"kind": "sketch", "text": "a cat"})).is_err());
        assert_eq!(
            one(json!({"kind": "note", "text": "a", "idea": "b"}))
                .unwrap()
                .idea,
            None
        );
    }

    #[test]
    fn colors_cannot_carry_anything_but_a_color() {
        assert!(one(json!({"kind": "note", "text": "a", "color": "#12aBef"})).is_ok());
        assert_eq!(
            one(json!({"kind": "note", "text": "a", "color": "#red"}))
                .unwrap()
                .look["color"],
            "red"
        );
        assert!(one(json!({"kind": "note", "text": "a", "color": "url(x)"})).is_err());
        assert!(one(json!({"kind": "note", "text": "a", "color": "#12aéf"})).is_err());
    }

    #[test]
    fn marks_accept_control_id_and_trailing_coordinates() {
        let by_ctrl = one(json!({"kind": "highlight", "control_id": 74})).unwrap();
        assert_eq!(by_ctrl.target.id, Some(74));
        assert_eq!(by_ctrl.target.name, None);

        let with_coords =
            one(json!({"kind": "highlight", "target": "Section Heading 285,941"})).unwrap();
        assert_eq!(with_coords.target.name.as_deref(), Some("Section Heading"));
        assert_eq!(with_coords.target.point, Some((285.0, 941.0)));
    }

    #[test]
    fn a_box_gives_the_whole_thing_and_a_line_its_end() {
        let place = |item: Value| {
            let item = one(item).unwrap();
            (item.target.point, item.size)
        };
        let edges = json!([300, 380, 640, 580]);
        assert_eq!(
            place(json!({"kind": "box", "box_2d": edges, "x": 385, "y": 630})),
            (Some((480.0, 470.0)), Some((200.0, 340.0)))
        );
        let line =
            json!({"kind": "line", "box_2d": edges, "from_x": 1, "from_y": 2, "x": 9, "y": 8});
        assert_eq!(place(line).0, Some((9.0, 8.0)));
        // Nothing, half of one, and one turned inside out.
        for edges in [json!([]), json!([1, 2]), json!([640, 380, 300, 580])] {
            let point = json!({"kind": "ring", "box_2d": edges, "x": 5, "y": 6});
            assert_eq!(place(point), (Some((5.0, 6.0)), None));
        }
    }

    #[test]
    fn everything_or_some_can_be_cleared() {
        assert_eq!(parse(&json!({"clear": "all"})).unwrap().clear, ["*"]);
        assert_eq!(parse(&json!({"clear": "a, b"})).unwrap().clear, ["a", "b"]);
        assert!(parse(&json!({})).is_err());
    }
}
