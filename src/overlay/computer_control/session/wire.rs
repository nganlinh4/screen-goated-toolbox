//! The messages sent to the voice model. None of them shows it the screen: with
//! a picture it answered from the picture instead of asking (17 of 23 right on
//! an invented page, without one 21 of 23), and pictures pushed the talk out of
//! its memory.

use serde_json::{Value, json};

use super::memory;
use super::watch;
use crate::api::gemini_live::setup::{LiveSetupBuilder, TranscriptionMode};
use crate::overlay::computer_control::hands::{Report, files};

pub(super) const MODEL: &str = crate::model_config::CONTROL_LIVE_API_MODEL;
const PROMPT: &str = include_str!("prompt.txt");
/// Silence that ends a sentence. Short (260 ms, matching OpenDive), because
/// direct streaming to BLOCKING Live reacts immediately after a natural pause.
const SENTENCE_ENDS_AFTER_MS: u32 = 260;
/// Prefix padding of 30 ms lost the first word in 2 of 4 trials. At 300 ms none were lost.
const KEPT_BEFORE_VOICE_MS: u32 = 300;
/// The oldest talk is dropped from this size on, down to the second one. A
/// smaller context keeps answers quick and long sessions cheap.
const CONTEXT_TOKENS: (&str, &str) = ("40000", "16000");

pub(super) fn setup(voice: &str, resume: Option<&str>) -> Value {
    let mut declarations = vec![
        super::project::act_tool(),
        keep_scrolling_tool(),
        watch::tool(),
        memory::tool(),
        json!({
            "name": "end_session",
            "description": "End this Computer Control session and hide its orb when the user directly asks to dismiss the assistant. Never use for stopping a task alone. Other applications stay open."
        }),
    ];
    for tool in &mut declarations {
        tool["behavior"] = "BLOCKING".into();
    }
    let tools = json!([{ "functionDeclarations": declarations }]);
    let resumption = resume.map_or_else(|| json!({}), |handle| json!({ "handle": handle }));
    LiveSetupBuilder::new(MODEL)
        .voice(voice)
        .transcription(TranscriptionMode::Both)
        .system_instruction(&format!(
            "{PROMPT}\nThis conversation began on {}. {}\n",
            clock(),
            folders()
        ))
        .setup_field("tools", tools)
        .setup_field("sessionResumption", resumption)
        .setup_field(
            "contextWindowCompression",
            json!({
                "triggerTokens": CONTEXT_TOKENS.0,
                "slidingWindow": { "targetTokens": CONTEXT_TOKENS.1 }
            }),
        )
        .setup_field(
            "realtimeInputConfig",
            json!({ "automaticActivityDetection": {
                "silenceDurationMs": SENTENCE_ENDS_AFTER_MS, "prefixPaddingMs": KEPT_BEFORE_VOICE_MS
            }}),
        )
        .build()
}

pub(super) fn context(text: &str) -> Value {
    turn(vec![json!({"text":text})], false)
}

/// Something typed, or an event that wants an answer.
pub(super) fn typed(text: &str) -> Value {
    turn(vec![json!({ "text": text })], true)
}

fn turn(parts: Vec<Value>, complete: bool) -> Value {
    json!({ "clientContent": {
        "turns": [{ "role": "user", "parts": parts }], "turnComplete": complete
    }})
}

/// The model cannot know the date by itself.
fn clock() -> impl std::fmt::Display {
    chrono::Local::now().format("%A, %B %-d, %Y, %H:%M")
}

/// Where things are kept is different on every computer.
fn folders() -> String {
    let known: Vec<String> = files::folders()
        .into_iter()
        .map(|(name, path)| format!("{name} is {}", path.display()))
        .collect();
    format!("The user's folders: {}.", known.join(", "))
}

/// The answers to all calls that used the hands since the last message. Each
/// message makes the model go on, so answers sent one by one made it go on
/// twice, and its two trains of thought got into each other's way.
pub(super) fn done(reports: Vec<Report>, task: &str) -> Value {
    let latest = reports.len().saturating_sub(1);
    let responses: Vec<Value> = reports
        .into_iter()
        .enumerate()
        .map(|(at, report)| {
            let mut answer = report.answer;
            if at == latest {
                answer["task"] = task.into();
            }
            response(&report.call, &report.tool, &answer)
        })
        .collect();
    json!({ "toolResponse": { "functionResponses": responses } })
}

fn response(call: &str, tool: &str, answer: &Value) -> Value {
    let response = json!({ "id": call, "name": tool, "response": answer });
    crate::overlay::computer_control::trace::capture_json("tool_response", response.clone());
    response
}

/// How a piece of work ended, in a few words.
pub(super) fn outcome(answer: &Value) -> String {
    let text = |field: &str| answer[field].as_str().unwrap_or_default().to_string();
    if answer["status"] == "needs_user" {
        return format!("Incomplete. Waiting for user input: {}", text("what"));
    }
    match text("problem") {
        problem if problem.is_empty() => {
            let notes = answer["notes"].as_array().into_iter().flatten();
            let told = std::iter::once(text("status"))
                .chain(notes.filter_map(Value::as_str).map(str::to_string));
            told.collect::<Vec<_>>().join("; ")
        }
        problem => problem,
    }
}

