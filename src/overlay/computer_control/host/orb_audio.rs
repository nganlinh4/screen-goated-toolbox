//! Windows `HostOrbAudio` adapter wrapping WASAPI speech mic, `cpal` playback,
//! and the WebView2 orb window.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::Result;
use sgt_control_core::ear::RATE;
use sgt_control_core::host::HostOrbAudio;

use super::{SessionMode, lifecycle};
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
    worker: Mutex<Option<std::thread::JoinHandle<()>>>,
}

impl Microphone {
    pub(in crate::overlay::computer_control) fn start(stop: Arc<AtomicBool>) -> Self {
        let buffered = Arc::new(Mutex::new(Vec::new()));
        let queue = Arc::clone(&buffered);
        let worker = std::thread::spawn(move || keep_open(&queue, &stop));
        Self {
            buffered,
            worker: Mutex::new(Some(worker)),
        }
    }

    fn join(&self) {
        if let Some(worker) = lock_unpoisoned(&self.worker).take() {
            let _ = worker.join();
        }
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
                    if stop.load(Ordering::SeqCst) {
                        return;
                    }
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
    devices: Option<VoiceDevices>,
}

struct VoiceDevices {
    mic: Microphone,
    mic_enabled: AtomicBool,
    voice_enabled: AtomicBool,
    mouth: Mutex<Mouth>,
}

impl WindowsHostOrbAudio {
    pub(super) fn new(stop: Arc<AtomicBool>, mode: SessionMode) -> Self {
        Self::with_devices(mode, || VoiceDevices {
            mic: Microphone::start(stop),
            mic_enabled: AtomicBool::new(true),
            voice_enabled: AtomicBool::new(true),
            mouth: Mutex::new(Mouth::new()),
        })
    }

    fn with_devices(mode: SessionMode, open: impl FnOnce() -> VoiceDevices) -> Self {
        Self {
            devices: (mode == SessionMode::Voice).then(open),
        }
    }

    /// The previous voice session must release WASAPI before the next session
    /// can be offered. Called off the UI thread after signalling stop.
    pub(super) fn wait_for_microphone(&self) {
        if let Some(devices) = &self.devices {
            devices.mic.join();
        }
    }

    pub(super) fn toggle_voice(&self) -> Option<(bool, bool)> {
        let devices = self.devices.as_ref()?;
        let voice = !devices.voice_enabled.load(Ordering::SeqCst);
        devices.voice_enabled.store(voice, Ordering::SeqCst);
        if !voice {
            lock_unpoisoned(&devices.mouth).hush();
        }
        Some((voice, devices.mic_enabled.load(Ordering::SeqCst)))
    }

    pub(super) fn toggle_ear(&self) -> Option<(bool, bool)> {
        let devices = self.devices.as_ref()?;
        let ear = !devices.mic_enabled.load(Ordering::SeqCst);
        devices.mic_enabled.store(ear, Ordering::SeqCst);
        Some((devices.voice_enabled.load(Ordering::SeqCst), ear))
    }
}

impl HostOrbAudio for WindowsHostOrbAudio {
    fn set_orb_state(&self, state: &str, _caption: Option<&str>) {
        match state {
            "listening" => lifecycle::resting(self.devices.is_some()),
            "idle" => lifecycle::resting(false),
            "thinking" => lifecycle::thinking(),
            "speaking" => lifecycle::responding(),
            "error" => lifecycle::set_error(),
            _ => lifecycle::resting(
                self.devices
                    .as_ref()
                    .is_some_and(|d| d.mic_enabled.load(Ordering::SeqCst)),
            ),
        }
    }

    fn play_pcm(&self, pcm16: &[i16], _sample_rate: u32) {
        let Some(devices) = &self.devices else { return };
        if !devices.voice_enabled.load(Ordering::SeqCst) || pcm16.is_empty() {
            return;
        }
        let mut bytes = Vec::with_capacity(pcm16.len() * 2);
        for &sample in pcm16 {
            bytes.extend_from_slice(&sample.to_le_bytes());
        }
        lock_unpoisoned(&devices.mouth).speak(&bytes);
    }

    fn stop_playback(&self) {
        if let Some(devices) = &self.devices {
            lock_unpoisoned(&devices.mouth).hush();
        }
    }

    fn finish_speech(&self) {
        if let Some(devices) = &self.devices {
            lock_unpoisoned(&devices.mouth).finish();
        }
    }

    fn pause_speech(&self, paused: bool) {
        if let Some(devices) = &self.devices {
            lock_unpoisoned(&devices.mouth).pause(paused);
        }
    }

    fn playback_loudness(&self) -> Option<f64> {
        let mut mouth = lock_unpoisoned(&self.devices.as_ref()?.mouth);
        mouth.maintain();
        mouth.loudness()
    }

    fn is_speaking(&self) -> bool {
        self.devices
            .as_ref()
            .is_some_and(|d| lock_unpoisoned(&d.mouth).is_speaking())
    }

    fn take_mic_pcm(&self) -> Vec<i16> {
        let Some(devices) = &self.devices else {
            return Vec::new();
        };
        lock_unpoisoned(&devices.mouth).maintain();
        let samples = devices.mic.take();
        if devices.mic_enabled.load(Ordering::SeqCst) {
            samples
        } else {
            Vec::new()
        }
    }

    fn set_mic_enabled(&self, enabled: bool) {
        if let Some(devices) = &self.devices {
            devices.mic_enabled.store(enabled, Ordering::SeqCst);
        }
    }

    fn set_sound_level(&self, level: f32) {
        lifecycle::sound_level(level);
    }

    fn restore_home(&self) {
        orb::restore_home();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_only_never_opens_devices_or_allows_a_late_switch_to_enable_them() {
        for mode in [SessionMode::TextOnly, SessionMode::GuiOnly] {
            let inputs = mode.inputs(String::new());
            assert!(inputs.text_only && !inputs.mic_enabled && !inputs.voice_enabled);
            let audio = WindowsHostOrbAudio::with_devices(mode, || panic!("opened audio devices"));
            audio.set_mic_enabled(true);
            assert_eq!(audio.toggle_ear(), None);
            assert_eq!(audio.toggle_voice(), None);
            assert!(audio.take_mic_pcm().is_empty());
            audio.play_pcm(&[1; 64], 24_000);
            audio.pause_speech(false);
            audio.finish_speech();
            assert!(!audio.is_speaking());
            assert_eq!(audio.playback_loudness(), None);
            audio.stop_playback();
            audio.wait_for_microphone();
            assert!(audio.devices.is_none());
        }
    }

    #[test]
    fn voice_starts_with_both_switches_on() {
        let inputs = SessionMode::Voice.inputs("voice".into());
        assert!(!inputs.text_only && inputs.mic_enabled && inputs.voice_enabled);
        assert_eq!(inputs.voice, "voice");
    }
}
