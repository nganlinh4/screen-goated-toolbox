//! What someone in the room means, judged from the sound itself, and (when idle)
//! which immediate desktop action and exact live target to execute directly via
//! Gemini Decision 2 in the same single forward pass.

use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;

use super::errand::Errand;
use super::reflex::{self, DirectAction};
use super::stall::{self, PriorTurn, Stall};
use crate::diary;
use crate::ear::RATE;
use crate::host::{HostEyes, HostRuntime};
use crate::judge::{Batch, Evidence, Judge};
use crate::types::View;

const FOR_US: &str = "Could the speaker be addressing this device's voice assistant? Exclude \
    unrelated speech, recorded audio and noise.";
const STOP: &str = "Does the speaker want to interrupt, suspend or redirect the assistant's \
    own ongoing work? A request to change the state of another target is a separate task.";
const REACTION: &str = "Is this solely a reaction that leaves nothing to do, change or answer?";
const FINISHED: &str = "Has the speaker finished what they want to say? Say no only if the last \
    sentence breaks off, so that something must still follow, or if they are clearly searching \
    for words.";
const FINISHED_FROM: f64 = 0.5;
const NOT_FOR_US_BELOW: f64 = 0.25;
const STOP_FROM: f64 = 0.5;
const REACTION_FROM: f64 = 0.5;
const ANSWER_WITHIN: Duration = Duration::from_millis(2_800);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Meaning {
    NotForUs,
    /// A reaction requiring no action or reply.
    Reaction,
    Stop,
    Request,
    /// The judge gave no answer, so nobody may be ignored.
    Unknown,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Judged {
    pub meaning: Meaning,
    /// The sentence breaks off: more is likely to follow.
    pub breaks_off: bool,
    /// High-confidence direct action chosen in the same Decision 2 pass.
    pub direct: Option<DirectAction>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TypedJudged {
    pub meaning: Meaning,
    pub direct: Option<DirectAction>,
}

pub(crate) struct Meanings {
    judge: Judge,
    eyes: Arc<dyn HostEyes>,
    runtime: Arc<dyn HostRuntime>,
    judged: Errand<Judged>,
    typed: Errand<TypedJudged>,
    stalled: Errand<Stall>,
}

impl Meanings {
    pub(crate) fn new(
        judge: Judge,
        eyes: Arc<dyn HostEyes>,
        runtime: Arc<dyn HostRuntime>,
    ) -> Self {
        Self {
            judge,
            eyes,
            runtime,
            judged: Errand::new(),
            typed: Errand::new(),
            stalled: Errand::new(),
        }
    }

    pub(crate) fn ask(&mut self, sound: Vec<i16>, situation: String, view: Option<View>) {
        let judge = self.judge.clone();
        let runtime = Arc::clone(&self.runtime);
        self.judged.start(move || {
            judged(&judge, &sound, &situation, view.as_ref()).unwrap_or_else(|error| {
                runtime.log(&format!("[Control] could not judge speech: {error:#}"));
                Judged {
                    meaning: Meaning::Unknown,
                    breaks_off: false,
                    direct: None,
                }
            })
        });
    }

    pub(crate) fn forget(&mut self) {
        self.judged.forget();
    }

    pub(crate) fn next(&mut self) -> Option<Judged> {
        self.judged.next()
    }

    pub(crate) fn ask_typed(&mut self, task: String, words: String) {
        let judge = self.judge.clone();
        self.typed.start(move || {
            let context =
                format!("The assistant is working on: {task}\nThe user now writes: {words}");
            let meaning = match judge.ask(Evidence::default().text(&context), [STOP], ANSWER_WITHIN)
            {
                Ok([stop]) if stop >= STOP_FROM => Meaning::Stop,
                Ok(_) => Meaning::Request,
                Err(_) => Meaning::Unknown,
            };
            TypedJudged {
                meaning,
                direct: None,
            }
        });
    }

    pub(crate) fn ask_typed_route(&mut self, words: String) {
        let judge = self.judge.clone();
        let eyes = Arc::clone(&self.eyes);
        self.typed.start(move || {
            let view = eyes
                .active_screen()
                .and_then(|screen| eyes.look(screen, eyes.cursor_pos()))
                .ok();
            let Some(view) = view else {
                return TypedJudged {
                    meaning: Meaning::Request,
                    direct: None,
                };
            };
            let evidence = reflex::evidence(&words, &view.snapshot);
            let batch = reflex::add_questions(Batch::default(), &view.snapshot);
            let direct = judge
                .decide(evidence, batch, ANSWER_WITHIN)
                .ok()
                .and_then(|answers| reflex::resolve(&answers, &view.snapshot));
            TypedJudged {
                meaning: Meaning::Request,
                direct,
            }
        });
    }

    pub(crate) fn pending_text(&self) -> bool {
        self.typed.is_pending()
    }

    pub(crate) fn take_typed(&mut self) -> Option<TypedJudged> {
        self.typed.next()
    }

    pub(crate) fn forget_typed(&mut self) {
        self.typed.forget();
    }

    pub(crate) fn ask_stalled(
        &mut self,
        said: String,
        reply: String,
        watching: bool,
        prior: Option<PriorTurn>,
    ) {
        let judge = self.judge.clone();
        self.stalled
            .start(move || stall::classify(&judge, &said, &reply, watching, prior.as_ref()));
    }

    pub(crate) fn take_stalled(&mut self) -> Option<Stall> {
        self.stalled.next()
    }

    pub(crate) fn forget_stalled(&mut self) {
        self.stalled.forget();
    }
}

fn judged(judge: &Judge, sound: &[i16], situation: &str, view: Option<&View>) -> Result<Judged> {
    if let Some(view) = view {
        let evidence = Evidence::default()
            .text(situation)
            .low_picture(&view.jpeg)
            .sound(sound, RATE);
        let batch = reflex::add_questions(
            Batch::default()
                .noul("for_us", FOR_US)
                .noul("stop", STOP)
                .noul("reaction", REACTION)
                .noul("finished", FINISHED),
            &view.snapshot,
        );
        let answers = judge.decide(evidence, batch, ANSWER_WITHIN)?;
        let likely = [
            answers.noul("for_us")?,
            answers.noul("stop")?,
            answers.noul("reaction")?,
        ];
        let finished = answers.noul("finished")?;
        let meaning = decide(likely);
        let breaks_off = meaning == Meaning::Request && finished < FINISHED_FROM;
        let direct = if meaning == Meaning::Request && !breaks_off {
            reflex::resolve(&answers, &view.snapshot)
        } else {
            None
        };
        diary::note("meant", || {
            format!(
                "{meaning:?} {likely:.2?} finished {finished:.2} direct {:?}",
                direct.as_ref().map(DirectAction::kind)
            )
        });
        return Ok(Judged {
            meaning,
            breaks_off,
            direct,
        });
    }
    let evidence = Evidence::default().text(situation).sound(sound, RATE);
    let [for_us, stop, reaction, finished] =
        judge.ask(evidence, [FOR_US, STOP, REACTION, FINISHED], ANSWER_WITHIN)?;
    let likely = [for_us, stop, reaction];
    let meaning = decide(likely);
    diary::note("meant", || {
        format!("{meaning:?} {likely:.2?} finished {finished:.2}")
    });
    Ok(Judged {
        meaning,
        breaks_off: meaning == Meaning::Request && finished < FINISHED_FROM,
        direct: None,
    })
}

pub(crate) fn decide([for_us, stop, reaction]: [f64; 3]) -> Meaning {
    if stop >= STOP_FROM {
        Meaning::Stop
    } else if for_us < NOT_FOR_US_BELOW {
        Meaning::NotForUs
    } else if reaction >= REACTION_FROM {
        Meaning::Reaction
    } else {
        Meaning::Request
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::{HostLiveSocket, HttpResponse};
    use crate::types::{HostCapabilities, ModelCatalog, Screen};

    struct StubTransport;
    impl crate::host::HostTransport for StubTransport {
        fn http_post_json(
            &self,
            _: &str,
            _: &[(String, String)],
            _: &str,
            _: Duration,
            _: &crate::Cancel,
        ) -> Result<HttpResponse> {
            Err(anyhow::anyhow!("unused"))
        }
        fn gemini_generate_stream(
            &self,
            _: &str,
            _: &str,
            _: &serde_json::Value,
            _: Duration,
            _: &crate::Cancel,
            _: &mut dyn FnMut(&str),
        ) -> Result<String> {
            Err(anyhow::anyhow!("unused"))
        }
        fn open_live_socket(
            &self,
            _: &str,
            _: &str,
            _: &crate::Cancel,
        ) -> Result<Box<dyn HostLiveSocket>> {
            Err(anyhow::anyhow!("unused"))
        }
    }

    struct StubEyes;
    impl HostEyes for StubEyes {
        fn active_screen(&self) -> Result<Screen> {
            Err(anyhow::anyhow!("unused"))
        }
        fn look(&self, _: Screen, _: Option<(i32, i32)>) -> Result<View> {
            Err(anyhow::anyhow!("unused"))
        }
        fn glance(&self, _: Screen) -> Result<Vec<u8>> {
            Err(anyhow::anyhow!("unused"))
        }
        fn picture(&self, _: Screen, _: Option<(i32, i32)>) -> Result<Vec<u8>> {
            Err(anyhow::anyhow!("unused"))
        }
        fn close_up(&self, _: Screen, _: (i32, i32)) -> Result<(crate::types::Area, Vec<u8>)> {
            Err(anyhow::anyhow!("unused"))
        }
        fn crop_picture(&self, _: Screen, _: [f64; 4]) -> Result<Vec<u8>> {
            Err(anyhow::anyhow!("unused"))
        }
        fn page_text(&self, _: &crate::host::Cancel) -> Option<crate::types::PageText> {
            None
        }
        fn front_window(&self) -> Option<crate::types::WindowSummary> {
            None
        }
        fn open_windows(&self) -> Vec<crate::types::WindowSummary> {
            Vec::new()
        }
        fn controls(&self, _: Screen) -> Vec<crate::types::Control> {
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

    #[test]
    fn a_possible_stop_always_wins() {
        assert_eq!(decide([0.05, 0.6, 0.9]), Meaning::Stop);
        assert_eq!(decide([0.95, 0.98, 0.0]), Meaning::Stop);
    }

    #[test]
    fn talk_in_the_room_reactions_and_requests_are_told_apart() {
        assert_eq!(decide([0.04, 0.15, 0.1]), Meaning::NotForUs);
        assert_eq!(decide([0.86, 0.01, 0.96]), Meaning::Reaction);
        assert_eq!(decide([0.95, 0.08, 0.02]), Meaning::Request);
    }

    #[test]
    fn without_an_answer_nobody_is_ignored() {
        let mut meanings = Meanings::new(
            Judge::new(String::new(), Arc::new(StubTransport)),
            Arc::new(StubEyes),
            Arc::new(StubRuntime {
                caps: HostCapabilities::default(),
                catalog: ModelCatalog::default(),
            }),
        );
        meanings.ask(vec![0; 160], String::new(), None);
        let judged = loop {
            if let Some(judged) = meanings.next() {
                break judged;
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        assert_eq!(judged.meaning, Meaning::Unknown);
        assert!(!judged.breaks_off, "nobody is kept waiting");
        assert_eq!(judged.direct, None);
    }
}
