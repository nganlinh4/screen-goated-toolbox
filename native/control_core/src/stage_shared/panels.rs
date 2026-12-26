//! Things that programs put before the user: exact marks, pictures side by side,
//! and longer texts.

use anyhow::{Result, anyhow, ensure};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};

use super::items::{Item, Request, marks};
use crate::types::Area;

/// Each follows its thing, and is asked where that is many times a second.
pub const MOST_MARKS: usize = 60;
pub const MOST_TEXT_CHARS: usize = 60_000;

/// A picture for the screen of the user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Framed {
    pub jpeg: Vec<u8>,
    pub size: (u32, u32),
    pub caption: String,
}

/// Mark every one of `things`, and return how many are marked (plus stale IDs to clear).
pub fn build_mark_batch(
    mut things: Vec<(Area, String)>,
    look: &Value,
) -> Result<(Request, Vec<String>), String> {
    things.truncate(MOST_MARKS);
    let asked = things.len();
    let request = marks(things, look)?;
    let kind = request.items.first().map_or("", |item| item.kind);
    let stale_ids = (asked + 1..=MOST_MARKS)
        .map(|old| format!("{kind}{old}"))
        .collect();
    Ok((request, stale_ids))
}

/// Lay pictures side by side in front of everything else.
pub fn build_pictures_request(all: &[Framed]) -> Request {
    let encoded: Vec<Value> = all
        .iter()
        .map(|it| {
            json!({
                "src": format!("data:image/jpeg;base64,{}", STANDARD.encode(&it.jpeg)),
                "w": it.size.0,
                "h": it.size.1,
                "caption": it.caption,
            })
        })
        .collect();
    let look = json!({ "id": "pictures", "kind": "pictures", "text": "", "pictures": encoded });
    panel("pictures", "pictures", look)
}

/// Put a text or a table before the user, as long as it may be.
pub fn build_note_request(words: &str) -> Result<Request> {
    ensure!(!words.is_empty(), "there is no text to show");
    ensure!(
        words.chars().count() <= MOST_TEXT_CHARS,
        "the text is longer than {MOST_TEXT_CHARS} characters"
    );
    Ok(text_request("note-panel", words))
}

/// A panel with a text whose lines and columns stay as they are.
pub fn text_request(id: &'static str, words: &str) -> Request {
    let look = json!({ "id": id, "kind": "result", "text": words, "look": "bubble" });
    panel(id, "result", look)
}

/// Verify whether a stage draw report succeeded.
pub fn is_drawn(report: &Value) -> Result<()> {
    match report["status"].as_str() {
        Some("done") => Ok(()),
        _ => Err(anyhow!(
            "{}",
            report["problem"].as_str().unwrap_or("it was not drawn")
        )),
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_note_pictures_and_stale_mark_ids() {
        let (req, stale) = build_mark_batch(
            vec![(Area::around((50, 50)), "A".to_string())],
            &json!({ "kind": "box" }),
        )
        .unwrap();
        assert_eq!(req.items.len(), 1);
        assert_eq!(stale.len(), MOST_MARKS - 1);
        assert_eq!(stale[0], "box2");

        let note = build_note_request("hello").unwrap();
        assert_eq!(note.items[0].id, "note-panel");
        assert!(build_note_request("").is_err());

        let pics = build_pictures_request(&[Framed {
            jpeg: vec![1, 2, 3],
            size: (100, 50),
            caption: "one".to_string(),
        }]);
        assert_eq!(pics.items[0].kind, "pictures");
        assert!(is_drawn(&json!({ "status": "done" })).is_ok());
        assert!(is_drawn(&json!({ "status": "problem", "problem": "nope" })).is_err());
    }
}
