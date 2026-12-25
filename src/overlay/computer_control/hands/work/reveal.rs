//! Going straight to words of the page in front, however far away they are.

use super::{MARK_SECONDS, Patience, Run, Trouble};
use crate::overlay::computer_control::stage;

impl Run<'_> {
    pub(super) fn scroll_to(&mut self, words: &str) -> Result<Option<String>, Trouble> {
        let revealed = self
            .eyes
            .reveal(words)
            .map_err(|why| Trouble::Problem("words_not_found", why.to_string()))?;
        // Places from the old picture mean nothing now.
        self.moved_on = true;
        self.rest(Patience::STEP)?;
        let area = revealed
            .area()
            .map(|area| area.clipped_to(self.screen.area))
            .filter(|area| !area.is_empty())
            .ok_or_else(|| {
                Trouble::Problem(
                    "words_not_in_view",
                    format!("{words:?} is in the text but did not come into view; it may be hidden or folded away"),
                )
            })?;
        stage::mark(area, MARK_SECONDS);
        Ok(None)
    }
}
