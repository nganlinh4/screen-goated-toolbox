//! Decides what a line says after more than one reader has read it.
//!
//! Each reader is right about the letters the other one cannot write. Scores alone do
//! not help: a reader that lacks a letter leaves it out and is sure of the rest.

use super::{
    decoder::{Seen, text},
    direction::into_reading_order,
    gaps::filled,
    reader::Answer,
};
use sgt_screen_text_detector_protocol::recognition::Reading;
use std::{collections::HashSet, ops::Range};

/// Readers that see a foreign script or foreign accents stay below this score.
const SURE: f32 = 0.9;
/// Below this score a reader is guessing.
const GUESS: f32 = 0.5;

/// One reader's answer. Reader 0 is the general one.
pub(super) struct Candidate<'a> {
    pub reader: usize,
    pub alphabet: &'a HashSet<char>,
    /// Looked at the line because of a mere hint, so only its sure letters prove a thing.
    pub hinted: bool,
    pub answer: Answer,
}

impl Candidate<'_> {
    fn proves_letters_outside(&self, alphabet: &HashSet<char>) -> bool {
        let least = if self.hinted { SURE } else { 0.0 };
        let mut seen = self.answer.seen.iter();
        seen.any(|one| one.score >= least && is_letter_outside(one, alphabet))
    }
}

/// Text in another script makes a reader guess several characters in a row.
pub(super) fn is_guessing(seen: &[Seen]) -> bool {
    seen.windows(2)
        .any(|pair| pair.iter().all(|one| one.score < GUESS))
}

pub(super) fn choose<'a>(
    primary: Candidate<'a>,
    alternative: Candidate<'a>,
    general: &HashSet<char>,
) -> Candidate<'a> {
    if matches!(primary.answer.completion.reading, Reading::Unresolved(_)) {
        return alternative;
    }
    // Nearby text may use another script. A readable primary alphabet is stronger
    // evidence than its neighbors.
    let stands = primary.reader != 0 && primary.proves_letters_outside(general);
    let (mut base, other) = if !stands && alternative.proves_letters_outside(primary.alphabet) {
        (alternative, primary)
    } else {
        (primary, alternative)
    };
    if other.reader == 0 {
        if base.answer.reversed {
            fill_gaps(&mut base.answer, &other.answer.seen);
        } else {
            insert_foreign_parts(&mut base, &other.answer.seen, general);
        }
    }
    base
}

/// A right-to-left reader writes numbers and Latin letters as well, so only what it left
/// out comes from the general one.
fn fill_gaps(answer: &mut Answer, general: &[Seen]) {
    if let Some(seen) = filled(&answer.seen, general) {
        let line = into_reading_order(&text(&seen));
        answer.completion.reading = Reading::Text(line.trim().to_owned());
        answer.seen = seen;
    }
}

fn is_letter(one: &Seen) -> bool {
    one.character.chars().any(char::is_alphabetic)
}

fn is_letter_outside(one: &Seen, alphabet: &HashSet<char>) -> bool {
    let mut characters = one.character.chars();
    characters.any(|c| c.is_alphabetic() && !alphabet.contains(&c))
}

/// Puts the parts that only the general reader can write into another reader's line.
fn insert_foreign_parts(base: &mut Candidate, general: &[Seen], alphabet: &HashSet<char>) {
    let parts = foreign_parts(general, alphabet, base);
    let mut line = Vec::new();
    let mut rest = std::mem::take(&mut base.answer.seen);
    for part in parts {
        let (from, until) = borders(general, &part);
        let start = rest.partition_point(|one| one.at < from);
        let end = rest.partition_point(|one| one.at <= until).max(start);
        if average_letter(&general[part.clone()]) > average_letter(&rest[start..end]) {
            let after = rest.split_off(end);
            line.extend(rest.drain(..start));
            line.extend_from_slice(&general[part]);
            rest = after;
        }
    }
    let changed = !line.is_empty();
    line.append(&mut rest);
    if changed {
        base.answer.completion.reading = Reading::Text(text(&line).trim().to_owned());
    }
    base.answer.seen = line;
}

/// Stretches the base reader cannot write, with at least one sure letter, from their first
/// letter to their last. What the base reader is sure of and the general one cannot write
/// is no part of them.
fn foreign_parts(
    general: &[Seen],
    alphabet: &HashSet<char>,
    base: &Candidate,
) -> Vec<Range<usize>> {
    let seen = base.answer.seen.iter();
    let firm = seen
        .filter(|one| one.score >= SURE && is_letter_outside(one, alphabet))
        .map(|one| one.at)
        .collect::<Vec<_>>();
    let is_outside = |index: &usize| is_letter_outside(&general[*index], base.alphabet);
    let belongs_to_base = (0..general.len())
        .map(|index| {
            let (from, until) = borders(general, &(index..index + 1));
            (is_letter(&general[index]) && !is_outside(&index))
                || firm.iter().any(|at| (from..=until).contains(at))
        })
        .collect::<Vec<_>>();
    let mut parts = Vec::new();
    let mut start = 0;
    for stretch in belongs_to_base.split(|belongs| *belongs) {
        let own = start..start + stretch.len();
        start = own.end + 1;
        if own
            .clone()
            .any(|i| is_outside(&i) && general[i].score >= SURE)
        {
            let first = own.clone().find(is_outside).unwrap_or(own.start);
            let last = own.clone().rfind(is_outside).unwrap_or(own.start);
            parts.push(first..last + 1);
        }
    }
    parts
}

