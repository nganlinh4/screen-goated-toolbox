// Google Translate TTS handler.

use std::io::Read;
use std::sync::Arc;

use super::super::manager::TtsManager;
use super::super::types::{AudioEvent, GOOGLE_TRANSLATE_PROVIDER, TtsFailure};
use super::open_weights::{fail_request, send_pcm_samples};
use crate::api::client::UREQ_AGENT;
use crate::user_failure::{FailureKind, ProviderError};
use isolang::Language;
/// The translate_tts endpoint rejects `q` values longer than about 200 characters.
const GOOGLE_TTS_MAX_CHARS: usize = 200;

/// Google Translate TTS integrated with the existing audio pipeline.
/// Splits text under the endpoint limit, then downloads, decodes and streams
/// each piece in order through the AudioEvent channel.
pub(super) fn handle_google_tts(
    manager: Arc<TtsManager>,
    request: super::super::types::QueuedRequest,
    tx: std::sync::mpsc::Sender<AudioEvent>,
) {
    let text = request.req.text.clone();
    let tts_speed = google_tts_speed(&request.req, || {
        crate::APP
            .lock()
            .map(|app| app.config.tts_speed.clone())
            .unwrap_or_default()
    });

    // Detect language for Google TTS TL parameter, unless a batched caller
    // already supplied a stable language hint.
    let detected_code = request
        .req
        .profile
        .as_ref()
        .and_then(|profile| profile.language_code_override.clone())
        .unwrap_or_else(|| {
            crate::lang_detect::detect_language(&text).unwrap_or_else(|| "eng".to_string())
        });
    let tl = Language::from_639_3(&detected_code)
        .and_then(|l| l.to_639_1())
        .unwrap_or("en");
    for piece in split_google_tts_text(&text, GOOGLE_TTS_MAX_CHARS) {
        if request.is_cancelled(&manager) {
            break;
        }
        let mp3_data = match fetch_google_tts_mp3(&piece, tl, tts_speed) {
            Ok(data) => data,
            Err(error) => {
                fail_request(&tx, TtsFailure::new(GOOGLE_TRANSLATE_PROVIDER, error));
                return;
            }
        };
        let (samples, source_sample_rate) =
            match super::audio_utils::decode_mp3_to_pcm(mp3_data, false, || {
                request.is_cancelled(&manager)
            }) {
                Ok(Some(audio)) => audio,
                // Interrupted mid-decode.
                Ok(None) => break,
                Err(error) => {
                    let failure = TtsFailure::new(GOOGLE_TRANSLATE_PROVIDER, error)
                        .with_kind(FailureKind::BadResponse);
                    fail_request(&tx, failure);
                    return;
                }
            };
        if !send_pcm_samples(&manager, &request, &tx, samples, source_sample_rate) {
            break;
        }
    }
    let _ = tx.send(AudioEvent::End);
}

/// The endpoint's `ttsspeed` value. A request profile (TTS Playground,
/// narration) owns its speed; other non-realtime requests follow the global
/// TTS setting; realtime speech always asks for `1` because its speed belongs
/// to the player. Only Slow changes the value; Fast is not offered for this
/// provider and falls back to normal speed. Shared cases:
/// parity-fixtures/tts-runtime/google-speed.json.
fn google_tts_speed(
    req: &super::super::types::TtsRequest,
    app_speed: impl FnOnce() -> String,
) -> &'static str {
    let slow = match req.profile.as_ref() {
        Some(profile) => profile.google_speed == "Slow",
        None if req.is_realtime => false,
        None => app_speed().trim() == "Slow",
    };
    if slow { "0.75" } else { "1" }
}

fn fetch_google_tts_mp3(text: &str, tl: &str, tts_speed: &str) -> anyhow::Result<Vec<u8>> {
    let url = format!(
        "https://translate.google.com/translate_tts?ie=UTF-8&q={}&tl={}&ttsspeed={}&client=tw-ob",
        urlencoding::encode(text),
        tl,
        tts_speed
    );
    let resp = UREQ_AGENT.get(&url).call().map_err(|error| match error {
        ureq::Error::StatusCode(status) => http_failure(status),
        error => anyhow::Error::new(error).context("Google Translate TTS request failed"),
    })?;
    let status = resp.status().as_u16();
    if status != 200 {
        return Err(http_failure(status));
    }
    let mut mp3_data = Vec::new();
    resp.into_body()
        .into_reader()
        .read_to_end(&mut mp3_data)
        .map_err(|error| {
            anyhow::Error::new(error).context("Google Translate TTS response read failed")
        })?;
    Ok(mp3_data)
}

/// The endpoint answers refusals with a bare status, so the status is the cause.
fn http_failure(status: u16) -> anyhow::Error {
    let report = ProviderError {
        provider: Some(GOOGLE_TRANSLATE_PROVIDER),
        http_status: Some(status),
        message: "speech request refused".to_string(),
        ..ProviderError::default()
    };
    let summary = report.to_string();
    report.into_error(summary)
}

