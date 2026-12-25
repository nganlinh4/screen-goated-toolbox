//! The messages sent to the model.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};

use super::memory;
use super::watch;
use crate::api::gemini_live::setup::{LiveSetupBuilder, MediaResolution, TranscriptionMode};
use crate::overlay::computer_control::eyes::View;
use crate::overlay::computer_control::hands::{Report, files};

pub(super) const MODEL: &str = crate::model_config::CONTROL_LIVE_API_MODEL;
const PROMPT: &str = include_str!("prompt.txt");
/// Silence that ends a sentence. Short (260 ms, matching OpenDive), because
/// direct streaming to BLOCKING Live reacts immediately after a natural pause.
const SENTENCE_ENDS_AFTER_MS: u32 = 260;
/// Prefix padding of 30 ms lost the first word in 2 of 4 trials. At 300 ms none were lost.
const KEPT_BEFORE_VOICE_MS: u32 = 300;
/// Old pictures are dropped from this size on, down to the second one. A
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
        .media_resolution(MediaResolution::Medium)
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

/// The screen as the user starts to speak. It does not ask for an answer.
pub(super) fn screen_now(view: &View) -> Value {
    crate::overlay::computer_control::trace::capture_frame(
        "screen_now",
        &view.jpeg,
        Some(&view.notes),
    );
    turn(picture_parts(view), false)
}

/// Context only. A video frame must never start a new user turn.
pub(super) fn video(jpeg: &[u8]) -> Value {
    crate::overlay::computer_control::trace::capture_frame("video_frame", jpeg, None);
    json!({"realtimeInput": {"video": {"mimeType": "image/jpeg", "data": STANDARD.encode(jpeg)}}})
}

pub(super) fn context(text: &str) -> Value {
    turn(vec![json!({"text":text})], false)
}

/// A typed command, with the screen it was typed at.
pub(super) fn typed(text: &str, view: Option<&View>) -> Value {
    if let Some(view) = view {
        crate::overlay::computer_control::trace::capture_frame(
            "typed",
            &view.jpeg,
            Some(&view.notes),
        );
    }
    let mut parts = view.map(picture_parts).unwrap_or_default();
    parts.push(json!({ "text": text }));
    turn(parts, true)
}

fn turn(parts: Vec<Value>, complete: bool) -> Value {
    json!({ "clientContent": {
        "turns": [{ "role": "user", "parts": parts }], "turnComplete": complete
    }})
}

fn picture_parts(view: &View) -> Vec<Value> {
    vec![
        json!({ "text": format!("[{}. The screen now. {}]", clock(), view.notes.trim_end()) }),
        inline_picture(view),
    ]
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

fn inline_jpeg(jpeg: &[u8]) -> Value {
    json!({ "inlineData": { "mimeType": "image/jpeg", "data": STANDARD.encode(jpeg) } })
}

fn inline_picture(view: &View) -> Value {
    inline_jpeg(&view.jpeg)
}

/// The answers to all calls that used the hands since the last message. Each
/// message makes the model go on, so answers sent one by one made it go on
/// twice, and its two trains of thought got into each other's way. The picture
/// travels inside: sent beside, the model answered from the previous one.
pub(super) fn done(reports: Vec<Report>, task: &str) -> Value {
    let latest = reports.len().saturating_sub(1);
    let responses: Vec<Value> = reports
        .into_iter()
        .enumerate()
        .map(|(at, report)| {
            let mut answer = report.answer;
            let mut response = json!({ "id": report.call, "name": report.tool });
            if at == latest {
                answer["task"] = task.into();
                let mut parts: Vec<Value> = report
                    .extra_frames
                    .iter()
                    .map(|jpeg| {
                        crate::overlay::computer_control::trace::capture_frame(
                            "motion_frame",
                            jpeg,
                            None,
                        );
                        inline_jpeg(jpeg)
                    })
                    .collect();
                if let Some(view) = &report.view {
                    crate::overlay::computer_control::trace::capture_frame(
                        "tool_view",
                        &view.jpeg,
                        Some(&view.notes),
                    );
                    answer["screen"] = view.notes.as_str().into();
                    parts.push(inline_picture(view));
                }
                if !parts.is_empty() {
                    response["parts"] = Value::from(parts);
                }
            }
            crate::overlay::computer_control::trace::capture_json(
                "tool_response",
                json!({ "id": report.call, "name": report.tool, "response": answer }),
            );
            response["response"] = answer;
            response
        })
        .collect();
    json!({ "toolResponse": { "functionResponses": responses } })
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
pub(super) fn answer(call: &str, tool: &str, response: &Value) -> Value {
    answer_with_frames(call, tool, response, &[])
}

/// Blocking tool answer carrying optional recalled historical JPEG frames.
pub(super) fn answer_with_frames(
    call: &str,
    tool: &str,
    response: &Value,
    frames: &[Vec<u8>],
) -> Value {
    crate::overlay::computer_control::trace::capture_json(
        "tool_response",
        json!({ "id": call, "name": tool, "response": response }),
    );
    let mut entry = json!({ "id": call, "name": tool, "response": response });
    if !frames.is_empty() {
        let parts: Vec<Value> = frames.iter().map(|jpeg| inline_jpeg(jpeg)).collect();
        entry["parts"] = Value::from(parts);
    }
    json!({ "toolResponse": { "functionResponses": [entry] }})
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
    use super::super::sample_view;
    use super::*;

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
        assert_eq!(
            screen_now(&sample_view(0))["clientContent"]["turnComplete"],
            false
        );
        let typed = typed("input", Some(&sample_view(0)));
        assert_eq!(typed["clientContent"]["turnComplete"], true);
        let parts = typed["clientContent"]["turns"][0]["parts"]
            .as_array()
            .unwrap();
        assert_eq!(parts.len(), 3);
        assert_eq!(parts[2]["text"], "input");
    }

    #[test]
    fn a_picture_travels_inside_its_answer() {
        let report = |call: &str, extra: Vec<Vec<u8>>| Report {
            call: call.to_string(),
            tool: "do".to_string(),
            answer: json!({ "status": "done" }),
            view: Some(sample_view(0)),
            extra_frames: extra,
        };
        let message = done(
            vec![report("6", Vec::new()), report("7", vec![vec![9, 8]])],
            "The user asked: draw",
        );
        let earlier = &message["toolResponse"]["functionResponses"][0];
        assert_eq!((&earlier["id"], earlier.get("parts")), (&json!("6"), None));
        let response = &message["toolResponse"]["functionResponses"][1];
        assert_eq!(
            (&response["id"], &response["name"]),
            (&json!("7"), &json!("do"))
        );
        assert!(response.get("scheduling").is_none());
        let parts = response["parts"].as_array().unwrap();
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0]["inlineData"]["mimeType"], "image/jpeg");
        assert_eq!(parts[1]["inlineData"]["mimeType"], "image/jpeg");
        assert_eq!(response["response"]["task"], "The user asked: draw");
        assert!(
            response["response"]["screen"]
                .as_str()
                .unwrap()
                .contains("Paint")
        );
    }
}
