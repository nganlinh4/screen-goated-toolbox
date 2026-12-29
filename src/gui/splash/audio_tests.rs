use super::*;

const RATE: f32 = 48_000.0;
const BUFFER_SECS: f32 = 0.02;

fn buffer() -> Vec<f32> {
    vec![0.0; (RATE * BUFFER_SECS) as usize * 2]
}

#[test]
fn embedded_splash_mp3_clips_decode_with_expected_durations() {
    let bank = clips().expect("embedded splash MP3 clips must decode");
    for (name, clip, expected) in [
        ("intro_night", &bank.intro_night, 3.00_f32),
        ("intro_day", &bank.intro_day, 3.00_f32),
        ("exit", &bank.exit, 1.60_f32),
    ] {
        let dur = clip.frames.len() as f32 / clip.sample_rate;
        assert!(
            (dur - expected).abs() < 0.12,
            "{name}: expected ~{expected}s, got {dur:.3}s"
        );
        assert!(
            clip.frames
                .iter()
                .all(|f| f[0].is_finite() && f[1].is_finite()),
            "{name}: decoded non-finite sample"
        );
        let peak = clip
            .frames
            .iter()
            .fold(0.0_f32, |m, f| m.max(f[0].abs()).max(f[1].abs()));
        assert!(peak > 0.2, "{name}: unexpectedly quiet peak {peak}");
    }
}

#[test]
fn intro_holds_while_unarmed_and_completes_after_clip_length() {
    let bank = clips().expect("embedded clips");
    let mut state = RenderState::default();
    let mut data = buffer();

    state.render(bank, &mut data, 2, RATE, Inputs::default());
    assert!(data.iter().all(|&s| s == 0.0));
    assert!(!state.intro_finished);

    let mut saw_sound = false;
    let mut done_at = None;
    for step in 0..200 {
        let t = step as f32 * BUFFER_SECS;
        let input = Inputs {
            intro_active: true,
            physics_t: t,
            exit_t: None,
            is_dark: true,
            ..Inputs::default()
        };
        state.render(bank, &mut data, 2, RATE, input);
        saw_sound |= data.iter().any(|s| s.abs() > 0.01);
        if state.intro_finished {
            done_at = Some(t);
            break;
        }
    }
    assert!(saw_sound);
    let done_at = done_at.expect("intro must complete");
    assert!((2.8..=3.3).contains(&done_at), "finished at {done_at:.3}s");
}

#[test]
fn reopened_stream_for_exit_does_not_replay_intro_and_respects_quiet_exit() {
    let bank = clips().expect("embedded clips");
    let mut state = RenderState::default();
    let mut data = buffer();
    let mut exit_sound = false;
    for step in 0..100 {
        let exit_t = step as f32 * BUFFER_SECS;
        let input = Inputs {
            intro_active: true,
            physics_t: 6.0 + exit_t,
            exit_t: Some(exit_t),
            is_dark: false,
            ..Inputs::default()
        };
        state.render(bank, &mut data, 2, RATE, input);
        exit_sound |= data.iter().any(|s| s.abs() > 0.01);
    }
    assert!(exit_sound);
    assert!(state.intro_finished && state.exit_finished);

    let mut quiet = RenderState::default();
    quiet.render(
        bank,
        &mut data,
        2,
        RATE,
        Inputs {
            intro_active: true,
            physics_t: 6.0,
            exit_t: None,
            is_dark: false,
            ..Inputs::default()
        },
    );
    assert!(data.iter().all(|&s| s == 0.0));
}

#[test]
fn slightly_late_speakers_still_play_the_exit_from_its_start() {
    let bank = clips().expect("embedded clips");
    let start = |exit_t: f32| {
        let mut state = RenderState::default();
        let input = Inputs {
            intro_active: true,
            physics_t: 6.0,
            exit_t: Some(exit_t),
            is_dark: true,
            ..Inputs::default()
        };
        state.render(bank, &mut buffer(), 2, RATE, input);
        state.exit_pos.expect("the exit plays") / f64::from(bank.exit.sample_rate)
    };
    assert!(start(0.10) < f64::from(BUFFER_SECS) * 1.5);
    assert!(start(0.40) > 0.40);
}

#[test]
fn theme_switch_plays_new_theme_clip_and_fades_out_previous() {
    let bank = clips().expect("embedded clips");
    let mut state = RenderState::default();
    let mut data = buffer();
    for step in 0..20 {
        let t = step as f32 * BUFFER_SECS;
        state.render(
            bank,
            &mut data,
            2,
            RATE,
            Inputs {
                intro_active: true,
                physics_t: t,
                is_dark: true,
                ..Inputs::default()
            },
        );
    }
    assert!(state.intro_dark);
    assert!(!state.intro_finished);

    let switch_t = 0.40;
    let mut saw_light_sound = false;
    let mut saw_fade = false;
    let mut done_at = None;
    for step in 0..200 {
        let elapsed = step as f32 * BUFFER_SECS;
        state.render(
            bank,
            &mut data,
            2,
            RATE,
            Inputs {
                intro_active: true,
                physics_t: switch_t + elapsed,
                exit_t: None,
                is_dark: false,
                theme_seq: 1,
                theme_elapsed: Some(elapsed),
            },
        );
        saw_fade |= state.fading_intros.iter().any(Option::is_some);
        saw_light_sound |= data.iter().any(|s| s.abs() > 0.01);
        if state.intro_finished {
            done_at = Some(elapsed);
            break;
        }
    }
    assert!(!state.intro_dark);
    assert!(saw_fade);
    assert!(saw_light_sound);
    assert!(state.fading_intros.iter().all(Option::is_none));
    let done_at = done_at.expect("switched theme intro must complete");
    assert!((2.8..=3.3).contains(&done_at), "finished at {done_at:.3}s");
}

