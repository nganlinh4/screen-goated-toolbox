use crate::gui::icons::{Icon, draw_icon_static, icon_button};
use crate::gui::locale::LocaleText;
use crate::history::{HistoryManager, HistorySearch};
use eframe::egui;

#[cfg(test)]
#[path = "history_measurement.rs"]
mod measurement;

pub fn render_history_panel(
    ui: &mut egui::Ui,
    history_manager: &HistoryManager,
    search_query: &mut String,
    text: &LocaleText,
    content_bottom: f32,
) {
    let is_dark = ui.visuals().dark_mode;
    let theme = crate::gui::theme::AppTheme::from_dark(is_dark);
    let card_bg = theme.card_bg();
    let card_stroke = theme.card_stroke();
    let snapshot = history_manager.snapshot();
    let count = snapshot.len();

    // The panel (a native side-panel) already bounds the width; don't force a
    // hardcoded max that exceeds it (that overran the panel and clipped the text).

    // === HEADER CARD ===
    ui.add_space(5.0);
    egui::Frame::new()
        .fill(card_bg)
        .stroke(card_stroke)
        .inner_margin(12.0)
        .corner_radius(10.0)
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                draw_icon_static(ui, Icon::History, Some(crate::gui::icons::ICON_SM));
                ui.label(
                    egui::RichText::new(text.workspace.history_title)
                        .strong()
                        .size(14.0),
                );
                if !history_manager.load_failed() {
                    ui.label(egui::RichText::new(count.to_string()).weak())
                        .on_hover_text(text.storage().library_hint);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if !history_manager.load_failed()
                        && crate::gui::widgets::filled_button(
                            ui,
                            text.workspace.clear_all_history_btn,
                            theme.danger_fill(),
                            theme.on_accent(),
                            8,
                        )
                        .on_hover_text(text.storage().clear_library_hint)
                        .clicked()
                    {
                        history_manager.clear_all();
                        crate::overlay::input_history::clear_all();
                        crate::overlay::computer_control::clear_retained_history();
                    }
                    if icon_button(ui, Icon::Folder)
                        .on_hover_text(text.overlay.history_open_media_folder_tooltip)
                        .clicked()
                    {
                        let config_dir =
                            crate::paths::app_runtime_config_dir().join("history_media");
                        let _ = std::fs::create_dir_all(&config_dir);
                        let _ = open::that(config_dir);
                    }
                });
            });

            ui.add_space(8.0);

            // Keep search reset separate from clearing the collection.
            ui.horizontal(|ui| {
                ui.scope(|ui| {
                    if !is_dark {
                        let visuals = ui.visuals_mut();
                        visuals.extreme_bg_color = egui::Color32::from_gray(242);
                        visuals.widgets.inactive.bg_stroke =
                            egui::Stroke::new(1.0_f32, egui::Color32::from_gray(220));
                        visuals.widgets.hovered.bg_stroke =
                            egui::Stroke::new(1.0_f32, egui::Color32::from_gray(200));
                        visuals.widgets.active.bg_stroke =
                            egui::Stroke::new(1.0_f32, egui::Color32::from_gray(180));
                    }
                    ui.add(
                        egui::TextEdit::singleline(search_query)
                            .hint_text(text.preset_basics.search_placeholder)
                            .desired_width((ui.available_width() - 42.0).max(40.0)),
                    );
                });

                if !search_query.is_empty()
                    && icon_button(ui, Icon::Close)
                        .on_hover_text(text.overlay.history_clear_search_tooltip)
                        .clicked()
                {
                    search_query.clear();
                }
            });
        });

    ui.add_space(8.0);

    if history_manager.persistence_failed() || crate::overlay::input_history::persistence_failed() {
        let message = if history_manager.load_failed() {
            text.workspace.history_load_failed
        } else {
            text.workspace.history_write_failed
        };
        ui.colored_label(ui.visuals().error_fg_color, message);
    }
    if history_manager.load_failed() {
        return;
    }
    // Keep the potentially expensive search outside both the history and egui locks.
    let mut index = ui
        .ctx()
        .memory_mut(|m| m.caches.cache::<PanelSearch>().index.take())
        .unwrap_or_default();
    let rows = index.rows(&snapshot, search_query);

    if rows.is_empty() {
        ui.centered_and_justified(|ui| {
            ui.label(text.workspace.history_empty);
        });
    } else {
        // History items in scroll area — fill the remaining height down to the
        // footer. Measure from the panel's true bottom (`content_bottom`); the
        // column's `available_height()` reports a capped value here.
        let list_h = (content_bottom - ui.cursor().top() - 16.0).max(300.0);
        egui::Frame::new().show(ui, |ui| {
            ui.set_height(list_h);

            egui::ScrollArea::vertical().show(ui, |ui| {
                super::history_list::render_history_rows(
                    ui,
                    &snapshot,
                    rows,
                    history_manager,
                    text,
                    &super::history_list::ListStyle {
                        is_dark,
                        card_stroke,
                    },
                );
            });
        });
    }
    ui.ctx().memory_mut(|m| {
        *m.caches.cache::<PanelSearch>() = PanelSearch {
            index: Some(index),
            used: true,
        };
    });
}

/// The cache survives consecutive passes. Leaving the panel for one pass
/// releases the search text and its matches, even if history changes while hidden.
#[derive(Default)]
struct PanelSearch {
    index: Option<HistorySearch>,
    used: bool,
}

impl egui::cache::CacheTrait for PanelSearch {
    fn update(&mut self) {
        if !std::mem::take(&mut self.used) {
            self.index = None;
        }
    }

    fn len(&self) -> usize {
        usize::from(self.index.is_some())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_view_releases_its_search_cache_after_an_absent_pass() {
        let mut caches = egui::cache::CacheStorage::default();
        *caches.cache::<PanelSearch>() = PanelSearch {
            index: Some(HistorySearch::default()),
            used: true,
        };
        caches.update();
        assert!(caches.cache::<PanelSearch>().index.is_some());
        caches.update();
        assert!(caches.cache::<PanelSearch>().index.is_none());
    }
}
