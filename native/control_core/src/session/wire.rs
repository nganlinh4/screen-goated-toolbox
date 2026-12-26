//! The messages sent to the voice model. None of them shows it the screen: with
//! a picture it answered from the picture instead of asking (17 of 23 right on
//! an invented page, without one 21 of 23), and pictures pushed the talk out of
//! its memory.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};

use super::{memory, project, watch};
use crate::host::HostRuntime;
use crate::trace;
use crate::types::{HostCapabilities, Report};

const PROMPT: &str = include_str!("prompt.txt");
/// Silence that ends a sentence. Short (260 ms, matching OpenDive), because
/// direct streaming to BLOCKING Live reacts immediately after a natural pause.
const SENTENCE_ENDS_AFTER_MS: u32 = 260;
/// Prefix padding of 30 ms lost the first word in 2 of 4 trials. At 300 ms none were lost.
const KEPT_BEFORE_VOICE_MS: u32 = 300;
/// The oldest talk is dropped from this size on, down to the second one. A
/// smaller context keeps answers quick and long sessions cheap.
const CONTEXT_TOKENS: (&str, &str) = ("40000", "16000");

/// Default Gemini Live bidirectional WebSocket endpoint template.
pub fn live_ws_url(api_key: &str) -> String {
    format!(
        "wss://generativelanguage.googleapis.com/ws/google.ai.generativelanguage.v1beta.GenerativeService.BidiGenerateContent?key={api_key}"
    )
}

/// Build the Gemini 4 Live session setup frame with `MINIMAL` thinking,
/// 40,000/16,000 context window compression, and 5 `BLOCKING` tool declarations.
pub fn setup(runtime: &dyn HostRuntime, voice: &str, resume: Option<&str>) -> Value {
    let model = runtime.catalog().live_api_model.trim();
    let model_path = if model.starts_with("models/") {
        model.to_string()
    } else {
        format!("models/{model}")
    };
    let mut declarations = vec![
        project::act_tool(),
        keep_scrolling_tool(),
        watch::tool(),
        memory::tool(),
        json!({
            "name": "end_session",
            "description": "End this assistant session and hide its orb when the user directly asks to dismiss the assistant. Never use for stopping a task alone. Other applications stay open."
        }),
    ];
    for tool in &mut declarations {
        tool["behavior"] = "BLOCKING".into();
    }
    let tools = json!([{ "functionDeclarations": declarations }]);
    let resumption = resume.map_or_else(|| json!({}), |handle| json!({ "handle": handle }));
    let mut generation_config = json!({
        "responseModalities": ["AUDIO"],
        "thinkingConfig": { "thinkingLevel": "MINIMAL" },
    });
    if let Some(limit) = runtime.catalog().live_max_output_tokens {
        generation_config["maxOutputTokens"] = limit.into();
    }
    if !voice.trim().is_empty() {
        generation_config["speechConfig"] = json!({
            "voiceConfig": { "prebuiltVoiceConfig": { "voiceName": voice.trim() } }
        });
    }
    let system_text = build_system_instruction(
        runtime.capabilities(),
        &runtime.now_date_label(),
        &runtime.ui_language(),
    );
    json!({
        "setup": {
            "model": model_path,
            "generationConfig": generation_config,
            "systemInstruction": { "parts": [{ "text": system_text }] },
            "inputAudioTranscription": {},
            "outputAudioTranscription": {},
            "tools": tools,
            "sessionResumption": resumption,
            "contextWindowCompression": {
                "triggerTokens": CONTEXT_TOKENS.0,
                "slidingWindow": { "targetTokens": CONTEXT_TOKENS.1 }
            },
            "realtimeInputConfig": {
                "automaticActivityDetection": {
                    "silenceDurationMs": SENTENCE_ENDS_AFTER_MS,
                    "prefixPaddingMs": KEPT_BEFORE_VOICE_MS
                }
            }
        }
    })
}

