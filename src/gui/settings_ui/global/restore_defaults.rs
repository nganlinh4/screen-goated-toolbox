use crate::config::{Config, RestoreDefaultsSelection};
use crate::gui::icons::{Icon, draw_icon_static};
use crate::gui::locale::LocaleText;
use crate::gui::settings_ui::node_graph::request_node_graph_view_reset;
use crate::gui::startup::Startup;
use crate::gui::theme::{AppTheme, blend};
use eframe::egui;

pub(super) fn render_restore_defaults_modal(
    ui: &mut egui::Ui,
    config: &mut Config,
    text: &LocaleText,
    show_modal: &mut bool,
    run_at_startup: &mut bool,
    startup: &mut Startup,
) -> bool {
    if !*show_modal {
        return false;
    }

    let theme = AppTheme::from_ui(ui);
    let mut selection_changed = false;
    let mut close_requested = false;
    let mut restore_requested = false;
    let data_id = ui.make_persistent_id("restore-local-data");
    let mut selection = config.restore_defaults_selection;
    selection.local_data = ui.data(|data| data.get_temp::<bool>(data_id).unwrap_or(false));

    let modal = crate::gui::widgets::material_modal(
        ui.ctx(),
        &theme,
        egui::Id::unique("restore_defaults_modal"),
        |ui| {
            // The settings window is at least 1245 px wide. Spending a little
            // more horizontal space keeps the category explanations on one
            // line and prevents the dialog from crowding the 660 px min height.
            ui.set_width(560.0);

            if crate::gui::widgets::dialog_header(
                ui,
                &theme,
                text.global_settings.restore_defaults_title,
                None,
                |_| {},
            ) {
                close_requested = true;
            }

            ui.add(
                egui::Label::new(
                    egui::RichText::new(text.global_settings.restore_defaults_description)
                        .size(12.5)
                        .color(theme.on_surface_variant()),
                )
                .wrap(),
            );
            ui.add_space(10.0);

            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if selection.any()
                        && ui
                            .small_button(text.global_settings.restore_defaults_clear_all)
                            .clicked()
                    {
                        selection.set_all(false);
                        selection_changed = true;
                    }
                    if !selection.all_settings()
                        && ui
                            .small_button(text.global_settings.restore_defaults_select_all)
                            .clicked()
                    {
                        selection.set_all(true);
                        selection_changed = true;
                    }
                });
            });
            ui.add_space(6.0);

            let selection = &mut selection;
            let RestoreDefaultsSelection {
                presets,
                preset_order,
                ..
            } = selection;
            let mut order_changed = false;
            let presets_changed = category_row_with(
                ui,
                &theme,
                presets,
                text.global_settings.restore_defaults_presets_title,
                text.global_settings.restore_defaults_presets_description,
                false,
                |ui| {
                    let title = text.global_settings.restore_defaults_order_title;
                    order_changed = ui
                        .checkbox(preset_order, egui::RichText::new(title).size(12.5))
                        .on_hover_text(text.global_settings.restore_defaults_order_description)
                        .changed();
                },
            );
            // Restoring the presets includes their order, so only one can be selected.
            if order_changed && selection.preset_order {
                selection.presets = false;
            } else if presets_changed && selection.presets {
                selection.preset_order = false;
            }
            selection_changed |= order_changed || presets_changed;
            selection_changed |= category_row(
                ui,
                &theme,
                &mut selection.app_settings,
                text.global_settings.restore_defaults_app_title,
                text.global_settings.restore_defaults_app_description,
                false,
            );
            selection_changed |= category_row(
                ui,
                &theme,
                &mut selection.model_settings,
                text.global_settings.restore_defaults_models_title,
                text.global_settings.restore_defaults_models_description,
                false,
            );
            selection_changed |= category_row(
                ui,
                &theme,
                &mut selection.audio_settings,
                text.global_settings.restore_defaults_audio_title,
                text.global_settings.restore_defaults_audio_description,
                false,
            );
            selection_changed |= category_row(
                ui,
                &theme,
                &mut selection.shortcuts_and_mini_apps,
                text.global_settings.restore_defaults_shortcuts_title,
                text.global_settings.restore_defaults_shortcuts_description,
                false,
            );
            category_row(
                ui,
                &theme,
                &mut selection.local_data,
                text.global_settings.restore_defaults_data_title,
                text.global_settings.restore_defaults_data_description,
                true,
            );

            ui.add_space(8.0);
            egui::Frame::new()
                .fill(ui.visuals().faint_bg_color)
                .corner_radius(8.0)
                .inner_margin(egui::Margin::symmetric(
                    crate::gui::theme::space::EDGE,
                    crate::gui::theme::space::GAP,
                ))
                .show(ui, |ui| {
                    ui.horizontal_top(|ui| {
                        draw_icon_static(ui, Icon::Key, Some(crate::gui::icons::ICON_SM));
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(
                                    text.global_settings.restore_defaults_kept_note,
                                )
                                .size(11.5)
                                .color(theme.on_surface_variant()),
                            )
                            .wrap(),
                        );
                    });
                });

            ui.add_space(12.0);
            if selection.local_data {
                ui.horizontal(|ui| {
                    draw_icon_static(ui, Icon::Warning, Some(crate::gui::icons::ICON_SM));
                    ui.label(
                        egui::RichText::new(text.global_settings.restore_defaults_data_warning)
                            .size(11.5)
                            .strong()
                            .color(theme.danger_text()),
                    );
                });
                ui.add_space(8.0);
            } else if !selection.any() {
                ui.label(
                    egui::RichText::new(text.global_settings.restore_defaults_empty)
                        .size(11.5)
                        .color(theme.warning()),
                );
                ui.add_space(8.0);
            }

            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let confirm_fill = if selection.local_data {
                        theme.danger_fill()
                    } else {
                        theme.accent_fill()
                    };
                    let confirm = ui
                        .add_enabled_ui(
                            selection.any()
                                && !startup.busy()
                                && !crate::gui::app::has_pending_exit_request(),
                            |ui| {
                                crate::gui::widgets::filled_button(
                                    ui,
                                    if selection.local_data {
                                        text.storage().delete_restart
                                    } else {
                                        text.global_settings.restore_defaults_confirm
                                    },
                                    confirm_fill,
                                    theme.on_accent(),
                                    16,
                                )
                            },
                        )
                        .inner;
                    if confirm.clicked() {
                        restore_requested = true;
                    }
                    if crate::gui::widgets::filled_button(
                        ui,
                        text.global_settings.restore_defaults_cancel,
                        theme.neutral_fill(),
                        theme.on_surface(),
                        16,
                    )
                    .clicked()
                    {
                        close_requested = true;
                    }
                });
            });
        },
    );

    #[cfg(test)]
    ui.ctx().data_mut(|data| {
        data.insert_temp(
            egui::Id::unique("restore_defaults_modal_test_rect"),
            modal.response.rect,
        );
    });

    if modal.should_close() {
        close_requested = true;
    }
    config.restore_defaults_selection = RestoreDefaultsSelection {
        local_data: false,
        ..selection
    };
    ui.data_mut(|data| {
        if !close_requested && !restore_requested && selection.local_data {
            data.insert_temp(data_id, true);
        } else {
            data.remove::<bool>(data_id);
        }
    });
    if close_requested {
        *show_modal = false;
    }

    if restore_requested {
        if selection.app_settings && !startup.system_disabled() {
            if !startup.request_restore(config, *run_at_startup, selection, ui.ctx()) {
                crate::overlay::auto_copy_badge::show_error_notification(
                    text.desktop_settings.admin_startup_operation_failed,
                );
            }
        } else {
            complete_restore(ui.ctx(), config, selection, run_at_startup);
        }
        *show_modal = false;
        return true;
    }

    selection_changed
}