/// Splits text into pieces of at most `max_chars` characters, preferring
/// sentence ends, then whitespace, and hard-splitting only unbroken runs.
fn split_google_tts_text(text: &str, max_chars: usize) -> Vec<String> {
    let max_chars = max_chars.max(1);
    let mut pieces = Vec::new();
    let mut rest = text.trim();
    while !rest.is_empty() {
        if rest.chars().count() <= max_chars {
            pieces.push(rest.to_string());
            break;
        }
        let window_end = rest
            .char_indices()
            .nth(max_chars)
            .map_or(rest.len(), |(index, _)| index);
        let window = &rest[..window_end];
        let sentence_end = window
            .char_indices()
            .filter(|(_, ch)| matches!(ch, '.' | '!' | '?' | '。' | '！' | '？' | '\n'))
            .map(|(index, ch)| index + ch.len_utf8())
            .next_back();
        let split_at = sentence_end
            .or_else(|| {
                window
                    .char_indices()
                    .filter(|(index, ch)| ch.is_whitespace() && *index > 0)
                    .map(|(index, _)| index)
                    .next_back()
            })
            .unwrap_or(window_end);
        let piece = rest[..split_at].trim();
        if !piece.is_empty() {
            pieces.push(piece.to_string());
        }
        rest = rest[split_at..].trim_start();
    }
    pieces
}

#[cfg(test)]
mod tests {
    use super::{GOOGLE_TTS_MAX_CHARS, google_tts_speed, http_failure, split_google_tts_text};
    use crate::api::tts::types::{TtsRequest, TtsRequestProfile};
    use crate::user_failure::{FailureKind, failure_kind};

    fn request(is_realtime: bool, profile_speed: Option<&str>) -> TtsRequest {
        TtsRequest {
            _id: 1,
            text: "hello".to_string(),
            hwnd: 0,
            is_realtime,
            profile: profile_speed.map(|speed| TtsRequestProfile {
                method: crate::config::TtsMethod::GoogleTranslate,
                gemini_model: String::new(),
                gemini_voice: String::new(),
                gemini_speed: String::new(),
                gemini_instruction: String::new(),
                gemini_language_conditions: Vec::new(),
                #[cfg(feature = "recorder-worker")]
                gemini_parallel_requests: 1,
                google_speed: speed.to_string(),
                #[cfg(feature = "recorder-worker")]
                edge_voice: String::new(),
                edge_settings: Default::default(),
                language_code_override: None,
            }),
        }
    }

    /// A profile owns its speed, other requests follow the global setting, and
    /// realtime speech is never slowed by the endpoint. Android replays the
    /// cases without a profile in `GoogleTranslateTtsRequestTest`.
    #[test]
    fn speed_matches_the_shared_fixture() {
        // Source-relative: the recorder worker crate compiles this file too.
        let fixture: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../parity-fixtures/tts-runtime/google-speed.json"
        ))
        .unwrap();
        for case in fixture["cases"].as_array().unwrap() {
            let request = request(
                case["realtime"].as_bool().unwrap(),
                case["profileSpeed"].as_str(),
            );
            let global = case["globalSpeed"].as_str().unwrap().to_string();
            assert_eq!(
                google_tts_speed(&request, || global),
                case["expect"].as_str().unwrap(),
                "{}",
                case["name"]
            );
        }
    }

    /// Android replays the same cases in `GoogleTtsTextSplitterParityTest`.
    #[test]
    fn split_matches_the_shared_fixture() {
        // Source-relative: the recorder worker crate compiles this file too.
        let fixture: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../parity-fixtures/tts-runtime/google-split.json"
        ))
        .unwrap();
        let max_chars = usize::try_from(fixture["maxChars"].as_u64().unwrap()).unwrap();
        assert_eq!(max_chars, GOOGLE_TTS_MAX_CHARS);
        for case in fixture["cases"].as_array().unwrap() {
            let text: String = case["parts"]
                .as_array()
                .unwrap()
                .iter()
                .map(|part| {
                    let count = usize::try_from(part[1].as_u64().unwrap()).unwrap();
                    part[0].as_str().unwrap().repeat(count)
                })
                .collect();
            let expected: Vec<&str> = case["expect"]
                .as_array()
                .unwrap()
                .iter()
                .map(|piece| piece.as_str().unwrap())
                .collect();
            assert_eq!(
                split_google_tts_text(&text, max_chars),
                expected,
                "{}",
                case["name"]
            );
        }
    }

    #[test]
    fn refused_requests_classify_by_their_status() {
        assert_eq!(failure_kind(&http_failure(429)), FailureKind::RateLimited);
        assert_eq!(
            failure_kind(&http_failure(503)),
            FailureKind::ProviderOutage
        );
        assert_eq!(
            http_failure(429).to_string(),
            "Google Translate HTTP 429: speech request refused"
        );
    }

    #[test]
    fn short_text_is_one_request() {
        assert_eq!(
            split_google_tts_text("  Hello world.  ", 200),
            ["Hello world."]
        );
        assert!(split_google_tts_text("   ", 200).is_empty());
    }

    #[test]
    fn long_paragraph_splits_at_sentences_under_the_limit() {
        let sentence = "This sentence is about forty characters. ";
        let text = sentence.repeat(12);
        let pieces = split_google_tts_text(&text, 200);
        assert!(pieces.len() > 1);
        for piece in &pieces {
            assert!(piece.chars().count() <= 200, "{piece}");
            assert!(piece.ends_with('.'), "{piece}");
        }
        assert_eq!(pieces.join(" "), text.trim());
    }

    #[test]
    fn falls_back_to_word_then_hard_boundaries() {
        let words = "word ".repeat(80);
        for piece in split_google_tts_text(&words, 200) {
            assert!(piece.chars().count() <= 200);
            assert!(!piece.starts_with(' ') && !piece.ends_with(' '));
            assert!(piece.split(' ').all(|word| word == "word"));
        }
        let unbroken = "가".repeat(450);
        let pieces = split_google_tts_text(&unbroken, 200);
        assert_eq!(
            pieces.iter().map(|p| p.chars().count()).collect::<Vec<_>>(),
            [200, 200, 50]
        );
    }
}
