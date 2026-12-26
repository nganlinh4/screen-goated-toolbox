//! Portable voice-activity detection and adaptive acoustic echo tracking.

use std::collections::VecDeque;

/// Standard mono PCM16 input rate expected by [`Ear`] and Gemini Live.
pub const RATE: u32 = 16_000;

const LOUD_ENOUGH: f64 = 120.0;
const OVER_FLOOR: f64 = 3.0;
const OVER_ECHO: f64 = 2.2;
const STIRS_AFTER_MS: f64 = 40.0;
const TALKS_AFTER_MS: f64 = 320.0;
const QUIET_AFTER_MS: f64 = 700.0;

/// Before anything can interrupt assistant speech, about 350 ms.
const FEWEST_SHARES: usize = 18;
/// About three seconds, so that a sentence spoken over us stays a minority.
const MOST_SHARES: usize = 150;
/// Loud moments of the echo count, the loudest ones do not.
const USUAL_SHARE: f64 = 0.8;
/// What sounds like the user rarely counts. It has to count a little, or a
/// turned-up volume would be taken for the user forever.
const VOICED_COUNTS_EVERY: usize = 5;
const FADES_PER_MS: f64 = 0.9985;
const AUDIBLE: f64 = 200.0;

/// Current listening state inferred from streaming microphone chunks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hearing {
    Quiet,
    /// Something that may become a sentence: be ready.
    Stirring,
    /// Someone is talking.
    Speech,
}

impl Hearing {
    /// Speech stays speech until it is quiet again.
    fn max_stirring(self) -> Self {
        match self {
            Self::Speech => Self::Speech,
            _ => Self::Stirring,
        }
    }
}

/// Decides chunk by chunk whether the user is talking.
pub struct Ear {
    /// Loudness of the room.
    floor: f64,
    echo: Echo,
    voiced_ms: f64,
    silent_ms: f64,
    state: Hearing,
}

impl Default for Ear {
    fn default() -> Self {
        Self::new()
    }
}

impl Ear {
    pub fn new() -> Self {
        Self {
            floor: 60.0,
            echo: Echo::default(),
            voiced_ms: 0.0,
            silent_ms: 0.0,
            state: Hearing::Quiet,
        }
    }

    /// Clear accumulated timing state while retaining the learned room floor and echo model.
    pub fn reset_turn(&mut self) {
        self.voiced_ms = 0.0;
        self.silent_ms = 0.0;
        self.state = Hearing::Quiet;
    }

    /// Milliseconds of voice since it was quiet, and of silence since then.
    pub fn voice_and_pause(&self) -> (f64, f64) {
        (self.voiced_ms, self.silent_ms)
    }

    /// Judge a 16 kHz mono PCM16 chunk. `ours` is the loudness of assistant
    /// speech currently playing, or `None` when silent. Returns the state and
    /// whether the chunk is safe to treat as the user's voice.
    pub fn hear(&mut self, samples: &[i16], ours: Option<f64>) -> (Hearing, bool) {
        self.hear_at_rate(samples, RATE, ours)
    }

    /// Judge a mono PCM16 chunk at an explicit `sample_rate`.
    pub fn hear_at_rate(
        &mut self,
        samples: &[i16],
        sample_rate: u32,
        ours: Option<f64>,
    ) -> (Hearing, bool) {
        let loudness = loudness(samples);
        let rate = f64::from(sample_rate.max(1));
        let ms = samples.len() as f64 * 1000.0 / rate;
        let echo = self.echo.expect(ours, ms);
        let voiced = if ours.is_some() {
            echo.is_some_and(|echo| loudness > (echo * OVER_ECHO).max(LOUD_ENOUGH * 2.0))
        } else {
            let echo = echo.unwrap_or_default();
            let voiced = loudness
                > (self.floor * OVER_FLOOR)
                    .max(LOUD_ENOUGH)
                    .max(echo * OVER_ECHO);
            self.floor = if loudness < self.floor {
                self.floor * 0.7 + loudness * 0.3
            } else {
                // Steady noise becomes the new floor within some seconds.
                (self.floor * (1.0 + ms * 0.0002)).min(loudness)
            }
            .max(20.0);
            voiced
        };
        if ours.is_some() {
            self.echo.learn(loudness, voiced);
        }
        if voiced {
            self.voiced_ms += ms;
            self.silent_ms = 0.0;
        } else {
            self.silent_ms += ms;
        }
        self.state = if self.silent_ms >= QUIET_AFTER_MS {
            self.voiced_ms = 0.0;
            Hearing::Quiet
        } else if self.voiced_ms >= TALKS_AFTER_MS {
            Hearing::Speech
        } else if self.voiced_ms >= STIRS_AFTER_MS {
            self.state.max_stirring()
        } else {
            Hearing::Quiet
        };
        let echoing = ours.is_some() || echo.is_some_and(|echo| echo > LOUD_ENOUGH);
        (self.state, !echoing || self.state != Hearing::Quiet)
    }
}

/// How much of our own voice comes back through the microphone. That depends
/// on the speakers, the room and the volume, so it is learned while we speak.
#[derive(Default)]
struct Echo {
    /// Our voice as played, fading slowly: the echo comes later than it.
    played: f64,
    /// Microphone loudness as a share of `played`, the latest last.
    shares: VecDeque<f64>,
    skipped: usize,
}

