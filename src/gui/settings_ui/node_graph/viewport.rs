//! Keep the initial view fitted to the measured cards. Snarl's initial placement
//! knows only node origins, before headers and editors have been laid out.

use eframe::egui::{self, Rect, emath::TSTransform};

const PADDING: f32 = 8.0;
pub(super) const MIN_SCALE: f32 = 0.2;

fn reset_id() -> egui::Id {
    egui::Id::unique("snarl_reset_view")
}

/// Fit the rebuilt graph on its next layout, even after a manual pan or zoom.
pub fn request_node_graph_view_reset(ctx: &egui::Context) {
    ctx.data_mut(|d| d.insert_temp(reset_id(), true));
}

#[derive(Clone, Copy)]
struct Frame {
    canvas: Rect,
    nodes: Rect,
    transform: TSTransform,
    automatic: bool,
    measuring: bool,
}

pub(super) struct Viewport {
    previous: Option<Frame>,
    current: Frame,
}

impl Viewport {
    pub(super) fn load(ui: &egui::Ui, id: egui::Id, min_size: egui::Vec2) -> Self {
        let previous = ui.data_mut(|data| {
            if data.remove_temp::<bool>(reset_id()).unwrap_or(false) {
                None
            } else {
                data.get_temp::<Frame>(id)
            }
        });
        // The graph uses Frame::NONE, so the allocation is the canvas.
        let available = ui.available_rect_before_wrap();
        let canvas = Rect::from_min_size(available.min, available.size().max(min_size));
        Self {
            previous,
            current: Frame {
                canvas,
                nodes: Rect::NOTHING,
                transform: TSTransform::IDENTITY,
                automatic: true,
                measuring: true,
            },
        }
    }

    pub(super) fn apply(&mut self, transform: &mut TSTransform) {
        let frame = &mut self.current;
        if let Some(old) = self.previous {
            // Snarl applies wheel zoom and panning before this callback. Respect
            // that intent, including when the user later resizes the window.
            frame.automatic = old.automatic && old.transform == *transform;
            frame.measuring = frame.automatic && old.measuring;
            let canvas = frame.canvas.shrink(PADDING);
            if frame.automatic
                && (old.measuring || old.canvas != frame.canvas)
                && canvas.is_finite()
                && canvas.is_positive()
                && old.nodes.is_finite()
                && old.nodes.is_positive()
            {
                let scale = (canvas.size() / old.nodes.size())
                    .min_elem()
                    .clamp(MIN_SCALE, 1.0);
                transform.scaling = scale;
                transform.translation =
                    canvas.center().to_vec2() - old.nodes.center().to_vec2() * scale;
            } else if !frame.automatic && frame.canvas.is_finite() && old.canvas.is_finite() {
                transform.translation += frame.canvas.center() - old.canvas.center();
            }
        }
        frame.transform = *transform;
    }

    pub(super) fn include(&mut self, rect: Rect) {
        self.current.nodes = self.current.nodes.union(rect);
    }

    pub(super) fn store(mut self, ui: &egui::Ui, id: egui::Id) {
        let frame = &mut self.current;
        if frame.measuring
            && let Some(old) = self.previous
        {
            // After layout settles, typing in a node or moving a card must
            // never move the canvas underneath the pointer.
            frame.measuring = frame.nodes.is_finite()
                && (old.nodes.min.distance(frame.nodes.min) > 0.5
                    || old.nodes.max.distance(frame.nodes.max) > 0.5);
        }
        if frame.measuring && frame.nodes.is_finite() {
            ui.ctx().request_discard("Measure preset graph cards");
        }
        ui.data_mut(|data| data.insert_temp(id, *frame));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::gui::locale::LocaleText;
    use crate::gui::settings_ui::node_graph::{ChainNode, render_node_graph};
    use egui::{Event, Pos2, Vec2, pos2, vec2};
    use egui_snarl::Snarl;

    fn draw(
        context: &egui::Context,
        config: &Config,
        graph: &mut Snarl<ChainNode>,
        size: Vec2,
        events: Vec<Event>,
    ) -> Frame {
        let locale = LocaleText::get(&config.ui_language);
        let mut measured = None;
        crate::gui::test_support::run_ui(
            context,
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                events,
                ..Default::default()
            },
            |ui| {
                let id = ui.make_persistent_id("chain_graph");
                assert!(!render_node_graph(
                    ui, graph, config, "image", &locale, 300.0
                ));
                measured = ui.data(|data| data.get_temp::<Frame>(id));
            },
        );
        measured.unwrap()
    }

