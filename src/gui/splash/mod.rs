//! Animated pixel-art startup splash ("Syzygy Horizon").
//!
//! Renders a fixed-height (`180` px) aspect-adaptive panoramic CPU framebuffer
//! (`250x180` at exact 1:4 scale for the default `1000x720` window, widening up to
//! `720x180` on maximized ultrawide displays without cropping vertically) with 5 randomized Night eclipse/aurora atmospheres and 5 randomized Day
//! sunlit atmospheres, a centered rolling-swell moonglade/sunglade, sculpted `SGT`
//! equatorial flare engraving, 120 Hz fixed-step curl-wind particles, a goat on a crag
//! that leaps over the wordmark on dismissal, and a domain-warped wind-parted horizon
//! veil exit directly over the live UI.
//!
//! Third-party technique notices:
//! - Separate color + additive-light compositing, tiled multi-octave value noise,
//!   folded aurora curtains (`weather/aurora.js`), and silver-lined cumulus profile
//!   (`weather/clouds.js`) are adapted from `pixelfx` (MIT, Copyright (c) 2026 Patch;
//!   noise and holy-light stepping originally from Sprite Fusion, MIT, Copyright (c)
//!   2026 Hugo Duprez).

mod audio;
mod aurora;
mod canvas;
mod eclipse;
mod goat;
mod hud;
mod lake;
mod mood_switch;
mod palette;
mod palette_day;
mod pixel;
mod scene;
mod scene_init;
mod sky_day;
mod sparks;
mod veil;
mod wordmark;

use audio::SplashAudio;
use canvas::{H, MAX_W, MIN_W, T_VEIL_DELAY, T_VEIL_SPAN};
use eframe::egui::{self, Color32, Pos2, Rect, Vec2};
use hud::{CHIP_SIZE, CHIP_X0, CHIP_Y0};
use scene::SyzygyScene;
use std::cell::RefCell;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const SETTLE_DURATION: f32 = 1.28;
const CLICK_READY_TIME: f32 = 0.85;
const CHIP_READY_TIME: f32 = 0.70;
/// Lifetime of the exit, long enough for its sound to ring out.
const EXIT_DURATION: f32 = 0.96;
/// The veil has all but cleared by now, so the interface beneath takes input again.
const EXIT_INPUT_RELEASE: f32 = T_VEIL_DELAY + T_VEIL_SPAN * 0.70;
const DISMISS_KEYS: [egui::Key; 3] = [egui::Key::Space, egui::Key::Enter, egui::Key::Escape];
/// Upper bound on a single animation step so one startup or DWM stall stretches
/// rather than skipping past the `0.30 s` ignition beat.
const MAX_FRAME_DT: f64 = 0.04;
/// An assembled splash left behind other windows exits quietly after this long.
const AUTO_EXIT_DELAY: f64 = 10.0;
/// Seconds without user input after arming before even a focused splash leaves.
const UNATTENDED_EXIT_DELAY: f64 = 30.0;
/// Paces active intro/exit under `PresentMode::AutoNoVsync` so DX12 flip queues
/// are not flooded with hundreds of back-to-back startup frames.
const ACTIVE_FRAME_INTERVAL: Duration = Duration::from_millis(8);
/// Steady drift pacing once settled into the calm aurora/lake loop.
const IDLE_FRAME_INTERVAL: Duration = Duration::from_millis(16);

/// Warms the shared tiled fractal noise tables and embedded splash MP3 clips off the UI thread.
pub fn prewarm() {
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        std::thread::spawn(|| {
            let _ = canvas::shared();
            audio::prewarm();
        });
    });
}

pub struct SplashScreen {
    anim_t: f32,
    exit_elapsed: Option<f32>,
    last_frame_at: Option<f64>,
    last_activity_at: Option<f64>,
    dismiss_requested: bool,
    prompt: &'static str,
    background_since: Option<f64>,
    quiet_exit: bool,
    is_dark: bool,
    audio: Arc<Mutex<Option<SplashAudio>>>,
    exit_audio_requested: bool,
    palette_seed: u64,
    scene: RefCell<SyzygyScene>,
    pixel_tex: RefCell<Option<egui::TextureHandle>>,
}

