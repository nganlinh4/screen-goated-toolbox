//! Plans who reads a line: the reader the classifier picked, then others if the line or
//! the lines around it give a reason.

use super::{
    choice::is_guessing,
    gaps::{has_gap, step_in},
    reader::Answer,
    router::Route,
};
use sgt_screen_text_detector_protocol::{recognition::Reading, stream::Region};

/// From here on the classifier's trace of a script is worth loading its reader for.
const NOTICED: f32 = 0.5;

pub(super) struct Plan<'a> {
    regions: &'a [Region],
    routes: Vec<Route>,
    /// Which script each line is in. 0 is everything the general reader covers, also
    /// where a reader that follows hints reads it better.
    scripts: Vec<usize>,
}

impl<'a> Plan<'a> {
    /// `hinted` tells which readers follow hints.
    pub fn new(mut routes: Vec<Route>, hinted: &[bool], regions: &'a [Region]) -> Self {
        let only = |wanted: bool| {
            let first = routes.iter().map(|route| route.readers[0]);
            let kept = first.map(|reader| if hinted[reader] == wanted { reader } else { 0 });
            kept.collect::<Vec<_>>()
        };
        let (scripts, hints) = (only(false), only(true));
        for (line, route) in routes.iter_mut().enumerate() {
            if let Some(alternative) = supported_alternative(line, &scripts, regions) {
                route.readers[1] = alternative;
            }
            if route.hinted.is_none() {
                route.hinted = supported_alternative(line, &hints, regions);
            }
        }
        Self {
            regions,
            routes,
            scripts,
        }
    }

    pub fn first(&self, line: usize) -> usize {
        self.routes[line].readers[0]
    }

    /// The readers that should look at a line too, now that its first one has answered.
    pub fn next(&self, line: usize, answer: &Answer) -> Vec<usize> {
        let route = &self.routes[line];
        let [first, alternative] = route.readers;
        // Every reader skips what it cannot write, often without a doubt about the rest.
        let has_gap = has_gap(&answer.seen, step_in(&self.regions[line]));
        let failed = matches!(answer.completion.reading, Reading::Unresolved(_))
            || is_guessing(&answer.seen)
            || has_gap;
        let supported = (self.scripts[line] == 0 && route.alternative_observed)
            || local_support(line, alternative, &self.scripts, self.regions);
        let general = (first != 0 && failed).then_some(0);
        let other = (alternative != 0 && supported).then_some(alternative);
        let mut readers: Vec<usize> = [general, route.hinted, other]
            .into_iter()
            .flatten()
            .collect();
        if has_gap {
            for reader in self.who_could_fill(line) {
                if !readers.contains(&reader) {
                    readers.push(reader);
                }
            }
        }
        readers
    }

    /// The script that the classifier clearly noticed in a line, and the one it noticed most
    /// among those of other lines, whose readers are at work on this screen anyway.
    fn who_could_fill(&self, line: usize) -> impl Iterator<Item = usize> {
        let mut traces = self.routes[line].traces.iter();
        let noticed = traces.clone().next().filter(|(_, much)| *much >= NOTICED);
        let on_screen = traces.find(|(reader, _)| self.scripts.contains(reader));
        let both = [noticed, on_screen].into_iter().flatten();
        both.map(|(reader, _)| *reader)
    }
}

