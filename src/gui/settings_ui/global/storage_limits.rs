//! Retention controls live here. A drag is local until the final release.
use super::{Config, egui, note};
use crate::config::types::{
    MAX_HISTORY_LIMIT, MAX_TRANSCRIPT_ITEMS, MIN_HISTORY_LIMIT, MIN_TRANSCRIPT_ITEMS,
    RECENT_CLIP_RANGE, RECORDER_PROJECT_RANGE, RECORDER_UPLOAD_RANGE,
};
use crate::gui::locale::storage::StorageText;

pub(super) fn render(ui: &mut egui::Ui, config: &mut Config, text: &StorageText) -> bool {
    ui.label(egui::RichText::new(text.limits).size(16.0).strong());
    note(ui, text.limit_note);
    ui.add_space(3.0);
    let mut changed = false;
    for (id, label, hint, value, range) in [
        (
            "library",
            text.library,
            text.library_hint,
            &mut config.max_history_items,
            MIN_HISTORY_LIMIT..=MAX_HISTORY_LIMIT,
        ),
        (
            "creation",
            text.creation,
            text.creation_hint,
            &mut config.max_creation_items,
            MIN_HISTORY_LIMIT..=MAX_HISTORY_LIMIT,
        ),
        (
            "transcript",
            text.transcript_limit,
            text.transcript_hint,
            &mut config.translation_gummy.max_transcript_items,
            MIN_TRANSCRIPT_ITEMS..=MAX_TRANSCRIPT_ITEMS,
        ),
        (
            "clips",
            text.clips,
            text.clips_hint,
            &mut config.tts_playground.recent_clip_limit,
            RECENT_CLIP_RANGE,
        ),
        (
            "uploads",
            text.uploads,
            text.uploads_hint,
            &mut config.max_screen_record_recent_uploads,
            RECORDER_UPLOAD_RANGE,
        ),
        (
            "projects",
            text.projects,
            text.projects_hint,
            &mut config.max_screen_record_projects,
            RECORDER_PROJECT_RANGE,
        ),
    ] {
        changed |= ui
            .push_id(id, |ui| slider_row(ui, value, range, label, hint))
            .inner;
    }
    ui.add_space(4.0);
    changed |= ui
        .checkbox(
            &mut config.auto_delete_recorded_projects,
            text.include_recordings,
        )
        .changed();
    let recording_note = if config.auto_delete_recorded_projects {
        text.recording_note_on
    } else {
        text.recording_note
    };
    note(ui, recording_note);
    changed
}

#[derive(Clone, Copy)]
struct Draft {
    original: usize,
    value: usize,
    cancelled: bool,
    frame: u64,
}

fn slider_row(
    ui: &mut egui::Ui,
    saved: &mut usize,
    range: std::ops::RangeInclusive<usize>,
    label: &str,
    hint: &str,
) -> bool {
    let id = ui.make_persistent_id("retention");
    let frame = ui.ctx().cumulative_frame_nr();
    let active = ui
        .data(|data| data.get_temp::<Draft>(id))
        .filter(|draft| frame.saturating_sub(draft.frame) <= 1);
    let mut draft = active.unwrap_or(Draft {
        original: *saved,
        value: *saved,
        cancelled: false,
        frame,
    });
    let available = ui.available_width();
    let stacked = available < 398.0;
    let response = ui
        .scope(|ui| {
            // Keep the full pointer target. egui sizes its circular thumb
            // from the row height, then applies the widget's paint expansion.
            ui.spacing_mut().interact_size.y = 26.0;
            ui.spacing_mut().slider_rail_height = 5.0;
            ui.spacing_mut().slider_width = if stacked {
                (available - 72.0).max(70.0)
            } else {
                126.0
            };
            let slider = |ui: &mut egui::Ui, label: egui::Response| {
                let widgets = &mut ui.visuals_mut().widgets;
                widgets.inactive.expansion = -3.5;
                widgets.hovered.expansion = -2.5;
                widgets.active.expansion = -2.0;
                ui.add(egui::Slider::new(&mut draft.value, range).update_while_editing(false))
                    .labelled_by(label.id)
                    .on_hover_text(hint)
            };
            if stacked {
                let label = ui.label(label).on_hover_text(hint);
                slider(ui, label)
            } else {
                ui.horizontal(|ui| {
                    let label = ui
                        .allocate_ui_with_layout(
                            egui::vec2(available - 200.0, 26.0),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                ui.set_width(available - 200.0);
                                ui.add(egui::Label::new(label).wrap()).on_hover_text(hint)
                            },
                        )
                        .inner;
                    slider(ui, label)
                })
                .inner
            }
        })
        .inner;

    let cancelled = ui.input(|input| {
        !input.focused
            || input.key_pressed(egui::Key::Escape)
            || input.events.iter().any(|event| {
                matches!(
                    event,
                    egui::Event::Touch {
                        phase: egui::TouchPhase::Cancel,
                        ..
                    }
                )
            })
    });
    draft.cancelled |= cancelled || draft.original != *saved;
    if response.is_pointer_button_down_on() {
        draft.frame = frame;
        ui.data_mut(|data| data.insert_temp(id, draft));
        return false;
    }
    if active.is_some() {
        ui.data_mut(|data| data.remove::<Draft>(id));
    }
    // Reopening the dialog or releasing a different pointer must never apply
    // a draft left by an interrupted drag.
    let committed = if active.is_some() {
        response.drag_stopped_by(egui::PointerButton::Primary) || response.clicked()
    } else {
        response.changed()
    };
    if !committed || draft.cancelled || *saved == draft.value {
        return false;
    }
    *saved = draft.value;
    true
}
