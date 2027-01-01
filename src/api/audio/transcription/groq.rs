use std::sync::{Arc, atomic::AtomicBool};
use std::time::Duration;

use crate::api::client::first_token::FirstTokenGuard;
use crate::api::client::{
    RequestTimeouts, UREQ_RESPONSE_AGENT, record_usage_simple, with_request_timeouts,
};

const UPLOAD_TIMEOUT: Duration = Duration::from_secs(120);

pub(super) fn upload_audio_to_whisper(
    api_key: &str,
    model: &str,
    wav_data: &[u8],
    language_hint: Option<&str>,
    timeouts: RequestTimeouts,
    cancelled: Arc<AtomicBool>,
) -> anyhow::Result<String> {
    let boundary = format!(
        "----SGTBoundary{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis()
    );

    let audio = super::compact::upload(wav_data);
    let mut body = Vec::with_capacity(audio.bytes.len() + 1024);
    add_field(&mut body, &boundary, "model", model.as_bytes());
    add_language_field(&mut body, &boundary, language_hint);
    body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{}\"\r\n\
             Content-Type: {}\r\n\r\n",
            audio.file_name, audio.media_type
        )
        .as_bytes(),
    );
    body.extend_from_slice(&audio.bytes);
    body.extend_from_slice(b"\r\n");
    body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());

    // Counts the silence after the upload and stops it when the user cancels.
    let _deadline = FirstTokenGuard::new(true, Some(timeouts), &Some(cancelled));
    let request = with_request_timeouts(
        UREQ_RESPONSE_AGENT.post("https://api.groq.com/openai/v1/audio/transcriptions"),
        Some(timeouts),
    );
    let response = request
        .config()
        .timeout_send_body(Some(UPLOAD_TIMEOUT))
        .build()
        .header("Authorization", &format!("Bearer {api_key}"))
        .header(
            "Content-Type",
            &format!("multipart/form-data; boundary={boundary}"),
        )
        .send(&body)
        .map_err(|error| {
            anyhow::anyhow!(crate::api::client::transport_error_message(
                "Groq transcription transport error",
                &error,
            ))
        })?;

    record_usage_simple(response.headers(), model);
    if !response.status().is_success() {
        let status = response.status().as_u16();
        let body = response.into_body().read_to_string().unwrap_or_default();
        return Err(crate::api::groq::http_error(status, &body));
    }

    let json: serde_json::Value = response
        .into_body()
        .read_json()
        .map_err(|error| anyhow::anyhow!("Failed to parse transcription: {error}"))?;
    json.get("text")
        .and_then(serde_json::Value::as_str)
        .map(|text| text.trim().to_owned()) // Whisper starts every transcript with a space.
        .ok_or_else(|| anyhow::anyhow!("No text in transcription response"))
}

fn add_field(body: &mut Vec<u8>, boundary: &str, name: &str, value: &[u8]) {
    body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
    body.extend_from_slice(
        format!("Content-Disposition: form-data; name=\"{name}\"\r\n\r\n").as_bytes(),
    );
    body.extend_from_slice(value);
    body.extend_from_slice(b"\r\n");
}

fn add_language_field(body: &mut Vec<u8>, boundary: &str, language_hint: Option<&str>) {
    if let Some(language) = crate::config::speech_languages::whisper_language_code(language_hint) {
        add_field(body, boundary, "language", language.as_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_language_is_optional_and_uses_wire_codes() {
        for hint in [None, Some("auto"), Some(""), Some("unsupported")] {
            let mut body = Vec::new();
            add_language_field(&mut body, "boundary", hint);
            assert!(body.is_empty());
        }
        for language in crate::config::speech_languages::WHISPER_LANGUAGES.iter() {
            let mut body = Vec::new();
            add_language_field(&mut body, "boundary", Some(&language.value));
            assert_eq!(
                String::from_utf8(body).unwrap(),
                format!(
                    "--boundary\r\nContent-Disposition: form-data; name=\"language\"\r\n\r\n{}\r\n",
                    language.value,
                )
            );
        }
    }
}