fn nearest_neighbors(source: usize, regions: &[Region]) -> [Option<usize>; 4] {
    let bounds = |region: &Region| {
        [
            region
                .quad
                .iter()
                .map(|p| p[0])
                .fold(f32::INFINITY, f32::min),
            region
                .quad
                .iter()
                .map(|p| p[1])
                .fold(f32::INFINITY, f32::min),
            region
                .quad
                .iter()
                .map(|p| p[0])
                .fold(f32::NEG_INFINITY, f32::max),
            region
                .quad
                .iter()
                .map(|p| p[1])
                .fold(f32::NEG_INFINITY, f32::max),
        ]
    };
    let [left, top, right, bottom] = bounds(&regions[source]);
    let mut nearest = [(f32::INFINITY, None); 4];
    for (index, region) in regions.iter().enumerate() {
        if index == source {
            continue;
        }
        let [l, t, r, b] = bounds(region);
        let limit = 4.0 * (bottom - top).max(b - t);
        let vertical_overlap = top.max(t) < bottom.min(b);
        let horizontal_overlap = left.max(l) < right.min(r);
        // Expanded locator boxes may overlap adjacent lines. Direction belongs
        // to their centers, not to an artificial gap between expanded edges.
        let distances = [
            (vertical_overlap && l + r < left + right).then_some(((left + right) - (l + r)) * 0.5),
            (vertical_overlap && l + r > left + right).then_some(((l + r) - (left + right)) * 0.5),
            (horizontal_overlap && t + b < top + bottom)
                .then_some(((top + bottom) - (t + b)) * 0.5),
            (horizontal_overlap && t + b > top + bottom)
                .then_some(((t + b) - (top + bottom)) * 0.5),
        ];
        for (slot, distance) in nearest.iter_mut().zip(distances) {
            if let Some(distance) = distance
                && distance <= limit
                && distance < slot.0
            {
                *slot = (distance, Some(index));
            }
        }
    }
    nearest.map(|(_, index)| index)
}

fn local_support(source: usize, alternative: usize, routes: &[usize], regions: &[Region]) -> bool {
    nearest_neighbors(source, regions)
        .into_iter()
        .flatten()
        .any(|index| routes[index] == alternative)
}