fn build_system_instruction(
    caps: &HostCapabilities,
    date_label: &str,
    ui_language: &str,
) -> String {
    let prompt = if caps.platform.eq_ignore_ascii_case("android") {
        let capability_line = if caps.has_shell {
            "The Action Core can run shell programs on this device and also uses touch and accessibility controls."
        } else {
            "The Action Core uses touch, accessibility controls, apps, and device actions on this phone."
        };
        PROMPT
            .trim_end()
            .replace(
                "on the user's Windows screen.",
                "on the user's Android screen.",
            )
            .replace(
                "The Action Core writes and runs its own programs on this PC and also uses mouse and keyboard, so it can do whatever a program or a person can do here.",
                capability_line,
            )
    } else {
        PROMPT.trim_end().to_string()
    };
    let mut parts = vec![prompt];
    if !caps.platform.trim().is_empty() {
        parts.push(format!("Host platform: {}.", caps.platform.trim()));
    }
    if !caps.system_prompt_host_notes.trim().is_empty() {
        parts.push(caps.system_prompt_host_notes.trim().to_string());
    }
    parts.push(format!("Preferred UI language: {ui_language}."));
    parts.push(format!("This conversation began on {date_label}."));
    if !caps.user_folders.is_empty() {
        let known: Vec<String> = caps
            .user_folders
            .iter()
            .map(|(name, path)| format!("{name} is {path}"))
            .collect();
        parts.push(format!("The user's folders: {}.", known.join(", ")));
    }
    parts.join("\n")
}

/// Encode mono PCM16 LE microphone samples as a Gemini Live `realtimeInput` frame.
pub fn audio_pcm(samples: &[i16], sample_rate: u32) -> Value {
    let mut bytes = Vec::with_capacity(samples.len() * 2);
    for &sample in samples {
        bytes.extend_from_slice(&sample.to_le_bytes());
    }
    json!({
        "realtimeInput": {
            "audio": {
                "data": STANDARD.encode(bytes),
                "mimeType": format!("audio/pcm;rate={sample_rate}")
            }
        }
    })
}

pub fn audio_stream_end() -> Value {
    json!({ "realtimeInput": { "audioStreamEnd": true } })
}

pub fn context(text: &str) -> Value {
    turn(vec![json!({ "text": text })], false)
}

/// Something typed, or an event that wants an answer.
pub fn typed(text: &str) -> Value {
    turn(vec![json!({ "text": text })], true)
}

fn turn(parts: Vec<Value>, complete: bool) -> Value {
    json!({
        "clientContent": {
            "turns": [{ "role": "user", "parts": parts }],
            "turnComplete": complete
        }
    })
}

/// The answers to all calls that used the hands since the last message. Each
/// message makes the model go on, so answers sent one by one made it go on
/// twice, and its two trains of thought got into each other's way.
pub fn done(reports: Vec<Report>, task: &str) -> Value {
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
    trace::capture_json("tool_response", response.clone());
    response
}

/// How a piece of work ended, in a few words.
pub fn outcome(answer: &Value) -> String {
    let text = |field: &str| answer[field].as_str().unwrap_or_default().to_string();
    if answer["status"] == "needs_user" {
        return format!("Incomplete. Waiting for user input: {}", text("what"));
    }
    match text("problem") {
        problem if problem.is_empty() => {
            let notes = answer["notes"].as_array().into_iter().flatten();
            std::iter::once(text("status"))
                .chain(notes.filter_map(Value::as_str).map(str::to_string))
                .collect::<Vec<_>>()
                .join("; ")
        }
        problem => problem,
    }
}

