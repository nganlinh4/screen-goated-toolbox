//! Search only the published text and timestamp. Reuse row indices in
//! the current snapshot rather than retaining copies of entire entries.
use super::HistorySnapshot;

#[derive(Default)]
pub(crate) struct HistorySearch {
    revision: u64,
    query: String,
    lowercase_query: String,
    folded: Vec<Option<Box<str>>>,
    matches: Vec<usize>,
}

impl HistorySearch {
    pub(crate) fn rows(&mut self, items: &HistorySnapshot, query: &str) -> &[usize] {
        let same = self.revision == items.revision;
        if same && query == self.query {
            return &self.matches;
        }
        if !same || query.is_empty() {
            self.folded.clear();
        }

        if query.is_empty() {
            self.matches.clear();
            self.matches.extend(0..items.len());
            self.lowercase_query.clear();
        } else {
            if self.folded.is_empty() {
                self.folded.extend(items.iter().map(|item| {
                    let lower = item.text.to_lowercase();
                    (lower != item.text).then(|| lower.into_boxed_str())
                }));
            }
            let lower = query.to_lowercase();
            let matches = |i: usize| {
                let item = &items[i];
                self.folded[i]
                    .as_deref()
                    .unwrap_or(&item.text)
                    .contains(&lower)
                    || item.timestamp.contains(&lower)
            };
            // An additional character can change how preceding letters
            // lowercase. Only narrow a result when the folded prefix holds.
            if same && lower.starts_with(&self.lowercase_query) {
                self.matches.retain(|&i| matches(i));
            } else {
                self.matches.clear();
                self.matches
                    .extend((0..items.len()).filter(|&i| matches(i)));
            }
            self.lowercase_query = lower;
        }
        self.revision = items.revision;
        self.query.clear();
        self.query.push_str(query);
        &self.matches
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::{HistoryCache, HistoryItem, HistoryType};

    fn item(id: i64, text: &str) -> HistoryItem {
        HistoryItem {
            id,
            timestamp: "2026-01-01 00:00".into(),
            item_type: HistoryType::Text,
            text: text.into(),
            media_path: "hidden.png".into(),
            media_proof: None,
        }
    }

    #[test]
    fn edits_and_replacements_match_a_fresh_unicode_search() {
        let cache = HistoryCache::new(vec![item(3, "ΟΣΤ"), item(1, "İndex"), item(2, "quiet")]);
        let list = cache.snapshot();
        let mut search = HistorySearch::default();
        for query in [
            "", "Ο", "ΟΣ", "ΟΣΤ", "ΟΣ", "İ", "i", "In", "quiet", "QUIET", "01", "hidden", "",
        ] {
            let lower = query.to_lowercase();
            let expected: Vec<_> = list
                .iter()
                .enumerate()
                .filter_map(|(i, item)| {
                    (item.text.to_lowercase().contains(&lower) || item.timestamp.contains(&lower))
                        .then_some(i)
                })
                .collect();
            assert_eq!(search.rows(&list, query), expected);
        }
        assert!(search.folded.is_empty());
        assert_eq!(search.rows(&list, "QU"), [2]);
        assert!(search.folded[2].is_none());
        let reused = search.folded[0].as_deref().unwrap().as_ptr();
        assert_eq!(search.rows(&list, "qui"), [2]);
        assert_eq!(search.rows(&list, "QU"), [2]);
        assert_eq!(search.folded[0].as_deref().unwrap().as_ptr(), reused);
        cache.publish(vec![item(3, "ΟΣΤ"), item(1, "İndex"), item(2, "other")]);
        assert!(search.rows(&cache.snapshot(), "QU").is_empty());
    }
}
