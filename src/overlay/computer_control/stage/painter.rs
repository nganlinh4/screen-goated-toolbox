//! Paints sketches. A second model writes the picture, and the page shows each
//! shape the moment it is written, so painting is something to watch.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use serde_json::json;
use sgt_control_core::host::{Cancel, HostTransport};
use sgt_control_core::race::{self, Ask, Patience, Question, compete};
use sgt_control_core::trace;

use super::board;
use crate::model_config::{CONTROL_PAINTING_MODEL_CHAIN_IDS as MODELS, get_model_by_id};
use crate::overlay::computer_control::{host, session};
use crate::win_raii::lock_unpoisoned;

const BRIEF: &str = include_str!("painter.txt");
const PATIENCE: Patience = Patience {
    head_start: Duration::from_millis(3500),
    longest: Duration::from_secs(90),
};

/// The pictures being painted, by id.
static EASELS: LazyLock<Mutex<HashMap<String, Cancel>>> = LazyLock::new(Mutex::default);

pub(super) struct Order {
    pub id: String,
    pub idea: String,
    /// Page pixels.
    pub size: (f64, f64),
}

/// Paint `order`, or repaint the picture that has the same id.
pub(super) fn paint(order: Order) {
    let cancel = Cancel::new();
    let earlier = lock_unpoisoned(&EASELS).insert(order.id.clone(), cancel.clone());
    if let Some(earlier) = earlier {
        earlier.set();
    }
    let picture = board::picture(&order.id);
    trace::spawn(move || {
        let id = &order.id;
        let brief = brief(&order, picture.as_deref().unwrap_or_default());
        let runtime = Arc::new(host::runtime::WindowsHostRuntime::new());
        let done = compete(
            runtime.as_ref(),
            MODELS,
            PATIENCE,
            &cancel,
            ask(brief, Arc::clone(&runtime)),
            |run_id, shapes| {
                if !cancel.is_set() {
                    board::paint(id, run_id, shapes);
                }
            },
        );
        {
            let mut easels = lock_unpoisoned(&EASELS);
            if cancel.is_set() {
                return;
            }
            easels.remove(id);
        }
        match done {
            Ok(()) => board::painted(id),
            Err(error) => {
                crate::log_info!("[Control] painting failed: {error:#}");
                board::remove(id);
                session::tell(&format!(
                    "Your sketch {id:?} could not be painted now. Use other items instead."
                ));
            }
        }
    });
}

/// Stop painting `id`; `*` means all of them.
pub(super) fn put_away(id: &str) {
    lock_unpoisoned(&EASELS).retain(|name, cancel| {
        let stays = id != "*" && name != id;
        if !stays {
            cancel.set();
        }
        stays
    });
}

fn brief(order: &Order, earlier: &str) -> String {
    let (width, height) = order.size;
    let mut brief = format!(
        "{BRIEF}\nThe space: about {width:.0} x {height:.0} pixels.\nThe picture: {}",
        order.idea
    );
    if !earlier.is_empty() {
        brief
            .push_str("\nThis is the picture so far. Keep all that the request does not change:\n");
        brief.push_str(earlier);
    }
    brief
}

fn ask(brief: String, runtime: Arc<host::runtime::WindowsHostRuntime>) -> Arc<Ask> {
    let parts = json!([{ "text": brief }]);
    let transport: Arc<dyn HostTransport> = Arc::new(host::transport::WindowsHostTransport);
    let api_key = session::api_key().unwrap_or_default();
    Arc::new(move |model_id, cancel, on_shapes| {
        let api_model = get_model_by_id(model_id)
            .map(|m| m.full_name)
            .unwrap_or_else(|| model_id.to_string());
        let mut shapes = Shapes::default();
        let question = Question {
            parts: &parts,
            thinking_level: None,
            schema: None,
            media_resolution: None,
            enable_google_search: false,
            longest: PATIENCE.longest,
            label: "painting",
        };
        race::ask_model(
            &transport,
            runtime.as_ref(),
            &api_key,
            (model_id, &api_model),
            &question,
            cancel,
            &mut |words| {
                if let Some(whole) = shapes.take(words) {
                    on_shapes(&whole);
                }
            },
        )
        .map(|_| ())
    })
}

#[derive(Default)]
struct Shapes {
    begun: bool,
    held: String,
}

impl Shapes {
    fn take(&mut self, words: &str) -> Option<String> {
        self.held.push_str(words);
        if !self.begun {
            let start = ["<svg", "<div"]
                .iter()
                .filter_map(|tag| self.held.find(tag))
                .min()?;
            self.held.drain(..start);
            self.begun = true;
        }
        let end = self.held.rfind('>')? + 1;
        Some(self.held.drain(..end).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_whole_tags_of_the_picture_are_shown() {
        let mut shapes = Shapes::default();
        assert_eq!(shapes.take("Here you go: ```sv"), None);
        assert_eq!(shapes.take("g\n<svg view"), None);
        assert_eq!(
            shapes.take("Box='0 0 9 9'><cir").unwrap(),
            "<svg viewBox='0 0 9 9'>"
        );
        assert_eq!(
            shapes.take("cle r='4'/><text>Hel").unwrap(),
            "<circle r='4'/><text>"
        );
        assert_eq!(
            shapes.take("lo</text></svg>\n```").unwrap(),
            "Hello</text></svg>"
        );
        assert_eq!(shapes.take("\nEnjoy"), None);
    }

    #[test]
    fn every_painter_speaks_the_protocol_used_here() {
        for id in MODELS {
            let model = crate::model_config::get_model_by_id(id).unwrap();
            assert_eq!(model.provider, "google", "{id}");
        }
    }

    #[test]
    fn a_change_brings_the_picture_so_far() {
        let order = Order {
            id: "a".to_string(),
            idea: "make it blue".to_string(),
            size: (300.0, 200.0),
        };
        assert!(!brief(&order, "").contains("so far"));
        assert!(brief(&order, "<svg>old</svg>").ends_with("<svg>old</svg>"));
    }
}
