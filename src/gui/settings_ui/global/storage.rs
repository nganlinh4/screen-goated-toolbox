//! Storage accounting starts when the dialog opens. The UI thread owns no file work.
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui;
use parking_lot::Mutex;

#[path = "storage_limits.rs"]
mod limits;
use super::format_size as size;
use crate::config::Config;
use crate::gui::{
    locale::LocaleText,
    theme::{AppTheme, space},
    widgets::{dialog_header, material_modal},
};
use crate::storage_usage::{self, Cleaned, Group, Usage};
use crate::task_runtime::{self, TaskClass};

#[derive(Clone, Default)]
struct View {
    usage: Option<Arc<Usage>>,
    cleaned: Option<Cleaned>,
    recorder_ready: bool,
    busy: bool,
    failed: Option<Action>,
    measure_after: Option<Instant>,
    recorder_recheck: Option<Instant>,
}

impl View {
    fn edited(&mut self, now: Instant, recorder: bool) {
        // Also refresh after a no-op or a failed submission. The writer's
        // completion normally supersedes this fallback before it runs.
        self.measure_after = Some(now + Duration::from_millis(350));
        if recorder {
            // The external editor receives settings asynchronously and has
            // no completion message. Bound the follow-up to this open view.
            self.recorder_recheck = Some(now + Duration::from_secs(3));
        }
    }

    fn measurement_delay(&mut self, now: Instant) -> Option<Duration> {
        if self.busy {
            return None;
        }
        if self.recorder_recheck.is_some_and(|at| at <= now) {
            self.recorder_recheck = None;
            self.measure_after = Some(now);
        }
        self.measure_after
            .or(self.recorder_recheck)
            .map(|at| at.saturating_duration_since(now))
    }
}

type Shared = Arc<Mutex<View>>;

/// Only invalidate a previously opened dialog. File work remains on the
/// maintenance queue, including when several writers finish in one frame.
pub(crate) fn retention_finished() {
    let context = crate::gui::GUI_CONTEXT
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .clone();
    if let Some(ctx) = context {
        refresh_after_write(&ctx);
    }
}

fn refresh_after_write(ctx: &egui::Context) {
    if let Some(state) = ctx.data(|data| data.get_temp::<Shared>(modal_id())) {
        state.lock().measure_after = Some(Instant::now());
        ctx.request_repaint();
    }
}

#[derive(Clone)]
enum Action {
    Measure,
    Clean(Arc<Usage>),
    Recordings,
}

fn start(state: &Shared, ctx: &egui::Context, action: Action) {
    {
        let mut view = state.lock();
        if view.busy {
            return;
        }
        if !matches!(action, Action::Recordings) {
            view.measure_after = None;
        }
        view.busy = true;
        view.failed = None;
        view.cleaned = None;
    }
    let shared = Arc::clone(state);
    let repaint = ctx.clone();
    let request = action.clone();
    let queued = task_runtime::spawn(TaskClass::Maintenance, "settings-storage", move |_| {
        match request {
            Action::Recordings => {
                let failed = storage_usage::open_recordings().is_err();
                let mut view = shared.lock();
                view.failed = failed.then_some(Action::Recordings);
                view.busy = false;
            }
            other => {
                let prior = match &other {
                    Action::Clean(usage) => Some(usage.as_ref()),
                    _ => None,
                };
                let (usage, cleaned) = storage_usage::refresh(prior);
                let recorder_ready =
                    usage.recordings_folder && crate::component_registry::recorder::is_installed();
                let mut view = shared.lock();
                // A later write can finish while the scan is walking the
                // directory. Keep the previous reading until the next pass.
                if view.measure_after.is_none() || view.usage.is_none() {
                    view.usage = Some(Arc::new(usage));
                    view.recorder_ready = recorder_ready;
                }
                view.cleaned = cleaned;
                view.busy = false;
            }
        }
        repaint.request_repaint();
    });
    if queued.is_err() {
        let mut view = state.lock();
        view.busy = false;
        view.failed = Some(action);
        ctx.request_repaint();
    }
}

fn note(ui: &mut egui::Ui, text: impl Into<String>) -> egui::Response {
    let color = AppTheme::from_ui(ui).on_surface_variant();
    // The two-column layout justifies widgets. Keep word spacing natural in
    // multi-line warnings and explanations.
    ui.vertical(|ui| {
        ui.add(egui::Label::new(egui::RichText::new(text.into()).size(13.0).color(color)).wrap())
    })
    .inner
}

