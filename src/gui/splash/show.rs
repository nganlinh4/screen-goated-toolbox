//! The performance itself: clock, dismissal, moods, and sound. It knows nothing about
//! windows; the host passes in what happened and displays the resulting cells.

use super::audio::{self, SplashAudio};
use super::canvas::T_VEIL_SPAN;
use super::dusk::{blend_dusk, dusk};
use super::scene::{Stage, SyzygyScene};
use super::veil::T_VEIL_HOLD;
use super::{hud, palette};
use eframe::egui::Color32;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

const SETTLE_DURATION: f32 = 1.28;
const DISMISS_READY_TIME: f32 = 0.85;
const CHIP_READY_TIME: f32 = 0.70;
/// Lifetime of the exit, until the last sparks have faded; its sound rings on.
const EXIT_DURATION: f32 = 0.96;
/// The veil has all but cleared by now, so what lies beneath takes the pointer again.
const EXIT_INPUT_RELEASE: f32 = T_VEIL_SPAN * 0.74;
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
    /// The app window beneath has been uncloaked after the closed frame was presented.
    pub window_revealed: bool,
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
    audio_opening: Arc<AtomicBool>,
    exit_audio_requested: bool,
    theme_seq: u32,
    theme_switched_at: Option<f32>,
    theme_audio_requested_seq: u32,
    has_sound: bool,
}

impl Show {
    pub(super) fn new(stage: Stage, is_dark: bool, palette_seed: u64) -> Self {
        let pal = palette::pick(is_dark, palette_seed);
        crate::log_info!("[Splash] atmosphere: {}", pal.name);
        let mut scene = SyzygyScene::new(pal, stage, false);
        scene.prewarm_veil();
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
            scene,
            stage,
            audio: Arc::new(Mutex::new(None)),
            audio_opening: Arc::new(AtomicBool::new(false)),
            exit_audio_requested: false,
            theme_seq: 0,
            theme_switched_at: None,
            theme_audio_requested_seq: 0,
            has_sound: false,
        }
    }

    /// Opens the speakers for a show that is about to be watched.
    pub(super) fn with_sound(mut self) -> Self {
        self.has_sound = true;
        self.audio_opening.store(true, Ordering::Release);
        SplashAudio::open_in_background(self.audio.clone(), self.audio_opening.clone());
        self
    }

    /// Advances the show and renders its next picture.
    pub(super) fn frame(&mut self, cue: &Cue) -> Act {
        let dt = advance_clock(cue.now, &mut self.last_frame_at);
        self.t += dt;
        if let Some(elapsed) = &mut self.exit_elapsed {
            *elapsed += dt;
            if !cue.window_revealed {
                *elapsed = elapsed.min(T_VEIL_HOLD);
            }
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
        self.scene.poll_veil();
        self.scene.advance(self.t, self.exit_elapsed);
        self.scene.render(self.t, self.exit_elapsed);
        self.drive_audio();

        match self.exit_elapsed {
            Some(e) => Act::Parting {
                window_hidden: e >= self.scene.close_span(),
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
        if is_dark == self.is_dark || self.awaiting_since.is_some() || self.exit_elapsed.is_some() {
            return;
        }
        self.is_dark = is_dark;
        self.theme_seq = self.theme_seq.wrapping_add(1);
        if self.theme_seq == u32::MAX {
            self.theme_seq = 1;
        }
        self.theme_switched_at = Some(self.t);
        self.palette_seed = self
            .palette_seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        let pal = palette::pick(is_dark, self.palette_seed);
        crate::log_info!("[Splash] atmosphere: {}", pal.name);
        self.scene.switch_mood(pal, self.t);
        self.scene.prewarm_veil();
    }

    /// The intro is over and nothing has asked the show to end.
    pub(super) fn is_settled(&self) -> bool {
        self.t >= SETTLE_DURATION + 0.35
            && self.exit_elapsed.is_none()
            && self.awaiting_since.is_none()
            && !self.scene.is_switching()
    }

    /// True once the settled scene already covers the whole app window without closing.
    pub(super) fn covers_window_while_settled(&self) -> bool {
        self.t >= SETTLE_DURATION && self.scene.close_span() == 0.0
    }

    pub(super) fn take_mood_request(&mut self) -> bool {
        std::mem::take(&mut self.mood_requested)
    }

    pub(super) fn pixels(&self) -> &[Color32] {
        self.scene.pixels()
    }

    /// The shade to lay over the whole monitor behind the scene, premultiplied.
    pub(super) fn dusk(&self) -> Color32 {
        let target = dusk(self.scene.palette(), self.t, self.exit_elapsed);
        if let Some((from_pal, u)) = self.scene.mood_blend(self.t) {
            blend_dusk(dusk(from_pal, self.t, self.exit_elapsed), target, u)
        } else {
            target
        }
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
            state.theme_seq = self.theme_seq;
            state.theme_elapsed = self.theme_switched_at.map(|at| (self.t - at).max(0.0));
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
                if !audio::needs_stream(leaving, self.quiet, audio.intro_done(self.theme_seq))
                    && let Some(retired) = slot.take()
                {
                    crate::bg_thread::spawn(move || drop(retired));
                }
                self.exit_audio_requested |= leaving;
                self.theme_audio_requested_seq = self.theme_audio_requested_seq.max(self.theme_seq);
            }
            None if self.has_sound && !self.audio_opening.load(Ordering::Acquire) => {
                let need_exit = leaving && !self.quiet && !self.exit_audio_requested;
                let need_theme = !leaving
                    && self.theme_seq > self.theme_audio_requested_seq
                    && self.theme_switched_at.is_some_and(|at| self.t - at < 3.0);
                if (need_exit || need_theme) && !self.audio_opening.swap(true, Ordering::AcqRel) {
                    self.exit_audio_requested |= need_exit;
                    self.theme_audio_requested_seq = self.theme_seq;
                    drop(slot);
                    SplashAudio::open_in_background(self.audio.clone(), self.audio_opening.clone());
                }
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
