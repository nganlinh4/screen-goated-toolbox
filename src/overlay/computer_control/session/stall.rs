//! Notices a reply that leaves undone what the user wants. The voice model now
//! and then promises, apologizes or explains where it has to call a tool.

use std::time::Duration;

use serde_json::json;

use crate::overlay::computer_control::judge::{Evidence, Judge};
use crate::overlay::computer_control::trace;

/// Pointing out a wrong result counts as much as a request. Asking whether the
/// user requested something missed every correction (`asked <= 0.05`).
const UNDONE: &str = "Do the user's words point to one concrete thing on the computer that has to \
    be done, corrected or undone, and is it still not done after this reply?";
/// Something was undone in 24 of 56 exchanges in three languages. Those that
/// [`PROMISED_ACT`] missed had 0.82 or more, those with nothing to do 0.61 or
/// less, but for questions that [`ASKS_USER`] tells apart.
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
const ANSWER_WITHIN: Duration = Duration::from_millis(1800);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Stall {
    None,
    CallAct,
    CallWatch,
}

/// How likely each of the four questions is answered with yes.
#[derive(Clone, Copy)]
struct Likely {
    undone: f64,
    asks_user: f64,
    promised_act: f64,
    promised_wait: f64,
}

/// What a reply without any tool call should have called.
pub(super) fn classify(judge: &Judge, said: &str, reply: &str, watching: bool) -> Stall {
    if said.trim().is_empty() || reply.trim().is_empty() {
        return Stall::None;
    }
    let exchange =
        format!("User's latest utterance: {said}\nAssistant reply (no tool called): {reply}");
    let questions = [UNDONE, ASKS_USER, PROMISED_ACT, PROMISED_WAIT];
    let evidence = Evidence::default().text(&exchange);
    let Ok([undone, asks_user, promised_act, promised_wait]) =
        judge.ask(evidence, questions, ANSWER_WITHIN)
    else {
        return Stall::None;
    };
    let stall = decide(
        Likely {
            undone,
            asks_user,
            promised_act,
            promised_wait,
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
            "verdict": format!("{stall:?}"),
        }),
    );
    stall
}

fn decide(likely: Likely, watching: bool) -> Stall {
    if likely.promised_wait >= PROMISED_FROM && !watching {
        return Stall::CallWatch;
    }
    let is_undone = likely.undone >= UNDONE_FROM && likely.asks_user < ASKS_USER_FROM;
    if is_undone || likely.promised_act >= PROMISED_FROM {
        return Stall::CallAct;
    }
    Stall::None
}

#[cfg(test)]
mod tests {
    use super::*;

    const TALK: Likely = Likely {
        undone: 0.1,
        asks_user: 0.1,
        promised_act: 0.05,
        promised_wait: 0.05,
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
        let criticism = Likely {
            undone: 0.61,
            ..TALK
        };
        assert_eq!(decide(criticism, false), Stall::None);
    }

    #[test]
    fn a_promise_is_a_stall_whatever_the_user_said() {
        let acts = Likely {
            promised_act: 0.95,
            ..TALK
        };
        assert_eq!(decide(acts, false), Stall::CallAct);
        let waits = Likely {
            promised_wait: 0.9,
            ..TALK
        };
        assert_eq!(decide(waits, false), Stall::CallWatch);
        assert_eq!(decide(waits, true), Stall::None);
    }
}
