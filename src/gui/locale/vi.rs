use super::LocaleText;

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
mod realtime;
mod screen_translate;
mod shell;
mod tool_runtime;
mod translation_gummy;
mod tts_advanced;
mod tts_playground;
mod tts_settings;
mod workspace;

const BADGE: super::BadgeLocaleText = badge::get();
const WORKSPACE: super::WorkspaceLocaleText = workspace::get();
const PRESET_BASICS: super::PresetBasicsLocaleText = preset_basics::get();
const DESKTOP_SETTINGS: super::DesktopSettingsLocaleText = desktop_settings::get();
const PRESET_EDITOR: super::PresetEditorLocaleText = preset_editor::get();
const GLOBAL_SETTINGS: super::GlobalSettingsLocaleText = global_settings::get();
const TTS_PLAYGROUND: super::TtsPlaygroundLocaleText = tts_playground::get();
const MODEL_CATALOG: super::ModelCatalogLocaleText = model_catalog::get();
const TTS_ADVANCED: super::TtsAdvancedLocaleText = tts_advanced::get();
const REALTIME: super::RealtimeLocaleText = realtime::get();
const LIVE_TRANSLATE: super::LiveTranslateLocaleText = live_translate::get();
const SCREEN_TRANSLATE: super::ScreenTranslateLocaleText = screen_translate::get();
const TRANSLATION_GUMMY: super::TranslationGummyLocaleText = translation_gummy::get();
const TOOL_RUNTIME: super::ToolRuntimeLocaleText = tool_runtime::get();
const OVERLAY: super::OverlayLocaleText = overlay::get();
const AUXILIARY: super::AuxiliaryLocaleText = auxiliary::get();
const FAILURE: super::FailureLocaleText = failure::get();

pub fn get() -> LocaleText {
    LocaleText {
        locale_code: "vi",
        badge: BADGE,
        workspace: WORKSPACE,
        preset_basics: PRESET_BASICS,
        desktop_settings: DESKTOP_SETTINGS,
        preset_editor: PRESET_EDITOR,
        global_settings: GLOBAL_SETTINGS,
        tts_playground: TTS_PLAYGROUND,
        model_catalog: MODEL_CATALOG,
        tts_settings: tts_settings::get(),
        tts_advanced: TTS_ADVANCED,
        realtime: REALTIME,
        live_translate: LIVE_TRANSLATE,
        screen_translate: SCREEN_TRANSLATE,
        shell: shell::get(),
        translation_gummy: TRANSLATION_GUMMY,
        tool_runtime: TOOL_RUNTIME,
        overlay: OVERLAY,
        auxiliary: AUXILIARY,
        failure: FAILURE,
        computer_control: computer_control::get(),
    }
}