    fn graph() -> Snarl<ChainNode> {
        let mut graph = Snarl::new();
        graph.insert_node(pos2(-50.0, 20.0), ChainNode::default());
        graph.insert_node(pos2(400.0, 240.0), ChainNode::default());
        graph
    }

    fn assert_fitted(frame: Frame) {
        assert!(frame.automatic && !frame.measuring);
        let visible = frame.transform * frame.nodes;
        assert!(visible.is_finite() && visible.is_positive());
        assert!(
            frame.canvas.contains_rect(visible),
            "{visible:?} outside {:?}",
            frame.canvas
        );
        assert!(frame.canvas.center().distance(visible.center()) < 1.0);
    }

    #[test]
    fn measured_cards_fit_and_settle_through_resizes() {
        let config = Config::default();
        let ctx = egui::Context::default();
        let mut graph = graph();
        for size in [vec2(380.0, 490.0), vec2(1450.0, 950.0), vec2(490.0, 330.0)] {
            let mut frame = || draw(&ctx, &config, &mut graph, size, vec![]);
            frame();
            frame();
            let settled = frame();
            assert_fitted(settled);
            assert_eq!(settled.transform, frame().transform);
        }
    }

    #[test]
    fn input_controls_leave_space_for_the_connected_editor_in_each_locale() {
        use crate::gui::settings_ui::node_graph::blocks_to_snarl;

        for language in ["en", "vi", "ko"] {
            let context = egui::Context::default();
            crate::gui::configure_fonts(&context);
            let config = Config {
                ui_language: language.to_owned(),
                ..Config::default()
            };
            let preset = config
                .presets
                .iter()
                .find(|preset| preset.preset_type == "image")
                .unwrap();
            let mut graph = blocks_to_snarl(
                &preset.blocks,
                &preset.block_connections,
                preset.graph_explicit,
                &preset.preset_type,
            );
            let before: Vec<_> = graph.node_ids().map(|(_, node)| node.to_block()).collect();
            let mut last = None;
            for _ in 0..3 {
                last = Some(draw(
                    &context,
                    &config,
                    &mut graph,
                    vec2(372.0, 475.0),
                    Vec::new(),
                ));
            }
            let settled = last.unwrap();
            assert_fitted(settled);
            assert!(
                settled.transform.scaling >= 0.8,
                "{language}: {:?}",
                settled.nodes
            );
            let after: Vec<_> = graph.node_ids().map(|(_, node)| node.to_block()).collect();
            assert_eq!(before, after);
        }
    }

    #[test]
    fn user_zoom_survives_layout_until_an_explicit_reset() {
        let config = Config::default();
        let ctx = egui::Context::default();
        let mut graph = graph();
        let small = vec2(430.0, 500.0);
        let large = vec2(1250.0, 840.0);
        let mut frame = |size, events| draw(&ctx, &config, &mut graph, size, events);
        frame(small, vec![]);
        frame(small, vec![]);
        let before = frame(small, vec![]);
        let pointer = before.canvas.center();
        let zoomed = frame(small, vec![Event::PointerMoved(pointer), Event::Zoom(1.2)]);
        assert!(!zoomed.automatic && zoomed.transform.scaling > before.transform.scaling);
        let resized = frame(large, vec![]);
        assert_eq!(resized.transform.scaling, zoomed.transform.scaling);
        let focused = zoomed.transform.inverse() * pointer;
        assert!((resized.transform * focused).distance(resized.canvas.center()) < 0.1);
        request_node_graph_view_reset(&ctx);
        frame(large, vec![]);
        assert_fitted(frame(large, vec![]));
    }
}
