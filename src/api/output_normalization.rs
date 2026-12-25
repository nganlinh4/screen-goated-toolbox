//! Takes off what models put around an answer: line breaks before it, and a code
//! fence around all of it. Refused with prompts, this comes back with every new
//! model, and it would end up in whatever the user pastes the answer into.

use std::borrow::Cow;

use super::WIPE_SIGNAL;

const FENCE: &str = "```";
/// The names of fences that only wrap an answer. Any other name is that of code,
/// which the user asked for.
const WRAPPERS: [&str; 3] = ["markdown", "md", "html"];

#[derive(Default)]
pub(crate) struct OutputNormalizer {
    started: bool,
    /// The start of an answer, for as long as it may still become a wrapping fence.
    held: String,
}

impl OutputNormalizer {
    /// Returns what can be shown of a streamed chunk. The finished answer replaces
    /// the streamed one, so only the start is handled here.
    pub(crate) fn observe<'a>(&mut self, chunk: &'a str) -> Option<Cow<'a, str>> {
        if let Some(replacement) = chunk.strip_prefix(WIPE_SIGNAL) {
            *self = Self::default();
            let shown = self.start(replacement).unwrap_or_default();
            return Some(Cow::Owned(format!("{WIPE_SIGNAL}{shown}")));
        }
        if self.started {
            return (!chunk.is_empty()).then_some(Cow::Borrowed(chunk));
        }
        self.start(chunk).map(Cow::Owned)
    }

    fn start(&mut self, chunk: &str) -> Option<String> {
        self.held.push_str(chunk);
        let text = self.held.trim_start_matches(['\r', '\n']);
        let shown = match text.strip_prefix(FENCE) {
            Some(opened) => match opened.split_once('\n') {
                Some((name, body)) if is_wrapper(name) => body,
                Some(_) => text,
                None if could_become_wrapper(opened) => return None,
                None => text,
            },
            None if FENCE.starts_with(text) => return None,
            None => text,
        };
        self.started = true;
        let shown = shown.to_string();
        self.held.clear();
        (!shown.is_empty()).then_some(shown)
    }

    pub(crate) fn finish(&self, output: String) -> String {
        let answer = output.trim_start_matches(['\r', '\n']);
        match without_whole_fence(answer) {
            Some(inner) => inner.to_string(),
            None if answer.len() == output.len() => output,
            None => answer.to_string(),
        }
    }
}

fn is_wrapper(name: &str) -> bool {
    let name = name.trim();
    WRAPPERS
        .iter()
        .any(|wrapper| wrapper.eq_ignore_ascii_case(name))
}

fn could_become_wrapper(start: &str) -> bool {
    let start = start.trim_end().to_ascii_lowercase();
    WRAPPERS.iter().any(|wrapper| wrapper.starts_with(&start))
}

/// The answer inside one fence that opens on its first line and closes on its last.
pub(super) fn without_whole_fence(answer: &str) -> Option<&str> {
    let (name, rest) = answer.trim_end().strip_prefix(FENCE)?.split_once('\n')?;
    if !name.trim().is_empty() && !is_wrapper(name) {
        return None;
    }
    let body = rest.strip_suffix(FENCE)?;
    if !body.is_empty() && !body.ends_with('\n') {
        return None;
    }
    let mut inside_code = false;
    for line in body.lines() {
        if let Some(name) = line.trim_start().strip_prefix(FENCE) {
            if !inside_code && name.trim().is_empty() {
                return None; // The first fence ends here, so it wraps only a part.
            }
            inside_code = !inside_code;
        }
    }
    Some(body.trim_end())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> serde_json::Value {
        let fixture: serde_json::Value = serde_json::from_str(include_str!(
            "../../parity-fixtures/preset-system/text-provider-routing.json"
        ))
        .expect("valid text-provider-routing fixture");
        fixture["output_normalization"].clone()
    }

    fn shown(chunks: &[&str]) -> String {
        let mut normalizer = OutputNormalizer::default();
        let mut painted = String::new();
        for chunk in chunks {
            if let Some(text) = normalizer.observe(chunk) {
                match text.strip_prefix(WIPE_SIGNAL) {
                    Some(replacement) => painted = replacement.to_string(),
                    None => painted.push_str(&text),
                }
            }
        }
        painted
    }

    #[test]
    fn removes_only_initial_line_breaks_across_stream_chunks() {
        let painted = shown(&["\r", "\n\n", "  result", "\nnext"]);
        assert_eq!(painted, "  result\nnext");
        let finished = OutputNormalizer::default().finish("\r\n  result\nnext".to_string());
        assert_eq!(finished, painted);
    }

    #[test]
    fn a_fence_around_the_whole_answer_is_taken_off_on_both_platforms() {
        let contract = fixture();
        let cases = contract["whole_answer_fences"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let chunks: Vec<_> = case["chunks"]
                .as_array()
                .unwrap()
                .iter()
                .map(|chunk| chunk.as_str().unwrap().replace("<restart>", WIPE_SIGNAL))
                .collect();
            let chunks: Vec<_> = chunks.iter().map(String::as_str).collect();
            assert_eq!(shown(&chunks), case["shown"], "{}", case["name"]);
            let received = chunks.concat();
            let received = received.rsplit(WIPE_SIGNAL).next().unwrap();
            let finished = OutputNormalizer::default().finish(received.to_string());
            assert_eq!(finished, case["final"], "{}", case["name"]);
        }
    }

    #[test]
    fn behavior_matches_the_shared_preset_fixture() {
        let contract = fixture();
        assert_eq!(contract["restart_on_transport_replacement"], true);
        assert_eq!(
            contract["scopes"],
            serde_json::json!(["text-to-text", "refinement", "image-to-text"])
        );
    }
}
