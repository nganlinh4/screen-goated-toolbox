use eframe::egui;

/// Each step needs its predecessor's viewport commands to have settled.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum StartupStage {
    Position,
    Tray,
    Services,
    Show,
    Chrome,
    Ready,
}

impl StartupStage {
    pub(super) fn begin(start_in_tray: bool, tray_available: bool) -> Self {
        // Tray creation is synchronous. If it failed, keep settings accessible
        // while the usual background retry remains available.
        if start_in_tray && tray_available {
            Self::Tray
        } else {
            Self::Position
        }
    }

    pub(super) fn next(self) -> Self {
        match self {
            Self::Position => Self::Services,
            Self::Services => Self::Show,
            Self::Show => Self::Chrome,
            Self::Chrome | Self::Tray | Self::Ready => Self::Ready,
        }
    }
}

impl super::SettingsApp {
    pub(super) fn poll_startup(&mut self, ctx: &egui::Context) {
        if crate::gui::resize_subclass::is_live_resize() {
            if self.startup.busy() {
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
            }
            return;
        }
        let Some(completion) = self
            .startup
            .poll(&mut self.config, &mut self.run_at_startup)
        else {
            return;
        };
        if let Some(selection) = completion.restore {
            if crate::gui::settings_ui::global::complete_restore(
                ctx,
                &mut self.config,
                selection,
                &mut self.run_at_startup,
            ) {
                self.save_and_sync();
            }
        } else if completion.changed {
            self.save_and_sync();
        } else if completion.restore_failed {
            let text = crate::gui::locale::LocaleText::get(&self.config.ui_language);
            crate::overlay::auto_copy_badge::show_error_notification(
                text.desktop_settings.admin_startup_operation_failed,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::StartupStage::{self, *};

    #[test]
    fn visible_startup_does_not_poll_for_tray_readiness() {
        for (requested, available) in [(false, false), (false, true), (true, false)] {
            let initial = StartupStage::begin(requested, available);
            let stages = std::iter::successors(Some(initial), |s| Some(s.next()))
                .take(6)
                .collect::<Vec<_>>();
            assert_eq!(stages, [Position, Services, Show, Chrome, Ready, Ready]);
        }
    }

    #[test]
    fn tray_launch_hides_on_first_frame_and_never_hides_a_later_restore() {
        let initial = StartupStage::begin(true, true);
        assert_eq!(initial, Tray);
        assert_eq!(initial.next(), Ready);
        assert_eq!(initial.next().next(), Ready);
    }
}