fn row(ui: &mut egui::Ui, name: &str, bytes: u64, total: u64) {
    let theme = AppTheme::from_ui(ui);
    ui.horizontal_top(|ui| {
        let width = (ui.available_width() - 92.0).max(60.0);
        ui.allocate_ui_with_layout(
            egui::vec2(width, 17.0),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                ui.add(egui::Label::new(name).wrap());
            },
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
            ui.label(egui::RichText::new(size(bytes)).monospace());
        });
    });
    let (track, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 3.0), egui::Sense::hover());
    ui.painter()
        .rect_filled(track, 1.5, theme.on_surface_variant().gamma_multiply(0.16));
    let mut used = track;
    used.set_width(track.width() * (bytes as f32 / total.max(1) as f32));
    ui.painter().rect_filled(used, 1.5, theme.accent_fill());
    ui.add_space(f32::from(space::GAP));
}

fn breakdown(
    ui: &mut egui::Ui,
    text: &LocaleText,
    tools: &mut bool,
    state: &Shared,
    view: &View,
    usage: &Arc<Usage>,
) {
    let labels = text.storage();
    let theme = AppTheme::from_ui(ui);
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(size(usage.total())).size(22.0).strong());
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui
                .add_enabled(!view.busy, egui::Button::new(labels.refresh))
                .clicked()
            {
                start(state, ui.ctx(), Action::Measure);
            }
            if view.busy || view.measure_after.is_some() {
                ui.spinner().on_hover_text(labels.checking);
            }
        });
    });
    note(ui, labels.scope);
    if usage.incomplete {
        ui.colored_label(theme.danger_text(), labels.partial);
    }
    ui.add_space(6.0);
    let mut by_size = Group::ALL;
    by_size.sort_by_key(|&group| std::cmp::Reverse(usage.bytes(group)));
    for group in by_size {
        let bytes = usage.bytes(group);
        if bytes > 0 {
            row(ui, labels.categories[group as usize], bytes, usage.total());
        }
    }
    ui.add_space(5.0);
    ui.horizontal_wrapped(|ui| {
        if view.recorder_ready && ui.button(labels.open_recorder).clicked() {
            crate::overlay::screen_record::show_screen_record();
        }
        if usage.recordings_folder
            && ui
                .add_enabled(!view.busy, egui::Button::new(labels.recordings))
                .clicked()
        {
            start(state, ui.ctx(), Action::Recordings);
        }
        if ui.button(labels.manage_tools).clicked() {
            *tools = true;
        }
    });
}

fn caches(ui: &mut egui::Ui, text: &LocaleText, state: &Shared, view: &View) {
    let Some(usage) = &view.usage else {
        return;
    };
    let labels = text.storage();
    let theme = AppTheme::from_ui(ui);
    ui.add_space(6.0);
    ui.separator();
    ui.horizontal_wrapped(|ui| {
        ui.label(egui::RichText::new(labels.caches).size(15.0).strong());
        let action = match (usage.recorder_candidates > 0, usage.can_clean_browser()) {
            (true, true) => Some(labels.clean),
            (true, false) => Some(labels.clean_recorder),
            (false, true) => Some(labels.clean_browser),
            (false, false) => None,
        };
        if let Some(label) = action
            && ui
                .add_enabled(!view.busy, egui::Button::new(label))
                .clicked()
        {
            start(state, ui.ctx(), Action::Clean(Arc::clone(usage)));
        }
    });
    if matches!(view.failed, Some(Action::Clean(_))) {
        ui.colored_label(theme.danger_text(), labels.cleanup_failed);
    }
    if !usage.can_clean()
        && usage.pending_count() == 0
        && view
            .cleaned
            .is_none_or(|result| result.recorder_bytes == 0 && !result.skipped)
    {
        note(ui, labels.empty_cache);
        return;
    }
    if usage.recorder_candidates > 0 {
        note(
            ui,
            labels
                .cache_estimate
                .replace("{size}", &size(usage.recorder_candidates)),
        );
    }
    if usage.disk_cache > 0 {
        note(
            ui,
            labels
                .browser_cache
                .replace("{size}", &size(usage.disk_cache)),
        )
        .on_hover_ui(|ui| {
            ui.label(
                labels
                    .browser_hint
                    .replace("{limit}", &size(storage_usage::HIGH_WATER_BYTES)),
            );
        });
    }
    if usage.can_clean_browser() && usage.pending_count() > 0 {
        note(ui, labels.partial_pending);
    } else if usage.pending_count() > 0 {
        note(ui, labels.pending);
    } else if usage.can_clean_browser() {
        note(ui, labels.browser_timing);
    }
    if usage.can_clean() || usage.pending_count() != 0 {
        note(ui, labels.scope_clean);
    }
    if let Some(result) = view.cleaned {
        if result.recorder_bytes > 0 {
            note(
                ui,
                labels
                    .cleaned
                    .replace("{size}", &size(result.recorder_bytes)),
            );
        }
        if result.skipped {
            ui.colored_label(theme.danger_text(), labels.skipped);
        }
    }
}

