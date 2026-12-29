/// What Computer Control writes on the screen by itself, and its notices that
/// the shared failure kinds do not word. Each pair is a badge title and hint.
pub struct ComputerControlLocaleText {
    pub start_text_only: &'static str,
    pub gui_only: &'static str,
    pub gui_only_hint: &'static str,
    pub stop_task: &'static str,
    pub end_session: &'static str,
    pub text_only_mode: &'static str,
    pub text_ready: &'static str,
    pub command_running: &'static str,
    pub command_done: &'static str,
    pub command_needs_user: &'static str,
    pub command_problem: &'static str,
    pub command_stopped: &'static str,
    pub command_unverified: &'static str,
    pub orb_unavailable_title: &'static str,
    /// Added after the microphone hint: typed commands still work.
    pub microphone_typing_hint: &'static str,
    /// Added after the audio output hint: replies still appear as text.
    pub audio_text_only_hint: &'static str,
    /// `{limit}` is the longest command in characters.
    pub command_too_long: (&'static str, &'static str),
    /// Under the resting orb while the pointer is near it.
    pub resting: &'static str,
    /// Under the orb while it waits for something to appear on the screen.
    pub watching: &'static str,
    /// Shown once, after the extension of an earlier version was deleted.
    pub browser_extension_unused: (&'static str, &'static str),
}
