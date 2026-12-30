use super::body::show_body;
use super::node::ChainNode;
use crate::config::Config;
use crate::gui::icons::{Icon, draw_icon_static};
use crate::gui::locale::LocaleText;
use crate::gui::theme::AppTheme;
use eframe::egui;
use egui_snarl::ui::{PinInfo, SnarlViewer};
use egui_snarl::{InPin, InPinId, NodeId, OutPin, OutPinId, Snarl};

pub struct ChainViewer<'a> {
    pub(super) viewport: Option<super::viewport::Viewport>,
    pub text: &'a LocaleText,
    pub ui_language: String,
    pub changed: bool,
    pub use_groq: bool,
    pub use_gemini: bool,
    pub use_openrouter: bool,
    pub use_ollama: bool,
    pub preset_type: String, // "image", "audio", "text"
}

impl<'a> ChainViewer<'a> {
    pub fn new(text: &'a LocaleText, config: &Config, preset_type: &str) -> Self {
        Self {
            viewport: None,
            text,
            ui_language: config.ui_language.clone(),
            changed: false,
            use_groq: config.use_groq,
            use_gemini: config.use_gemini,
            use_openrouter: config.use_openrouter,
            use_ollama: config.use_ollama,
            preset_type: preset_type.to_string(),
        }
    }

    /// Check if a model's provider is enabled
    pub fn is_provider_enabled(&self, provider: &str) -> bool {
        match provider {
            "groq" => self.use_groq,
            "google" | "gemini-live" => self.use_gemini,
            "openrouter" => self.use_openrouter,
            "ollama" => self.use_ollama,
            _ => true, // Unknown providers are enabled by default
        }
    }
}

impl<'a> SnarlViewer<ChainNode> for ChainViewer<'a> {
    fn current_transform(
        &mut self,
        transform: &mut egui::emath::TSTransform,
        _snarl: &mut Snarl<ChainNode>,
    ) {
        if let Some(viewport) = &mut self.viewport {
            viewport.apply(transform);
        }
    }

    fn final_node_rect(
        &mut self,
        _node: NodeId,
        rect: egui::Rect,
        _ui: &mut egui::Ui,
        _snarl: &mut Snarl<ChainNode>,
    ) {
        if let Some(viewport) = &mut self.viewport {
            viewport.include(rect);
        }
    }

    fn title(&mut self, node: &ChainNode) -> String {
        match node {
            ChainNode::Input { block_type, .. } => {
                let actual_type = if block_type == "input_adapter" {
                    self.preset_type.as_str()
                } else {
                    block_type.as_str()
                };
                let type_name = match actual_type {
                    "audio" => self.text.preset_editor.node_input_audio,
                    "image" => self.text.preset_editor.node_input_image,
                    "text" => self.text.preset_editor.node_input_text,
                    _ => "Input",
                };
                let prefix = self.text.preset_editor.node_input_prefix;
                format!("{} {}", prefix, type_name)
            }
            ChainNode::Special { .. } => {
                // Dynamic title based on preset type
                match self.preset_type.as_str() {
                    "image" => self
                        .text
                        .preset_editor
                        .node_special_image_to_text
                        .to_string(),
                    "audio" => self
                        .text
                        .preset_editor
                        .node_special_audio_to_text
                        .to_string(),
                    _ => self.text.preset_editor.node_special_default.to_string(),
                }
            }
            ChainNode::Process { .. } => self.text.preset_editor.node_process_title.to_string(),
        }
    }

