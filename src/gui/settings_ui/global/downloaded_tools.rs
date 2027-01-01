use crate::gui::locale::LocaleText;
use crate::gui::settings_ui::download_manager::DownloadManager;
use crate::gui::theme::AppTheme;
use eframe::egui;
use std::time::{Duration, Instant};

mod ai_runtime;
mod backgrounds;
mod cleanup;
mod component_row;
mod keyed_cache;
mod legacy_offline;
mod model_card;
mod pointer_packs;
mod recorder;
mod recovery;
#[cfg(test)]
mod refresh_tests;
mod screen_text_detector;
mod status_cache;
mod three_d_generator;
mod utils;
mod video_downloader;
mod visual_grounder;
mod web_apps;

use self::{
    ai_runtime::render_shared_runtimes_card, backgrounds::render_background_downloads_section,
    pointer_packs::render_pointer_pack_downloads_section, recorder::render_recorder_card,
    screen_text_detector::render as render_screen_text_detector_card,
    three_d_generator::render_three_d_generator_card,
    video_downloader::render_video_downloader_card,
    visual_grounder::render as render_visual_grounder_card, web_apps::render_web_apps_card,
};

const SECTION_TIMING_WARN_MS: f64 = 12.0;
const SECTION_TIMING_LOG_INTERVAL: Duration = Duration::from_secs(2);

fn timing_log_state() -> &'static std::sync::Mutex<std::collections::HashMap<&'static str, Instant>>
{
    static STATE: std::sync::OnceLock<
        std::sync::Mutex<std::collections::HashMap<&'static str, Instant>>,
    > = std::sync::OnceLock::new();
    STATE.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

fn time_downloaded_tools_section(label: &'static str, render: impl FnOnce()) {
    let started_at = Instant::now();
    render();
    let elapsed = started_at.elapsed();
    if elapsed.as_secs_f64() * 1000.0 < SECTION_TIMING_WARN_MS {
        return;
    }

    let now = Instant::now();
    if let Ok(mut state) = timing_log_state().lock() {
        let should_log = state
            .get(label)
            .is_none_or(|last| now.duration_since(*last) >= SECTION_TIMING_LOG_INTERVAL);
        if !should_log {
            return;
        }
        state.insert(label, now);
    }

    crate::log_info!(
        "[DownloadedToolsPerf] section={} ms={:.1}",
        label,
        elapsed.as_secs_f64() * 1000.0
    );
}

pub fn render_downloaded_tools_modal(
    ctx: &egui::Context,
    _ui: &mut egui::Ui,
    show_modal: &mut bool,
    download_manager: &mut DownloadManager,
    text: &LocaleText,
) {
    crate::install_progress::set_repaint_callback(
        (*show_modal).then_some(utils::request_gui_repaint),
    );
    if *show_modal {
        let mut open = true;
        let theme = AppTheme::from_dark(ctx.global_style().visuals.dark_mode);

        // Manual full-viewport scrim behind the (large, resizable) tools window
        // so it reads as the clear focus, matching the modal dialog treatment.
        let screen_rect = ctx.content_rect();
        ctx.layer_painter(egui::LayerId::new(
            egui::Order::Background,
            egui::Id::unique("downloaded_tools_scrim"),
        ))
        .rect_filled(screen_rect, 0.0, theme.scrim_color());

        let inset =
            2.0 * f32::from(crate::gui::theme::space::DIALOG + crate::gui::theme::space::EDGE);
        let maximum = (screen_rect.size() - egui::Vec2::splat(inset)).max(egui::vec2(220.0, 140.0));
        let labels = &text.auxiliary.managed_tools;
        egui::Window::new(labels.downloaded_tools_title)
            .collapsible(false)
            .resizable(true)
            .title_bar(false)
            .frame(theme.dialog_frame())
            .min_size(maximum.min(egui::vec2(300.0, 200.0)))
            .max_size(maximum)
            .default_size(maximum.min(egui::vec2(1100.0, 540.0)))
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .show(ctx, |ui| {
                let clean_all = |ui: &mut egui::Ui| {
                    let label = egui::RichText::new(labels.downloaded_tools_clean_all)
                        .color(theme.danger_text());
                    if ui
                        .add_enabled(!cleanup::is_active(), egui::Button::new(label))
                        .clicked()
                    {
                        cleanup::request_confirmation();
                    }
                };
                let stacked = ui.available_width() < 530.0;
                if crate::gui::widgets::dialog_header(
                    ui,
                    &theme,
                    labels.downloaded_tools_title,
                    None,
                    |ui| {
                        if !stacked {
                            clean_all(ui);
                        }
                    },
                ) {
                    open = false;
                }
                if stacked {
                    clean_all(ui);
                }

                egui::ScrollArea::vertical()
                    .auto_shrink([false; 2])
                    .show(ui, |ui| {
                        ui.add_space(8.0);
                        recovery::render(ui, labels);
                        if ui.available_width() >= 860.0 {
                            ui.columns(2, |columns| {
                                render_installations(&mut columns[0], text);
                                render_features(&mut columns[1], download_manager, text);
                            });
                        } else {
                            render_installations(ui, text);
                            ui.add_space(8.0);
                            render_features(ui, download_manager, text);
                        }
                    });
            });

        *show_modal = open;
        if !open {
            crate::install_progress::set_repaint_callback(None);
        }
    }
    cleanup::render(ctx, text, download_manager);
}

fn render_installations(ui: &mut egui::Ui, text: &LocaleText) {
    time_downloaded_tools_section("shared-runtimes", || render_shared_runtimes_card(ui, text));
    ui.add_space(8.0);
    time_downloaded_tools_section("backgrounds", || {
        render_background_downloads_section(ui, text)
    });
    ui.add_space(8.0);
    time_downloaded_tools_section("pointer-packs", || {
        render_pointer_pack_downloads_section(ui, text)
    });
    ui.add_space(8.0);
    time_downloaded_tools_section("three-d-generator", || {
        render_three_d_generator_card(ui, text)
    });
    ui.add_space(8.0);
    time_downloaded_tools_section("screen-text-detector", || {
        render_screen_text_detector_card(ui, text)
    });
}

fn render_features(ui: &mut egui::Ui, download_manager: &mut DownloadManager, text: &LocaleText) {
    time_downloaded_tools_section("video-downloader", || {
        render_video_downloader_card(ui, download_manager, text)
    });
    ui.add_space(8.0);
    time_downloaded_tools_section("web-app-interfaces", || render_web_apps_card(ui, text));
    ui.add_space(8.0);
    time_downloaded_tools_section("screen-recorder", || render_recorder_card(ui, text));
    ui.add_space(8.0);
    time_downloaded_tools_section("visual-grounder", || render_visual_grounder_card(ui, text));
    time_downloaded_tools_section("legacy-offline", || legacy_offline::render(ui, text));
}
