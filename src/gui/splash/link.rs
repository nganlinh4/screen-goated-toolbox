//! What the app and the splash's own thread tell each other.

use super::curtain::Curtain;
use eframe::egui;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub(super) enum Phase {
    Playing,
    /// The app must paint its interface; it is about to be seen.
    AwaitingInterface,
    Parting,
    Over,
}

pub(super) struct Link {
    pub curtain: Curtain,
    app: egui::Context,
    phase: AtomicU8,
    is_dark: AtomicBool,
    mood_requested: AtomicBool,
    interface_painted: AtomicBool,
    cancelled: AtomicBool,
    born: Instant,
    last_beat: AtomicU64,
}

impl Link {
    pub(super) fn new(curtain: Curtain, app: egui::Context, is_dark: bool) -> Self {
        Self {
            curtain,
            app,
            phase: AtomicU8::new(Phase::Playing as u8),
            is_dark: AtomicBool::new(is_dark),
            mood_requested: AtomicBool::new(false),
            interface_painted: AtomicBool::new(false),
            cancelled: AtomicBool::new(false),
            born: Instant::now(),
            last_beat: AtomicU64::new(0),
        }
    }

    pub(super) fn phase(&self) -> Phase {
        match self.phase.load(Ordering::Acquire) {
            0 => Phase::Playing,
            1 => Phase::AwaitingInterface,
            2 => Phase::Parting,
            _ => Phase::Over,
        }
    }

    /// Moves on to `phase`, never back, and wakes the app.
    pub(super) fn enter(&self, phase: Phase) {
        if self.phase.fetch_max(phase as u8, Ordering::AcqRel) < phase as u8 {
            self.app.request_repaint();
        }
    }

    pub(super) fn set_dark(&self, is_dark: bool) {
        self.is_dark.store(is_dark, Ordering::Release);
    }

    pub(super) fn is_dark(&self) -> bool {
        self.is_dark.load(Ordering::Acquire)
    }

    pub(super) fn request_mood(&self) {
        self.mood_requested.store(true, Ordering::Release);
        self.app.request_repaint();
    }

    pub(super) fn take_mood_request(&self) -> bool {
        self.mood_requested.swap(false, Ordering::AcqRel)
    }

    pub(super) fn report_interface(&self) {
        self.interface_painted.store(true, Ordering::Release);
    }

    pub(super) fn interface_painted(&self) -> bool {
        self.interface_painted.load(Ordering::Acquire)
    }

    /// Ends the splash at once and shows the app window.
    pub(super) fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
        self.curtain.lift();
    }

    pub(super) fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }

    /// The splash's thread calls this as it goes to show that it is not stuck.
    pub(super) fn beat(&self) {
        self.last_beat
            .store(self.born.elapsed().as_millis() as u64, Ordering::Release);
    }

    pub(super) fn silence(&self) -> Duration {
        let last = Duration::from_millis(self.last_beat.load(Ordering::Acquire));
        self.born.elapsed().saturating_sub(last)
    }
}
