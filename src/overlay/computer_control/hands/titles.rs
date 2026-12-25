//! Whether the title of a window or a tab is the one that was asked for.

use crate::overlay::computer_control::eyes::{plain, strip_tab_status};

/// Notes shorten titles. Below this many characters the rest could be anything.
const TELLING_CHARS: usize = 12;

/// Whole words count, never a part of one.
pub(super) fn matches_title(name: &str, wanted: &str) -> bool {
    let title = plain(strip_tab_status(name));
    let wanted = wanted.trim_end();
    let is_shortened = wanted.ends_with('…');
    let wanted = plain(strip_tab_status(wanted.trim_end_matches('…')));
    if wanted.is_empty() {
        return false;
    }
    format!(" {title} ").contains(&format!(" {wanted} "))
        || (is_shortened && wanted.chars().count() >= TELLING_CHARS && title.starts_with(&wanted))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_whole_words_match() {
        assert!(matches_title("Quarterly report - Editor", "report"));
        assert!(matches_title(
            "Quarterly report - Editor",
            "Quarterly Report"
        ));
        assert!(!matches_title("Reporting basics - Reader", "Report"));
        assert!(!matches_title("Editor", "…"));
    }

    #[test]
    fn truncated_window_titles_match_their_full_prefix() {
        let full = "Artist Name - Very Long Song Title Official Video - Browser";
        assert!(matches_title(
            full,
            "Artist Name - Very Long Song Title Official Vid…"
        ));
        assert!(!matches_title(full, "Short…"));
    }
}
