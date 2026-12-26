//! Plays the assistant's voice, which arrives in chunks faster than it is
//! spoken, and can fall silent at once.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, StreamTrait};

use crate::overlay::computer_control::notice;
use crate::win_raii::lock_unpoisoned;

const VOICE_RATE: u32 = 24_000;
/// Collected before the first sound, so the voice does not stutter.
const HEAD_START_MS: usize = 120;
const LOOK_FOR_DEVICE_EVERY: Duration = Duration::from_secs(2);

struct Output {
    queue: Arc<Mutex<VecDeque<f32>>>,
    rate: u32,
    channels: usize,
    failed: Arc<AtomicBool>,
    _stream: cpal::Stream,
}

pub(in crate::overlay::computer_control) struct Mouth {
    output: Option<Output>,
    tried: Instant,
    told: bool,
    /// Held back until the head start is reached.
    pending: Vec<i16>,
    talking: bool,
    now: Arc<Now>,
}

/// What the sound device does at this moment.
#[derive(Default)]
struct Now {
    /// Loudness being played, on the scale of 16-bit sound.
    level: AtomicU32,
    /// Silent in the middle of a sentence, ready to go on.
    paused: AtomicBool,
}

impl Mouth {
    pub(in crate::overlay::computer_control) fn new() -> Self {
        let now = Arc::new(Now::default());
        let mut mouth = Self {
            output: Output::open(&now),
            tried: Instant::now(),
            told: false,
            pending: Vec::new(),
            talking: false,
            now,
        };
        mouth.tell_if_missing();
        mouth
    }

    pub(in crate::overlay::computer_control) fn speak(&mut self, voice: &[u8]) {
        let samples = voice
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| i16::from_le_bytes(*pair));
        self.pending.extend(samples);
        let head_start = VOICE_RATE as usize * HEAD_START_MS / 1000;
        if self.talking || self.pending.len() >= head_start {
            self.talking = true;
            self.play_pending();
        }
    }

    /// The utterance is complete: play even a very short rest.
    pub(in crate::overlay::computer_control) fn finish(&mut self) {
        self.play_pending();
        self.talking = false;
    }

    pub(in crate::overlay::computer_control) fn hush(&mut self) {
        self.pending.clear();
        self.talking = false;
        self.pause(false);
        if let Some(output) = &self.output {
            lock_unpoisoned(&output.queue).clear();
        }
    }

    /// Fall silent at once, or go on where it stopped.
    pub(in crate::overlay::computer_control) fn pause(&self, paused: bool) {
        self.now.paused.store(paused, Ordering::SeqCst);
    }

    /// Something is being said, or was only paused.
    pub(in crate::overlay::computer_control) fn is_speaking(&self) -> bool {
        self.output
            .as_ref()
            .is_some_and(|output| !lock_unpoisoned(&output.queue).is_empty())
    }

    /// How loud the voice is now, `None` when nothing is being said.
    pub(in crate::overlay::computer_control) fn loudness(&self) -> Option<f64> {
        (self.is_speaking() && !self.now.paused.load(Ordering::SeqCst))
            .then(|| f64::from(self.now.level.load(Ordering::Relaxed)))
    }

    /// Reopen a lost device, and look for one while there is none.
    pub(in crate::overlay::computer_control) fn maintain(&mut self) {
        let lost = match &self.output {
            Some(output) => output.failed.load(Ordering::SeqCst),
            None => self.tried.elapsed() >= LOOK_FOR_DEVICE_EVERY,
        };
        if lost {
            let before = self.output.take();
            self.output = Output::open(&self.now);
            if let (Some(before), Some(output)) = (before, &self.output) {
                output.go_on_from(&before);
            }
            self.tried = Instant::now();
            self.tell_if_missing();
        }
    }

    fn tell_if_missing(&mut self) {
        if self.output.is_none() && !std::mem::replace(&mut self.told, true) {
            notice::audio_output_unavailable();
        }
    }

    fn play_pending(&mut self) {
        let samples = std::mem::take(&mut self.pending);
        if let Some(output) = &self.output {
            output.play(&samples);
        }
    }
}

