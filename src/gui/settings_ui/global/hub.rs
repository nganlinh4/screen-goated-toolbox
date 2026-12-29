//! One active settings destination, including requests from other app windows.
use super::{
    DownloadManager,
    downloaded_tools::render_downloaded_tools_modal,
    models_modal::{ModelsHubState, ModelsTab, ProviderEnabled, render_models_modal},
    storage,
    tts_settings::render_tts_settings_modal,
};
use crate::config::Config;
use crate::gui::{
    icons::Icon,
    locale::LocaleText,
    theme::{AppTheme, space},
    widgets::compact_filled_icon_button,
};
use crate::usage_stats::UsageStore;
use eframe::egui;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Destination {
    Models,
    Tools,
    Voice,
    Storage,
    Help,
}

#[derive(Default)]
pub(crate) struct SettingsHub {
    selected: Option<Destination>,
    models_tab: ModelsTab,
}

impl SettingsHub {
    pub(crate) fn open_voice(&mut self) {
        self.selected = Some(Destination::Voice);
    }

    pub(crate) fn open_tools(&mut self) {
        self.selected = Some(Destination::Tools);
    }

    pub(super) fn shortcuts(&mut self, ui: &mut egui::Ui, text: &LocaleText) {
        let theme = AppTheme::from_ui(ui);
        let storage = text.storage();
        let buttons = [
            (
                Destination::Models,
                Icon::Priority,
                text.model_catalog.models_hub_button,
                theme.btn_priority(),
                Some(text.desktop_settings.usage_statistics_tooltip),
            ),
            (
                Destination::Tools,
                Icon::Download,
                text.auxiliary.managed_tools.downloaded_tools_button,
                theme.btn_tools(),
                None,
            ),
            (
                Destination::Voice,
                Icon::SettingsVoice,
                text.tts_playground.tts_settings_button,
                theme.btn_tts_settings(),
                None,
            ),
            (
                Destination::Storage,
                Icon::CleaningServices,
                storage.button,
                theme.btn_storage(),
                Some(storage.overview),
            ),
            (
                Destination::Help,
                Icon::AutoStories,
                text.shell.help_assistant_btn,
                theme.accent_help(),
                Some(text.shell.help_assistant_title),
            ),
        ];

        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().button_padding.x = f32::from(space::TIGHT);
            ui.spacing_mut().item_spacing.x = f32::from(space::TIGHT);
            for (destination, icon, label, fill, hint) in buttons {
                let response =
                    compact_filled_icon_button(ui, icon, label, fill, theme.on_accent(), 10);
                if response.clicked() {
                    self.selected = Some(destination);
                }
                if let Some(hint) = hint {
                    response.on_hover_text(hint);
                }
            }
        });
    }

    pub(super) fn storage_dialog(
        &mut self,
        ui: &mut egui::Ui,
        config: &mut Config,
        text: &LocaleText,
    ) -> bool {
        if self.selected != Some(Destination::Storage) {
            return false;
        }
        let result = storage::render(ui, config, text);
        if result.manage_tools {
            self.open_tools();
            ui.ctx().request_repaint();
        } else if result.closed {
            self.selected = None;
        }
        result.changed
    }

    pub(super) fn render(
        &mut self,
        ui: &mut egui::Ui,
        config: &mut Config,
        text: &LocaleText,
        usage_stats: impl FnOnce() -> UsageStore,
        download_manager: &mut DownloadManager,
    ) -> bool {
        self.shortcuts(ui, text);
        // The tools owner also polls follow-up work after its window closes.
        let mut tools = self.selected == Some(Destination::Tools);
        render_downloaded_tools_modal(&ui.ctx().clone(), ui, &mut tools, download_manager, text);

        let mut open = true;
        let changed = match self.selected {
            None => return false,
            Some(Destination::Tools) => {
                open = tools;
                false
            }
            Some(Destination::Models) => render_models_modal(
                ui,
                config,
                usage_stats,
                text,
                ProviderEnabled {
                    groq: config.use_groq,
                    gemini: config.use_gemini,
                    openrouter: config.use_openrouter,
                    nvidia: config.use_nvidia,
                    ollama: config.use_ollama,
                },
                ModelsHubState {
                    show_modal: &mut open,
                    tab: &mut self.models_tab,
                },
            ),
            Some(Destination::Voice) => render_tts_settings_modal(ui, config, text, &mut open),
            Some(Destination::Storage) => return self.storage_dialog(ui, config, text),
            Some(Destination::Help) => {
                crate::bg_thread::spawn(|| {
                    crate::gui::settings_ui::help_assistant::show_help_input();
                });
                open = false;
                false
            }
        };
        if !open {
            self.selected = None;
        }
        changed
    }
}