fn category_row(
    ui: &mut egui::Ui,
    theme: &AppTheme,
    selected: &mut bool,
    title: &str,
    description: &str,
    destructive: bool,
) -> bool {
    category_row_with(ui, theme, selected, title, description, destructive, |_| {})
}

/// A category with something more at the right end of its title line.
fn category_row_with(
    ui: &mut egui::Ui,
    theme: &AppTheme,
    selected: &mut bool,
    title: &str,
    description: &str,
    destructive: bool,
    beside: impl FnOnce(&mut egui::Ui),
) -> bool {
    let selected_accent = if destructive {
        theme.danger_fill()
    } else {
        theme.accent_fill()
    };
    let fill = if *selected {
        blend(theme.dialog_surface(), selected_accent, 0.08)
    } else {
        ui.visuals().faint_bg_color
    };
    let stroke_color = if *selected {
        blend(theme.on_surface_variant(), selected_accent, 0.55)
    } else {
        theme.card_stroke().color
    };

    let changed = egui::Frame::new()
        .fill(fill)
        .stroke(egui::Stroke::new(1.0_f32, stroke_color))
        .corner_radius(9.0)
        .inner_margin(egui::Margin::symmetric(
            crate::gui::theme::space::EDGE,
            crate::gui::theme::space::SNUG,
        ))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.vertical(|ui| {
                let title_color = if destructive && *selected {
                    theme.danger_text()
                } else {
                    theme.on_surface()
                };
                let title = egui::RichText::new(title)
                    .size(13.0)
                    .strong()
                    .color(title_color);
                let response = ui
                    .horizontal(|ui| {
                        let response = ui.checkbox(selected, title);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), beside);
                        response
                    })
                    .inner;
                ui.horizontal_top(|ui| {
                    ui.add_space(ui.spacing().icon_width + ui.spacing().item_spacing.x);
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(description)
                                .size(11.5)
                                .color(theme.on_surface_variant()),
                        )
                        .wrap(),
                    );
                });
                response.changed()
            })
            .inner
        })
        .inner;
    ui.add_space(4.0);
    changed
}