pub enum SplashStatus {
    Ongoing,
    Finished,
}

impl SplashScreen {
    pub fn new(ctx: &egui::Context, ui_language: &str) -> Self {
        let shell = crate::gui::locale::LocaleText::get(ui_language).shell;
        let is_dark = ctx.global_style().visuals.dark_mode;
        let palette_seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0x9E37_79B9_7F4A_7C15);
        let pal = palette::pick(is_dark, palette_seed);
        crate::log_info!("[Splash] atmosphere: {}", pal.name);
        let initial_w = canvas_layout(viewport_size(ctx)).width;
        let audio = Arc::new(Mutex::new(None));
        SplashAudio::open_in_background(audio.clone());

        Self {
            anim_t: 0.0,
            exit_elapsed: None,
            last_frame_at: None,
            last_activity_at: None,
            dismiss_requested: false,
            prompt: shell.splash_click_to_continue,
            background_since: None,
            quiet_exit: false,
            is_dark,
            audio,
            exit_audio_requested: false,
            palette_seed,
            scene: RefCell::new(SyzygyScene::new(pal, initial_w, false)),
            pixel_tex: RefCell::new(None),
        }
    }

    /// True while the splash fills the entire viewport opaquely so the caller can
    /// skip rebuilding hidden main-window panels until the exit begins.
    pub fn covers_main_ui(&self) -> bool {
        self.exit_elapsed.is_none()
    }

    pub fn update(&mut self, ctx: &egui::Context, ready_to_animate: bool) -> SplashStatus {
        self.is_dark = ctx.global_style().visuals.dark_mode;
        let now = ctx.input(|i| i.time);
        let dt = advance_clock(ready_to_animate, now, &mut self.last_frame_at);
        let armed = self.last_frame_at.is_some();

        self.anim_t += dt;
        if let Some(elapsed) = &mut self.exit_elapsed {
            *elapsed += dt;
        }
        let t_abs = self.anim_t;

        let layout = canvas_layout(viewport_size(ctx));
        let on_chip = ctx
            .input(|i| i.pointer.latest_pos())
            .is_some_and(|p| layout.chip.expand(8.0).contains(p));
        if armed && self.exit_elapsed.is_none() {
            let clicked = ctx.input(|i| i.pointer.any_click());
            let asked =
                dismiss_key_pressed(ctx) || (clicked && !(on_chip && t_abs > CHIP_READY_TIME));
            if dismissal_due(asked, t_abs, &mut self.dismiss_requested) {
                self.exit_elapsed = Some(0.0);
            }
        }

        if armed {
            let interacted = ctx.input(|i| {
                i.pointer.delta() != Vec2::ZERO
                    || i.pointer.any_down()
                    || i.pointer.any_released()
                    || i.events.iter().any(|e| {
                        matches!(
                            e,
                            egui::Event::PointerMoved(_)
                                | egui::Event::Key { .. }
                                | egui::Event::MouseWheel { .. }
                        )
                    })
            });
            let backgrounded =
                background_exit_due(ctx.input(|i| i.focused), now, &mut self.background_since);
            let unattended = unattended_exit_due(interacted, now, &mut self.last_activity_at);
            if self.exit_elapsed.is_none()
                && t_abs >= SETTLE_DURATION
                && (backgrounded || unattended)
            {
                self.exit_elapsed = Some(0.0);
                self.quiet_exit = true;
            }
        }

        if self.exit_elapsed.is_some_and(|e| e > EXIT_DURATION) {
            if let Ok(mut lock) = self.audio.try_lock()
                && let Some(audio) = lock.as_mut()
                && let Ok(mut state) = audio.state.try_lock()
            {
                state.is_finished = true;
            }
            return SplashStatus::Finished;
        }

        if self.is_dark != self.scene.borrow().palette().is_night {
            self.palette_seed = self
                .palette_seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            let pal = palette::pick(self.is_dark, self.palette_seed);
            crate::log_info!("[Splash] atmosphere: {}", pal.name);
            self.scene.borrow_mut().switch_mood(pal, t_abs);
        }

        {
            let mut scene = self.scene.borrow_mut();
            scene.resize(layout.width);
            scene.set_chip_hovered(
                ctx.input(|i| i.pointer.hover_pos())
                    .is_some_and(|p| layout.chip.contains(p)),
            );
            if t_abs >= SETTLE_DURATION {
                scene.ensure_veil_map();
            }
            scene.advance(t_abs, self.exit_elapsed);
        }

        if let Ok(mut lock) = self.audio.try_lock()
            && let Some(audio) = lock.as_mut()
            && let Ok(mut state) = audio.state.try_lock()
        {
            state.intro_active = armed;
            state.physics_t = if armed { t_abs } else { 0.0 };
            state.exit_t = if self.quiet_exit {
                None
            } else {
                self.exit_elapsed
            };
            state.is_dark = self.is_dark;
        }
        self.sync_audio_stream();

        if !armed {
            ctx.request_repaint();
        } else if t_abs < SETTLE_DURATION + 0.35 || self.exit_elapsed.is_some() {
            ctx.request_repaint_after(ACTIVE_FRAME_INTERVAL);
        } else {
            ctx.request_repaint_after(IDLE_FRAME_INTERVAL);
        }

        SplashStatus::Ongoing
    }

    fn sync_audio_stream(&mut self) {
        let exiting = self.exit_elapsed.is_some();
        let Ok(mut slot) = self.audio.try_lock() else {
            return;
        };
        match slot.as_ref() {
            Some(audio) => {
                if !audio::needs_stream(exiting, self.quiet_exit, audio.intro_done())
                    && let Some(retired) = slot.take()
                {
                    std::thread::spawn(move || drop(retired));
                }
                self.exit_audio_requested |= exiting;
            }
            None if exiting && !self.quiet_exit && !self.exit_audio_requested => {
                self.exit_audio_requested = true;
                drop(slot);
                SplashAudio::open_in_background(self.audio.clone());
            }
            None => {}
        }
    }

    /// True when the splash left on its own while unattended or backgrounded.
    pub fn exited_quietly(&self) -> bool {
        self.quiet_exit
    }

    pub fn paint(&self, ctx: &egui::Context, _theme_mode: &crate::config::ThemeMode) -> bool {
        let t = self.anim_t;
        let exit_elapsed = self.exit_elapsed;
        let size = viewport_size(ctx);
        let CanvasLayout {
            width,
            dest,
            scale,
            chip,
        } = canvas_layout(size);

        // Keep window dragging responsive and block input behind the active veil.
        if exit_elapsed.is_none_or(|e| e < EXIT_INPUT_RELEASE) {
            egui::Area::new(egui::Id::new("splash_blocker"))
                .order(egui::Order::Foreground)
                .fixed_pos(Pos2::ZERO)
                .show(ctx, |ui| {
                    let resp = ui.allocate_response(
                        size,
                        egui::Sense::click_and_drag().union(egui::Sense::hover()),
                    );
                    if resp.drag_started() {
                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
                    }
                });
        }

        let needs_upload = self
            .pixel_tex
            .borrow()
            .as_ref()
            .is_none_or(|tex| tex.size() != [width, H]);
        let (pal, image) = {
            let mut scene = self.scene.borrow_mut();
            scene.resize(width);
            let changed = scene.render(t, exit_elapsed);
            let img = (changed || needs_upload).then(|| egui::ColorImage {
                size: [width, H],
                source_size: egui::vec2(width as f32, H as f32),
                pixels: scene.pixels().to_vec(),
            });
            (scene.palette(), img)
        };

        let opts = egui::TextureOptions::NEAREST;
        let handle = {
            let mut slot = self.pixel_tex.borrow_mut();
            match (slot.as_mut(), image) {
                (Some(existing), Some(img)) => {
                    existing.set(img, opts);
                    existing.clone()
                }
                (Some(existing), None) => existing.clone(),
                (None, Some(img)) => {
                    let created = ctx.load_texture("splash_pixel_fb", img, opts);
                    *slot = Some(created.clone());
                    created
                }
                (None, None) => unreachable!("missing splash texture forces upload"),
            }
        };

        let painter = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::new("splash_overlay"),
        ));
        painter.image(
            handle.id(),
            dest,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );

        let center_top = Pos2::new(
            dest.min.x + (width as f32 * 0.5).round() * scale,
            dest.min.y,
        );
        hud::paint_text(
            &painter,
            pal,
            self.prompt,
            (center_top, scale),
            t,
            exit_elapsed,
        );

        let mut theme_clicked = false;
        if exit_elapsed.is_none() && t > CHIP_READY_TIME {
            egui::Area::new(egui::Id::new("splash_pixel_theme"))
                .order(egui::Order::Tooltip)
                .fixed_pos(chip.min)
                .show(ctx, |ui| {
                    if ui
                        .allocate_response(chip.size(), egui::Sense::click())
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        theme_clicked = true;
                    }
                });
        }

        theme_clicked
    }
}

