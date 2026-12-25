//! `read_text`: what stands there goes into the report.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::time::{Duration, Instant};

use super::{Run, Trouble};
use crate::overlay::computer_control::steps::{Action, Step, Target};

/// Of one page, in one report.
const MOST_TEXT_CHARS: usize = 5_000;
const READ_AGAIN: Duration = Duration::from_millis(250);
/// A page that is still the one from before the click may just be slow.
const OPENS_WITHIN: Duration = Duration::from_millis(3_000);
const LOADS_WITHIN: Duration = Duration::from_secs(8);

/// Whether the steps open something and then read it.
pub(super) fn is_read_later(steps: &[Step]) -> bool {
    steps
        .iter()
        .skip(1)
        .any(|step| matches!(step.action, Action::ReadText { .. }) && !step.target.is_given())
}

impl Run<'_> {
    pub(super) fn read_text(
        &self,
        target: &Target,
        words: Option<&str>,
    ) -> Result<Option<String>, Trouble> {
        let text = match target.is_given() {
            true => {
                let spot = self.locate(target)?;
                let drawn = self.eyes.written_in_area(spot.area);
                let drawn: Vec<String> = drawn.into_iter().map(|label| label.name).collect();
                format!("{}\n{}", spot.name, drawn.join(" "))
                    .chars()
                    .take(MOST_TEXT_CHARS)
                    .collect()
            }
            false => self.text_in_front(words)?,
        };
        Ok(Some(format!("text: {}", text.trim())))
    }

    /// Once it is another text than before the first step, and at rest.
    fn text_in_front(&self, words: Option<&str>) -> Result<String, Trouble> {
        let started = Instant::now();
        let mut latest = None;
        loop {
            let page = self.eyes.page_text();
            let now = page.as_ref().map(|page| fingerprint(page.as_str()));
            let is_new = now != self.text_before || started.elapsed() >= OPENS_WITHIN;
            let is_at_rest = latest == Some(now);
            if (is_new && is_at_rest) || started.elapsed() >= LOADS_WITHIN {
                return Ok(match page {
                    Some(page) => page.about(words, MOST_TEXT_CHARS),
                    None => self.drawn_text(),
                });
            }
            latest = Some(now);
            self.reins().pause(READ_AGAIN)?;
        }
    }

    /// Programs without a document still show words.
    fn drawn_text(&self) -> String {
        let lines: Vec<String> = self.eyes.written().into_iter().map(|it| it.name).collect();
        lines.join("\n").chars().take(MOST_TEXT_CHARS).collect()
    }

    pub(super) fn remember_text(&mut self, steps: &[Step]) {
        self.text_before = is_read_later(steps)
            .then(|| self.eyes.page_text())
            .flatten()
            .map(|page| fingerprint(page.as_str()));
    }
}

fn fingerprint(text: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::overlay::computer_control::steps::parse;

    #[test]
    fn only_a_text_that_steps_lead_to_is_compared_with_the_one_before() {
        let steps = |steps| parse(&json!({ "steps": steps })).unwrap().steps;
        let read = json!({ "action": "read_text" });
        let click = json!({ "action": "click", "target": "A" });
        assert!(is_read_later(&steps(json!([click, read]))));
        assert!(!is_read_later(&steps(json!([read, click]))));
        let of_it = json!({ "action": "read_text", "target": "A" });
        assert!(!is_read_later(&steps(json!([click, of_it]))));
    }
}
