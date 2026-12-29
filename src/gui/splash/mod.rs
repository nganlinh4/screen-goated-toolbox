//! Animated pixel-art startup splash ("Syzygy Horizon"), played on the desktop itself.
//!
//! The desktop falls dark, an eclipse ignites in the middle of it, and a panorama opens
//! outward without a frame: its sky thins out into the windows behind it and its lake
//! breaks up into slivers. On dismissal a goat leaps for the water, and the wind parts
//! the whole scene around the app window, which has been waiting beneath.
//!
//! - `show` is the performance: clock, dismissal, moods, sound. `scene` and the modules
//!   it draws with turn a moment of it into premultiplied cells.
//! - `host` plays it on its own thread in a transparent window as large as the monitor;
//!   `placement` decides the size of a cell and where the scene lies, and `presenter`
//!   enlarges the cells through the desktop compositor.
//! - `curtain` keeps the app window cloaked until then, and [`SplashScreen`] is the
//!   app's end of the `link` to that thread. Whatever fails, the curtain lifts and the
//!   app is simply there.
//!
//! There are 5 randomized Night eclipse/aurora atmospheres and 5 randomized Day sunlit
//! ones.
//!
//! Third-party technique notices:
//! - Separate color + additive-light compositing, tiled multi-octave value noise,
//!   folded aurora curtains (`weather/aurora.js`), and silver-lined cumulus profile
//!   (`weather/clouds.js`) are adapted from `pixelfx` (MIT, Copyright (c) 2026 Patch;
//!   noise and holy-light stepping originally from Sprite Fusion, MIT, Copyright (c)
//!   2026 Hugo Duprez).

mod ambient;
mod audio;
mod aurora;
mod aurora_styles;
mod canvas;
mod curtain;
mod drag;
mod dusk;
mod eclipse;
mod goat;
mod host;
mod hud;
mod lake;
mod lake_grid;
mod link;
mod mood_switch;
mod noise;
mod outline;
mod palette;
mod palette_day;
mod perf;
mod pixel;
mod placement;
mod presenter;
mod scene;
mod scene_init;
mod show;
mod sky_day;
mod sparks;
mod stage_cache;
mod veil;
mod wordmark;

use curtain::Curtain;
use eframe::egui;
use link::{Link, Phase};
use std::sync::Arc;
use std::time::Duration;

/// The app looks after the splash this often while nothing else wakes it.
const CHECK_INTERVAL: Duration = Duration::from_millis(250);
/// A splash that has not drawn for this long is stuck, and the app shows itself.
const STUCK_AFTER: Duration = Duration::from_secs(4);
/// The app window is not kept waiting for a startup that takes longer than this.
const STARTUP_LIMIT: Duration = Duration::from_secs(12);
/// Frames until the interface painted beneath the scene has certainly been presented.
const INTERFACE_FRAMES: u32 = 1;

/// Warms the shared tiled fractal noise tables and embedded splash MP3 clips off the UI thread.
fn prewarm() {
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        crate::bg_thread::spawn(|| {
            let _ = canvas::shared();
            audio::prewarm();
        });
    });
}

/// The app's hold on the splash. Dropping it ends the splash and shows the app window.
pub struct SplashScreen {
    link: Arc<Link>,
    prompt: &'static str,
    playing: bool,
    interface_frames: u32,
}

pub enum SplashStatus {
    Ongoing,
    Finished,
}

impl SplashScreen {
    /// Takes the app window off the screen; to be called before it is first shown. `None`
    /// when Windows refuses that, and the app then starts without a splash.
    pub fn new(ctx: &egui::Context, ui_language: &str) -> Option<Self> {
        let curtain = Curtain::draw(unsafe { crate::gui::app::main_window_hwnd() })
            .inspect_err(|error| crate::log_info!("[Splash] skipped: {error}"))
            .ok()?;
        prewarm();
        let is_dark = ctx.global_style().visuals.dark_mode;
        Some(Self {
            link: Arc::new(Link::new(curtain, ctx.clone(), is_dark)),
            prompt: crate::gui::locale::LocaleText::get(ui_language)
                .shell
                .splash_click_to_continue,
            playing: false,
            interface_frames: 0,
        })
    }

    /// True until the splash is about to part, so the caller can skip rebuilding panels
    /// that nobody sees.
    pub fn covers_main_ui(&self) -> bool {
        self.link.phase() == Phase::Playing
    }

    /// True once after the user asked for the other theme from the splash.
    pub fn take_theme_request(&self) -> bool {
        self.link.take_mood_request()
    }

    /// Starts the splash once the app window has settled, then follows it to its end.
    pub fn update(&mut self, ctx: &egui::Context, app_settled: bool) -> SplashStatus {
        self.link.set_dark(ctx.global_style().visuals.dark_mode);
        if self.link.phase() == Phase::Over {
            return SplashStatus::Finished;
        }
        let patience = if self.playing {
            STUCK_AFTER
        } else {
            STARTUP_LIMIT
        };
        if self.link.silence() > patience {
            crate::log_info!("[Splash] given up after {patience:?} without a picture");
            return SplashStatus::Finished;
        }
        if !self.playing {
            if app_settled {
                self.playing = true;
                self.link.beat();
                start(self.link.clone(), self.prompt);
            } else {
                ctx.request_repaint();
            }
            return SplashStatus::Ongoing;
        }
        match self.link.phase() {
            Phase::AwaitingInterface => {
                self.interface_frames += 1;
                if self.interface_frames > INTERFACE_FRAMES {
                    self.link.report_interface();
                }
                ctx.request_repaint();
            }
            _ => {
                ctx.request_repaint_after(CHECK_INTERVAL);
            }
        }
        SplashStatus::Ongoing
    }
}

impl Drop for SplashScreen {
    fn drop(&mut self) {
        self.link.cancel();
    }
}

fn start(link: Arc<Link>, prompt: &'static str) {
    /// Brings the app back however the thread ends, by panic included.
    struct Finale(Arc<Link>);
    impl Drop for Finale {
        fn drop(&mut self) {
            self.0.curtain.lift();
            self.0.enter(Phase::Over);
        }
    }
    let finale = Finale(link);
    let thread = std::thread::Builder::new().name("splash".into());
    if let Err(error) = thread.spawn(move || {
        if let Err(error) = host::play(&finale.0, prompt) {
            crate::log_info!("[Splash] ended early: {error}");
        }
    }) {
        crate::log_info!("[Splash] could not start: {error}");
    }
}

#[cfg(test)]
mod stress_tests;
#[cfg(test)]
mod tests;