impl Echo {
    /// The expected loudness of the echo, or `None` while it is not known.
    fn expect(&mut self, ours: Option<f64>, ms: f64) -> Option<f64> {
        let fading = self.played * FADES_PER_MS.powf(ms);
        self.played = fading.max(ours.unwrap_or_default());
        if self.shares.len() < FEWEST_SHARES {
            return None;
        }
        let mut shares: Vec<f64> = self.shares.iter().copied().collect();
        let usual = (shares.len() as f64 * USUAL_SHARE) as usize;
        let (_, share, _) = shares.select_nth_unstable_by(usual, f64::total_cmp);
        Some(self.played * *share)
    }

    fn learn(&mut self, loudness: f64, voiced: bool) {
        if self.played < AUDIBLE {
            return;
        }
        if voiced {
            self.skipped += 1;
            if !self.skipped.is_multiple_of(VOICED_COUNTS_EVERY) {
                return;
            }
        }
        if self.shares.len() == MOST_SHARES {
            self.shares.pop_front();
        }
        self.shares.push_back(loudness / self.played);
    }
}

/// Root-mean-square loudness of PCM16 samples.
pub fn loudness(samples: &[i16]) -> f64 {
    if samples.is_empty() {
        return 0.0;
    }
    let energy: f64 = samples
        .iter()
        .map(|&sample| f64::from(sample).powi(2))
        .sum();
    (energy / samples.len() as f64).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 20 ms at one loudness.
    fn chunk(level: i16) -> Vec<i16> {
        (0..320)
            .map(|i| if i % 2 == 0 { level } else { -level })
            .collect()
    }

    fn after(ear: &mut Ear, level: i16, ms: usize) -> Hearing {
        let mut last = Hearing::Quiet;
        for _ in 0..ms / 20 {
            last = ear.hear(&chunk(level), None).0;
        }
        last
    }

    fn syllables(peak: f64, piece: usize) -> f64 {
        peak * (piece as f64 * std::f64::consts::PI / 10.0).sin().abs()
    }

    fn talked_over(share: f64, peak: f64, start: usize) -> (Option<usize>, Option<usize>) {
        let mut ear = Ear::new();
        let (mut stirred, mut spoke) = (None, None);
        for piece in 0..300 {
            let ours = syllables(4000.0, piece);
            let echo = syllables(4000.0, piece.saturating_sub(5)) * share;
            let theirs = if piece < start {
                0.0
            } else {
                syllables(peak, piece - start) * ((piece - start) as f64 / 10.0).min(1.0)
            };
            let heard = chunk(echo.hypot(theirs) as i16);
            match ear.hear(&heard, Some(ours)).0 {
                Hearing::Quiet => {}
                Hearing::Stirring => stirred = stirred.or(Some(piece)),
                Hearing::Speech => spoke = spoke.or(Some(piece)),
            }
        }
        (stirred, spoke)
    }

    #[test]
    fn a_sentence_is_speech_and_a_knock_is_not() {
        let mut ear = Ear::new();
        assert_eq!(after(&mut ear, 40, 500), Hearing::Quiet);
        assert_eq!(after(&mut ear, 1500, 100), Hearing::Stirring);
        assert_eq!(after(&mut ear, 40, 720), Hearing::Quiet);
        assert_eq!(after(&mut ear, 1500, 400), Hearing::Speech);
        assert_eq!(after(&mut ear, 40, 300), Hearing::Speech);
        assert_eq!(after(&mut ear, 40, 500), Hearing::Quiet);
    }

    #[test]
    fn a_steady_fan_stops_counting_as_a_voice() {
        let mut ear = Ear::new();
        after(&mut ear, 400, 12_000);
        assert_eq!(after(&mut ear, 400, 1000), Hearing::Quiet);
        assert_eq!(after(&mut ear, 3000, 400), Hearing::Speech);
    }

    #[test]
    fn our_own_voice_is_not_the_user_at_any_volume() {
        for share in [0.0, 0.05, 0.3, 1.0, 2.0] {
            assert_eq!(talked_over(share, 0.0, 300), (None, None), "{share}");
        }
    }

    #[test]
    fn talking_over_us_is_heard_within_half_a_second() {
        for (share, peak) in [(0.0, 900.0), (0.05, 900.0), (0.3, 5000.0)] {
            for start in [25, 60, 200] {
                let (stirred, spoke) = talked_over(share, peak, start);
                let late = spoke.map(|spoke| (spoke - start) * 20);
                assert!(stirred.unwrap() >= start, "{share} {start}");
                assert!(late.is_some_and(|ms| ms <= 700), "{share} {start} {late:?}");
            }
        }
    }

    #[test]
    fn a_turned_up_volume_is_learned() {
        let mut ear = Ear::new();
        let mut speak = |share: f64, pieces: usize| {
            let mut last = Hearing::Quiet;
            for piece in 0..pieces {
                let ours = syllables(4000.0, piece);
                last = ear.hear(&chunk((ours * share) as i16), Some(ours)).0;
            }
            last
        };
        assert_eq!(speak(0.1, 200), Hearing::Quiet);
        speak(0.5, 400);
        assert_eq!(speak(0.5, 100), Hearing::Quiet);
    }
}
