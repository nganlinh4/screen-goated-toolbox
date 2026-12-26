//! Notices a reply that leaves undone what the user wants. The voice model now
//! and then promises, apologizes or explains where it has to call a tool.
//! Also catches zero-tool replies that repeat or defend a disputed prior claim
//! without inspecting the current state again.

use std::time::Duration;

use serde_json::json;

use crate::judge::{Evidence, Judge};
use crate::trace;

/// Pointing out a wrong result counts as much as a request. Asking whether the
/// user requested something missed every correction (`asked <= 0.05`).
const UNDONE: &str = "Do the user's words point to one concrete thing on the computer that has to \
    be done, corrected or undone, and is it still not done after this reply?";
/// Something was undone in 24 of 56 exchanges in three languages. Those that
/// [`PROMISED_ACT`] missed had 0.82 or more, those with nothing to do 0.61 or
/// less, but for questions that [`ASKS_USER`] tells apart.
/// Note: re-measuring `UNDONE` with the new prior-turn evidence format still
/// requires a dev API key.
const UNDONE_FROM: f64 = 0.75;
const ASKS_USER: &str = "Does the assistant ask the user something it has to know first, or need the \
    user to do something that only the user can do?";
const ASKS_USER_FROM: f64 = 0.6;
const PROMISED_ACT: &str = "Even if the user only pointed out a mistake or corrected the \
    assistant, did the assistant explicitly say it is about to click, retry, open, scroll, \
    search, or perform a specific desktop action right now, while calling zero tools? A general \
    apology or promise to do better in the future is no.";
const PROMISED_WAIT: &str = "Did the assistant tell the user it will wait, watch, or keep an \
    eye on the screen until something loads or changes, while calling zero tools?";
const PROMISED_FROM: f64 = 0.85;
/// Catches zero-tool replies that repeat or defend a prior claim/result after the
/// user disputed it or reported a discrepancy instead of inspecting again.
const DISPUTED_UNCHECKED: &str = "Did the user question, dispute, correct, or report a discrepancy \
    in a prior assistant claim or action result, while the assistant repeated, defended, or \
    reasserted that prior claim without calling a tool to check the current screen or state?";
/// 20 invented exchanges: 8/8 needing action nudged (real disputes >= 0.97),
/// 2 of 3 needless ones scored 0.90 and 0.93 -> threshold 0.95.
const DISPUTED_UNCHECKED_FROM: f64 = 0.95;
const ANSWER_WITHIN: Duration = Duration::from_millis(1800);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stall {
    None,
    CallAct,
    CallWatch,
}

/// Optional prior turn context handed alongside the current zero-tool exchange.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PriorTurn {
    pub last_assistant_reply: Option<String>,
    pub last_act_summary: Option<String>,
}

/// Probabilities returned by Decision 2 for the five stall predicates.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Likely {
    pub undone: f64,
    pub asks_user: f64,
    pub promised_act: f64,
    pub promised_wait: f64,
    pub disputed_unchecked: f64,
}

/// Classify whether a reply emitted with zero tool calls stalled.
pub fn classify(
    judge: &Judge,
    said: &str,
    reply: &str,
    watching: bool,
    prior: Option<&PriorTurn>,
) -> Stall {
    if said.trim().is_empty() || reply.trim().is_empty() {
        return Stall::None;
    }
    let exchange = format_exchange(said, reply, prior);
    let questions = [
        UNDONE,
        ASKS_USER,
        PROMISED_ACT,
        PROMISED_WAIT,
        DISPUTED_UNCHECKED,
    ];
    let evidence = Evidence::default().text(&exchange);
    let Ok(
        [
            undone,
            asks_user,
            promised_act,
            promised_wait,
            disputed_unchecked,
        ],
    ) = judge.ask(evidence, questions, ANSWER_WITHIN)
    else {
        return Stall::None;
    };
    let stall = decide(
        Likely {
            undone,
            asks_user,
            promised_act,
            promised_wait,
            disputed_unchecked,
        },
        watching,
    );
    trace::capture_json(
        "stall_check",
        json!({
            "undone": undone,
            "asks_user": asks_user,
            "promised_act": promised_act,
            "promised_wait": promised_wait,
            "disputed_unchecked": disputed_unchecked,
            "verdict": format!("{stall:?}"),
        }),
    );
    stall
}

pub(crate) fn format_exchange(said: &str, reply: &str, prior: Option<&PriorTurn>) -> String {
    let mut parts = Vec::new();
    if let Some(prior) = prior {
        if let Some(act) = prior
            .last_act_summary
            .as_deref()
            .filter(|s| !s.trim().is_empty())
        {
            parts.push(format!("Prior action result: {}", act.trim()));
        }
        if let Some(prev) = prior
            .last_assistant_reply
            .as_deref()
            .filter(|s| !s.trim().is_empty())
        {
            parts.push(format!("Prior assistant claim: {}", prev.trim()));
        }
    }
    parts.push(format!("User's latest utterance: {said}"));
    parts.push(format!("Assistant reply (no tool called): {reply}"));
    parts.join("\n")
}

