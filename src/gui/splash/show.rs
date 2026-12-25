//! The performance itself: clock, dismissal, moods, and sound. It knows nothing about
//! windows; the host passes in what happened and displays the resulting cells.

use super::audio::{self, SplashAudio};
use super::canvas::{T_VEIL_DELAY, T_VEIL_SPAN};
use super::dusk::dusk;
use super::scene::{CLOSE_SPAN, Stage, SyzygyScene};
use super::{hud, palette};
use eframe::egui::Color32;
use std::sync::{Arc, Mutex};

const SETTLE_DURATION: f32 = 1.28;
const DISMISS_READY_TIME: f32 = 0.85;
const CHIP_READY_TIME: f32 = 0.70;
/// Lifetime of the exit, until the last sparks have faded; its sound rings on.
const EXIT_DURATION: f32 = 0.96;
/// The veil has all but cleared by now, so what lies beneath takes the pointer again.
const EXIT_INPUT_RELEASE: f32 = T_VEIL_DELAY + T_VEIL_SPAN * 0.70;
/// Upper bound on a single animation step so one startup or DWM stall stretches
/// rather than skipping past the `0.30 s` ignition beat.
const MAX_FRAME_DT: f64 = 0.04;
/// How long the veil waits for the interface beneath to have painted itself.
const INTERFACE_WAIT: f64 = 0.50;
/// A splash left behind other windows exits quietly after this long.
const AUTO_EXIT_DELAY: f64 = 4.0;
/// Seconds without user input before even a focused splash leaves.
const UNATTENDED_EXIT_DELAY: f64 = 30.0;

/// What happened since the previous frame.
pub(super) struct Cue {
    pub now: f64,
    pub is_dark: bool,
    pub focused: bool,
    /// Pointer position in canvas cells.
    pub pointer: Option<(i32, i32)>,
    pub clicked: bool,
    /// A dismissing key, or a request to close the window.
    pub dismissed: bool,
    /// Any sign of the user.
    pub active: bool,
    /// The interface beneath has painted since the show asked for it.
    pub interface_painted: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Act {
    Playing,
    /// Dismissed; the interface beneath must paint itself before the veil parts.
    AwaitingInterface,
    Parting {
        /// The scene covers the app window whole, so it may be put there.
        window_hidden: bool,
        /// The pointer now belongs to what lies beneath.
        pointer_released: bool,
    },
    Over,
}

pub(super) struct Show {
    t: f32,
    exit_elapsed: Option<f32>,
    last_frame_at: Option<f64>,
    awaiting_since: Option<f64>,
    dismiss_requested: bool,
    background_since: Option<f64>,
    last_activity_at: Option<f64>,
    quiet: bool,
    is_dark: bool,
    mood_requested: bool,
    palette_seed: u64,
    scene: SyzygyScene,
    stage: Stage,
    audio: Arc<Mutex<Option<SplashAudio>>>,
    exit_audio_requested: bool,
    has_sound: bool,
}

impl Show {
    pub(super) fn new(stage: Stage, is_dark: bool, palette_seed: u64) -> Self {
        let pal = palette::pick(is_dark, palette_seed);
        crate::log_info!("[Splash] atmosphere: {}", pal.name);
        Self {
            t: 0.0,
            exit_elapsed: None,
            last_frame_at: None,
            awaiting_since: None,
            dismiss_requested: false,
            background_since: None,
            last_activity_at: None,
            quiet: false,
            is_dark,
            mood_requested: false,
            palette_seed,
            scene: SyzygyScene::new(pal, stage, false),
            stage,
            audio: Arc::new(Mutex::new(None)),
            exit_audio_requested: false,
            has_sound: false,
        }
    }

    /// Opens the speakers for a show that is about to be watched.
    pub(super) fn with_sound(mut self) -> Self {
        self.has_sound = true;
        SplashAudio::open_in_background(self.audio.clone());
        self
    }

    /// Advances the show and renders its next picture.
    pub(super) fn frame(&mut self, cue: &Cue) -> Act {
        let dt = advance_clock(cue.now, &mut self.last_frame_at);
        self.t += dt;
        if let Some(elapsed) = &mut self.exit_elapsed {
            *elapsed += dt;
        }
        let on_chip = self.t > CHIP_READY_TIME
            && cue
                .pointer
                .is_some_and(|(x, y)| hud::chip_contains(self.stage.w, x, y));
        if self.exit_elapsed.is_none() {
            self.mood_requested |= cue.clicked && on_chip;
            self.consider_leaving(cue, on_chip);
        }
        if self.exit_elapsed.is_some_and(|e| e > EXIT_DURATION) {
            self.finish_audio();
            return Act::Over;
        }

        self.follow_theme(cue.is_dark);
        self.scene.set_chip_hovered(on_chip);
        if self.t >= SETTLE_DURATION {
            self.scene.ensure_veil_map();
        }
        self.scene.advance(self.t, self.exit_elapsed);
        self.scene.render(self.t, self.exit_elapsed);
        self.drive_audio();

        match self.exit_elapsed {
            Some(e) => Act::Parting {
                window_hidden: e >= CLOSE_SPAN,
                pointer_released: e >= EXIT_INPUT_RELEASE,
            },
            None if self.awaiting_since.is_some() => Act::AwaitingInterface,
            None => Act::Playing,
        }
    }

