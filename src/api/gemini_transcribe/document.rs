//! SMART live transcription keeps one document per provider session. Every
//! final is the complete text so far, already cleaned up and with the
//! speaker's self-corrections and voice edits applied; interims preview only
//! the phrase being spoken. A new provider session starts an empty document,
//! so earlier sessions' text is kept as an immutable base.

#[derive(Default)]
pub(crate) struct TranscriptState {
    /// Text of earlier provider sessions; the provider can no longer edit it.
    base: String,
    /// Latest final of the current provider session.
    document: String,
    /// A resumed provider session may still hold this document.
    previous_document: String,
    interim: String,
    finished: bool,
}

impl TranscriptState {
    /// Applies one provider frame; a final supersedes the frame's interim.
    /// Returns whether the visible text changed.
    pub(crate) fn apply_update(&mut self, interim: Option<&str>, final_text: Option<&str>) -> bool {
        if self.finished {
            return false;
        }
        if let Some(text) = final_text {
            let text = text.trim();
            // Only an exact carry-over is a resumed document; anything else is new.
            let continued = (!self.previous_document.is_empty())
                .then(|| text.strip_prefix(self.previous_document.as_str()))
                .flatten();
            self.document = continued.unwrap_or(text).trim_start().to_owned();
            self.previous_document.clear();
            self.interim.clear();
            return true;
        }
        match interim.map(str::trim) {
            Some(text) if text != self.interim => {
                self.interim = text.to_owned();
                true
            }
            _ => false,
        }
    }

    /// The text the current provider session may still revise: its document
    /// plus the phrase being spoken. Destinations replace this as a whole.
    pub(crate) fn session_text(&self) -> String {
        joined(&self.document, &self.interim)
    }

    /// A reconnect or rotation starts an empty provider document. Returns the
    /// session text that just became final.
    pub(crate) fn start_provider_session(&mut self) -> String {
        let settled = self.session_text();
        append_segment(&mut self.base, &settled);
        self.previous_document = std::mem::take(&mut self.document);
        self.interim.clear();
        settled
    }

    /// Normal stop keeps the visible text, including an unfinished phrase.
    /// Returns the session text to deliver as final.
    pub(crate) fn finish_pending(&mut self) -> String {
        if self.finished {
            return String::new();
        }
        let settled = self.start_provider_session();
        self.finished = true;
        settled
    }

    /// Everything the provider has finalized, across provider sessions.
    pub(crate) fn committed(&self) -> String {
        joined(&self.base, &self.document)
    }

    pub(crate) fn interim(&self) -> &str {
        &self.interim
    }

    pub(crate) fn display(&self) -> String {
        joined(&self.base, &self.session_text())
    }
}

fn joined(first: &str, second: &str) -> String {
    let mut text = first.to_owned();
    append_segment(&mut text, second);
    text
}

fn append_segment(target: &mut String, text: &str) {
    if text.is_empty() {
        return;
    }
    if target.is_empty() {
        target.push_str(text.trim_start());
    } else if !target.chars().last().is_some_and(char::is_whitespace)
        && !text.chars().next().is_some_and(char::is_whitespace)
    {
        target.push(' ');
        target.push_str(text);
    } else {
        target.push_str(text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Frames captured from `gemini-3.5-transcribe-live` in SMART mode.
    #[test]
    fn shared_document_contract() {
        let fixture: serde_json::Value = serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/parity-fixtures/gemini-transcribe-stream/document.json"
        )))
        .unwrap();
        for case in fixture["cases"].as_array().unwrap() {
            let mut state = TranscriptState::default();
            for event in case["events"].as_array().unwrap() {
                let session = if event["restart"].as_bool() == Some(true) {
                    state.start_provider_session()
                } else if event["stop"].as_bool() == Some(true) {
                    state.finish_pending()
                } else {
                    state.apply_update(event["interim"].as_str(), event["final"].as_str());
                    state.session_text()
                };
                let name = &case["name"];
                assert_eq!(session, event["session"].as_str().unwrap(), "{name}");
                assert_eq!(
                    state.display(),
                    event["display"].as_str().unwrap(),
                    "{name}"
                );
            }
        }
    }

    #[test]
    fn streaming_typing_revises_one_session_draft_and_stop_commits_it() {
        let fixture: serde_json::Value = serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/parity-fixtures/preset-system/streaming-typing.json"
        )))
        .unwrap();
        let mut state = TranscriptState::default();
        for event in fixture["events"].as_array().unwrap() {
            state.apply_update(event["interim"].as_str(), event["final"].as_str());
            assert_eq!(state.session_text(), event["draft"].as_str().unwrap());
        }
        assert_eq!(
            state.finish_pending(),
            fixture["stopCommits"].as_str().unwrap()
        );
    }

    #[test]
    fn stop_keeps_an_unfinished_phrase_once() {
        let mut state = TranscriptState::default();
        state.apply_update(Some("still speaking"), None);
        assert_eq!(state.finish_pending(), "still speaking");
        assert_eq!(state.committed(), "still speaking");
        assert!(state.finish_pending().is_empty());
        assert!(!state.apply_update(None, Some("late final")));
    }
}
