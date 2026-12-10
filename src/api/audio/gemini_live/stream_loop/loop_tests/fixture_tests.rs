//! Replays parity-fixtures/gemini-live-session/dictation-reconnect.json on the
//! loop harness. Android replays the same cases in
//! `GeminiLiveDictationStreamTest`.

use super::*;
use crate::api::gemini_live::ready_session::LiveCloseInfo;
use serde_json::Value;

fn fixture() -> Value {
    // Source-relative, like the other shared fixtures this tree includes.
    serde_json::from_str(include_str!(
        "../../../../../../parity-fixtures/gemini-live-session/dictation-reconnect.json"
    ))
    .unwrap()
}

fn poll_script(events: &Value) -> VecDeque<anyhow::Result<LivePoll>> {
    let mut polls = VecDeque::new();
    for event in events.as_array().unwrap() {
        if let Some(count) = event["idle"].as_u64() {
            polls.extend(idle_polls(usize::try_from(count).unwrap()));
        } else if let Some(close) = event.get("close") {
            polls.push_back(Ok(LivePoll::PeerClosed(Some(LiveCloseInfo {
                code: u16::try_from(close["code"].as_u64().unwrap()).unwrap(),
                reason: close["reason"].as_str().unwrap().to_string(),
            }))));
        } else {
            polls.push_back(frame(|frame| {
                frame.input_transcript = event["final"].as_str().map(str::to_owned);
                frame.session_resumption =
                    event["resumption"]
                        .as_str()
                        .map(|handle| LiveSessionResumption {
                            handle: Some(handle.to_owned()),
                            resumable: event["resumable"].as_bool().unwrap_or(true),
                        });
                if event["goAway"].as_bool() == Some(true) {
                    frame.go_away = Some(LiveGoAway {
                        time_left: "1s".into(),
                    });
                }
            }));
        }
    }
    polls
}

/// One scripted open: a session, or the failure that open reports.
fn open(id: usize, wire: &Rc<RefCell<Wire>>, script: &Value) -> anyhow::Result<FakeSession> {
    if let Some(message) = script["openError"].as_str() {
        return Err(anyhow::anyhow!(message.to_owned()));
    }
    let mut session = FakeSession::new(id, wire);
    if !script["events"].is_null() {
        session.polls = poll_script(&script["events"]);
    }
    session.sends_before_failure = script["sendsBeforeFailure"]
        .as_u64()
        .map(|count| usize::try_from(count).unwrap());
    Ok(session)
}

fn run_case(case: &Value) -> Run {
    let model = match case["model"].as_str().unwrap() {
        "dedicated" => DEDICATED_MODEL,
        "general" => GEMINI_LIVE_API_MODEL_2_5,
        other => panic!("unknown model kind {other}"),
    };
    let mut scenario = Scenario::new(
        model,
        Duration::from_millis(case["runForMs"].as_u64().unwrap()),
    );
    let sessions = case["sessions"].as_array().unwrap().clone();
    let later = case.get("laterOpens").cloned().unwrap_or(Value::Null);
    let first = sessions[0].clone();
    scenario.first = Box::new(move |wire| open(0, wire, &first).expect("the first open succeeds"));
    scenario.reopen = Box::new(move |id, wire| open(id, wire, sessions.get(id).unwrap_or(&later)));
    scenario.run()
}

#[test]
fn dictation_reconnect_matches_the_shared_fixture() {
    let fixture = fixture();
    for case in fixture["cases"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let expect = &case["expect"];
        let run = run_case(case);
        let handles = run.wire.borrow().reopen_handles.clone();
        if let Some(expected) = expect["reopenHandles"].as_array() {
            let expected: Vec<Option<String>> = expected
                .iter()
                .map(|handle| handle.as_str().map(str::to_owned))
                .collect();
            assert_eq!(handles, expected, "{name}: reopen handles");
        }
        if let Some(min) = expect["minReopens"].as_u64() {
            let min = usize::try_from(min).unwrap();
            assert!(handles.len() >= min, "{name}: {} reopens", handles.len());
        }
        if let Some(committed) = expect["committed"].as_str() {
            assert_eq!(run.accumulated, committed, "{name}: committed text");
        }
        match (
            expect["failureKind"].as_str(),
            expect["failureMessage"].as_str(),
        ) {
            (None, None) => assert!(run.result.is_none(), "{name}: {:?}", run.result),
            (kind, message) => {
                let error = run.result.as_ref().expect(name);
                if let Some(kind) = kind {
                    assert_eq!(
                        crate::user_failure::failure_kind(error).code(),
                        kind,
                        "{name}"
                    );
                }
                if let Some(message) = message {
                    assert_eq!(error.to_string(), message, "{name}");
                }
            }
        }
        if expect["noAudioLost"].as_bool() == Some(true) {
            run.assert_no_audio_lost();
        }
        if let Some(min) = expect["minElapsedMs"].as_u64() {
            assert!(
                run.elapsed >= Duration::from_millis(min),
                "{name}: {:?}",
                run.elapsed
            );
        }
    }
}
