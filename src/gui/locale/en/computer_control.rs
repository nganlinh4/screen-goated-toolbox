use crate::gui::locale::ComputerControlLocaleText;

pub(super) fn get() -> ComputerControlLocaleText {
    ComputerControlLocaleText {
        start_text_only: "Start text-only",
        gui_only: "GUI test",
        gui_only_hint: "Text only. Use visible controls without running generated programs.",
        stop_task: "Stop task",
        end_session: "End session",
        text_only_mode: "Text only",
        text_ready: "Click the orb to type",
        command_running: "Running",
        command_done: "Done",
        command_needs_user: "Needs input",
        command_problem: "Failed",
        command_stopped: "Stopped",
        command_unverified: "Unverified",
        orb_unavailable_title: "Couldn't show the Computer Control orb",
        microphone_typing_hint: "You can still type commands: click the orb.",
        audio_text_only_hint: "Replies are shown as text only.",
        command_too_long: (
            "Command is too long",
            "Keep typed commands under {limit} characters.",
        ),
        resting: "I'm listening",
        watching: "Watching for you",
        browser_extension_unused: (
            "The browser extension is no longer needed",
            "Computer Control works without it. Remove SGT Browser Use on your browser's extensions page.",
        ),
    }
}
