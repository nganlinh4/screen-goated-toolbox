//! Parts of a line that its reader left out.
//!
//! A reader skips what it cannot write, and the Arabic one skips numbers and Latin words in
//! small print, all without a trace in the scores. What stays behind is an empty stretch in
//! the line, wider than any space between two words.

use super::{choice::borders, decoder::Seen, direction::is_right_to_left};
use sgt_screen_text_detector_protocol::stream::Region;
use std::ops::Range;

/// An empty stretch is this many times wider than the usual step between two characters.
const WIDE: f32 = 3.0;
/// From here on a reader knows what it sees.
const SURE: f32 = 0.9;
/// Steps are only known in a line with at least this many of them.
const ENOUGH_STEPS: usize = 4;

/// Whether a part of the line seems to be missing. `expected` is the usual step in a line
/// of its shape, for lines with too few characters to tell.
pub(super) fn has_gap(line: &[Seen], expected: f32) -> bool {
    !line.is_empty() && !gaps(line, usual_step(line).unwrap_or(expected)).is_empty()
}

/// About the widest step between characters that fits the shape of a line.
pub(super) fn step_in(region: &Region) -> f32 {
    let [a, b, c, _] = region.quad;
    let side = |p: [f32; 2], q: [f32; 2]| (p[0] - q[0]).hypot(p[1] - q[1]);
    let (length, height) = (side(a, b), side(b, c));
    height.min(length) / height.max(length).max(1.0)
}

/// The line with every number and foreign word that the general reader surely saw where a
/// part is missing, or nothing when there is none. Both lines are in picture order.
pub(super) fn filled(line: &[Seen], general: &[Seen]) -> Option<Vec<Seen>> {
    let step = usual_step(line)?;
    let gaps = gaps(line, step);
    let mut whole = Vec::with_capacity(line.len());
    let mut next = 0;
    for part in foreign_parts(line, general, step) {
        let (from, until) = reach(general, &part, step);
        let part = &general[part];
        let (first, last) = (part[0].at, part[part.len() - 1].at);
        let is_missing = gaps.iter().any(|gap| first < gap.end && last > gap.start);
        if !is_missing {
            continue;
        }
        // What the reader did see of a number is replaced together with the rest.
        let mut start = line.partition_point(|one| one.at < from).max(next);
        let mut end = line.partition_point(|one| one.at <= until).max(start);
        while start > next && is_foreign(&line[start - 1]) {
            start -= 1;
        }
        while line.get(end).is_some_and(is_foreign) {
            end += 1;
        }
        whole.extend_from_slice(&line[next..start]);
        if whole.last().is_some_and(is_word) {
            whole.push(space(from));
        }
        whole.extend_from_slice(part);
        if line.get(end).is_some_and(is_word) {
            whole.push(space(until));
        }
        next = end;
    }
    if whole.is_empty() {
        return None;
    }
    whole.extend_from_slice(&line[next..]);
    Some(whole)
}

/// The distance between most characters that stand side by side.
fn usual_step(line: &[Seen]) -> Option<f32> {
    let marks: Vec<f32> = places(line).collect();
    let mut steps: Vec<f32> = marks.windows(2).map(|pair| pair[1] - pair[0]).collect();
    let middle = steps.len() / 2;
    (steps.len() >= ENOUGH_STEPS).then(|| *steps.select_nth_unstable_by(middle, f32::total_cmp).1)
}

/// The empty stretches of a line, its two ends included.
fn gaps(line: &[Seen], step: f32) -> Vec<Range<f32>> {
    let starts = std::iter::once(0.0).chain(places(line));
    let ends = places(line).chain(std::iter::once(1.0));
    starts
        .zip(ends)
        .map(|(start, end)| start..end)
        .filter(|gap| gap.end - gap.start > WIDE * step)
        .collect()
}

fn places(line: &[Seen]) -> impl Iterator<Item = f32> {
    line.iter().filter(|one| !is_space(one)).map(|one| one.at)
}

/// A part reaches halfway to the characters beside it, but no further than half a step.
fn reach(seen: &[Seen], part: &Range<usize>, step: f32) -> (f32, f32) {
    let (from, until) = borders(seen, part);
    let (first, last) = (seen[part.start].at, seen[part.end - 1].at);
    (from.max(first - step / 2.0), until.min(last + step / 2.0))
}