    fn consider_leaving(&mut self, cue: &Cue, on_chip: bool) {
        let asked = cue.dismissed || (cue.clicked && !on_chip);
        let dismissed = dismissal_due(asked, self.t, &mut self.dismiss_requested);
        let abandoned = background_exit_due(cue.focused, cue.now, &mut self.background_since)
            | unattended_exit_due(cue.active, cue.now, &mut self.last_activity_at);
        if self.awaiting_since.is_none() {
            let quiet = !dismissed && abandoned && self.t >= SETTLE_DURATION;
            if dismissed || quiet {
                self.awaiting_since = Some(cue.now);
                self.quiet = quiet;
            }
        } else if cue.interface_painted
            || self
                .awaiting_since
                .is_some_and(|since| cue.now - since >= INTERFACE_WAIT)
        {
            self.exit_elapsed = Some(0.0);
        }
    }

    fn follow_theme(&mut self, is_dark: bool) {
        if is_dark == self.is_dark {
            return;
        }
        self.is_dark = is_dark;
        self.palette_seed = self
            .palette_seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        let pal = palette::pick(is_dark, self.palette_seed);
        crate::log_info!("[Splash] atmosphere: {}", pal.name);
        self.scene.switch_mood(pal, self.t);
    }

    /// The intro is over and nothing has asked the show to end.
    pub(super) fn is_settled(&self) -> bool {
        self.t >= SETTLE_DURATION + 0.35 && self.exit_elapsed.is_none()
    }

    pub(super) fn take_mood_request(&mut self) -> bool {
        std::mem::take(&mut self.mood_requested)
    }

    pub(super) fn pixels(&self) -> &[Color32] {
        self.scene.pixels()
    }

    /// The shade to lay over the whole monitor behind the scene, premultiplied.
    pub(super) fn dusk(&self) -> Color32 {
        dusk(self.scene.palette(), self.t, self.exit_elapsed)
    }

    pub(super) fn chip_hovered(&self) -> bool {
        self.scene.chip_hovered()
    }

    fn drive_audio(&mut self) {
        if let Ok(mut slot) = self.audio.try_lock()
            && let Some(audio) = slot.as_mut()
            && let Ok(mut state) = audio.state.try_lock()
        {
            state.intro_active = true;
            state.physics_t = self.t;
            state.exit_t = self.exit_elapsed.filter(|_| !self.quiet);
            state.is_dark = self.is_dark;
        }
        self.sync_audio_stream();
    }

    fn finish_audio(&self) {
        if !self.quiet
            && let Ok(mut slot) = self.audio.lock()
            && let Some(audio) = slot.take()
        {
            audio.ring_out();
        }
    }

    fn sync_audio_stream(&mut self) {
        // Speakers take a moment to open, so that starts with the dismissal itself.
        let leaving = self.awaiting_since.is_some();
        let Ok(mut slot) = self.audio.try_lock() else {
            return;
        };
        match slot.as_ref() {
            Some(audio) => {
                if !audio::needs_stream(leaving, self.quiet, audio.intro_done())
                    && let Some(retired) = slot.take()
                {
                    std::thread::spawn(move || drop(retired));
                }
                self.exit_audio_requested |= leaving;
            }
            None if self.has_sound && leaving && !self.quiet && !self.exit_audio_requested => {
                self.exit_audio_requested = true;
                drop(slot);
                SplashAudio::open_in_background(self.audio.clone());
            }
            None => {}
        }
    }
}

/// A click or key during the intro is remembered and honoured once the title stands.
fn dismissal_due(asked: bool, t: f32, requested: &mut bool) -> bool {
    *requested |= asked;
    *requested && t >= DISMISS_READY_TIME
}

fn advance_clock(now: f64, last_frame_at: &mut Option<f64>) -> f32 {
    let last = last_frame_at.replace(now).unwrap_or(now);
    (now - last).clamp(0.0, MAX_FRAME_DT) as f32
}

fn background_exit_due(focused: bool, now: f64, background_since: &mut Option<f64>) -> bool {
    if focused {
        *background_since = None;
        return false;
    }
    let since = *background_since.get_or_insert(now);
    now - since >= AUTO_EXIT_DELAY
}

fn unattended_exit_due(active: bool, now: f64, last_activity_at: &mut Option<f64>) -> bool {
    if active {
        *last_activity_at = Some(now);
        return false;
    }
    let since = *last_activity_at.get_or_insert(now);
    now - since >= UNATTENDED_EXIT_DELAY
}

#[cfg(test)]
#[path = "show_tests.rs"]
mod tests;
