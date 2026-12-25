use crate::gui::locale::ComputerControlLocaleText;

pub(super) fn get() -> ComputerControlLocaleText {
    ComputerControlLocaleText {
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
