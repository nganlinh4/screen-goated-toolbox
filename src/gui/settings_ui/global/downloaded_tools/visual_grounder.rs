use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use crate::component_registry::visual_grounder;
use crate::gui::locale::LocaleText;
use eframe::egui;

use super::component_row::{ComponentState, RowAction, RowOperations, render_component_row};
use super::utils::{
    cached_probe, cached_u64, format_size, invalidate_probe_cache, invalidate_u64_cache,
    start_install, start_removal, tool_card,
};

const PROBE: &str = "downloaded-tools:visual-grounder";
const SIZE: &str = "downloaded-tools:visual-grounder-size";
const INSTALL: &str = "downloaded-tools:install-visual-grounder";

pub(super) fn render(ui: &mut egui::Ui, text: &LocaleText) {
    let managed = &text.auxiliary.managed_tools;
    tool_card(ui, |ui| {
        ui.heading(managed.tool_visual_grounder_card);
        ui.add_space(4.0);
        let state = if cached_probe(PROBE, visual_grounder::is_installed) {
            ComponentState::Installed {
                summary: format_size(cached_u64(SIZE, visual_grounder::installed_size)),
            }
        } else if !visual_grounder::delivery_available() {
            ComponentState::Unavailable
        } else {
            ComponentState::Missing
        };
        let operations = RowOperations {
            install: Some(INSTALL),
            removal: PROBE,
        };
        match render_component_row(ui, text, managed.tool_visual_grounder, operations, state) {
            Some(RowAction::Install) => start_install(INSTALL, install_grounder),
            Some(RowAction::Remove) => start_removal(
                PROBE,
                managed.tool_visual_grounder_card.to_string(),
                visual_grounder::remove,
                invalidate,
            ),
            None => {}
        }
        ui.label(managed.tool_desc_visual_grounder)
            .on_hover_text(managed.tool_visual_grounder_details);
    });
}

fn install_grounder() {
    let cancelled = Arc::new(AtomicBool::new(false));
    let title = visual_grounder::download_title();
    let badge = crate::overlay::auto_copy_badge::DownloadProgressBadge::new(&title);
    let result = visual_grounder::ensure(&cancelled, |done, total| {
        badge.report(done, total);
    });
    badge.finish();
    if let Err(error) = result {
        let name = visual_grounder::localized_name();
        crate::component_registry::install_notice::notify_install_failed(&name, &error, &cancelled);
    }
    invalidate();
}

fn invalidate() {
    invalidate_probe_cache(PROBE);
    invalidate_u64_cache(SIZE);
}
