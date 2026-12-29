//! Embedded stereo splash audio playback decoded from the pre-rendered MP3 assets.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

const INTRO_NIGHT_MP3: &[u8] = include_bytes!("../../../assets/splash/intro_night.mp3");
const INTRO_DAY_MP3: &[u8] = include_bytes!("../../../assets/splash/intro_day.mp3");
const EXIT_MP3: &[u8] = include_bytes!("../../../assets/splash/exit.mp3");

const INTRO_GAIN: f32 = 0.26;
const EXIT_GAIN: f32 = 0.24;
/// Fade duration applied to a still-playing intro clip when dismissal starts early.
const EXIT_DUCK_SECS: f32 = 0.22;
/// Crossfade duration applied to a still-playing intro clip when switching theme.
const THEME_DUCK_SECS: f32 = 0.14;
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
    let (frames, sample_rate) = crate::mp3_decode::decode_mp3_f32_stereo(bytes).ok()?;
    Some(StereoClip {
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
    pub theme_seq: u32,
    pub theme_elapsed: Option<f32>,
}

#[derive(Clone, Copy, Default)]
struct Inputs {
    intro_active: bool,
    physics_t: f32,
    exit_t: Option<f32>,
    is_dark: bool,
    theme_seq: u32,
    theme_elapsed: Option<f32>,
}

const MAX_FADING_INTROS: usize = 4;

struct RenderState {
    intro_pos: Option<f64>,
    intro_dark: bool,
    intro_duck: f32,
    intro_fade_in_frames: u32,
    intro_finished: bool,
    played_theme_seq: u32,
    fading_intros: [Option<(f64, bool, f32)>; MAX_FADING_INTROS],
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
            intro_fade_in_frames: 0,
            intro_finished: false,
            played_theme_seq: 0,
            fading_intros: [None; MAX_FADING_INTROS],
            exit_pos: None,
            exit_finished: false,
            startup_frames: 0,
            last: Inputs::default(),
        }
    }
}

