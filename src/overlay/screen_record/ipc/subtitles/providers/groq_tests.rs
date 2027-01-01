use super::*;
use crate::overlay::screen_record::ipc::subtitles::providers::groq_request::GroqSegment;

const RATE: u32 = 100;
const TURBO: &str = "whisper-large-v3-turbo";

fn recording(seconds: usize) -> SubtitlePcm {
    SubtitlePcm {
        samples: vec![1_000; seconds * RATE as usize],
        sample_rate: RATE,
    }
}

fn answer(segments: &[(f64, f64, &str, f64, f64)]) -> GroqVerboseResponse {
    GroqVerboseResponse {
        segments: Some(
            segments
                .iter()
                .map(|&(start, end, text, sure, silent)| GroqSegment {
                    start,
                    end,
                    text: text.to_string(),
                    avg_logprob: Some(sure),
                    no_speech_prob: Some(silent),
                    compression_ratio: Some(1.0),
                })
                .collect(),
        ),
        words: None,
    }
}

type Subtitles = Result<Vec<CompactSubtitleSegment>, String>;

/// Runs a recording against `send`; returns the result and the (completed, total)
/// steps that were shown.
fn run(
    seconds: usize,
    cancelled: &Arc<AtomicBool>,
    send: impl FnMut(&str, &[i16]) -> Result<GroqVerboseResponse, GroqRequestError>,
) -> (Subtitles, Vec<(usize, usize)>) {
    let mut steps = Vec::new();
    let result = transcribe_in_parts(
        &recording(seconds),
        TURBO,
        cancelled,
        send,
        &mut |progress| {
            steps.push((progress.completed_steps, progress.total_steps));
            Ok(())
        },
    );
    (result, steps)
}

#[test]
fn an_hour_goes_out_in_as_few_requests_as_a_minute_allows() {
    let mut sent = Vec::new();
    let (result, steps) = run(3_600, &Default::default(), |_, samples| {
        sent.push(samples.len());
        Ok(answer(&[(1.0, 2.0, "Hello.", -0.1, 0.0)]))
    });
    assert_eq!(sent.len(), 9);
    assert_eq!(sent.iter().sum::<usize>(), 3_600 * RATE as usize);
    assert_eq!(steps.first(), Some(&(1, 9)));
    assert_eq!(steps.last(), Some(&(9, 9)));
    let starts: Vec<_> = result.unwrap().iter().map(|s| s.start_time).collect();
    let mut offset = 0.0;
    for (start, samples) in starts.iter().zip(&sent) {
        assert!((start - offset - 1.0).abs() < 1e-6);
        offset += *samples as f64 / f64::from(RATE);
    }
}

#[test]
fn a_part_that_is_too_large_is_halved_and_finished_parts_stay() {
    let mut sent = Vec::new();
    let (result, steps) = run(800, &Default::default(), |_, samples| {
        let seconds = samples.len() / RATE as usize;
        sent.push(seconds);
        if sent.len() > 1 && seconds > 210 {
            return Err(GroqRequestError::TooLarge("timed out".to_string()));
        }
        Ok(answer(&[(0.0, 1.0, "Hello.", -0.1, 0.0)]))
    });
    assert_eq!(result.unwrap().len(), 3);
    assert_eq!(steps, [(1, 2), (2, 3), (3, 3)]);
    assert_eq!(sent.len(), 4);
}

#[test]
fn audio_that_cannot_get_shorter_and_other_failures_end_the_job() {
    let mut requests = 0;
    let (result, _) = run(400, &Default::default(), |_, _| {
        requests += 1;
        Err(GroqRequestError::TooLarge("offline".to_string()))
    });
    assert_eq!(result.unwrap_err(), "offline");
    assert!(requests <= 6, "{requests}");
    let (result, steps) = run(400, &Default::default(), |_, _| {
        Err(GroqRequestError::Other("refused".to_string()))
    });
    assert_eq!(result.unwrap_err(), "refused");
    assert!(steps.is_empty());
}