#[test]
fn reopened_stream_for_theme_switch_plays_from_start_and_exit_does_not_replay_old_switch() {
    let bank = clips().expect("embedded clips");
    let mut switched = RenderState::default();
    let mut data = buffer();
    switched.render(
        bank,
        &mut data,
        2,
        RATE,
        Inputs {
            intro_active: true,
            physics_t: 6.0,
            exit_t: None,
            is_dark: false,
            theme_seq: 1,
            theme_elapsed: Some(0.05),
        },
    );
    let started_secs = switched.intro_pos.unwrap() / f64::from(bank.intro_day.sample_rate);
    assert!(started_secs < f64::from(BUFFER_SECS) * 1.5);
    assert!(!switched.intro_finished);

    let mut exit_only = RenderState::default();
    let mut exit_sound = false;
    for step in 0..100 {
        let exit_t = step as f32 * BUFFER_SECS;
        exit_only.render(
            bank,
            &mut data,
            2,
            RATE,
            Inputs {
                intro_active: true,
                physics_t: 14.0 + exit_t,
                exit_t: Some(exit_t),
                is_dark: false,
                theme_seq: 1,
                theme_elapsed: Some(8.0 + exit_t),
            },
        );
        exit_sound |= data.iter().any(|s| s.abs() > 0.01);
    }
    assert!(exit_sound);
    assert!(exit_only.intro_finished && exit_only.exit_finished);
    assert!(bank.intro_day.is_exhausted(exit_only.intro_pos.unwrap()));
}

#[test]
fn the_stream_stays_open_only_while_something_can_still_be_heard() {
    assert!(needs_stream(false, false, false));
    assert!(!needs_stream(false, false, true));
    assert!(needs_stream(true, false, true));
    assert!(!needs_stream(true, true, false));
}

#[test]
fn rapid_theme_switch_storm_stays_finite_bounded_and_click_free() {
    let bank = clips().expect("embedded clips");
    for channels in [1_usize, 2, 6] {
        for rate in [44_100.0_f32, 48_000.0, 96_000.0] {
            let mut state = RenderState::default();
            let frames = (rate * BUFFER_SECS) as usize;
            let mut data = vec![0.0_f32; frames * channels];
            let mut prev_tail = vec![0.0_f32; channels];
            let mut seq = 0_u32;
            let mut dark = true;
            let mut switched_at = 0.0_f32;
            let mut t = 0.0_f32;

            for step in 0..80 {
                if step > 0 && step < 50 && step % (1 + step % 3) == 0 {
                    seq += 1;
                    dark = !dark;
                    switched_at = t;
                }
                state.render(
                    bank,
                    &mut data,
                    channels,
                    rate,
                    Inputs {
                        intro_active: true,
                        physics_t: t,
                        exit_t: None,
                        is_dark: dark,
                        theme_seq: seq,
                        theme_elapsed: (seq > 0).then_some(t - switched_at),
                    },
                );
                assert!(
                    data.iter()
                        .all(|s| s.is_finite() && (-1.0..=1.0).contains(s))
                );
                if step > 0 {
                    for ch in 0..channels {
                        let jump = (data[ch] - prev_tail[ch]).abs();
                        assert!(
                            jump < 0.35,
                            "pop ch={ch} channels={channels} rate={rate} step={step}: jump={jump}"
                        );
                    }
                }
                prev_tail.copy_from_slice(&data[(frames - 1) * channels..]);
                t += BUFFER_SECS;
            }

            for _ in 0..200 {
                state.render(
                    bank,
                    &mut data,
                    channels,
                    rate,
                    Inputs {
                        intro_active: true,
                        physics_t: t,
                        exit_t: None,
                        is_dark: dark,
                        theme_seq: seq,
                        theme_elapsed: (seq > 0).then_some(t - switched_at),
                    },
                );
                assert!(
                    data.iter()
                        .all(|s| s.is_finite() && (-1.0..=1.0).contains(s))
                );
                t += BUFFER_SECS;
                if state.intro_finished {
                    break;
                }
            }
            assert!(
                state.intro_finished && state.fading_intros.iter().all(Option::is_none),
                "did not drain cleanly for channels={channels} rate={rate}"
            );
        }
    }
}