fn viewport_size(ctx: &egui::Context) -> Vec2 {
    let vp = ctx.input(|i| {
        i.viewport()
            .inner_rect
            .unwrap_or(Rect::from_min_size(Pos2::ZERO, Vec2::ZERO))
    });
    if vp.width() < 100.0 || vp.height() < 100.0 {
        Vec2::new(crate::WINDOW_WIDTH, crate::WINDOW_HEIGHT)
    } else {
        vp.size()
    }
}

struct CanvasLayout {
    width: usize,
    dest: Rect,
    scale: f32,
    chip: Rect,
}

/// Square-pixel panoramic mapping keeping vertical height fixed at `H` across aspect ratios.
fn canvas_layout(size: Vec2) -> CanvasLayout {
    let aspect = size.x / size.y.max(1.0);
    let width = ((H as f32 * aspect).round() as usize).clamp(MIN_W, MAX_W);
    let scale = (size.x / width as f32).max(size.y / H as f32).max(1.0);
    let draw_size = Vec2::new(width as f32 * scale, H as f32 * scale);
    let min = Pos2::new((size.x - draw_size.x) * 0.5, (size.y - draw_size.y) * 0.5);
    let dest = Rect::from_min_size(min, draw_size);
    let chip = Rect::from_min_size(
        Pos2::new(
            min.x + CHIP_X0 as f32 * scale,
            min.y + CHIP_Y0 as f32 * scale,
        ),
        Vec2::splat(CHIP_SIZE as f32 * scale),
    );
    CanvasLayout {
        width,
        dest,
        scale,
        chip,
    }
}