/// Dedicated continuous hands-free scroll tool for sub-second pace/direction control.
fn keep_scrolling_tool() -> Value {
    json!({
        "name": "keep_scrolling",
        "description": "Start or adjust continuous smooth hands-free scrolling until the user \
            speaks, asks to stop, or takes over input. Call again immediately to change pace or \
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

pub fn queued() -> Value {
    json!({
        "status": "queued",
        "next": "This starts by itself when the running task is over. Say so in a few words and wait for its result."
    })
}

pub fn joined() -> Value {
    json!({
        "status": "running",
        "next": "The task goes on together with what the user added. Its result comes with the newer call."
    })
}

pub fn hands_are_taken() -> Value {
    json!({
        "status": "not_started",
        "next": "A task is still running, so no scrolling began. Call act to change that task, or tell the user that scrolling can begin once it is over."
    })
}

pub fn answer(call: &str, tool: &str, answer: &Value) -> Value {
    json!({ "toolResponse": { "functionResponses": [response(call, tool, answer)] } })
}

pub fn stopped_calls(pending: &[(String, String)]) -> Value {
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

pub fn answered(call: &str, tool: &str, problem: Option<&str>) -> Value {
    let response = match problem {
        Some(problem) => json!({ "status": "problem", "problem": problem }),
        None => json!({ "status": "done" }),
    };
    answer(call, tool, &response)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{ModelCatalog, Picture};

    struct TestRuntime {
        caps: HostCapabilities,
        catalog: ModelCatalog,
    }
    impl HostRuntime for TestRuntime {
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
    fn the_setup_declares_every_tool_and_resumes() {
        let rt = TestRuntime {
            caps: HostCapabilities {
                platform: "test-os".into(),
                system_prompt_host_notes: "Host note.".into(),
                user_folders: vec![("Docs".into(), "/docs".into())],
                ..HostCapabilities::default()
            },
            catalog: ModelCatalog {
                live_api_model: "gemini-live-test".into(),
                live_max_output_tokens: Some(65536),
                ..ModelCatalog::default()
            },
        };
        let frame = setup(&rt, "Aoede", Some("res-1"));
        let s = &frame["setup"];
        assert_eq!(s["model"], "models/gemini-live-test");
        assert_eq!(s["generationConfig"]["maxOutputTokens"], 65536);
        assert_eq!(
            s["generationConfig"]["thinkingConfig"]["thinkingLevel"],
            "MINIMAL"
        );
        assert_eq!(s["contextWindowCompression"]["triggerTokens"], "40000");
        assert_eq!(
            s["contextWindowCompression"]["slidingWindow"]["targetTokens"],
            "16000"
        );
        assert_eq!(s["sessionResumption"]["handle"], "res-1");
        let tools = s["tools"][0]["functionDeclarations"].as_array().unwrap();
        let names: Vec<&str> = tools.iter().filter_map(|t| t["name"].as_str()).collect();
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
        assert!(tools.iter().all(|t| t["behavior"] == "BLOCKING"));
        let sys = s["systemInstruction"]["parts"][0]["text"].as_str().unwrap();
        assert!(sys.contains("Host note.") && sys.contains("Docs is /docs"));
        assert!(sys.contains("Windows screen"));

        let android_rt = TestRuntime {
            caps: HostCapabilities {
                platform: "android".into(),
                has_shell: false,
                ..HostCapabilities::default()
            },
            catalog: ModelCatalog {
                live_api_model: "gemini-live-test".into(),
                ..ModelCatalog::default()
            },
        };
        let android_sys = setup(&android_rt, "Aoede", None)["setup"]["systemInstruction"]["parts"]
            [0]["text"]
            .as_str()
            .unwrap()
            .to_string();
        assert!(android_sys.contains("Android screen"));
        assert!(!android_sys.contains("Windows screen"));
        assert!(!android_sys.contains("on this PC"));
    }

    #[test]
    fn an_outcome_keeps_what_the_steps_noticed() {
        let done = json!({ "status": "done", "notes": ["step 1: \"Grid\" is off now"] });
        assert_eq!(outcome(&done), "done; step 1: \"Grid\" is off now");
        assert_eq!(outcome(&json!({ "status": "done" })), "done");
        let stuck = json!({ "status": "problem", "problem": "no window", "notes": ["step 1: x"] });
        assert_eq!(outcome(&stuck), "no window");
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
        let report = |id: &str| Report {
            call: id.to_string(),
            tool: "do".to_string(),
            answer: json!({ "status": "done" }),
            view: None,
            pictures: vec![Picture {
                label: "ignored".into(),
                jpeg: vec![9, 8],
            }],
            resolved_targets: Vec::new(),
            from_url: None,
            to_url: None,
            new_tab: false,
        };
        let msg = done(vec![report("1"), report("2")], "task");
        assert_eq!(
            msg["toolResponse"]["functionResponses"],
            json!([
                { "id": "1", "name": "do", "response": { "status": "done" } },
                { "id": "2", "name": "do", "response": { "status": "done", "task": "task" } }
            ])
        );
        let pcm = audio_pcm(&[0x0102, -1], 16_000);
        assert_eq!(
            pcm["realtimeInput"]["audio"]["mimeType"],
            "audio/pcm;rate=16000"
        );
        assert_eq!(
            pcm["realtimeInput"]["audio"]["data"],
            STANDARD.encode([0x02, 0x01, 0xFF, 0xFF])
        );
    }
}
