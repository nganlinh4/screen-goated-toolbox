/// Computer Control notices that the shared failure kinds do not word:
/// which part failed, and what still works. Each pair is a badge title and
/// its hint.
pub struct ComputerControlLocaleText {
    pub engine_failed_title: &'static str,
    pub orb_unavailable_title: &'static str,
    /// Added after the microphone hint: typed commands still work.
    pub microphone_typing_hint: &'static str,
    /// Added after the audio output hint: replies still appear as captions.
    pub audio_text_only_hint: &'static str,
    /// `{names}` lists the integrations that did not connect.
    pub integrations_failed: (&'static str, &'static str),
    pub browser_not_connected: (&'static str, &'static str),
    pub action_uncertain: (&'static str, &'static str),
    pub command_busy: (&'static str, &'static str),
    /// `{limit}` is the longest command in characters.
    pub command_too_long: (&'static str, &'static str),
}
