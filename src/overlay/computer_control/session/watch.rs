//! Keeps an eye on the screen for something the user waits for.
//!
//! The screen is compared here, many times a second and for free. Only when
//! it changed does a picture go to the judge, which was right on all 34
//! statements about real programs it was measured with.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use anyhow::Result;
use serde_json::{Value, json};

use crate::overlay::computer_control::eyes::{Screen, changed};
use crate::overlay::computer_control::judge::Judge;
use crate::overlay::computer_control::{stage, trace};

const GLANCE_EVERY: Duration = Duration::from_millis(250);
const ANSWER_WITHIN: Duration = Duration::from_secs(8);
/// A change too small for a glance is still found after this many gaps.
const GAPS_WHEN_STILL: u32 = 8;
const LONGEST: Duration = Duration::from_secs(12 * 60 * 60);
const MOST_FAILURES: u32 = 10;
const MOST_AT_ONCE: usize = 4;

/// The tool declared to the voice front-end.
pub(super) fn tool() -> Value {
    json!({
        "name": "watch",
        "description": "Monitor the current screen for a future visible condition. Returns immediately \
            and fires an event as soon as the condition holds. Do not poll while waiting.",
        "parameters": { "type": "OBJECT", "properties": {
            "until": { "type": "STRING", "description":
                "One independently verifiable statement about the visible state, including all necessary qualifiers." },
            "then": { "type": "STRING", "description":
                "What the user wants done or said at that moment." },
            "stop": { "type": "BOOLEAN", "description": "true ends all watching" }
        }}
    })
}

pub(super) struct Watch {
    judge: Judge,
    /// What happened, for the model.
    news: Sender<String>,
    arrived: Receiver<String>,
    open: Vec<Arc<Wish>>,
}

struct Wish {
    until: String,
    then: String,
    screen: Screen,
    over: AtomicBool,
}

impl Watch {
    pub(super) fn new(judge: Judge) -> Self {
        let (news, arrived) = channel();
        Self {
            judge,
            news,
            arrived,
            open: Vec::new(),
        }
    }

    /// Carry out a call and return its answer.
    pub(super) fn order(&mut self, args: &Value, screen: Option<Screen>) -> Result<Value, String> {
        if args["stop"].as_bool() == Some(true) {
            self.end();
            return Ok(json!({ "status": "stopped watching" }));
        }
        let text = |name: &str| args[name].as_str().unwrap_or_default().trim().to_string();
        let until = text("until");
        if until.is_empty() {
            return Err("until is missing".to_string());
        }
        self.tidy();
        if self.open.len() >= MOST_AT_ONCE {
            return Err(format!("already watching for {MOST_AT_ONCE} things"));
        }
        let screen = match screen {
            Some(screen) => screen,
            None => Screen::in_use().map_err(|error| format!("{error:#}"))?,
        };
        let wish = Arc::new(Wish {
            until,
            then: text("then"),
            screen,
            over: AtomicBool::new(false),
        });
        self.open.push(Arc::clone(&wish));
        let (judge, news) = (self.judge.clone(), self.news.clone());
        trace::spawn(move || {
            if let Some(found) = keep_watch(&judge, &wish) {
                let _ = news.send(found);
            }
            wish.over.store(true, Ordering::SeqCst);
        });
        stage::watching(true);
        Ok(json!({ "status": "watching", "next": "Tell the user so in a few words." }))
    }

    pub(super) fn end(&mut self) {
        for wish in self.open.drain(..) {
            wish.over.store(true, Ordering::SeqCst);
        }
        stage::watching(false);
    }

    pub(super) fn is_watching(&self) -> bool {
        !self.open.is_empty()
    }

    pub(super) fn next(&mut self) -> Option<String> {
        let news = self.arrived.try_recv().ok()?;
        self.tidy();
        Some(news)
    }

    fn tidy(&mut self) {
        self.open.retain(|wish| !wish.over.load(Ordering::SeqCst));
        stage::watching(!self.open.is_empty());
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.end();
    }
}

/// `None` when the user no longer wants it.
fn keep_watch(judge: &Judge, wish: &Wish) -> Option<String> {
    let started = Instant::now();
    let mut judged: Option<(Vec<u8>, Instant)> = None;
    let mut failures = 0;
    while started.elapsed() < LONGEST {
        if wish.over.load(Ordering::SeqCst) {
            return None;
        }
        let glance = wish.screen.glance().unwrap_or_default();
        let is_due = judged.as_ref().is_none_or(|(before, when)| {
            is_due(started.elapsed(), when.elapsed(), changed(before, &glance))
        });
        if is_due {
            judged = Some((glance, Instant::now()));
            match is_true(judge, wish) {
                Ok(true) => {
                    return (!wish.over.load(Ordering::SeqCst)).then(|| wish.message());
                }
                Ok(false) => failures = 0,
                Err(error) => {
                    crate::log_info!("[Control] watching failed: {error:#}");
                    failures += 1;
                    if failures >= MOST_FAILURES {
                        break;
                    }
                }
            }
        }
        std::thread::sleep(GLANCE_EVERY);
    }
    Some(format!(
        "You can no longer watch whether this is true: {:?}. Tell the user.",
        wish.until
    ))
}

/// Look often at first and less later, which keeps a whole day affordable.
fn is_due(watching: Duration, since_last: Duration, has_changed: bool) -> bool {
    let gap = Duration::from_millis(match watching.as_secs() {
        0..=59 => 900,
        60..=119 => 1_500,
        120..=899 => 3_000,
        _ => 6_000,
    });
    since_last
        >= if has_changed {
            gap
        } else {
            gap * GAPS_WHEN_STILL
        }
}

fn is_true(judge: &Judge, wish: &Wish) -> Result<bool> {
    judge.is_true_of_screen(&wish.screen.picture()?, &wish.until, ANSWER_WITHIN)
}

impl Wish {
    fn message(&self) -> String {
        let then = if self.then.is_empty() {
            "Tell the user."
        } else {
            &self.then
        };
        format!(
            "What you watched for is there now: {:?}. As the user wished: {then}",
            self.until
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_still_screen_costs_little_and_a_long_watch_less() {
        let ms = Duration::from_millis;
        assert!(is_due(ms(5_000), ms(900), true));
        assert!(!is_due(ms(5_000), ms(900), false));
        assert!(is_due(ms(5_000), ms(7_200), false));
        assert!(!is_due(ms(3_600_000), ms(3_000), true));
    }

    #[test]
    fn a_wish_needs_something_to_wait_for() {
        let mut watch = Watch::new(Judge::new(String::new()));
        assert!(watch.order(&json!({ "then": "tell me" }), None).is_err());
        assert!(watch.open.is_empty());
    }

    #[test]
    fn stopping_ends_every_wish_without_a_message() {
        let mut watch = Watch::new(Judge::new(String::new()));
        let screen = Screen::in_use().unwrap();
        for until in ["a", "b"] {
            watch
                .order(&json!({ "until": until }), Some(screen))
                .unwrap();
        }
        let wishes = watch.open.clone();
        watch.order(&json!({ "stop": true }), None).unwrap();
        assert!(wishes.iter().all(|wish| wish.over.load(Ordering::SeqCst)));
        assert!(watch.open.is_empty() && watch.next().is_none());
    }
}