impl RenderState {
    fn queue_fade(&mut self, pos: f64, dark: bool, gain: f32) {
        if let Some(slot) = self.fading_intros.iter_mut().find(|s| s.is_none()) {
            *slot = Some((pos, dark, gain));
            return;
        }
        let mut quietest = 0;
        let mut lowest = f32::INFINITY;
        for (idx, slot) in self.fading_intros.iter().enumerate() {
            let g = slot.map_or(0.0, |(_, _, g)| g);
            if g < lowest {
                lowest = g;
                quietest = idx;
            }
        }
        self.fading_intros[quietest] = Some((pos, dark, gain));
    }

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
        let fade_frames = (sample_rate * FADE_IN_SECS).max(1.0) as u32;
        if input.intro_active && input.theme_seq != self.played_theme_seq {
            if let Some(old_pos) = self.intro_pos {
                let old_clip = bank.intro(self.intro_dark);
                let in_k = (self.intro_fade_in_frames as f32 / fade_frames as f32).min(1.0);
                let eff_gain = self.intro_duck * in_k;
                if !old_clip.is_exhausted(old_pos) && eff_gain > 0.001 {
                    self.queue_fade(old_pos, self.intro_dark, eff_gain);
                }
            }
            self.played_theme_seq = input.theme_seq;
            self.intro_dark = input.is_dark;
            self.intro_duck = 1.0;
            self.intro_fade_in_frames = 0;
            self.intro_finished = false;
            let elapsed = input.theme_elapsed.unwrap_or(0.0);
            let skipped = if elapsed < EXIT_SLACK_SECS {
                0.0
            } else {
                elapsed
            };
            self.intro_pos = Some(bank.intro(self.intro_dark).frame_at_secs(skipped));
        } else if input.intro_active && self.intro_pos.is_none() {
            self.intro_dark = input.is_dark;
            self.intro_fade_in_frames = 0;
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
        let theme_duck_step = 1.0 / (sample_rate * THEME_DUCK_SECS).max(1.0);
        let startup_fade = u64::from(fade_frames);
        let inv_fade = 1.0 / fade_frames as f32;

        for frame in data.chunks_mut(channels) {
            let mut left = 0.0_f32;
            let mut right = 0.0_f32;
            if self.exit_pos.is_some() {
                self.intro_duck = (self.intro_duck - duck_step).max(0.0);
            }
            for slot in &mut self.fading_intros {
                if let Some((pos, dark, gain)) = slot {
                    let old_clip = bank.intro(*dark);
                    if !old_clip.is_exhausted(*pos) && *gain > 0.0 {
                        let [l, r] = old_clip.sample(*pos);
                        let g = INTRO_GAIN * *gain;
                        left += l * g;
                        right += r * g;
                        *pos += f64::from(old_clip.sample_rate) / f64::from(sample_rate);
                        *gain = (*gain - theme_duck_step).max(0.0);
                    } else {
                        *slot = None;
                    }
                }
            }
            if let Some(pos) = &mut self.intro_pos
                && !intro_clip.is_exhausted(*pos)
            {
                let in_ramp = if self.intro_fade_in_frames < fade_frames {
                    let r = self.intro_fade_in_frames as f32 * inv_fade;
                    self.intro_fade_in_frames += 1;
                    r
                } else {
                    1.0
                };
                let [l, r] = intro_clip.sample(*pos);
                let g = INTRO_GAIN * self.intro_duck * in_ramp;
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

            let ramp = if self.startup_frames < startup_fade {
                self.startup_frames as f32 * inv_fade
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
            self.intro_finished = (intro_clip.is_exhausted(pos) || self.intro_duck <= 0.0)
                && self.fading_intros.iter().all(Option::is_none);
        }
        self.exit_finished = self.exit_pos.is_some_and(|pos| bank.exit.is_exhausted(pos));
    }
}

pub struct SplashAudio {
    _stream: cpal::Stream,
    pub state: Arc<Mutex<SharedAudioState>>,
    intro_done_seq: Arc<AtomicU32>,
    exit_done: Arc<AtomicBool>,
}

struct OpeningGuard(Arc<AtomicBool>);

impl Drop for OpeningGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

impl SplashAudio {
    pub fn new() -> Option<Self> {
        let bank = clips()?;
        let host = cpal::default_host();
        let device = host.default_output_device()?;
        let config = device.default_output_config().ok()?;

        let state = Arc::new(Mutex::new(SharedAudioState::default()));
        let state_clone = Arc::clone(&state);
        let intro_done_seq = Arc::new(AtomicU32::new(u32::MAX));
        let intro_done_seq_clone = Arc::clone(&intro_done_seq);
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
                            theme_seq: lock.theme_seq,
                            theme_elapsed: lock.theme_elapsed,
                        };
                    }
                    let input = renderer.last;
                    renderer.render(bank, data, channels, sample_rate, input);
                    if renderer.exit_finished {
                        exit_done_clone.store(true, Ordering::Relaxed);
                    }
                    if renderer.intro_finished && renderer.intro_pos.is_some() {
                        intro_done_seq_clone.store(renderer.played_theme_seq, Ordering::Release);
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
            intro_done_seq,
            exit_done,
        })
    }

    /// Opens the output stream off the UI thread and stores it in `slot`.
    pub fn open_in_background(slot: Arc<Mutex<Option<Self>>>, opening: Arc<AtomicBool>) {
        crate::bg_thread::spawn(move || {
            let _guard = OpeningGuard(opening);
            if let Some(audio) = Self::new()
                && let Ok(mut lock) = slot.lock()
            {
                *lock = Some(audio);
            }
        });
    }

    pub fn intro_done(&self, expected_seq: u32) -> bool {
        self.intro_done_seq.load(Ordering::Acquire) == expected_seq
    }

    /// Lets the exit ring out on its own, then closes the stream.
    pub fn ring_out(self) {
        crate::bg_thread::spawn(move || {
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
#[path = "audio_tests.rs"]
mod tests;
