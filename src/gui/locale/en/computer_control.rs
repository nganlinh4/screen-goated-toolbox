use crate::gui::locale::ComputerControlLocaleText;

pub(super) fn get() -> ComputerControlLocaleText {
    ComputerControlLocaleText {
        engine_failed_title: "Couldn't start the Computer Control engine",
        orb_unavailable_title: "Couldn't show the Computer Control orb",
        microphone_typing_hint: "You can still type commands: click the orb.",
        audio_text_only_hint: "Replies are shown as text only.",
        integrations_failed: (
            "Some integrations didn't connect",
            "{names} won't be available in this session. Check them in Downloaded Tools.",
        ),
        browser_not_connected: (
            "Browser extension not connected",
            "Browser tools work again once the SGT extension reconnects. Open your browser to reconnect it.",
        ),
        action_uncertain: (
            "An action may have taken effect",
            "Computer Control lost track of an action it started. Check the affected app or file before continuing.",
        ),
        command_busy: (
            "Computer Control is still busy",
            "Wait for the current command to finish, then try again.",
        ),
        command_too_long: (
            "Command is too long",
            "Keep typed commands under {limit} characters.",
        ),
    }
}
