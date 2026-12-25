//! Things that programs put before the user: exact marks, pictures side by side,
//! and longer texts.

use anyhow::{Result, anyhow, ensure};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};

use super::items::{Item, Request, marks};
use super::{board, draw};
use crate::overlay::computer_control::eyes::Area;

/// Each follows its thing, and is asked where that is many times a second.
const MOST_MARKS: usize = 60;
const MOST_TEXT_CHARS: usize = 60_000;

/// A picture for the screen of the user.
pub(in crate::overlay::computer_control) struct Framed {
    pub jpeg: Vec<u8>,
    pub size: (u32, u32),
    pub caption: String,
}

/// Mark every one of `things`, and return how many are marked.
pub(in crate::overlay::computer_control) fn mark_things(
    mut things: Vec<(Area, String)>,
    look: &Value,
) -> Result<usize, String> {
    things.truncate(MOST_MARKS);
    let asked = things.len();
    let request = marks(things, look)?;
    // Marks of the same kind from before would stay where nothing is meant now.
    let kind = request.items.first().map_or("", |item| item.kind);
    for old in asked + 1..=MOST_MARKS {
        board::remove(&format!("{kind}{old}"));
    }
    is_drawn(&draw(request))
        .map(|()| asked)
        .map_err(|error| error.to_string())
}

/// Lay pictures side by side in front of everything else.
pub(in crate::overlay::computer_control) fn pictures(all: &[Framed]) -> Result<()> {
    let framed = |it: &Framed| {
        json!({
            "src": format!("data:image/jpeg;base64,{}", STANDARD.encode(&it.jpeg)),
            "w": it.size.0, "h": it.size.1, "caption": it.caption,
        })
    };
    let all: Vec<Value> = all.iter().map(framed).collect();
    let look = json!({ "id": "pictures", "kind": "pictures", "text": "", "pictures": all });
    is_drawn(&draw(panel("pictures", "pictures", look)))
}

/// Put a text or a table before the user, as long as it may be.
pub(in crate::overlay::computer_control) fn note(words: &str) -> Result<Value> {
    ensure!(!words.is_empty(), "there is no text to show");
    ensure!(
        words.chars().count() <= MOST_TEXT_CHARS,
        "the text is longer than {MOST_TEXT_CHARS} characters"
    );
    is_drawn(&draw(text("note-panel", words)))?;
    Ok("It is on the screen of the user.".into())
}

/// A panel with a text whose lines and columns stay as they are.
pub(super) fn text(id: &'static str, words: &str) -> Request {
    let look = json!({ "id": id, "kind": "result", "text": words, "look": "bubble" });
    panel(id, "result", look)
}

fn panel(id: &str, kind: &'static str, look: Value) -> Request {
    let item = Item {
        id: id.to_string(),
        kind,
        look,
        ..Item::default()
    };
    Request {
        items: vec![item],
        clear: Vec::new(),
    }
}

fn is_drawn(report: &Value) -> Result<()> {
    match report["status"].as_str() {
        Some("done") => Ok(()),
        _ => Err(anyhow!(
            "{}",
            report["problem"].as_str().unwrap_or("it was not drawn")
        )),
    }
}
