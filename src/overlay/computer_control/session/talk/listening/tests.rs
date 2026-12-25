use super::*;

fn broken_off(ago: Duration) -> Utterance {
    Utterance {
        open: true,
        breaks_off: true,
        asked: Asked::InPause,
        asked_at: Instant::now().checked_sub(ago),
        ..Utterance::default()
    }
}

#[test]
fn a_broken_off_sentence_gets_time_but_not_forever() {
    assert!(!broken_off(Duration::from_millis(500)).has_waited_enough());
    assert!(broken_off(SEARCHING_FOR_WORDS).has_waited_enough());
}

#[test]
fn nobody_is_cut_off_while_going_on() {
    let going_on = Utterance {
        asked: Asked::No,
        ..broken_off(Duration::from_secs(8))
    };
    assert!(!going_on.has_waited_enough());
}

#[test]
fn stop_on_an_idle_utterance_never_kills_work_it_just_started() {
    let idle = Utterance {
        open: true,
        had_work: false,
        ..Utterance::default()
    };
    assert!(!idle.should_retire_on_stop(Meaning::Stop, true));
    let interrupting = Utterance {
        had_work: true,
        ..idle
    };
    assert!(interrupting.should_retire_on_stop(Meaning::Stop, true));
    assert!(!interrupting.should_retire_on_stop(Meaning::Request, true));
}

#[test]
fn active_conversation_or_truncated_speech_is_not_ignored_as_not_for_us() {
    let short_idle = Utterance {
        was_idle: true,
        ..Utterance::default()
    };
    assert!(short_idle.may_ignore_not_for_us(true, false));
    assert!(!short_idle.may_ignore_not_for_us(true, true));
    assert!(!short_idle.may_ignore_not_for_us(false, false));

    let long_utterance = Utterance {
        truncated: true,
        ..short_idle
    };
    assert!(!long_utterance.may_ignore_not_for_us(true, false));
    assert!(drop_deferred_reaction(true));
    assert!(!drop_deferred_reaction(false));
}