fn supported_alternative(source: usize, routes: &[usize], regions: &[Region]) -> Option<usize> {
    let mut votes = std::collections::BTreeMap::<usize, usize>::new();
    let mut seen = std::collections::HashSet::new();
    for i in nearest_neighbors(source, regions).into_iter().flatten() {
        if seen.insert(i) && routes[i] != 0 && routes[i] != routes[source] {
            *votes.entry(routes[i]).or_default() += 1;
        }
    }
    votes
        .into_iter()
        .filter(|&(_, count)| count >= if routes[source] == 0 { 1 } else { 2 })
        .max_by_key(|&(reader, count)| (count, std::cmp::Reverse(reader)))
        .map(|(reader, _)| reader)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recognition::decoder::Seen;
    use sgt_screen_text_detector_protocol::recognition::Completion;

    fn region(id: u32, x: f32, y: f32) -> Region {
        Region {
            id,
            quad: [[x, y], [x + 40.0, y], [x + 40.0, y + 20.0], [x, y + 20.0]],
            confidence: 1.0,
        }
    }

    fn answer(text: &str, score: f32) -> Answer {
        let seen = text.chars().map(|c| Seen {
            character: c.into(),
            score,
            at: 0.0,
        });
        Answer {
            completion: Completion {
                capture_id: 1,
                region_id: 2,
                reading: if text.is_empty() {
                    Reading::Unresolved("empty".into())
                } else {
                    Reading::Text(text.into())
                },
            },
            seen: seen.collect(),
            reversed: false,
        }
    }

    fn route(readers: [usize; 2]) -> Route {
        Route {
            readers,
            alternative_observed: false,
            hinted: None,
            traces: Vec::new(),
        }
    }

    /// Reader 1 follows hints, 2 and 3 read other scripts.
    const HINTED: [bool; 4] = [false, true, false, false];

    /// Who reads the first of two lines next. The second stands close by or far away.
    fn next(first: &Route, other: usize, is_near: bool, answer: &Answer) -> Vec<usize> {
        let regions = [
            region(1, 0.0, 0.0),
            region(2, 0.0, if is_near { 30.0 } else { 900.0 }),
        ];
        Plan::new(vec![first.clone(), route([other, 0])], &HINTED, &regions).next(0, answer)
    }

    #[test]
    fn recovery_requires_visual_or_neighbor_evidence_even_for_mixed_script_words() {
        let weak = route([0, 2]);
        let observed = Route {
            alternative_observed: true,
            ..weak.clone()
        };
        for text in ["", ".", "123", "3.14", "word", "文字"] {
            let answer = answer(text, 0.9);
            assert!(next(&weak, 2, false, &answer).is_empty());
            assert_eq!(next(&observed, 2, false, &answer), [2]);
            assert_eq!(next(&weak, 2, true, &answer), [2]);
        }
    }

    /// Who looks at a line of 200 by 20 pixels after its first reader saw characters at
    /// these places, with a far-away line in script 3 on the same screen.
    fn next_after(first: Route, places: &[f32]) -> Vec<usize> {
        let mut answer = answer(&"x".repeat(places.len()), 0.95);
        for (one, at) in answer.seen.iter_mut().zip(places) {
            one.at = *at;
        }
        let mut long = region(1, 0.0, 0.0);
        long.quad = [[0.0, 0.0], [200.0, 0.0], [200.0, 20.0], [0.0, 20.0]];
        let regions = [long, region(2, 0.0, 900.0)];
        Plan::new(vec![first, route([3, 0])], &HINTED, &regions).next(0, &answer)
    }

    #[test]
    fn a_hole_calls_a_script_that_was_noticed_or_is_on_the_screen() {
        let full = [0.1, 0.25, 0.4, 0.55, 0.7, 0.85];
        let hole = [0.05, 0.1, 0.15, 0.2, 0.25, 0.3, 0.9];
        let traced = |traces: &[(usize, f32)]| Route {
            traces: traces.to_vec(),
            ..route([0, 2])
        };
        let sure = traced(&[(2, 0.8), (3, 0.01)]);
        assert!(next_after(sure.clone(), &full).is_empty());
        assert_eq!(next_after(sure, &hole), [2, 3]);
        assert_eq!(next_after(traced(&[(2, 0.2), (3, 0.01)]), &hole), [3]);
        assert_eq!(next_after(traced(&[(3, 0.9), (2, 0.1)]), &hole), [3]);
        // A single character cannot fill a line of this length.
        assert_eq!(next_after(traced(&[(2, 0.8)]), &[0.1]), [2]);
        let special = Route {
            readers: [2, 0],
            ..traced(&[(3, 0.1)])
        };
        assert_eq!(next_after(special, &hole), [0, 3]);
    }

    #[test]
    fn a_script_reader_asks_the_general_one_only_when_it_fails() {
        // Labels of the general reader are no sign of another script.
        let korean = Route {
            alternative_observed: true,
            ..route([2, 0])
        };
        assert!(next(&korean, 0, true, &answer("word", 0.9)).is_empty());
        assert_eq!(next(&korean, 0, true, &answer("", 0.9)), [0]);
        assert_eq!(next(&korean, 0, true, &answer("word", 0.2)), [0]);
    }

    #[test]
    fn a_reader_that_follows_hints_never_takes_the_place_of_another_script() {
        let hinted = Route {
            hinted: Some(1),
            ..route([0, 2])
        };
        let word = answer("word", 0.9);
        assert_eq!(next(&hinted, 0, true, &word), [1]);
        assert_eq!(next(&hinted, 2, true, &word), [1, 2]);
        assert_eq!(next(&route([0, 2]), 1, true, &word), [1]);
        assert_eq!(next(&route([1, 0]), 2, true, &word), [2]);
        assert!(next(&route([1, 0]), 1, true, &word).is_empty());
        assert!(next(&route([0, 2]), 1, false, &word).is_empty());
    }

    #[test]
    fn recovery_requires_nearby_directional_support_not_screen_majority() {
        let regions = [
            region(1, 0.0, 0.0),
            region(2, 0.0, 30.0),
            region(3, 0.0, 500.0),
        ];
        assert!(local_support(0, 1, &[0, 1, 2], &regions));
        assert!(!local_support(0, 2, &[0, 1, 2], &regions));
        assert!(!local_support(0, 1, &[0, 0, 1], &regions));
    }

    #[test]
    fn expanded_adjacent_lines_still_supply_script_evidence() {
        let regions = [region(1, 0.0, 0.0), region(2, 0.0, 16.0)];
        assert!(local_support(0, 1, &[0, 1], &regions));
        assert_eq!(supported_alternative(0, &[0, 1], &regions), Some(1));
    }

    #[test]
    fn one_neighbor_cannot_count_as_two_independent_script_votes() {
        let regions = [region(1, 0.0, 0.0), region(2, 5.0, 16.0)];
        assert_eq!(supported_alternative(0, &[2, 1], &regions), None);
    }
}
