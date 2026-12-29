mod auxiliary;
mod badge;
mod computer_control;
mod desktop_settings;
mod download;
mod failure;
mod global_settings;
mod live_translate;
mod managed_tools;
mod model_catalog;
mod overlay;
mod preset_basics;
mod preset_editor;
mod preset_names;
mod realtime;
mod screen_translate;
mod shell;
#[cfg(not(feature = "recorder-worker"))]
pub(crate) mod storage;
mod text;
mod tips;
mod tool_runtime;
mod translation_gummy;
mod tts_advanced;
mod tts_playground;
mod tts_settings;
mod workspace;

pub use auxiliary::AuxiliaryLocaleText;
pub use badge::BadgeLocaleText;
pub use computer_control::ComputerControlLocaleText;
pub use desktop_settings::DesktopSettingsLocaleText;
pub use download::DownloadLocaleText;
pub use failure::FailureLocaleText;
pub use global_settings::GlobalSettingsLocaleText;
pub use live_translate::LiveTranslateLocaleText;
pub use managed_tools::ManagedToolsLocaleText;
pub use model_catalog::ModelCatalogLocaleText;
pub use overlay::OverlayLocaleText;
pub use preset_basics::PresetBasicsLocaleText;
pub use preset_editor::PresetEditorLocaleText;
pub use preset_names::get_localized_preset_name;
pub use realtime::RealtimeLocaleText;
pub use screen_translate::ScreenTranslateLocaleText;
pub use shell::ShellLocaleText;
pub use text::LocaleText;
pub use tips::UsageTipSection;
#[cfg(not(feature = "recorder-worker"))]
pub use tips::{UsageTip, UsageTipCategory};
pub use tool_runtime::ToolRuntimeLocaleText;
pub use translation_gummy::TranslationGummyLocaleText;
pub use tts_advanced::TtsAdvancedLocaleText;
pub use tts_playground::TtsPlaygroundLocaleText;
pub use tts_settings::TtsSettingsLocaleText;
pub use workspace::WorkspaceLocaleText;

mod en;
mod ko;
mod vi;

#[cfg(test)]
mod tests;

/// A UI language with its own strings; any other code falls back to English.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum UiLanguage {
    En,
    Ko,
    Vi,
}

impl UiLanguage {
    fn from_code(lang_code: &str) -> Self {
        match lang_code {
            "vi" => Self::Vi,
            "ko" => Self::Ko,
            _ => Self::En,
        }
    }
}

impl LocaleText {
    pub fn get(lang_code: &str) -> Self {
        match UiLanguage::from_code(lang_code) {
            UiLanguage::Vi => vi::get(),
            UiLanguage::Ko => ko::get(),
            UiLanguage::En => en::get(),
        }
    }

    pub fn hotkey_conflict_message(&self, conflict: &crate::config::HotkeyConflict) -> String {
        use crate::config::{GlobalHotkeyOwner, HotkeyConflict};

        match conflict {
            HotkeyConflict::Global { owner, hotkey_name } => {
                let owner_name = match owner {
                    GlobalHotkeyOwner::ScreenRecord => self.tool_runtime.screen_record_btn,
                    GlobalHotkeyOwner::ScreenTranslate => {
                        self.screen_translate.screen_translate_title
                    }
                    GlobalHotkeyOwner::LiveTranslate => self.live_translate.live_translate_title,
                    GlobalHotkeyOwner::TranslationGummy => {
                        self.translation_gummy.translation_gummy_title
                    }
                    GlobalHotkeyOwner::ComputerControl => self.shell.computer_control_title,
                };
                self.preset_basics
                    .hotkey_conflict_global_fmt
                    .replace("{hotkey}", hotkey_name)
                    .replace("{owner}", owner_name)
            }
            HotkeyConflict::Preset {
                hotkey_name,
                preset_name,
            } => self
                .preset_basics
                .hotkey_conflict_preset_fmt
                .replace("{hotkey}", hotkey_name)
                .replace("{preset}", preset_name),
        }
    }
}
