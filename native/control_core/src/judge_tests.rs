use super::*;
use crate::host::{HostLiveSocket, HttpResponse};

struct MockTransport {
    reply: HttpResponse,
}

impl HostTransport for MockTransport {
    fn http_post_json(
        &self,
        _url: &str,
        _headers: &[(String, String)],
        _body: &str,
        _timeout: Duration,
        _cancel: &Cancel,
    ) -> Result<HttpResponse> {
        Ok(self.reply.clone())
    }

    fn gemini_generate_stream(
        &self,
        _api_model: &str,
        _api_key: &str,
        _request_json: &Value,
        _timeout: Duration,
        _cancel: &Cancel,
        _on_chunk: &mut dyn FnMut(&str),
    ) -> Result<String> {
        Err(anyhow!("unused"))
    }

    fn open_live_socket(
        &self,
        _url: &str,
        _setup_json: &str,
        _cancel: &Cancel,
    ) -> Result<Box<dyn HostLiveSocket>> {
        Err(anyhow!("unused"))
    }
}

fn mock_judge(reply: HttpResponse) -> Judge {
    Judge::new("test-key".to_string(), Arc::new(MockTransport { reply }))
}

#[test]
fn encode_wav_writes_valid_pcm16_riff_header_and_samples() {
    let wav = encode_wav(&[0, 1000, -1000], 16_000, 1);
    assert_eq!(&wav[0..4], b"RIFF");
    assert_eq!(&wav[8..12], b"WAVE");
    assert_eq!(&wav[12..16], b"fmt ");
    assert_eq!(u32::from_le_bytes(wav[4..8].try_into().unwrap()), 36 + 6);
    assert_eq!(u32::from_le_bytes(wav[24..28].try_into().unwrap()), 16_000);
    assert_eq!(u32::from_le_bytes(wav[40..44].try_into().unwrap()), 6);
    assert_eq!(i16::from_le_bytes(wav[46..48].try_into().unwrap()), 1000);
    assert_eq!(i16::from_le_bytes(wav[48..50].try_into().unwrap()), -1000);
}

#[test]
fn malformed_answers_are_errors() {
    assert_eq!(probability(&json!(0.25)).unwrap(), 0.25);
    assert!(probability(&json!(7)).is_err());
    assert!(probability(&Value::Null).is_err());
    assert!(chosen(&json!({ "choice": "n009", "confidence": 0.9 }), 3).is_err());
    assert!(chosen(&json!({ "error": "quota" }), 3).is_err());
}

#[test]
fn a_choice_can_be_none_of_them() {
    let answer = |choice: &str| chosen(&json!({ "choice": choice, "confidence": 0.9 }), 3);
    assert_eq!(answer("n002").unwrap(), Some((2, 0.9)));
    assert_eq!(answer(NONE_KEY).unwrap(), None);
}

#[test]
fn options_keep_their_order_and_none_comes_last() {
    let mut keys: Vec<String> = (0..200).map(option_id).collect();
    keys.push(NONE_KEY.to_string());
    assert!(keys.is_sorted());
}

#[test]
fn evidence_keeps_its_order() {
    let evidence = Evidence::default()
        .text("before")
        .picture(&[1, 2, 3])
        .sound(&[0; 8], 16_000);
    let kinds: Vec<&str> = evidence
        .parts()
        .iter()
        .map(|part| part["type"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["text", "image", "audio"]);
    assert_eq!(evidence.parts()[1]["data"], "AQID");
}

#[test]
fn nothing_is_sent_without_a_key() {
    let judge = Judge::new(
        String::new(),
        Arc::new(MockTransport {
            reply: HttpResponse {
                status: 200,
                body: "{}".to_string(),
            },
        }),
    );
    assert!(
        judge
            .ask(Evidence::default(), ["?"], Duration::from_secs(1))
            .is_err()
    );
}

#[test]
fn batch_builds_and_decodes_noul_choice_and_score() {
    let levels = vec!["low".to_string(), "mid".to_string(), "high".to_string()];
    let batch = Batch::default()
        .noul("ok", "Is it ok?")
        .choice("pick", "Which?", &["a", "b"], "none")
        .score("pos", "Where?", &levels);
    assert_eq!(batch.questions()["ok"]["type"], "noul");
    assert_eq!(batch.questions()["pick"]["criteria"]["n001"], "b");
    assert_eq!(batch.questions()["pick"]["criteria"][NONE_KEY], "none");
    assert_eq!(batch.questions()["pos"]["criteria"][2], "high");

    let answers = Answers::from_value(json!({
        "ok": { "noul": 0.88 },
        "pick": { "choice": "n001", "confidence": 0.94 },
        "pos": { "score": 1.45, "confidence": 0.91 }
    }));
    assert_eq!(answers.noul("ok").unwrap(), 0.88);
    assert_eq!(answers.choice("pick", 2).unwrap(), Some((1, 0.94)));
    assert_eq!(answers.score("pos").unwrap(), (1.45, 0.91));
}

#[test]
fn batch_round_trips_through_transport_and_surfaces_http_errors() {
    let judge = mock_judge(HttpResponse {
        status: 200,
        body: json!({
            "answers": {
                "ok": { "noul": 0.88 },
                "pick": { "choice": "n001", "confidence": 0.94 }
            },
            "usage": { "total_input_tokens": 120 }
        })
        .to_string(),
    });
    let batch =
        Batch::default()
            .noul("ok", "Is it ok?")
            .choice("pick", "Which?", &["a", "b"], "none");
    let answers = judge
        .decide(
            Evidence::default().text("state"),
            batch,
            Duration::from_secs(2),
        )
        .unwrap();
    assert_eq!(answers.noul("ok").unwrap(), 0.88);
    assert_eq!(answers.choice("pick", 2).unwrap(), Some((1, 0.94)));

    let failing = mock_judge(HttpResponse {
        status: 503,
        body: "overloaded".to_string(),
    });
    assert!(
        failing
            .ask(Evidence::default(), ["?"], Duration::from_secs(1))
            .unwrap_err()
            .to_string()
            .contains("HTTP 503")
    );
}
