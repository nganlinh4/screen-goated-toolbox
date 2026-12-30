use super::*;
use crate::overlay::result::ChainCancelToken;

#[test]
fn recorded_wav_is_compact_speech_pcm_independent_of_device_format() {
    let spec = transcription_wav_spec();
    assert_eq!((spec.channels, spec.sample_rate), (1, 16_000));
    let minute = 16_000 * 60;
    let budget = crate::api::audio::retention::CaptureBudget::new(spec.sample_rate, spec.channels);
    assert!(budget.claim(minute));
    let samples = vec![0; minute];
    let wav = crate::api::audio::encode_wav(&samples, spec.sample_rate, spec.channels);
    assert!(wav.len() < 2_000_000);
    assert_eq!(
        crate::api::audio::utils::extract_pcm_from_wav(&wav).unwrap(),
        samples
    );
}

#[test]
fn restarting_does_not_revive_cancelled_capture() {
    let stop = AtomicBool::new(false);
    let old = ChainCancelToken::new();
    assert!(should_capture(&stop, &old));
    old.cancel();
    stop.store(true, Ordering::SeqCst);
    stop.store(false, Ordering::SeqCst);
    let next = ChainCancelToken::new();
    assert!(!should_capture(&stop, &old));
    assert!(should_capture(&stop, &next));
}
