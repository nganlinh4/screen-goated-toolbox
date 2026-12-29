use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use eframe::egui;

use crate::component_registry::recovery::{self, RecoveryEntry};
use crate::gui::locale::ManagedToolsLocaleText;

#[derive(Default)]
struct State {
    loaded: bool,
    busy: bool,
    entries: Vec<RecoveryEntry>,
    recorder: Vec<(PathBuf, String)>,
    scan_errors: Vec<String>,
    feedback: Option<Feedback>,
    last_refresh: Option<Instant>,
}

// Keep the result, not the language that was active when cleanup started.
pub(super) enum Feedback {
    Removed { count: usize, path: PathBuf },
    Kept(Vec<PathBuf>),
    Failed(String),
}

impl Feedback {
    fn summary(&self, labels: &ManagedToolsLocaleText) -> String {
        match self {
            Self::Removed { count, .. } => labels
                .tool_recovery_removed_fmt
                .replace("{count}", &count.to_string()),
            Self::Kept(paths) => labels
                .tool_recovery_kept_fmt
                .replace("{count}", &paths.len().to_string()),
            Self::Failed(_) => labels.tool_recovery_cleanup_failed.to_owned(),
        }
    }

    pub(super) fn show(&self, ui: &mut egui::Ui, labels: &ManagedToolsLocaleText) {
        ui.push_id("recovery-result", |ui| {
            ui.label(self.summary(labels));
            ui.collapsing(labels.tool_recovery_details, |ui| match self {
                Self::Removed { path, .. } => show_path(ui, path),
                Self::Kept(paths) => {
                    for path in paths {
                        show_path(ui, path);
                    }
                }
                Self::Failed(error) => {
                    ui.add(egui::Label::new(error).wrap());
                }
            });
        });
    }
}

fn show_path(ui: &mut egui::Ui, path: &Path) {
    ui.add(egui::Label::new(egui::RichText::new(path.display().to_string()).monospace()).wrap());
}

pub(super) fn show_scan_error(ui: &mut egui::Ui, labels: &ManagedToolsLocaleText, error: &str) {
    ui.push_id(("recovery-scan", error), |ui| {
        ui.colored_label(
            ui.visuals().error_fg_color,
            labels.tool_recovery_inventory_error,
        );
        ui.collapsing(labels.tool_recovery_details, |ui| {
            ui.add(egui::Label::new(error).wrap());
        });
    });
}

pub(super) fn show_copy(
    ui: &mut egui::Ui,
    labels: &ManagedToolsLocaleText,
    path: &Path,
    reason: &str,
    can_clean: bool,
) {
    ui.push_id(path, |ui| {
        ui.label(if can_clean {
            labels.tool_recovery_preserved
        } else {
            labels.tool_recovery_unverified
        });
        ui.collapsing(labels.tool_recovery_details, |ui| {
            show_path(ui, path);
            ui.add(egui::Label::new(reason).wrap());
        });
    });
}

fn state() -> &'static Mutex<State> {
    static STATE: OnceLock<Mutex<State>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(State::default()))
}

pub(super) fn render(ui: &mut egui::Ui, labels: &ManagedToolsLocaleText) {
    let mut state = state().lock().unwrap_or_else(|error| error.into_inner());
    if !state.busy
        && (!state.loaded
            || state
                .last_refresh
                .is_none_or(|time| time.elapsed() >= Duration::from_secs(5)))
    {
        state.busy = true;
        refresh(ui.ctx().clone());
    }
    ui.ctx().request_repaint_after(Duration::from_secs(5));
    let mut selected = None;
    if !state.entries.is_empty()
        || !state.recorder.is_empty()
        || !state.scan_errors.is_empty()
        || state.feedback.is_some()
    {
        ui.collapsing(labels.tool_recovery_title, |ui| {
            for (index, error) in state.scan_errors.iter().enumerate() {
                ui.push_id(index, |ui| show_scan_error(ui, labels, error));
            }
            if let Some(feedback) = &state.feedback {
                feedback.show(ui, labels);
            }
            for entry in &state.entries {
                ui.separator();
                show_copy(ui, labels, &entry.path, &entry.reason, entry.can_clean);
                if entry.can_clean
                    && ui
                        .add_enabled(
                            !state.busy,
                            egui::Button::new(labels.tool_recovery_clean_verified),
                        )
                        .clicked()
                {
                    selected = Some(entry.clone());
                    break;
                }
            }
            for (path, reason) in &state.recorder {
                ui.separator();
                ui.label(labels.tool_screen_recorder_card);
                show_copy(ui, labels, path, reason, true);
            }
        });
        ui.add_space(8.0);
    }
    if let Some(entry) = selected {
        state.busy = true;
        state.feedback = None;
        clean(entry, ui.ctx().clone());
    }
}