/// A click or key during the intro is remembered and honoured once the title stands.
fn dismissal_due(asked: bool, t: f32, requested: &mut bool) -> bool {
    *requested |= asked;
    *requested && t >= CLICK_READY_TIME
}

fn dismiss_key_pressed(ctx: &egui::Context) -> bool {
    ctx.input_mut(|i| {
        DISMISS_KEYS
            .iter()
            .any(|&key| i.consume_key(egui::Modifiers::NONE, key))
    })
}

fn advance_clock(ready: bool, now: f64, last_frame_at: &mut Option<f64>) -> f32 {
    if !ready {
        return 0.0;
    }
    let Some(prev) = *last_frame_at else {
        *last_frame_at = Some(now);
        return 0.0;
    };
    *last_frame_at = Some(now);
    (now - prev).clamp(0.0, MAX_FRAME_DT) as f32
}

fn background_exit_due(focused: bool, now: f64, background_since: &mut Option<f64>) -> bool {
    if focused {
        *background_since = None;
        return false;
    }
    let since = *background_since.get_or_insert(now);
    now - since >= AUTO_EXIT_DELAY
}

/// Counts idle time from when the splash first armed (not `egui`'s pointer state,
/// whose `last_move_time` starts at `-inf` and would dismiss immediately on launch).
fn unattended_exit_due(interacted: bool, now: f64, last_activity_at: &mut Option<f64>) -> bool {
    if interacted {
        *last_activity_at = Some(now);
        return false;
    }
    let since = *last_activity_at.get_or_insert(now);
    now - since >= UNATTENDED_EXIT_DELAY
}

#[cfg(test)]
mod tests;
