//! Decides which audio levels are worth sending to the recording waveform.
//!
//! The host polls the microphone far more often than the waveform shows a new bar.
//! Every message costs a script run in the renderer, so only a level that would
//! look different is sent, and no faster than the bars can show it.

use std::time::{Duration, Instant};

const MIN_INTERVAL: Duration = Duration::from_millis(50);
/// About one pixel of bar height.
const STEPS: f32 = 256.0;
/// Levels this low are drawn as silence.
const SILENT_STEPS: u32 = 2;

pub(crate) struct LevelGate {
    sent: Option<(u32, Instant)>,
}

impl LevelGate {
    pub(crate) const fn new() -> Self {
        Self { sent: None }
    }

    /// Forgets what was sent, for a waveform that starts over.
    pub(crate) fn reset(&mut self) {
        self.sent = None;
    }

    /// Whether to send `rms` now. A refused change is admitted by a later poll.
    pub(crate) fn admit(&mut self, rms: f32, now: Instant) -> bool {
        let level = match (rms * STEPS) as u32 {
            steps if steps < SILENT_STEPS => 0,
            steps => steps,
        };
        let due = self.sent.is_none_or(|(sent, at)| {
            sent != level && now.saturating_duration_since(at) >= MIN_INTERVAL
        });
        if due {
            self.sent = Some((level, now));
        }
        due
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silence_is_sent_once_however_long_it_lasts() {
        let mut gate = LevelGate::new();
        let start = Instant::now();
        let sent = (0..1_000)
            .filter(|tick| {
                let noise = if tick % 2 == 0 { 0.0 } else { 0.004 };
                gate.admit(noise, start + Duration::from_millis(16 * tick))
            })
            .count();
        assert_eq!(sent, 1);
    }

    #[test]
    fn speech_is_paced_and_its_end_is_always_delivered() {
        let mut gate = LevelGate::new();
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        assert!(gate.admit(0.10, at(0)));
        assert!(!gate.admit(0.20, at(16)));
        assert!(gate.admit(0.20, at(64)));
        assert!(!gate.admit(0.0, at(80)), "too soon");
        assert!(gate.admit(0.0, at(128)), "the next poll delivers silence");
        assert!(!gate.admit(0.0, at(500)));
    }

    #[test]
    fn a_restarted_waveform_is_told_its_level_again() {
        let mut gate = LevelGate::new();
        let now = Instant::now();
        assert!(gate.admit(0.0, now));
        assert!(!gate.admit(0.0, now + Duration::from_secs(1)));
        gate.reset();
        assert!(gate.admit(0.0, now + Duration::from_secs(1)));
    }
}