impl State {
    fn update(
        &mut self,
        entries: anyhow::Result<Vec<RecoveryEntry>>,
        recorder: anyhow::Result<Vec<(PathBuf, String)>>,
    ) {
        self.loaded = true;
        self.busy = false;
        self.last_refresh = Some(Instant::now());
        self.scan_errors.clear();
        self.entries = entries.unwrap_or_else(|error| {
            self.scan_errors.push(format!("{error:#}"));
            Vec::new()
        });
        self.recorder = recorder.unwrap_or_else(|error| {
            self.scan_errors.push(format!("{error:#}"));
            Vec::new()
        });
    }
}

fn refresh(ctx: egui::Context) {
    crate::bg_thread::spawn(move || {
        finish_refresh(&ctx, None);
    });
}

fn finish_refresh(ctx: &egui::Context, feedback: Option<Feedback>) {
    let entries = recovery::list();
    let recorder = crate::component_registry::recorder::recoveries();
    let mut state = state().lock().unwrap_or_else(|error| error.into_inner());
    state.update(entries, recorder);
    if feedback.is_some() {
        state.feedback = feedback;
    }
    ctx.request_repaint();
}

fn clean(entry: RecoveryEntry, ctx: egui::Context) {
    crate::bg_thread::spawn(move || {
        let feedback = match recovery::clean(&entry) {
            Ok(outcome) if outcome.preserved_paths.is_empty() => None,
            Ok(outcome) => Some(Feedback::Kept(outcome.preserved_paths)),
            Err(error) => Some(Feedback::Failed(format!("{error:#}"))),
        };
        finish_refresh(&ctx, feedback);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::locale::LocaleText;
    use crate::gui::test_support::{painted_labels, run_ui};

    #[test]
    fn refresh_clears_old_scan_errors_and_keeps_the_other_result() {
        let mut state = State::default();
        let recorder = vec![(PathBuf::from("copy"), String::from("reason"))];
        state.update(Err(anyhow::anyhow!("unreadable")), Ok(recorder.clone()));
        assert_eq!(state.recorder, recorder);
        assert_eq!(state.scan_errors.len(), 1);
        state.update(Ok(vec![]), Err(anyhow::anyhow!("unavailable")));
        assert!(state.recorder.is_empty());
        assert_eq!(state.scan_errors, ["unavailable"]);
        state.update(Ok(vec![]), Ok(vec![]));
        assert!(state.scan_errors.is_empty());
    }

    #[test]
    fn notices_follow_language_changes_and_keep_diagnostics_in_details() {
        let ctx = egui::Context::default();
        crate::gui::configure_fonts(&ctx);
        let path = PathBuf::from("preserved-file");
        let kept = Feedback::Kept(vec![path.clone()]);
        let failed = Feedback::Failed("failure-detail".into());
        let removed = Feedback::Removed {
            count: 2,
            path: path.clone(),
        };
        for lang in ["vi", "en", "ko"] {
            let locale = LocaleText::get(lang);
            let labels = &locale.auxiliary.managed_tools;
            let output = run_ui(&ctx, Default::default(), |ui| {
                show_copy(ui, labels, &path, "copy-detail", false);
                show_scan_error(ui, labels, "scan-detail");
                for (id, notice) in [&kept, &failed, &removed].into_iter().enumerate() {
                    ui.push_id(id, |ui| notice.show(ui, labels));
                }
            });
            let rendered = painted_labels(&output);
            let visible = |s: &str| rendered.iter().any(|(text, _)| text == s);
            assert!(visible(labels.tool_recovery_unverified));
            assert!(visible(labels.tool_recovery_details));
            assert!(visible(labels.tool_recovery_inventory_error));
            assert!(visible(labels.tool_recovery_cleanup_failed));
            assert!(visible(
                &labels.tool_recovery_kept_fmt.replace("{count}", "1")
            ));
            assert!(visible(
                &labels.tool_recovery_removed_fmt.replace("{count}", "2")
            ));
            for raw in [
                "preserved-file",
                "failure-detail",
                "copy-detail",
                "scan-detail",
            ] {
                assert!(rendered.iter().all(|(text, _)| !text.contains(raw)));
            }
        }
    }
}
