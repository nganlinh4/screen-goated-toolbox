use super::*;
use serde::Deserialize;

#[test]
fn capture_keeps_partial_frames_in_order_until_cancelled() {
    let mut pending = Vec::new();
    let mut consumed = Vec::<i16>::new();
    let samples = (0..FRAME_SAMPLES * 8 + 319)
        .map(|s| s as i16)
        .collect::<Vec<_>>();
    for part in samples.chunks(915) {
        pending.extend_from_slice(part);
        consume_frames(&mut pending, |frame| {
            assert_eq!(frame.len(), FRAME_SAMPLES);
            consumed.extend_from_slice(frame);
            true
        });
        assert!(pending.len() < FRAME_SAMPLES);
    }
    assert_eq!(consumed, samples[..FRAME_SAMPLES * 8]);
    assert_eq!(pending, samples[FRAME_SAMPLES * 8..]);
    pending.extend_from_slice(&samples);
    let mut visits = 0;
    consume_frames(&mut pending, |_| {
        visits += 1;
        visits < 2
    });
    assert_eq!(visits, 2);
    assert!(pending.is_empty());
}

#[derive(Deserialize)]
struct Doc {
    cases: Vec<Case>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Case {
    name: String,
    frames: Vec<Block>,
    #[serde(default)]
    tail_amplitude: i16,
    #[serde(default)]
    tail_samples: usize,
    expect: Expect,
}

#[derive(Deserialize)]
struct Block {
    amplitude: i16,
    frames: usize,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Expect {
    speech_starts: usize,
    segments: Vec<ExpectedSegment>,
    noise_floor: f32,
    speech_threshold: f32,
}

#[derive(Deserialize, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
struct ExpectedSegment {
    start_sample: usize,
    sample_count: usize,
    speech_frames: usize,
}

/// Square wave alternating by global sample index, as the fixture defines it.
fn push_wave(stream: &mut Vec<i16>, amplitude: i16, samples: usize) {
    for _ in 0..samples {
        let sample = if stream.len().is_multiple_of(2) {
            amplitude
        } else {
            -amplitude
        };
        stream.push(sample);
    }
}

fn build_stream(case: &Case) -> Vec<i16> {
    let mut stream = Vec::new();
    for block in &case.frames {
        push_wave(&mut stream, block.amplitude, block.frames * FRAME_SAMPLES);
    }
    push_wave(&mut stream, case.tail_amplitude, case.tail_samples);
    stream
}

fn load_cases() -> Vec<Case> {
    let doc: Doc = serde_json::from_str(
        &std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/parity-fixtures/gemini-s2s-vad/segmentation.json"
        ))
        .expect("fixture file"),
    )
    .expect("fixture json");
    doc.cases
}

#[test]
fn segmenter_matches_parity_fixture() {
    for case in load_cases() {
        let stream = build_stream(&case);
        let mut segmenter = VadSegmenter::new();
        let mut speech_starts = 0;
        let mut cuts = Vec::new();
        let (frames, tail) = stream.as_chunks::<FRAME_SAMPLES>();
        for frame in frames {
            match segmenter.push_frame(frame) {
                VadStep::Buffered => {}
                VadStep::SpeechStarted => speech_starts += 1,
                VadStep::Cut(cut) => cuts.push(cut),
            }
        }
        let noise_floor = segmenter.gate.noise_floor;
        cuts.extend(segmenter.finish(tail));

        let name = &case.name;
        assert_eq!(
            speech_starts, case.expect.speech_starts,
            "{name}: speech starts"
        );
        let actual: Vec<ExpectedSegment> = cuts
            .iter()
            .map(|cut| ExpectedSegment {
                start_sample: cut.start_sample,
                sample_count: cut.samples.len(),
                speech_frames: cut.speech_frames,
            })
            .collect();
        assert_eq!(actual, case.expect.segments, "{name}: segments");
        for cut in &cuts {
            let end = cut.start_sample + cut.samples.len();
            assert_eq!(
                cut.samples,
                stream[cut.start_sample..end],
                "{name}: segment content must be the source slice"
            );
        }
        assert!(
            (noise_floor - case.expect.noise_floor).abs() < 1e-5,
            "{name}: noise floor {noise_floor} vs {}",
            case.expect.noise_floor
        );
        let threshold = speech_threshold_for_noise(noise_floor);
        assert!(
            (threshold - case.expect.speech_threshold).abs() < 1e-5,
            "{name}: speech threshold {threshold} vs {}",
            case.expect.speech_threshold
        );
    }
}

/// The live loop once appended the first speech frame twice: once as the
/// preroll's tail and again on its own.
#[test]
fn first_speech_frame_is_not_duplicated() {
    let quiet = vec![0i16; FRAME_SAMPLES];
    let speech: Vec<i16> = (0..FRAME_SAMPLES)
        .map(|index| if index % 2 == 0 { 3000 } else { -3000 })
        .collect();
    let mut segmenter = VadSegmenter::new();
    assert!(matches!(segmenter.push_frame(&quiet), VadStep::Buffered));
    assert!(matches!(
        segmenter.push_frame(&speech),
        VadStep::SpeechStarted
    ));
    assert_eq!(segmenter.active.len(), 2 * FRAME_SAMPLES);
    assert_eq!(segmenter.active[FRAME_SAMPLES..], speech[..]);
}

/// Batch input runs through the same segmenter, so its segments are exact
/// slices of the source at their reported offsets.
#[test]
fn batch_segments_are_source_slices() {
    let case = load_cases()
        .into_iter()
        .find(|case| case.name == "short_pauses_before_target_do_not_cut")
        .expect("fixture case");
    let stream = build_stream(&case);
    let segments = collect_vad_segments(stream.clone());
    assert!(!segments.is_empty());
    for timed in segments {
        assert_eq!(
            timed.segment.samples,
            stream[timed.start_sample..timed.end_sample]
        );
    }
}