impl Output {
    fn open(now: &Arc<Now>) -> Option<Self> {
        let device = crate::api::realtime_audio::concrete_default_output_device()?;
        let supported = device.default_output_config().ok()?;
        let format = supported.sample_format();
        let config: cpal::StreamConfig = supported.into();
        let queue = Arc::new(Mutex::new(VecDeque::new()));
        let failed = Arc::new(AtomicBool::new(false));
        let source = Source {
            queue: Arc::clone(&queue),
            now: Arc::clone(now),
        };
        let on_error = {
            let failed = Arc::clone(&failed);
            move |error| {
                crate::log_info!("[Control] audio output stopped: {error}");
                failed.store(true, Ordering::SeqCst);
            }
        };
        let (rate, channels) = (config.sample_rate, config.channels as usize);
        let stream = match format {
            cpal::SampleFormat::F32 => device.build_output_stream(
                config,
                move |data: &mut [f32], _: &_| source.fill(data, |sample| sample),
                on_error,
                None,
            ),
            cpal::SampleFormat::I16 => device.build_output_stream(
                config,
                move |data: &mut [i16], _: &_| {
                    source.fill(data, |sample| {
                        (sample.clamp(-1.0, 1.0) * f32::from(i16::MAX)) as i16
                    });
                },
                on_error,
                None,
            ),
            _ => return None,
        }
        .ok()?;
        stream.play().ok()?;
        Some(Self {
            queue,
            rate,
            channels,
            failed,
            _stream: stream,
        })
    }

    /// Say what a lost device had left to say.
    fn go_on_from(&self, before: &Self) {
        if (self.rate, self.channels) == (before.rate, before.channels) {
            let rest = std::mem::take(&mut *lock_unpoisoned(&before.queue));
            lock_unpoisoned(&self.queue).extend(rest);
        }
    }

    fn play(&self, voice: &[i16]) {
        if voice.is_empty() {
            return;
        }
        let ratio = f64::from(self.rate) / f64::from(VOICE_RATE);
        let samples = if self.rate == VOICE_RATE {
            voice.to_vec()
        } else {
            crate::api::audio::resample_linear_i16(voice, ratio)
        };
        let mut queue = lock_unpoisoned(&self.queue);
        for sample in samples {
            let value = f32::from(sample) / f32::from(i16::MAX);
            queue.extend(std::iter::repeat_n(value, self.channels));
        }
    }
}

struct Source {
    queue: Arc<Mutex<VecDeque<f32>>>,
    now: Arc<Now>,
}

impl Source {
    fn fill<T>(&self, data: &mut [T], convert: impl Fn(f32) -> T) {
        let mut queue = lock_unpoisoned(&self.queue);
        let paused = self.now.paused.load(Ordering::SeqCst);
        let mut energy = 0.0;
        let count = data.len().max(1) as f32;
        let volume = volume();
        for slot in data {
            let sample = if paused { None } else { queue.pop_front() }.unwrap_or(0.0);
            energy += sample * sample;
            *slot = convert(sample * volume);
        }
        let loudness = (energy / count).sqrt() * f32::from(i16::MAX);
        self.now.level.store(loudness as u32, Ordering::Relaxed);
    }
}

/// A rehearsal at night speaks at its usual pace, but without a sound.
fn volume() -> f32 {
    if !cfg!(test) || std::env::var_os("CONTROL_MUTE").is_none() {
        1.0
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn silent() -> Mouth {
        Mouth {
            output: None,
            tried: Instant::now(),
            told: true,
            pending: Vec::new(),
            talking: false,
            now: Arc::default(),
        }
    }

    #[test]
    fn a_first_fragment_waits_for_the_head_start() {
        let mut mouth = silent();
        mouth.speak(&[0; 200]);
        assert!(!mouth.talking);
        assert_eq!(mouth.pending.len(), 100);
        mouth.speak(&[0; 6000]);
        assert!(mouth.talking);
        assert!(mouth.pending.is_empty());
        mouth.finish();
        assert!(!mouth.talking);
    }

    #[test]
    fn hushing_drops_what_was_not_said_yet() {
        let mut mouth = silent();
        mouth.speak(&[0; 200]);
        mouth.hush();
        assert!(mouth.pending.is_empty());
    }

    #[test]
    fn missing_sound_is_filled_with_silence() {
        let source = Source {
            queue: Arc::new(Mutex::new(VecDeque::from([0.5, 0.5]))),
            now: Arc::default(),
        };
        let mut data = [9.0_f32; 4];
        source.fill(&mut data, |sample| sample);
        assert_eq!(data, [0.5, 0.5, 0.0, 0.0]);
        assert!(source.now.level.load(Ordering::Relaxed) > 0);
    }

    #[test]
    fn a_paused_voice_goes_on_where_it_stopped() {
        let source = Source {
            queue: Arc::new(Mutex::new(VecDeque::from([0.5, 0.25]))),
            now: Arc::default(),
        };
        source.now.paused.store(true, Ordering::SeqCst);
        let mut data = [9.0_f32; 2];
        source.fill(&mut data, |sample| sample);
        assert_eq!(data, [0.0, 0.0]);
        source.now.paused.store(false, Ordering::SeqCst);
        source.fill(&mut data, |sample| sample);
        assert_eq!(data, [0.5, 0.25]);
    }

    #[test]
    fn hushing_also_ends_a_pause() {
        let mut mouth = silent();
        mouth.pause(true);
        mouth.hush();
        assert!(!mouth.now.paused.load(Ordering::SeqCst));
    }
}