    fn show_header(
        &mut self,
        node: NodeId,
        _inputs: &[InPin],
        _outputs: &[OutPin],
        ui: &mut egui::Ui,
        snarl: &mut Snarl<ChainNode>,
    ) {
        let node = &snarl[node];
        let width = super::card_width(node);
        ui.set_min_width(width);
        ui.horizontal(|ui| {
            ui.set_min_width(width);
            // Add icon based on node type
            match node {
                ChainNode::Input { block_type, .. } => {
                    ui.set_max_width(width);
                    let actual_type = if block_type == "input_adapter" {
                        self.preset_type.as_str()
                    } else {
                        block_type.as_str()
                    };
                    let icon = match actual_type {
                        "image" => Icon::Image,
                        "audio" => Icon::Microphone,
                        "text" => Icon::Text,
                        _ => Icon::Settings,
                    };
                    draw_icon_static(ui, icon, Some(crate::gui::icons::ICON_MD));

                    let type_name = match actual_type {
                        "audio" => self.text.preset_editor.node_input_audio,
                        "image" => self.text.preset_editor.node_input_image,
                        "text" => self.text.preset_editor.node_input_text,
                        _ => "Input",
                    };
                    let prefix = self.text.preset_editor.node_input_prefix;
                    ui.add(egui::Label::new(format!("{prefix} {type_name}")).wrap());
                }
                ChainNode::Process { .. } => {
                    draw_icon_static(ui, Icon::Settings, Some(crate::gui::icons::ICON_MD));
                    let title = self.text.preset_editor.node_process_title;
                    crate::gui::icons::arrow_label(ui, title, None, |rt| rt);
                }

                ChainNode::Special { .. } => {
                    draw_icon_static(ui, Icon::Settings, Some(crate::gui::icons::ICON_MD));
                    // Dynamic header based on preset type
                    let title = match self.preset_type.as_str() {
                        "image" => self.text.preset_editor.node_special_image_to_text,
                        "audio" => self.text.preset_editor.node_special_audio_to_text,
                        _ => self.text.preset_editor.node_special_default,
                    };
                    let header_color = AppTheme::from_ui(ui).node_special_title();
                    crate::gui::icons::arrow_label(ui, title, Some(header_color), move |rt| {
                        rt.color(header_color)
                    });
                }
            };
        });
    }

    // Use default header colors (no custom coloring)

    fn inputs(&mut self, node: &ChainNode) -> usize {
        match node {
            ChainNode::Input { .. } => 0, // Input nodes have no inputs
            ChainNode::Process { .. } | ChainNode::Special { .. } => 1, // Process nodes have 1 input
        }
    }

    fn outputs(&mut self, _node: &ChainNode) -> usize {
        1 // All nodes have 1 output
    }

    fn show_input(
        &mut self,
        _pin: &InPin,
        _ui: &mut egui::Ui,
        _snarl: &mut Snarl<ChainNode>,
    ) -> impl egui_snarl::ui::SnarlPin + 'static {
        // Green color for text connections
        PinInfo::circle().with_fill(AppTheme::from_ui(_ui).pin_input())
    }

    fn show_output(
        &mut self,
        _pin: &OutPin,
        _ui: &mut egui::Ui,
        _snarl: &mut Snarl<ChainNode>,
    ) -> impl egui_snarl::ui::SnarlPin + 'static {
        // Blue color for output
        PinInfo::circle().with_fill(AppTheme::from_ui(_ui).pin_output())
    }

    fn has_body(&mut self, _node: &ChainNode) -> bool {
        true
    }

    fn show_body(
        &mut self,
        node_id: NodeId,
        _inputs: &[InPin],
        _outputs: &[OutPin],
        ui: &mut egui::Ui,
        snarl: &mut Snarl<ChainNode>,
    ) {
        show_body(self, node_id, ui, snarl);
    }

    fn has_graph_menu(&mut self, _pos: egui::Pos2, _snarl: &mut Snarl<ChainNode>) -> bool {
        true
    }

    fn show_graph_menu(
        &mut self,
        pos: egui::Pos2,
        ui: &mut egui::Ui,
        snarl: &mut Snarl<ChainNode>,
    ) {
        let add_process_label = self.text.preset_editor.node_menu_add_normal;
        let add_special_label = match self.preset_type.as_str() {
            "image" => self.text.preset_editor.node_menu_add_special_image,
            "audio" => self.text.preset_editor.node_menu_add_special_audio,
            _ => self.text.preset_editor.node_menu_add_special_generic,
        };

        let add_process_clicked = {
            let resp = ui
                .horizontal(|ui| {
                    draw_icon_static(ui, Icon::Plus, Some(crate::gui::icons::ICON_MD));
                    crate::gui::icons::arrow_label(ui, add_process_label, None, |rt| rt);
                })
                .response
                .interact(egui::Sense::click());
            if resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            resp.clicked()
        };
        if add_process_clicked {
            snarl.insert_node(pos, ChainNode::default());
            self.changed = true;
            ui.close();
        }
        let add_special_clicked = self.preset_type != "text" && {
            let resp = ui
                .horizontal(|ui| {
                    draw_icon_static(ui, Icon::Star, Some(crate::gui::icons::ICON_MD));
                    crate::gui::icons::arrow_label(ui, add_special_label, None, |rt| rt);
                })
                .response
                .interact(egui::Sense::click());
            if resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            resp.clicked()
        };
        if add_special_clicked {
            let node = ChainNode::new_special(&self.preset_type);
            snarl.insert_node(pos, node);
            self.changed = true;
            ui.close();
        }
    }

    fn has_node_menu(&mut self, node: &ChainNode) -> bool {
        !node.is_input() // Only show menu for non-input nodes
    }

    fn show_node_menu(
        &mut self,
        node_id: NodeId,
        _inputs: &[InPin],
        _outputs: &[OutPin],
        ui: &mut egui::Ui,
        snarl: &mut Snarl<ChainNode>,
    ) {
        let delete_label = self.text.preset_editor.node_delete;

        ui.horizontal(|ui| {
            draw_icon_static(ui, Icon::Delete, Some(crate::gui::icons::ICON_MD));
            if ui.button(delete_label).clicked() {
                snarl.remove_node(node_id);
                self.changed = true;
                ui.close();
            }
        });
    }

    fn connect(&mut self, from: &OutPin, to: &InPin, snarl: &mut Snarl<ChainNode>) {
        self.changed |= connect_replacing_input(snarl, from.id, to.id);
    }

    fn disconnect(&mut self, from: &OutPin, to: &InPin, snarl: &mut Snarl<ChainNode>) {
        snarl.disconnect(from.id, to.id);
        self.changed = true;
    }
}

