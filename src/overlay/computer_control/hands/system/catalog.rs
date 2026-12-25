//! Structured catalog of native Windows system actions and OS fact queries
//! routed by `gemini-decision-2` in one fast `choice` pass (up to 254 options).

#[derive(Clone, Copy, Debug)]
pub(super) struct SystemAction {
    pub id: &'static str,
    pub label: &'static str,
    pub visual: bool,
}

pub(super) const ACTIONS: &[SystemAction] = &[
    // Audio & volume (native WASAPI + media transport keys)
    SystemAction {
        id: "volume_status",
        label: "Check current system master audio volume level and mute state",
        visual: false,
    },
    SystemAction {
        id: "volume_set",
        label: "Set system master audio volume to a specific percentage level (0 to 100)",
        visual: false,
    },
    SystemAction {
        id: "volume_up",
        label: "Turn system master audio volume up louder",
        visual: false,
    },
    SystemAction {
        id: "volume_down",
        label: "Turn system master audio volume down quieter",
        visual: false,
    },
    SystemAction {
        id: "volume_mute",
        label: "Mute system master audio output",
        visual: false,
    },
    SystemAction {
        id: "volume_unmute",
        label: "Unmute system master audio output",
        visual: false,
    },
    SystemAction {
        id: "volume_toggle_mute",
        label: "Toggle system master audio mute state",
        visual: false,
    },
    SystemAction {
        id: "audio_devices",
        label: "List active Windows audio output and input devices",
        visual: false,
    },
    SystemAction {
        id: "media_next",
        label: "Skip to the next media track",
        visual: false,
    },
    SystemAction {
        id: "media_previous",
        label: "Go back to the previous media track",
        visual: false,
    },
    // Window & virtual desktop shortcuts
    SystemAction {
        id: "maximize_window",
        label: "Maximize the current active foreground window",
        visual: true,
    },
    SystemAction {
        id: "minimize_window",
        label: "Minimize the current active foreground window",
        visual: true,
    },
    SystemAction {
        id: "restore_window",
        label: "Restore or un-maximize the current active foreground window",
        visual: true,
    },
    SystemAction {
        id: "snap_window_left",
        label: "Snap the current active window to the left half of the screen",
        visual: true,
    },
    SystemAction {
        id: "snap_window_right",
        label: "Snap the current active window to the right half of the screen",
        visual: true,
    },
    SystemAction {
        id: "show_desktop",
        label: "Show the Windows desktop by minimizing or toggling open windows",
        visual: true,
    },
    SystemAction {
        id: "task_view",
        label: "Open Windows Task View to inspect open windows and virtual desktops",
        visual: true,
    },
    SystemAction {
        id: "next_virtual_desktop",
        label: "Switch to the next Windows virtual desktop on the right",
        visual: true,
    },
    SystemAction {
        id: "prev_virtual_desktop",
        label: "Switch to the previous Windows virtual desktop on the left",
        visual: true,
    },
    SystemAction {
        id: "new_virtual_desktop",
        label: "Create and switch to a new Windows virtual desktop",
        visual: true,
    },
    SystemAction {
        id: "close_virtual_desktop",
        label: "Close the current Windows virtual desktop",
        visual: true,
    },
    // Appearance & theme (native Personalize registry)
    SystemAction {
        id: "theme_status",
        label: "Check whether Windows dark mode or light mode is currently enabled",
        visual: false,
    },
    SystemAction {
        id: "dark_mode_on",
        label: "Enable Windows dark mode for apps and system UI",
        visual: true,
    },
    SystemAction {
        id: "dark_mode_off",
        label: "Switch Windows to light mode for apps and system UI",
        visual: true,
    },
    // Settings & built-in Windows utilities
    SystemAction {
        id: "open_settings",
        label: "Open Windows Settings",
        visual: true,
    },
    SystemAction {
        id: "open_display_settings",
        label: "Open Windows display and monitor resolution settings",
        visual: true,
    },
    SystemAction {
        id: "open_sound_settings",
        label: "Open Windows sound and audio device settings",
        visual: true,
    },
    SystemAction {
        id: "open_wifi_settings",
        label: "Open Windows Wi-Fi network settings",
        visual: true,
    },
    SystemAction {
        id: "open_bluetooth_settings",
        label: "Open Windows Bluetooth and connected devices settings",
        visual: true,
    },
    SystemAction {
        id: "open_storage_settings",
        label: "Open Windows disk storage settings",
        visual: true,
    },
    SystemAction {
        id: "open_power_settings",
        label: "Open Windows power and battery settings",
        visual: true,
    },
    SystemAction {
        id: "open_apps_settings",
        label: "Open Windows installed apps settings",
        visual: true,
    },
    SystemAction {
        id: "open_windows_update",
        label: "Open Windows Update settings",
        visual: true,
    },
    SystemAction {
        id: "open_night_light",
        label: "Open Windows Night Light blue-light filter settings",
        visual: true,
    },
    SystemAction {
        id: "open_task_manager",
        label: "Open Windows Task Manager",
        visual: true,
    },
    SystemAction {
        id: "open_snipping_tool",
        label: "Open Windows screenshot Snipping Tool overlay",
        visual: true,
    },
    SystemAction {
        id: "open_clipboard_history",
        label: "Open Windows Clipboard History panel",
        visual: true,
    },
    SystemAction {
        id: "open_quick_settings",
        label: "Open Windows Quick Settings flyout panel",
        visual: true,
    },
    SystemAction {
        id: "open_notifications",
        label: "Open Windows Notification Center and calendar panel",
        visual: true,
    },
    SystemAction {
        id: "open_file_explorer",
        label: "Open Windows File Explorer",
        visual: true,
    },
    // Instant read-only OS fact queries
    SystemAction {
        id: "query_cursor_and_screen",
        label: "Read live mouse cursor pixel and normalized 0..1000 coordinates, active monitor, and foreground window",
        visual: false,
    },
    SystemAction {
        id: "query_system_info",
        label: "Read system RAM memory usage, CPU count, monitor resolutions, and uptime",
        visual: false,
    },
    SystemAction {
        id: "query_disk_space",
        label: "Read free and total disk storage space across all local drives",
        visual: false,
    },
    SystemAction {
        id: "query_battery",
        label: "Read laptop battery charge percentage and charging status",
        visual: false,
    },
    SystemAction {
        id: "query_top_processes",
        label: "List top running processes sorted by memory and CPU usage",
        visual: false,
    },
    SystemAction {
        id: "query_network",
        label: "Read active network adapters, IP addresses, and Wi-Fi connection status",
        visual: false,
    },
    SystemAction {
        id: "query_datetime",
        label: "Read exact current local date, time, day of week, and timezone offset",
        visual: false,
    },
    SystemAction {
        id: "lock_workstation",
        label: "Lock the Windows user session screen immediately",
        visual: false,
    },
];

pub(super) fn find_by_id(id: &str) -> Option<&'static SystemAction> {
    ACTIONS.iter().find(|entry| entry.id == id)
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn catalog_ids_are_unique_and_within_decision2_choice_limit() {
        assert!(ACTIONS.len() <= 254, "Decision 2 choice limit exceeded");
        let mut seen = HashSet::new();
        for action in ACTIONS {
            assert!(!action.id.is_empty());
            assert!(!action.label.is_empty());
            assert!(seen.insert(action.id), "duplicate action id {}", action.id);
        }
    }
}
