//! The items on the page: what they are and where, for the screen notes that
//! the model reads, and how the page draws them.

use std::fmt::Write as _;
use std::time::{Duration, Instant};

use serde_json::Value;

/// The one kind that goes on while the assistant acts.
pub const TIMER: &str = "timer";
pub const SKETCH: &str = "sketch";
const MAX_LISTED: usize = 20;
const MAX_TEXT_CHARS: usize = 32;

/// A sketch as far as it is painted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SketchPicture {
    pub run: u64,
    pub tags: String,
    pub is_finished: bool,
}

/// One active item tracked on the overlay stage.
#[derive(Clone, Debug, Default)]
pub struct Entry {
    pub id: String,
    pub kind: String,
    /// Thousandths of the screen, as the model counts.
    pub bounds: Option<[i32; 4]>,
    pub point: Option<[i32; 2]>,
    pub text: Option<String>,
    pub expires: Option<Instant>,
    /// When a timer rings.
    pub rings: Option<Instant>,
    /// The item and its monitor in the words of the page.
    pub spec: Value,
    pub screen: Value,
    /// How far it followed what it is tied to.
    pub moved: Option<Value>,
    pub picture: Option<SketchPicture>,
}

impl Entry {
    /// The item as a page that starts at `now` has to draw it.
    pub fn spec_at(&self, now: Instant) -> Value {
        let mut spec = self.spec.clone();
        for (field, until) in [("stay", self.expires), ("seconds", self.rings)] {
            if let Some(until) = until {
                spec[field] = until.saturating_duration_since(now).as_secs_f64().into();
            }
        }
        spec
    }
}

/// In-memory collection of currently displayed overlay items.
#[derive(Default)]
pub struct Inventory {
    entries: Vec<Entry>,
}

impl Inventory {
    pub const fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub fn get(&mut self, id: &str) -> Option<&mut Entry> {
        self.entries.iter_mut().find(|entry| entry.id == id)
    }

    /// A sketch that is painted anew shows the old picture until then.
    pub fn record(&mut self, mut entry: Entry) {
        if let Some(old) = self.get(&entry.id)
            && old.kind == SKETCH
            && entry.kind == SKETCH
        {
            entry.picture = old.picture.take();
        }
        self.remove(&entry.id);
        self.entries.push(entry);
    }

    /// `*` means all of them.
    pub fn remove(&mut self, id: &str) {
        self.entries.retain(|entry| id != "*" && entry.id != id);
    }

    /// Clear transient marks while leaving active timers running.
    pub fn clear_marks(&mut self) {
        self.entries.retain(|entry| entry.kind == TIMER);
    }

    pub fn prune(&mut self, now: Instant) {
        self.entries
            .retain(|entry| entry.expires.is_none_or(|until| now < until));
    }

    pub fn summary_at(&mut self, now: Instant) -> Option<String> {
        self.prune(now);
        if self.entries.is_empty() {
            return None;
        }
        let mut parts = Vec::with_capacity(self.entries.len().min(MAX_LISTED));
        for entry in self.entries.iter().take(MAX_LISTED) {
            let mut item = format!("{} ({}", entry.id, entry.kind);
            if let Some(text) = &entry.text
                && !text.is_empty()
            {
                let short = short_text(text);
                let _ = write!(item, " {short:?}");
            }
            if let Some([l, t, r, b]) = entry.bounds {
                let _ = write!(item, " {l},{t}-{r},{b}");
            } else if let Some([x, y]) = entry.point {
                let _ = write!(item, " {x},{y}");
            }
            item.push(')');
            parts.push(item);
        }
        Some(parts.join("; "))
    }
}

/// The moment that lies `seconds` after `now`.
pub fn moment_after(now: Instant, seconds: Option<f64>) -> Option<Instant> {
    seconds
        .filter(|s| s.is_finite() && *s > 0.0)
        .and_then(|s| Duration::try_from_secs_f64(s).ok())
        .and_then(|wait| now.checked_add(wait))
}

fn short_text(text: &str) -> String {
    let flat: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match flat.char_indices().nth(MAX_TEXT_CHARS) {
        Some((end, _)) => format!("{}…", flat[..end].trim_end()),
        None => flat,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn entry(id: &str, kind: &str) -> Entry {
        Entry {
            id: id.into(),
            kind: kind.into(),
            ..Entry::default()
        }
    }

    #[test]
    fn records_updates_expires_and_clears_overlays() {
        let mut inv = Inventory::new();
        let now = Instant::now();
        inv.record(Entry {
            bounds: Some([100, 200, 400, 260]),
            expires: Some(now + Duration::from_secs(10)),
            ..entry("mark1", "highlight")
        });
        inv.record(Entry {
            point: Some([500, 430]),
            text: Some("Status text".into()),
            ..entry("label1", "note")
        });
        assert_eq!(
            inv.summary_at(now).unwrap(),
            "mark1 (highlight 100,200-400,260); label1 (note \"Status text\" 500,430)"
        );
        inv.record(Entry {
            point: Some([500, 460]),
            text: Some("Updated".into()),
            ..entry("label1", "note")
        });
        assert_eq!(
            inv.summary_at(now + Duration::from_secs(15)).unwrap(),
            "label1 (note \"Updated\" 500,460)"
        );
        inv.remove("*");
        assert_eq!(inv.summary_at(now + Duration::from_secs(16)), None);
    }

    #[test]
    fn a_timer_outlasts_the_drawings() {
        let mut inv = Inventory::new();
        inv.record(entry("a", "ring"));
        inv.record(entry("b", TIMER));
        inv.clear_marks();
        assert_eq!(inv.summary_at(Instant::now()).unwrap(), "b (timer)");
    }

    #[test]
    fn a_new_page_counts_on_from_where_the_old_one_was() {
        let now = Instant::now();
        let timer = Entry {
            rings: moment_after(now, Some(60.0)),
            spec: json!({ "id": "a", "seconds": 60.0 }),
            ..entry("a", TIMER)
        };
        let later = |seconds| timer.spec_at(now + Duration::from_secs(seconds))["seconds"].clone();
        assert_eq!(later(45), 15.0);
        // It rang while there was no page.
        assert_eq!(later(90), 0.0);
        assert!(timer.spec_at(now).get("stay").is_none());
    }

    #[test]
    fn a_sketch_keeps_its_picture_until_it_is_painted_anew() {
        let picture = SketchPicture {
            run: 1,
            tags: "<svg></svg>".into(),
            is_finished: true,
        };
        let mut inv = Inventory::new();
        inv.record(Entry {
            picture: Some(picture.clone()),
            ..entry("a", SKETCH)
        });
        inv.record(entry("a", SKETCH));
        assert_eq!(inv.get("a").unwrap().picture, Some(picture));
        inv.record(entry("a", "note"));
        assert_eq!(inv.get("a").unwrap().picture, None);
    }
}
