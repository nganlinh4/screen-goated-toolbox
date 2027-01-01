use super::startup::StartupStage;
use super::types::{RESTORE_SIGNAL, SettingsApp, UserEvent};
use crate::config::ThemeMode;
use crate::icon_gen;
use crate::{WINDOW_HEIGHT, WINDOW_WIDTH};
use eframe::egui;
use std::sync::atomic::Ordering;
use tray_icon::{MouseButton, TrayIconBuilder, TrayIconEvent};
use windows::Win32::Foundation::POINT;
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
};
use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;

impl SettingsApp {
    pub(crate) fn check_updater(&mut self) {
        while let Ok(event) = self.update_rx.try_recv() {
            let Some(status) = self
                .updater
                .as_ref()
                .and_then(|updater| updater.accept_event(event))
            else {
                continue;
            };
            // Show popup notification when update is available
            if let crate::updater::UpdateStatus::UpdateAvailable { ref version, .. } = status {
                // Show blue-themed update notification with longer duration
                let ui_lang = self.config.ui_language.clone();
                let locale = crate::gui::locale::LocaleText::get(&ui_lang);
                let notification_text = format!(
                    "{} v{}",
                    locale.shell.update_available_notification, version
                );
                crate::overlay::auto_copy_badge::show_update_notification(&notification_text);
            }
            if let crate::updater::UpdateStatus::UpdatedAndRestartRequired(ref staged) = status {
                match self
                    .config
                    .mark_staged_preset_model_update(staged.version().to_string())
                {
                    Ok(()) => self.save_and_sync(),
                    Err(error) => crate::log_info!(
                        "[updater] failed to stage preset-model comparison: {error}"
                    ),
                }
            }
            self.update_status = status;
        }
    }

    pub(crate) fn update_theme_and_tray(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);

        // 1. Check if we need to poll system theme (only if in System mode)
        let mut current_system_dark = self.last_system_theme_dark;

        if crate::gui::utils::take_theme_change() || now - self.theme_check_timer > 1.0 {
            self.theme_check_timer = now;
            // Always update system state tracker, even if not currently used
            current_system_dark = crate::gui::utils::is_system_in_dark_mode();
            self.last_system_theme_dark = current_system_dark;
            self.last_taskbar_dark = crate::gui::utils::is_taskbar_in_dark_mode();
        }

        let tray_dark =
            crate::gui::utils::tray_icon_dark(&self.config.theme_mode, self.last_taskbar_dark);
        if tray_dark != self.last_tray_icon_dark {
            self.last_tray_icon_dark = tray_dark;
            if let Some(tray) = &mut self.tray_icon {
                let _ = tray.set_icon(Some(icon_gen::get_tray_icon(tray_dark)));
            }
        }

        // 2. Calculate Effective Theme
        let effective_dark = match self.config.theme_mode {
            ThemeMode::Dark => true,
            ThemeMode::Light => false,
            ThemeMode::System => current_system_dark,
        };

        // 3. Apply Changes if Effective Theme Changed
        if effective_dark != self.last_effective_theme_dark {
            self.last_effective_theme_dark = effective_dark;

            // A. Update Visuals (egui) — Material-style global style for all widgets
            crate::gui::theme::AppTheme::apply_global_style(ctx, effective_dark);

            // B. The window icon follows the app theme; the tray icon follows
            // the taskbar above.
            crate::gui::utils::update_window_icon_native(effective_dark);

            // C. Update the realtime compositor.
            unsafe {
                use crate::api::realtime_audio::WM_THEME_UPDATE;
                use crate::overlay::realtime_webview::state::realtime_hwnd;
                use windows::Win32::Foundation::{LPARAM, WPARAM};
                use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

                let realtime_hwnd = realtime_hwnd();
                if !realtime_hwnd.is_invalid() {
                    let _ =
                        PostMessageW(Some(realtime_hwnd), WM_THEME_UPDATE, WPARAM(0), LPARAM(0));
                }
                crate::overlay::window_selector::update_theme(crate::overlay::is_dark_mode());
            }

            // D. Update Screen Record WebView
            crate::overlay::screen_record::update_settings();
            crate::overlay::translation_gummy::update_settings();
            crate::overlay::tts_playground::update_settings();
            crate::overlay::prompt_dj::update_settings();
            crate::overlay::three_d_generator::update_settings();
            crate::overlay::result::update_theme(effective_dark);
            crate::overlay::auto_copy_badge::update_theme(effective_dark);
            crate::overlay::text_input::update_theme(effective_dark);
            crate::overlay::tray_popup::update_theme(effective_dark);

            // E. Update Favorite Bubble + Panel
            unsafe {
                use crate::overlay::favorite_bubble::{WM_BUBBLE_THEME_UPDATE, state::BUBBLE_HWND};
                use windows::Win32::Foundation::{LPARAM, WPARAM};
                use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

                let bubble_val = BUBBLE_HWND.load(std::sync::atomic::Ordering::SeqCst);
                if bubble_val != 0 {
                    let hwnd =
                        windows::Win32::Foundation::HWND(bubble_val as *mut std::ffi::c_void);
                    let _ = PostMessageW(Some(hwnd), WM_BUBBLE_THEME_UPDATE, WPARAM(0), LPARAM(0));
                }
            }
        }

        if self.config.ui_language != self.last_ui_language {
            self.last_ui_language = self.config.ui_language.clone();
            crate::user_failure::remember_ui_language(&self.last_ui_language);
            crate::overlay::result::scene_compositor::update_locale();
        }

