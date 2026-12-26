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

use crate::eyes_shared::changed;
use crate::host::{HostEyes, HostRuntime, HostStage};
use crate::judge::Judge;
use crate::trace;
use crate::types::Screen;

const GLANCE_EVERY: Duration = Duration::from_millis(250);
const ANSWER_WITHIN: Duration = Duration::from_secs(8);
/// A change too small for a glance is still found after this many gaps.
const GAPS_WHEN_STILL: u32 = 8;
const LONGEST: Duration = Duration::from_secs(12 * 60 * 60);
const MOST_FAILURES: u32 = 10;
const MOST_AT_ONCE: usize = 4;

/// Tool declared to the voice front-end.
pub(crate) fn tool() -> Value {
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

pub(crate) struct Watch {
    judge: Judge,
    eyes: Arc<dyn HostEyes>,
    stage: Arc<dyn HostStage>,
    runtime: Arc<dyn HostRuntime>,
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
    pub(crate) fn new(
        judge: Judge,
        eyes: Arc<dyn HostEyes>,
        stage: Arc<dyn HostStage>,
        runtime: Arc<dyn HostRuntime>,
    ) -> Self {
        let (news, arrived) = channel();
        Self {
            judge,
            eyes,
            stage,
            runtime,
            news,
            arrived,
            open: Vec::new(),
        }
    }

    /// Carry out a call and return its answer.
    pub(crate) fn order(&mut self, args: &Value, screen: Option<Screen>) -> Result<Value, String> {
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
            None => self.eyes.active_screen().map_err(|e| format!("{e:#}"))?,
        };
        let wish = Arc::new(Wish {
            until,
            then: text("then"),
            screen,
            over: AtomicBool::new(false),
        });
        self.open.push(Arc::clone(&wish));
        let judge = self.judge.clone();
        let eyes = Arc::clone(&self.eyes);
        let runtime = Arc::clone(&self.runtime);
        let news = self.news.clone();
        trace::spawn(move || {
            if let Some(found) = keep_watch(&judge, &eyes, &runtime, &wish) {
                let _ = news.send(found);
            }
            wish.over.store(true, Ordering::SeqCst);
        });
        self.stage.set_watching(true);
        Ok(json!({ "status": "watching", "next": "Tell the user so in a few words." }))
    }

    pub(crate) fn end(&mut self) {
        for wish in self.open.drain(..) {
            wish.over.store(true, Ordering::SeqCst);
        }
        self.stage.set_watching(false);
    }

    pub(crate) fn is_watching(&self) -> bool {
        !self.open.is_empty()
    }

    pub(crate) fn next(&mut self) -> Option<String> {
        let news = self.arrived.try_recv().ok()?;
        self.tidy();
        Some(news)
    }

    fn tidy(&mut self) {
        self.open.retain(|wish| !wish.over.load(Ordering::SeqCst));
        self.stage.set_watching(!self.open.is_empty());
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.end();
    }
}

