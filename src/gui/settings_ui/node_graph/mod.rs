pub mod body;
pub mod conversion;
#[cfg(test)]
mod editor_chrome_parity_tests;
pub mod node;
pub mod utils;
pub mod viewer;
mod viewport;

pub use conversion::{blocks_to_snarl, graph_connections_valid, save_graph_to_preset};
pub use node::ChainNode;
pub use viewer::ChainViewer;
pub use viewport::request_node_graph_view_reset;

use crate::config::Config;
use crate::gui::locale::LocaleText;
use eframe::egui;
use egui_snarl::ui::{SnarlStyle, SnarlWidget};
use egui_snarl::{InPinId, OutPinId, Snarl};
use std::collections::HashMap;

const EDITOR_WIDTH: f32 = 170.0;
const INPUT_WIDTH: f32 = 104.0;

fn card_width(node: &ChainNode) -> f32 {
    if node.is_input() {
        INPUT_WIDTH
    } else {
        EDITOR_WIDTH
    }
}

/// Render the node graph in the preset editor.
///
/// `min_height` forces the canvas to at least that many points tall. snarl
/// sizes its canvas from `available_size_before_wrap().max(min_size)`, so this
/// is the only reliable way to make the graph fill the remaining space —
/// `ui.set_min_height` grows the min rect, which snarl's sizing ignores.
pub fn render_node_graph(
    ui: &mut egui::Ui,
    snarl: &mut Snarl<ChainNode>,
    config: &Config,
    preset_type: &str,
    text: &LocaleText,
    min_height: f32,
) -> bool {
    let mut viewer = ChainViewer::new(text, config, preset_type);
    // Flatten snarl's own canvas frame — its default `Frame::canvas` draws a
    // separate fill + border, which (inside the wrapping card frame) produced a
    // nested border and a mismatched padded band. With it transparent, the card
    // frame around the graph is the ONLY surface. The grid pattern is kept.
    let style = SnarlStyle {
        bg_frame: Some(egui::Frame::NONE),
        min_scale: Some(viewport::MIN_SCALE),
        ..SnarlStyle::default()
    };

    let id = ui.make_persistent_id("chain_graph");
    let min_size = egui::vec2(0.0, min_height);
    viewer.viewport = Some(viewport::Viewport::load(ui, id, min_size));
    SnarlWidget::new()
        .id(id)
        .style(style)
        .min_size(min_size)
        .show(snarl, &mut viewer, ui);
    if let Some(viewport) = viewer.viewport.take() {
        viewport.store(ui, id);
    }

    if !ui.is_enabled() {
        return false;
    }

    // Constraint Enforcement: Post-update cleanup
    // 1. No self-loops
    // 2. Single connection per input
    // 3. (Added) Single connection per output? No, fan-out is allowed.

    let mut to_disconnect = Vec::new();
    let mut input_count: HashMap<InPinId, Vec<OutPinId>> = HashMap::new();

    for (out, inp) in snarl.wires() {
        if out.node == inp.node {
            to_disconnect.push((out, inp));
        } else {
            input_count.entry(inp).or_default().push(out);
        }
    }

    for (_inp, sources) in input_count {
        if sources.len() > 1 {
            // More than 1 connection: Keep the last one encountered (arbitrary but consistent)
            // discard all but last
            for &src in sources.iter().take(sources.len() - 1) {
                // We re-construct iterator to find inp... wait sources is OutPinIDs
                // We need (OutPinId, InPinId) to disconnect
                // But disconnect takes (Out, In)? Yes.
                to_disconnect.push((src, _inp));
            }
        }
    }

    let mut cleanup_changed = false;
    for (out, inp) in to_disconnect {
        snarl.disconnect(out, inp);
        cleanup_changed = true;
    }

    viewer.changed || cleanup_changed
}
