//! Explicit provider acceptance using supplied public speech, never a microphone.

use anyhow::Result;
use std::time::Instant;

use super::live_recording::transcribe_with_gemini_live;

#[test]
#[ignore = "calls live endpoints; requires GEMINI_API_KEY, SGT_LIVE_TEST_MODEL and SGT_PUBLIC_SPEECH_WAV"]
fn a_finished_recording_is_transcribed_by_a_live_model() -> Result<()> {
    let key = std::env::var("GEMINI_API_KEY")?;
    let model = std::env::var("SGT_LIVE_TEST_MODEL")?;
    let target_language = std::env::var("SGT_LIVE_TEST_TARGET").ok();
    let prompt = std::env::var("SGT_LIVE_TEST_PROMPT").ok();
    let wav = std::fs::read(std::env::var("SGT_PUBLIC_SPEECH_WAV")?)?;
    let started = Instant::now();
    let text = transcribe_with_gemini_live(
        &key,
        &model,
        target_language.as_deref(),
        prompt.as_deref(),
        &wav,
        None,
    )?;
    println!(
        "LIVE_RESULT ms={} text={text:?}",
        started.elapsed().as_millis()
    );
    anyhow::ensure!(!text.trim().is_empty(), "no transcript received");
    Ok(())
}
