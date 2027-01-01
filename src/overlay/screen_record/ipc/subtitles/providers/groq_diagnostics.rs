use super::groq_request::GroqSegment;

/// The stretch worth a second transcription: from the first to the last sentence
/// the model was unsure of although somebody speaks there.
pub(super) fn doubtful_span(segments: &[GroqSegment]) -> Option<(f64, f64)> {
    let mut doubtful = segments.iter().filter(|segment| is_doubtful(segment));
    let first = doubtful.next()?;
    let last = doubtful.next_back().unwrap_or(first);
    Some((first.start, last.end))
}

/// Whisper's own limits for a passage that should be decoded again.
fn is_doubtful(segment: &GroqSegment) -> bool {
    segment.no_speech_prob.unwrap_or(0.0) <= 0.6
        && (segment.avg_logprob.is_some_and(|value| value < -1.0)
            || segment.compression_ratio.is_some_and(|value| value > 2.4))
}

/// The API model a suspicious chunk is retried with once, as the catalog's
/// `quality_retry_model_id` for this Groq endpoint names it.
pub(super) fn quality_retry_model(model_name: &str) -> Option<String> {
    let retry_id = crate::model_config::generated_quality_retry_model_id("groq", model_name)?;
    crate::model_config::get_model_by_id_with_custom(retry_id, &[]).map(|model| model.full_name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turbo_chunks_retry_on_the_catalog_quality_model() {
        assert_eq!(
            quality_retry_model("whisper-large-v3-turbo").as_deref(),
            Some("whisper-large-v3")
        );
        assert_eq!(quality_retry_model("whisper-large-v3"), None);
    }

    #[test]
    fn a_silent_or_clear_passage_does_not_decide_for_the_others() {
        let segment = |start: f64, sure: f64, silent: f64, repeated: f64| GroqSegment {
            start,
            end: start + 5.0,
            text: String::new(),
            avg_logprob: Some(sure),
            no_speech_prob: Some(silent),
            compression_ratio: Some(repeated),
        };
        let clear = || segment(0.0, -0.2, 0.1, 1.2);
        let silent = || segment(5.0, -1.1, 0.9, 1.0);
        assert_eq!(doubtful_span(&[clear(), silent()]), None);
        let unsure = segment(10.0, -1.1, 0.2, 1.0);
        assert_eq!(
            doubtful_span(&[clear(), silent(), unsure, clear()]),
            Some((10.0, 15.0))
        );
        let repeated = segment(30.0, -0.2, 0.1, 2.5);
        let unsure = segment(10.0, -1.1, 0.2, 1.0);
        assert_eq!(
            doubtful_span(&[unsure, clear(), repeated]),
            Some((10.0, 35.0))
        );
    }
}
