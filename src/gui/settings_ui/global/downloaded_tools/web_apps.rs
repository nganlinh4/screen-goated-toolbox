//! Downloaded Tools card for independently delivered mini-app interfaces.

use crate::gui::locale::LocaleText;
use eframe::egui;

use super::model_card::{ModelRowSpec, render_model_row};
use super::utils::tool_card;

const PROBE_PROMPT_DJ_WEB: &str = "downloaded-tools:prompt-dj-web";
const PROBE_LIVE_MUSIC: &str = "downloaded-tools:live-music";
const PROBE_TTS_PLAYGROUND_WEB: &str = "downloaded-tools:tts-playground-web";
const PROBE_TRANSLATION_GUMMY_WEB: &str = "downloaded-tools:translation-gummy-web";
const PROBE_IMAGE_TO_SVG_WEB: &str = "downloaded-tools:image-to-svg-web";

fn no_notice() -> Option<String> {
    None
}

pub(super) fn render_web_apps_card(ui: &mut egui::Ui, text: &LocaleText) {
    use crate::component_registry::web_assets::WebAssetComponent;

    let managed = &text.auxiliary.managed_tools;
    tool_card(ui, |ui| {
        ui.heading(managed.tool_web_apps_card);
        ui.label(managed.tool_desc_first_use_interface);
        ui.add_space(4.0);
        render_model_row(
            ui,
            text,
            &ModelRowSpec {
                model_probe: PROBE_PROMPT_DJ_WEB,
                model_title: text.shell.prompt_dj_btn,
                progress_key: WebAssetComponent::PromptDj.id(),
                model_notice: no_notice,
                is_model_downloaded: crate::overlay::prompt_dj::are_web_assets_installed,
                model_dir: crate::overlay::prompt_dj::web_assets_dir,
                download_model: crate::overlay::prompt_dj::download_web_assets,
                remove_model: crate::overlay::prompt_dj::remove_web_assets,
                is_available: None,
                description: None,
                space_before_notice: true,
            },
        );
        ui.add_space(8.0);
        render_model_row(
            ui,
            text,
            &ModelRowSpec {
                model_probe: PROBE_LIVE_MUSIC,
                model_title: managed.tool_prompt_dj_engine,
                progress_key: crate::component_registry::live_music::WORKER.id,
                model_notice: no_notice,
                is_model_downloaded: crate::overlay::prompt_dj::is_engine_installed,
                model_dir: crate::overlay::prompt_dj::engine_dir,
                download_model: crate::overlay::prompt_dj::download_engine,
                remove_model: crate::overlay::prompt_dj::remove_engine,
                is_available: None,
                description: Some(managed.tool_desc_prompt_dj_engine),
                space_before_notice: true,
            },
        );
        ui.add_space(8.0);
        render_model_row(
            ui,
            text,
            &ModelRowSpec {
                model_probe: PROBE_TTS_PLAYGROUND_WEB,
                model_title: text.tts_playground.tts_playground_title,
                progress_key: WebAssetComponent::TtsPlayground.id(),
                model_notice: no_notice,
                is_model_downloaded: crate::overlay::tts_playground::are_web_assets_installed,
                model_dir: crate::overlay::tts_playground::web_assets_dir,
                download_model: crate::overlay::tts_playground::download_web_assets,
                remove_model: crate::overlay::tts_playground::remove_web_assets,
                is_available: None,
                description: Some(managed.tool_desc_tts_playground_interface),
                space_before_notice: true,
            },
        );
        ui.add_space(8.0);
        render_model_row(
            ui,
            text,
            &ModelRowSpec {
                model_probe: PROBE_TRANSLATION_GUMMY_WEB,
                model_title: text.translation_gummy.translation_gummy_title,
                progress_key: WebAssetComponent::TranslationGummy.id(),
                model_notice: no_notice,
                is_model_downloaded: crate::overlay::translation_gummy::are_web_assets_installed,
                model_dir: crate::overlay::translation_gummy::web_assets_dir,
                download_model: crate::overlay::translation_gummy::download_web_assets,
                remove_model: crate::overlay::translation_gummy::remove_web_assets,
                is_available: None,
                description: None,
                space_before_notice: true,
            },
        );
        ui.add_space(8.0);
        render_model_row(
            ui,
            text,
            &ModelRowSpec {
                model_probe: PROBE_IMAGE_TO_SVG_WEB,
                model_title: text.shell.image_to_svg_title,
                progress_key: WebAssetComponent::ImageToSvg.id(),
                model_notice: no_notice,
                is_model_downloaded: crate::overlay::image_to_svg::are_web_assets_installed,
                model_dir: crate::overlay::image_to_svg::web_assets_dir,
                download_model: crate::overlay::image_to_svg::download_web_assets,
                remove_model: crate::overlay::image_to_svg::remove_web_assets,
                is_available: None,
                description: None,
                space_before_notice: true,
            },
        );
    });
}