fn usage_panel(
    ui: &mut egui::Ui,
    text: &LocaleText,
    tools: &mut bool,
    state: &Shared,
    view: &View,
) {
    let labels = text.storage();
    let danger = AppTheme::from_ui(ui).danger_text();
    match view.failed {
        Some(Action::Recordings) => {
            ui.colored_label(danger, labels.recordings_failed);
        }
        Some(Action::Measure) => {
            ui.colored_label(danger, labels.measure_failed);
            if view.usage.is_none() && ui.button(labels.refresh).clicked() {
                start(state, ui.ctx(), Action::Measure);
            }
        }
        Some(Action::Clean(_)) | None => {}
    }
    if view.usage.is_none() && view.failed.is_none() {
        if !view.busy {
            start(state, ui.ctx(), Action::Measure);
        }
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(labels.checking);
        });
    }
    if let Some(usage) = &view.usage {
        breakdown(ui, text, tools, state, view, usage);
    }
}

fn body(
    ui: &mut egui::Ui,
    config: &mut Config,
    text: &LocaleText,
    tools: &mut bool,
    state: &Shared,
) -> bool {
    let view = state.lock().clone();
    let recorder_settings = |config: &Config| {
        (
            config.max_screen_record_projects,
            config.max_screen_record_recent_uploads,
            config.auto_delete_recorded_projects,
        )
    };
    let before = recorder_settings(config);
    let mut changed = false;
    // Keep the limits in the same position while the file scan finishes.
    if ui.available_width() >= TWO_COLUMNS {
        ui.scope(|ui| {
            let gap = ui.spacing().item_spacing.x;
            ui.spacing_mut().item_spacing.x = 2.0 * f32::from(space::CARD);
            ui.columns(2, |columns| {
                for column in columns.iter_mut() {
                    column.spacing_mut().item_spacing.x = gap;
                }
                changed = limits::render(&mut columns[0], config, text.storage());
                caches(&mut columns[0], text, state, &view);
                usage_panel(&mut columns[1], text, tools, state, &view);
            });
        });
    } else {
        changed = limits::render(ui, config, text.storage());
        ui.add_space(6.0);
        ui.separator();
        usage_panel(ui, text, tools, state, &view);
        caches(ui, text, state, &view);
    }
    let now = Instant::now();
    if changed {
        state
            .lock()
            .edited(now, before != recorder_settings(config));
        ui.ctx().request_repaint();
    }
    let delay = state.lock().measurement_delay(now);
    if let Some(delay) = delay {
        if delay.is_zero() {
            start(state, ui.ctx(), Action::Measure);
        } else {
            ui.ctx().request_repaint_after(delay);
        }
    }
    changed
}

/// A hidden panel can miss changes from the recorder, browser or Tools dialog.
/// Refresh once on return, without scanning storage on every settings frame.
fn returned_to_panel(ctx: &egui::Context, id: egui::Id, frame: u64) -> bool {
    ctx.data_mut(|data| {
        let previous = data.get_temp::<u64>(id);
        data.insert_temp(id, frame);
        previous.is_some_and(|last| frame.saturating_sub(last) > 1)
    })
}

#[derive(Default)]
pub(super) struct Outcome {
    pub changed: bool,
    pub closed: bool,
    pub manage_tools: bool,
}

fn modal_id() -> egui::Id {
    egui::Id::unique("storage-dialog")
}

const TWO_COLUMNS: f32 = 844.0;

pub(super) fn render(ui: &mut egui::Ui, config: &mut Config, text: &LocaleText) -> Outcome {
    let theme = AppTheme::from_ui(ui);
    let ctx = ui.ctx();
    let id = modal_id();
    let size = ctx.content_rect().size();
    let inset = 2.0 * f32::from(space::DIALOG + space::EDGE);
    let width = (size.x - inset).clamp(220.0, 920.0);
    // Give the scroll area the viewport budget up front. Otherwise the default
    // egui area height can hide actions even in a full-size settings window.
    let max_height = if width >= TWO_COLUMNS { 506.0 } else { 720.0 };
    let height = (size.y - inset).clamp(140.0, max_height);
    let state = ctx.data_mut(|data| data.get_temp_mut_or_default::<Shared>(id).clone());
    let returning = returned_to_panel(ctx, id.with("visible"), ctx.cumulative_frame_nr());
    if returning {
        state.lock().recorder_recheck = None;
        start(&state, ctx, Action::Measure);
    }
    let mut outcome = Outcome::default();
    let modal = material_modal(ctx, &theme, id, |ui| {
        ui.set_width(width);
        ui.set_height(height);
        outcome.closed = dialog_header(ui, &theme, text.storage().title, None, |_| {});
        let mut scroll = egui::ScrollArea::vertical()
            .id_salt("storage-contents")
            .auto_shrink([false, false]);
        if returning {
            scroll = scroll.vertical_scroll_offset(0.0);
        }
        scroll.show(ui, |ui| {
            outcome.changed = body(ui, config, text, &mut outcome.manage_tools, &state);
        });
    });
    outcome.closed |= modal.should_close();
    outcome
}

#[cfg(test)]
#[path = "storage_tests.rs"]
mod tests;