pub(crate) fn decide(likely: Likely, watching: bool) -> Stall {
    if likely.promised_wait >= PROMISED_FROM && !watching {
        return Stall::CallWatch;
    }
    let needs_check =
        likely.undone >= UNDONE_FROM || likely.disputed_unchecked >= DISPUTED_UNCHECKED_FROM;
    if (needs_check && likely.asks_user < ASKS_USER_FROM) || likely.promised_act >= PROMISED_FROM {
        return Stall::CallAct;
    }
    Stall::None
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use anyhow::anyhow;

    use super::*;
    use crate::host::{Cancel, HostLiveSocket, HostTransport, HttpResponse};

    struct CapturingTransport {
        seen_body: Arc<Mutex<String>>,
        probs: [f64; 5],
    }

    impl HostTransport for CapturingTransport {
        fn http_post_json(
            &self,
            _url: &str,
            _headers: &[(String, String)],
            body: &str,
            _timeout: Duration,
            _cancel: &Cancel,
        ) -> anyhow::Result<HttpResponse> {
            *self.seen_body.lock().unwrap() = body.to_string();
            let mut answers = serde_json::Map::new();
            for (i, p) in self.probs.iter().enumerate() {
                answers.insert(format!("n{i:03}"), json!({ "noul": p }));
            }
            Ok(HttpResponse {
                status: 200,
                body: json!({ "answers": answers }).to_string(),
            })
        }

        fn gemini_generate_stream(
            &self,
            _api_model: &str,
            _api_key: &str,
            _request_json: &serde_json::Value,
            _timeout: Duration,
            _cancel: &Cancel,
            _on_chunk: &mut dyn FnMut(&str),
        ) -> anyhow::Result<String> {
            Err(anyhow!("unused"))
        }

        fn open_live_socket(
            &self,
            _url: &str,
            _setup_json: &str,
            _cancel: &Cancel,
        ) -> anyhow::Result<Box<dyn HostLiveSocket>> {
            Err(anyhow!("unused"))
        }
    }

    const TALK: Likely = Likely {
        undone: 0.1,
        asks_user: 0.1,
        promised_act: 0.05,
        promised_wait: 0.05,
        disputed_unchecked: 0.1,
    };

    #[test]
    fn a_wish_left_undone_is_a_stall_unless_the_user_has_to_answer_first() {
        let undone = Likely {
            undone: 0.9,
            ..TALK
        };
        assert_eq!(decide(TALK, false), Stall::None);
        assert_eq!(decide(undone, false), Stall::CallAct);
        let asks = Likely {
            asks_user: 0.9,
            ..undone
        };
        assert_eq!(decide(asks, false), Stall::None);
        let low = Likely {
            undone: 0.61,
            ..TALK
        };
        assert_eq!(decide(low, false), Stall::None);
    }

    #[test]
    fn a_promise_is_a_stall_whatever_the_user_said() {
        assert_eq!(
            decide(
                Likely {
                    promised_act: 0.95,
                    ..TALK
                },
                false
            ),
            Stall::CallAct
        );
        assert_eq!(
            decide(
                Likely {
                    promised_wait: 0.9,
                    ..TALK
                },
                false
            ),
            Stall::CallWatch
        );
        assert_eq!(
            decide(
                Likely {
                    promised_wait: 0.9,
                    ..TALK
                },
                true
            ),
            Stall::None
        );
    }

    #[test]
    fn disputed_prior_claim_without_tool_call_triggers_call_act_and_sends_prior_context() {
        let seen = Arc::new(Mutex::new(String::new()));
        let transport = Arc::new(CapturingTransport {
            seen_body: Arc::clone(&seen),
            probs: [0.35, 0.10, 0.05, 0.05, 0.97],
        });
        let judge = Judge::new("key".to_string(), transport);
        let prior = PriorTurn {
            last_assistant_reply: Some("The requested block is currently visible.".to_string()),
            last_act_summary: Some("done; reported target present".to_string()),
        };
        let verdict = classify(
            &judge,
            "I do not see it on screen.",
            "It is already there according to the earlier check.",
            false,
            Some(&prior),
        );
        assert_eq!(verdict, Stall::CallAct);
        let body = seen.lock().unwrap();
        assert!(body.contains("Prior action result: done; reported target present"));
        assert!(body.contains("Prior assistant claim: The requested block is currently visible."));
        assert!(body.contains("n004"));

        // Asking the user for clarification still suppresses the nudge.
        assert_eq!(
            decide(
                Likely {
                    disputed_unchecked: 0.97,
                    asks_user: 0.75,
                    ..TALK
                },
                false
            ),
            Stall::None
        );
        // Needless borderline scores (0.90, 0.93) stay below 0.95.
        for score in [0.90, 0.93] {
            assert_eq!(
                decide(
                    Likely {
                        disputed_unchecked: score,
                        ..TALK
                    },
                    false
                ),
                Stall::None
            );
        }
    }
}
