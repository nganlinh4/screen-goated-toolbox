//! Session lifecycle, orb state, and audio-level reporting routed through host traits.

use std::sync::Mutex;

use crate::host::{HostOrbAudio, HostStage};
use crate::trace_event;

type OrbKey = (&'static str, Option<String>);

/// Remembers the last sent `(state, caption)` so repeated loop ticks neither
/// flood the log nor spam `HostOrbAudio::set_orb_state`.
struct OrbStateTracker(Mutex<Option<OrbKey>>);

impl OrbStateTracker {
    const fn new() -> Self {
        Self(Mutex::new(None))
    }

    fn update(&self, orb: &dyn HostOrbAudio, state: &'static str, caption: Option<&str>) -> bool {
        let key = (state, caption.map(str::to_string));
        {
            let mut last = self.0.lock().unwrap_or_else(|e| e.into_inner());
            if last.as_ref() == Some(&key) {
                return false;
            }
            *last = Some(key);
        }
        trace_event!("event=orb_state state={state}");
        orb.set_orb_state(state, caption);
        true
    }

    fn clear(&self) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

static LAST: OrbStateTracker = OrbStateTracker::new();

pub fn listening(orb: &dyn HostOrbAudio) {
    set_orb(orb, "listening", None);
}

pub fn thinking(orb: &dyn HostOrbAudio) {
    set_orb(orb, "thinking", None);
}

pub fn responding(orb: &dyn HostOrbAudio) {
    set_orb(orb, "speaking", None);
}

pub fn muted(orb: &dyn HostOrbAudio) {
    set_orb(orb, "idle", None);
}

pub fn resting(orb: &dyn HostOrbAudio, ear_on: bool) {
    if ear_on {
        listening(orb);
    } else {
        muted(orb);
    }
}

pub fn sound_level(orb: &dyn HostOrbAudio, level: f32) {
    orb.set_sound_level(level.clamp(0.0, 1.0));
}

pub fn reset_stage(stage: &dyn HostStage, orb: &dyn HostOrbAudio) {
    LAST.clear();
    stage.clear_all();
    stage.set_job(None);
    stage.set_watching(false);
    stage.hush_text(0);
    orb.stop_playback();
    orb.restore_home();
}

fn set_orb(orb: &dyn HostOrbAudio, state: &'static str, caption: Option<&str>) {
    LAST.update(orb, state, caption);
}

#[cfg(test)]
mod tests {
    use super::*;

    struct RecordingOrb {
        calls: Mutex<Vec<(String, Option<String>)>>,
    }

    impl HostOrbAudio for RecordingOrb {
        fn set_orb_state(&self, state: &str, caption: Option<&str>) {
            self.calls
                .lock()
                .unwrap()
                .push((state.to_string(), caption.map(str::to_string)));
        }
        fn play_pcm(&self, _: &[i16], _: u32) {}
        fn stop_playback(&self) {}
        fn playback_loudness(&self) -> Option<f64> {
            None
        }
        fn take_mic_pcm(&self) -> Vec<i16> {
            Vec::new()
        }
        fn set_mic_enabled(&self, _: bool) {}
    }

    #[test]
    fn repeated_identical_orb_states_emit_only_once() {
        let tracker = OrbStateTracker::new();
        let orb = RecordingOrb {
            calls: Mutex::new(Vec::new()),
        };
        assert!(tracker.update(&orb, "listening", None));
        assert!(!tracker.update(&orb, "listening", None));
        assert!(!tracker.update(&orb, "listening", None));
        assert!(tracker.update(&orb, "thinking", None));
        assert!(!tracker.update(&orb, "thinking", None));
        assert!(tracker.update(&orb, "listening", None));
        assert!(tracker.update(&orb, "idle", Some("keyboard")));
        assert!(!tracker.update(&orb, "idle", Some("keyboard")));
        assert!(tracker.update(&orb, "idle", Some("graphic_eq")));
        assert_eq!(
            *orb.calls.lock().unwrap(),
            vec![
                ("listening".into(), None),
                ("thinking".into(), None),
                ("listening".into(), None),
                ("idle".into(), Some("keyboard".into())),
                ("idle".into(), Some("graphic_eq".into())),
            ]
        );
    }
}