fn connect_replacing_input(snarl: &mut Snarl<ChainNode>, from: OutPinId, to: InPinId) -> bool {
    if from.node == to.node {
        return false;
    }
    let (Some(from_node), Some(to_node)) = (snarl.get_node(from.node), snarl.get_node(to.node))
    else {
        return false;
    };
    if to_node.is_input() || (to_node.is_special() && !from_node.is_input()) {
        return false;
    }
    if snarl
        .wires()
        .any(|(existing_from, existing_to)| existing_from == from && existing_to == to)
    {
        return false;
    }
    snarl.drop_inputs(to);
    snarl.connect(from, to)
}

#[cfg(test)]
mod connection_tests {
    use super::*;

    #[test]
    fn shared_fixture_replaces_the_occupied_input() {
        let fixture: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../parity-fixtures/preset-system/node-graph-editor.json"
        ))
        .unwrap();
        let case = fixture["cases"]
            .as_array()
            .unwrap()
            .iter()
            .find(|case| case["name"] == "new_connection_replaces_occupied_input")
            .unwrap();
        let mut snarl = Snarl::new();
        let nodes: Vec<_> = (0..3)
            .map(|_| snarl.insert_node(egui::Pos2::ZERO, ChainNode::default()))
            .collect();
        let edge = |value: &serde_json::Value| {
            (
                OutPinId {
                    node: nodes[value[0].as_u64().unwrap() as usize],
                    output: 0,
                },
                InPinId {
                    node: nodes[value[1].as_u64().unwrap() as usize],
                    input: 0,
                },
            )
        };
        for value in case["initial_connections"].as_array().unwrap() {
            let (from, to) = edge(value);
            assert!(connect_replacing_input(&mut snarl, from, to));
        }
        let (from, to) = edge(&case["new_connection"]);
        assert!(connect_replacing_input(&mut snarl, from, to));
        let expected: Vec<_> = case["expected_connections"]
            .as_array()
            .unwrap()
            .iter()
            .map(edge)
            .collect();
        assert_eq!(snarl.wires().collect::<Vec<_>>(), expected);
        assert!(!connect_replacing_input(&mut snarl, from, to));
        assert!(!connect_replacing_input(
            &mut snarl,
            OutPinId {
                node: nodes[2],
                output: 0
            },
            to
        ));
    }
}