pub(crate) fn complete_restore(
    ctx: &egui::Context,
    config: &mut Config,
    selection: RestoreDefaultsSelection,
    run_at_startup: &mut bool,
) -> bool {
    let defaults = Config::default();
    let mut app = crate::APP.lock().unwrap();
    let mut restored = app.config.clone();
    restored.restore_defaults_selection = RestoreDefaultsSelection {
        local_data: false,
        ..selection
    };
    apply_selected_config_defaults_from(&mut restored, selection, &defaults);
    if let Err(error) = crate::config::try_save_config(&restored) {
        crate::log_info!("[restore-defaults] failed to save settings: {error}");
        let text = crate::gui::locale::LocaleText::get(&app.config.ui_language);
        drop(app);
        crate::user_failure::notify_local(text.shell.settings_save_failed_title, &error.into());
        return false;
    }
    app.config = restored;
    *config = app.config.clone();

    if selection.presets {
        request_node_graph_view_reset(ctx);
    }

    drop(app);
    if selection.app_settings {
        *run_at_startup = false;
    }
    if selection.local_data
        && let Err(error) = crate::overlay::clear_all_app_data()
    {
        let text = LocaleText::get(&config.ui_language);
        crate::user_failure::notify_local(text.storage().skipped, &error);
    }

    crate::gui::app::restart_app();
    true
}

