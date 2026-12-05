//! Routes the unfinished segment across destinations without moving old editor text.
use super::policy::Event;
use unicode_segmentation::UnicodeSegmentation;

#[derive(Default)]
pub(super) struct Routing {
    previous: String,
    cut: usize,
}

impl Routing {
    pub fn detach(&mut self) {
        self.cut = self.previous.len();
    }

    pub fn project(&self, event: &Event) -> (Event, usize) {
        let (Event::Interim(text) | Event::Final(text)) = event else {
            return (Event::Finish, 0);
        };
        let cut = mapped_cut(&self.previous, text, self.cut);
        let tail = text[cut..].to_owned();
        let projected = match event {
            Event::Interim(_) => Event::Interim(tail),
            _ => Event::Final(tail),
        };
        (projected, cut)
    }

    pub fn accept(&mut self, event: &Event, cut: usize, replaceable: bool) {
        match event {
            Event::Interim(text) if replaceable => {
                self.previous.clone_from(text);
                self.cut = cut;
            }
            Event::Final(_) | Event::Finish => *self = Self::default(),
            _ => {}
        }
    }
}

/// Largest changed span aligned word by word; beyond it only the unchanged
/// prefix and suffix anchor the boundary.
const MAX_ALIGNMENT_CELLS: usize = 1_000_000;

/// Maps a destination boundary in `old` to the same place in revised `new`
/// text. The boundary follows the last word before it that survives the
/// revision, so rewording earlier speech while the tail keeps growing never
/// replays text the previous destination already holds. Only words revised
/// right at the boundary are written again, to the new destination.
fn mapped_cut(old: &str, new: &str, cut: usize) -> usize {
    if cut == 0 {
        return 0;
    }
    let left: Vec<_> = old.split_word_bound_indices().collect();
    let right: Vec<_> = new.split_word_bound_indices().collect();
    let end = |(offset, token): (usize, &str)| offset + token.len();
    let pairs = aligned_words(&left, &right);
    // Whitespace matches anywhere, so only a surviving word or symbol anchors
    // the boundary; the whitespace it carries along is already delivered too.
    let Some(mut anchor) = pairs
        .iter()
        .rposition(|&(l, _)| end(left[l]) <= cut && !left[l].1.chars().all(char::is_whitespace))
    else {
        return 0;
    };
    while let Some(&(l, r)) = pairs.get(anchor + 1)
        && (l, r) == (pairs[anchor].0 + 1, pairs[anchor].1 + 1)
        && end(left[l]) <= cut
        && left[l].1.chars().all(char::is_whitespace)
    {
        anchor += 1;
    }
    end(right[pairs[anchor].1])
}

/// Matched `(left, right)` word indices in order: the shared prefix and
/// suffix plus a longest common subsequence of the changed middle.
fn aligned_words(left: &[(usize, &str)], right: &[(usize, &str)]) -> Vec<(usize, usize)> {
    let same = |l: usize, r: usize| left[l].1 == right[r].1;
    let prefix = (0..left.len().min(right.len()))
        .take_while(|&i| same(i, i))
        .count();
    let suffix = (0..left.len().min(right.len()) - prefix)
        .take_while(|&i| same(left.len() - 1 - i, right.len() - 1 - i))
        .count();
    let (n, m) = (left.len() - prefix - suffix, right.len() - prefix - suffix);
    let mut pairs: Vec<_> = (0..prefix).map(|i| (i, i)).collect();
    if n * m <= MAX_ALIGNMENT_CELLS {
        // lcs[i][j]: common subsequence length of the middles from i and j on.
        let mut lcs = vec![0u32; (n + 1) * (m + 1)];
        for i in (0..n).rev() {
            for j in (0..m).rev() {
                lcs[i * (m + 1) + j] = if same(prefix + i, prefix + j) {
                    lcs[(i + 1) * (m + 1) + j + 1] + 1
                } else {
                    lcs[(i + 1) * (m + 1) + j].max(lcs[i * (m + 1) + j + 1])
                };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < n && j < m {
            if same(prefix + i, prefix + j) {
                pairs.push((prefix + i, prefix + j));
                (i, j) = (i + 1, j + 1);
            } else if lcs[(i + 1) * (m + 1) + j] >= lcs[i * (m + 1) + j + 1] {
                i += 1;
            } else {
                j += 1;
            }
        }
    }
    pairs.extend((0..suffix).map(|k| (prefix + n + k, prefix + m + k)));
    pairs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn destination_routing_contract() {
        let fixture: serde_json::Value = serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/parity-fixtures/preset-system/destination-routing.json"
        )))
        .unwrap();
        for case in fixture["cases"].as_array().unwrap() {
            let mut route = Routing::default();
            for step in case["events"].as_array().unwrap() {
                if step["kind"] == "switch" {
                    route.detach();
                    continue;
                }
                let text = step["text"].as_str().unwrap().to_owned();
                let event = if step["kind"] == "final" {
                    Event::Final(text)
                } else {
                    Event::Interim(text)
                };
                let (projected, cut) = route.project(&event);
                let expected = step["tail"].as_str().unwrap();
                assert_eq!(projected.chars(), expected.chars().count(), "{case}");
                assert_eq!(
                    projected,
                    match event {
                        Event::Final(_) => Event::Final(expected.into()),
                        _ => Event::Interim(expected.into()),
                    },
                    "{case}"
                );
                route.accept(&event, cut, true);
            }
        }
    }

    #[test]
    fn earlier_revision_while_tail_grows_does_not_replay_delivered_words() {
        let mut route = Routing::default();
        route.accept(&Event::Interim("so i think we should go".into()), 0, true);
        route.detach();
        let next = Event::Interim("So I think we should go to the park".into());
        assert_eq!(
            route.project(&next).0,
            Event::Interim(" to the park".into())
        );
    }

    #[test]
    fn unrelated_rewrite_starts_over_and_huge_spans_stay_bounded() {
        assert_eq!(mapped_cut("alpha beta", "gamma delta", 10), 0);
        let old = "word ".repeat(2_000);
        let new = format!("Start {}", "term ".repeat(2_000));
        assert_eq!(mapped_cut(&old, &new, old.len()), 0);
    }

    #[test]
    fn unacknowledged_projection_and_append_preview_do_not_consume_speech() {
        let mut route = Routing::default();
        let event = Event::Interim("pending".into());
        route.project(&event);
        route.accept(&event, 0, false);
        route.detach();
        assert_eq!(
            route.project(&Event::Final("pending".into())).0,
            Event::Final("pending".into())
        );
    }

    #[test]
    fn uncertain_attempt_is_not_replayed_but_new_tail_does_not_wait_for_final() {
        let mut route = Routing::default();
        route.accept(&Event::Interim("attempted words".into()), 0, true);
        route.detach();
        let next = Event::Interim("attempted words keep coming".into());
        let (projected, cut) = route.project(&next);
        assert_eq!(projected, Event::Interim(" keep coming".into()));
        route.accept(&next, cut, true);
        route.detach();
        assert_eq!(
            route
                .project(&Event::Interim("attempted words keep coming now".into()))
                .0,
            Event::Interim(" now".into())
        );
    }
}
