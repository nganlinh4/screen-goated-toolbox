use serde::{Deserialize, Serialize};

/// Categories offered by the selective "Restore defaults" dialog.
///
/// Remember the settings checklist. Local deletion is a one-time action and
/// must never be restored from an older saved checklist.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(default)]
pub struct RestoreDefaultsSelection {
    pub presets: bool,
    /// Only the order of the presets. Restoring the presets includes it.
    pub preset_order: bool,
    pub app_settings: bool,
    pub model_settings: bool,
    pub audio_settings: bool,
    pub shortcuts_and_mini_apps: bool,
    #[serde(skip)]
    pub local_data: bool,
}

impl RestoreDefaultsSelection {
    pub fn any(self) -> bool {
        self.presets
            || self.preset_order
            || self.app_settings
            || self.model_settings
            || self.audio_settings
            || self.shortcuts_and_mini_apps
            || self.local_data
    }

    pub fn all_settings(self) -> bool {
        self.presets
            && self.app_settings
            && self.model_settings
            && self.audio_settings
            && self.shortcuts_and_mini_apps
    }

    pub fn set_all(&mut self, selected: bool) {
        self.presets = selected;
        self.preset_order = false;
        self.app_settings = selected;
        self.model_settings = selected;
        self.audio_settings = selected;
        self.shortcuts_and_mini_apps = selected;
        if !selected {
            self.local_data = false;
        }
    }
}

impl Default for RestoreDefaultsSelection {
    fn default() -> Self {
        Self {
            presets: true,
            preset_order: false,
            app_settings: true,
            model_settings: true,
            audio_settings: true,
            shortcuts_and_mini_apps: true,
            local_data: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::RestoreDefaultsSelection;

    #[test]
    fn settings_are_selected_by_default_and_deletion_is_never_remembered() {
        let selection = RestoreDefaultsSelection::default();
        assert!(selection.all_settings());
        assert!(!selection.local_data);
        assert!(selection.any());
        let saved = serde_json::json!({ "local_data": true, "presets": false });
        let mut restored: RestoreDefaultsSelection = serde_json::from_value(saved).unwrap();
        assert!(!restored.local_data && !restored.presets);
        restored.local_data = true;
        assert!(
            serde_json::to_value(restored)
                .unwrap()
                .get("local_data")
                .is_none()
        );
    }

    #[test]
    fn selecting_all_settings_cannot_opt_into_data_deletion() {
        let mut selection = RestoreDefaultsSelection::default();
        selection.set_all(false);
        assert!(!selection.any());

        selection.set_all(true);
        assert!(selection.all_settings());
        assert!(!selection.local_data);
    }
}
