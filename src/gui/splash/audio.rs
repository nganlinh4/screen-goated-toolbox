//! Embedded stereo splash audio playback decoded from the pre-rendered MP3 assets.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::io::Cursor;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use symphonia::core::codecs::audio::{AudioDecoderOptions, CODEC_ID_NULL_AUDIO};
use symphonia::core::formats::FormatOptions;
use symphonia::core::formats::probe::Hint;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;

const INTRO_NIGHT_MP3: &[u8] = include_bytes!("../../../assets/splash/intro_night.mp3");
const INTRO_DAY_MP3: &[u8] = include_bytes!("../../../assets/splash/intro_day.mp3");
const EXIT_MP3: &[u8] = include_bytes!("../../../assets/splash/exit.mp3");

const INTRO_GAIN: f32 = 0.26;
const EXIT_GAIN: f32 = 0.24;
/// Fade duration applied to a still-playing intro clip when dismissal starts early.
const EXIT_DUCK_SECS: f32 = 0.22;
/// Speakers that open this late still play the exit from its start, which would be
/// missed more than the delay is noticed; any later, it joins the picture midway.
const EXIT_SLACK_SECS: f32 = 0.12;
/// Longest the exit may ring on after the picture is gone.
const RING_OUT_LIMIT: Duration = Duration::from_secs(3);
const FADE_IN_SECS: f32 = 0.004;

struct StereoClip {
    frames: Vec<[f32; 2]>,
    sample_rate: f32,
}

impl StereoClip {
    fn sample(&self, pos: f64) -> [f32; 2] {
        if pos < 0.0 || self.frames.is_empty() {
            return [0.0, 0.0];
        }
        let idx = pos as usize;
        if idx >= self.frames.len() {
            return [0.0, 0.0];
        }
        let next = (idx + 1).min(self.frames.len() - 1);
        let frac = (pos - idx as f64) as f32;
        let a = self.frames[idx];
        let b = self.frames[next];
        [a[0] + (b[0] - a[0]) * frac, a[1] + (b[1] - a[1]) * frac]
    }

    fn frame_at_secs(&self, secs: f32) -> f64 {
        f64::from(secs.max(0.0)) * f64::from(self.sample_rate)
    }

    fn is_exhausted(&self, pos: f64) -> bool {
        pos >= self.frames.len() as f64
    }
}

struct ClipBank {
    intro_night: StereoClip,
    intro_day: StereoClip,
    exit: StereoClip,
}

impl ClipBank {
    fn intro(&self, is_dark: bool) -> &StereoClip {
        if is_dark {
            &self.intro_night
        } else {
            &self.intro_day
        }
    }
}

fn clips() -> Option<&'static ClipBank> {
    static BANK: OnceLock<Option<ClipBank>> = OnceLock::new();
    BANK.get_or_init(|| {
        Some(ClipBank {
            intro_night: decode_stereo_mp3(INTRO_NIGHT_MP3)?,
            intro_day: decode_stereo_mp3(INTRO_DAY_MP3)?,
            exit: decode_stereo_mp3(EXIT_MP3)?,
        })
    })
    .as_ref()
}

/// Decodes the embedded splash MP3 clips once so playback starts without hitching.
pub(super) fn prewarm() {
    let _ = clips();
}