/// A stretch reaches halfway to the characters beside it.
pub(super) fn borders(seen: &[Seen], part: &Range<usize>) -> (f32, f32) {
    let halfway = |left: usize| (seen[left].at + seen[left + 1].at) / 2.0;
    let from = part.start.checked_sub(1).map_or(f32::MIN, halfway);
    let until = if part.end < seen.len() {
        halfway(part.end - 1)
    } else {
        f32::MAX
    };
    (from, until)
}

fn average_letter(seen: &[Seen]) -> f32 {
    let letters = seen.iter().filter(|one| is_letter(one));
    let (sum, count) = letters.fold((0.0, 0), |(sum, count), one| (sum + one.score, count + 1));
    sum / count.max(1) as f32
}

#[cfg(test)]
mod tests {
    use super::*;
    use sgt_screen_text_detector_protocol::recognition::Completion;

    const SURELY: f32 = 0.95;

    /// Evenly spaced characters. `?` after one marks a guess, `_` is a place where the
    /// reader saw nothing.
    fn answer(line: &str) -> Answer {
        let mut seen: Vec<Seen> = Vec::new();
        for c in line.chars() {
            match (c, seen.last_mut()) {
                ('?', Some(last)) => last.score = 0.3,
                _ => seen.push(Seen {
                    character: c.into(),
                    score: SURELY,
                    at: seen.len() as f32 / 100.0,
                }),
            }
        }
        seen.retain(|one| one.character != "_");
        Answer {
            completion: Completion {
                capture_id: 1,
                region_id: 2,
                reading: if seen.is_empty() {
                    Reading::Unresolved("empty".into())
                } else {
                    Reading::Text(text(&seen))
                },
            },
            seen,
            reversed: false,
        }
    }

    /// What two readers settle on. Reader 0 is the general one.
    fn settled(primary: (usize, &str), alternative: (usize, &str)) -> String {
        let letters = |more: &str| ('a'..='z').chain(more.chars()).collect();
        let (general, special, hangul) =
            (letters("éàđ漢字語"), letters("éàđạếữ"), letters("한국어"));
        let alphabets: [&HashSet<char>; 3] = [&general, &special, &hangul];
        let candidate = |(reader, line): (usize, &str)| Candidate {
            reader,
            alphabet: alphabets[reader],
            hinted: reader == 1,
            answer: answer(line),
        };
        let chosen = choose(candidate(primary), candidate(alternative), &general);
        assert!(matches!(
            &chosen.answer.completion.reading,
            Reading::Text(line) if *line == text(&chosen.answer.seen).trim()
        ));
        text(&chosen.answer.seen)
    }

    #[test]
    fn an_alternative_needs_a_sure_letter_the_primary_lacks() {
        assert_eq!(settled((0, "abc"), (2, "ab")), "abc");
        assert_eq!(settled((0, "t_t"), (1, "tết")), "tết");
        assert_eq!(settled((0, "là bac"), (1, "lạ? bac")), "là bac");
        assert_eq!(settled((0, "abc"), (2, "한?c")), "한c");
        assert_eq!(settled((0, ""), (1, "abc")), "abc");
    }

    #[test]
    fn a_readable_alphabet_outweighs_the_neighbors() {
        assert_eq!(settled((1, "tết"), (2, "한국")), "tết");
        assert_eq!(settled((1, "abc"), (2, "한국")), "한국");
    }

    #[test]
    fn each_reader_writes_the_letters_the_other_one_lacks() {
        let (general, special) = ("漢字語 . gi_ đ_n", "x?a?n? . giữ đến");
        assert_eq!(settled((0, general), (1, special)), "漢字語 . giữ đến");
        assert_eq!(settled((1, special), (0, general)), "漢字語 . giữ đến");
        let (general, special) = ("b_n 漢?字 . 語 t_t", "bạn x?a? . n? tết");
        assert_eq!(settled((0, general), (1, special)), "bạn 漢字 . 語 tết");
    }

    #[test]
    fn a_sure_reading_is_not_replaced_by_a_lookalike() {
        assert_eq!(settled((2, "한국어"), (0, "漢字?語?")), "한국어");
        assert_eq!(settled((2, "한국어?"), (0, "漢字語")), "한국語");
        assert_eq!(settled((2, "한? .?"), (0, "漢 .")), "漢 .");
    }

    #[test]
    fn only_a_row_of_guesses_counts_as_guessing() {
        assert!(!is_guessing(&answer("a?bcd?e").seen));
        assert!(is_guessing(&answer("abc?d?e").seen));
        assert!(!is_guessing(&[]));
    }
}