/// `None` when the user no longer wants it.
fn keep_watch(
    judge: &Judge,
    eyes: &Arc<dyn HostEyes>,
    runtime: &Arc<dyn HostRuntime>,
    wish: &Wish,
) -> Option<String> {
    let started = Instant::now();
    let mut judged: Option<(Vec<u8>, Instant)> = None;
    let mut failures = 0;
    while started.elapsed() < LONGEST {
        if wish.over.load(Ordering::SeqCst) {
            return None;
        }
        let glance = eyes.glance(wish.screen).unwrap_or_default();
        let due = judged.as_ref().is_none_or(|(before, when)| {
            is_due(started.elapsed(), when.elapsed(), changed(before, &glance))
        });
        if due {
            judged = Some((glance, Instant::now()));
            match is_true(judge, eyes.as_ref(), wish) {
                Ok(true) => return (!wish.over.load(Ordering::SeqCst)).then(|| wish.message()),
                Ok(false) => failures = 0,
                Err(error) => {
                    runtime.log(&format!("[Control] watching failed: {error:#}"));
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

pub(crate) fn is_due(watching: Duration, since_last: Duration, has_changed: bool) -> bool {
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

fn is_true(judge: &Judge, eyes: &dyn HostEyes, wish: &Wish) -> Result<bool> {
    judge.is_true_of_screen(
        &eyes.picture(wish.screen, None)?,
        &wish.until,
        ANSWER_WITHIN,
    )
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
    use anyhow::anyhow;

    use super::*;
    use crate::host::{Cancel, HostLiveSocket, HostTransport, HttpResponse};
    use crate::types::{
        Area, Control, HostCapabilities, ModelCatalog, PageText, View, WindowSummary,
    };

    struct StubTransport;
    impl HostTransport for StubTransport {
        fn http_post_json(
            &self,
            _: &str,
            _: &[(String, String)],
            _: &str,
            _: Duration,
            _: &Cancel,
        ) -> Result<HttpResponse> {
            Err(anyhow!("offline"))
        }
        fn gemini_generate_stream(
            &self,
            _: &str,
            _: &str,
            _: &Value,
            _: Duration,
            _: &Cancel,
            _: &mut dyn FnMut(&str),
        ) -> Result<String> {
            Err(anyhow!("offline"))
        }
        fn open_live_socket(
            &self,
            _: &str,
            _: &str,
            _: &Cancel,
        ) -> Result<Box<dyn HostLiveSocket>> {
            Err(anyhow!("offline"))
        }
    }

    struct StubEyes;
    impl HostEyes for StubEyes {
        fn active_screen(&self) -> Result<Screen> {
            Ok(Screen {
                area: Area {
                    left: 0,
                    top: 0,
                    width: 100,
                    height: 100,
                },
                number: 1,
                count: 1,
            })
        }
        fn look(&self, _: Screen, _: Option<(i32, i32)>) -> Result<View> {
            Err(anyhow!("unused"))
        }
        fn glance(&self, _: Screen) -> Result<Vec<u8>> {
            Ok(Vec::new())
        }
        fn picture(&self, _: Screen, _: Option<(i32, i32)>) -> Result<Vec<u8>> {
            Ok(vec![1])
        }
        fn close_up(&self, _: Screen, _: (i32, i32)) -> Result<(Area, Vec<u8>)> {
            Err(anyhow!("unused"))
        }
        fn crop_picture(&self, _: Screen, _: [f64; 4]) -> Result<Vec<u8>> {
            Err(anyhow!("unused"))
        }
        fn page_text(&self, _: &Cancel) -> Option<PageText> {
            None
        }
        fn front_window(&self) -> Option<WindowSummary> {
            None
        }
        fn open_windows(&self) -> Vec<WindowSummary> {
            Vec::new()
        }
        fn controls(&self, _: Screen) -> Vec<Control> {
            Vec::new()
        }
        fn front_url(&self) -> Option<String> {
            None
        }
        fn cursor_pos(&self) -> Option<(i32, i32)> {
            None
        }
        fn media_summary(&self) -> Option<String> {
            None
        }
    }

    struct StubStage;
    impl HostStage for StubStage {
        fn draw(&self, _: &Value) -> Result<Value> {
            Ok(json!({ "status": "done" }))
        }
        fn clear(&self, _: &[String]) -> Result<()> {
            Ok(())
        }
        fn active_summary(&self) -> Option<String> {
            None
        }
    }

    struct StubRuntime {
        caps: HostCapabilities,
        catalog: ModelCatalog,
    }
    impl HostRuntime for StubRuntime {
        fn capabilities(&self) -> &HostCapabilities {
            &self.caps
        }
        fn catalog(&self) -> &ModelCatalog {
            &self.catalog
        }
        fn api_key(&self, _: &str) -> Option<String> {
            None
        }
        fn ui_language(&self) -> String {
            "en".to_string()
        }
        fn log(&self, _: &str) {}
    }

    fn test_watch() -> Watch {
        let judge = Judge::new(String::new(), Arc::new(StubTransport));
        Watch::new(
            judge,
            Arc::new(StubEyes),
            Arc::new(StubStage),
            Arc::new(StubRuntime {
                caps: HostCapabilities::default(),
                catalog: ModelCatalog::default(),
            }),
        )
    }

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
        let mut watch = test_watch();
        assert!(watch.order(&json!({ "then": "tell me" }), None).is_err());
        assert!(watch.open.is_empty());
    }

    #[test]
    fn stopping_ends_every_wish_without_a_message() {
        let mut watch = test_watch();
        let screen = StubEyes.active_screen().unwrap();
        for until in ["a", "b"] {
            watch
                .order(&json!({ "until": until }), Some(screen))
                .unwrap();
        }
        let wishes = watch.open.clone();
        watch.order(&json!({ "stop": true }), None).unwrap();
        assert!(wishes.iter().all(|w| w.over.load(Ordering::SeqCst)));
        assert!(watch.open.is_empty() && watch.next().is_none());
    }
}