        // --- LAZY TRAY ICON RECONCILE ---
        if self.tray_icon.is_none() && now - self.tray_retry_timer > 1.0 {
            self.tray_retry_timer = now;
            let icon = icon_gen::get_tray_icon(self.last_tray_icon_dark);
            if let Ok(tray) = TrayIconBuilder::new()
                .with_tooltip("Screen Goated Toolbox (nganlinh4)")
                .with_icon(icon)
                .build()
            {
                super::exit_preparation::register_tray_icon(&tray);
                self.tray_icon = Some(tray);
            }
        }
    }

    pub(crate) fn update_startup(&mut self, ctx: &egui::Context) {
        use StartupStage::*;
        match self.startup_stage {
            Position => {
                crate::gui::window_state::apply_restored_position();
                if !crate::gui::window_state::restored_geometry() {
                    center_initial_window(ctx);
                }
            }
            Tray | Services => {
                // eframe shows its window after the first paint, then processes
                // viewport commands. Hide it on that same frame for a tray launch.
                if self.startup_stage == Tray {
                    crate::gui::window_state::apply_restored_position();
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
                }
                crate::overlay::warm_start::begin_if_requested();
                if self.config.show_favorite_bubble {
                    crate::overlay::favorite_bubble::show_favorite_bubble();
                }
                if crate::app_entry::automatic_refresh_enabled()
                    && let Some(updater) = &self.updater
                {
                    updater.auto_check_for_updates();
                }
            }
            Show => {
                // Give native chrome one visible frame before removing the border.
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                super::utils::show_main_window_native();
            }
            Chrome => self.ensure_custom_chrome(ctx),
            Ready => return,
        }
        self.startup_stage = self.startup_stage.next();
        if self.startup_stage != Ready {
            ctx.request_repaint();
        }
    }

    pub(crate) fn update_bubble_sync(&mut self) {
        // --- FAVORITE BUBBLE SYNC (Change-Detection Only) ---
        // Only trigger show/hide when state actually changes to avoid per-frame overhead
        let current_has_favorites = self.config.presets.iter().any(|p| p.is_favorite);
        let current_bubble_enabled = self.config.show_favorite_bubble;

        // Detect state change
        let state_changed = current_bubble_enabled != self.last_bubble_enabled
            || current_has_favorites != self.last_has_favorites;

        if state_changed {
            self.last_bubble_enabled = current_bubble_enabled;
            self.last_has_favorites = current_has_favorites;

            if current_bubble_enabled {
                crate::overlay::favorite_bubble::show_favorite_bubble();
            } else {
                crate::overlay::favorite_bubble::hide_favorite_bubble();
            }
        }
    }

    pub(crate) fn update_splash(&mut self, ctx: &egui::Context) {
        let ready = self.is_main_ui_ready() && self.main_ui_warmed;
        if let Some(splash) = &mut self.splash
            && let crate::gui::splash::SplashStatus::Finished = splash.update(ctx, ready)
        {
            self.splash = None;
        }
    }

    pub(crate) fn check_restore_signal(&mut self, ctx: &egui::Context) {
        if RESTORE_SIGNAL.swap(false, Ordering::SeqCst) {
            self.restore_window(ctx);
        }
        if crate::overlay::translation_gummy::REQUEST_DISMISS_SPLASH.swap(false, Ordering::SeqCst) {
            self.splash = None;
        }
    }

    pub(crate) fn handle_events(&mut self, ctx: &egui::Context) {
        // --- Event Handling ---
        while let Ok(event) = self.event_rx.try_recv() {
            match event {
                UserEvent::Tray(tray_event) => {
                    if let TrayIconEvent::DoubleClick {
                        button: MouseButton::Left,
                        ..
                    } = tray_event
                    {
                        self.restore_window(ctx);
                    }
                }
            }
        }
    }
}

fn center_initial_window(ctx: &egui::Context) {
    // The saved position is physical. Only center a window without saved geometry.
    let mut cursor = POINT::default();
    let mut monitor = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        if GetCursorPos(&mut cursor).is_err()
            || !GetMonitorInfoW(
                MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST),
                &mut monitor,
            )
            .as_bool()
        {
            return;
        }
    }
    let work = monitor.rcWork;
    let pixels = ctx.pixels_per_point();
    let (width, height) = crate::gui::window_state::available_size_points();
    let size = egui::vec2(WINDOW_WIDTH.min(width), WINDOW_HEIGHT.min(height));
    let center = egui::pos2(
        (work.left as f32 + work.right as f32) * 0.5 / pixels,
        (work.top as f32 + work.bottom as f32) * 0.5 / pixels,
    );
    ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(center - size * 0.5));
    ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(size));
}

pub(super) fn poll_and_handle_close(ctx: &egui::Context, live_resize: bool, poll: impl FnOnce()) {
    if !live_resize {
        poll();
    }
    handle_close_request(ctx);
}

/// Closing the settings window hides it; quitting goes through exit_app.
pub(super) fn handle_close_request(ctx: &egui::Context) {
    if ctx.input(|i| i.viewport().close_requested()) {
        ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
    }
}

#[cfg(test)]
mod close_tests {
    use super::*;

    #[test]
    fn close_during_live_resize_is_cancelled_and_hidden_without_polling() {
        let mut input = egui::RawInput::default();
        input
            .viewports
            .entry(egui::ViewportId::ROOT)
            .or_default()
            .events
            .push(egui::ViewportEvent::Close);
        let mut output = egui::Context::default().run_ui(input, |ui| {
            poll_and_handle_close(ui.ctx(), true, || {
                panic!("polling must wait until resizing ends")
            });
        });
        let commands = &output.viewport_output[&egui::ViewportId::ROOT].commands;
        assert!(
            commands
                .iter()
                .any(|cmd| matches!(cmd, egui::ViewportCommand::CancelClose))
        );
        assert!(
            commands
                .iter()
                .any(|cmd| matches!(cmd, egui::ViewportCommand::Visible(false)))
        );
        output.textures_delta.clear();
    }
}
