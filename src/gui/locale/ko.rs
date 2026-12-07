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

pub fn get() -> LocaleText {
    LocaleText {
        locale_code: "ko",
        badge: badge::get(),
        workspace: workspace::get(),
        preset_basics: preset_basics::get(),
        desktop_settings: desktop_settings::get(),
        preset_editor: preset_editor::get(),
        global_settings: global_settings::get(),
        tts_playground: tts_playground::get(),
        model_catalog: model_catalog::get(),
        tts_settings: tts_settings::get(),
        tts_advanced: tts_advanced::get(),
        realtime: realtime::get(),
        live_translate: live_translate::get(),
        screen_translate: screen_translate::get(),
        shell: shell::get(),
        translation_gummy: translation_gummy::get(),
        tool_runtime: tool_runtime::get(),
        overlay: overlay::get(),
        auxiliary: auxiliary::get(),
        failure: failure::get(),
        computer_control: computer_control::get(),
    }
}