#[test]
fn only_the_unsure_stretch_goes_to_the_quality_model() {
    let mut sent = Vec::new();
    let (result, _) = run(60, &Default::default(), |model, samples| {
        sent.push((model.to_string(), samples.len()));
        Ok(if sent.len() == 1 {
            answer(&[
                (0.0, 10.0, "Clear.", -0.1, 0.0),
                (10.0, 14.0, "Mumble.", -1.2, 0.1),
                (14.0, 20.0, "", -1.3, 0.9),
                (20.0, 30.0, "Clear again.", -0.1, 0.0),
            ])
        } else {
            answer(&[(0.5, 3.5, "Now understood.", -0.2, 0.0)])
        })
    });
    assert_eq!(
        sent,
        [
            (TURBO.to_string(), 6_000),
            ("whisper-large-v3".to_string(), 400)
        ]
    );
    let result = result.unwrap();
    let shown: Vec<_> = result
        .iter()
        .map(|segment| (segment.start_time, segment.text.as_str()))
        .collect();
    assert_eq!(
        shown,
        [
            (0.0, "Clear."),
            (10.5, "Now understood."),
            (20.0, "Clear again.")
        ]
    );
}

#[test]
fn a_cancelled_job_shows_nothing_more() {
    let cancelled = Arc::new(AtomicBool::new(false));
    let (result, steps) = run(800, &cancelled, |_, _| {
        cancelled.store(true, Ordering::SeqCst);
        Ok(answer(&[(0.0, 1.0, "Late.", -0.1, 0.0)]))
    });
    assert!(result.unwrap_err().contains("cancelled"));
    assert!(steps.is_empty());
}

/// Needs `GROQ_API_KEY` and `SGT_PUBLIC_SPEECH_WAV`, 16 kHz mono.
#[test]
#[ignore = "calls the live transcription service"]
fn a_long_recording_is_transcribed_in_parts() {
    let wav = std::fs::read(std::env::var("SGT_PUBLIC_SPEECH_WAV").unwrap()).unwrap();
    let pcm = SubtitlePcm {
        samples: crate::overlay::screen_record::ipc::wav_decode::decode_wav_mono_i16(&wav, "Test")
            .unwrap(),
        sample_rate: 16_000,
    };
    let cancel_token = Arc::new(AtomicBool::new(false));
    let groq = GroqRequest {
        api_key: &std::env::var("GROQ_API_KEY").unwrap(),
        language_hint: None,
        vocabulary: &[],
        cancel_token: &cancel_token,
    };
    let started = std::time::Instant::now();
    let segments = transcribe_in_parts(
        &pcm,
        TURBO,
        &cancel_token,
        |model, samples| groq.send(model, samples, pcm.sample_rate),
        &mut |progress| {
            println!(
                "{:6.2} s part {}/{}",
                started.elapsed().as_secs_f64(),
                progress.completed_steps,
                progress.total_steps
            );
            Ok(())
        },
    )
    .unwrap();
    let words: usize = segments
        .iter()
        .map(|segment| segment.text.split_whitespace().count())
        .sum();
    println!(
        "{} segments, {words} words in {:.2} s, last ends at {:.1} s",
        segments.len(),
        started.elapsed().as_secs_f64(),
        segments.last().unwrap().end_time
    );
}

#[test]
fn sentence_boundaries_keep_attached_punctuation_markers_gaps_and_timing() {
    let tokens = [
        (0.0, 0.2, " First"),
        (0.2, 0.3, " . <marker> "),
        (0.3, 0.5, " ( "),
        (0.5, 0.7, "next"),
        (0.7, 1.0, ")"),
        (1.5, 1.6, " tail\t  end "),
        (1.6, 1.7, "…"),
        (1.7, 2.0, " <marker> "),
        (2.7, 2.71, "last"),
    ];
    let words = tokens.map(|(start, end, word)| GroqWord {
        start,
        end,
        word: word.into(),
    });
    let blocks = build_sentence_blocks_from_words(&words);
    assert_eq!(blocks.len(), 4);
    for (block, (text, start, end)) in blocks.iter().zip([
        ("First.", 0.0, 0.3),
        ("(next)", 0.3, 1.0),
        ("tail end…", 1.5, 1.7),
        ("last", 2.7, 2.8),
    ]) {
        assert_eq!(block.text, text);
        assert_eq!(block.start_time, start);
        assert!((block.end_time - end).abs() < 1e-9);
    }
}
