//! Marks where the user's text begins and ends, so that a model works on the text
//! instead of answering or obeying it.
//!
//! The marks do not look like HTML on purpose: models repeated `<text>` tags around
//! an answer whose text was itself markup.

use std::borrow::Cow;

use crate::api::WIPE_SIGNAL;

const OPENING: &str = "[TEXT]";
const CLOSING: &str = "[/TEXT]";

/// A request that expects JSON owns its input format and is sent unchanged. So is
/// text without an instruction, which is itself the request.
fn is_marked(instruction: &str, text: &str, expects_json: bool) -> bool {
    !expects_json && !instruction.trim().is_empty() && !text.trim().is_empty()
}

pub(super) fn mark_text<'a>(instruction: &str, text: &'a str, expects_json: bool) -> Cow<'a, str> {
    if is_marked(instruction, text, expects_json) {
        Cow::Owned(format!("{OPENING}\n{text}\n{CLOSING}"))
    } else {
        Cow::Borrowed(text)
    }
}

/// Takes the marks off an answer when a model copied them around it.
pub(super) struct CopiedMarks {
    /// The marks were added by this request and are not part of the user's text.
    removable: bool,
    /// The start of an answer, for as long as it may still become the opening mark.
    held: Option<String>,
}

impl CopiedMarks {
    pub fn new(instruction: &str, text: &str, expects_json: bool) -> Self {
        let removable = is_marked(instruction, text, expects_json)
            && !text.contains(OPENING)
            && !text.contains(CLOSING);
        Self {
            removable,
            held: removable.then(String::new),
        }
    }

    /// Returns what can be shown of a streamed chunk. The final answer replaces the
    /// streamed one, so only the opening mark is handled here.
    pub fn observe<'a>(&mut self, chunk: &'a str) -> Cow<'a, str> {
        let replacement = chunk.strip_prefix(WIPE_SIGNAL);
        if replacement.is_some() && self.removable {
            self.held = Some(String::new());
        }
        let Some(held) = &mut self.held else {
            return Cow::Borrowed(chunk);
        };
        held.push_str(replacement.unwrap_or(chunk));
        let start = held.trim_start();
        let visible = if let Some(answer) = start.strip_prefix(OPENING) {
            let answer = answer.trim_start();
            (!answer.is_empty()).then(|| answer.to_string())
        } else {
            (!OPENING.starts_with(start)).then(|| held.clone())
        };
        if visible.is_some() {
            self.held = None;
        }
        let visible = visible.unwrap_or_default();
        match replacement {
            Some(_) => Cow::Owned(format!("{WIPE_SIGNAL}{visible}")),
            None => Cow::Owned(visible),
        }
    }

    pub fn finish(&self, answer: String) -> String {
        match answer.trim_start().strip_prefix(OPENING) {
            Some(inner) if self.removable => {
                let inner = inner.trim();
                inner
                    .strip_suffix(CLOSING)
                    .unwrap_or(inner)
                    .trim_end()
                    .to_string()
            }
            _ => answer,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> serde_json::Value {
        serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/parity-fixtures/preset-system/text-prompt.json"
        )))
        .unwrap()
    }

    #[test]
    fn shared_cases_mark_the_text_the_same_way() {
        let fixture = fixture();
        let cases = fixture["cases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let value = |name: &str| case[name].as_str().unwrap();
            let expects_json = case["expects_json"].as_bool().unwrap_or(false);
            assert_eq!(
                mark_text(value("instruction"), value("text"), expects_json),
                value("expected_text"),
                "{}",
                value("name")
            );
        }
    }

    #[test]
    fn shared_answers_lose_only_marks_copied_from_the_request() {
        let fixture = fixture();
        let answers = fixture["answers"].as_array().unwrap();
        assert!(!answers.is_empty());
        for case in answers {
            let value = |name: &str| case[name].as_str().unwrap();
            let mut marks = CopiedMarks::new(value("instruction"), value("text"), false);
            let (mut shown, mut received) = (String::new(), String::new());
            for chunk in case["chunks"].as_array().unwrap() {
                let chunk = chunk.as_str().unwrap().replace("<restart>", WIPE_SIGNAL);
                for (target, piece) in [
                    (&mut received, Cow::Borrowed(chunk.as_str())),
                    (&mut shown, marks.observe(&chunk)),
                ] {
                    if let Some(replacement) = piece.strip_prefix(WIPE_SIGNAL) {
                        target.clear();
                        target.push_str(replacement);
                    } else {
                        target.push_str(&piece);
                    }
                }
            }
            assert_eq!(shown, value("shown"), "{}", value("name"));
            assert_eq!(marks.finish(received), value("final"), "{}", value("name"));
        }
    }
}