fn apply_selected_config_defaults_from(
    config: &mut Config,
    selection: RestoreDefaultsSelection,
    defaults: &Config,
) {
    if selection.presets {
        config.restore_presets_and_profiles_preserving_user_state(defaults);
    } else if selection.preset_order {
        config.restore_preset_order(&defaults.presets);
    }

    if selection.app_settings {
        config.theme_mode = defaults.theme_mode.clone();
        config.favorite_overlay_opacity = defaults.favorite_overlay_opacity;
        config.start_in_tray = defaults.start_in_tray;
        config.show_startup_animation = defaults.show_startup_animation;
        config.run_as_admin_on_startup = defaults.run_as_admin_on_startup;
        config.run_at_startup = defaults.run_at_startup;
        config.authorized_startup_path = defaults.authorized_startup_path.clone();
        config.show_favorite_bubble = defaults.show_favorite_bubble;
        config.favorite_bubble_position = defaults.favorite_bubble_position;
        config.favorites_keep_open = defaults.favorites_keep_open;
        config.favorite_bubble_size = defaults.favorite_bubble_size;
    }

    if selection.model_settings {
        config.model_priority_chains = defaults.model_priority_chains.clone();
        config.adaptive_model_priority = defaults.adaptive_model_priority.clone();
        config.ollama_vision_model = defaults.ollama_vision_model.clone();
        config.ollama_text_model = defaults.ollama_text_model.clone();
    }

    if selection.audio_settings {
        config.realtime_translation_model = defaults.realtime_translation_model.clone();
        config.realtime_transcription_model = defaults.realtime_transcription_model.clone();
        config.realtime_custom_vocabulary = defaults.realtime_custom_vocabulary.clone();
        config.realtime_transcription_language = defaults.realtime_transcription_language.clone();
        config.realtime_font_size = defaults.realtime_font_size;
        config.realtime_transcription_size = defaults.realtime_transcription_size;
        config.realtime_translation_size = defaults.realtime_translation_size;
        config.realtime_audio_source = defaults.realtime_audio_source.clone();
        config.realtime_target_language = defaults.realtime_target_language.clone();
        config.tts_method = defaults.tts_method.clone();
        config.tts_voice = defaults.tts_voice.clone();
        config.tts_speed = defaults.tts_speed.clone();
        config.tts_gemini_live_model = defaults.tts_gemini_live_model.clone();
        config.tts_output_device = defaults.tts_output_device.clone();
        config.tts_language_conditions = defaults.tts_language_conditions.clone();
        config.edge_tts_settings = defaults.edge_tts_settings.clone();
        reset_playground_preferences(config, defaults.tts_playground.clone());
    }

    if selection.shortcuts_and_mini_apps {
        config.screen_record_window_size = defaults.screen_record_window_size;
        let screen_translate_hotkeys = config.screen_translate.hotkeys.clone();
        let fullscreen_hotkeys = config.screen_translate.fullscreen_hotkeys.clone();
        let subtitle_hotkeys = config.screen_translate.subtitle_hotkeys.clone();
        config.screen_translate = defaults.screen_translate.clone();
        config.screen_translate.hotkeys = screen_translate_hotkeys;
        config.screen_translate.fullscreen_hotkeys = fullscreen_hotkeys;
        config.screen_translate.subtitle_hotkeys = subtitle_hotkeys;
        let live_translate_hotkeys = config.live_translate.hotkeys.clone();
        config.live_translate = defaults.live_translate.clone();
        config.live_translate.hotkeys = live_translate_hotkeys;
        let legacy_hotkey = config.translation_gummy.hotkey.clone();
        let hotkeys = config.translation_gummy.hotkeys.clone();
        let transcript_limit = config.translation_gummy.max_transcript_items;
        config.translation_gummy = defaults.translation_gummy.clone();
        config.translation_gummy.max_transcript_items = transcript_limit;
        config.translation_gummy.hotkey = legacy_hotkey;
        config.translation_gummy.hotkeys = hotkeys;
    }

    if selection.local_data {
        config.clear_webview_on_startup = true;
    }
}

pub(super) fn reset_playground_preferences(
    config: &mut Config,
    defaults: crate::config::TtsPlaygroundSettings,
) {
    let previous = std::mem::replace(&mut config.tts_playground, defaults);
    config.tts_playground.recent_clip_limit = previous.recent_clip_limit;
    config.tts_playground.source_audio = previous.source_audio;
    config.tts_playground.draft_text = previous.draft_text;
}

#[cfg(test)]
#[path = "restore_defaults_tests.rs"]
mod tests;