/// Stretches of the general reading that hold a number or a word, as a whole surely read,
/// at places where the line has no sure letter of its own script.
fn foreign_parts(line: &[Seen], general: &[Seen], step: f32) -> Vec<Range<usize>> {
    let own = line.iter().filter(|one| {
        let mut characters = one.character.chars();
        one.score >= SURE && characters.any(|c| c.is_alphanumeric() && is_right_to_left(c))
    });
    let own: Vec<f32> = own.map(|one| one.at).collect();
    let mut stretches: Vec<Range<usize>> = Vec::new();
    for index in 0..general.len() {
        let (from, until) = reach(general, &(index..index + 1), step);
        if own.iter().any(|at| (from..=until).contains(at)) {
            continue;
        }
        match stretches.last_mut() {
            // Across a hole stands something that the general reader cannot read either.
            Some(stretch)
                if stretch.end == index
                    && general[index].at - general[index - 1].at <= WIDE * step =>
            {
                stretch.end += 1;
            }
            _ => stretches.push(index..index + 1),
        }
    }
    let trimmed = stretches.into_iter().filter_map(|stretch| {
        let seen = &general[stretch.clone()];
        let first = seen.iter().position(|one| !is_space(one))?;
        let last = seen.iter().rposition(|one| !is_space(one))?;
        Some(stretch.start + first..stretch.start + last + 1)
    });
    trimmed
        .filter(|part| is_sure(&general[part.clone()]))
        .collect()
}

fn is_sure(part: &[Seen]) -> bool {
    let words = part.iter().filter(|one| is_word(one));
    let (sum, count) = words.fold((0.0, 0), |(sum, count), one| (sum + one.score, count + 1));
    count > 0 && sum / count as f32 >= SURE
}

fn is_space(one: &Seen) -> bool {
    one.character.trim().is_empty()
}

fn is_foreign(one: &Seen) -> bool {
    let mut characters = one.character.chars();
    characters.any(|c| c.is_alphanumeric() && !is_right_to_left(c))
}

fn is_word(one: &Seen) -> bool {
    one.character.chars().any(char::is_alphanumeric)
}

fn space(at: f32) -> Seen {
    Seen {
        character: " ".into(),
        score: 1.0,
        at,
    }
}

#[cfg(test)]
mod tests {
    use super::{super::decoder::text, *};

    /// Evenly spaced characters. `_` is a place where the reader saw nothing and `?` after
    /// a character marks a guess.
    fn line(picture: &str) -> Vec<Seen> {
        let places = picture.chars().filter(|c| *c != '?').count() as f32;
        let mut seen: Vec<Seen> = Vec::new();
        for c in picture.chars() {
            match (c, seen.last_mut()) {
                ('?', Some(last)) => last.score = 0.4,
                _ => seen.push(Seen {
                    character: c.into(),
                    score: 0.97,
                    at: (seen.len() as f32 + 0.5) / places,
                }),
            }
        }
        seen.retain(|one| one.character != "_");
        seen
    }

    fn settled(arabic: &str, general: &str) -> Option<String> {
        filled(&line(arabic), &line(general)).map(|seen| text(&seen))
    }

    #[test]
    fn a_dropped_number_or_name_returns_to_its_place() {
        assert_eq!(
            settled("ثدحأ وأ __________ عم", "______  Android 14 __").unwrap(),
            "ثدحأ وأ Android 14 عم"
        );
        assert_eq!(
            settled("____ ةيؤم ةجرد", "2026__________").unwrap(),
            "2026 ةيؤم ةجرد"
        );
        assert_eq!(settled("رعسلا ____", "______3.75").unwrap(), "رعسلا 3.75");
        assert_eq!(settled("رعس(____)لا", "____3.75___").unwrap(), "رعس(3.75)لا");
        assert_eq!(
            settled("____ ىلإ ____ نم", "2026_____2019___").unwrap(),
            "2026 ىلإ 2019 نم"
        );
        // The reader had seen a part of the number, or a mark that is none.
        assert_eq!(
            settled("رعسلا 3,50____", "______3,500.75").unwrap(),
            "رعسلا 3,500.75"
        );
        assert_eq!(
            settled("رعسلا ،،______", "______3,500.75").unwrap(),
            "رعسلا 3,500.75"
        );
    }

    #[test]
    fn only_sure_signs_in_an_empty_stretch_count() {
        assert_eq!(settled("ثدحأ وأ ____ عم", "l1o _ ____ __"), None);
        assert_eq!(settled("ثدحأ وأ ____ عم", "________1?4?__"), None);
        assert_eq!(settled("ثدحأ وأ ____ عم", "________.-.___"), None);
        assert_eq!(settled("ثدحأ وأ عم", "Android 14"), None);
        assert_eq!(settled("ثدحأ وأ ____ عم", ""), None);
    }

    #[test]
    fn spaces_between_words_are_no_gaps() {
        assert!(!has_gap(&line("ثدحأ وأ عم"), 0.1));
        assert!(has_gap(&line("ثدحأ ____ عم"), 0.1));
        assert!(!has_gap(&line("عم"), 0.5));
        assert!(has_gap(&line("عم_______"), 0.1));
        assert!(!has_gap(&[], 0.1));
    }
}