fn decode_stereo_mp3(bytes: &'static [u8]) -> Option<StereoClip> {
    let mss = MediaSourceStream::new(Box::new(Cursor::new(bytes)), Default::default());
    let mut hint = Hint::new();
    hint.with_extension("mp3");

    let mut format = symphonia::default::get_probe()
        .probe(
            &hint,
            mss,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .ok()?;
    let (track_id, codec_params) = format.tracks().iter().find_map(|track| {
        let params = track.codec_params.as_ref()?.audio()?;
        (params.codec != CODEC_ID_NULL_AUDIO).then_some((track.id, params.clone()))
    })?;
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(&codec_params, &AudioDecoderOptions::default())
        .ok()?;

    let mut frames = Vec::new();
    let mut sample_rate = codec_params.sample_rate.unwrap_or(44_100) as f32;
    let mut interleaved = Vec::new();
    while let Ok(Some(packet)) = format.next_packet() {
        if packet.track_id != track_id {
            continue;
        }
        let Ok(decoded) = decoder.decode(&packet) else {
            continue;
        };
        let spec = decoded.spec();
        let ch = spec.channels().count();
        if ch == 0 {
            continue;
        }
        sample_rate = spec.rate() as f32;
        interleaved.resize(decoded.samples_interleaved(), 0.0_f32);
        decoded.copy_to_slice_interleaved(&mut interleaved);
        if ch == 1 {
            frames.extend(interleaved.iter().map(|&s| [s, s]));
        } else {
            frames.extend(interleaved.chunks_exact(ch).map(|c| [c[0], c[1]]));
        }
    }
    (!frames.is_empty()).then_some(StereoClip {
        frames,
        sample_rate,
    })
}

/// Shared state written by the UI thread and polled lock-free on the audio callback.
#[derive(Default)]
pub struct SharedAudioState {
    pub intro_active: bool,
    pub physics_t: f32,
    pub exit_t: Option<f32>,
    pub is_dark: bool,
}

#[derive(Clone, Copy, Default)]
struct Inputs {
    intro_active: bool,
    physics_t: f32,
    exit_t: Option<f32>,
    is_dark: bool,
}

struct RenderState {
    intro_pos: Option<f64>,
    intro_dark: bool,
    intro_duck: f32,
    intro_finished: bool,
    exit_pos: Option<f64>,
    exit_finished: bool,
    startup_frames: u64,
    last: Inputs,
}

impl Default for RenderState {
    fn default() -> Self {
        Self {
            intro_pos: None,
            intro_dark: false,
            intro_duck: 1.0,
            intro_finished: false,
            exit_pos: None,
            exit_finished: false,
            startup_frames: 0,
            last: Inputs::default(),
        }
    }
}

impl RenderState {
    fn render(
        &mut self,
        bank: &ClipBank,
        data: &mut [f32],
        channels: usize,
        sample_rate: f32,
        input: Inputs,
    ) {
        if channels == 0 || sample_rate <= 0.0 {
            data.fill(0.0);
            return;
        }
        if input.intro_active && self.intro_pos.is_none() {
            self.intro_dark = input.is_dark;
            let clip = bank.intro(self.intro_dark);
            self.intro_pos = Some(clip.frame_at_secs(input.physics_t));
        }
        if let Some(exit_t) = input.exit_t
            && self.exit_pos.is_none()
        {
            let skipped = if exit_t < EXIT_SLACK_SECS {
                0.0
            } else {
                exit_t
            };
            self.exit_pos = Some(bank.exit.frame_at_secs(skipped));
        }

        let intro_clip = bank.intro(self.intro_dark);
        let intro_step = f64::from(intro_clip.sample_rate) / f64::from(sample_rate);
        let exit_step = f64::from(bank.exit.sample_rate) / f64::from(sample_rate);
        let duck_step = 1.0 / (sample_rate * EXIT_DUCK_SECS).max(1.0);
        let fade_frames = (sample_rate * FADE_IN_SECS).max(1.0) as u64;

        for frame in data.chunks_mut(channels) {
            let mut left = 0.0_f32;
            let mut right = 0.0_f32;
            if self.exit_pos.is_some() {
                self.intro_duck = (self.intro_duck - duck_step).max(0.0);
            }
            if let Some(pos) = &mut self.intro_pos
                && !intro_clip.is_exhausted(*pos)
            {
                let [l, r] = intro_clip.sample(*pos);
                let g = INTRO_GAIN * self.intro_duck;
                left += l * g;
                right += r * g;
                *pos += intro_step;
            }
            if let Some(pos) = &mut self.exit_pos
                && !bank.exit.is_exhausted(*pos)
            {
                let [l, r] = bank.exit.sample(*pos);
                left += l * EXIT_GAIN;
                right += r * EXIT_GAIN;
                *pos += exit_step;
            }

            let ramp = if self.startup_frames < fade_frames {
                self.startup_frames as f32 / fade_frames as f32
            } else {
                1.0
            };
            self.startup_frames = self.startup_frames.saturating_add(1);
            let l = (left * ramp).clamp(-1.0, 1.0);
            let r = (right * ramp).clamp(-1.0, 1.0);
            if channels == 1 {
                frame[0] = (l + r) * 0.5;
            } else {
                frame[0] = l;
                frame[1] = r;
                frame[2..].fill(0.0);
            }
        }

        if let Some(pos) = self.intro_pos {
            self.intro_finished = intro_clip.is_exhausted(pos) || self.intro_duck <= 0.0;
        }
        self.exit_finished = self.exit_pos.is_some_and(|pos| bank.exit.is_exhausted(pos));
    }
}

pub struct SplashAudio {
    _stream: cpal::Stream,
    pub state: Arc<Mutex<SharedAudioState>>,
    intro_done: Arc<AtomicBool>,
    exit_done: Arc<AtomicBool>,
}

impl SplashAudio {
    pub fn new() -> Option<Self> {
        let bank = clips()?;
        let host = cpal::default_host();
        let device = host.default_output_device()?;
        let config = device.default_output_config().ok()?;

        let state = Arc::new(Mutex::new(SharedAudioState::default()));
        let state_clone = Arc::clone(&state);
        let intro_done = Arc::new(AtomicBool::new(false));
        let intro_done_clone = Arc::clone(&intro_done);
        let exit_done = Arc::new(AtomicBool::new(false));
        let exit_done_clone = Arc::clone(&exit_done);
        let sample_rate = config.sample_rate() as f32;
        let channels = config.channels() as usize;
        let mut renderer = RenderState::default();

        let stream = device
            .build_output_stream(
                config.into(),
                move |data: &mut [f32], _| {
                    if let Ok(lock) = state_clone.try_lock() {
                        renderer.last = Inputs {
                            intro_active: lock.intro_active,
                            physics_t: lock.physics_t,
                            exit_t: lock.exit_t,
                            is_dark: lock.is_dark,
                        };
                    }
                    let input = renderer.last;
                    renderer.render(bank, data, channels, sample_rate, input);
                    if renderer.exit_finished {
                        exit_done_clone.store(true, Ordering::Relaxed);
                    }
                    if renderer.intro_finished {
                        intro_done_clone.store(true, Ordering::Relaxed);
                    }
                },
                |err| crate::log_info!("Splash audio stream error: {}", err),
                None,
            )
            .ok()?;

        stream.play().ok()?;
        Some(Self {
            _stream: stream,
            state,
            intro_done,
            exit_done,
        })
    }

    /// Opens the output stream off the UI thread and stores it in `slot`.
    pub fn open_in_background(slot: Arc<Mutex<Option<Self>>>) {
        std::thread::spawn(move || {
            if let Some(audio) = Self::new()
                && let Ok(mut lock) = slot.lock()
            {
                *lock = Some(audio);
            }
        });
    }

    pub fn intro_done(&self) -> bool {
        self.intro_done.load(Ordering::Relaxed)
    }

    /// Lets the exit ring out on its own, then closes the stream.
    pub fn ring_out(self) {
        std::thread::spawn(move || {
            let started = Instant::now();
            while !self.exit_done.load(Ordering::Relaxed) && started.elapsed() < RING_OUT_LIMIT {
                std::thread::sleep(Duration::from_millis(50));
            }
            // Naming all of `self` is what moves the stream in here to keep playing.
            drop(self);
        });
    }
}

/// Whether the splash still needs its output stream. An open WASAPI stream
/// keeps the audio engine awake and can hold off idle sleep, so it is closed
/// once the intro has rung out and reopened only for an audible exit.
pub(super) fn needs_stream(leaving: bool, quiet_exit: bool, intro_done: bool) -> bool {
    if leaving { !quiet_exit } else { !intro_done }
}

#[cfg(test)]
mod tests {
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
            };
            state.render(bank, &mut buffer(), 2, RATE, input);
            state.exit_pos.expect("the exit plays") / f64::from(bank.exit.sample_rate)
        };
        assert!(start(0.10) < f64::from(BUFFER_SECS) * 1.5);
        assert!(start(0.40) > 0.40);
    }

    #[test]
    fn the_stream_stays_open_only_while_something_can_still_be_heard() {
        assert!(needs_stream(false, false, false));
        assert!(!needs_stream(false, false, true));
        assert!(needs_stream(true, false, true));
        assert!(!needs_stream(true, true, false));
    }
}