/// Dedicated continuous hands-free scroll tool for sub-second pace/direction control.
fn keep_scrolling_tool() -> Value {
    json!({
        "name": "keep_scrolling",
        "description": "Start or adjust continuous smooth hands-free scrolling until the user \
            speaks, asks to stop, or takes the mouse. Call again immediately to change pace or \
            direction. Use ONLY for continuous scrolling; for a single finite scroll, use act.",
        "parameters": {
            "type": "OBJECT",
            "required": ["direction"],
            "properties": {
                "direction": {
                    "type": "STRING",
                    "enum": ["up", "down", "left", "right"]
                },
                "amount": {
                    "type": "INTEGER",
                    "description": "Smooth speed from 1 (slowest) to 10 (fastest), default 3."
                },
                "job": {
                    "type": "STRING",
                    "description": "Two to four words describing the scroll in the user's language."
                }
            }
        }
    })
}

/// The answer to a goal that has to wait for the running task.
pub(super) fn queued() -> Value {
    json!({
        "status": "queued",
        "next": "This starts by itself when the running task is over. Say so in a few words and wait for its result."
    })
}

/// The answer to a call whose task goes on under a newer one.
pub(super) fn joined() -> Value {
    json!({
        "status": "running",
        "next": "The task goes on together with what the user added. Its result comes with the newer call."
    })
}

/// The answer to continuous scrolling while a task uses the hands.
pub(super) fn hands_are_taken() -> Value {
    json!({
        "status": "not_started",
        "next": "A task is still running, so no scrolling began. Call act to change that task, or tell the user that scrolling can begin once it is over."
    })
}

/// The answer to a blocking tool call. Scheduling is omitted for BLOCKING tools.
pub(super) fn answer(call: &str, tool: &str, answer: &Value) -> Value {
    json!({ "toolResponse": { "functionResponses": [response(call, tool, answer)] }})
}

/// Unblock any attached pending BLOCKING tool calls when work is stopped by the user.
pub(super) fn stopped_calls(pending: &[(String, String)]) -> Value {
    let responses: Vec<Value> = pending
        .iter()
        .map(|(id, name)| {
            json!({
                "id": id,
                "name": name,
                "response": { "status": "stopped", "because": "stopped by user" }
            })
        })
        .collect();
    json!({ "toolResponse": { "functionResponses": responses } })
}

/// The answer to a call that needed no hands.
pub(super) fn answered(call: &str, tool: &str, problem: Option<&str>) -> Value {
    let response = match problem {
        Some(problem) => json!({ "status": "problem", "problem": problem }),
        None => json!({ "status": "done" }),
    };
    answer(call, tool, &response)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::overlay::computer_control::hands::Picture;

    #[test]
    fn an_outcome_keeps_what_the_steps_noticed() {
        let done = json!({ "status": "done", "notes": ["step 1: \"Grid\" is off now"] });
        assert_eq!(outcome(&done), "done; step 1: \"Grid\" is off now");
        assert_eq!(outcome(&json!({ "status": "done" })), "done");
        let stuck = json!({ "status": "problem", "problem": "no window", "notes": ["step 1: x"] });
        assert_eq!(outcome(&stuck), "no window");
    }

    #[test]
    fn the_setup_declares_every_tool_and_resumes() {
        let setup = setup("Aoede", Some("abc"));
        let setup = &setup["setup"];
        assert_eq!(setup["model"], format!("models/{MODEL}"));
        assert_eq!(setup["sessionResumption"]["handle"], "abc");
        let tools = setup["tools"][0]["functionDeclarations"]
            .as_array()
            .unwrap();
        let names: Vec<&str> = tools
            .iter()
            .filter_map(|tool| tool["name"].as_str())
            .collect();
        assert_eq!(
            names,
            [
                "act",
                "keep_scrolling",
                "watch",
                "recall_history",
                "end_session"
            ]
        );
        assert!(tools.iter().all(|tool| tool["behavior"] == "BLOCKING"));
        assert!(setup["inputAudioTranscription"].is_object());
        assert!(setup["outputAudioTranscription"].is_object());
    }

    #[test]
    fn only_typed_words_complete_the_input_turn() {
        assert_eq!(context("note")["clientContent"]["turnComplete"], false);
        let typed = typed("input");
        assert_eq!(typed["clientContent"]["turnComplete"], true);
        let parts = &typed["clientContent"]["turns"][0]["parts"];
        assert_eq!(parts, &json!([{ "text": "input" }]));
    }

    #[test]
    fn reports_go_out_together_and_never_with_a_picture() {
        let report = |call: &str| Report {
            call: call.to_string(),
            tool: "do".to_string(),
            answer: json!({ "status": "done" }),
            view: Some(super::super::sample_view(0)),
            pictures: vec![Picture {
                label: "a part".to_string(),
                jpeg: vec![9, 8],
            }],
        };
        let message = done(vec![report("6"), report("7")], "The user asked: draw");
        assert_eq!(
            message["toolResponse"]["functionResponses"],
            json!([
                { "id": "6", "name": "do", "response": { "status": "done" } },
                { "id": "7", "name": "do", "response": {
                    "status": "done", "task": "The user asked: draw"
                }},
            ])
        );
    }
}
