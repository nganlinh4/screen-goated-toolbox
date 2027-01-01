use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use crate::component_registry::ai_worker::launch;
use crate::component_registry::screen_text_detector::{self as detector, WORKER};
use crate::gui::locale::LocaleText;
use eframe::egui;

use super::component_row::{ComponentState, RowAction, RowOperations, render_component_row};
use super::utils::{
    cached_probe, cached_u64, format_size, invalidate_probe_cache, invalidate_u64_cache,
    start_install, start_removal, tool_card,
};

const PROBE: &str = "downloaded-tools:screen-text-detector";
const SIZE: &str = "downloaded-tools:screen-text-detector-size";
const INSTALL: &str = "downloaded-tools:install-screen-text-detector";

pub(super) fn render(ui: &mut egui::Ui, text: &LocaleText) {
    let managed = &text.auxiliary.managed_tools;
    tool_card(ui, |ui| {
        ui.heading(managed.tool_screen_translate_card);
        ui.add_space(4.0);
        let state = if cached_probe(PROBE, || WORKER.is_installed()) {
            ComponentState::Installed {
                summary: format_size(cached_u64(SIZE, || WORKER.installed_size())),
            }
        } else {
            ComponentState::Missing
        };
        let operations = RowOperations {
            install: Some(INSTALL),
            removal: PROBE,
        };
        match render_component_row(
            ui,
            text,
            managed.tool_screen_translate_detector,
            operations,
            state,
        ) {
            Some(RowAction::Install) => {
                let name = managed.tool_screen_translate_detector;
                start_install(INSTALL, move || {
                    let _ = launch::install(&WORKER, name, &Arc::new(AtomicBool::new(false)));
                    invalidate();
                });
            }
            Some(RowAction::Remove) => start_removal(
                PROBE,
                managed.tool_screen_translate_card.to_string(),
                detector::remove,
                invalidate,
            ),
            None => {}
        }
        ui.label(managed.tool_desc_screen_translate_detector);
    });
}

fn invalidate() {
    invalidate_probe_cache(PROBE);
    invalidate_u64_cache(SIZE);
}
