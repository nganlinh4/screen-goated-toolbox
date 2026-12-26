//! Windows `HostOrbAudio` adapter wrapping WASAPI speech mic, `cpal` playback,
//! and the WebView2 orb window.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::Result;
use sgt_control_core::ear::RATE;
use sgt_control_core::host::HostOrbAudio;

use super::lifecycle;
use crate::overlay::computer_control::session::microphone::OpenMicrophone;
use crate::overlay::computer_control::session::mouth::Mouth;
use crate::overlay::computer_control::{notice, orb};
use crate::win_raii::lock_unpoisoned;

const CHECK_DEVICE_EVERY: Duration = Duration::from_secs(2);
const BETWEEN_ATTEMPTS: Duration = Duration::from_millis(500);
const MAX_BUFFERED_SAMPLES: usize = RATE as usize * 10;

/// Background WASAPI speech-category capture thread buffering 16 kHz mono PCM16.
pub(in crate::overlay::computer_control) struct Microphone {
    buffered: Arc<Mutex<Vec<i16>>>,
}

impl Microphone {
    pub(in crate::overlay::computer_control) fn start(stop: Arc<AtomicBool>) -> Self {
        let buffered = Arc::new(Mutex::new(Vec::new()));
        let queue = Arc::clone(&buffered);
        std::thread::spawn(move || keep_open(&queue, &stop));
        Self { buffered }
    }

    pub(in crate::overlay::computer_control) fn take(&self) -> Vec<i16> {
        std::mem::take(&mut *lock_unpoisoned(&self.buffered))
    }
}

/// Reopen the microphone whenever it is lost or another one is chosen.
fn keep_open(buffer: &Mutex<Vec<i16>>, stop: &AtomicBool) {
    let mut told = false;
    while !stop.load(Ordering::SeqCst) {
        let failure = match OpenMicrophone::open() {
            Ok(microphone) => {
                told = false;
                record(&microphone, buffer, stop).err()
            }
            Err(error) => {
                // A device that is just changing is often back in a moment.
                if !std::mem::replace(&mut told, true) {
                    std::thread::sleep(BETWEEN_ATTEMPTS);
                    if let Err(error) = OpenMicrophone::open() {
                        notice::microphone_unavailable(&error);
                    }
                }
                Some(error)
            }
        };
        if let Some(error) = failure {
            crate::log_info!("[Control] microphone: {error:#}");
            std::thread::sleep(BETWEEN_ATTEMPTS);
        }
    }
}

fn record(microphone: &OpenMicrophone, buffer: &Mutex<Vec<i16>>, stop: &AtomicBool) -> Result<()> {
    let mut sound = Vec::new();
    let mut checked = Instant::now();
    while !stop.load(Ordering::SeqCst) {
        microphone.read(&mut sound)?;
        if !sound.is_empty() {
            let mut buf = lock_unpoisoned(buffer);
            if buf.len() + sound.len() > MAX_BUFFERED_SAMPLES {
                let drop_n = (buf.len() + sound.len()) - MAX_BUFFERED_SAMPLES;
                let end = drop_n.min(buf.len());
                buf.drain(..end);
            }
            buf.append(&mut sound);
        }
        if checked.elapsed() >= CHECK_DEVICE_EVERY {
            checked = Instant::now();
            if microphone.is_outdated() {
                return Ok(());
            }
        }
    }
    Ok(())
}

pub(in crate::overlay::computer_control) struct WindowsHostOrbAudio {
    mic: Microphone,
    mic_enabled: AtomicBool,
    voice_enabled: AtomicBool,
    mouth: Mutex<Mouth>,
}

impl WindowsHostOrbAudio {
    pub(super) fn new(stop: Arc<AtomicBool>, voice_on: bool, ear_on: bool) -> Self {
        Self {
            mic: Microphone::start(stop),
            mic_enabled: AtomicBool::new(ear_on),
            voice_enabled: AtomicBool::new(voice_on),
            mouth: Mutex::new(Mouth::new()),
        }
    }

    pub(super) fn toggle_voice(&self) -> (bool, bool) {
        let voice = !self.voice_enabled.load(Ordering::SeqCst);
        self.voice_enabled.store(voice, Ordering::SeqCst);
        if !voice {
            lock_unpoisoned(&self.mouth).hush();
        }
        (voice, self.mic_enabled.load(Ordering::SeqCst))
    }

    pub(super) fn toggle_ear(&self) -> (bool, bool) {
        let ear = !self.mic_enabled.load(Ordering::SeqCst);
        self.mic_enabled.store(ear, Ordering::SeqCst);
        (self.voice_enabled.load(Ordering::SeqCst), ear)
    }
}

impl HostOrbAudio for WindowsHostOrbAudio {
    fn set_orb_state(&self, state: &str, _caption: Option<&str>) {
        match state {
            "listening" => lifecycle::resting(true),
            "idle" => lifecycle::resting(false),
            "thinking" => lifecycle::thinking(),
            "speaking" => lifecycle::responding(),
            "error" => lifecycle::set_error(),
            _ => lifecycle::resting(self.mic_enabled.load(Ordering::SeqCst)),
        }
    }

    fn play_pcm(&self, pcm16: &[i16], _sample_rate: u32) {
        if !self.voice_enabled.load(Ordering::SeqCst) || pcm16.is_empty() {
            return;
        }
        let mut bytes = Vec::with_capacity(pcm16.len() * 2);
        for &sample in pcm16 {
            bytes.extend_from_slice(&sample.to_le_bytes());
        }
        lock_unpoisoned(&self.mouth).speak(&bytes);
    }

    fn stop_playback(&self) {
        lock_unpoisoned(&self.mouth).hush();
    }

    fn finish_speech(&self) {
        lock_unpoisoned(&self.mouth).finish();
    }

    fn pause_speech(&self, paused: bool) {
        lock_unpoisoned(&self.mouth).pause(paused);
    }

    fn playback_loudness(&self) -> Option<f64> {
        let mut mouth = lock_unpoisoned(&self.mouth);
        mouth.maintain();
        mouth.loudness()
    }

    fn is_speaking(&self) -> bool {
        lock_unpoisoned(&self.mouth).is_speaking()
    }

    fn take_mic_pcm(&self) -> Vec<i16> {
        let mut mouth = lock_unpoisoned(&self.mouth);
        mouth.maintain();
        drop(mouth);
        let samples = self.mic.take();
        if self.mic_enabled.load(Ordering::SeqCst) {
            samples
        } else {
            Vec::new()
        }
    }

    fn set_mic_enabled(&self, enabled: bool) {
        self.mic_enabled.store(enabled, Ordering::SeqCst);
    }

    fn set_sound_level(&self, level: f32) {
        lifecycle::sound_level(level);
    }

    fn restore_home(&self) {
        orb::restore_home();
    }
}
